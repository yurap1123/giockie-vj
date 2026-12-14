// BPMシークエンサー ＋ tap ＋ LFO 計算部品
//
// 担当：早めに終わった人（今は空の関数だけ）
// UI からは毎フレーム ClockEngine::update() を呼び、返ってきた BeatClock で
// [1]〜[4] の拍ランプや LFO の値を出す

#![allow(dead_code)]

use crate::types::LfoData;
use std::time::Instant;

// 1フレームぶんの拍の状態（UI と LFO が読む）
#[derive(Debug, Clone, Copy, Default)]
pub struct BeatClock {
    pub bpm: f32,
    pub beat: u8,          // 現在の拍 0〜3（表示は [1]〜[4]）
    pub phase: f32,        // 拍の進み具合 0.0〜1.0
    pub total_beats: f64,  // 起動してからの通算拍数（LFO の Beat 同期に使う）
    pub beat_changed: bool, // このフレームで拍が切り替わったか
}

pub struct ClockEngine {
    tap_times: Vec<Instant>, // tap 計測用
    total_beats: f64,
}

impl Default for ClockEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl ClockEngine {
    pub fn new() -> Self {
        Self {
            tap_times: Vec::new(),
            total_beats: 0.0,
        }
    }

    // 毎フレーム呼ぶ。dt_sec = 前のフレームからの経過秒
    pub fn update(&mut self, bpm: f32, dt_sec: f32) -> BeatClock {
        // TODO: 拍を進める（今は仮実装）
        let prev = self.total_beats.floor();
        self.total_beats += (bpm as f64 / 60.0) * dt_sec as f64;
        BeatClock {
            bpm,
            beat: (self.total_beats.floor() as u64 % 4) as u8,
            phase: self.total_beats.fract() as f32,
            total_beats: self.total_beats,
            beat_changed: self.total_beats.floor() != prev,
        }
    }

    // [tap] が押されたら呼ぶ。新しい BPM が決まったら Some(bpm)
    pub fn tap(&mut self) -> Option<f32> {
        // TODO: tap_times から平均間隔を出して BPM にする
        self.tap_times.push(Instant::now());
        None
    }

    // 拍の頭に合わせ直す（[1] を押した時など）
    pub fn resync(&mut self) {
        self.total_beats = self.total_beats.floor();
    }
}

// LFO 1本の今の値（-1.0〜1.0 ではなく 0.0〜1.0 で返す）
pub fn lfo_value(lfo: &LfoData, clock: &BeatClock, time_sec: f32) -> f32 {
    // TODO: Waveform × LfoRate で計算
    let _ = (lfo, clock, time_sec);
    0.0
}
