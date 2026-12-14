//ここに各受け渡し用の変数やstruct.enumの変数名や型を決めておく
//
// 命名ルール
//   〜Data / Project  … 保存する（project.json に書き出す）
//   それ以外（StandbySlot / UiSelection など）… 保存しない（起動中だけ存在する）

// 設計段階なので「まだ使っていない」警告は出さない
#![allow(dead_code)]

use serde::{Deserialize, Serialize};

pub const TRACKS_PER_DECK: usize = 8;
pub const SLOTS_PER_TRACK: usize = 8;

pub struct VideoFrame {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

// ============================================================
// ID
// ============================================================

// シーンの固有ID（削除・並べ替えしても番号がずれない）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SceneId(pub u32);

// 素材パレットの固有ID
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AssetId(pub u32);

// LFO の固有ID（LFO → 別のLFOの Hz を揺らす時に使う）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LfoId(pub u32);

// ============================================================
// Enum
// ============================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum BlendMode {
    // ① 100%で下が見えなくなる
    #[default]
    Normal,
    // ② 100%でも下が見える
    Add,
    Screen,
    Multiply,
    Lighten,
    Overlay,
    // ③ 色がシフト・反転する
    Difference,
    Color,
}

// 素材の種類（素材パレットの [Vid][Pic][Spout] タブにも使う）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AssetKind {
    #[default]
    Hap,
    Pic,
    Spout, // 第2段階：Spout 受信ソース
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DeckSide {
    A,
    B,
}

// LFO の入力元
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LfoSource {
    Wave(Waveform), // 自波形
    Node,           // ノードからの入力（第2段階）
}

// LFO の自波形
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Waveform {
    #[default]
    Sine,
    Cos,
    Saw,
    Tri,
    PulseEarly, // パルス（先上がり）
    PulseLate,  // パルス（あと上がり）
    PulseMid,   // パルス（真ん中上がり）
    Jersey,     // リズムパターン（形は要定義）
    Jesus,      // リズムパターン（形は要定義）
    DnB,        // リズムパターン（形は要定義）
}

// LFO の速さ
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum LfoRate {
    Beat(BeatDiv), // BPMに同期
    Hz(f32),       // BPMと無関係に周波数で指定
}

// Beatモードで何拍で1周するか
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum BeatDiv {
    Quarter, // 1/4拍
    Half,    // 1/2拍
    #[default]
    One, // 1拍
    Two,     // 2拍
    Four,    // 4拍
    Eight,   // 8拍
}

impl BeatDiv {
    pub fn beats(self) -> f32 {
        match self {
            BeatDiv::Quarter => 0.25,
            BeatDiv::Half => 0.5,
            BeatDiv::One => 1.0,
            BeatDiv::Two => 2.0,
            BeatDiv::Four => 4.0,
            BeatDiv::Eight => 8.0,
        }
    }
}

// LFO のモジュレーション先（トラック系は Active シーンのトラックを指す）
// 追加予定のものはここに足していく
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModTarget {
    Crossfader, // A/B スライダー
    TrackOpacity {
        deck: DeckSide,
        track: u8,
    }, // トラックの Opacity
    MasterOpacity, // マスターの Opacity
    TrackBlock {
        deck: DeckSide,
        track: u8,
    }, // 再生ブロックの切り替え
    MasterEffect {
        slot: u8,
    }, // マスターエフェクトのノブ（常に1ノブ）
    TrackEffect {
        deck: DeckSide,
        track: u8,
        slot: u8,
        knob: u8,
    }, // トラックエフェクトのノブ（第2段階・複数ノブ）
    LfoHz(LfoId), // 別の LFO の Hz の値
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScreenMode {
    #[default]
    Normal,
    Node, // [Go Node]（第2段階）
}

// 再生モード（素材の再生が終わった時の挙動）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PlayMode {
    #[default]
    Loop, // 通常ループ
    PingPong, // 往復再生
    OneShot,  // 1回再生して停止
}

// ============================================================
// 保存する側（project.json）
// ============================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub scenes: Vec<SceneData>,            // [+] で増やせる
    pub active_scene: SceneId,             // 再生中のシーン（保存する）
    pub master_opacity: f32,               // マスターアウトの Opacity 0.0〜1.0
    pub bpm: f32,                          // BPM の数値だけ保存
    pub lfos: Vec<LfoData>,                // UIの許す限り追加可能
    pub assets: Vec<AssetData>,            // 素材パレット
    pub master_effects: Vec<MasterEffect>, // スロット順に並ぶ
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneData {
    pub id: SceneId,
    pub name: String,       // タブに表示する名前
    pub visible_tracks: u8, // track - 8 + で調整（1〜8、A/B 共通）
    pub visible_slots: u8,  // track - 4 + で調整（各トラックのブロック表示数 1〜8）
    pub crossfader: u8,     // A/B スライダー（0 = A 全開, 255 = B 全開）
    pub deck_a: DeckData,
    pub deck_b: DeckData,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeckData {
    pub tracks: [TrackData; TRACKS_PER_DECK],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackData {
    pub mute: bool,
    pub solo: bool,
    // 鍵。true の間はこのトラックの UI が効かない（鍵ボタンだけ押せる）
    #[serde(default)]
    pub locked: bool,
    pub opacity: f32, // 0.0〜1.0
    pub blend_mode: BlendMode,
    // 選択中のブロック（0.0〜1.0）。None = ■ で選択解除中（再生するブロックなし）
    // 「素材が置かれているブロック」だけを数えて、その数で割って選ぶ
    // LFO の TrackBlock はこの値を揺らす。直接読まずに active_slot() を使う
    pub block_pos: Option<f32>,
    pub slots: [SlotData; SLOTS_PER_TRACK],
    pub effects: Vec<TrackEffect>, // トラック個別エフェクト（第2段階、第1段階は空）
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Transform2D {
    pub pos_x: f32,    // 位置X (-1.0〜1.0, 中央 = 0.0)
    pub pos_y: f32,    // 位置Y (-1.0〜1.0, 中央 = 0.0)
    pub scale: f32,    // 拡大率（比率そのままで出力いっぱい = 1.0）
    pub rotation: f32, // 回転角 (0.0〜360.0)
    pub flip_h: bool,  // 左右反転
    pub flip_v: bool,  // 上下反転
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlotData {
    pub asset_id: Option<AssetId>, // 空なら None
    pub transform: Transform2D,    // 位置・拡大・回転・反転
    pub speed: f32,                // 再生速度
    pub play_mode: PlayMode,       // ループ / 往復 / ワンショット
    pub source_bpm: Option<f32>,   // 第2段階：動画元のBPM
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetData {
    pub id: AssetId,
    pub kind: AssetKind,
    // Hap  : /hap/ 内の相対パス（例 "hap/xxx.mov"）
    // Pic  : 1フレームの動画に変換して /hap/ に入れたもののパス
    // Spout: 送信元の名前
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LfoData {
    pub id: LfoId,
    pub enabled: bool,
    pub source: LfoSource,
    pub rate: LfoRate,
    pub target: Option<ModTarget>, // 未設定なら None
    pub depth: f32,                // 強さ 0.0〜1.0
}

// ============================================================
// エフェクト（ここに足すだけで増やせる）
// ============================================================
//
// エフェクトを追加する手順
//   1. 〜EffectKind に1行足す
//   2. 〜_EFFECT_DEFS に1行足す（名前・ノブ・シェーダー）
//   3. shaders/ に WGSL を1つ置く
// 設定画面やエフェクトパネルは 〜_EFFECT_DEFS を読んで一覧を作るので、
// UI 側のコードは触らなくてよい

// ---------- マスターエフェクト（常に1ノブ） ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MasterEffect {
    pub kind: MasterEffectKind, // このスロットがどのエフェクターか
    pub knob: u8,               // ノブの値 0〜255
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MasterEffectKind {
    Monochrome,
    Outline,
    RgbShift,
    Pixelate,
    Kaleidoscope,
    TileGrid,
    Glitch,
    RadialBlur,
}

pub struct MasterEffectDef {
    pub kind: MasterEffectKind,
    pub name: &'static str,   // 表示名
    pub shader: &'static str, // shaders/ 内の WGSL ファイル名
}

pub const MASTER_EFFECT_DEFS: &[MasterEffectDef] = &[
    MasterEffectDef {
        kind: MasterEffectKind::Monochrome,
        name: "モノクロ",
        shader: "monochrome.wgsl",
    },
    MasterEffectDef {
        kind: MasterEffectKind::Outline,
        name: "輪郭抽出",
        shader: "outline.wgsl",
    },
    MasterEffectDef {
        kind: MasterEffectKind::RgbShift,
        name: "色ズレ",
        shader: "rgb_shift.wgsl",
    },
    MasterEffectDef {
        kind: MasterEffectKind::Pixelate,
        name: "モザイク",
        shader: "pixelate.wgsl",
    },
    MasterEffectDef {
        kind: MasterEffectKind::Kaleidoscope,
        name: "万華鏡",
        shader: "kaleidoscope.wgsl",
    },
    MasterEffectDef {
        kind: MasterEffectKind::TileGrid,
        name: "画面分割",
        shader: "tile_grid.wgsl",
    },
    MasterEffectDef {
        kind: MasterEffectKind::Glitch,
        name: "グリッチ",
        shader: "glitch.wgsl",
    },
    MasterEffectDef {
        kind: MasterEffectKind::RadialBlur,
        name: "集中線ぼかし",
        shader: "radial_blur.wgsl",
    },
];

impl MasterEffectKind {
    pub fn def(self) -> &'static MasterEffectDef {
        MASTER_EFFECT_DEFS
            .iter()
            .find(|d| d.kind == self)
            .expect("MASTER_EFFECT_DEFS に登録されていない MasterEffectKind")
    }
}

// ---------- トラックエフェクト（第2段階・複数ノブ） ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackEffect {
    pub kind: TrackEffectKind,
    pub knobs: Vec<u8>, // ノブの値 0〜255。個数は kind.def().knobs.len() と同じ
}

impl TrackEffect {
    pub fn new(kind: TrackEffectKind) -> Self {
        Self {
            kind,
            knobs: vec![0; kind.def().knobs.len()],
        }
    }
}

// 第2段階でここに追加していく（今は空）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrackEffectKind {}

pub struct TrackEffectDef {
    pub kind: TrackEffectKind,
    pub name: &'static str,
    pub knobs: &'static [&'static str], // ノブの名前（個数 = ノブ数）
    pub shader: &'static str,
}

pub const TRACK_EFFECT_DEFS: &[TrackEffectDef] = &[];

impl TrackEffectKind {
    pub fn def(self) -> &'static TrackEffectDef {
        TRACK_EFFECT_DEFS
            .iter()
            .find(|d| d.kind == self)
            .expect("TRACK_EFFECT_DEFS に登録されていない TrackEffectKind")
    }
}

// 初期値が 0 や false 以外のものは手動で impl Default

impl Default for Project {
    fn default() -> Self {
        let first = SceneId(1);
        Self {
            scenes: vec![SceneData::new(first, "シーン1")],
            active_scene: first,
            master_opacity: 1.0,
            bpm: 120.0,
            lfos: Vec::new(),
            assets: Vec::new(),
            // 第1段階：8種類を1スロットずつ並べておく
            master_effects: MASTER_EFFECT_DEFS
                .iter()
                .map(|d| MasterEffect {
                    kind: d.kind,
                    knob: 0,
                })
                .collect(),
        }
    }
}

impl SceneData {
    pub fn new(id: SceneId, name: &str) -> Self {
        Self {
            id,
            name: name.to_owned(),
            visible_tracks: TRACKS_PER_DECK as u8,
            visible_slots: 4,
            crossfader: 128, // 中央
            deck_a: DeckData::default(),
            deck_b: DeckData::default(),
        }
    }
}

impl SceneData {
    pub fn deck(&self, side: DeckSide) -> &DeckData {
        match side {
            DeckSide::A => &self.deck_a,
            DeckSide::B => &self.deck_b,
        }
    }

    pub fn deck_mut(&mut self, side: DeckSide) -> &mut DeckData {
        match side {
            DeckSide::A => &mut self.deck_a,
            DeckSide::B => &mut self.deck_b,
        }
    }

    // シーン内（A/B 両方）に Solo のトラックが1本でもあるか
    pub fn any_solo(&self) -> bool {
        self.deck_a
            .tracks
            .iter()
            .chain(self.deck_b.tracks.iter())
            .any(|t| t.solo)
    }

    // Mute (M) / Solo (S) の共通判定。描画・再生・UI の暗転表示は全部これを使う
    //   Mute なら非表示
    //   どこかに Solo があれば、Solo のトラックだけ表示（Solo はシーン全体で判定）
    pub fn is_track_visible(&self, side: DeckSide, track: usize) -> bool {
        let t = &self.deck(side).tracks[track];
        if t.mute {
            return false;
        }
        !self.any_solo() || t.solo
    }
}

// トラックを from から to へ動かした時、元 i 番だったトラックが何番になるか
pub fn moved_index(i: usize, from: usize, to: usize) -> usize {
    if i == from {
        to
    } else if from < to && (from + 1..=to).contains(&i) {
        i - 1
    } else if to < from && (to..from).contains(&i) {
        i + 1
    } else {
        i
    }
}

impl DeckData {
    // トラックの並べ替え（六点をつかんで上下）。合成順もこの順になる
    pub fn move_track(&mut self, from: usize, to: usize) {
        if from < to {
            self.tracks[from..=to].rotate_left(1);
        } else if to < from {
            self.tracks[to..=from].rotate_right(1);
        }
    }
}

impl Project {
    // Active シーンのトラックを並べ替えて、LFO の行き先（トラック番号）も一緒に付け替える
    pub fn move_track(&mut self, scene_idx: usize, side: DeckSide, from: usize, to: usize) {
        if from == to {
            return;
        }
        self.scenes[scene_idx].deck_mut(side).move_track(from, to);
        for lfo in &mut self.lfos {
            match &mut lfo.target {
                Some(ModTarget::TrackOpacity { deck, track })
                | Some(ModTarget::TrackBlock { deck, track })
                | Some(ModTarget::TrackEffect { deck, track, .. })
                    if *deck == side =>
                {
                    *track = moved_index(*track as usize, from, to) as u8;
                }
                _ => {}
            }
        }
    }
}

impl Default for DeckData {
    fn default() -> Self {
        Self {
            tracks: std::array::from_fn(|_| TrackData::default()),
        }
    }
}

impl Default for TrackData {
    fn default() -> Self {
        Self {
            mute: false,
            solo: false,
            locked: false,
            opacity: 1.0, // 不透明度 100%
            blend_mode: BlendMode::Normal,
            block_pos: None, // 最初は選択なし（ブロックをクリックすると再生）
            slots: std::array::from_fn(|_| SlotData::default()),
            effects: Vec::new(),
        }
    }
}

impl TrackData {
    // 素材が置かれているブロックの番号一覧
    pub fn filled_slots(&self) -> Vec<usize> {
        (0..SLOTS_PER_TRACK)
            .filter(|&i| self.slots[i].asset_id.is_some())
            .collect()
    }

    // 今再生するブロックの番号（素材が1つもない・選択解除中なら None）
    pub fn active_slot(&self) -> Option<usize> {
        let pos = self.block_pos?;
        let filled = self.filled_slots();
        if filled.is_empty() {
            return None;
        }
        let n = filled.len();
        let k = ((pos.clamp(0.0, 1.0) * n as f32) as usize).min(n - 1);
        Some(filled[k])
    }

    // ブロックをクリックした時など、指定のブロックを選ぶ
    pub fn select_slot(&mut self, slot: usize) {
        let filled = self.filled_slots();
        if let Some(k) = filled.iter().position(|&i| i == slot) {
            // そのブロックの区間の真ん中に合わせる
            self.block_pos = Some((k as f32 + 0.5) / filled.len() as f32);
        }
    }

    // ■：再生するブロックの選択を解除する（ブロックをクリックすればまた選ばれる）
    pub fn deselect_slot(&mut self) {
        self.block_pos = None;
    }

    // 素材を置く／外す。素材数が変わっても再生中のブロックが変わらないようにジャンプする
    // 選択なしなら、置いても外しても選択なしのまま
    // 再生中のブロックを外したら選択なしになる
    pub fn set_asset(&mut self, slot: usize, asset: Option<AssetId>) {
        let current = self.active_slot();
        self.slots[slot].asset_id = asset;
        match current {
            Some(c) if self.slots[c].asset_id.is_some() => self.select_slot(c),
            Some(_) => self.deselect_slot(),
            None => {}
        }
    }

    // C：このトラックのブロックを全部空にする（選択も解除）
    pub fn clear_slots(&mut self) {
        self.slots = std::array::from_fn(|_| SlotData::default());
        self.block_pos = None;
    }
}

impl Default for Transform2D {
    fn default() -> Self {
        Self {
            pos_x: 0.0,
            pos_y: 0.0,
            scale: 1.0, // 0.0 ではなく 1.0
            rotation: 0.0,
            flip_h: false,
            flip_v: false,
        }
    }
}

impl Default for SlotData {
    fn default() -> Self {
        Self {
            asset_id: None,
            transform: Transform2D::default(),
            speed: 1.0, // 0.0 ではなく 1.0
            play_mode: PlayMode::default(),
            source_bpm: None,
        }
    }
}

// ============================================================
// 保存しない側（起動中だけ）
// ============================================================

// 起動中だけの状態は app.rs の GiockieTestApp が直接持つ
//   動画プレイヤー群 → player.rs の PlayManager（play / standby_play）
//   BPM の拍・tap   → clock.rs の BeatClock / ClockEngine

// Standby は最大1つ（Active は Project.active_scene が持つ）
pub struct StandbySlot {
    pub scene: SceneId,
    pub phase: LoadPhase,
}

pub enum LoadPhase {
    Loading, // S 点滅
    Ready,   // S 点灯
}

// UIの「今どこを選択中か」
pub struct UiSelection {
    pub selected_deck: DeckSide,
    pub selected_track: u8,
    pub selected_slot: u8,      // そざい setting で編集中のブロック
    pub palette_tab: AssetKind, // [Vid][Pic][Spout]
    pub screen: ScreenMode,
}
