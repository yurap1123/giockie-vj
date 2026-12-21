// BPMシークエンサー ＋ tap ＋ LFO 計算部品
//
// UI からは毎フレーム ClockEngine::update() を呼び、返ってきた BeatClock で
// [1]〜[4] の拍ランプや LFO の値を出す

#![allow(dead_code)]

use crate::backend::types::{LfoRate, LfoSettings, LfoSource, ModData, ModKind, Waveform};
use std::time::Instant;

// 1フレームぶんの拍の状態（UI と LFO が読む）
#[derive(Debug, Clone, Copy, Default)]
pub struct BeatClock {
    pub bpm: f32,
    pub beat: u8,           // 現在の拍 0〜3（表示は [1]〜[4]）
    pub phase: f32,         // 拍の進み具合 0.0〜1.0
    pub total_beats: f64,   // 起動してからの通算拍数（LFO の Beat 同期に使う）
    pub beat_changed: bool, // このフレームで拍が切り替わったか
}

// ---- tap ----
const TAP_KEEP: usize = 16; // 使う tap の数（新しい方から）
const TAP_RESET_SECS: f64 = 2.0; // これより空いたら計り直し（ただし下の拍数ぶんより短い時は続き）
const TAP_RESET_BEATS: f64 = 4.5; // 4拍抜けまでは続きとして扱う
const TAP_DOUBLE_RATIO: f64 = 0.5; // 1拍の半分より短い間隔は二度押しとして無視
const TAP_MIN_GAP_SECS: f64 = 0.1; // テンポが分からない時の二度押しの判定（600 BPM 相当）
const TAP_BPM_RANGE: std::ops::RangeInclusive<f64> = 20.0..=300.0; // BPM 欄と同じ範囲

// tap した時刻（秒。最初の tap が 0）から1拍の秒数を推定する。3回以上で Some
//   一拍抜け（間隔がほぼ2倍）や二拍抜け（3倍）も推定できるように：
//   1. いちばん短い間隔を仮の1拍にする（二度押しは tap_at で弾いてあるので、短い方が抜けの無い間隔）
//   2. 各間隔が仮の1拍の何個ぶんかを四捨五入で決め、各 tap が「何拍目か」を出す
//   3. 「何拍目か」と時刻に直線を引き（最小二乗法）、傾きを1拍の秒数にする（押すタイミングのブレを全体でならす）
pub fn estimate_beat_period(times: &[f64]) -> Option<f64> {
    if times.len() < 3 {
        return None;
    }
    let gaps: Vec<f64> = times.windows(2).map(|w| w[1] - w[0]).collect();
    let base = gaps.iter().copied().fold(f64::INFINITY, f64::min);
    if base <= 0.0 {
        return None;
    }
    let mut beats = vec![0.0f64];
    for g in &gaps {
        let n = (g / base).round().max(1.0);
        beats.push(beats.last().unwrap() + n);
    }
    let count = times.len() as f64;
    let mean_b = beats.iter().sum::<f64>() / count;
    let mean_t = times.iter().sum::<f64>() / count;
    let (mut num, mut den) = (0.0, 0.0);
    for (b, t) in beats.iter().zip(times) {
        num += (b - mean_b) * (t - mean_t);
        den += (b - mean_b) * (b - mean_b);
    }
    let period = num / den;
    TAP_BPM_RANGE.contains(&(60.0 / period)).then_some(period)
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

    // Ableton Link 中は update の代わりにこれを呼ぶ（拍の位置は Link のセッションに合わせる）
    //   beat = セッションの拍の位置、phase = 小節の中の位置（0〜4。[1]〜[4] のランプ）
    //   通算拍数も Link に合わせておくので、Link をオフにしてもそこから続けて進む
    //   quantum が 4 未満（1・2）だと phase は 0〜1・0〜2 にしかならないので、ランプは通算拍数で 1〜4 を回す
    pub fn follow_link(&mut self, bpm: f32, beat: f64, phase: f64, quantum: f64) -> BeatClock {
        let prev = self.total_beats.floor();
        self.total_beats = beat;
        let lamp = if quantum < 4.0 { beat.floor().rem_euclid(4.0) } else { phase.floor().max(0.0) };
        BeatClock {
            bpm,
            beat: (lamp as u64 % 4) as u8,
            phase: beat.rem_euclid(1.0) as f32,
            total_beats: beat,
            beat_changed: beat.floor() != prev,
        }
    }

    // [tap] が押されたら呼ぶ。新しい BPM が決まったら Some(bpm)（3回目から）
    //   押した瞬間を拍の頭にそろえる（ランプの [n] が押したタイミングで光り始める）
    pub fn tap(&mut self) -> Option<f32> {
        self.tap_at(Instant::now())
    }

    // tap の本体（テストで時刻を渡せるように分けてある）
    pub fn tap_at(&mut self, now: Instant) -> Option<f32> {
        let period = self.tap_period(); // 今わかっている1拍の秒数
        if let Some(&last) = self.tap_times.last() {
            let gap = now.saturating_duration_since(last).as_secs_f64();
            match period {
                // うっかり二度押し（半拍より短い）は無かったことにする
                Some(p) if gap < p * TAP_DOUBLE_RATIO => return None,
                None if gap < TAP_MIN_GAP_SECS => return None,
                _ => {}
            }
            // しばらく押さなかったら計り直し（一拍・二拍抜けは続きとして扱う）
            let reset = TAP_RESET_SECS.max(period.unwrap_or(0.0) * TAP_RESET_BEATS);
            if gap > reset {
                self.tap_times.clear();
            }
        }
        self.tap_times.push(now);
        if self.tap_times.len() > TAP_KEEP {
            self.tap_times.remove(0); // 新しい方だけ使う（テンポを変えた時に早く追いつく）
        }
        self.total_beats = self.total_beats.round(); // 押した瞬間を拍の頭に
        self.tap_period().map(|p| (60.0 / p) as f32)
    }

    // tap_times から1拍の秒数を出す（3回押すまでは None）
    fn tap_period(&self) -> Option<f64> {
        let first = *self.tap_times.first()?;
        let times: Vec<f64> = self
            .tap_times
            .iter()
            .map(|t| t.saturating_duration_since(first).as_secs_f64())
            .collect();
        estimate_beat_period(&times)
    }

    // 拍の頭に合わせ直す（[1] を押した時など）
    pub fn resync(&mut self) {
        self.total_beats = self.total_beats.floor();
    }
}

// ============================================================
// LFO
//   どの波形も「Phase / PW / Curve の3つのノブで作る1つの波」で計算する。
//   1周（0.0〜1.0）の中に「山」を置く：
//     山は PW の幅だけ立ち、その外は 0
//     山の中の形は、まず直線の山（三角。Saw は頂点が終わり）を作り、Curve で形を変える
//       Curve 0   … 鋭いとげ（頂点の近くで急に立ち上がる）
//       Curve 50% … 三角（直線）
//       Curve 75% … Sine（なめらか）
//       Curve 100%… 四角（Pulse。山の間ずっと 1）
//   リズムパターンは1周 = 1小節（16分 × 16）として、パターンの位置ごとに山を立てる
//   （山の幅 PW は、次の音までの間のうちの割合）
// ============================================================

// Curve で直線の山の高さ y（0〜1）を曲げる
fn shape_curve(y: f32, curve: f32) -> f32 {
    let y = y.clamp(0.0, 1.0);
    let c = curve.clamp(0.0, 1.0);
    let raised_cos = |v: f32| (1.0 - (std::f32::consts::PI * v).cos()) * 0.5;
    if c < 0.5 {
        // とげ ← 三角：べき乗（Curve 0 で 8 乗）
        let k = 1.0 + (0.5 - c) / 0.5 * 7.0;
        y.powf(k)
    } else if c < 0.75 {
        // 三角 → Sine：直線と余弦の間を混ぜる
        let t = (c - 0.5) / 0.25;
        y + (raised_cos(y) - y) * t
    } else {
        // Sine → 四角：裾の余弦の部分を細くしていく（Curve 100% で段差）
        let edge = (1.0 - c) / 0.25; // 1.0 = 全部が余弦、0.0 = 四角
        if edge <= 1e-4 {
            if y > 0.0 { 1.0 } else { 0.0 }
        } else {
            raised_cos((y / edge).min(1.0))
        }
    }
}

// 山1つ：u = 山の中の位置 0〜1、peak = 頂点の位置（三角 0.5、Saw 1.0）
fn bump(u: f32, peak: f32, curve: f32) -> f32 {
    let y = if u < peak {
        u / peak.max(1e-6)
    } else {
        (1.0 - u) / (1.0 - peak).max(1e-6)
    };
    shape_curve(y, curve)
}

// 1周の中の位置 x（0〜1）での波の値
pub fn wave_value(wave: Waveform, x: f32, pw: f32, curve: f32) -> f32 {
    let x = x.rem_euclid(1.0);
    let pw = pw.clamp(0.0, 1.0);
    if pw <= 0.0 {
        return 0.0;
    }
    let peak = if wave == Waveform::Saw { 1.0 } else { 0.5 };
    match wave.rhythm() {
        None => {
            if x < pw {
                bump(x / pw, peak, curve)
            } else {
                0.0
            }
        }
        Some(steps) => {
            // 今いる音（x より前で一番近い音）と、次の音までの間
            let pos = x * 16.0;
            let n = steps.len();
            let i = steps
                .iter()
                .rposition(|&s| s as f32 <= pos)
                .unwrap_or(n - 1);
            let start = steps[i] as f32;
            let next = if i + 1 < n {
                steps[i + 1] as f32
            } else {
                steps[0] as f32 + 16.0
            };
            let since = if pos >= start {
                pos - start
            } else {
                pos + 16.0 - start
            };
            let width = (next - start) * pw;
            if since < width {
                bump(since / width, peak, curve)
            } else {
                0.0
            }
        }
    }
}

// LFO が1周のうち今どこにいるか 0.0〜1.0（Beat は拍に、Hz は時間に合わせる。Phase は含まない）
pub fn lfo_position(lfo: &LfoSettings, clock: &BeatClock, time_sec: f32) -> f32 {
    let cycles = match lfo.rate {
        LfoRate::Beat(div) => clock.total_beats / div.beats() as f64,
        LfoRate::Hz(hz) => time_sec as f64 * hz as f64,
    };
    cycles.rem_euclid(1.0) as f32
}

// 1周の中の位置 x（Phase を足す前）での LFO の値。波形の絵もこれで描く
pub fn lfo_shape(lfo: &LfoSettings, x: f32) -> f32 {
    let LfoSource::Wave(wave) = lfo.source else {
        return 0.0; // Node（第2段階）
    };
    let pw = wave.fixed_pw().unwrap_or(lfo.pw);
    let curve = wave.fixed_curve().unwrap_or(lfo.curve);
    wave_value(wave, x + lfo.phase, pw, curve)
}

// LFO 1本の今の値（0.0〜1.0）
pub fn lfo_value(lfo: &LfoSettings, clock: &BeatClock, time_sec: f32) -> f32 {
    lfo_shape(lfo, lfo_position(lfo, clock, time_sec))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    // プリセットの形：Tri / Sine / Saw / Pulse
    #[test]
    fn preset_shapes() {
        let tri = |x| wave_value(Waveform::Tri, x, 1.0, 0.5);
        assert!(
            near(tri(0.0), 0.0)
                && near(tri(0.25), 0.5)
                && near(tri(0.5), 1.0)
                && near(tri(0.75), 0.5)
        );
        let sine = |x| wave_value(Waveform::Sine, x, 1.0, 0.75);
        for x in [0.0f32, 0.1, 0.3, 0.5, 0.8] {
            let want = (1.0 - (2.0 * std::f32::consts::PI * x).cos()) * 0.5;
            assert!(near(sine(x), want), "sine({x}) = {} != {want}", sine(x));
        }
        let saw = |x| wave_value(Waveform::Saw, x, 1.0, 0.5);
        assert!(near(saw(0.25), 0.25) && near(saw(0.9), 0.9));
        let pulse = |x| wave_value(Waveform::Pulse, x, 0.3, 1.0);
        assert!(near(pulse(0.1), 1.0) && near(pulse(0.29), 1.0) && near(pulse(0.5), 0.0));
    }

    // リズム：音の位置で山が立ち、PW で幅が変わる
    #[test]
    fn rhythm_hits() {
        // DnB の2つ目の音（16分の4つ目 = 0.25）の直後は山の中、音の間の終わりのほうは 0
        let at = |x, pw| wave_value(Waveform::DnB, x, pw, 1.0);
        assert!(near(at(0.25 + 0.01, 0.5), 1.0));
        assert!(near(at(0.25 + 0.7 * 0.375, 0.5), 0.0)); // 4→10 の間の 70%（PW 50% の外）
        assert!(near(at(0.25 + 0.7 * 0.375, 1.0), 1.0)); // PW 100% なら次の音まで 1
    }

    // Link：quantum 4 は小節の中の位置で、quantum 1・2 でも通算拍数でランプが 1〜4 を回る
    #[test]
    fn follow_link_lamp() {
        let mut c = ClockEngine::new();
        assert_eq!(c.follow_link(120.0, 9.5, 2.5, 4.0).beat, 2); // 3拍目
        let lamps: Vec<u8> = [0.2, 1.2, 2.2, 3.2, 4.2]
            .iter()
            .map(|&b| c.follow_link(120.0, b, b % 1.0, 1.0).beat)
            .collect();
        assert_eq!(lamps, vec![0, 1, 2, 3, 0]);
        assert_eq!(c.follow_link(120.0, 7.5, 1.5, 2.0).beat, 3);
    }

    // 秒の列で tap して、最後に返った BPM
    fn tap_secs(secs: &[f64]) -> Option<f32> {
        let mut clock = ClockEngine::new();
        let t0 = Instant::now();
        let mut bpm = None;
        for s in secs {
            if let Some(b) = clock.tap_at(t0 + std::time::Duration::from_secs_f64(*s)) {
                bpm = Some(b);
            }
        }
        bpm
    }

    fn near_bpm(got: Option<f32>, want: f32) -> bool {
        got.is_some_and(|b| (b - want).abs() < 0.5)
    }

    // 120 BPM ちょうど。2回までは決まらず、3回目から出る
    #[test]
    fn tap_steady() {
        assert_eq!(tap_secs(&[0.0, 0.5]), None);
        assert!(near_bpm(tap_secs(&[0.0, 0.5, 1.0]), 120.0));
        assert!(near_bpm(tap_secs(&[0.0, 0.5, 1.0, 1.5, 2.0]), 120.0));
    }

    // 一拍抜け・二拍抜けがあっても 120 のまま（半分の BPM にならない）
    #[test]
    fn tap_missed_beats() {
        assert!(near_bpm(tap_secs(&[0.0, 0.5, 1.5, 2.0]), 120.0)); // 1.0 が抜け
        assert!(near_bpm(tap_secs(&[0.0, 0.5, 1.0, 2.5, 3.0]), 120.0)); // 1.5 と 2.0 が抜け
        assert!(near_bpm(tap_secs(&[0.0, 1.0, 1.5]), 120.0)); // 最初の間が抜け
    }

    // 押すタイミングが ±20ms ずれても 128 BPM 近くになる
    #[test]
    fn tap_jitter() {
        let p = 60.0 / 128.0;
        let jitter = [0.0, 0.02, -0.015, 0.01, -0.02, 0.015, 0.0, -0.01];
        let secs: Vec<f64> = jitter
            .iter()
            .enumerate()
            .map(|(i, j)| i as f64 * p + j)
            .collect();
        assert!(near_bpm(tap_secs(&secs), 128.0));
    }

    // 二度押しは無視、長く空いたら計り直し
    #[test]
    fn tap_double_and_reset() {
        assert!(near_bpm(tap_secs(&[0.0, 0.5, 1.0, 1.05, 1.5]), 120.0)); // 1.05 は二度押し
        // 120 で3回 → 10秒空けて 90 で3回 → 90
        assert!(near_bpm(
            tap_secs(&[0.0, 0.5, 1.0, 11.0, 11.0 + 2.0 / 3.0, 11.0 + 4.0 / 3.0]),
            90.0
        ));
    }
}

// Mod 1つの今の値 0.0〜1.0（マニュアルはつまみの値、LFO は波形）
pub fn mod_value(m: &ModData, clock: &BeatClock, time_sec: f32) -> f32 {
    match &m.kind {
        ModKind::Manual { value } => value.clamp(0.0, 1.0),
        ModKind::Lfo(lfo) => lfo_value(lfo, clock, time_sec),
    }
}
