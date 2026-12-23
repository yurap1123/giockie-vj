// UI（操作画面）
//
// 画面のレイアウト
//   上段：出力 / A出力・B出力 / Efect / mod
//   中段：シーンタブ ＋ BPM バー
//   下段：Deck A（8×8）｜縦クロスフェーダー｜Deck B（8×8）
//   右列（上から下まで1本）：そざい setting ＋ そざいパレット ＋ [Go Node]

use crate::function::clock::{BeatClock, ClockEngine};
use crate::function::link::{LinkEngine, LinkStatus};
use crate::function::midi::{MidiEngine, MidiEvent, soft_takeover};
use crate::backend::player::{PlayManager, StandbyResult, start_standby_preload};
use crate::backend::render::{RenderInput, RenderOutputs, VjRenderer};
use crate::backend::types::*;
use eframe::egui;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};

// サイズの目安（見た目調整はここをいじる）
const TOP_HEIGHT: f32 = 230.0;
const PALETTE_WIDTH: f32 = 260.0; // 右列（そざい setting ＋ そざいパレット）の幅
const FADER_WIDTH: f32 = 56.0;
// Deck（1トラック = [LIVE サムネ] [操作カード] [ブロック × n]）
// 大きさは固定。全画面で「縦に約5トラック・横に約5ブロック」見える大きさ。
// ウィンドウを小さくしたら見える数が減ってスクロールになる（サムネは小さくならない）
//   目安：1472×920（2944×1840 の 200% 表示）の全画面で Deck 1つが約 575×550
//   参考画像（2944×1730 の 200% 表示）から測った大きさ。ブロックは 16:9
const LIVE_SIZE: egui::Vec2 = egui::vec2(42.0, 30.0); // 左端：今流れている素材のサムネ（行の上寄せ）
const CARD_SIZE: egui::Vec2 = egui::vec2(112.0, 60.0); // 操作カード（3段：ボタン / Opacity / blend＋鍵）
const BLOCK_SIZE: egui::Vec2 = egui::vec2(82.0, 46.0); // 16:9
const BTN: f32 = 16.0; // S / M / ■ / C / 鍵 ボタンの一辺
const CARD_PAD: f32 = 3.0; // カードの内側の余白
const COL_HEADER_H: f32 = 22.0; // ブロック番号 1 2 3 … の行
const DECK_GAP: f32 = 4.0;
const C_HOLD_SECS: f64 = 0.5; // C ボタンの長押し時間
const SHADER_CELL: egui::Vec2 = egui::vec2(128.0, 72.0); // 設定のシェーダー一覧のサムネ1つ（16:9）
const FULLSCREEN_BORDER_PX: f32 = 8.0; // 全画面出力の白い枠線の太さ（モニターの実ピクセル）

// 配色（UI 全体）
//   角はすべて四角（角丸なし。setup_style でも egui の標準部品の角丸を 0 にしている）
//   色の付く所は彩度と明るさをそろえて抑えめにする（鮮やかな原色は使わない）。
//   基本は「ON = アンバー」「選択 = スチールブルー」の2色。Solo / Mute / Opacity / Link / 警告 / エラーは
//   色味だけ分けて、同じくらいのくすみ具合にしている。新しく色を足す時もこの中から選ぶ
const C_DECK_BG: egui::Color32 = egui::Color32::from_rgb(12, 12, 16);
const C_CARD_BG: egui::Color32 = egui::Color32::from_rgb(18, 18, 22);
const C_CARD_LINE: egui::Color32 = egui::Color32::from_rgb(48, 48, 54);
const C_BLOCK_BG: egui::Color32 = egui::Color32::from_rgb(8, 8, 10);
const C_BTN: egui::Color32 = egui::Color32::from_rgb(52, 52, 56);
const C_ACTIVE: egui::Color32 = egui::Color32::from_rgb(196, 150, 84); // ON・再生中（アンバー）
const C_SELECT: egui::Color32 = egui::Color32::from_rgb(112, 146, 186); // 選択中の枠（スチールブルー）
const C_SELECT_BG: egui::Color32 = egui::Color32::from_rgb(38, 54, 74); // 選択中のタブ・ドロップ先の塗り
const C_OPACITY: egui::Color32 = egui::Color32::from_rgb(120, 152, 130); // Opacity バー（くすんだ緑）
const C_HANDLE_LINE: egui::Color32 = C_ACTIVE; // Opacity のつまみの線
const C_SOLO: egui::Color32 = egui::Color32::from_rgb(186, 164, 92);
const C_MUTE: egui::Color32 = egui::Color32::from_rgb(170, 88, 82);
const C_LINK: egui::Color32 = egui::Color32::from_rgb(98, 150, 166); // Ableton Link 中（拍ランプ・Link ボタン）
const C_WARN: egui::Color32 = egui::Color32::from_rgb(196, 166, 98); // 注意（「入力」「!」の印・↓自動など）
const C_ERROR: egui::Color32 = egui::Color32::from_rgb(186, 96, 90); // エラー（✖ 読めません など）

// egui の標準部品（ボタン・タブ・コンボ・ウィンドウ）の見た目を上の配色に合わせる。起動時に1回（main.rs）
pub fn setup_style(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
        let v = &mut style.visuals;
        let square = egui::CornerRadius::ZERO;
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = square;
            w.expansion = 0.0; // 押した時・乗せた時に膨らまない
        }
        v.window_corner_radius = square;
        v.menu_corner_radius = square;
        v.window_shadow = egui::Shadow::NONE;
        v.popup_shadow = egui::Shadow::NONE;
        v.selection.bg_fill = C_SELECT_BG;
        v.selection.stroke = egui::Stroke::new(1.0, C_SELECT);
        v.hyperlink_color = C_SELECT;
        v.warn_fg_color = C_WARN;
        v.error_fg_color = C_ERROR;
        v.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.5 };
    });
}

pub struct GiockieTestApp {
    // ---- 保存する ----
    pub project: Project,

    // ---- 保存しない（types.rs の Runtime に相当するもの） ----
    pub workspace_dir: PathBuf,
    pub ui_sel: UiSelection,
    pub standby: Option<StandbySlot>,
    pub standby_rx: Option<Receiver<StandbyResult>>,
    pub thumbnails: HashMap<AssetId, egui::TextureHandle>, // 素材サムネイルの置き場
    pub clock: ClockEngine,
    pub beat: BeatClock,
    pub play: PlayManager,                 // Active シーンのプレイヤー群
    pub standby_play: Option<PlayManager>, // Standby で先読み済みのプレイヤー群（S 点灯中だけ Some）
    pub view_scene: Option<SceneId>,       // A/B に出しているシーン（None = Active と同じ）。出力は Active のまま
    pub pending_switch: Option<SceneId>,   // ダブルクリックしたが読み込み中 → 読み込めたら切り替える
    // Standby を A/B に出している時の A出力・B出力モニター（小さい解像度・1秒10枚。update_preview）
    pub preview: Option<VjRenderer>,       // 初めて要る時に作る
    pub preview_outputs: RenderOutputs,    // 出していない時は空
    pub preview_last: f64,                 // 最後に合成した時刻（秒）
    pub settings: AppSettings,             // 環境設定（起動時に settings.json から読む）
    pub settings_open: bool,               // 設定ウィンドウを開いているか
    pub settings_tab: SettingsTab,         // 設定ウィンドウのどのタブを見ているか
    // ---- [FX]（シェーダー） ----
    pub shader_thumbs: Option<ShaderThumbWorker>, // サムネイルを作るスレッド（wgpu が使えない時は None）
    pub shader_lib: Option<Vec<PathBuf>>, // 設定のフォルダにあるシェーダー（None = まだ探していない。フォルダを変えたら探し直す）
    pub shader_lib_thumbs: HashMap<PathBuf, ShaderThumbState>, // 設定の一覧のサムネイル
    pub shader_asset_state: HashMap<AssetId, ShaderThumbState>, // 素材パレットの [FX] のサムネイルの状態（絵は thumbnails）
    // ---- MIDI ----
    pub midi: MidiEngine,
    pub midi_learn: bool, // MIDI Learn 中か（画面がグレーになり、割り当てられる所が光る）
    pub midi_learn_target: Option<MidiTarget>, // MIDI Learn でクリックして選んだ所（次に動かしたつまみを割り当てる）
    pub midi_spots: Vec<(egui::Rect, MidiTarget)>, // このフレームで描いた「MIDI を割り当てられる場所」
    pub midi_button: Option<egui::Rect>,           // [MIDI] ボタンの場所（MIDI Learn 中も押せるように）
    pub midi_held: HashMap<MidiSource, bool>, // ボタンが今押されているか（押した瞬間を見分ける）
    pub midi_last: Option<String>,            // 最後に届いた MIDI（確認用の表示）
    pub midi_values: HashMap<MidiSource, f32>, // つまみの1つ前の位置（ソフトテイクオーバー用）
    pub midi_sent: HashMap<MidiTarget, f32>, // MIDI で最後に書き込んだ値（今の値がこれのまま = つかんだまま）
    // Mod がアサインされている所を MIDI で動かしている間は Mod が書かない（離したと見なしたらパッと Mod に戻す。midi::MidiHold）
    pub midi_hold: HashMap<ModTarget, crate::function::midi::MidiHold>,
    // ---- Ableton Link ----
    pub link: LinkEngine,
    pub link_status: Option<LinkStatus>, // このフレームの Link の状態（オフなら None）
    pub link_bpm: Option<f32>, // 前のフレームで Link から受け取った BPM（BPM 欄が変わったら Link に送る）
    // ---- 全画面出力（保存しない。毎回 設定 > 環境設定 から出す） ----
    pub main_hwnd: isize, // 操作画面（メインウィンドウ）の HWND。モニター一覧で「今の操作画面」を見分ける
    pub fullscreen_out: Option<usize>, // 全画面出力しているモニターの番号（None = 出していない）
    pub fullscreen_border: bool, // 出力の外周に白い枠線を出す（プロジェクターの位置合わせ用）
    // ---- 負荷の表示（出力の右） ----
    pub sysmon: Option<crate::function::sysmon::SysMonitor>, // CPU・RAM・GPU・VRAM（別スレッドで 0.5 秒ごと）
    pub perf: PerfMeter,                           // FPS・遅延（描画側で数える）
    // ---- Efect パネル ----
    pub fx_master: bool,       // true = マスターエフェクトを出す（[M]）、false = 選択中のトラックのエフェクト
    pub track_fx_tab: usize,   // トラックエフェクトのどのタブを開いているか
    pub fx_picker: Option<FxPick>, // エフェクト選択のオーバーレイ（開いている間 Some）
    pub fx_picker_filter: String,  // オーバーレイの絞り込み文字
    // ---- mod ----
    pub mod_tab: usize,      // mod パネルで開いているタブ（Mod1 = 0）
    pub listen: Option<usize>, // Listen 中の Mod の番号（None = Listen していない）
    pub mod_spots: Vec<(egui::Rect, ModTarget)>, // このフレームで描いた「アサインできる場所」
    pub listen_button: Option<egui::Rect>, // Listen ボタンの場所（Listen 中も押せるように）
    pub renderer: Option<VjRenderer>, // GPU 合成（wgpu が使えないときは None で、出力は空）
    pub outputs: RenderOutputs,
    pub status_text: String,
    // D&D の取り込み（別スレッド）の結果受け取り口と、処理中の件数
    pub import_tx: Sender<crate::backend::project::ImportResult>,
    pub import_rx: Receiver<crate::backend::project::ImportResult>,
    pub importing: Vec<PendingImport>, // 取り込み中（素材パレットに「Converting」の四角を出す）
    pub next_import_job: u64,
    pub unconverted: std::collections::HashSet<AssetId>, // HAP に変換できなかった素材（⚠ を付ける）
    // プロジェクトを開いた時の [Vid][Pic] のサムネ作り直し（別スレッド）の受け取り口。
    //   別のプロジェクトを開き直したら差し替える（古いスレッドの結果は届かなくなる）
    pub reload_thumbs_rx: Option<Receiver<(AssetId, crate::backend::types::VideoFrame)>>,
    pub notices: Vec<Notice>, // 画面に出すお知らせ（取り込み失敗・警告など）
}

// 取り込み中の1件（素材パレットの仮の四角）
pub struct PendingImport {
    pub job: u64,
    pub name: String,
    pub kind: AssetKind,
}

// エフェクト選択のオーバーレイで選んだら何をするか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FxPick {
    Add,            // [+]：選択中のトラックの一番右に足す
    Replace(usize), // タブのエフェクト名ボタン：その番号のエフェクトを替える
}

// 出力の右の「FPS: 遅延: CPU: RAM: GPU: VRAM:」。0.5 秒ごとに数え直して文字を作り直す
#[derive(Default)]
pub struct PerfMeter {
    since: f64,   // 数え始めた時刻（秒）
    frames: u32,  // その間に描いたフレーム数
    cpu_sum: f32, // その間の1フレームの処理時間の合計（秒）
    pub text: String,
    pub tooltip: String,
}

impl PerfMeter {
    // 毎フレーム呼ぶ。now = ctx の時刻、cpu = 前のフレームの処理時間（eframe の cpu_usage）
    pub fn tick(&mut self, now: f64, cpu: Option<f32>, sys: Option<&crate::function::sysmon::SysMonitor>) {
        self.frames += 1;
        self.cpu_sum += cpu.unwrap_or(0.0);
        let elapsed = now - self.since;
        if elapsed < crate::function::sysmon::INTERVAL.as_secs_f64() && !self.text.is_empty() {
            return;
        }
        let fps = self.frames as f64 / elapsed.max(1e-6);
        let latency_ms = self.cpu_sum / self.frames as f32 * 1000.0;
        (self.since, self.frames, self.cpu_sum) = (now, 0, 0.0);

        // 出力の幅（320）に入るよう、RAM・VRAM は使用率（%）で出し、GB はホバーの説明に出す
        let os = crate::function::platform::Os::current();
        let stats = sys.and_then(|s| s.latest());
        let s = stats.as_ref();
        let pct = |used: Option<u64>, total: Option<u64>| match (used, total) {
            (Some(u), Some(t)) if t > 0 => format!("{:.0}%", u as f64 / t as f64 * 100.0),
            _ => "-".to_owned(),
        };
        let gb = |used: Option<u64>, total: Option<u64>| match (used, total) {
            (Some(u), Some(t)) => crate::function::sysmon::gb_pair(u, t),
            _ => "-".to_owned(),
        };
        let cpu = s.map_or("-".to_owned(), |s| format!("{:.0}%", s.cpu));
        let (ram_used, ram_total) = (s.map(|s| s.ram_used), s.map(|s| s.ram_total));
        let mut text = format!("FPS: {fps:.0} 遅延: {latency_ms:.1}ms CPU: {cpu} RAM: {}", pct(ram_used, ram_total));
        let mut detail = format!("RAM：{}（PC 全体）", gb(ram_used, ram_total));
        if os.has_gpu_stats() {
            let gpu = s.and_then(|s| s.gpu).map_or("-".to_owned(), |g| format!("{g:.0}%"));
            let (vram_used, vram_total) = (s.and_then(|s| s.vram_used), s.and_then(|s| s.vram_total));
            text += &format!(" GPU: {gpu} VRAM: {}", pct(vram_used, vram_total));
            let name = s.and_then(|s| s.gpu_name.clone()).unwrap_or_else(|| "取得できません".to_owned());
            detail += &format!("\nVRAM：{}（専用ビデオメモリ。PC 全体）\nGPU：{name}", gb(vram_used, vram_total));
        } else {
            detail += &format!("\nGPU / VRAM：{} では表示しません", os.name());
        }
        self.text = text;
        self.tooltip = format!(
            "{detail}\n\n0.5 秒ごとに更新\nFPS：1秒に描いた回数\n遅延：1フレームの処理にかかった時間（このアプリ）\nCPU / RAM / GPU：PC 全体の使用率（GPU は一番忙しいエンジン）"
        );
    }
}

// [FX] のサムネイルの状態
pub enum ShaderThumbState {
    Pending, // 作っている途中
    Ready {
        tex: egui::TextureHandle,
        description: String,
        credit: String,
        has_image_input: bool,
    },
    Failed(String), // 読めない・GPU で通らない（エラーの文章）
}

use crate::backend::shader_lib::{ThumbKey, ThumbWorker as ShaderThumbWorker};

// 設定ウィンドウのタブ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    Environment,   // 環境設定（PCごと）
    Shaders,       // [FX] のシェーダー（PCごと。フォルダと描く解像度。選ぶと素材パレットへ）
    Link,          // Ableton Link / Pioneer Beat Link（PCごと。環境設定に保存）
    Midi,          // MIDI マッピング（PCごと。環境設定に保存）
    MasterEffects, // マスターエフェクト（プロジェクト設定）
    Project,       // プロジェクト設定（Mod をシーンごとにするか など。プロジェクトに保存）
}

// 画面右下に出すお知らせ
pub struct Notice {
    pub title: String,
    pub body: String,
    pub is_error: bool, // true = 取り込めなかった（赤）、false = 取り込めたが注意（黄）
}

impl Default for GiockieTestApp {
    fn default() -> Self {
        // ※アプリ起動時に1回だけ ffmpeg.exe を準備する
        let ffmpeg_status = match crate::backend::player::ensure_ffmpeg() {
            Ok(()) => "Ready".to_owned(),
            Err(e) => format!("ffmpeg を用意できませんでした（動画が再生できません）: {e}"),
        };
        let (import_tx, import_rx) = std::sync::mpsc::channel();
        Self {
            import_tx,
            import_rx,
            importing: Vec::new(),
            next_import_job: 0,
            unconverted: std::collections::HashSet::new(),
            reload_thumbs_rx: None,
            notices: Vec::new(),
            project: Project::default(),
            workspace_dir: crate::backend::project::get_workspace_dir(),
            ui_sel: UiSelection {
                selected_deck: DeckSide::A,
                selected_track: 0,
                selected_slot: 0,
                palette_tab: AssetKind::Hap,
                screen: ScreenMode::Normal,
            },
            standby: None,
            standby_rx: None,
            thumbnails: HashMap::new(),
            clock: ClockEngine::new(),
            beat: BeatClock::default(),
            play: PlayManager::new(),
            standby_play: None,
            view_scene: None,
            pending_switch: None,
            preview: None,
            preview_outputs: RenderOutputs::default(),
            preview_last: f64::NEG_INFINITY,
            settings: crate::backend::settings::load(),
            settings_open: false,
            settings_tab: SettingsTab::Environment,
            shader_thumbs: None, // new() で GPU が分かってから始める
            shader_lib: None,
            shader_lib_thumbs: HashMap::new(),
            shader_asset_state: HashMap::new(),
            midi: MidiEngine::new(),
            midi_learn: false,
            midi_learn_target: None,
            midi_spots: Vec::new(),
            midi_button: None,
            midi_held: HashMap::new(),
            midi_last: None,
            midi_values: HashMap::new(),
            midi_sent: HashMap::new(),
            midi_hold: HashMap::new(),
            link: LinkEngine::default(),
            link_status: None,
            link_bpm: None,
            main_hwnd: 0,
            fullscreen_out: None,
            fullscreen_border: false,
            fx_master: false,
            track_fx_tab: 0,
            fx_picker: None,
            fx_picker_filter: String::new(),
            sysmon: None, // new() で GPU が分かってから始める
            perf: PerfMeter::default(),
            mod_tab: 0,
            listen: None,
            mod_spots: Vec::new(),
            listen_button: None,
            renderer: None,
            outputs: RenderOutputs::default(),
            status_text: ffmpeg_status,
        }
    }
}

// 日本語を表示できるように Windows の日本語フォントを読み込む（起動時に1回だけ呼ぶ）
pub fn setup_japanese_font(ctx: &egui::Context) {
    let Ok(bytes) = std::fs::read("C:/Windows/Fonts/meiryo.ttc") else {
        return; // 見つからなければ標準フォントのまま
    };
    let mut fonts = egui::FontDefinitions::default();
    fonts
        .font_data
        .insert("jp".to_owned(), egui::FontData::from_owned(bytes).into());
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .push("jp".to_owned());
    }
    ctx.set_fonts(fonts);
}

// ============================================================
// 小物
// ============================================================

fn blend_name(b: BlendMode) -> &'static str {
    match b {
        BlendMode::Normal => "normal",
        BlendMode::Add => "add",
        BlendMode::Screen => "screen",
        BlendMode::Multiply => "multiply",
        BlendMode::Lighten => "lighten",
        BlendMode::Overlay => "overlay",
        BlendMode::Difference => "diff",
        BlendMode::Color => "color",
    }
}

const ALL_BLENDS: [BlendMode; 8] = [
    BlendMode::Normal,
    BlendMode::Add,
    BlendMode::Screen,
    BlendMode::Multiply,
    BlendMode::Lighten,
    BlendMode::Overlay,
    BlendMode::Difference,
    BlendMode::Color,
];

fn deck_name(side: DeckSide) -> &'static str {
    match side {
        DeckSide::A => "Deck A",
        DeckSide::B => "Deck B",
    }
}

// 黒い枠＋（あれば）映像。プレビュー・サムネ共通
fn monitor(ui: &mut egui::Ui, size: egui::Vec2, tex: Option<egui::TextureId>, label: &str) {
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
    if let Some(id) = tex {
        egui::Image::new((id, size)).paint_at(ui, rect);
    } else {
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(14.0),
            egui::Color32::GRAY,
        );
    }
}

// - N + の小さいステッパー
fn stepper(ui: &mut egui::Ui, label: &str, value: &mut u8, min: u8, max: u8) {
    ui.label(label);
    if ui.small_button("-").clicked() && *value > min {
        *value -= 1;
    }
    ui.label(value.to_string());
    if ui.small_button("+").clicked() && *value < max {
        *value += 1;
    }
}

// LFO の設定：[波形▼][速さ▼] と、その波形で動かせるノブ（Phase / PW / Curve）、波形の絵
//   pos = 1周のうち今どこにいるか（波形の絵の上の点）
fn lfo_controls(ui: &mut egui::Ui, lfo: &mut LfoSettings, pos: f32) {
    const DIVS: [(BeatDiv, &str); 6] = [
        (BeatDiv::Quarter, "1/4拍"),
        (BeatDiv::Half, "1/2拍"),
        (BeatDiv::One, "1拍"),
        (BeatDiv::Two, "2拍"),
        (BeatDiv::Four, "4拍"),
        (BeatDiv::Eight, "8拍"),
    ];
    let wave = match lfo.source {
        LfoSource::Wave(w) => w,
        LfoSource::Node => Waveform::Sine,
    };
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("lfo_wave")
            .width(62.0)
            .selected_text(wave.name())
            .show_ui(ui, |ui| {
                for w in ALL_WAVEFORMS {
                    if ui.selectable_label(w == wave, w.name()).clicked() {
                        lfo.source = LfoSource::Wave(w);
                    }
                }
            });
        // 速さ：Beat（拍に同期）か Hz
        let rate_text = match lfo.rate {
            LfoRate::Beat(d) => DIVS
                .iter()
                .find(|(x, _)| *x == d)
                .map(|(_, s)| *s)
                .unwrap_or("?")
                .to_owned(),
            LfoRate::Hz(_) => "Hz".to_owned(),
        };
        egui::ComboBox::from_id_salt("lfo_rate")
            .width(56.0)
            .selected_text(rate_text)
            .show_ui(ui, |ui| {
                for (d, s) in DIVS {
                    if ui
                        .selectable_label(lfo.rate == LfoRate::Beat(d), s)
                        .clicked()
                    {
                        lfo.rate = LfoRate::Beat(d);
                    }
                }
                if ui
                    .selectable_label(matches!(lfo.rate, LfoRate::Hz(_)), "Hz")
                    .clicked()
                    && !matches!(lfo.rate, LfoRate::Hz(_))
                {
                    lfo.rate = LfoRate::Hz(1.0);
                }
            });
        if let LfoRate::Hz(hz) = &mut lfo.rate {
            ui.add_sized(
                [62.0, 18.0],
                egui::DragValue::new(hz)
                    .range(0.01..=20.0)
                    .speed(0.01)
                    .suffix("Hz"),
            );
        }
    });

    let knobs = wave.knobs();
    // 数字は幅を固定した欄に出す（「5%」→「100%」で横幅が変わらないように）
    let knob = |ui: &mut egui::Ui, label: &str, v: &mut f32, hover: &str| {
        ui.horizontal(|ui| {
            ui.add_sized(
                [40.0, 16.0],
                egui::Label::new(egui::RichText::new(label).small()),
            );
            ui.spacing_mut().slider_width = 100.0;
            ui.add(egui::Slider::new(v, 0.0..=1.0).show_value(false))
                .on_hover_text(hover);
            ui.add_sized(
                [34.0, 16.0],
                egui::Label::new(
                    egui::RichText::new(format!("{:.0}%", *v * 100.0))
                        .small()
                        .monospace(),
                ),
            );
        });
    };
    if knobs.phase {
        knob(ui, "Phase", &mut lfo.phase, "始まる位置のずらし（1周ぶん）");
    }
    if knobs.pw {
        knob(
            ui,
            "PW",
            &mut lfo.pw,
            "山の幅（リズムは次の音までの間のうちの割合）",
        );
    }
    if knobs.curve {
        knob(
            ui,
            "Curve",
            &mut lfo.curve,
            "山の形：0 = とげ、50% = 三角、75% = なめらか、100% = 四角",
        );
    }

    lfo_graph(ui, lfo, pos);
}

// 波形の絵（1周ぶん）：線の下を上が明るいグラデーションで塗り、今の位置に点を出す
fn lfo_graph(ui: &mut egui::Ui, lfo: &LfoSettings, pos: f32) {
    const LINE: egui::Color32 = C_SELECT;
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), egui::Sense::hover());
    let painter = ui.painter_at(rect.expand(4.0)); // 点がはみ出しても切れないよう少し広く
    painter.rect_filled(rect, 0.0, egui::Color32::from_rgb(30, 30, 34));

    let area = rect.shrink2(egui::vec2(2.0, 4.0));
    let to_screen = |x: f32, y: f32| {
        egui::pos2(
            area.left() + x * area.width(),
            area.bottom() - y * area.height(),
        )
    };
    let n = (area.width() as usize).clamp(32, 400);
    let pts: Vec<egui::Pos2> = (0..=n)
        .map(|i| {
            let x = i as f32 / n as f32;
            to_screen(x, crate::function::clock::lfo_shape(lfo, x))
        })
        .collect();

    // 線の下の塗り（上ほど明るい）
    let top_col = egui::Color32::from_rgba_unmultiplied(74, 98, 128, 150);
    let bottom_col = egui::Color32::from_rgba_unmultiplied(40, 46, 60, 120);
    let mut mesh = egui::Mesh::default();
    for p in &pts {
        let t = ((area.bottom() - p.y) / area.height()).clamp(0.0, 1.0);
        let i = mesh.vertices.len() as u32;
        mesh.colored_vertex(*p, bottom_col.lerp_to_gamma(top_col, t));
        mesh.colored_vertex(egui::pos2(p.x, area.bottom()), bottom_col);
        if i >= 2 {
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i + 1, i);
        }
    }
    painter.add(mesh);
    // 底の線と波形の線
    painter.line_segment(
        [area.left_bottom(), area.right_bottom()],
        egui::Stroke::new(1.0, egui::Color32::from_gray(70)),
    );
    painter.add(egui::Shape::line(pts, egui::Stroke::new(1.5, LINE)));

    // 今の位置の点
    let p = to_screen(pos, crate::function::clock::lfo_shape(lfo, pos));
    painter.circle_filled(p, 4.0, LINE);
    painter.circle_stroke(p, 4.0, egui::Stroke::new(1.0, egui::Color32::WHITE));
}

// Mod の Listen 中・MIDI Learn 中にハイライトする「アサインできる場所」を覚えておく（見えている部分だけ）
fn add_mod_spot<T>(spots: &mut Vec<(egui::Rect, T)>, ui: &egui::Ui, rect: egui::Rect, target: T) {
    let r = rect.intersect(ui.clip_rect());
    if r.is_positive() {
        spots.push((r, target));
    }
}

// spot_overlay でクリックされたもの
struct OverlayClick<T> {
    left: Option<T>,  // 左クリックした場所
    right: Option<T>, // 右クリックした場所
    button: bool,     // トグルボタン（Listen / MIDI）を押した
}

// 画面全体を薄いグレーにして、spots を光らせる（Mod の Listen と MIDI Learn で共通）
//   button   … グレーの上からでも押せるトグルボタンの場所（オレンジの枠を出す）
//   selected … オレンジで塗る場所（MIDI Learn で選んだ所）
//   badge    … 場所の左上に出す小さい文字（MIDI の割り当て済みの CC 番号など）
fn spot_overlay<T: Copy + PartialEq>(
    ctx: &egui::Context,
    id: &str,
    spots: &[(egui::Rect, T)],
    button: Option<egui::Rect>,
    msg: &str,
    selected: Option<T>,
    badge: impl Fn(&T) -> Option<String>,
) -> OverlayClick<T> {
    let screen = ctx.content_rect();
    let mut out = OverlayClick {
        left: None,
        right: None,
        button: false,
    };
    egui::Area::new(egui::Id::NULL.with(id))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
            let painter = ui.painter();
            painter.rect_filled(
                rect,
                0.0,
                egui::Color32::from_rgba_unmultiplied(70, 70, 76, 150),
            );
            // 重なっていたら後に描いた方（= 手前・小さいもの）を優先
            let hit = |p: egui::Pos2| {
                spots
                    .iter()
                    .rev()
                    .find(|(r, _)| r.contains(p))
                    .map(|(r, t)| (*r, *t))
            };
            let hovered = resp.hover_pos().and_then(hit);
            for (r, t) in spots {
                let on = hovered.is_some_and(|(hr, _)| hr == *r);
                let sel = selected == Some(*t);
                let (fill, line) = if sel {
                    (
                        C_ACTIVE.gamma_multiply(0.45),
                        C_ACTIVE,
                    )
                } else {
                    let alpha = if on { 110 } else { 45 };
                    (
                        C_SELECT.gamma_multiply(alpha as f32 / 255.0),
                        C_SELECT,
                    )
                };
                // 部品の輪郭ぴったりに描く（外へ広げない。線は内側に細く）
                painter.rect_filled(*r, 0.0, fill);
                painter.rect_stroke(
                    *r,
                    0.0,
                    egui::Stroke::new(if on || sel { 1.5 } else { 1.0 }, line),
                    egui::StrokeKind::Inside,
                );
                if let Some(text) = badge(t) {
                    let galley = painter.layout_no_wrap(
                        text,
                        egui::FontId::proportional(9.0),
                        egui::Color32::BLACK,
                    );
                    let bg = egui::Rect::from_min_size(r.left_top(), galley.size() + egui::vec2(4.0, 0.0));
                    painter.rect_filled(bg, 0.0, C_WARN);
                    painter.galley(bg.min + egui::vec2(2.0, 0.0), galley, egui::Color32::BLACK);
                }
            }
            if let Some(b) = button {
                painter.rect_stroke(b, 0.0, egui::Stroke::new(1.5, C_ACTIVE), egui::StrokeKind::Inside);
            }
            // 案内（複数行可）
            let pos = egui::pos2(rect.center().x, rect.bottom() - 48.0);
            let galley = painter.layout_no_wrap(
                msg.to_owned(),
                egui::FontId::proportional(15.0),
                egui::Color32::WHITE,
            );
            let bg = egui::Rect::from_center_size(pos, galley.size() + egui::vec2(24.0, 12.0));
            painter.rect_filled(bg, 0.0, egui::Color32::from_black_alpha(200));
            painter.galley(bg.center() - galley.size() / 2.0, galley, egui::Color32::WHITE);

            if hovered.is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let p = resp.interact_pointer_pos();
            if resp.clicked()
                && let Some(p) = p
            {
                if button.is_some_and(|b| b.contains(p)) {
                    out.button = true;
                } else {
                    out.left = hit(p).map(|(_, t)| t);
                }
            }
            if resp.secondary_clicked()
                && let Some(p) = p
            {
                out.right = hit(p).map(|(_, t)| t);
            }
        });
    out
}

// [Link] ボタン（オン中は水色）。BPM の隣
fn link_button(ui: &mut egui::Ui, on: bool) -> egui::Response {
    let (fill, fg) = if on {
        (C_LINK, egui::Color32::BLACK)
    } else {
        (C_BTN, egui::Color32::from_gray(200))
    };
    ui.add(
        egui::Button::new(egui::RichText::new("Link").color(fg))
            .fill(fill)
            .small(),
    )
}

// 角丸の四角いボタン（S / M / ■ / C / 鍵）。on のときは on_color で塗る
fn square_button(
    ui: &mut egui::Ui,
    text: &str,
    size: f32,
    on: bool,
    on_color: egui::Color32,
) -> egui::Response {
    let (fill, fg) = if on {
        (on_color, egui::Color32::BLACK)
    } else {
        (C_BTN, egui::Color32::from_gray(140))
    };
    ui.add_sized(
        [size, size],
        egui::Button::new(
            egui::RichText::new(text)
                .size(size * 0.6)
                .color(fg)
                .strong(),
        )
        .fill(fill)
        .corner_radius(0.0),
    )
}

// C ボタン：C_HOLD_SECS 秒押し続けると true（押している間は下から色が溜まっていく）
fn hold_button(ui: &mut egui::Ui, text: &str, size: f32) -> bool {
    let r = square_button(ui, text, size, false, C_BTN);
    let id = r.id.with("hold_start");
    let now = ui.input(|i| i.time);
    if !r.is_pointer_button_down_on() {
        ui.data_mut(|d| d.remove::<f64>(id));
        return false;
    }
    let start = ui.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || now));
    if start.is_nan() {
        return false; // 発火済み。指を離すまで何もしない
    }
    let t = ((now - start) / C_HOLD_SECS).clamp(0.0, 1.0) as f32;
    let fill = egui::Rect::from_min_max(
        egui::pos2(r.rect.left(), egui::lerp(r.rect.bottom()..=r.rect.top(), t)),
        r.rect.max,
    );
    ui.painter()
        .rect_filled(fill, 0.0, C_MUTE.gamma_multiply(0.6));
    ui.painter().text(
        r.rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(size * 0.6),
        egui::Color32::WHITE,
    );
    if t >= 1.0 {
        ui.data_mut(|d| d.insert_temp(id, f64::NAN));
        return true;
    }
    ui.ctx().request_repaint();
    false
}

// ドラッグ用の「⠿」マーク（フォントに頼らず点で描く）
fn paint_grip(painter: &egui::Painter, pos: egui::Pos2) {
    for row in 0..3 {
        for col in 0..2 {
            let c = pos + egui::vec2(col as f32 * 4.0, row as f32 * 4.0);
            painter.circle_filled(c, 1.2, egui::Color32::from_gray(200));
        }
    }
}

// 鍵のマーク。closed = true で閉じた鍵、false で開いた鍵（つるの右側が外れている）
fn paint_lock_icon(painter: &egui::Painter, c: egui::Pos2, closed: bool) {
    let col = if closed {
        egui::Color32::BLACK
    } else {
        egui::Color32::from_gray(170)
    };
    let stroke = egui::Stroke::new(1.3, col);
    let body = egui::Rect::from_center_size(c + egui::vec2(0.0, 2.0), egui::vec2(8.0, 6.0));
    // つる（半円）。閉じている時は本体の真上、開いている時は左にずらす
    let center = if closed {
        c + egui::vec2(0.0, -1.0)
    } else {
        c + egui::vec2(-0.5, -3.0)
    };
    let pts: Vec<egui::Pos2> = (0..=12)
        .map(|i| {
            let a = std::f32::consts::PI + i as f32 * std::f32::consts::PI / 12.0;
            center + egui::vec2(a.cos(), a.sin()) * 2.8
        })
        .collect();
    painter.add(egui::Shape::line(pts, stroke));
    if closed {
        painter.rect_filled(body, 0.0, col);
    } else {
        painter.rect_stroke(body, 0.0, stroke, egui::StrokeKind::Middle);
        painter.line_segment(
            [c + egui::vec2(-3.3, -3.0), c + egui::vec2(-3.3, -1.0)],
            stroke,
        );
    }
}

// サムネを縦横比を保ったまま枠の中に収めて描く（余白は黒のまま）
fn paint_thumb_fit(ui: &egui::Ui, tex: &egui::TextureHandle, area: egui::Rect) {
    let [w, h] = tex.size();
    if w == 0 || h == 0 {
        return;
    }
    let scale = (area.width() / w as f32).min(area.height() / h as f32);
    let rect = egui::Rect::from_center_size(area.center(), egui::vec2(w as f32, h as f32) * scale);
    egui::Image::new((tex.id(), rect.size()))
        .corner_radius(0.0)
        .paint_at(ui, rect);
}

// [FX] のサムネの枠（作り中は「…」、読めないものは赤の ✖、映像入力ありは右下に「入力」）
fn paint_shader_thumb(ui: &egui::Ui, rect: egui::Rect, state: Option<&ShaderThumbState>) {
    let p = ui.painter();
    p.rect_filled(rect, 0.0, egui::Color32::from_gray(14));
    let font = egui::FontId::proportional(11.0);
    match state {
        Some(ShaderThumbState::Ready { tex, has_image_input, .. }) => {
            paint_thumb_fit(ui, tex, rect);
            if *has_image_input {
                let badge = egui::Rect::from_min_size(rect.right_bottom() - egui::vec2(30.0, 15.0), egui::vec2(28.0, 13.0));
                p.rect_filled(badge, 0.0, C_WARN);
                p.text(badge.center(), egui::Align2::CENTER_CENTER, "入力", egui::FontId::proportional(9.5), egui::Color32::BLACK);
            }
        }
        Some(ShaderThumbState::Failed(_)) => {
            p.text(rect.center(), egui::Align2::CENTER_CENTER, "✖ 読めません", font, C_ERROR);
        }
        _ => {
            let dots = ".".repeat((ui.input(|i| i.time) * 3.0) as usize % 4);
            p.text(rect.center(), egui::Align2::CENTER_CENTER, format!("…{dots}"), font, egui::Color32::from_gray(150));
        }
    }
    p.rect_stroke(rect, 0.0, egui::Stroke::new(1.0, egui::Color32::from_gray(60)), egui::StrokeKind::Inside);
}

// [FX] のサムネにマウスを乗せた時の説明
fn shader_tooltip(name: &str, path: Option<&std::path::Path>, state: Option<&ShaderThumbState>) -> String {
    let mut s = name.to_owned();
    match state {
        Some(ShaderThumbState::Ready { description, credit, has_image_input, .. }) => {
            if !description.is_empty() {
                s += &format!("\n{description}");
            }
            if !credit.is_empty() {
                s += &format!("\n作者: {credit}");
            }
            if *has_image_input {
                s += "\n※映像入力があるシェーダー（今は黒い絵をつなぐので暗く見えることがあります）";
            }
        }
        Some(ShaderThumbState::Failed(e)) => {
            s += "\n✖ このシェーダーは使えません:\n";
            s += &e.lines().take(10).collect::<Vec<_>>().join("\n");
        }
        _ => s += "\n（サムネイルを作っています）",
    }
    if let Some(p) = path {
        s += &format!("\n{}", p.display());
    }
    s
}

// ブロックの左下に素材名を1行で描く（はみ出す分は「…」。サムネの上でも読めるよう黒い帯を敷く）
fn paint_block_name(ui: &egui::Ui, block: egui::Rect, name: &str) {
    let font = egui::FontId::proportional(9.0);
    let max_w = block.width() - 6.0;
    let mut job = egui::text::LayoutJob::single_section(
        name.to_owned(),
        egui::TextFormat::simple(font, egui::Color32::from_gray(220)),
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w);
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let band = egui::Rect::from_min_max(
        egui::pos2(block.left() + 1.0, block.bottom() - galley.size().y - 3.0),
        egui::pos2(block.right() - 1.0, block.bottom() - 1.0),
    );
    let painter = ui.painter_at(block);
    painter.rect_filled(
        band,
        0.0,
        egui::Color32::from_black_alpha(160),
    );
    painter.galley(
        egui::pos2(block.left() + 3.0, band.top() + 1.0),
        galley,
        egui::Color32::WHITE,
    );
}

// トラック並べ替え（六点ドラッグ）の荷物
#[derive(Clone, Copy)]
struct TrackDrag {
    side: DeckSide,
    from: usize,
}

// 緑の Opacity バー。右端の縦長つまみをドラッグ／バーをクリックで値を変える
fn opacity_bar(ui: &mut egui::Ui, value: &mut f32, width: f32, height: f32) -> egui::Response {
    let bar_h = (height * 0.55).round();
    let handle = egui::vec2(height * 0.85, height);
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(width, handle.y), egui::Sense::click_and_drag());

    // つまみの中心が動ける範囲
    let x_min = rect.left() + handle.x / 2.0;
    let x_max = rect.right() - handle.x / 2.0;
    if ui.is_enabled()
        && let Some(p) = resp.interact_pointer_pos()
        && (resp.dragged() || resp.clicked())
    {
        *value = ((p.x - x_min) / (x_max - x_min)).clamp(0.0, 1.0);
    }
    let v = value.clamp(0.0, 1.0);
    let hx = egui::lerp(x_min..=x_max, v);

    let painter = ui.painter();
    let bar = egui::Rect::from_min_max(
        egui::pos2(rect.left(), rect.center().y - bar_h / 2.0),
        egui::pos2(rect.right() - handle.x / 2.0, rect.center().y + bar_h / 2.0),
    );
    painter.rect_filled(bar, 0.0, egui::Color32::from_gray(40));
    let filled =
        egui::Rect::from_min_max(bar.min, egui::pos2(hx.max(bar.left() + bar_h), bar.max.y));
    painter.rect_filled(filled, 0.0, C_OPACITY);
    // 目盛り
    let tick = egui::Stroke::new(1.0, egui::Color32::from_black_alpha(40));
    for i in 1..10 {
        let x = egui::lerp(bar.left()..=bar.right(), i as f32 / 10.0);
        if x < filled.right() {
            painter.line_segment(
                [
                    egui::pos2(x, bar.top() + 2.0),
                    egui::pos2(x, bar.bottom() - 2.0),
                ],
                tick,
            );
        }
    }
    // つまみ
    let h_rect = egui::Rect::from_center_size(egui::pos2(hx, rect.center().y), handle);
    painter.rect_filled(h_rect, 0.0, egui::Color32::from_rgb(44, 42, 56));
    painter.rect_stroke(
        h_rect,
        0.0,
        egui::Stroke::new(1.0, egui::Color32::from_gray(80)),
        egui::StrokeKind::Inside,
    );
    let inset = handle.x * 0.25;
    painter.line_segment(
        [
            egui::pos2(h_rect.left() + inset, h_rect.center().y),
            egui::pos2(h_rect.right() - inset, h_rect.center().y),
        ],
        egui::Stroke::new(2.0, C_HANDLE_LINE),
    );

    resp.on_hover_text(format!("Opacity {:.0}%", v * 100.0))
}

// プレイヤー群を別スレッドで捨てる（Drop は ffmpeg の終了を待つので、画面のスレッドでやると切り替えの瞬間に止まる）
fn drop_in_background(play: Option<PlayManager>) {
    if let Some(p) = play {
        std::thread::spawn(move || drop(p));
    }
}

impl GiockieTestApp {
    fn active_index(&self) -> usize {
        self.project
            .scenes
            .iter()
            .position(|s| s.id == self.project.active_scene)
            .unwrap_or(0)
    }

    fn active_scene(&self) -> &SceneData {
        &self.project.scenes[self.active_index()]
    }

    // A/B（Deck・クロスフェーダー・素材セッティング・エフェクト）に出しているシーン
    //   クリックしたシーン（Standby）を出して編集できる。出力・MIDI・Mod は Active のまま
    fn view_index(&self) -> usize {
        self.view_scene
            .and_then(|id| self.project.scenes.iter().position(|s| s.id == id))
            .unwrap_or_else(|| self.active_index())
    }

    // mod パネル・Listen は A/B に出しているシーンの Mod を編集する（シーンの編集画面なので）
    //   Mod がシーンごとで Standby を出している時だけ、その間 project.mods とそのシーンの SceneData.mods を入れ替える。
    //   終わったら戻すので、出力（apply_mods_except）と MIDI はいつも出力中のシーンの Mod を使う
    fn with_view_mods<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let swap = (self.project.mods_per_scene && !self.viewing_active()).then(|| self.view_index());
        if let Some(i) = swap {
            std::mem::swap(&mut self.project.mods, &mut self.project.scenes[i].mods);
        }
        let r = f(self);
        if let Some(i) = swap {
            std::mem::swap(&mut self.project.mods, &mut self.project.scenes[i].mods);
        }
        r
    }

    // A/B に Active を出しているか（false = Standby を出している。プレイヤー・合成は Active のものなので使えない）
    fn viewing_active(&self) -> bool {
        self.view_index() == self.active_index()
    }

    fn asset_name(&self, id: AssetId) -> String {
        self.project
            .assets
            .iter()
            .find(|a| a.id == id)
            .map(|a| {
                std::path::Path::new(&a.source)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| a.source.clone())
            })
            .unwrap_or_default()
    }

    // ============================================================
    // 上段
    // ============================================================

    fn top_area(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_top(|ui| {
            // 出力（マスター）
            ui.vertical(|ui| {
                // 負荷の表示で列が広がらないよう、モニターの幅に固定（入りきらなければ … で切り、全文はホバーで）
                ui.set_max_width(320.0);
                ui.horizontal(|ui| {
                    ui.label("出力");
                    ui.add(egui::Label::new(egui::RichText::new(&self.perf.text).size(9.5).weak()).truncate())
                        .on_hover_text(format!("{}\n\n{}", self.perf.text, self.perf.tooltip));
                });
                monitor(ui, egui::vec2(320.0, 180.0), self.outputs.main, "Main");
                // マスターOpacity（トラックと同じ見た目の横フェーダー。上段の高さに収まる細さ）
                let r = opacity_bar(ui, &mut self.project.master_opacity, 320.0, 10.0)
                    .on_hover_text("マスターOpacity（Main を黒に向かって下げる）");
                add_mod_spot(&mut self.mod_spots, ui, r.rect, ModTarget::MasterOpacity);
                let target = MidiTarget::Value(ModTarget::MasterOpacity);
                add_mod_spot(&mut self.midi_spots, ui, r.rect, target);
            });
            // A出力 / B出力
            //   Standby を A/B に出している時は、そのシーンの小さいプレビュー（update_preview）を出す。見出しは黄色でシーン名付き
            ui.vertical(|ui| {
                let (a, b, label) = if self.viewing_active() {
                    (self.outputs.a_out, self.outputs.b_out, None)
                } else {
                    let name = self.project.scenes[self.view_index()].name.clone();
                    (self.preview_outputs.a_out, self.preview_outputs.b_out, Some(name))
                };
                let head = |ui: &mut egui::Ui, side: &str| match &label {
                    None => {
                        ui.label(format!("{side}出力"));
                    }
                    Some(name) => {
                        ui.colored_label(C_WARN, format!("{side}（{name}）"))
                            .on_hover_text("Standby のシーンのプレビュー（小さい解像度・1秒10枚）。出力には出ていない");
                    }
                };
                head(ui, "A");
                monitor(ui, egui::vec2(144.0, 81.0), a, "A");
                head(ui, "B");
                monitor(ui, egui::vec2(144.0, 81.0), b, "B");
            });
            ui.separator();
            self.effect_panel(ui);
            ui.separator();
            self.with_view_mods(|s| s.mod_panel(ui));
        });
    }

    // Efect：選択中のトラックのエフェクト（タブ）と、[M] で切り替えるマスターエフェクト（ワンノブの一覧）
    fn effect_panel(&mut self, ui: &mut egui::Ui) {
        ui.vertical(|ui| {
            ui.set_width(260.0);
            ui.horizontal(|ui| {
                let sel = &self.ui_sel;
                let side = if sel.selected_deck == DeckSide::A { "A" } else { "B" };
                let title = if self.fx_master {
                    "Efect（Master）".to_owned()
                } else {
                    format!("Efect（{side}-{}）", sel.selected_track + 1)
                };
                ui.strong(title);
                // [M]：マスターエフェクトと選択中のトラックのエフェクトを切り替える
                let (fill, fg) = if self.fx_master {
                    (C_ACTIVE, egui::Color32::BLACK)
                } else {
                    (C_BTN, egui::Color32::from_gray(200))
                };
                let m = egui::Button::new(egui::RichText::new("M").size(12.0).color(fg).strong())
                    .fill(fill)
                    .corner_radius(0.0);
                if ui
                    .add_sized([22.0, 20.0], m)
                    .on_hover_text("マスターエフェクトを出す（もう一度押すと選択中のトラックに戻る）")
                    .clicked()
                {
                    self.fx_master = !self.fx_master;
                }
                if self.fx_master
                    && ui
                        .small_button("編集")
                        .on_hover_text("設定のマスターエフェクトのタブを開く")
                        .clicked()
                {
                    self.settings_open = true;
                    self.settings_tab = SettingsTab::MasterEffects;
                }
            });
            if self.fx_master {
                self.master_effect_list(ui);
            } else {
                self.track_effect_panel(ui);
            }
        });
    }

    // 選択中のトラックのエフェクト
    //   タブ（左から順にかかる）＋[+]。タブの中身：エフェクト選択ボタン・MIX・×、その下にパラメーターの横フェーダー（ここだけスクロール）
    fn track_effect_panel(&mut self, ui: &mut egui::Ui) {
        let idx = self.view_index();
        let (side, t) = (self.ui_sel.selected_deck, self.ui_sel.selected_track as usize);
        let Some(track) = self.project.scenes[idx].deck(side).tracks.get(t) else { return };
        let locked = track.locked;
        let names: Vec<&'static str> = track.effects.iter().map(|e| e.kind.def().name).collect();

        // ---- タブ：エフェクト名 → … ＋ [+] ----
        ui.horizontal(|ui| {
            let add_w = 22.0;
            egui::ScrollArea::horizontal()
                .id_salt("track_fx_tabs")
                .max_width(ui.available_width() - add_w)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        for (i, name) in names.iter().enumerate() {
                            if i > 0 {
                                ui.label(egui::RichText::new(" → ").size(10.0).weak()); // 左から右へ順にかかる
                            }
                            let on = self.track_fx_tab == i;
                            let (fill, fg) = if on {
                                (C_SELECT_BG, egui::Color32::WHITE)
                            } else {
                                (C_BTN, egui::Color32::from_gray(170))
                            };
                            let tab = egui::Button::new(egui::RichText::new(*name).size(12.0).color(fg))
                                .fill(fill)
                                .corner_radius(0.0)
                                .stroke(egui::Stroke::new(1.0, C_CARD_LINE));
                            if ui.add(tab).on_hover_text("左のタブから順にかかる").clicked() {
                                self.track_fx_tab = i;
                            }
                        }
                    });
                });
            let add = ui.add_enabled(!locked, egui::Button::new("+").small());
            if add.on_hover_text("エフェクトを足す（一番右に入る）").clicked() {
                self.open_fx_picker(FxPick::Add);
            }
        });

        if names.is_empty() {
            ui.weak(if locked { "（ロック中）" } else { "（エフェクトなし。+ で足す）" });
            return;
        }
        self.track_fx_tab = self.track_fx_tab.min(names.len() - 1);
        let slot = self.track_fx_tab;
        let target = |knob: usize| ModTarget::TrackEffect {
            deck: side,
            track: t as u8,
            slot: slot as u8,
            knob: knob as u8,
        };

        let mut remove = false;
        let mut pick = false;
        ui.add_enabled_ui(!locked, |ui| {
            let fx = &mut self.project.scenes[idx].deck_mut(side).tracks[t].effects[slot];
            let def = fx.kind.def();
            ui.spacing_mut().slider_width = 120.0;

            // ---- エフェクト選択・MIX・× ----
            ui.horizontal(|ui| {
                if ui
                    .add_sized([96.0, 20.0], egui::Button::new(format!("{} ▼", def.name)).truncate())
                    .on_hover_text("エフェクトを選び直す（パラメーターは初期値に戻る。MIX はそのまま）")
                    .clicked()
                {
                    pick = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("×").on_hover_text("このエフェクトを外す").clicked() {
                        remove = true;
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.add_sized([70.0, 18.0], egui::Label::new("Mix"));
                let n = fx.params.len();
                let r = ui.add(
                    egui::Slider::new(&mut fx.mix, 0..=255)
                        .custom_formatter(|v, _| format!("{:.0}%", v / 255.0 * 100.0))
                        .custom_parser(|s| s.trim_end_matches('%').trim().parse::<f64>().ok().map(|v| v / 100.0 * 255.0)),
                );
                add_mod_spot(&mut self.mod_spots, ui, r.rect, target(n));
                add_mod_spot(&mut self.midi_spots, ui, r.rect, MidiTarget::Value(target(n)));
            });

            // ---- パラメーターの横フェーダー（ここだけ縦にスクロール。パラメーターが多いエフェクトに備えて） ----
            egui::ScrollArea::vertical()
                .id_salt(("track_fx_params", side, t, slot))
                .max_height(TOP_HEIGHT - 112.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for (k, (p, raw)) in def.params.iter().zip(fx.params.iter_mut()).enumerate() {
                        ui.horizontal(|ui| {
                            ui.add_sized([70.0, 18.0], egui::Label::new(p.label).truncate())
                                .on_hover_text(p.label);
                            let mut v = p.from_u8(*raw);
                            // 値は 0〜255 で保存しているので細かい端数が出る → 範囲に合わせた桁数で見せる
                            let decimals = if p.integer {
                                0
                            } else if p.max - p.min <= 0.1 {
                                3
                            } else if p.max - p.min <= 10.0 {
                                2
                            } else {
                                1
                            };
                            let mut slider = egui::Slider::new(&mut v, p.min..=p.max).fixed_decimals(decimals);
                            if p.integer {
                                slider = slider.integer();
                            }
                            let r = ui.add(slider);
                            if r.changed() {
                                *raw = p.to_u8(v);
                            }
                            add_mod_spot(&mut self.mod_spots, ui, r.rect, target(k));
                            add_mod_spot(&mut self.midi_spots, ui, r.rect, MidiTarget::Value(target(k)));
                        });
                    }
                });
        });
        if pick {
            self.open_fx_picker(FxPick::Replace(slot));
        }
        if remove {
            self.project.remove_track_effect(idx, side, t, slot);
            self.track_fx_tab = slot.saturating_sub(1);
        }
    }

    fn open_fx_picker(&mut self, pick: FxPick) {
        self.fx_picker = Some(pick);
        self.fx_picker_filter.clear();
    }

    // エフェクト選択のオーバーレイ（エフェクトが増えても選べるよう、絞り込み＋並べて表示）
    fn effect_picker(&mut self, ctx: &egui::Context) {
        let Some(pick) = self.fx_picker else { return };
        let mut chosen = None;
        let mut cancel = false;
        let filter = &mut self.fx_picker_filter;
        let modal = egui::Modal::new(egui::Id::new("fx_picker")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.horizontal(|ui| {
                ui.heading(if pick == FxPick::Add { "エフェクトを足す" } else { "エフェクトを選び直す" });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("やめる").clicked() {
                        cancel = true;
                    }
                });
            });
            let search = ui.add(egui::TextEdit::singleline(filter).hint_text("名前で絞り込み").desired_width(f32::INFINITY));
            if ui.memory(|m| m.focused().is_none()) {
                search.request_focus(); // 開いたらすぐ文字を打てる
            }
            ui.add_space(6.0);
            let hits: Vec<&EffectDef> = EFFECT_DEFS
                .iter()
                .filter(|d| filter.is_empty() || d.name.contains(filter.as_str()))
                .collect();
            if hits.is_empty() {
                ui.weak("見つかりません");
            }
            // 中身の高さまでは縮めない（縮むと2段目から切れて見える）。多くなったら 360 でスクロール
            let rows = hits.len().div_ceil(3) as f32;
            egui::ScrollArea::vertical()
                .max_height(360.0)
                .min_scrolled_height((rows * 52.0).min(360.0))
                .show(ui, |ui| {
                egui::Grid::new("fx_picker_grid").spacing([8.0, 8.0]).show(ui, |ui| {
                    for (i, d) in hits.iter().enumerate() {
                        let params: Vec<&str> = d.params.iter().map(|p| p.label).collect();
                        let text = egui::RichText::new(d.name).size(14.0).strong();
                        if ui
                            .add_sized([136.0, 44.0], egui::Button::new(text))
                            .on_hover_text(format!("パラメーター：{}", params.join(" / ")))
                            .clicked()
                        {
                            chosen = Some(d.kind);
                        }
                        if i % 3 == 2 {
                            ui.end_row();
                        }
                    }
                });
            });
            // Enter で一番上を選ぶ
            if ui.input(|i| i.key_pressed(egui::Key::Enter)) && hits.len() == 1 {
                chosen = Some(hits[0].kind);
            }
        });
        if cancel || modal.should_close() {
            self.fx_picker = None;
        }
        let Some(kind) = chosen else { return };
        self.fx_picker = None;
        let idx = self.view_index();
        let (side, t) = (self.ui_sel.selected_deck, self.ui_sel.selected_track as usize);
        match pick {
            FxPick::Add => {
                let effects = &mut self.project.scenes[idx].deck_mut(side).tracks[t].effects;
                effects.push(TrackEffect::new(kind));
                self.track_fx_tab = effects.len() - 1;
            }
            FxPick::Replace(slot) => self.project.replace_track_effect(idx, side, t, slot, kind),
        }
    }

    // マスターエフェクト（ワンノブ）の一覧
    fn master_effect_list(&mut self, ui: &mut egui::Ui) {
        {
            egui::ScrollArea::vertical()
                .id_salt("effects")
                .max_height(TOP_HEIGHT - 30.0)
                .show(ui, |ui| {
                    for (slot, fx) in self.project.master_effects.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.add_sized([90.0, 18.0], egui::Label::new(fx.name.as_str()));
                            let r = ui.add(egui::Slider::new(&mut fx.knob, 0..=255));
                            let target = ModTarget::MasterEffect { slot: slot as u8 };
                            add_mod_spot(&mut self.mod_spots, ui, r.rect, target);
                            add_mod_spot(&mut self.midi_spots, ui, r.rect, MidiTarget::Value(target));
                            // 数字の右：オン／オフ（オフでもノブの値は残る）
                            //   大きさは ON / OFF どちらでも同じ（「OFF」が入る幅に固定）
                            let (text, fill, fg) = if fx.enabled {
                                ("ON", C_ACTIVE, egui::Color32::BLACK)
                            } else {
                                ("OFF", C_BTN, egui::Color32::from_gray(140))
                            };
                            let btn = egui::Button::new(
                                egui::RichText::new(text).size(12.0).color(fg).strong(),
                            )
                            .fill(fill)
                            .corner_radius(0.0);
                            let r = ui
                                .add_sized([38.0, 22.0], btn)
                                .on_hover_text("マスターエフェクトのオン／オフ");
                            if r.clicked() {
                                fx.enabled = !fx.enabled;
                            }
                            let target = MidiTarget::MasterEffectOn { slot: slot as u8 };
                            add_mod_spot(&mut self.midi_spots, ui, r.rect, target);
                        });
                    }
                });
        }
    }

    // mod：Mod1, Mod2 … をタブで切り替え。1つの Mod = 種類（LFO / マニュアル）＋ Listen ＋ アサイン先の一覧
    fn mod_panel(&mut self, ui: &mut egui::Ui) {
        ui.vertical(|ui| {
            ui.set_width(200.0);

            // ---- タブ：Mod1 Mod2 … [+] ----
            ui.horizontal(|ui| {
                let add_w = 22.0;
                egui::ScrollArea::horizontal()
                    .id_salt("mod_tabs")
                    .max_width(ui.available_width() - add_w)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            // タブは間をあけず、角張った形で並べる
                            ui.spacing_mut().item_spacing.x = 0.0;
                            for i in 0..self.project.mods.len() {
                                let on = self.mod_tab == i;
                                let (fill, fg) = if on {
                                    (C_SELECT_BG, egui::Color32::WHITE)
                                } else {
                                    (C_BTN, egui::Color32::from_gray(170))
                                };
                                let tab = egui::Button::new(egui::RichText::new(format!("Mod{}", i + 1)).color(fg))
                                    .fill(fill)
                                    .corner_radius(0.0)
                                    .stroke(egui::Stroke::new(1.0, C_CARD_LINE));
                                if ui.add(tab).clicked() {
                                    self.mod_tab = i;
                                }
                            }
                        });
                    });
                if ui.small_button("+").on_hover_text("Mod を足す").clicked() {
                    let id = ModId(self.project.mods.iter().map(|m| m.id.0).max().unwrap_or(0) + 1);
                    self.project.mods.push(ModData::new_manual(id));
                    self.mod_tab = self.project.mods.len() - 1;
                }
            });

            // シーンごとの時は、どのシーンの Mod かを出す（A/B に出しているシーンの分。Standby の Mod は切り替えるまで動かない）
            if self.project.mods_per_scene {
                let name = &self.project.scenes[self.view_index()].name;
                if self.viewing_active() {
                    ui.weak(format!("{name} の Mod"));
                } else {
                    ui.colored_label(C_WARN, format!("{name} の Mod（切り替えると動く）"));
                }
            }
            if self.project.mods.is_empty() {
                ui.weak("（Mod なし。+ で足す）");
                return;
            }
            self.mod_tab = self.mod_tab.min(self.project.mods.len() - 1);
            let mi = self.mod_tab;
            let labels: Vec<String> = self.project.mods[mi]
                .assigns
                .iter()
                .map(|a| mod_target_label(&a.target, &self.project.master_effects))
                .collect();
            let mut delete_mod = false;
            let time = ui.input(|i| i.time) as f32;

            // タブの下は全部まとめて縦にスクロールできる（上段の高さに収まらないとき）
            let mut remove_assign = None;
            egui::ScrollArea::vertical()
                .id_salt(("mod_body", mi))
                .max_height(TOP_HEIGHT - 44.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
            // ---- 種類・Listen・削除 ----
            ui.horizontal(|ui| {
                let m = &mut self.project.mods[mi];
                let is_lfo = matches!(m.kind, ModKind::Lfo(_));
                egui::ComboBox::from_id_salt("mod_kind")
                    .width(80.0)
                    .selected_text(if is_lfo { "LFO" } else { "マニュアル" })
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(!is_lfo, "マニュアル").clicked() && is_lfo {
                            m.kind = ModKind::Manual { value: 0.0 };
                        }
                        if ui.selectable_label(is_lfo, "LFO").clicked() && !is_lfo {
                            m.kind = ModKind::Lfo(LfoSettings::default());
                        }
                    });

                // Listen（トグル）：押すと画面がグレーになり、アサインできる所をクリックで登録
                let listening = self.listen == Some(mi);
                let (fill, fg) = if listening {
                    (C_ACTIVE, egui::Color32::BLACK)
                } else {
                    (C_BTN, egui::Color32::from_gray(200))
                };
                let btn = egui::Button::new(egui::RichText::new("Listen").size(12.0).color(fg).strong())
                    .fill(fill)
                    .corner_radius(0.0);
                let r = ui.add_sized([56.0, 20.0], btn).on_hover_text(
                    "押すとアサインできる場所が光る。クリックでアサイン、アサイン済みの所をもう一度クリックで外す（Esc かもう一度押すとやめる）",
                );
                self.listen_button = Some(r.rect);
                if r.clicked() {
                    self.listen = if listening { None } else { Some(mi) };
                    self.midi_learn = false; // MIDI Learn とは同時に使わない
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("×").on_hover_text("この Mod を消す").clicked() {
                        delete_mod = true;
                    }
                });
            });

            // ---- 値 ----
            match &mut self.project.mods[mi].kind {
                ModKind::Manual { value } => {
                    let r = ui.add(egui::Slider::new(value, 0.0..=1.0).show_value(true).text("値"));
                    add_mod_spot(&mut self.midi_spots, ui, r.rect, MidiTarget::ModValue(mi as u8));
                }
                ModKind::Lfo(lfo) => {
                    let pos = crate::function::clock::lfo_position(lfo, &self.beat, time);
                    lfo_controls(ui, lfo, pos);
                }
            }

            // ---- アサイン先の一覧：名前 / 最小〜最大 / × ----
            ui.vertical(|ui| {
                    if labels.is_empty() {
                        ui.weak("アサインなし（Listen → クリックで追加）");
                    }
                    let pct = |v: f64, _: std::ops::RangeInclusive<usize>| format!("{:.0}%", v * 100.0);
                    let parse = |s: &str| s.trim_end_matches('%').trim().parse::<f64>().ok().map(|v| v / 100.0);
                    for (k, a) in self.project.mods[mi].assigns.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.add_sized([62.0, 18.0], egui::Label::new(labels[k].as_str()).truncate())
                                .on_hover_text(labels[k].as_str());
                            // 幅を固定（「0%」→「100%」で横幅が変わらないように）
                            let r = ui.add_sized(
                                [40.0, 18.0],
                                egui::DragValue::new(&mut a.min)
                                    .range(0.0..=1.0)
                                    .speed(0.005)
                                    .custom_formatter(pct)
                                    .custom_parser(parse),
                            )
                            .on_hover_text("Mod の値が 0 のとき");
                            let (mod_idx, assign) = (mi as u8, k as u8);
                            add_mod_spot(&mut self.midi_spots, ui, r.rect, MidiTarget::ModAssignMin { mod_idx, assign });
                            ui.label("〜");
                            let r = ui.add_sized(
                                [40.0, 18.0],
                                egui::DragValue::new(&mut a.max)
                                    .range(0.0..=1.0)
                                    .speed(0.005)
                                    .custom_formatter(pct)
                                    .custom_parser(parse),
                            )
                            .on_hover_text("Mod の値が 1 のとき");
                            add_mod_spot(&mut self.midi_spots, ui, r.rect, MidiTarget::ModAssignMax { mod_idx, assign });
                            if ui.small_button("×").on_hover_text("アサインを外す").clicked() {
                                remove_assign = Some(k);
                            }
                        });
                    }
                });
                });
            if let Some(k) = remove_assign {
                self.project.mods[mi].assigns.remove(k);
            }
            if delete_mod {
                self.project.mods.remove(mi);
                self.listen = None;
                self.mod_tab = mi.saturating_sub(1);
            }
        });
    }

    // Listen 中：画面全体を薄いグレーにして、アサインできる場所を光らせる。クリックでアサインして終了
    fn listen_overlay(&mut self, ctx: &egui::Context) {
        let Some(mi) = self.listen else { return };
        if mi >= self.project.mods.len() || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.listen = None;
            return;
        }
        let spots = std::mem::take(&mut self.mod_spots);
        let msg = format!(
            "Mod{} の Listen 中：光っている所をクリックでアサイン／もう一度クリックで外す（Esc でやめる）",
            mi + 1
        );
        // この Mod がアサイン済みの所には「アサイン中」の札を出す
        let assigned: Vec<ModTarget> = self.project.mods[mi].assigns.iter().map(|a| a.target).collect();
        let click = spot_overlay(
            ctx,
            "mod_listen_overlay",
            &spots,
            self.listen_button,
            &msg,
            None,
            |t| assigned.contains(t).then(|| "アサイン中".to_owned()),
        );
        if click.button {
            self.listen = None;
        }
        if let Some(t) = click.left {
            // 2回目（アサイン済みの所）をクリック → アサインを外す（Mod で動くのが止まる）
            let m = &mut self.project.mods[mi];
            if let Some(k) = m.assigns.iter().position(|a| a.target == t) {
                m.assigns.remove(k);
            } else {
                m.add_assign(t);
            }
            self.listen = None; // アサイン／解除したら Listen 終了
        }
    }

    // MIDI Learn 中：光っている所をクリックで選ぶ → コントローラーを動かすと割り当て（続けて何個でも）
    //   右クリックでその場所の割り当てを外す。Esc は「選び直し」→ もう一度で終了。[MIDI] でも終了
    fn midi_overlay(&mut self, ctx: &egui::Context) {
        if !self.midi_learn {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.midi_learn_target.take().is_none() {
                self.midi_learn = false;
                return;
            }
        }
        let spots = std::mem::take(&mut self.midi_spots);
        let any_device = self.settings.midi_inputs.iter().any(|d| self.midi.is_connected(d));
        let mut msg = match self.midi_learn_target {
            Some(t) => format!(
                "「{}」：コントローラーのつまみ／ボタンを動かすと割り当て（Esc で選び直し）",
                midi_target_label(&t, &self.project.master_effects)
            ),
            None => "MIDI Learn：割り当てたい所をクリック → コントローラーを動かす\n\
                     1つのつまみで何か所でも動かせる ／ 右クリックで割り当てを外す ／ [MIDI] か Esc で終了"
                .to_owned(),
        };
        if !any_device {
            msg.push_str("\n⚠ MIDI デバイスがつながっていません（設定 → 環境設定 で選ぶ）");
        } else if let Some(last) = &self.midi_last {
            msg.push_str(&format!("\n最後に届いた MIDI：{last}"));
        }
        let bindings = &self.settings.midi_bindings;
        let badge = |t: &MidiTarget| {
            let v: Vec<String> = bindings
                .iter()
                .filter(|b| b.target == *t)
                .map(|b| b.source.short_label())
                .collect();
            (!v.is_empty()).then(|| v.join(","))
        };
        let click = spot_overlay(
            ctx,
            "midi_learn_overlay",
            &spots,
            self.midi_button,
            &msg,
            self.midi_learn_target,
            badge,
        );
        if click.button {
            self.midi_learn = false;
            self.midi_learn_target = None;
        }
        if let Some(t) = click.left {
            self.midi_learn_target = Some(t);
        }
        if let Some(t) = click.right {
            self.settings.midi_bindings.retain(|b| b.target != t);
            self.save_settings();
        }
    }

    // 届いた MIDI を処理する（毎フレーム、Mod より先に呼ぶ）
    //   Mod がアサインされている所も MIDI が勝つ：動かしている間は Mod が書かない（midi_hold。離したらパッと戻す）
    //   now … 今の時刻（ui の time。秒）
    fn handle_midi(&mut self, now: f64) {
        for ev in self.midi.poll() {
            // ボタンの「押した瞬間」（押しっぱなし・離した時は動かさない）
            let was_on = self
                .midi_held
                .insert(ev.source.clone(), ev.on)
                .unwrap_or(false);
            let pressed = ev.on && !was_on;
            let prev_value = self.midi_values.insert(ev.source.clone(), ev.value);
            self.midi_last = Some(ev.source.label());

            // MIDI Learn で場所を選んでいる → 割り当てる（ノートは離した時のメッセージでは割り当てない）
            if self.midi_learn
                && let Some(target) = self.midi_learn_target
            {
                if ev.source.kind == MidiKind::Note && !ev.on {
                    continue;
                }
                // 1つのつまみで何か所でも動かせる。1か所には1つだけ（もう割り当てがあれば新しいつまみに付け替える）
                match self.settings.midi_bindings.iter_mut().find(|b| b.target == target) {
                    Some(b) if b.source == ev.source => {} // 同じ割り当て済み
                    Some(b) => {
                        b.source = ev.source.clone();
                        self.save_settings();
                    }
                    None => {
                        self.settings.midi_bindings.push(MidiBinding {
                            source: ev.source.clone(),
                            target,
                        });
                        self.save_settings();
                    }
                }
                self.midi_learn_target = None;
                continue;
            }

            let targets: Vec<MidiTarget> = self
                .settings
                .midi_bindings
                .iter()
                .filter(|b| b.source == ev.source)
                .map(|b| b.target)
                .collect();
            for t in targets {
                self.apply_midi(t, &ev, pressed, prev_value, now);
            }
        }
    }

    // MIDI 1つ分を割り当て先に反映（ロック中のトラックは動かさない）
    //   値で動かすもの（CC）はソフトテイクオーバー：画面の値と同じ位置まで来てから動かし始める
    fn apply_midi(
        &mut self,
        target: MidiTarget,
        ev: &MidiEvent,
        pressed: bool,
        prev_value: Option<f32>,
        now: f64,
    ) {
        let idx = self.active_index();
        let locked = |p: &Project, deck: DeckSide, track: u8| {
            p.scenes[idx]
                .deck(deck)
                .tracks
                .get(track as usize)
                .is_none_or(|t| t.locked)
        };
        match target {
            MidiTarget::Value(m) => {
                if let ModTarget::TrackOpacity { deck, track } | ModTarget::TrackBlock { deck, track } =
                    m
                    && locked(&self.project, deck, track)
                {
                    return;
                }
                // Mod が動かしている所は、つまみの位置にすぐ合わせる（ソフトテイクオーバーを待つと、
                //   Mod で値が動き続けるのでいつまでもつかめない）。その後しばらく Mod を止める
                let mod_driven = self.project.is_mod_assigned(m);
                let cur = self.project.target_value(idx, m);
                if !mod_driven && !self.takeover(target, cur, ev, prev_value) {
                    return;
                }
                if mod_driven {
                    self.midi_hold
                        .entry(m)
                        .and_modify(|h| h.touch(now))
                        .or_insert_with(|| crate::function::midi::MidiHold::new(now));
                }
                self.project.set_target_value(idx, m, ev.value);
                if let Some(v) = self.project.target_value(idx, m) {
                    self.midi_sent.insert(target, v); // 書いた後の値（u8 に丸めた値）を覚える
                }
            }
            MidiTarget::ModValue(i) => {
                let cur = match self.project.mods.get(i as usize).map(|m| &m.kind) {
                    Some(ModKind::Manual { value }) => *value,
                    _ => return,
                };
                if !self.takeover(target, Some(cur), ev, prev_value) {
                    return;
                }
                if let Some(ModKind::Manual { value }) =
                    self.project.mods.get_mut(i as usize).map(|m| &mut m.kind)
                {
                    *value = ev.value;
                    self.midi_sent.insert(target, ev.value);
                }
            }
            // Mod のアサイン量（最小／最大）。ソフトテイクオーバーあり
            MidiTarget::ModAssignMin { mod_idx, assign } | MidiTarget::ModAssignMax { mod_idx, assign } => {
                let is_min = matches!(target, MidiTarget::ModAssignMin { .. });
                let Some(a) = self
                    .project
                    .mods
                    .get(mod_idx as usize)
                    .and_then(|m| m.assigns.get(assign as usize))
                else {
                    return;
                };
                let cur = if is_min { a.min } else { a.max };
                if !self.takeover(target, Some(cur), ev, prev_value) {
                    return;
                }
                if let Some(a) = self
                    .project
                    .mods
                    .get_mut(mod_idx as usize)
                    .and_then(|m| m.assigns.get_mut(assign as usize))
                {
                    if is_min {
                        a.min = ev.value;
                    } else {
                        a.max = ev.value;
                    }
                    self.midi_sent.insert(target, ev.value);
                }
            }
            _ if !pressed => {} // ここから下はボタン：押した瞬間だけ
            MidiTarget::TrackMute { deck, track } | MidiTarget::TrackSolo { deck, track } => {
                if locked(&self.project, deck, track) {
                    return;
                }
                let t = &mut self.project.scenes[idx].deck_mut(deck).tracks[track as usize];
                if matches!(target, MidiTarget::TrackMute { .. }) {
                    t.mute = !t.mute;
                } else {
                    t.solo = !t.solo;
                }
            }
            MidiTarget::Slot { deck, track, slot } => {
                if locked(&self.project, deck, track) {
                    return;
                }
                self.project.scenes[idx].deck_mut(deck).tracks[track as usize]
                    .select_slot(slot as usize);
            }
            MidiTarget::Scene(i) => {
                if let Some(id) = self.project.scenes.get(i as usize).map(|s| s.id) {
                    self.on_scene_midi(id);
                }
            }
            MidiTarget::Tap => {
                if let Some(bpm) = self.clock.tap() {
                    self.project.bpm = bpm;
                }
            }
            MidiTarget::MasterEffectOn { slot } => {
                if let Some(fx) = self.project.master_effects.get_mut(slot as usize) {
                    fx.enabled = !fx.enabled;
                }
            }
        }
    }

    // ソフトテイクオーバー（midi::soft_takeover）。ノート（パッド）はつまみではないのですぐ動かす
    fn takeover(
        &self,
        target: MidiTarget,
        current: Option<f32>,
        ev: &MidiEvent,
        prev_value: Option<f32>,
    ) -> bool {
        ev.source.kind == MidiKind::Note
            || soft_takeover(
                current,
                ev.value,
                prev_value,
                self.midi_sent.get(&target).copied(),
            )
    }

    // 環境設定を settings.json に書く（失敗したらお知らせを出す）
    fn save_settings(&mut self) {
        if let Err(e) = crate::backend::settings::save(&self.settings) {
            self.notices.push(Notice {
                title: "環境設定を保存できませんでした".to_owned(),
                body: e,
                is_error: true,
            });
        }
    }

    // そざい setting：選択中のブロックの個別設定
    fn asset_setting_panel(&mut self, ui: &mut egui::Ui) {
        let idx = self.view_index();
        let viewing_active = self.viewing_active();
        let sel = &self.ui_sel;
        let (side, track, slot) = (
            sel.selected_deck,
            sel.selected_track as usize,
            sel.selected_slot as usize,
        );
        let asset_id = self.project.scenes[idx].deck(side).tracks[track].slots[slot].asset_id;
        let asset_name = asset_id.map(|id| self.asset_name(id));
        let is_shader = asset_id
            .is_some_and(|id| self.project.assets.iter().any(|a| a.id == id && a.kind == AssetKind::Shader));
        // [FX] の今の解像度と描画時間（そのブロックが今描かれている時だけ）
        let playing = self.project.scenes[idx].deck(side).tracks[track].active_slot() == Some(slot);
        let shader_status = self
            .renderer
            .as_ref()
            .filter(|_| is_shader && playing && viewing_active) // Standby を出している時は合成していないので無し
            .and_then(|r| r.shader_status(side, track));
        let can_measure = self.renderer.as_ref().is_some_and(|r| r.can_measure_gpu());
        let out = (self.settings.output_width, self.settings.output_height);
        let max_h = self.settings.shader_max_height;

        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.strong("そざい setting");
                // 画面右上：保存 / 開く / 設定ウィンドウ（MIDI と Link は BPM の隣）
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .small_button("設定")
                        .on_hover_text("設定ウィンドウを開く")
                        .clicked()
                    {
                        self.settings_open = true;
                        self.settings_tab = SettingsTab::Environment;
                    }
                    if ui
                        .small_button("開く")
                        .on_hover_text("プロジェクトZIPを読み込む (Ctrl+O)")
                        .clicked()
                    {
                        self.open_project_dialog(&ui.ctx().clone());
                    }
                    if ui
                        .add_enabled(self.importing.is_empty(), egui::Button::new("保存").small())
                        .on_hover_text("プロジェクトをZIP保存する (Ctrl+S)")
                        .clicked()
                    {
                        self.save_project_dialog();
                    }
                });
            });
            ui.weak(format!(
                "{} / track {} / block {}",
                deck_name(side),
                track + 1,
                slot + 1
            ));
            let s = &mut self.project.scenes[idx].deck_mut(side).tracks[track].slots[slot];
            let Some(name) = asset_name else {
                ui.weak("（ブロックが空です）");
                return;
            };
            ui.label(name);
            egui::Grid::new("slot_setting")
                .num_columns(2)
                .show(ui, |ui| {
                    if is_shader {
                        // [FX]：描く解像度（環境設定の上限より上は選べない）と、重い時に自動で落とすか
                        ui.label("解像度");
                        let size_text = |h: Option<u32>| {
                            let (w, h) = shader_render_size(out, max_h, h);
                            format!("{w}×{h}")
                        };
                        // 上限より大きい指定が残っていたら（環境設定で上限を下げた時）上限として見せる
                        let shown = s.shader_height.filter(|&h| h < max_h.min(out.1));
                        egui::ComboBox::from_id_salt("shader_height")
                            .selected_text(match shown {
                                None => format!("{}（上限）", size_text(None)),
                                Some(h) => size_text(Some(h)),
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut s.shader_height, None, format!("{}（上限）", size_text(None)))
                                    .on_hover_text("環境設定の [シェーダー] の「解像度の上限」と同じ");
                                for h in SHADER_HEIGHTS.into_iter().filter(|&h| h < max_h.min(out.1)) {
                                    ui.selectable_value(&mut s.shader_height, Some(h), size_text(Some(h)));
                                }
                            });
                        ui.end_row();

                        ui.label("自動");
                        ui.add_enabled_ui(can_measure, |ui| {
                            ui.checkbox(&mut s.shader_auto, "重い時は解像度を落とす")
                                .on_hover_text(format!(
                                    "GPU で測った 1 フレームの描画時間が、このシェーダーで {}ms 以下・\n\
                                     同時に描いているシェーダー全部で {}ms 以下になるまで、上の解像度から自動で落とす\n\
                                     軽くなれば上の解像度まで戻す",
                                    crate::backend::render::SHADER_BUDGET_MS,
                                    crate::backend::render::SHADER_TOTAL_BUDGET_MS
                                ))
                                .on_disabled_hover_text("この GPU は描画時間を測れないので使えません");
                        });
                        ui.end_row();

                        ui.label("今");
                        match shader_status {
                            Some(st) => {
                                let ms = st.gpu_ms.map(|m| format!(" / {m:.1}ms")).unwrap_or_default();
                                let text = format!("{}×{}{ms}", st.width, st.height);
                                if st.lowered {
                                    ui.colored_label(C_WARN, format!("{text} ↓自動"))
                                        .on_hover_text("重いので、上の解像度から自動で下げています");
                                } else {
                                    ui.label(text);
                                }
                            }
                            None => {
                                ui.weak("（描いていません）");
                            }
                        }
                        ui.end_row();
                    } else {
                        ui.label("速度");
                        ui.add(
                            egui::DragValue::new(&mut s.speed)
                                .speed(0.01)
                                .range(0.0..=8.0),
                        );
                        ui.end_row();

                        ui.label("再生");
                        egui::ComboBox::from_id_salt("play_mode")
                            .selected_text(format!("{:?}", s.play_mode))
                            .show_ui(ui, |ui| {
                                for m in [PlayMode::Loop, PlayMode::PingPong, PlayMode::OneShot] {
                                    ui.selectable_value(&mut s.play_mode, m, format!("{m:?}"));
                                }
                            });
                        ui.end_row();

                        ui.label("素材BPM");
                        let mut has = s.source_bpm.is_some();
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut has, "").changed() {
                                s.source_bpm = has.then_some(120.0);
                            }
                            if let Some(b) = &mut s.source_bpm {
                                ui.add(egui::DragValue::new(b).speed(0.1).range(20.0..=300.0));
                            }
                        });
                        ui.end_row();
                    }

                    let t = &mut s.transform;
                    ui.label("位置");
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut t.pos_x)
                                .speed(0.01)
                                .range(-1.0..=1.0),
                        );
                        ui.add(
                            egui::DragValue::new(&mut t.pos_y)
                                .speed(0.01)
                                .range(-1.0..=1.0),
                        );
                    });
                    ui.end_row();
                    ui.label("拡大/回転");
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut t.scale)
                                .speed(0.01)
                                .range(0.0..=10.0),
                        );
                        ui.add(
                            egui::DragValue::new(&mut t.rotation)
                                .speed(1.0)
                                .range(0.0..=360.0),
                        );
                    });
                    ui.end_row();
                    ui.label("反転");
                    ui.horizontal(|ui| {
                        ui.toggle_value(&mut t.flip_h, "↔");
                        ui.toggle_value(&mut t.flip_v, "↕");
                    });
                    ui.end_row();
                });
        });
    }

    // ============================================================
    // 中段：シーンタブ ＋ BPM
    // ============================================================

    fn scene_bar(&mut self, ui: &mut egui::Ui) {
        let blink_on = (ui.input(|i| i.time) * 3.0) as i64 % 2 == 0;
        ui.horizontal(|ui| {
            let mut clicked = None;
            let mut double_clicked = None;
            let mut release = false;
            let view_id = self.project.scenes[self.view_index()].id;
            for (si, scene) in self.project.scenes.iter().enumerate() {
                let is_active = scene.id == self.project.active_scene;
                let standby = self.standby.as_ref().filter(|s| s.scene == scene.id);
                let mark = match (is_active, standby.map(|s| &s.phase)) {
                    (true, _) => "■",
                    (_, Some(LoadPhase::Loading)) => {
                        if blink_on { "S" } else { "  " }
                    }
                    (_, Some(LoadPhase::Ready)) => "S",
                    _ => "□",
                };
                // 選択の色 = A/B に出しているシーン。■ = 出力中（Active）、S = Standby
                let r = ui
                    .selectable_label(scene.id == view_id, format!("{mark} {}", scene.name))
                    .on_hover_text(
                        "クリック：A/B に出して Standby に読み込み（出力はそのまま。編集できる）\nダブルクリック：出力を切り替え\n右クリック：Standby 解除",
                    );
                add_mod_spot(&mut self.midi_spots, ui, r.rect, MidiTarget::Scene(si as u8));
                if r.double_clicked() {
                    double_clicked = Some(scene.id);
                } else if r.clicked() {
                    clicked = Some(scene.id);
                }
                if r.secondary_clicked() && standby.is_some() {
                    release = true;
                }
            }
            if ui.button("+").clicked() {
                let id = SceneId(self.project.scenes.iter().map(|s| s.id.0).max().unwrap_or(0) + 1);
                let name = format!("シーン{}", self.project.scenes.len() + 1);
                let mut scene = SceneData::new(id, &name);
                if self.project.mods_per_scene {
                    scene.mods = vec![ModData::new_manual(ModId(1))]; // 新しいプロジェクトと同じく Mod1 だけ
                }
                self.project.scenes.push(scene);
            }
            if release {
                self.release_standby();
            }
            if let Some(id) = clicked {
                self.on_scene_clicked(id);
            }
            if let Some(id) = double_clicked {
                self.on_scene_double_clicked(id);
            }
            // Standby を出している時は、出力しているシーンの名前を出す（編集しても出力は変わらない）
            if view_id != self.project.active_scene {
                let live = &self.active_scene().name;
                ui.colored_label(C_WARN, format!("出力中：{live}"))
                    .on_hover_text("A/B は Standby のシーンを表示中。ダブルクリックで出力に切り替え");
            }

            // 右寄せで BPM バー
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // 拍ランプ：Ableton Link 中は水色で光る
                let lamp = if self.link_status.is_some() { C_LINK } else { C_ACTIVE };
                for i in (0..4u8).rev() {
                    let on = self.beat.beat == i;
                    let color = if on { lamp } else { egui::Color32::DARK_GRAY };
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
                    ui.painter().rect_filled(rect, 0.0, color);
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, (i + 1).to_string(), egui::FontId::proportional(12.0), egui::Color32::BLACK);
                }
                let tap = ui.button("tap");
                add_mod_spot(&mut self.midi_spots, ui, tap.rect, MidiTarget::Tap);
                if tap.clicked()
                    && let Some(bpm) = self.clock.tap()
                {
                    self.project.bpm = bpm;
                }
                ui.add(egui::DragValue::new(&mut self.project.bpm).speed(0.1).range(20.0..=300.0).fixed_decimals(1));
                ui.label("BPM");
                // BPM の隣：Link の設定へのショートカット（オン中は peer の数も出す）
                if let Some(st) = &self.link_status {
                    let unit = if st.peers == 1 { "peer" } else { "peers" };
                    ui.colored_label(C_LINK, format!("{} {unit}", st.peers))
                        .on_hover_text("Ableton Link でつながっている相手の数");
                }
                if link_button(ui, self.link_status.is_some())
                    .on_hover_text("テンポ同期（Ableton Link）の設定を開く")
                    .clicked()
                {
                    self.settings_open = true;
                    self.settings_tab = SettingsTab::Link;
                }
                // MIDI Learn（トグル）：押すと画面がグレーになり、割り当てられる所が光る
                let (fill, fg) = if self.midi_learn {
                    (C_ACTIVE, egui::Color32::BLACK)
                } else {
                    (C_BTN, egui::Color32::from_gray(200))
                };
                let btn = egui::Button::new(egui::RichText::new("MIDI").color(fg))
                    .fill(fill)
                    .small();
                let r = ui.add(btn).on_hover_text(
                    "MIDI Learn：光っている所をクリック → コントローラーを動かすと割り当て\n割り当ての一覧は 設定 → MIDIマッピング",
                );
                self.midi_button = Some(r.rect);
                if r.clicked() {
                    self.midi_learn = !self.midi_learn;
                    self.midi_learn_target = None;
                    self.listen = None; // Mod の Listen とは同時に使わない
                }
            });
        });
    }

    // シーンタブをクリックした時：A/B にそのシーンを出して、Standby に裏読み込み（出力は変えない）
    //   Active のタブ → A/B を Active に戻すだけ（Standby はそのまま）
    //   別のシーンが Standby だった → そちらは解除して、こちらを読み込む
    fn on_scene_clicked(&mut self, id: SceneId) {
        if id == self.project.active_scene {
            self.view_scene = None;
            return;
        }
        self.view_scene = Some(id);
        self.start_standby(id);
    }

    // シーンタブをダブルクリックした時：出力をそのシーンに切り替える
    //   読み込み済み（S 点灯）ならすぐ、読み込み中（S 点滅）なら読み込めたら切り替える
    fn on_scene_double_clicked(&mut self, id: SceneId) {
        if id == self.project.active_scene {
            return;
        }
        self.start_standby(id);
        if self.standby.as_ref().is_some_and(|s| s.scene == id && matches!(s.phase, LoadPhase::Ready)) {
            self.switch_to_standby();
        } else {
            self.pending_switch = Some(id);
            self.status_text = "読み込み中…読み込めたら切り替えます".to_owned();
        }
    }

    // MIDI のシーンボタン（パッドを1回押す操作なので、前と同じ2段階）：
    //   1回目で Standby に読み込み、S 点灯中にもう一度押すと切り替え。A/B の表示は変えない
    fn on_scene_midi(&mut self, id: SceneId) {
        if id == self.project.active_scene {
            return;
        }
        if self.standby.as_ref().is_some_and(|s| s.scene == id && matches!(s.phase, LoadPhase::Ready)) {
            self.switch_to_standby();
        } else {
            self.start_standby(id);
        }
    }

    // そのシーンを Standby に裏読み込み（S 点滅）。もう読み込んでいれば何もしない
    fn start_standby(&mut self, id: SceneId) {
        if self.standby.as_ref().is_some_and(|s| s.scene == id) {
            return;
        }
        let Some(scene) = self.project.scenes.iter().find(|s| s.id == id).cloned() else {
            return;
        };
        self.release_standby(); // 別のシーンの Standby は解除
        self.standby_rx = Some(start_standby_preload(
            scene,
            self.project.assets.clone(),
            self.workspace_dir.clone(),
        ));
        self.standby = Some(StandbySlot {
            scene: id,
            phase: LoadPhase::Loading,
        });
    }

    // Standby を解除（右クリック・別のシーンを読む時）。A/B に出していたら Active に戻す
    //   プレイヤーを止める（ffmpeg の終了待ち）のは別スレッドで（ここで待つと画面が止まる）
    fn release_standby(&mut self) {
        let Some(s) = self.standby.take() else { return };
        if self.view_scene == Some(s.scene) {
            self.view_scene = None;
        }
        if self.pending_switch == Some(s.scene) {
            self.pending_switch = None;
        }
        self.standby_rx = None; // 読み込み中なら、届いた結果はスレッドの中で捨てられる
        drop_in_background(self.standby_play.take());
    }

    // 読み込み済みの Standby を出力に切り替える
    fn switch_to_standby(&mut self) {
        let Some(s) = self.standby.take() else { return };
        self.project.switch_active_scene(s.scene); // Mod がシーンごとの時は Mod も入れ替わる
        self.view_scene = None; // A/B は新しい Active（= 今まで出していた Standby）
        self.pending_switch = None;
        self.status_text = "シーンを切り替えました".to_owned();
        // 先読みしたプレイヤー群を Active に差し替える。古い方を止める・解放するのは別スレッドで後から
        let old = std::mem::replace(&mut self.play, self.standby_play.take().unwrap_or_default());
        drop_in_background(Some(old));
    }

    fn poll_standby(&mut self) {
        let Some(rx) = &self.standby_rx else { return };
        let Ok(result) = rx.try_recv() else { return };
        self.standby_rx = None;
        match result {
            StandbyResult::Ready { scene, manager } => {
                if let Some(s) = &mut self.standby
                    && s.scene == scene
                {
                    s.phase = LoadPhase::Ready;
                    self.standby_play = Some(manager);
                    if self.pending_switch == Some(scene) {
                        self.switch_to_standby(); // ダブルクリック済み → 読み込めたのでそのまま切り替え
                    }
                } else {
                    drop_in_background(Some(manager));
                }
            }
            StandbyResult::Failed { error, .. } => {
                self.standby = None;
                self.standby_play = None;
                self.view_scene = None;
                self.pending_switch = None;
                self.status_text = format!("Standby 読み込み失敗: {error}");
            }
        }
    }

    // ============================================================
    // 下段：Deck A / クロスフェーダー / Deck B
    // ============================================================

    fn decks_area(&mut self, ui: &mut egui::Ui) {
        let avail = ui.available_size();
        let deck_w = ((avail.x - FADER_WIDTH) / 2.0 - 8.0).max(200.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui(egui::vec2(deck_w, avail.y), |ui| {
                self.deck_panel(ui, DeckSide::A)
            });
            self.crossfader(ui, avail.y);
            ui.allocate_ui(egui::vec2(deck_w, avail.y), |ui| {
                self.deck_panel(ui, DeckSide::B)
            });
        });
    }

    fn crossfader(&mut self, ui: &mut egui::Ui, height: f32) {
        let idx = self.view_index();
        ui.allocate_ui(egui::vec2(FADER_WIDTH, height), |ui| {
            ui.vertical_centered(|ui| {
                ui.strong("A");
                // 縦スライダーは下が最小なので、上 = A（crossfader 0）になるよう反転
                let cf = &mut self.project.scenes[idx].crossfader;
                let mut v = 255 - *cf;
                ui.spacing_mut().slider_width = (height - 60.0).max(80.0);
                let r = ui.add(
                    egui::Slider::new(&mut v, 0..=255)
                        .vertical()
                        .show_value(false),
                );
                if r.changed() {
                    *cf = 255 - v;
                }
                add_mod_spot(&mut self.mod_spots, ui, r.rect, ModTarget::Crossfader);
                let target = MidiTarget::Value(ModTarget::Crossfader);
                add_mod_spot(&mut self.midi_spots, ui, r.rect, target);
                ui.strong("B");
            });
        });
    }

    fn deck_panel(&mut self, ui: &mut egui::Ui, side: DeckSide) {
        let idx = self.view_index();
        let visible: Vec<bool> = (0..TRACKS_PER_DECK)
            .map(|t| self.project.scenes[idx].is_track_visible(side, t))
            .collect();

        egui::Frame::new()
            .fill(C_DECK_BG)
            .stroke(egui::Stroke::new(1.0, C_CARD_LINE))
            .corner_radius(0.0)
            .inner_margin(6.0)
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                // 親が横並び（horizontal_top）なので、Deck の中は縦に積む
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(DECK_GAP, DECK_GAP);
                    let scene = &mut self.project.scenes[idx];

                    // ---- 「DECK A」バッジ ＋ track / block の数 ----
                    ui.horizontal(|ui| {
                        let title = match side {
                            DeckSide::A => "D E C K  A",
                            DeckSide::B => "D E C K  B",
                        };
                        egui::Frame::new()
                            .fill(egui::Color32::from_rgb(28, 30, 38))
                            .corner_radius(0.0)
                            .inner_margin(egui::Margin::symmetric(6, 1))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(title)
                                        .monospace()
                                        .strong()
                                        .size(11.0)
                                        .color(egui::Color32::from_rgb(200, 215, 235)),
                                );
                            });
                        ui.add_space(12.0);
                        ui.spacing_mut().item_spacing.x = 4.0;
                        stepper(
                            ui,
                            "track",
                            &mut scene.visible_tracks,
                            1,
                            TRACKS_PER_DECK as u8,
                        );
                        ui.add_space(8.0);
                        stepper(
                            ui,
                            "block",
                            &mut scene.visible_slots,
                            1,
                            SLOTS_PER_TRACK as u8,
                        );
                    });

                    let n_tracks = scene.visible_tracks as usize;
                    let n_slots = scene.visible_slots as usize;
                    egui::ScrollArea::both()
                        .id_salt(("deck", side))
                        .auto_shrink(false)
                        .show(ui, |ui| {
                            // ---- 見出し行：LIVE ｜ 1 2 3 … ----
                            ui.horizontal(|ui| {
                                let (rect, _) = ui.allocate_exact_size(
                                    egui::vec2(LIVE_SIZE.x + DECK_GAP + CARD_SIZE.x, COL_HEADER_H),
                                    egui::Sense::hover(),
                                );
                                ui.painter().text(
                                    rect.left_center() + egui::vec2(LIVE_SIZE.x / 2.0, 0.0),
                                    egui::Align2::CENTER_CENTER,
                                    "LIVE",
                                    egui::FontId::proportional(10.0),
                                    egui::Color32::from_gray(110),
                                );
                                for s in 0..n_slots {
                                    let (rect, _) = ui.allocate_exact_size(
                                        egui::vec2(BLOCK_SIZE.x, COL_HEADER_H),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(
                                        rect,
                                        0.0,
                                        egui::Color32::from_rgb(36, 36, 40),
                                    );
                                    ui.painter().rect_stroke(
                                        rect,
                                        0.0,
                                        egui::Stroke::new(1.0, C_CARD_LINE),
                                        egui::StrokeKind::Inside,
                                    );
                                    ui.painter().text(
                                        rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        (s + 1).to_string(),
                                        egui::FontId::proportional(11.0),
                                        egui::Color32::from_gray(150),
                                    );
                                }
                            });

                            // ---- トラック1が一番上 ----
                            let mut rows = Vec::with_capacity(n_tracks);
                            for t in 0..n_tracks {
                                rows.push(self.track_row(ui, side, t, visible[t]));
                            }
                            self.track_reorder_drop(ui, side, &rows);
                        });
                });
            });
    }

    // 六点をつかんで上下に動かした時の「落とし先」の表示と、離した時の並べ替え
    fn track_reorder_drop(&mut self, ui: &egui::Ui, side: DeckSide, rows: &[egui::Rect]) {
        let ctx = ui.ctx();
        let Some(drag) = egui::DragAndDrop::payload::<TrackDrag>(ctx) else {
            return;
        };
        if drag.side != side || rows.is_empty() {
            return;
        }
        let Some(pos) = ctx.pointer_latest_pos() else {
            return;
        };
        let area = rows
            .iter()
            .fold(rows[0], |a, r| a.union(*r))
            .expand(DECK_GAP);
        if !area.x_range().contains(pos.x) {
            return;
        }
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);

        // 何番目の隙間に入れるか（0 = トラック1の上）
        let gap = rows.iter().filter(|r| r.center().y < pos.y).count();
        let y = if gap == 0 {
            rows[0].top() - DECK_GAP / 2.0
        } else {
            rows[gap - 1].bottom() + DECK_GAP / 2.0
        };
        ui.painter().with_clip_rect(egui::Rect::EVERYTHING).hline(
            area.x_range(),
            y,
            egui::Stroke::new(3.0, C_SELECT),
        );

        if ctx.input(|i| i.pointer.any_released()) {
            egui::DragAndDrop::clear_payload(ctx);
            let from = drag.from;
            let to = if from < gap { gap - 1 } else { gap };
            if from != to {
                let idx = self.view_index();
                self.project.move_track(idx, side, from, to);
                if self.viewing_active() {
                    self.play.move_track(side, from, to);
                    if let Some(r) = &mut self.renderer {
                        r.move_track(side, from, to);
                    }
                } else if let Some(p) = &mut self.standby_play {
                    p.move_track(side, from, to); // Standby を出している時は先読みのプレイヤーを付け替える
                }
                if self.ui_sel.selected_deck == side {
                    self.ui_sel.selected_track =
                        moved_index(self.ui_sel.selected_track as usize, from, to) as u8;
                }
            }
        }
    }

    // 1トラック分の行を描く。戻り値は行の範囲（並べ替えの落とし先の計算に使う）
    fn track_row(
        &mut self,
        ui: &mut egui::Ui,
        side: DeckSide,
        t: usize,
        visible: bool,
    ) -> egui::Rect {
        let idx = self.view_index();
        let n_slots = self.project.scenes[idx].visible_slots as usize;
        let is_sel_track =
            self.ui_sel.selected_deck == side && self.ui_sel.selected_track as usize == t;
        let locked = self.project.scenes[idx].deck(side).tracks[t].locked;
        let dragging_me = egui::DragAndDrop::payload::<TrackDrag>(ui.ctx())
            .is_some_and(|d| d.side == side && d.from == t);

        // 先に素材名とサムネを集めておく（借用の都合）
        let slot_info: Vec<(Option<AssetId>, String)> = self.project.scenes[idx].deck(side).tracks
            [t]
            .slots
            .iter()
            .map(|s| {
                (
                    s.asset_id,
                    s.asset_id.map(|id| self.asset_name(id)).unwrap_or_default(),
                )
            })
            .collect();
        let active_slot = self.project.scenes[idx].deck(side).tracks[t].active_slot();
        let live_thumb = active_slot
            .and_then(|s| slot_info[s].0)
            .and_then(|id| self.thumbnails.get(&id))
            .cloned();

        let mut select_track = false;
        let mut select_slot = None;
        let mut set_asset: Option<(usize, Option<AssetId>)> = None;
        let mut spots: Vec<(egui::Rect, ModTarget)> = Vec::new(); // Mod のアサインできる場所
        let mut midi: Vec<(egui::Rect, MidiTarget)> = Vec::new(); // MIDI を割り当てられる場所
        let (deck, track_u8) = (side, t as u8);
        let mut blocks_rect = egui::Rect::NOTHING;

        let row = ui.horizontal_top(|ui| {
            if !visible || dragging_me {
                ui.multiply_opacity(0.4); // Mute / Solo で消えている・ドラッグ中のトラックは暗く
            }

            // ---- 左端：LIVE（今流れている素材）＋ 六点 ＋ トラック番号 ----
            let sense = if locked {
                egui::Sense::hover()
            } else {
                egui::Sense::click()
            };
            let (rect, r) = ui.allocate_exact_size(LIVE_SIZE, sense);
            let painter = ui.painter();
            painter.rect_filled(rect, 0.0, egui::Color32::from_rgb(14, 14, 18));
            if let Some(tex) = &live_thumb {
                paint_thumb_fit(ui, tex, rect.shrink(2.0));
            } else {
                painter.text(
                    rect.center() + egui::vec2(6.0, 0.0),
                    egui::Align2::CENTER_CENTER,
                    "-",
                    egui::FontId::proportional(14.0),
                    egui::Color32::from_gray(90),
                );
            }
            let border = if is_sel_track {
                C_SELECT
            } else {
                egui::Color32::from_gray(60)
            };
            painter.rect_stroke(
                rect,
                0.0,
                egui::Stroke::new(if is_sel_track { 2.0 } else { 1.5 }, border),
                egui::StrokeKind::Inside,
            );
            painter.text(
                rect.left_bottom() + egui::vec2(4.0, -6.0),
                egui::Align2::LEFT_CENTER,
                (t + 1).to_string(),
                egui::FontId::proportional(10.0),
                egui::Color32::WHITE,
            );
            if r.clicked() {
                select_track = true;
            }
            // LIVE のサムネ = MIDI のブロック切り替え（つまみで素材を順に切り替える）
            if !locked {
                let target = MidiTarget::Value(ModTarget::TrackBlock {
                    deck,
                    track: track_u8,
                });
                add_mod_spot(&mut midi, ui, rect, target);
            }

            // 六点：つかんで上下に動かすとトラックの順番（＝合成の順番）が変わる
            let grip_rect = egui::Rect::from_min_size(
                rect.left_top() + egui::vec2(1.0, 1.0),
                egui::vec2(14.0, 16.0),
            );
            let grip_sense = if locked {
                egui::Sense::hover()
            } else {
                egui::Sense::drag()
            };
            let grip = ui.interact(
                grip_rect,
                ui.scope_id().with(("track_grip", side, t)),
                grip_sense,
            );
            if !locked {
                if grip.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                }
                if grip.drag_started() {
                    egui::DragAndDrop::set_payload(ui.ctx(), TrackDrag { side, from: t });
                }
            }
            paint_grip(ui.painter(), rect.left_top() + egui::vec2(5.0, 5.0));

            // ---- 操作カード（3段） ----
            let track = &mut self.project.scenes[idx].deck_mut(side).tracks[t];
            ui.allocate_ui_with_layout(CARD_SIZE, egui::Layout::top_down(egui::Align::Min), |ui| {
                egui::Frame::new()
                    .fill(C_CARD_BG)
                    .stroke(egui::Stroke::new(
                        1.0,
                        if is_sel_track { C_SELECT } else { C_CARD_LINE },
                    ))
                    .corner_radius(0.0)
                    .inner_margin(CARD_PAD)
                    .show(ui, |ui| {
                        ui.set_width(CARD_SIZE.x - CARD_PAD * 2.0 - 2.0);
                        ui.set_height(CARD_SIZE.y - CARD_PAD * 2.0 - 2.0);
                        ui.spacing_mut().item_spacing = egui::vec2(2.0, 2.0);
                        ui.spacing_mut().interact_size.y = BTN;
                        ui.spacing_mut().button_padding = egui::vec2(3.0, 0.0);

                        // 1段目：番号 / S M ■ C
                        ui.horizontal(|ui| {
                            ui.set_height(BTN);
                            ui.add_enabled_ui(!locked, |ui| {
                                let num = ui.add(
                                    egui::Label::new(
                                        egui::RichText::new((t + 1).to_string())
                                            .size(12.0)
                                            .strong()
                                            .color(egui::Color32::from_rgb(110, 120, 140)),
                                    )
                                    .sense(egui::Sense::click()),
                                );
                                if num.clicked() {
                                    select_track = true;
                                }
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.add_enabled_ui(!locked, |ui| {
                                        if hold_button(ui, "C", BTN) {
                                            track.clear_slots();
                                        }
                                        if square_button(ui, "■", BTN, false, C_BTN)
                                            .on_hover_text("選択解除（再生するブロックなし）")
                                            .clicked()
                                        {
                                            track.deselect_slot();
                                        }
                                        let m = square_button(ui, "M", BTN, track.mute, C_MUTE)
                                            .on_hover_text("Mute");
                                        if m.clicked() {
                                            track.mute = !track.mute;
                                        }
                                        let s = square_button(ui, "S", BTN, track.solo, C_SOLO)
                                            .on_hover_text("Solo");
                                        if s.clicked() {
                                            track.solo = !track.solo;
                                        }
                                        if !locked {
                                            let target = MidiTarget::TrackMute {
                                                deck,
                                                track: track_u8,
                                            };
                                            add_mod_spot(&mut midi, ui, m.rect, target);
                                            let target = MidiTarget::TrackSolo {
                                                deck,
                                                track: track_u8,
                                            };
                                            add_mod_spot(&mut midi, ui, s.rect, target);
                                        }
                                    });
                                },
                            );
                        });

                        // 2段目：Opacity
                        ui.add_enabled_ui(!locked, |ui| {
                            let r = opacity_bar(ui, &mut track.opacity, ui.available_width(), BTN);
                            if !locked {
                                let target = ModTarget::TrackOpacity {
                                    deck: side,
                                    track: t as u8,
                                };
                                add_mod_spot(&mut spots, ui, r.rect, target);
                                add_mod_spot(&mut midi, ui, r.rect, MidiTarget::Value(target));
                            }
                        });

                        // 3段目：blend / 鍵
                        ui.horizontal(|ui| {
                            ui.set_height(BTN);
                            ui.add_enabled_ui(!locked, |ui| {
                                ui.style_mut().override_font_id =
                                    Some(egui::FontId::proportional(10.0));
                                egui::ComboBox::from_id_salt(("blend", side, t))
                                    .width(CARD_SIZE.x - CARD_PAD * 2.0 - BTN - 8.0)
                                    .height(240.0)
                                    .selected_text(blend_name(track.blend_mode))
                                    .show_ui(ui, |ui| {
                                        for b in ALL_BLENDS {
                                            ui.selectable_value(
                                                &mut track.blend_mode,
                                                b,
                                                blend_name(b),
                                            );
                                        }
                                    });
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    // 鍵だけはロック中でも押せる
                                    let r = square_button(ui, "", BTN, track.locked, C_SOLO);
                                    paint_lock_icon(ui.painter(), r.rect.center(), track.locked);
                                    let r = r.on_hover_text(if track.locked {
                                        "ロック中（押すと解除）"
                                    } else {
                                        "ロックする"
                                    });
                                    if r.clicked() {
                                        track.locked = !track.locked;
                                    }
                                },
                            );
                        });
                    });
            });

            // ---- 右：ブロック（ロック中は押せない・落とせない） ----
            for (s, (asset, name)) in slot_info.iter().enumerate().take(n_slots) {
                let sense = if locked {
                    egui::Sense::hover()
                } else {
                    egui::Sense::click()
                };
                let (rect, r) = ui.allocate_exact_size(BLOCK_SIZE, sense);
                blocks_rect = blocks_rect.union(rect);
                let is_active = active_slot == Some(s);
                let is_sel = is_sel_track && self.ui_sel.selected_slot as usize == s;
                let hovering_drop = !locked && r.dnd_hover_payload::<AssetId>().is_some();

                let bg = if hovering_drop {
                    C_SELECT_BG
                } else {
                    C_BLOCK_BG
                };
                let painter = ui.painter();
                painter.rect_filled(rect, 0.0, bg);
                if let Some(tex) = asset.and_then(|id| self.thumbnails.get(&id)) {
                    paint_thumb_fit(ui, tex, rect.shrink(3.0));
                }
                if asset.is_some() {
                    // 素材名：左下に1行。長い名前は枠の幅で「…」に切る
                    paint_block_name(ui, rect, name);
                }
                let line = if is_active {
                    egui::Stroke::new(2.0, C_ACTIVE)
                } else if is_sel {
                    egui::Stroke::new(1.5, C_SELECT)
                } else {
                    egui::Stroke::new(1.0, C_CARD_LINE)
                };
                painter.rect_stroke(rect, 0.0, line, egui::StrokeKind::Inside);
                if is_active && is_sel {
                    painter.rect_stroke(
                        rect,
                        0.0,
                        egui::Stroke::new(1.5, C_SELECT),
                        egui::StrokeKind::Outside,
                    );
                }

                if locked {
                    continue;
                }
                // ブロック1つ = MIDI のボタンで再生
                let target = MidiTarget::Slot {
                    deck,
                    track: track_u8,
                    slot: s as u8,
                };
                add_mod_spot(&mut midi, ui, rect, target);

                // 右上の開放ボタン
                if asset.is_some() {
                    let x_rect = egui::Rect::from_min_size(
                        rect.right_top() + egui::vec2(-18.0, 2.0),
                        egui::vec2(16.0, 16.0),
                    );
                    if ui
                        .put(x_rect, egui::Button::new("×").small().frame(false))
                        .clicked()
                    {
                        set_asset = Some((s, None));
                    }
                }

                if let Some(id) = r.dnd_release_payload::<AssetId>() {
                    set_asset = Some((s, Some(*id)));
                }
                if r.clicked() {
                    select_slot = Some(s);
                }
                // 右クリック：素材をブロックから外すメニュー
                if asset.is_some() {
                    r.context_menu(|ui| {
                        if ui.button("キャンセル（ブロックから外す）").clicked() {
                            set_asset = Some((s, None));
                            ui.close();
                        }
                    });
                }
            }
            // ブロックの列全体 = ブロック切り替えのアサイン先
            if !locked && blocks_rect.is_positive() {
                add_mod_spot(
                    &mut spots,
                    ui,
                    blocks_rect,
                    ModTarget::TrackBlock {
                        deck: side,
                        track: t as u8,
                    },
                );
            }
        });
        self.mod_spots.extend(spots);
        self.midi_spots.extend(midi);

        let track = &mut self.project.scenes[idx].deck_mut(side).tracks[t];
        if let Some((s, a)) = set_asset {
            track.set_asset(s, a);
        }
        if select_track {
            self.ui_sel.selected_deck = side;
            self.ui_sel.selected_track = t as u8;
        }
        if let Some(s) = select_slot {
            track.select_slot(s);
            self.ui_sel.selected_deck = side;
            self.ui_sel.selected_track = t as u8;
            self.ui_sel.selected_slot = s as u8;
        }
        row.response.rect
    }

    // ============================================================
    // 右：そざいパレット ＋ Go Node
    // ============================================================

    fn palette(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (kind, label) in [
                (AssetKind::Hap, "Vid"),
                (AssetKind::Pic, "Pic"),
                (AssetKind::Shader, "FX"),
                (AssetKind::Spout, "Spout"),
            ] {
                ui.selectable_value(&mut self.ui_sel.palette_tab, kind, label);
            }
        });
        ui.separator();

        egui::Panel::bottom("go_node").show(ui, |ui| {
            ui.add_space(4.0);
            let label = match self.ui_sel.screen {
                ScreenMode::Normal => "Go Node",
                ScreenMode::Node => "Back",
            };
            if ui
                .add_sized([ui.available_width(), 28.0], egui::Button::new(label))
                .clicked()
            {
                self.ui_sel.screen = match self.ui_sel.screen {
                    ScreenMode::Normal => ScreenMode::Node,
                    ScreenMode::Node => ScreenMode::Normal,
                };
            }
            ui.add_space(4.0);
        });

        egui::ScrollArea::vertical().id_salt("palette").show(ui, |ui| {
            let tab = self.ui_sel.palette_tab;
            let items: Vec<AssetId> = self.project.assets.iter().filter(|a| a.kind == tab).map(|a| a.id).collect();
            let pending: Vec<&PendingImport> = self.importing.iter().filter(|p| p.kind == tab).collect();
            if items.is_empty() && pending.is_empty() {
                ui.add_space(20.0);
                if tab == AssetKind::Shader {
                    ui.vertical_centered(|ui| {
                        ui.weak("設定 → シェーダー で\nフォルダを選んで\nサムネをクリック");
                        if ui.small_button("シェーダーの設定を開く").clicked() {
                            self.settings_open = true;
                            self.settings_tab = SettingsTab::Shaders;
                        }
                    });
                } else {
                    ui.vertical_centered(|ui| ui.weak("ここに動画・画像を\nドラッグ＆ドロップ"));
                }
            }
            // 幅に入る数ずつ行に分けて並べる
            //   （horizontal_wrapped は中身が ui.vertical だと折り返せず、1 行に並んでパレットが画面の外へはみ出した）
            const CELL_W: f32 = 96.0;
            let gap = ui.spacing().item_spacing.x;
            let cols = (((ui.available_width() + gap) / (CELL_W + gap)).floor() as usize).max(1);
            let cells: Vec<Result<AssetId, &PendingImport>> =
                items.into_iter().map(Ok).chain(pending.into_iter().map(Err)).collect();
            let t = ui.input(|i| i.time);
            for row in cells.chunks(cols) {
                ui.horizontal(|ui| {
                    for cell in row {
                        match *cell {
                            Ok(id) => {
                                let name = self.asset_name(id);
                                let thumb = self.thumbnails.get(&id).map(|t| t.id());
                                ui.dnd_drag_source(egui::Id::unique(("asset", id.0)), id, |ui| {
                                    ui.vertical(|ui| {
                                        ui.set_width(CELL_W);
                                        if tab == AssetKind::Shader {
                                            // [FX]：作り中・読めない・映像入力ありも見える枠
                                            let (rect, resp) = ui.allocate_exact_size(egui::vec2(CELL_W, 54.0), egui::Sense::hover());
                                            let state = self.shader_asset_state.get(&id);
                                            paint_shader_thumb(ui, rect, state);
                                            resp.on_hover_text(shader_tooltip(&name, None, state));
                                        } else {
                                            monitor(ui, egui::vec2(CELL_W, 54.0), thumb, "");
                                        }
                                        if self.unconverted.contains(&id) {
                                            // HAP に変換できなかった素材：左上に ⚠
                                            let r = ui.min_rect();
                                            let badge = egui::Rect::from_min_size(r.left_top() + egui::vec2(3.0, 3.0), egui::vec2(16.0, 16.0));
                                            ui.painter().rect_filled(badge, 0.0, C_WARN);
                                            ui.painter().text(badge.center(), egui::Align2::CENTER_CENTER, "!", egui::FontId::proportional(12.0), egui::Color32::BLACK);
                                            ui.interact(badge, ui.scope_id().with(("unconv", id.0)), egui::Sense::hover())
                                                .on_hover_text("HAP に変換できなかったので元の動画のまま入っています（再生が重いことがあります）");
                                        }
                                        ui.add(egui::Label::new(egui::RichText::new(name).small()).truncate());
                                    });
                                });
                            }
                            // 取り込み中（HAP 変換中）の仮の四角
                            Err(p) => {
                                ui.vertical(|ui| {
                                    ui.set_width(CELL_W);
                                    let (rect, _) = ui.allocate_exact_size(egui::vec2(CELL_W, 54.0), egui::Sense::hover());
                                    ui.painter().rect_filled(rect, 0.0, egui::Color32::from_gray(20));
                                    ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(1.0, egui::Color32::from_gray(70)), egui::StrokeKind::Inside);
                                    let dots = ".".repeat((t * 2.0) as usize % 4);
                                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, format!("Converting{dots}"), egui::FontId::proportional(11.0), egui::Color32::from_gray(170));
                                    ui.add(egui::Label::new(egui::RichText::new(&p.name).small().weak()).truncate());
                                });
                            }
                        }
                    }
                });
            }
        });
    }

    // OS からファイルが D&D された時（とりあえずどこに落としても素材パレットへ）
    fn handle_file_drop(&mut self, ctx: &egui::Context) {
        let file_name = |p: &std::path::Path| {
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        };

        // 落とされたファイルは別スレッドで取り込み開始（HAP 変換中も UI は止まらない）
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        for path in dropped {
            let name = file_name(&path);
            let Some(kind) = crate::backend::project::asset_kind_of(&path) else {
                self.notices.push(Notice {
                    title: format!("取り込めませんでした: {name}"),
                    body: "対応していないファイルです（動画: mov mp4 m4v avi mkv webm wmv ／ 画像: png jpg jpeg bmp gif webp svg ／ シェーダー: fs frag glsl）".to_owned(),
                    is_error: true,
                });
                continue;
            };
            let job = self.next_import_job;
            self.next_import_job += 1;
            crate::backend::project::start_import(
                job,
                path,
                self.workspace_dir.clone(),
                (self.settings.output_width, self.settings.output_height), // SVG はこの大きさに収めて PNG にする
                self.import_tx.clone(),
            );
            self.importing.push(PendingImport { job, name, kind });
            self.ui_sel.palette_tab = kind; // Converting の四角が見えるようにそのタブを開く
        }

        // 終わったものを受け取って素材パレットに入れる（id はここで振る）
        while let Ok(done) = self.import_rx.try_recv() {
            self.importing.retain(|p| p.job != done.job);
            let name = file_name(&done.src);
            match done.result {
                Ok((mut asset, thumb, warning)) => {
                    asset.id = AssetId(
                        self.project
                            .assets
                            .iter()
                            .map(|a| a.id.0)
                            .max()
                            .unwrap_or(0)
                            + 1,
                    );
                    if let Some(frame) = thumb {
                        let img = egui::ColorImage::from_rgba_unmultiplied(
                            [frame.width, frame.height],
                            &frame.rgba,
                        );
                        let tex = ctx.load_texture(
                            format!("asset_{}", asset.id.0),
                            img,
                            egui::TextureOptions::LINEAR,
                        );
                        self.thumbnails.insert(asset.id, tex);
                    }
                    if let Some(w) = warning {
                        self.unconverted.insert(asset.id);
                        self.notices.push(Notice {
                            title: format!("HAP 変換に失敗: {name}"),
                            body: w,
                            is_error: false,
                        });
                    }
                    self.project.assets.push(asset);
                    self.status_text = format!("取り込み完了: {name}");
                }
                Err(e) => self.notices.push(Notice {
                    title: format!("取り込めませんでした: {name}"),
                    body: e,
                    is_error: true,
                }),
            }
        }
        if !self.importing.is_empty() {
            self.status_text = format!("取り込み中…（残り {} 件）", self.importing.len());
        }
    }

    fn save_project_dialog(&mut self) {
        let Some(save_path) = rfd::FileDialog::new()
            .add_filter("Giockie Project", &["giockie", "zip"])
            .set_file_name("project.giockie")
            .save_file()
        else {
            return;
        };

        self.project.store_active_mods(); // Mod がシーンごとの時、出力中のシーンの Mod をそのシーンに書き戻してから保存
        match crate::backend::project::save_zip(&self.project, &self.workspace_dir, &save_path) {
            Ok(()) => {
                self.status_text = format!("保存完了: {}", save_path.display());
            }
            Err(e) => {
                self.notices.push(Notice {
                    title: "プロジェクトの保存に失敗しました".to_owned(),
                    body: e,
                    is_error: true,
                });
            }
        }
    }

    fn open_project_dialog(&mut self, ctx: &egui::Context) {
        let Some(zip_path) = rfd::FileDialog::new()
            .add_filter("Giockie Project", &["giockie", "zip"])
            .pick_file()
        else {
            return;
        };

        // 【Windows】再生中の ffmpeg が hap/ の動画を開いたままだと、load_zip が古いファイルを消せない
        //   （削除は使用中エラー、上書きは通ってしまう → 前のプロジェクトの素材が hap/ に残り、次の保存に混ざる）
        //   なので展開の前に全プレイヤーを止める（PlayManager の Drop が ffmpeg の kill と wait まで待つ）。
        //   読み込みに失敗しても、次のフレームの sync_scene が今のシーンを再生し直す。
        self.standby = None;
        self.standby_rx = None;
        self.standby_play = None;
        self.view_scene = None;
        self.pending_switch = None;
        self.play = PlayManager::new();

        match crate::backend::project::load_zip(&zip_path, &self.workspace_dir) {
            Ok(loaded) => {
                // キャッシュをリセットして新プロジェクトに差し替え（プレイヤーは上で止めてある）
                self.thumbnails.clear();
                self.unconverted.clear();
                self.shader_asset_state.clear(); // [FX] のサムネは次のフレームで頼み直す
                if let Some(r) = &mut self.renderer {
                    r.reset_assets(); // 素材の番号が振り直されるので、作ったシェーダーを捨てる
                }
                if let Some(r) = &mut self.preview {
                    r.reset_assets(); // プレビュー用も同じ
                }
                self.project = loaded;
                self.start_reload_thumbs(); // [Vid][Pic] のサムネを作り直す（[FX] は poll_shader_thumbs が頼み直す）
                self.link_bpm = None; // 開いたプロジェクトの BPM で Link のテンポを変えない（Link 中は Link の BPM に合わせる）
                self.status_text = format!("読み込み完了: {}", zip_path.display());
            }
            Err(e) => {
                self.notices.push(Notice {
                    title: "プロジェクトの読み込みに失敗しました".to_owned(),
                    body: e,
                    is_error: true,
                });
            }
        }
    }

    // プロジェクトを開いた時：[Vid][Pic] のサムネを別スレッドで作り直す（ffmpeg で最初の1フレームを切り出す）
    //   サムネは保存していないので、開いた後に毎回作る。出来た順に poll_reload_thumbs で受け取る
    fn start_reload_thumbs(&mut self) {
        let (tx, rx) = std::sync::mpsc::channel();
        let workspace = self.workspace_dir.clone();
        let assets: Vec<AssetData> = self
            .project
            .assets
            .iter()
            .filter(|a| matches!(a.kind, AssetKind::Hap | AssetKind::Pic))
            .cloned()
            .collect();
        // HAP に変換できずに元の動画のまま入っているもの（/hap/ の .mov 以外の [Vid]）は ⚠ を付け直す
        for a in assets.iter().filter(|a| a.kind == AssetKind::Hap) {
            if !a.source.to_ascii_lowercase().ends_with(".mov") {
                self.unconverted.insert(a.id);
            }
        }
        std::thread::spawn(move || {
            for a in assets {
                let frame = crate::backend::player::asset_media_path(&a, &workspace)
                    .and_then(|media| crate::backend::player::extract_thumbnail(&media));
                if let Some(frame) = frame
                    && tx.send((a.id, frame)).is_err()
                {
                    return; // 別のプロジェクトを開き直した（受け取り口が捨てられた）
                }
            }
        });
        self.reload_thumbs_rx = Some(rx);
    }

    // start_reload_thumbs で出来たサムネを受け取る（毎フレーム）
    fn poll_reload_thumbs(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.reload_thumbs_rx else { return };
        let mut done = Vec::new();
        let mut finished = false;
        loop {
            match rx.try_recv() {
                Ok(item) => done.push(item),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    finished = true; // 全部終わった
                    break;
                }
            }
        }
        if finished {
            self.reload_thumbs_rx = None;
        }
        for (id, frame) in done {
            if !self.project.assets.iter().any(|a| a.id == id) {
                continue;
            }
            let img = egui::ColorImage::from_rgba_unmultiplied([frame.width, frame.height], &frame.rgba);
            let tex = ctx.load_texture(format!("asset_{}", id.0), img, egui::TextureOptions::LINEAR);
            self.thumbnails.insert(id, tex);
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        // いずれかのUIウィジェット（入力欄など）にキーボードフォーカスがある間はショートカットを奪わない
        if ctx.memory(|m| m.focused().is_some()) {
            return;
        }

        let save_sc = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::S);
        let open_sc = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::O);

        let (do_save, do_open) =
            ctx.input_mut(|i| (i.consume_shortcut(&save_sc), i.consume_shortcut(&open_sc)));

        // 変換中（Converting）がある間は保存をスキップ
        if do_save && self.importing.is_empty() {
            self.save_project_dialog();
        }
        if do_open {
            self.open_project_dialog(ctx);
        }
    }

    // 画面右下のお知らせ（取り込み失敗・HAP 変換失敗）。[OK] で閉じる
    fn show_notices(&mut self, ctx: &egui::Context) {
        let mut close = None;
        for (i, n) in self.notices.iter().enumerate() {
            let (icon, color) = if n.is_error {
                ("✖", C_ERROR)
            } else {
                ("⚠", C_WARN)
            };
            egui::Area::new(egui::Id::unique(("notice", i)))
                .anchor(
                    egui::Align2::RIGHT_BOTTOM,
                    egui::vec2(-12.0, -30.0 - i as f32 * 96.0),
                )
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style())
                        .stroke(egui::Stroke::new(1.5, color))
                        .show(ui, |ui| {
                            ui.set_width(320.0);
                            ui.horizontal(|ui| {
                                ui.colored_label(color, egui::RichText::new(icon).strong());
                                ui.add(
                                    egui::Label::new(egui::RichText::new(&n.title).strong())
                                        .truncate(),
                                );
                            });
                            ui.add(egui::Label::new(egui::RichText::new(&n.body).small()).wrap());
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                if ui.button("OK").clicked() {
                                    close = Some(i);
                                }
                            });
                        });
                });
        }
        if let Some(i) = close {
            self.notices.remove(i);
        }
    }

    // 設定ウィンドウ（右上の [設定]）
    //   [環境設定] PCごと（AppSettings）。ウィンドウを閉じた時・アプリ終了時に settings.json へ保存
    //   [MIDIマッピング] PCごと（AppSettings.midi_bindings）。割り当ての一覧と削除
    //   [マスターエフェクト] プロジェクト設定。プリセットの中身を写して Project.master_effects に並べる
    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut open = true;
        egui::Window::new("設定")
            .open(&mut open)
            .collapsible(false)
            .default_size([600.0, 460.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut self.settings_tab,
                        SettingsTab::Environment,
                        "環境設定",
                    );
                    ui.selectable_value(&mut self.settings_tab, SettingsTab::Shaders, "シェーダー");
                    ui.selectable_value(&mut self.settings_tab, SettingsTab::Midi, "MIDIマッピング");
                    ui.selectable_value(&mut self.settings_tab, SettingsTab::Link, "Link");
                    ui.selectable_value(
                        &mut self.settings_tab,
                        SettingsTab::MasterEffects,
                        "マスターエフェクト",
                    );
                    ui.selectable_value(&mut self.settings_tab, SettingsTab::Project, "プロジェクト");
                });
                ui.separator();
                match self.settings_tab {
                    SettingsTab::Environment => self.settings_environment(ui),
                    SettingsTab::Shaders => self.settings_shaders(ui),
                    SettingsTab::Midi => self.settings_midi(ui),
                    SettingsTab::Link => self.settings_link(ui),
                    SettingsTab::MasterEffects => self.settings_master_effects(ui),
                    SettingsTab::Project => self.settings_project(ui),
                }
            });
        if self.settings_open && !open {
            self.save_settings(); // 閉じた時に環境設定を保存
        }
        self.settings_open = open;
    }

    // [シェーダー] PCごと（AppSettings.shader_folders / shader_scale）
    //   指定したフォルダの ISF / Shadertoy をサムネイルで並べる。クリックで素材パレットの [FX] に入る
    //   （コードは /hap/ にコピーしてプロジェクトに入れる → 別の PC で開いても動く）
    fn settings_shaders(&mut self, ui: &mut egui::Ui) {
        ui.weak("PC ごとの設定（どのプロジェクトを開いても出ます）。サムネをクリックすると素材パレットの [FX] に入ります");
        ui.add_space(4.0);
        let mut rescan = self.shader_lib.is_none();
        egui::Grid::new("shader_settings")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label("フォルダ");
                ui.vertical(|ui| {
                    let mut remove = None;
                    for (i, f) in self.settings.shader_folders.iter().enumerate() {
                        ui.horizontal(|ui| {
                            if ui.small_button("×").on_hover_text("一覧から外す（フォルダの中身は消しません）").clicked() {
                                remove = Some(i);
                            }
                            ui.add(egui::Label::new(f.as_str()).truncate());
                        });
                    }
                    if let Some(i) = remove {
                        self.settings.shader_folders.remove(i);
                        self.save_settings();
                        rescan = true;
                    }
                    ui.horizontal(|ui| {
                        if ui.button("フォルダを追加…").clicked()
                            && let Some(dir) = rfd::FileDialog::new().pick_folder()
                        {
                            let dir = dir.to_string_lossy().into_owned();
                            if !self.settings.shader_folders.contains(&dir) {
                                self.settings.shader_folders.push(dir);
                                self.save_settings();
                                rescan = true;
                            }
                        }
                        if ui.button("読み直す").on_hover_text("フォルダの中を探し直して、サムネも作り直す").clicked() {
                            self.shader_lib_thumbs.clear();
                            rescan = true;
                        }
                    });
                });
                ui.end_row();

                ui.label("解像度の上限");
                ui.horizontal(|ui| {
                    let out = (self.settings.output_width, self.settings.output_height);
                    let size_text = |h: u32| {
                        let (w, h) = shader_render_size(out, h, None);
                        format!("{w}×{h}")
                    };
                    let before = self.settings.shader_max_height;
                    egui::ComboBox::from_id_salt("shader_max_height")
                        .selected_text(size_text(before))
                        .show_ui(ui, |ui| {
                            for h in SHADER_HEIGHTS {
                                let mut text = size_text(h);
                                if h > out.1 {
                                    text += "（出力より大きいので出力と同じ）";
                                }
                                ui.selectable_value(&mut self.settings.shader_max_height, h, text);
                            }
                        });
                    if self.settings.shader_max_height != before {
                        self.save_settings();
                    }
                    ui.weak("（ブロックごとの解像度はこれより上にならない）");
                })
                .response
                .on_hover_text(
                    "[FX] を描く解像度の上限。素材セッティングでブロックごとにこれ以下を選べる\n\
                     重いシェーダーは下げると軽くなる（縦が半分で約4倍速い）。描いた後で出力の大きさに引き伸ばす",
                );
                ui.end_row();
            });
        if rescan {
            self.shader_lib = Some(crate::backend::shader_lib::scan(&self.settings.shader_folders));
        }
        ui.separator();

        let files = self.shader_lib.clone().unwrap_or_default();
        if files.is_empty() {
            ui.add_space(8.0);
            ui.weak(if self.settings.shader_folders.is_empty() {
                "「フォルダを追加…」で ISF（.fs）や Shadertoy 形式（.frag / .glsl）の入ったフォルダを選んでください"
            } else {
                "シェーダーが見つかりません（.fs .frag .glsl、ISF のヘッダーがある .txt を探します）"
            });
            return;
        }
        ui.weak(format!("{} 本　／　クリックで素材パレットの [FX] へ", files.len()));
        // 列の数はウィンドウの幅から決める（horizontal_wrapped だとウィンドウが横に伸び続けるため）
        let gap = 8.0;
        let cols = (((ui.available_width() + gap) / (SHADER_CELL.x + gap)).floor() as usize).clamp(1, 8);
        egui::ScrollArea::vertical().id_salt("shader_lib").auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("shader_lib_grid").spacing([gap, gap]).show(ui, |ui| {
                for (i, path) in files.iter().enumerate() {
                    self.shader_lib_item(ui, path);
                    if (i + 1) % cols == 0 {
                        ui.end_row();
                    }
                }
            });
        });
    }

    // 設定の一覧のサムネ1つ
    fn shader_lib_item(&mut self, ui: &mut egui::Ui, path: &std::path::Path) {
        const CELL: egui::Vec2 = SHADER_CELL;
        if !self.shader_lib_thumbs.contains_key(path)
            && let Some(w) = &self.shader_thumbs
        {
            w.request(ThumbKey::File(path.to_path_buf()), path.to_path_buf());
            self.shader_lib_thumbs.insert(path.to_path_buf(), ShaderThumbState::Pending);
        }
        let name = crate::backend::shader_lib::display_name(path);
        let mut clicked = false;
        ui.vertical(|ui| {
            ui.set_width(CELL.x);
            let state = self.shader_lib_thumbs.get(path);
            let failed = matches!(state, Some(ShaderThumbState::Failed(_)));
            let sense = if failed { egui::Sense::hover() } else { egui::Sense::click() };
            let (rect, resp) = ui.allocate_exact_size(CELL, sense);
            paint_shader_thumb(ui, rect, state);
            if resp.hovered() && !failed {
                ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(2.0, C_SELECT), egui::StrokeKind::Inside);
            }
            let tip = shader_tooltip(&name, Some(path), state);
            clicked = resp.on_hover_text(tip).clicked();
            ui.add(egui::Label::new(egui::RichText::new(&name).small()).truncate());
        });
        if clicked {
            self.add_shader_asset(path);
        }
    }

    // 設定の一覧で選んだシェーダーを素材パレットの [FX] に入れる（同じ中身がもう入っていれば入れない）
    fn add_shader_asset(&mut self, path: &std::path::Path) {
        let name = crate::backend::shader_lib::display_name(path);
        self.ui_sel.palette_tab = AssetKind::Shader;
        let Ok(bytes) = std::fs::read(path) else {
            self.status_text = format!("読めませんでした: {}", path.display());
            return;
        };
        let same = self.project.assets.iter().find(|a| {
            a.kind == AssetKind::Shader && std::fs::read(self.workspace_dir.join(&a.source)).is_ok_and(|b| b == bytes)
        });
        if same.is_some() {
            self.status_text = format!("「{name}」はもう素材パレットに入っています");
            return;
        }
        match crate::backend::project::import_shader(path, &self.workspace_dir) {
            Ok(mut asset) => {
                asset.id = AssetId(self.project.assets.iter().map(|a| a.id.0).max().unwrap_or(0) + 1);
                // 設定の一覧のサムネをそのまま使う（無ければ作る）
                if let Some(ShaderThumbState::Ready { tex, description, credit, has_image_input }) = self.shader_lib_thumbs.get(path) {
                    self.thumbnails.insert(asset.id, tex.clone());
                    self.shader_asset_state.insert(
                        asset.id,
                        ShaderThumbState::Ready {
                            tex: tex.clone(),
                            description: description.clone(),
                            credit: credit.clone(),
                            has_image_input: *has_image_input,
                        },
                    );
                }
                self.project.assets.push(asset);
                self.status_text = format!("素材パレットの [FX] に入れました: {name}");
            }
            Err(e) => self.notices.push(Notice {
                title: format!("シェーダーを入れられませんでした: {name}"),
                body: e,
                is_error: true,
            }),
        }
    }

    // [FX] のサムネイル：出来たものを受け取る・素材パレットの分を頼む・描けなかったシェーダーをお知らせに出す（毎フレーム）
    fn poll_shader_thumbs(&mut self, ctx: &egui::Context) {
        let Some(worker) = &mut self.shader_thumbs else { return };
        for done in worker.poll() {
            let state = match done.result {
                Ok(t) => {
                    let img = egui::ColorImage::from_rgba_unmultiplied(
                        [crate::backend::shader_lib::THUMB_W as usize, crate::backend::shader_lib::THUMB_H as usize],
                        &t.rgba,
                    );
                    let tex = ctx.load_texture("shader_thumb", img, egui::TextureOptions::LINEAR);
                    ShaderThumbState::Ready {
                        tex,
                        description: t.description,
                        credit: t.credit,
                        has_image_input: t.has_image_input,
                    }
                }
                Err(e) => ShaderThumbState::Failed(e),
            };
            match done.key {
                ThumbKey::File(p) => {
                    if self.shader_lib_thumbs.contains_key(&p) {
                        self.shader_lib_thumbs.insert(p, state);
                    }
                }
                // 別のプロジェクトを開いた後に届いた古いもの（頼み直していない番号）は捨てる
                ThumbKey::Asset(id) if self.shader_asset_state.contains_key(&id) => {
                    if let ShaderThumbState::Ready { tex, .. } = &state {
                        self.thumbnails.insert(id, tex.clone());
                    }
                    self.shader_asset_state.insert(id, state);
                }
                ThumbKey::Asset(_) => {}
            }
        }
        // 素材パレットの [FX] でサムネがまだのもの（プロジェクトを開いた時・D&D した時）
        for a in self.project.assets.iter().filter(|a| a.kind == AssetKind::Shader) {
            if !self.shader_asset_state.contains_key(&a.id) {
                worker.request(ThumbKey::Asset(a.id), self.workspace_dir.join(&a.source));
                self.shader_asset_state.insert(a.id, ShaderThumbState::Pending);
            }
        }
        // 合成で作れなかったシェーダー
        let errors = self.renderer.as_mut().map(|r| r.take_shader_errors()).unwrap_or_default();
        for (id, e) in errors {
            self.notices.push(Notice {
                title: format!("シェーダーを描けません: {}", self.asset_name(id)),
                body: e.lines().take(12).collect::<Vec<_>>().join("\n"),
                is_error: true,
            });
        }
    }

    fn settings_environment(&mut self, ui: &mut egui::Ui) {
        ui.weak("PC ごとの設定（プロジェクトには入りません）。ウィンドウを閉じると保存");
        ui.add_space(4.0);
        egui::Grid::new("env_settings")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                let s = &mut self.settings;
                ui.label("出力解像度");
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("output_res")
                        .selected_text(format!("{}×{}", s.output_width, s.output_height))
                        .show_ui(ui, |ui| {
                            for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (3840, 2160)] {
                                if ui
                                    .selectable_label(
                                        s.output_width == w && s.output_height == h,
                                        format!("{w}×{h}"),
                                    )
                                    .clicked()
                                {
                                    s.output_width = w;
                                    s.output_height = h;
                                }
                            }
                        });
                    ui.add(egui::DragValue::new(&mut s.output_width).range(16..=7680));
                    ui.label("×");
                    ui.add(egui::DragValue::new(&mut s.output_height).range(16..=4320));
                });
                ui.end_row();

                ui.label("全画面出力");
                ui.vertical(|ui| {
                    // 保存しない（起動するたびにオフ）。一覧は毎回取り直すので抜き差ししてもそのまま選べる
                    let screens = crate::frontend::screens::list(self.main_hwnd);
                    let warn = C_WARN;
                    let text = |sc: &crate::frontend::screens::Screen| {
                        if sc.current {
                            egui::RichText::new(format!("{} [⚠ 現在の操作画面]", sc.label())).color(warn)
                        } else {
                            egui::RichText::new(sc.label())
                        }
                    };
                    let selected = match self.fullscreen_out.and_then(|i| screens.iter().find(|s| s.index == i)) {
                        Some(sc) => text(sc),
                        None => egui::RichText::new("オフ"),
                    };
                    egui::ComboBox::from_id_salt("fullscreen_out")
                        .selected_text(selected)
                        .width(260.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.fullscreen_out, None, "オフ");
                            for sc in &screens {
                                ui.selectable_value(&mut self.fullscreen_out, Some(sc.index), text(sc));
                            }
                        });
                    ui.checkbox(&mut self.fullscreen_border, "外周に白い枠線（プロジェクターの位置合わせ用）");
                    ui.weak("出力画面で Esc を押すと解除");
                });
                ui.end_row();

                let s = &mut self.settings;
                ui.label("Mute の動作");
                ui.add_enabled_ui(false, |ui| {
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut s.mute_mode, MuteMode::StopPlayback, "再生を止める");
                        ui.radio_value(&mut s.mute_mode, MuteMode::HideOnly, "描画しないだけ");
                    });
                })
                .response
                .on_disabled_hover_text("まだ動作に反映していません（今は「再生を止める」）");
                ui.end_row();

                ui.label("MIDI デバイス");
                ui.vertical(|ui| {
                    let mut changed = false;
                    // 一覧にあるもの＋選んであるが今つながっていないもの
                    let mut names = self.midi.ports.clone();
                    for n in &s.midi_inputs {
                        if !names.contains(n) {
                            names.push(n.clone());
                        }
                    }
                    if names.is_empty() {
                        ui.weak("（MIDI デバイスが見つかりません）");
                    }
                    for name in names {
                        ui.horizontal(|ui| {
                            let mut on = s.midi_inputs.contains(&name);
                            if ui.checkbox(&mut on, name.as_str()).changed() {
                                if on {
                                    s.midi_inputs.push(name.clone());
                                } else {
                                    s.midi_inputs.retain(|n| *n != name);
                                }
                                changed = true;
                            }
                            if on {
                                if self.midi.is_connected(&name) {
                                    ui.colored_label(C_OPACITY, "接続中");
                                } else if let Some(e) = self.midi.error(&name) {
                                    ui.colored_label(C_MUTE, "開けません")
                                        .on_hover_text(format!("{e}\n他のソフトが使っていると開けないことがあります"));
                                } else {
                                    ui.weak("未接続");
                                }
                            }
                        });
                    }
                    if ui
                        .small_button("再読み込み")
                        .on_hover_text("デバイスを抜き差ししたら押す")
                        .clicked()
                    {
                        self.midi.refresh(&s.midi_inputs);
                    } else if changed {
                        self.midi.sync(&s.midi_inputs);
                    }
                });
                ui.end_row();

                ui.label("エフェクトのプリセット");
                ui.vertical(|ui| {
                    for p in &s.effect_presets {
                        let fx_name = p.effect.def().name;
                        if p.name == fx_name {
                            ui.label(p.name.as_str());
                        } else {
                            ui.label(format!("{}（{fx_name}）", p.name));
                        }
                    }
                    ui.weak("編集はトラックエフェクト（第2段階）から");
                });
                ui.end_row();
            });
    }

    fn settings_midi(&mut self, ui: &mut egui::Ui) {
        ui.weak("PC ごとの設定。割り当ては [MIDI] ボタン（MIDI Learn）で作る");
        ui.horizontal(|ui| {
            if ui
                .button("MIDI Learn を始める")
                .on_hover_text("光っている所をクリック → コントローラーを動かすと割り当て")
                .clicked()
            {
                self.midi_learn = true;
                self.midi_learn_target = None;
                self.listen = None;
                self.settings_open = false;
                self.save_settings();
            }
            match &self.midi_last {
                Some(last) => ui.weak(format!("最後に届いた MIDI：{last}")),
                None => ui.weak("（まだ MIDI が届いていません）"),
            };
        });
        ui.add_space(4.0);
        let mut remove = None;
        egui::ScrollArea::vertical()
            .id_salt("midi_bindings")
            .max_height(260.0)
            .show(ui, |ui| {
                egui::Grid::new("midi_binding_list")
                    .num_columns(3)
                    .striped(true)
                    .show(ui, |ui| {
                        for (i, b) in self.settings.midi_bindings.iter().enumerate() {
                            ui.label(midi_target_label(&b.target, &self.project.master_effects));
                            ui.weak(b.source.label());
                            if ui.small_button("×").on_hover_text("割り当てを外す").clicked() {
                                remove = Some(i);
                            }
                            ui.end_row();
                        }
                    });
            });
        if self.settings.midi_bindings.is_empty() {
            ui.weak("（割り当てなし）");
        }
        if let Some(i) = remove {
            self.settings.midi_bindings.remove(i);
            self.save_settings();
        }
    }

    // Link のタブ：[Ableton Link] [Pioneer Beat Link]
    fn settings_link(&mut self, ui: &mut egui::Ui) {
        let id = egui::Id::NULL.with("link_tab_beatlink");
        let mut beatlink = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
        ui.horizontal(|ui| {
            ui.selectable_value(&mut beatlink, false, "Ableton Link");
            ui.selectable_value(&mut beatlink, true, "Pioneer Beat Link");
        });
        ui.data_mut(|d| d.insert_temp(id, beatlink));
        ui.separator();
        if beatlink {
            ui.add_enabled_ui(false, |ui| {
                let mut off = false;
                ui.checkbox(&mut off, "Enable Beat Link");
            });
            ui.weak("Pioneer Beat Link（prodjlink-rs）はまだです。詳細は実装時に決めます");
            return;
        }

        let mut on = self.settings.link_enabled;
        if ui
            .checkbox(&mut on, "Enable Ableton Link")
            .on_hover_text("ネットワーク上の Link セッションに参加して、Ableton Live・Serato・Rekordbox などとテンポを合わせる")
            .changed()
        {
            self.settings.link_enabled = on;
            self.link.set_enabled(on, self.project.bpm as f64);
            self.link_bpm = None;
            self.save_settings();
        }
        if let Some(e) = self.link.error() {
            ui.colored_label(C_MUTE, format!("Link を始められませんでした: {e}"));
        }
        ui.add_space(6.0);

        let st = self.link_status;
        egui::Grid::new("link_info")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label("Session");
                ui.horizontal(|ui| {
                    // 接続ランプ：灰 = オフ、黄 = オンだが相手なし、水色 = つながっている
                    let lamp = match st {
                        None => egui::Color32::from_gray(70),
                        Some(s) if s.peers == 0 => C_SOLO,
                        Some(_) => C_LINK,
                    };
                    let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 5.0, lamp);
                    match st {
                        None => ui.weak("オフ"),
                        Some(s) => ui.label(format!(
                            "{} {} ・ {:.1} BPM",
                            s.peers,
                            if s.peers == 1 { "peer" } else { "peers" },
                            s.tempo
                        )),
                    };
                });
                ui.end_row();

                ui.label("Beat");
                ui.horizontal(|ui| {
                    for i in 0..4u8 {
                        let lit = st.is_some() && self.beat.beat == i;
                        let color = if lit { C_LINK } else { egui::Color32::DARK_GRAY };
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect, 0.0, color);
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            (i + 1).to_string(),
                            egui::FontId::proportional(12.0),
                            egui::Color32::BLACK,
                        );
                    }
                });
                ui.end_row();

                ui.label("BPM");
                ui.label(match st {
                    Some(s) => format!("{:.2}", s.tempo),
                    None => "-".to_owned(),
                });
                ui.end_row();

                ui.label("beat");
                ui.monospace(match st {
                    Some(s) => format!("{:.2}", s.beat),
                    None => "-".to_owned(),
                });
                ui.end_row();

                ui.label("quantum");
                if ui
                    .add(egui::DragValue::new(&mut self.settings.link_quantum).range(1.0..=16.0).speed(0.05).fixed_decimals(0))
                    .on_hover_text("何拍で1小節か。相手と小節の頭を揃える単位（ふつうは 4）")
                    .changed()
                {
                    self.settings.link_quantum = self.settings.link_quantum.round();
                }
                ui.end_row();

                ui.label("peer");
                match st {
                    Some(s) if s.peers > 0 => ui.colored_label(C_LINK, "あり"),
                    Some(_) => ui.weak("なし（同じネットワークに Link を使うソフトがありません）"),
                    None => ui.weak("-"),
                };
                ui.end_row();
            });
        ui.add_space(4.0);
        ui.weak("Link 中は BPM と [1]〜[4] が Link に合わせて動きます。BPM 欄・tap で変えると相手にも伝わります");
    }

    // 毎フレーム：Link がオンなら BPM と拍の位置を Link に合わせる
    //   BPM 欄・tap（・MIDI の tap）で project.bpm が変わっていたら、先に Link へ送る
    fn update_link(&mut self) {
        if !self.link.is_enabled() {
            self.link_status = None;
            self.link_bpm = None;
            return;
        }
        if let Some(prev) = self.link_bpm
            && (self.project.bpm - prev).abs() > 0.001
        {
            self.link.set_tempo(self.project.bpm as f64);
        }
        self.link_status = self.link.status(self.settings.link_quantum);
        if let Some(st) = self.link_status {
            self.project.bpm = st.tempo as f32;
            self.link_bpm = Some(self.project.bpm);
        }
    }

    // [プロジェクト] このプロジェクトの設定（.giockie に保存される）
    fn settings_project(&mut self, ui: &mut egui::Ui) {
        ui.weak("このプロジェクトの設定（プロジェクトに保存されます）");
        ui.add_space(4.0);
        let mut per_scene = self.project.mods_per_scene;
        if ui
            .checkbox(&mut per_scene, "Mod（LFO）とアサインをシーンごとに持つ")
            .on_hover_text(
                "オフ：Mod は全シーン共通。切り替えても同じ Mod が新しいシーンの同じ所を動かし続ける\n\
                 オン：シーンごとに別の Mod。切り替えるとそのシーンの Mod に変わる",
            )
            .changed()
        {
            self.project.set_mods_per_scene(per_scene);
            self.mod_tab = 0;
        }
        ui.weak(if per_scene {
            "オンにした時は、今の Mod が全シーンに写されます。mod パネルに出るのは出力中のシーンの Mod です"
        } else {
            "オフにすると、出力中のシーンの Mod が全シーン共通になります（ほかのシーンの Mod は消えます）"
        });
    }

    fn settings_master_effects(&mut self, ui: &mut egui::Ui) {
        ui.weak("このプロジェクトの Efect（Master）に並ぶもの。プリセットの中身を写して保存します");
        ui.add_space(4.0);
        let list = &mut self.project.master_effects;
        let n = list.len();
        let mut action: Option<(usize, i32)> = None; // (番号, -1 上へ / +1 下へ / 0 削除)
        egui::Grid::new("master_fx_list")
            .num_columns(4)
            .striped(true)
            .show(ui, |ui| {
                for (i, fx) in list.iter().enumerate() {
                    ui.label(format!("{}", i + 1));
                    ui.label(fx.name.as_str());
                    let knob = match fx.knob_mode {
                        MasterKnob::Mix => "ノブ = MIX".to_owned(),
                        MasterKnob::Param(p) => {
                            let label = fx
                                .effect
                                .def()
                                .params
                                .get(p)
                                .map(|d| d.label)
                                .unwrap_or("?");
                            format!("ノブ = {label}")
                        }
                    };
                    ui.weak(knob);
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(i > 0, egui::Button::new("↑").small())
                            .clicked()
                        {
                            action = Some((i, -1));
                        }
                        if ui
                            .add_enabled(i + 1 < n, egui::Button::new("↓").small())
                            .clicked()
                        {
                            action = Some((i, 1));
                        }
                        if ui.small_button("×").clicked() {
                            action = Some((i, 0));
                        }
                    });
                    ui.end_row();
                }
            });
        // 並べ替え・削除は Mod のアサイン先（マスターエフェクトの番号）も一緒に付け替える
        match action {
            Some((i, 0)) => self.project.remove_master_effect(i),
            Some((i, d)) => self.project.swap_master_effects(i, (i as i32 + d) as usize),
            None => {}
        }
        if self.project.master_effects.is_empty() {
            ui.weak("（マスターエフェクトなし）");
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("プリセットから追加：");
            egui::ComboBox::from_id_salt("add_master_fx")
                .selected_text("選ぶ…")
                .show_ui(ui, |ui| {
                    for p in &self.settings.effect_presets {
                        if ui.selectable_label(false, p.name.as_str()).clicked() {
                            self.project
                                .master_effects
                                .push(MasterEffect::from_preset(p));
                        }
                    }
                });
        });
    }

    // 全画面出力：選んだモニターに枠なし全画面（タスクバーも隠れる）でマスター出力を出す。Esc で解除
    //   with_monitor は「作る時」にしか効かないので、モニターごとに別の ViewportId にする（選び直したら作り直し）
    //   ※immediate（操作画面のフレームの中で一緒に描く）を使う。deferred（ウィンドウごとに別々に描く）だと
    //     フォーカスのあるウィンドウばかり描き直されて、もう片方が止まった（どちらも同じスレッドで描くため）
    //     → 出力をクリックすると操作画面の再生が止まり、操作画面に戻すと出力が止まったままになる
    fn fullscreen_output(&mut self, ctx: &egui::Context) {
        let Some(index) = self.fullscreen_out else { return };
        let tex = self.outputs.main; // このフレームで合成したマスター出力
        let aspect = self.settings.output_width as f32 / self.settings.output_height.max(1) as f32;
        let border = self.fullscreen_border;
        // ※WindowLevel::AlwaysOnTop は付けない。全画面と一緒に付けると wgpu（Vulkan）の描画で落ちた
        //   （egui-wgpu「Failed to create staging buffer for index data」）
        let close = ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of(("fullscreen_out", index)),
            egui::ViewportBuilder::default()
                .with_title("giockie 出力")
                .with_decorations(false)
                // with_fullscreen も付ける（with_monitor だけだと egui-winit が枠なしウィンドウ用の影を付け、
                // そのせいで Windows が上端に1行だけ枠を残す。モニターは with_monitor のほうが優先される）
                .with_fullscreen(true)
                .with_monitor(index),
            |ui, _| {
                let ctx = ui.ctx().clone();
                let screen = ctx.content_rect();
                let painter = ctx.layer_painter(egui::LayerId::background());
                painter.rect_filled(screen, 0.0, egui::Color32::BLACK);
                if let Some(tex) = tex {
                    // 出力解像度の比率のまま、画面いっぱいに入るように（余りは黒）
                    let mut size = screen.size();
                    if size.x / size.y > aspect {
                        size.x = size.y * aspect;
                    } else {
                        size.y = size.x / aspect;
                    }
                    let rect = egui::Rect::from_center_size(screen.center(), size);
                    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                    painter.image(tex, rect, uv, egui::Color32::WHITE);
                }
                if border {
                    // モニターの外周を白に（内側に向けて描く）。太さはモニターの実ピクセルで決める（表示スケールに左右されない）
                    let width = FULLSCREEN_BORDER_PX / ctx.pixels_per_point();
                    painter.rect_stroke(
                        screen,
                        0.0,
                        egui::Stroke::new(width, egui::Color32::WHITE),
                        egui::StrokeKind::Inside,
                    );
                }
                ctx.set_cursor_icon(egui::CursorIcon::None); // マウスカーソルを映さない
                // Esc（出力画面にフォーカスがある時）か、Alt+F4 などで閉じようとした → 解除
                ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.viewport().close_requested())
            },
        );
        if close {
            self.fullscreen_out = None; // 次のフレームから show しない → ウィンドウが閉じる
        }
    }

    // Standby を A/B に出している時の A出力・B出力プレビュー
    //   小さい解像度（PREVIEW_W × PREVIEW_H）で、1秒に PREVIEW_FPS 回だけ合成する（重くしないため）
    //   絵は先読み中の standby_play から取る（Standby は前もって再生しているので、動画を読む負荷は増えない）
    fn update_preview(&mut self, ctx: &egui::Context) {
        const PREVIEW_W: u32 = 256;
        const PREVIEW_H: u32 = 144;
        const PREVIEW_FPS: f64 = 10.0;
        let showing = !self.viewing_active()
            && self
                .standby
                .as_ref()
                .is_some_and(|s| Some(s.scene) == self.view_scene && matches!(s.phase, LoadPhase::Ready));
        if !showing {
            self.preview_outputs = RenderOutputs::default();
            return;
        }
        let now = ctx.input(|i| i.time);
        let since = now - self.preview_last;
        if since < 1.0 / PREVIEW_FPS {
            return;
        }
        self.preview_last = now;
        let Some(play) = &self.standby_play else { return };
        let frames = play.collect_frames(); // 溜まっている中の最新の1枚だけ（間の絵は捨てる）
        if self.preview.is_none() {
            self.preview = self.renderer.as_ref().map(|r| r.new_preview(PREVIEW_W, PREVIEW_H));
        }
        let idx = self.view_index();
        let Some(preview) = &mut self.preview else { return };
        let input = RenderInput {
            scene: &self.project.scenes[idx],
            master_effects: &self.project.master_effects,
            master_opacity: self.project.master_opacity,
            time_sec: now as f32,
            assets: &self.project.assets,
            workspace: &self.workspace_dir,
            beat: self.beat.total_beats,
            bpm: self.project.bpm,
            bar_beats: self.settings.link_quantum,
            dt_sec: since.min(1.0) as f32,
            shader_max_height: self.settings.shader_max_height,
        };
        self.preview_outputs = preview.render_frame(&input, frames);
        let _ = preview.take_shader_errors(); // エラーのお知らせは出力の合成の方で出すので、ここでは捨てる
    }

    // 映像の毎フレーム処理：再生するトラックを合わせる → 最新フレームを回収 → GPU で合成（render.rs）
    fn update_video(&mut self, ctx: &egui::Context) {
        let idx = self.active_index();
        let scene = &self.project.scenes[idx];
        self.play
            .sync_scene(scene, &self.project.assets, &self.workspace_dir);
        let frames = self.play.collect_frames();
        // Standby（読み込み済み）：A/B で編集したら先読みのプレイヤーも合わせる（切り替えた瞬間に読み直さないため）
        let standby_scene = self
            .standby
            .as_ref()
            .filter(|s| matches!(s.phase, LoadPhase::Ready))
            .and_then(|s| self.project.scenes.iter().find(|sc| sc.id == s.scene));
        if let (Some(sc), Some(p)) = (standby_scene, &mut self.standby_play) {
            p.sync_scene(sc, &self.project.assets, &self.workspace_dir);
        }

        let Some(renderer) = &mut self.renderer else {
            self.outputs = RenderOutputs::default();
            return;
        };
        renderer.set_output_size(self.settings.output_width, self.settings.output_height);
        if let Some(sc) = standby_scene {
            renderer.prewarm_effects(sc); // Standby のシーンで使うエフェクトを前もって作る（1フレーム1つ）
        }
        let input = RenderInput {
            scene,
            master_effects: &self.project.master_effects,
            master_opacity: self.project.master_opacity,
            time_sec: ctx.input(|i| i.time) as f32,
            assets: &self.project.assets,
            workspace: &self.workspace_dir,
            beat: self.beat.total_beats,
            bpm: self.project.bpm,
            bar_beats: self.settings.link_quantum,
            dt_sec: ctx.input(|i| i.stable_dt),
            shader_max_height: self.settings.shader_max_height,
        };
        self.outputs = renderer.render_frame(&input, frames);
    }
}

impl GiockieTestApp {
    // 起動時に1回だけ呼ぶ。wgpu が使えれば GPU 合成を用意する
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut app = Self::default();
        app.main_hwnd = crate::frontend::screens::window_handle_of(cc);
        let inputs = app.settings.midi_inputs.clone();
        app.midi.refresh(&inputs); // 環境設定で選んである MIDI デバイスを開く
        if app.settings.link_enabled {
            app.link.set_enabled(true, app.project.bpm as f64); // 前回オンにしていたら Link に参加
        }
        match &cc.wgpu_render_state {
            Some(state) => {
                app.renderer = Some(VjRenderer::new(
                    state,
                    app.settings.output_width,
                    app.settings.output_height,
                ));
            }
            None => app.status_text = "wgpu が使えないため映像を合成できません".to_owned(),
        }
        // 負荷の表示：描画に使っている GPU を測る（ベンダー ID・デバイス ID で見分ける）
        let gpu_id = cc.wgpu_render_state.as_ref().map(|s| {
            let info = s.adapter.get_info();
            (info.vendor, info.device)
        });
        app.sysmon = Some(crate::function::sysmon::SysMonitor::start(gpu_id));
        // [FX] のサムネイルを作るスレッド（合成と同じ GPU を使う）
        app.shader_thumbs =
            cc.wgpu_render_state.as_ref().map(|s| ShaderThumbWorker::start(s.device.clone(), s.queue.clone()));
        app
    }
}

impl eframe::App for GiockieTestApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.perf.tick(ctx.input(|i| i.time), frame.info().cpu_usage, self.sysmon.as_ref());

        // ---- 毎フレームの更新 ----
        let dt = ctx.input(|i| i.stable_dt);
        self.update_link();
        self.beat = match self.link_status {
            Some(st) => self
                .clock
                .follow_link(self.project.bpm, st.beat, st.phase, self.settings.link_quantum),
            None => self.clock.update(self.project.bpm, dt),
        };
        // Mod の値をアサイン先に書き込む（UI と合成の両方がこの値を使う）
        let (beat, time) = (self.beat, ctx.input(|i| i.time) as f32);
        // MIDI → 割り当て先。Mod がアサインされている所を MIDI で動かしたら、しばらく Mod は書かない（MIDI が勝つ）
        let now = ctx.input(|i| i.time);
        self.handle_midi(now);
        self.midi_hold.retain(|_, h| h.until() > now); // 離したもの → この下から Mod がまた書く
        let held = &self.midi_hold;
        self.project.apply_mods_except(
            |m| crate::function::clock::mod_value(m, &beat, time),
            |t| held.contains_key(&t),
        );
        self.mod_spots.clear();
        self.midi_spots.clear();
        self.poll_standby();
        self.handle_file_drop(&ctx);
        self.poll_shader_thumbs(&ctx);
        self.poll_reload_thumbs(&ctx);
        self.handle_shortcuts(&ctx);
        self.show_notices(&ctx);
        self.settings_window(&ctx);
        self.update_video(&ctx);
        self.update_preview(&ctx);
        self.fullscreen_output(&ctx);
        ctx.request_repaint(); // BPM ランプと S 点滅のため常に再描画

        // ---- レイアウト（Panel は外側から順に出す） ----
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.weak(&self.status_text);
        });

        // 右列：上段・中段より先に出して、上から下まで1本につなげる
        //   上：そざい setting（上段と同じ高さ）／ 下：そざいパレット ＋ [Go Node]
        egui::Panel::right("palette")
            .exact_size(PALETTE_WIDTH)
            .show(ui, |ui| {
                ui.add_space(4.0);
                egui::ScrollArea::vertical()
                    .id_salt("asset_setting")
                    .max_height(TOP_HEIGHT - 8.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.asset_setting_panel(ui));
                ui.separator();
                ui.strong("そざい");
                self.palette(ui);
            });

        // 上段・中段は右列の左側だけに出る（BPM バーも中段の右端＝右列のすぐ左に来る）
        egui::Panel::top("top_area")
            .exact_size(TOP_HEIGHT)
            .show(ui, |ui| {
                ui.add_space(4.0);
                self.top_area(ui);
            });

        egui::Panel::top("scene_bar").show(ui, |ui| {
            ui.add_space(2.0);
            self.scene_bar(ui);
            ui.add_space(2.0);
        });

        egui::CentralPanel::default().show(ui, |ui| match self.ui_sel.screen {
            ScreenMode::Normal => self.decks_area(ui),
            ScreenMode::Node => {
                ui.centered_and_justified(|ui| ui.heading("ノードエディター（第2段階）"));
            }
        });

        // 全部描いた後（アサインできる場所が出そろってから）
        self.with_view_mods(|s| s.listen_overlay(&ctx));
        self.midi_overlay(&ctx);
        self.effect_picker(&ctx);
    }

    fn on_exit(&mut self) {
        self.save_settings();
    }
}
