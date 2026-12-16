// MIDI 入力（midir）
//
// 環境設定で選んだデバイス（複数可）を開き、届いたメッセージを MidiEvent にしてチャンネルで UI スレッドへ送る。
// 割り当て（MIDI Learn）と、割り当て先を動かすのは app.rs。
//
// ※ Windows（WinMM）では、他のソフトが開いているデバイスは開けないことがある

use crate::backend::types::{MidiKind, MidiSource};
use midir::{Ignore, MidiInput, MidiInputConnection};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};

const CLIENT_NAME: &str = "giockie-vj";

// 届いた1つの操作
#[derive(Debug, Clone, PartialEq)]
pub struct MidiEvent {
    pub source: MidiSource,
    pub value: f32, // 0.0〜1.0（CC の値 / ノートのベロシティ。ノートオフは 0）
    pub on: bool,   // ボタンとして押されているか（CC は 64 以上、ノートはノートオン）
}

// MIDI のバイト列を MidiEvent にする（CC とノート以外は None）
pub fn parse_message(device: &str, bytes: &[u8]) -> Option<MidiEvent> {
    let (&status, rest) = bytes.split_first()?;
    let channel = status & 0x0F;
    let (kind, number, value, on) = match (status & 0xF0, rest) {
        (0xB0, [n, v, ..]) => (MidiKind::Cc, *n, *v, *v >= 64),
        (0x90, [n, v, ..]) => (MidiKind::Note, *n, *v, *v > 0), // ベロシティ 0 のノートオン = ノートオフ
        (0x80, [n, _, ..]) => (MidiKind::Note, *n, 0, false),
        _ => return None,
    };
    let value = if on || kind == MidiKind::Cc {
        value as f32 / 127.0
    } else {
        0.0
    };
    Some(MidiEvent {
        source: MidiSource {
            device: device.to_owned(),
            channel,
            kind,
            number: number & 0x7F,
        },
        value,
        on,
    })
}

// ソフトテイクオーバー：つまみの位置が画面の値と違うときは動かさず、同じ位置まで来たら（つかんだら）動かし始める
//   この幅以内に来たら「同じ位置」（CC は 0〜127 なので 1.5 目盛り）
pub const PICKUP_RANGE: f32 = 1.5 / 127.0;

// MIDI の値を書き込んでよいか
//   current … 割り当て先の今の値（None = 値が無い → すぐ動かす）
//   value   … 今届いたつまみの位置 / prev … 1つ前のつまみの位置
//   sent    … 前回 MIDI で書き込んだ値（今の値がこれのまま = つかんだまま。
//              画面や Mod で値が変わったら外れて、また同じ位置まで行く必要がある）
pub fn soft_takeover(current: Option<f32>, value: f32, prev: Option<f32>, sent: Option<f32>) -> bool {
    let Some(cur) = current else { return true };
    if sent.is_some_and(|s| (s - cur).abs() < 1e-4) {
        return true;
    }
    // 近い、または前の位置から今の位置へ動く間に今の値をまたいだ（速く回したとき）
    (value - cur).abs() <= PICKUP_RANGE || prev.is_some_and(|p| (p - cur) * (value - cur) <= 0.0)
}

// 今つながっている MIDI 入力デバイスの名前一覧（重いので毎フレームは呼ばない）
pub fn list_input_ports() -> Vec<String> {
    let Ok(input) = MidiInput::new(CLIENT_NAME) else {
        return Vec::new();
    };
    input
        .ports()
        .iter()
        .filter_map(|p| input.port_name(p).ok())
        .collect()
}

pub struct MidiEngine {
    conns: HashMap<String, MidiInputConnection<()>>, // 開いているデバイス（ポート名 → 接続）
    errors: HashMap<String, String>,                 // 開けなかったデバイス（ポート名 → 理由）
    tx: Sender<MidiEvent>,
    rx: Receiver<MidiEvent>,
    pub ports: Vec<String>, // 最後に調べたデバイス一覧（設定画面の表示用）
}

impl MidiEngine {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Self {
            conns: HashMap::new(),
            errors: HashMap::new(),
            tx,
            rx,
            ports: Vec::new(),
        }
    }

    // デバイス一覧を調べ直して、wanted のデバイスを開き直す（抜き差しした後に押す「再読み込み」もこれ）
    pub fn refresh(&mut self, wanted: &[String]) {
        self.ports = list_input_ports();
        self.errors.clear();
        self.sync(wanted);
    }

    // wanted にあって開いていないものを開き、wanted に無いものを閉じる
    //   開けなかったものは errors に残し、次の refresh まで開き直さない
    pub fn sync(&mut self, wanted: &[String]) {
        self.conns.retain(|name, _| wanted.contains(name));
        for name in wanted {
            if self.conns.contains_key(name) || self.errors.contains_key(name) {
                continue;
            }
            match self.open(name) {
                Ok(conn) => {
                    self.conns.insert(name.clone(), conn);
                }
                Err(e) => {
                    self.errors.insert(name.clone(), e);
                }
            }
        }
    }

    fn open(&self, name: &str) -> Result<MidiInputConnection<()>, String> {
        let mut input = MidiInput::new(CLIENT_NAME).map_err(|e| e.to_string())?;
        input.ignore(Ignore::All); // SysEx・クロック・アクティブセンシングは使わない
        let port = input
            .ports()
            .into_iter()
            .find(|p| input.port_name(p).ok().as_deref() == Some(name))
            .ok_or_else(|| "見つかりません（つながっていない）".to_owned())?;
        let tx = self.tx.clone();
        let device = name.to_owned();
        input
            .connect(
                &port,
                CLIENT_NAME,
                move |_, bytes, _| {
                    if let Some(ev) = parse_message(&device, bytes) {
                        let _ = tx.send(ev);
                    }
                },
                (),
            )
            .map_err(|e| e.to_string())
    }

    pub fn is_connected(&self, name: &str) -> bool {
        self.conns.contains_key(name)
    }

    pub fn error(&self, name: &str) -> Option<&str> {
        self.errors.get(name).map(String::as_str)
    }

    // 前のフレームから届いた操作をすべて取り出す
    pub fn poll(&self) -> Vec<MidiEvent> {
        self.rx.try_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_cc_and_notes() {
        let cc = parse_message("dev", &[0xB2, 21, 127]).unwrap();
        assert_eq!(cc.source.kind, MidiKind::Cc);
        assert_eq!((cc.source.channel, cc.source.number), (2, 21));
        assert!((cc.value - 1.0).abs() < 1e-6 && cc.on);

        let on = parse_message("dev", &[0x90, 36, 64]).unwrap();
        assert_eq!(on.source.kind, MidiKind::Note);
        assert!(on.on && on.value > 0.5);

        // ベロシティ 0 のノートオンとノートオフはどちらも「離した」
        for bytes in [[0x90u8, 36, 0], [0x80, 36, 40]] {
            let off = parse_message("dev", &bytes).unwrap();
            assert!(!off.on && off.value == 0.0);
            assert_eq!(off.source, on.source);
        }

        assert!(parse_message("dev", &[0xE0, 0, 64]).is_none()); // ピッチベンドは使わない
        assert!(parse_message("dev", &[0xB0, 1]).is_none()); // 足りない
    }

    #[test]
    fn soft_takeover_waits_until_reached() {
        // 画面 50%、つまみ 0% → 動かない。近づいても届くまで動かない
        assert!(!soft_takeover(Some(0.5), 0.0, None, None));
        assert!(!soft_takeover(Some(0.5), 0.3, Some(0.0), None));
        // 同じ位置に来た → つかむ
        assert!(soft_takeover(Some(0.5), 0.5, Some(0.45), None));
        // 速く回して飛び越えた → つかむ
        assert!(soft_takeover(Some(0.5), 0.7, Some(0.3), None));
        // つかんだ後は離れた所へ動かしても付いていく
        assert!(soft_takeover(Some(0.7), 0.2, Some(0.7), Some(0.7)));
        // 画面で値を変えられた（sent と違う）→ 外れる
        assert!(!soft_takeover(Some(0.9), 0.2, Some(0.25), Some(0.7)));
        // 値が無い所はすぐ動かす
        assert!(soft_takeover(None, 0.2, None, None));
    }
}
