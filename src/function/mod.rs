// 単体で動く機能（テンポ・外部機器・OS 情報）
pub mod clock; // BPM・tap・LFO
pub mod link; // Ableton Link（テンポ同期）
pub mod midi; // MIDI 入力（midir）
pub mod platform; // OS の見分け（OS ごとに出せる情報・使える機能の判定）
pub mod sysmon; // CPU・RAM・GPU・VRAM の負荷（出力の右に出す）
