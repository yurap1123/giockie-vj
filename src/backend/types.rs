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

// Mod の固有ID（Mod → 別の LFO の Hz を揺らす時に使う。タブの並びが変わってもずれない）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ModId(pub u32);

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

// 素材の種類（素材パレットの [Vid][Pic][FX][Spout] タブにも使う）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AssetKind {
    #[default]
    Hap,
    Pic,
    Spout,  // 第2段階：Spout 受信ソース
    Shader, // [FX]：ISF / Shadertoy の GLSL シェーダー（0入力 → 1出力で毎フレーム描く）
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
// 中身はどれも「Phase / PW / Curve の3つのノブで作る1つの波」。波形はそのプリセットで、
// 動かせるノブ以外は決まった値に固定される（Waveform::knobs / fixed_pw / fixed_curve）
//   Sine  … Phase                （PW 100%・Curve 75%）
//   Tri   … Phase                （PW 100%・Curve 50%）
//   Saw   … Phase, Curve         （PW 100%・山の頂点が終わりにある）
//   Pulse … Phase, PW            （Curve 100%）
//   Jersey / Jesus / DnB … Phase, PW, Curve（1小節 16分のリズムの位置で山が立つ）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Waveform {
    #[default]
    Sine,
    Tri,
    Saw,
    Pulse,
    Jersey, // タン、タン、タッタッタッ
    Jesus,  // Baile Funk〜Indonesian Bounce の7つ打ち
    DnB,    // タン、タッ、タ、たっ（キックとスネア）
}

// LFO の各ノブ（どれも 0.0〜1.0）を動かせるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LfoKnobs {
    pub phase: bool,
    pub pw: bool,
    pub curve: bool,
}

pub const ALL_WAVEFORMS: [Waveform; 7] = [
    Waveform::Sine,
    Waveform::Tri,
    Waveform::Saw,
    Waveform::Pulse,
    Waveform::Jersey,
    Waveform::Jesus,
    Waveform::DnB,
];

impl Waveform {
    pub fn name(self) -> &'static str {
        match self {
            Waveform::Sine => "Sine",
            Waveform::Tri => "Tri",
            Waveform::Saw => "Saw",
            Waveform::Pulse => "Pulse",
            Waveform::Jersey => "Jersey",
            Waveform::Jesus => "Jesus",
            Waveform::DnB => "DnB",
        }
    }

    // 動かせるノブ
    pub fn knobs(self) -> LfoKnobs {
        match self {
            Waveform::Sine | Waveform::Tri => LfoKnobs {
                phase: true,
                pw: false,
                curve: false,
            },
            Waveform::Saw => LfoKnobs {
                phase: true,
                pw: false,
                curve: true,
            },
            Waveform::Pulse => LfoKnobs {
                phase: true,
                pw: true,
                curve: false,
            },
            Waveform::Jersey | Waveform::Jesus | Waveform::DnB => LfoKnobs {
                phase: true,
                pw: true,
                curve: true,
            },
        }
    }

    // 固定のノブの値（None なら LfoSettings の値を使う）
    pub fn fixed_pw(self) -> Option<f32> {
        match self {
            Waveform::Sine | Waveform::Tri | Waveform::Saw => Some(1.0),
            _ => None,
        }
    }

    pub fn fixed_curve(self) -> Option<f32> {
        match self {
            Waveform::Sine => Some(0.75),
            Waveform::Tri => Some(0.5),
            Waveform::Pulse => Some(1.0),
            _ => None,
        }
    }

    // リズムパターン：1小節（16分 × 16）の中で山が立つ位置。None なら普通の波（1周に山1つ）
    //   ここの数字を変えればリズムを直せる
    pub fn rhythm(self) -> Option<&'static [u8]> {
        match self {
            Waveform::Jersey => Some(&[0, 4, 8, 11, 14]), // タン、タン、タッタッタッ
            Waveform::Jesus => Some(&[0, 3, 4, 6, 9, 10, 12]), // 7つ打ち（1始まりで 1,4,5,7,10,11,13）
            Waveform::DnB => Some(&[0, 4, 10, 12]),            // キック、スネア、キック、スネア
            _ => None,
        }
    }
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

// Mod のアサイン先（トラック系は Active シーンのトラックを指す）
// 追加予定のものはここに足していく。今 Listen でアサインできるのは
// Crossfader / TrackOpacity / MasterOpacity / TrackBlock / MasterEffect
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
        knob: u8, // パラメーターの番号（TrackEffect.params の何番目か）。params.len() と同じ番号なら MIX
    }, // トラックエフェクトのパラメーター（第2段階・複数パラメーター）
    LfoHz(ModId), // 別の LFO の Hz の値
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
    pub scenes: Vec<SceneData>, // [+] で増やせる
    pub active_scene: SceneId,  // 再生中のシーン（保存する）
    pub master_opacity: f32,    // マスターアウトの Opacity 0.0〜1.0
    pub bpm: f32,               // BPM の数値だけ保存
    #[serde(default)]
    pub mods: Vec<ModData>, // mod パネルの Mod1, Mod2 …（タブの順）。シーンごとの時は Active シーンの分（作業中の本物）
    // Mod（LFO）とアサインをシーンごとに持つか（設定 → プロジェクト）。false = 全シーン共通
    //   true の時：切り替えると mods を前のシーンの SceneData.mods にしまい、次のシーンの分を出す（switch_active_scene）
    #[serde(default)]
    pub mods_per_scene: bool,
    pub assets: Vec<AssetData>, // 素材パレット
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
    // このシーンの Mod（Project.mods_per_scene が true の時だけ使う）
    //   Active シーンの分は Project.mods が本物で、ここは切り替え・保存の時に書き戻す
    #[serde(default)]
    pub mods: Vec<ModData>,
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
    // [FX]（シェーダー）だけ使う
    #[serde(default)]
    pub shader_height: Option<u32>, // 描く解像度（縦のピクセル数）。None = 環境設定の上限のまま
    #[serde(default = "default_true")]
    pub shader_auto: bool, // 重い時は 1 フレームの描画が 50ms 以下になるまで解像度を自動で落とす
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetData {
    pub id: AssetId,
    pub kind: AssetKind,
    // Hap  : /hap/ 内の相対パス（例 "hap/xxx.mov"）
    // Pic  : 1フレームの動画に変換して /hap/ に入れたもののパス
    // Spout: 送信元の名前
    // Shader: /hap/ にコピーしたシェーダーのファイル（例 "hap/Lava.fs"）。プロジェクトの ZIP に一緒に入る
    pub source: String,
}

// ---------- Mod（mod パネルのタブ1つ） ----------
// 値 0.0〜1.0 を作り、アサイン先それぞれの範囲（min〜max）に当てはめて上書きする

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModData {
    pub id: ModId,
    pub kind: ModKind,
    pub assigns: Vec<ModAssign>, // アサイン先（Listen で1つずつ増える）
}

// Mod の種類
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ModKind {
    Lfo(LfoSettings),      // 波形で自動に揺らす（中身は次で実装）
    Manual { value: f32 }, // つまみで値を指定（マクロ）0.0〜1.0
}

// LFO の設定（計算は clock.rs の lfo_value）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)] // 項目が増えても古い project.json を読めるように
pub struct LfoSettings {
    pub source: LfoSource,
    pub rate: LfoRate, // 1周の長さ（リズムパターンは1周 = 1小節分のパターン）
    pub phase: f32,    // 始まる位置のずらし 0.0〜1.0（1周ぶん）
    pub pw: f32,       // 山の幅 0.0〜1.0（リズムは次の音までの間のうちの割合）
    pub curve: f32,    // 山の形 0 = 鋭いとげ、50% = 三角、75% = Sine、100% = 四角（Pulse）
}

impl Default for LfoSettings {
    fn default() -> Self {
        Self {
            source: LfoSource::Wave(Waveform::Sine),
            rate: LfoRate::Beat(BeatDiv::One),
            phase: 0.0,
            pw: 0.5,
            curve: 0.5,
        }
    }
}

// アサイン先1つ。Mod の値 v のとき、アサイン先 = min + (max − min) × v（どちらも 0.0〜1.0 の割合）
// min > max にすると逆向きに動く
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ModAssign {
    pub target: ModTarget,
    pub min: f32,
    pub max: f32,
}

impl ModAssign {
    pub fn new(target: ModTarget) -> Self {
        Self {
            target,
            min: 0.0,
            max: 1.0,
        }
    }

    pub fn map(&self, v: f32) -> f32 {
        (self.min + (self.max - self.min) * v.clamp(0.0, 1.0)).clamp(0.0, 1.0)
    }
}

impl ModData {
    pub fn new_manual(id: ModId) -> Self {
        Self {
            id,
            kind: ModKind::Manual { value: 0.0 },
            assigns: Vec::new(),
        }
    }

    // アサイン先を足す（同じものが既にあれば足さない）
    pub fn add_assign(&mut self, target: ModTarget) {
        if !self.assigns.iter().any(|a| a.target == target) {
            self.assigns.push(ModAssign::new(target));
        }
    }
}

// ============================================================
// エフェクト（ここに足すだけで増やせる）
// ============================================================
//
// 3段構え
//   エフェクト本体（EffectDef）… パラメーターを複数持つ。コードに書く（EFFECT_DEFS）
//   プリセット（EffectPreset）  … エフェクト本体＋パラメーターの値＋MIX に名前を付けたもの。
//                                 環境設定（PCごと、AppData の settings.json）に保存。
//                                 トラックエフェクトに呼び出せる。最初から BUILTIN_PRESETS の8種が入っている
//   マスターエフェクト（MasterEffect）… 設定画面でプリセットから作る。1ノブで次のどちらかを動かす
//       MasterKnob::Mix      … 原画とエフェクト後の混ぜ具合（グリッチなど）
//       MasterKnob::Param(i) … MIX 100% で、パラメーター i だけを min〜max で動かす（画面分割など）
//     プロジェクトにはプリセットの中身を写して保存する（別の PC で開いても同じ絵になるように）
//
// MIX（原画とエフェクト後の混ぜ具合）はどのエフェクトにも共通で GPU 側（gpu.rs の EffectPass）がやる。
// WGSL 側は「MIX 100% のときの絵」だけを書けばよい。
//
// エフェクトを追加する手順
//   1. EffectKind に1行足す
//   2. EFFECT_DEFS に1つ足す（名前・パラメーター・WGSL）
//   3. shaders/ に WGSL を1つ置く（include_str! で exe に埋め込まれる。直したらビルドし直し）
//   4. 最初から入れておくプリセットがあれば BUILTIN_PRESETS に足す
// 設定画面やエフェクトパネルは 〜_DEFS / プリセット一覧を読んで作るので、UI 側のコードは触らなくてよい

// ---------- エフェクト本体 ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EffectKind {
    Monochrome,
    Outline,
    RgbShift,
    Pixelate,
    Kaleidoscope,
    TileGrid,
    Glitch,
    RadialBlur,
}

// パラメーター1つの定義
pub struct EffectParamDef {
    pub id: &'static str, // WGSL で使う名前（英数字と _。WGSL では p_<id>() で読める）
    pub label: &'static str, // 表示名
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub integer: bool, // true なら整数として扱う（分割数など。表示とノブの刻み用）
}

// 1つのエフェクトが持てるパラメーターの数の上限（GPU に渡す箱の大きさ）
pub const MAX_EFFECT_PARAMS: usize = 8;

pub struct EffectDef {
    pub kind: EffectKind,
    pub name: &'static str,
    pub params: &'static [EffectParamDef], // MAX_EFFECT_PARAMS 個まで
    // WGSL の中身（shaders/ のファイルを include_str! で exe に埋め込む）
    // 中身は `fn effect(uv: vec2f) -> vec4f` だけ。書き方は shaders/ の既存ファイルと gpu.rs の EffectPass を参照
    pub wgsl: &'static str,
}

const fn param(
    id: &'static str,
    label: &'static str,
    min: f32,
    max: f32,
    default: f32,
) -> EffectParamDef {
    EffectParamDef {
        id,
        label,
        min,
        max,
        default,
        integer: false,
    }
}

const fn param_int(
    id: &'static str,
    label: &'static str,
    min: f32,
    max: f32,
    default: f32,
) -> EffectParamDef {
    EffectParamDef {
        id,
        label,
        min,
        max,
        default,
        integer: true,
    }
}

pub const EFFECT_DEFS: &[EffectDef] = &[
    EffectDef {
        kind: EffectKind::Monochrome,
        name: "モノクロ",
        params: &[param("contrast", "コントラスト", 0.5, 2.0, 1.3)],
        wgsl: include_str!("../../shaders/monochrome.wgsl"),
    },
    EffectDef {
        kind: EffectKind::Outline,
        name: "輪郭抽出",
        params: &[
            param("width", "線の太さ(px)", 0.5, 4.0, 1.0),
            param("strength", "線の強さ", 1.0, 10.0, 4.0),
            param("background", "背景の黒さ", 0.0, 1.0, 1.0),
        ],
        wgsl: include_str!("../../shaders/outline.wgsl"),
    },
    EffectDef {
        kind: EffectKind::RgbShift,
        name: "色ズレ",
        params: &[
            param("amount", "ズレ幅", 0.0, 0.05, 0.03),
            param("angle", "向き(度)", 0.0, 360.0, 0.0),
        ],
        wgsl: include_str!("../../shaders/rgb_shift.wgsl"),
    },
    EffectDef {
        kind: EffectKind::Pixelate,
        name: "モザイク",
        params: &[param("cell", "マスの大きさ(px)", 1.0, 64.0, 16.0)],
        wgsl: include_str!("../../shaders/pixelate.wgsl"),
    },
    EffectDef {
        kind: EffectKind::Kaleidoscope,
        name: "万華鏡",
        params: &[
            // 1 = そのまま、2 = 左右ミラー、3 以上 = 万華鏡
            param_int("segments", "分割数", 1.0, 12.0, 6.0),
            param("rotation", "回転(度)", 0.0, 360.0, 0.0),
        ],
        wgsl: include_str!("../../shaders/kaleidoscope.wgsl"),
    },
    EffectDef {
        kind: EffectKind::TileGrid,
        name: "画面分割",
        params: &[param_int("divisions", "分割数", 1.0, 4.0, 2.0)],
        wgsl: include_str!("../../shaders/tile_grid.wgsl"),
    },
    EffectDef {
        kind: EffectKind::Glitch,
        name: "グリッチ",
        params: &[
            param("density", "ズレる帯の多さ", 0.0, 1.0, 0.6),
            param("shift", "横ズレ幅", 0.0, 0.3, 0.1),
            param("scanline", "走査線", 0.0, 1.0, 0.5),
            param("speed", "切り替え速さ(回/秒)", 1.0, 30.0, 10.0),
        ],
        wgsl: include_str!("../../shaders/glitch.wgsl"),
    },
    EffectDef {
        kind: EffectKind::RadialBlur,
        name: "集中線ぼかし",
        params: &[
            param("strength", "強さ", 0.0, 0.3, 0.15),
            param("center_x", "中心X", 0.0, 1.0, 0.5),
            param("center_y", "中心Y", 0.0, 1.0, 0.5),
        ],
        wgsl: include_str!("../../shaders/radial_blur.wgsl"),
    },
];

impl EffectKind {
    pub fn def(self) -> &'static EffectDef {
        EFFECT_DEFS
            .iter()
            .find(|d| d.kind == self)
            .expect("EFFECT_DEFS に登録されていない EffectKind")
    }
}

impl EffectDef {
    // 全パラメーターの初期値
    pub fn defaults(&self) -> Vec<f32> {
        self.params.iter().map(|p| p.default).collect()
    }
}

impl EffectParamDef {
    // 0.0〜1.0 → min〜max（整数のパラメーターは丸める）
    pub fn from_unit(&self, t: f32) -> f32 {
        let v = self.min + (self.max - self.min) * t.clamp(0.0, 1.0);
        if self.integer { v.round() } else { v }
    }

    // 保存用の 0〜255 → min〜max
    pub fn from_u8(&self, v: u8) -> f32 {
        self.from_unit(v as f32 / 255.0)
    }

    // min〜max → 保存用の 0〜255
    pub fn to_u8(&self, v: f32) -> u8 {
        let t = if self.max > self.min {
            (v - self.min) / (self.max - self.min)
        } else {
            0.0
        };
        (t.clamp(0.0, 1.0) * 255.0).round() as u8
    }
}

// ---------- プリセット（環境設定に保存） ----------

// マスターにしたとき、1ノブが何を動かすか
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MasterKnob {
    Mix,          // 原画とエフェクト後の混ぜ具合（パラメーターはプリセットのまま）
    Param(usize), // MIX 100% で、このパラメーターだけを min〜max で動かす（他はプリセットのまま）
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EffectPreset {
    pub name: String,
    pub effect: EffectKind,
    pub params: Vec<u8>, // パラメーターの値 0〜255（min〜max に対応）。個数は effect.def().params.len() と同じ
    pub mix: u8,         // トラックエフェクトに呼び出したときの MIX 0〜255
    pub master_knob: MasterKnob, // マスターエフェクトにしたときの1ノブの割り当て
}

// 最初から入っているプリセット（値は min〜max の実際の値で書く）
//   (名前, エフェクト, パラメーター, マスターにしたときの1ノブ)
pub const BUILTIN_PRESETS: &[(&str, EffectKind, &[f32], MasterKnob)] = &[
    ("モノクロ", EffectKind::Monochrome, &[1.3], MasterKnob::Mix),
    (
        "輪郭抽出",
        EffectKind::Outline,
        &[1.0, 4.0, 1.0],
        MasterKnob::Mix,
    ),
    (
        "色ズレ",
        EffectKind::RgbShift,
        &[0.03, 0.0],
        MasterKnob::Param(0),
    ), // ズレ幅
    (
        "モザイク",
        EffectKind::Pixelate,
        &[16.0],
        MasterKnob::Param(0),
    ), // マスの大きさ
    (
        "万華鏡",
        EffectKind::Kaleidoscope,
        &[6.0, 0.0],
        MasterKnob::Param(0),
    ), // 分割数（1 そのまま → 2 ミラー → 万華鏡）
    (
        "画面分割",
        EffectKind::TileGrid,
        &[2.0],
        MasterKnob::Param(0),
    ), // 分割数
    (
        "グリッチ",
        EffectKind::Glitch,
        &[0.6, 0.1, 0.5, 10.0],
        MasterKnob::Mix,
    ),
    (
        "集中線ぼかし",
        EffectKind::RadialBlur,
        &[0.15, 0.5, 0.5],
        MasterKnob::Param(0),
    ), // 強さ
];

impl EffectPreset {
    // 最初から入っているプリセット一覧（環境設定が無いとき・初回起動時に使う）
    pub fn builtins() -> Vec<EffectPreset> {
        BUILTIN_PRESETS
            .iter()
            .map(|(name, effect, values, master_knob)| {
                let defs = effect.def().params;
                assert_eq!(
                    values.len(),
                    defs.len(),
                    "BUILTIN_PRESETS の {name}: 値の個数がパラメーターと違う"
                );
                EffectPreset {
                    name: (*name).to_owned(),
                    effect: *effect,
                    params: defs
                        .iter()
                        .zip(values.iter())
                        .map(|(d, v)| d.to_u8(*v))
                        .collect(),
                    mix: 255,
                    master_knob: *master_knob,
                }
            })
            .collect()
    }
}

// ---------- マスターエフェクト（常に1ノブ） ----------

// プロジェクトに保存する。プリセットから作り、中身を写して持つ
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MasterEffect {
    pub name: String,          // 表示名（元のプリセット名）
    pub effect: EffectKind,    // 中身のエフェクト
    pub params: Vec<u8>,       // パラメーターの固定値 0〜255
    pub knob_mode: MasterKnob, // 1ノブが何を動かすか
    pub knob: u8,              // ノブの値 0〜255
    #[serde(default = "default_true")] // 古い project.json（この項目が無い）はオン扱い
    pub enabled: bool, // オン／オフ（オフなら合成で飛ばす。ノブの値は残る）
}

fn default_true() -> bool {
    true
}

impl MasterEffect {
    pub fn from_preset(p: &EffectPreset) -> Self {
        Self {
            name: p.name.clone(),
            effect: p.effect,
            params: p.params.clone(),
            knob_mode: p.master_knob,
            knob: 0,
            enabled: true,
        }
    }

    // GPU に渡す (MIX, パラメーター)
    pub fn resolve(&self) -> (f32, Vec<f32>) {
        let defs = self.effect.def().params;
        let mut values: Vec<f32> = defs
            .iter()
            .zip(&self.params)
            .map(|(d, v)| d.from_u8(*v))
            .collect();
        match self.knob_mode {
            MasterKnob::Mix => (self.knob as f32 / 255.0, values),
            MasterKnob::Param(i) => {
                values[i] = defs[i].from_u8(self.knob);
                (1.0, values)
            }
        }
    }
}

// ============================================================
// 環境設定（PCごと。AppData の settings.json に保存。プロジェクトには入らない）
// ============================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MuteMode {
    #[default]
    StopPlayback, // 再生を止める（デコードも止めて軽くする。解除すると頭から再生）
    HideOnly, // 描画しないだけ（裏で再生は続ける。解除しても途中から）
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)] // 項目が増えても古い settings.json を読めるように
pub struct AppSettings {
    pub output_width: u32, // 出力解像度
    pub output_height: u32,
    pub mute_mode: MuteMode,
    pub effect_presets: Vec<EffectPreset>, // エフェクトのプリセット（トラックに呼び出す／マスターにする）
    pub midi_inputs: Vec<String>,          // 使う MIDI デバイス（ポート名）。複数選べる
    pub midi_bindings: Vec<MidiBinding>,   // MIDI の割り当て（MIDI Learn で作る）
    pub link_enabled: bool,                // Ableton Link に参加するか（次に起動した時もこのまま）
    pub link_quantum: f64,                 // 何拍で1小節か（Link の位相合わせの単位。初期値 4）
    pub shader_folders: Vec<String>,       // [FX] のシェーダーを探すフォルダ（中のフォルダも探す）
    pub shader_max_height: u32,            // [FX] を描く解像度の上限（縦のピクセル数。横は出力の縦横比で決まる）
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            output_width: 1920,
            output_height: 1080,
            mute_mode: MuteMode::default(),
            effect_presets: EffectPreset::builtins(),
            midi_inputs: Vec::new(),
            midi_bindings: Vec::new(),
            link_enabled: false,
            link_quantum: 4.0,
            shader_folders: Vec::new(),
            shader_max_height: 1080,
        }
    }
}

// [FX]（シェーダー）を描く解像度の選択肢（縦のピクセル数）。重いシェーダーは下げると軽くなる
//   （縦が半分で約4倍速い。描いた後で出力の大きさに引き伸ばす）
//   環境設定の shader_max_height が上限、ブロックごとの SlotData.shader_height はその中から選ぶ
pub const SHADER_HEIGHTS: [u32; 7] = [2160, 1440, 1080, 720, 540, 360, 270];

// [FX] を描く大きさ（幅, 高さ）。縦 = min(ブロックの指定, 環境設定の上限, 出力の縦)、横は出力の縦横比
pub fn shader_render_size(output: (u32, u32), max_height: u32, block_height: Option<u32>) -> (u32, u32) {
    let (ow, oh) = (output.0.max(1), output.1.max(1));
    let h = block_height.unwrap_or(u32::MAX).min(max_height).min(oh).max(1);
    let w = ((ow as u64 * h as u64 + oh as u64 / 2) / oh as u64).max(1) as u32;
    (w, h)
}

// ---------- MIDI の割り当て（環境設定に保存） ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MidiKind {
    Cc,   // コントロールチェンジ（つまみ・フェーダー。ボタンが CC のものもある）
    Note, // ノート（パッド・ボタン）
}

// どのデバイスの、どのチャンネルの、どのつまみ／ボタンか
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MidiSource {
    pub device: String, // ポート名（同じ CC 番号でもデバイスが違えば別物）
    pub channel: u8,    // 0〜15（表示は 1〜16）
    pub kind: MidiKind,
    pub number: u8, // CC 番号 / ノート番号
}

impl MidiSource {
    pub fn label(&self) -> String {
        let k = match self.kind {
            MidiKind::Cc => "CC",
            MidiKind::Note => "Note",
        };
        format!("{} ch{} {}{}", self.device, self.channel + 1, k, self.number)
    }

    // 画面に重ねる短い表示（デバイス名なし）
    pub fn short_label(&self) -> String {
        let k = match self.kind {
            MidiKind::Cc => "CC",
            MidiKind::Note => "N",
        };
        format!("{}{}", k, self.number)
    }
}

// MIDI で動かす先。トラック・シーン・Mod・マスターエフェクトは「位置」で指す
//   1つの MidiSource で複数の MidiTarget を動かせる。1つの MidiTarget に MidiSource は1つだけ
//   （環境設定なのでプロジェクトが変わっても同じ位置を動かす。コントローラーの並びと同じ考え方）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MidiTarget {
    Value(ModTarget), // 値で動かすもの（A/B フェーダー、Opacity、マスターOpacity、ブロック切り替え、マスターエフェクトのノブ）
    ModValue(u8),     // マニュアル Mod のつまみ（Mod1 = 0）
    // Mod のアサイン量（アサイン先一覧の左の % = 最小、右の % = 最大）。Mod もアサインも「何番目か」で指す
    ModAssignMin { mod_idx: u8, assign: u8 },
    ModAssignMax { mod_idx: u8, assign: u8 },
    TrackMute { deck: DeckSide, track: u8 },
    TrackSolo { deck: DeckSide, track: u8 },
    Slot { deck: DeckSide, track: u8, slot: u8 }, // ブロックを押す（再生）
    Scene(u8),                                    // シーンタブを押す（左から 0, 1, …）
    Tap,
    MasterEffectOn { slot: u8 }, // マスターエフェクトの ON/OFF
}

impl MidiTarget {
    // ボタン型（押した瞬間に1回動く）か
    pub fn is_button(&self) -> bool {
        !matches!(
            self,
            MidiTarget::Value(_)
                | MidiTarget::ModValue(_)
                | MidiTarget::ModAssignMin { .. }
                | MidiTarget::ModAssignMax { .. }
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MidiBinding {
    pub source: MidiSource,
    pub target: MidiTarget,
}

// MIDI の割り当て先の表示名（MIDI マッピングの一覧用）
pub fn midi_target_label(t: &MidiTarget, master_effects: &[MasterEffect]) -> String {
    let side = |d: &DeckSide| match d {
        DeckSide::A => "A",
        DeckSide::B => "B",
    };
    match t {
        MidiTarget::Value(m) => mod_target_label(m, master_effects),
        MidiTarget::ModValue(i) => format!("Mod{} の値", i + 1),
        MidiTarget::ModAssignMin { mod_idx, assign } => {
            format!("Mod{} アサイン{} の最小", mod_idx + 1, assign + 1)
        }
        MidiTarget::ModAssignMax { mod_idx, assign } => {
            format!("Mod{} アサイン{} の最大", mod_idx + 1, assign + 1)
        }
        MidiTarget::TrackMute { deck, track } => format!("{}-{} Mute", side(deck), track + 1),
        MidiTarget::TrackSolo { deck, track } => format!("{}-{} Solo", side(deck), track + 1),
        MidiTarget::Slot { deck, track, slot } => {
            format!("{}-{} ブロック{}", side(deck), track + 1, slot + 1)
        }
        MidiTarget::Scene(i) => format!("シーン {}", i + 1),
        MidiTarget::Tap => "tap".to_owned(),
        MidiTarget::MasterEffectOn { slot } => match master_effects.get(*slot as usize) {
            Some(fx) => format!("FX {} ON/OFF", fx.name),
            None => format!("FX {} ON/OFF", slot + 1),
        },
    }
}

// ---------- トラックエフェクト（第2段階・複数パラメーター） ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackEffect {
    pub kind: EffectKind,
    pub params: Vec<u8>, // パラメーターの値 0〜255（min〜max に対応）。個数は kind.def().params.len() と同じ
    pub mix: u8,         // 原画とエフェクト後の混ぜ具合 0〜255
}

impl TrackEffect {
    pub fn new(kind: EffectKind) -> Self {
        let def = kind.def();
        Self {
            kind,
            params: def.params.iter().map(|p| p.to_u8(p.default)).collect(),
            mix: 255,
        }
    }

    // プリセットを呼び出す
    pub fn from_preset(p: &EffectPreset) -> Self {
        Self {
            kind: p.effect,
            params: p.params.clone(),
            mix: p.mix,
        }
    }

    // 今の値をプリセットにする（マスターにしたときの1ノブは MIX にしておく。設定画面で変えられる）
    pub fn to_preset(&self, name: &str) -> EffectPreset {
        EffectPreset {
            name: name.to_owned(),
            effect: self.kind,
            params: self.params.clone(),
            mix: self.mix,
            master_knob: MasterKnob::Mix,
        }
    }

    // ノブ番号 → 値 0〜255（params.len() と同じ番号なら MIX。ModTarget::TrackEffect の knob と同じ数え方）
    pub fn knob(&self, knob: usize) -> Option<u8> {
        if knob == self.params.len() { Some(self.mix) } else { self.params.get(knob).copied() }
    }

    pub fn knob_mut(&mut self, knob: usize) -> Option<&mut u8> {
        if knob == self.params.len() { Some(&mut self.mix) } else { self.params.get_mut(knob) }
    }

    // GPU に渡す (MIX, パラメーター)
    pub fn resolve(&self) -> (f32, Vec<f32>) {
        let def = self.kind.def();
        let params = def
            .params
            .iter()
            .zip(&self.params)
            .map(|(p, v)| p.from_u8(*v))
            .collect();
        (self.mix as f32 / 255.0, params)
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
            mods: vec![ModData::new_manual(ModId(1))], // 最初から Mod1 が1つある
            mods_per_scene: false,
            assets: Vec::new(),
            // 最初は組み込みプリセット8種を1スロットずつ並べておく
            master_effects: EffectPreset::builtins()
                .iter()
                .map(MasterEffect::from_preset)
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
            mods: Vec::new(),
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

// Mod の並び（mods）のうち、トラックを並べ替えた Deck へのアサイン先を付け替える
fn remap_track_assigns(mods: &mut [ModData], side: DeckSide, from: usize, to: usize) {
    for a in mods.iter_mut().flat_map(|m| m.assigns.iter_mut()) {
        match &mut a.target {
            ModTarget::TrackOpacity { deck, track }
            | ModTarget::TrackBlock { deck, track }
            | ModTarget::TrackEffect { deck, track, .. }
                if *deck == side =>
            {
                *track = moved_index(*track as usize, from, to) as u8;
            }
            _ => {}
        }
    }
}

impl Project {
    fn active_idx(&self) -> usize {
        self.scenes.iter().position(|s| s.id == self.active_scene).unwrap_or(0)
    }

    // Mod をシーンごとにする／全シーン共通に戻す（設定 → プロジェクト）
    //   オン：今の Mod を全シーンに写す（どのシーンも今と同じところから始まる）
    //   オフ：今の Active シーンの Mod を全シーン共通にする（ほかのシーンの分は捨てる）
    pub fn set_mods_per_scene(&mut self, on: bool) {
        if on == self.mods_per_scene {
            return;
        }
        self.mods_per_scene = on;
        for s in &mut self.scenes {
            s.mods = if on { self.mods.clone() } else { Vec::new() };
        }
    }

    // シーンごとの時、作業中の Mod（self.mods）を Active シーンの SceneData.mods に書き戻す（保存の前に呼ぶ）
    pub fn store_active_mods(&mut self) {
        if self.mods_per_scene {
            let i = self.active_idx();
            self.scenes[i].mods = self.mods.clone();
        }
    }

    // Active シーンを切り替える。シーンごとの時は Mod も入れ替える（前のシーンの分はしまう）
    pub fn switch_active_scene(&mut self, id: SceneId) {
        if id == self.active_scene || !self.scenes.iter().any(|s| s.id == id) {
            return;
        }
        self.store_active_mods();
        self.active_scene = id;
        if self.mods_per_scene {
            let i = self.active_idx();
            self.mods = self.scenes[i].mods.clone();
        }
    }

    // そのシーンのトラックを並べ替えて、Mod のアサイン先（トラック番号）も一緒に付け替える
    //   付け替える Mod：Active のシーン → 作業中の mods。シーンごとで Active 以外 → そのシーンの分。
    //   全シーン共通で Active 以外 → 付け替えない（共通の Mod は Active のトラックを指しているため）
    pub fn move_track(&mut self, scene_idx: usize, side: DeckSide, from: usize, to: usize) {
        if from == to {
            return;
        }
        self.scenes[scene_idx].deck_mut(side).move_track(from, to);
        if let Some(mods) = self.scene_mods_mut(scene_idx) {
            remap_track_assigns(mods, side, from, to);
        }
    }

    // そのシーンのトラックを指している Mod の並び（トラック・トラックエフェクトを変えた時に付け替える物）
    //   Active → 作業中の mods。シーンごとで Active 以外 → そのシーンの分。
    //   全シーン共通で Active 以外 → None（共通の Mod は Active のトラックを指しているので触らない）
    fn scene_mods_mut(&mut self, scene_idx: usize) -> Option<&mut Vec<ModData>> {
        if scene_idx == self.active_idx() {
            Some(&mut self.mods)
        } else if self.mods_per_scene {
            self.scenes.get_mut(scene_idx).map(|s| &mut s.mods)
        } else {
            None
        }
    }

    // 全部の Mod の並び（作業中 ＋ シーンごとにしまってある分）。マスターエフェクトのように全シーン共通の物を付け替える時に使う
    fn all_mods_mut(&mut self) -> impl Iterator<Item = &mut ModData> {
        self.mods.iter_mut().chain(self.scenes.iter_mut().flat_map(|s| s.mods.iter_mut()))
    }

    // マスターエフェクトの i 番と j 番を入れ替える（Mod のアサイン先も付け替える。シーンごとの分も全部）
    pub fn swap_master_effects(&mut self, i: usize, j: usize) {
        self.master_effects.swap(i, j);
        for a in self.all_mods_mut().flat_map(|m| m.assigns.iter_mut()) {
            if let ModTarget::MasterEffect { slot } = &mut a.target {
                if *slot as usize == i {
                    *slot = j as u8;
                } else if *slot as usize == j {
                    *slot = i as u8;
                }
            }
        }
    }

    // マスターエフェクトの i 番を消す（そこへのアサインは外し、後ろの番号は1つ詰める）
    pub fn remove_master_effect(&mut self, i: usize) {
        self.master_effects.remove(i);
        for m in self.all_mods_mut() {
            m.assigns
                .retain(|a| a.target != ModTarget::MasterEffect { slot: i as u8 });
            for a in &mut m.assigns {
                if let ModTarget::MasterEffect { slot } = &mut a.target
                    && *slot as usize > i
                {
                    *slot -= 1;
                }
            }
        }
    }

    // 各 Mod の値（0.0〜1.0）を Active シーンとマスターに書き込む（毎フレーム、合成の前に呼ぶ）
    //   mod_value … Mod 1つの今の値を返す関数（LFO の計算は clock.rs）
    pub fn apply_mods(&mut self, mod_value: impl Fn(&ModData) -> f32) {
        self.apply_mods_except(mod_value, |_| false);
    }

    // apply_mods と同じだが、skip が true のアサイン先には書き込まない
    //   （MIDI で動かしている所。MIDI を Mod より優先する。app.rs の midi_hold）
    pub fn apply_mods_except(&mut self, mod_value: impl Fn(&ModData) -> f32, skip: impl Fn(ModTarget) -> bool) {
        let idx = self
            .scenes
            .iter()
            .position(|s| s.id == self.active_scene)
            .unwrap_or(0);
        let values: Vec<f32> = self.mods.iter().map(&mod_value).collect();
        let assigns: Vec<(ModAssign, f32)> = self
            .mods
            .iter()
            .zip(values)
            .flat_map(|(m, v)| m.assigns.iter().map(move |a| (*a, v)))
            .collect();
        for (a, v) in assigns {
            if !skip(a.target) {
                self.set_target_value(idx, a.target, a.map(v));
            }
        }
    }

    // どれかの Mod がアサインしている所か（MIDI を Mod より優先する時に使う）
    pub fn is_mod_assigned(&self, target: ModTarget) -> bool {
        self.mods.iter().any(|m| m.assigns.iter().any(|a| a.target == target))
    }

    // アサイン先の今の値（0.0〜1.0）。MIDI のソフトテイクオーバーで使う
    //   None = 値が無い（ブロックが選択なし、トラックが無いなど）→ MIDI はすぐ動かしてよい
    pub fn target_value(&self, scene_idx: usize, target: ModTarget) -> Option<f32> {
        let scene = self.scenes.get(scene_idx)?;
        match target {
            ModTarget::Crossfader => Some(scene.crossfader as f32 / 255.0),
            ModTarget::TrackOpacity { deck, track } => {
                scene.deck(deck).tracks.get(track as usize).map(|t| t.opacity)
            }
            ModTarget::MasterOpacity => Some(self.master_opacity),
            ModTarget::TrackBlock { deck, track } => {
                scene.deck(deck).tracks.get(track as usize)?.block_pos
            }
            ModTarget::MasterEffect { slot } => self
                .master_effects
                .get(slot as usize)
                .map(|fx| fx.knob as f32 / 255.0),
            ModTarget::TrackEffect { deck, track, slot, knob } => {
                let fx = scene.deck(deck).tracks.get(track as usize)?.effects.get(slot as usize)?;
                fx.knob(knob as usize).map(|v| v as f32 / 255.0)
            }
            ModTarget::LfoHz(_) => None,
        }
    }

    // アサイン先 1つに値（0.0〜1.0）を書き込む（Mod と MIDI の共通）
    pub fn set_target_value(&mut self, scene_idx: usize, target: ModTarget, x: f32) {
        let x = x.clamp(0.0, 1.0);
        let Some(scene) = self.scenes.get_mut(scene_idx) else {
            return;
        };
        match target {
            ModTarget::Crossfader => scene.crossfader = (x * 255.0).round() as u8,
            ModTarget::TrackOpacity { deck, track } => {
                if let Some(t) = scene.deck_mut(deck).tracks.get_mut(track as usize) {
                    t.opacity = x;
                }
            }
            ModTarget::MasterOpacity => self.master_opacity = x,
            ModTarget::TrackBlock { deck, track } => {
                if let Some(t) = scene.deck_mut(deck).tracks.get_mut(track as usize) {
                    t.block_pos = Some(x);
                }
            }
            ModTarget::MasterEffect { slot } => {
                if let Some(fx) = self.master_effects.get_mut(slot as usize) {
                    fx.knob = (x * 255.0).round() as u8;
                }
            }
            ModTarget::TrackEffect { deck, track, slot, knob } => {
                if let Some(v) = scene
                    .deck_mut(deck)
                    .tracks
                    .get_mut(track as usize)
                    .and_then(|t| t.effects.get_mut(slot as usize))
                    .and_then(|fx| fx.knob_mut(knob as usize))
                {
                    *v = (x * 255.0).round() as u8;
                }
            }
            ModTarget::LfoHz(_) => {} // TODO: LFO 実装時
        }
    }

    // トラックエフェクトの slot 番を消す（そこへの Mod のアサインは外し、後ろの番号は1つ詰める）
    pub fn remove_track_effect(&mut self, scene_idx: usize, side: DeckSide, track: usize, slot: usize) {
        let Some(t) = self.scenes.get_mut(scene_idx).and_then(|s| s.deck_mut(side).tracks.get_mut(track)) else {
            return;
        };
        if slot >= t.effects.len() {
            return;
        }
        t.effects.remove(slot);
        for m in self.scene_mods_mut(scene_idx).into_iter().flatten() {
            m.assigns.retain(|a| {
                !matches!(a.target, ModTarget::TrackEffect { deck, track: tr, slot: s, .. }
                    if deck == side && tr as usize == track && s as usize == slot)
            });
            for a in &mut m.assigns {
                if let ModTarget::TrackEffect { deck, track: tr, slot: s, .. } = &mut a.target
                    && *deck == side
                    && *tr as usize == track
                    && *s as usize > slot
                {
                    *s -= 1;
                }
            }
        }
    }

    // トラックエフェクトの slot 番の種類を替える（MIX はそのまま、パラメーターは初期値）
    //   Mod のアサイン：MIX へのものは残し（番号を付け替える）、パラメーターへのものは外す（中身が別物になるので）
    pub fn replace_track_effect(&mut self, scene_idx: usize, side: DeckSide, track: usize, slot: usize, kind: EffectKind) {
        let Some(fx) = self
            .scenes
            .get_mut(scene_idx)
            .and_then(|s| s.deck_mut(side).tracks.get_mut(track))
            .and_then(|t| t.effects.get_mut(slot))
        else {
            return;
        };
        let old_mix = fx.params.len();
        let mix = fx.mix;
        *fx = TrackEffect { mix, ..TrackEffect::new(kind) };
        let new_mix = fx.params.len() as u8;
        let on_slot = |t: &ModTarget| {
            matches!(t, ModTarget::TrackEffect { deck, track: tr, slot: s, .. }
                if *deck == side && *tr as usize == track && *s as usize == slot)
        };
        for m in self.scene_mods_mut(scene_idx).into_iter().flatten() {
            m.assigns.retain(|a| match a.target {
                ModTarget::TrackEffect { knob, .. } if on_slot(&a.target) => knob as usize == old_mix,
                _ => true,
            });
            for a in &mut m.assigns {
                if on_slot(&a.target)
                    && let ModTarget::TrackEffect { knob, .. } = &mut a.target
                {
                    *knob = new_mix;
                }
            }
        }
    }
}

// アサイン先の表示名（mod パネルの一覧用）
pub fn mod_target_label(t: &ModTarget, master_effects: &[MasterEffect]) -> String {
    let side = |d: &DeckSide| match d {
        DeckSide::A => "A",
        DeckSide::B => "B",
    };
    match t {
        ModTarget::Crossfader => "A/B フェーダー".to_owned(),
        ModTarget::TrackOpacity { deck, track } => format!("{}-{} Opacity", side(deck), track + 1),
        ModTarget::MasterOpacity => "マスターOpacity".to_owned(),
        ModTarget::TrackBlock { deck, track } => format!("{}-{} ブロック", side(deck), track + 1),
        ModTarget::MasterEffect { slot } => match master_effects.get(*slot as usize) {
            Some(fx) => format!("FX {}", fx.name),
            None => format!("FX {}", slot + 1),
        },
        // 名前（エフェクト名・パラメーター名）は Active シーンを見ないと分からないので番号で出す
        ModTarget::TrackEffect {
            deck,
            track,
            slot,
            knob,
        } => {
            format!("{}-{} FX{} p{}", side(deck), track + 1, slot + 1, knob + 1)
        }
        ModTarget::LfoHz(id) => format!("LFO {} の Hz", id.0),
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
            shader_height: None,
            shader_auto: true,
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

#[cfg(test)]
mod tests {
    use super::*;

    // マニュアルの Mod：値を範囲（min〜max）に当てはめてアサイン先を上書きする
    #[test]
    fn manual_mod_overwrites_targets() {
        let mut p = Project::default();
        let m = &mut p.mods[0];
        m.kind = ModKind::Manual { value: 0.5 };
        m.add_assign(ModTarget::Crossfader);
        m.add_assign(ModTarget::MasterOpacity);
        m.add_assign(ModTarget::TrackOpacity {
            deck: DeckSide::B,
            track: 2,
        });
        m.add_assign(ModTarget::MasterEffect { slot: 1 });
        m.add_assign(ModTarget::Crossfader); // 同じものは2つ付かない
        assert_eq!(m.assigns.len(), 4);
        m.assigns[1].min = 1.0; // マスターOpacity は逆向き（1.0 → 0.0）
        m.assigns[1].max = 0.0;
        m.assigns[2].min = 0.2; // 20%〜60%
        m.assigns[2].max = 0.6;

        p.apply_mods(|m| match m.kind {
            ModKind::Manual { value } => value,
            _ => 0.0,
        });
        let s = &p.scenes[0];
        assert_eq!(s.crossfader, 128);
        assert!((p.master_opacity - 0.5).abs() < 1e-6);
        assert!((s.deck_b.tracks[2].opacity - 0.4).abs() < 1e-6);
        assert_eq!(p.master_effects[1].knob, 128);

        // MIDI で動かしている所（skip）には Mod は書かない。ほかの所はいつもどおり
        assert!(p.is_mod_assigned(ModTarget::Crossfader) && !p.is_mod_assigned(ModTarget::MasterEffect { slot: 0 }));
        p.scenes[0].crossfader = 10;
        p.apply_mods_except(
            |m| match m.kind {
                ModKind::Manual { value } => value,
                _ => 0.0,
            },
            |t| t == ModTarget::Crossfader,
        );
        assert_eq!(p.scenes[0].crossfader, 10, "MIDI の値のまま");
        assert!((p.master_opacity - 0.5).abs() < 1e-6);
    }

    // トラックエフェクトのパラメーター・MIX に Mod / MIDI から書き込める。消す・替えるとアサイン先が付いていく
    #[test]
    fn track_effect_targets() {
        let mut p = Project::default();
        let tr = &mut p.scenes[0].deck_a.tracks[2];
        tr.effects.push(TrackEffect::new(EffectKind::Monochrome)); // slot 0：パラメーター1つ
        tr.effects.push(TrackEffect::new(EffectKind::RgbShift)); // slot 1：パラメーター2つ（knob 2 = MIX）
        let fx = |slot, knob| ModTarget::TrackEffect { deck: DeckSide::A, track: 2, slot, knob };

        p.set_target_value(0, fx(1, 2), 0.5); // RgbShift の MIX
        p.set_target_value(0, fx(1, 0), 1.0); // RgbShift のズレ幅
        let rgb = &p.scenes[0].deck_a.tracks[2].effects[1];
        assert_eq!((rgb.mix, rgb.params[0]), (128, 255));
        assert_eq!(p.target_value(0, fx(1, 2)), Some(128.0 / 255.0));
        assert_eq!(p.target_value(0, fx(1, 3)), None); // そんなノブは無い

        // slot 0 を消す → slot 0 へのアサインは外れ、slot 1 へのものは slot 0 に詰まる
        let mut m = ModData::new_manual(ModId(1));
        m.add_assign(fx(0, 0));
        m.add_assign(fx(1, 2));
        p.mods = vec![m];
        p.remove_track_effect(0, DeckSide::A, 2, 0);
        assert_eq!(p.scenes[0].deck_a.tracks[2].effects.len(), 1);
        assert_eq!(p.mods[0].assigns.iter().map(|a| a.target).collect::<Vec<_>>(), vec![fx(0, 2)]);

        // 種類を替える（RgbShift → Monochrome）→ MIX はそのまま、MIX へのアサインは新しい MIX 番号（1）へ
        p.mods[0].add_assign(fx(0, 0)); // パラメーターへのアサインは外れる
        p.replace_track_effect(0, DeckSide::A, 2, 0, EffectKind::Monochrome);
        let mono = &p.scenes[0].deck_a.tracks[2].effects[0];
        assert_eq!((mono.kind, mono.mix, mono.params.len()), (EffectKind::Monochrome, 128, 1));
        assert_eq!(p.mods[0].assigns.iter().map(|a| a.target).collect::<Vec<_>>(), vec![fx(0, 1)]);
    }

    // Mod をシーンごとにする：オンで全シーンに写る → 切り替えるとそのシーンの Mod に入れ替わる → 戻すと元の Mod
    #[test]
    fn mods_per_scene_switch() {
        let mut p = Project::default();
        p.scenes.push(SceneData::new(SceneId(2), "シーン2"));
        let op = |track| ModTarget::TrackOpacity { deck: DeckSide::A, track };
        p.mods[0].add_assign(op(0));

        // 共通（オフ）：切り替えても同じ Mod のまま
        p.switch_active_scene(SceneId(2));
        assert_eq!(p.mods[0].assigns[0].target, op(0));
        p.switch_active_scene(SceneId(1));

        // オン：全シーンに今の Mod が写る
        p.set_mods_per_scene(true);
        assert_eq!(p.scenes[1].mods[0].assigns[0].target, op(0));
        // シーン1 で足したアサインは、シーン2 に切り替えると出てこない
        p.mods[0].add_assign(op(1));
        p.switch_active_scene(SceneId(2));
        assert_eq!(p.mods[0].assigns.len(), 1);
        // シーン1 に戻すと、足したアサインが戻ってくる（切り替えの時にしまってある）
        p.switch_active_scene(SceneId(1));
        assert_eq!(p.mods[0].assigns.len(), 2);

        // 保存の前：作業中の Mod がシーン1 に書き戻される
        p.mods[0].add_assign(op(2));
        p.store_active_mods();
        assert_eq!(p.scenes[0].mods[0].assigns.len(), 3);

        // Active でないシーンのトラックを並べ替えると、そのシーンの Mod だけ付け替わる
        p.move_track(1, DeckSide::A, 0, 3);
        assert_eq!(p.scenes[1].mods[0].assigns[0].target, op(3));
        assert_eq!(p.mods[0].assigns[0].target, op(0)); // シーン1（作業中）はそのまま

        // オフ：出力中のシーン（1）の Mod が共通になり、シーンごとの分は消える
        p.set_mods_per_scene(false);
        assert_eq!(p.mods[0].assigns.len(), 3);
        assert!(p.scenes.iter().all(|s| s.mods.is_empty()));
    }

    // マスターエフェクトを並べ替え・削除すると、アサイン先の番号も付いていく
    #[test]
    fn master_effect_reorder_keeps_assigns() {
        let mut p = Project::default();
        p.mods[0].add_assign(ModTarget::MasterEffect { slot: 0 });
        p.mods[0].add_assign(ModTarget::MasterEffect { slot: 3 });
        p.swap_master_effects(0, 1);
        assert_eq!(
            p.mods[0].assigns[0].target,
            ModTarget::MasterEffect { slot: 1 }
        );
        p.remove_master_effect(1); // slot 1（元の 0）を消す → そのアサインは外れ、3 は 2 に詰まる
        assert_eq!(p.mods[0].assigns.len(), 1);
        assert_eq!(
            p.mods[0].assigns[0].target,
            ModTarget::MasterEffect { slot: 2 }
        );
    }
}
