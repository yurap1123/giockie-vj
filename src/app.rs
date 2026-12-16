// UI（担当：UI チーム）
//
// 手書き図のレイアウト
//   上段：出力 / A出力・B出力 / Efect / mod / そざい setting
//   中段：シーンタブ ＋ BPM バー
//   下段：Deck A（8×8）｜縦クロスフェーダー｜Deck B（8×8）｜そざいパレット ＋ [Go Node]
//
// 今は「見た目だけ」。映像・保存・BPM は各チームのスタブ関数を呼んでいるだけ

use crate::clock::{BeatClock, ClockEngine};
use crate::player::{PlayManager, StandbyResult, start_standby_preload};
use crate::render::{RenderInput, RenderOutputs, VjRenderer};
use crate::types::*;
use eframe::egui;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};

// サイズの目安（見た目調整はここをいじる）
const TOP_HEIGHT: f32 = 230.0;
const PALETTE_WIDTH: f32 = 230.0;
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

// Deck の配色
const C_DECK_BG: egui::Color32 = egui::Color32::from_rgb(12, 12, 16);
const C_CARD_BG: egui::Color32 = egui::Color32::from_rgb(18, 18, 22);
const C_CARD_LINE: egui::Color32 = egui::Color32::from_rgb(48, 48, 54);
const C_BLOCK_BG: egui::Color32 = egui::Color32::from_rgb(8, 8, 10);
const C_BTN: egui::Color32 = egui::Color32::from_rgb(52, 52, 56);
const C_OPACITY: egui::Color32 = egui::Color32::from_rgb(126, 206, 148);
const C_HANDLE_LINE: egui::Color32 = egui::Color32::from_rgb(240, 120, 90);
const C_SOLO: egui::Color32 = egui::Color32::from_rgb(220, 170, 40);
const C_MUTE: egui::Color32 = egui::Color32::from_rgb(200, 70, 70);
const C_ACTIVE: egui::Color32 = egui::Color32::from_rgb(255, 170, 0);
const C_SELECT: egui::Color32 = egui::Color32::from_rgb(120, 180, 255);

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
    pub settings: AppSettings,             // 環境設定（TODO: settings.json から読む。今は初期値）
    pub settings_open: bool,               // 設定ウィンドウを開いているか
    pub settings_tab: SettingsTab,         // 設定ウィンドウのどのタブを見ているか
    pub renderer: Option<VjRenderer>,      // GPU 合成（wgpu が使えないときは None で、出力は空）
    pub outputs: RenderOutputs,
    pub status_text: String,
    // D&D の取り込み（別スレッド）の結果受け取り口と、処理中の件数
    pub import_tx: Sender<crate::project::ImportResult>,
    pub import_rx: Receiver<crate::project::ImportResult>,
    pub importing: Vec<PendingImport>, // 取り込み中（素材パレットに「Converting」の四角を出す）
    pub next_import_job: u64,
    pub unconverted: std::collections::HashSet<AssetId>, // HAP に変換できなかった素材（⚠ を付ける）
    pub notices: Vec<Notice>, // 画面に出すお知らせ（取り込み失敗・警告など）
}

// 取り込み中の1件（素材パレットの仮の四角）
pub struct PendingImport {
    pub job: u64,
    pub name: String,
    pub kind: AssetKind,
}

// 設定ウィンドウのタブ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    Environment,   // 環境設定（PCごと）
    MasterEffects, // マスターエフェクト（プロジェクト設定）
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
        let ffmpeg_status = match crate::player::ensure_ffmpeg() {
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
            notices: Vec::new(),
            project: Project::default(),
            workspace_dir: crate::project::get_workspace_dir(),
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
            settings: AppSettings::default(),
            settings_open: false,
            settings_tab: SettingsTab::Environment,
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
    ui.painter().rect_filled(rect, 4.0, egui::Color32::BLACK);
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
        .corner_radius(4.0),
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
        .rect_filled(fill, 4.0, C_MUTE.gamma_multiply(0.6));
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
        painter.rect_filled(body, 1.5, col);
    } else {
        painter.rect_stroke(body, 1.5, stroke, egui::StrokeKind::Middle);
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
        .corner_radius(3.0)
        .paint_at(ui, rect);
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
        egui::CornerRadius {
            nw: 0,
            ne: 0,
            sw: 4,
            se: 4,
        },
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
    painter.rect_filled(bar, bar_h / 2.0, egui::Color32::from_gray(40));
    let filled =
        egui::Rect::from_min_max(bar.min, egui::pos2(hx.max(bar.left() + bar_h), bar.max.y));
    painter.rect_filled(filled, bar_h / 2.0, C_OPACITY);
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
    painter.rect_filled(h_rect, 5.0, egui::Color32::from_rgb(44, 42, 56));
    painter.rect_stroke(
        h_rect,
        5.0,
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
                ui.label("出力");
                monitor(ui, egui::vec2(320.0, 180.0), self.outputs.main, "Main");
                // マスターOpacity（トラックと同じ見た目の横フェーダー。上段の高さに収まる細さ）
                opacity_bar(ui, &mut self.project.master_opacity, 320.0, 10.0)
                    .on_hover_text("マスターOpacity（Main を黒に向かって下げる）");
            });
            // A出力 / B出力
            ui.vertical(|ui| {
                ui.label("A出力");
                monitor(ui, egui::vec2(144.0, 81.0), self.outputs.a_out, "A");
                ui.label("B出力");
                monitor(ui, egui::vec2(144.0, 81.0), self.outputs.b_out, "B");
            });
            ui.separator();
            self.effect_panel(ui);
            ui.separator();
            self.mod_panel(ui);
            ui.separator();
            self.asset_setting_panel(ui);
        });
    }

    // Efect：第1段階はマスターエフェクト（ワンノブ）を並べる
    fn effect_panel(&mut self, ui: &mut egui::Ui) {
        ui.vertical(|ui| {
            ui.set_width(260.0);
            ui.horizontal(|ui| {
                ui.strong("Efect（Master）");
                // 設定ウィンドウのマスターエフェクトのタブへ飛ぶ
                if ui
                    .small_button("編集")
                    .on_hover_text("設定のマスターエフェクトのタブを開く")
                    .clicked()
                {
                    self.settings_open = true;
                    self.settings_tab = SettingsTab::MasterEffects;
                }
            });
            egui::ScrollArea::vertical()
                .id_salt("effects")
                .max_height(TOP_HEIGHT - 30.0)
                .show(ui, |ui| {
                    for fx in &mut self.project.master_effects {
                        ui.horizontal(|ui| {
                            ui.add_sized([90.0, 18.0], egui::Label::new(fx.name.as_str()));
                            ui.add(egui::Slider::new(&mut fx.knob, 0..=255));
                            // 数字の右：オン／オフ（オフでもノブの値は残る）
                            //   大きさは ON / OFF どちらでも同じ（「OFF」が入る幅に固定）
                            let (text, fill, fg) = if fx.enabled {
                                ("ON", C_ACTIVE, egui::Color32::BLACK)
                            } else {
                                ("OFF", C_BTN, egui::Color32::from_gray(140))
                            };
                            let btn = egui::Button::new(egui::RichText::new(text).size(12.0).color(fg).strong())
                                .fill(fill)
                                .corner_radius(4.0);
                            if ui
                                .add_sized([38.0, 22.0], btn)
                                .on_hover_text("マスターエフェクトのオン／オフ")
                                .clicked()
                            {
                                fx.enabled = !fx.enabled;
                            }
                        });
                    }
                });
        });
    }

    // mod：LFO 一覧
    fn mod_panel(&mut self, ui: &mut egui::Ui) {
        ui.vertical(|ui| {
            ui.set_width(200.0);
            ui.horizontal(|ui| {
                ui.strong("mod");
                if ui.small_button("+ LFO").clicked() {
                    let id = LfoId(self.project.lfos.iter().map(|l| l.id.0).max().unwrap_or(0) + 1);
                    self.project.lfos.push(LfoData {
                        id,
                        enabled: true,
                        source: LfoSource::Wave(Waveform::Sine),
                        rate: LfoRate::Beat(BeatDiv::One),
                        target: None,
                        depth: 1.0,
                    });
                }
            });
            egui::ScrollArea::vertical()
                .id_salt("lfos")
                .max_height(TOP_HEIGHT - 30.0)
                .show(ui, |ui| {
                    if self.project.lfos.is_empty() {
                        ui.weak("（LFO なし）");
                    }
                    let mut remove = None;
                    for (i, lfo) in self.project.lfos.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut lfo.enabled, "");
                            let target = match lfo.target {
                                None => "未設定".to_owned(),
                                Some(t) => format!("{t:?}"),
                            };
                            ui.label(target);
                            if ui.small_button("×").clicked() {
                                remove = Some(i);
                            }
                        });
                        ui.add(egui::Slider::new(&mut lfo.depth, 0.0..=1.0).text("depth"));
                    }
                    if let Some(i) = remove {
                        self.project.lfos.remove(i);
                    }
                });
        });
    }

    // そざい setting：選択中のブロックの個別設定
    fn asset_setting_panel(&mut self, ui: &mut egui::Ui) {
        let idx = self.active_index();
        let sel = &self.ui_sel;
        let (side, track, slot) = (
            sel.selected_deck,
            sel.selected_track as usize,
            sel.selected_slot as usize,
        );
        let asset_name = self.project.scenes[idx].deck(side).tracks[track].slots[slot]
            .asset_id
            .map(|id| self.asset_name(id));

        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.strong("そざい setting");
                // 画面右上：保存 / 開く / 設定ウィンドウ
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
            let mut release = false;
            for scene in &self.project.scenes {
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
                let r = ui
                    .selectable_label(is_active, format!("{mark} {}", scene.name))
                    .on_hover_text("クリック：Standby に読み込み / S点灯をクリック：切り替え\n右クリック：Standby 解除");
                if r.clicked() {
                    clicked = Some(scene.id);
                }
                if r.secondary_clicked() && standby.is_some() {
                    release = true;
                }
            }
            if ui.button("+").clicked() {
                let id = SceneId(self.project.scenes.iter().map(|s| s.id.0).max().unwrap_or(0) + 1);
                let name = format!("シーン{}", self.project.scenes.len() + 1);
                self.project.scenes.push(SceneData::new(id, &name));
            }
            if release {
                // Drop でメモリ解放
                self.standby = None;
                self.standby_rx = None;
                self.standby_play = None;
            }
            if let Some(id) = clicked {
                self.on_scene_clicked(id);
            }

            // 右寄せで BPM バー
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                for i in (0..4u8).rev() {
                    let on = self.beat.beat == i;
                    let color = if on { egui::Color32::from_rgb(255, 170, 0) } else { egui::Color32::DARK_GRAY };
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
                    ui.painter().rect_filled(rect, 3.0, color);
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, (i + 1).to_string(), egui::FontId::proportional(12.0), egui::Color32::BLACK);
                }
                if ui.button("tap").clicked()
                    && let Some(bpm) = self.clock.tap()
                {
                    self.project.bpm = bpm;
                }
                ui.add(egui::DragValue::new(&mut self.project.bpm).speed(0.1).range(20.0..=300.0).fixed_decimals(1));
                ui.label("BPM");
            });
        });
    }

    // シーンタブを押した時（仕様書 2. の遷移ルール）
    fn on_scene_clicked(&mut self, id: SceneId) {
        if id == self.project.active_scene {
            return;
        }
        match &self.standby {
            // Standby なし → そのシーンを裏読み込み開始（S 点滅）
            None => {
                let Some(scene) = self.project.scenes.iter().find(|s| s.id == id).cloned() else {
                    return;
                };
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
            // 準備完了の S を押した → Active と入れ替え
            Some(s) if s.scene == id && matches!(s.phase, LoadPhase::Ready) => {
                self.project.active_scene = id;
                self.standby = None;
                self.status_text = "シーンを切り替えました".to_owned();
                // Standby で先読みしたプレイヤー群を Active に差し替える（古い方は Drop で止まる）
                self.play = self.standby_play.take().unwrap_or_default();
            }
            Some(s) if s.scene == id => {} // 点滅中は待つ
            Some(_) => {
                self.status_text = "先に Standby を解除してください（右クリック）".to_owned()
            }
        }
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
                }
            }
            StandbyResult::Failed { error, .. } => {
                self.standby = None;
                self.standby_play = None;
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
        let idx = self.active_index();
        ui.allocate_ui(egui::vec2(FADER_WIDTH, height), |ui| {
            ui.vertical_centered(|ui| {
                ui.strong("A");
                // 縦スライダーは下が最小なので、上 = A（crossfader 0）になるよう反転
                let cf = &mut self.project.scenes[idx].crossfader;
                let mut v = 255 - *cf;
                ui.spacing_mut().slider_width = (height - 60.0).max(80.0);
                if ui
                    .add(
                        egui::Slider::new(&mut v, 0..=255)
                            .vertical()
                            .show_value(false),
                    )
                    .changed()
                {
                    *cf = 255 - v;
                }
                ui.strong("B");
            });
        });
    }

    fn deck_panel(&mut self, ui: &mut egui::Ui, side: DeckSide) {
        let idx = self.active_index();
        let visible: Vec<bool> = (0..TRACKS_PER_DECK)
            .map(|t| self.project.scenes[idx].is_track_visible(side, t))
            .collect();

        egui::Frame::new()
            .fill(C_DECK_BG)
            .stroke(egui::Stroke::new(1.0, C_CARD_LINE))
            .corner_radius(8.0)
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
                            .corner_radius(4.0)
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
                                        4.0,
                                        egui::Color32::from_rgb(36, 36, 40),
                                    );
                                    ui.painter().rect_stroke(
                                        rect,
                                        4.0,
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
                let idx = self.active_index();
                self.project.move_track(idx, side, from, to);
                self.play.move_track(side, from, to);
                if let Some(r) = &mut self.renderer {
                    r.move_track(side, from, to);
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
        let idx = self.active_index();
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
            painter.rect_filled(rect, 5.0, egui::Color32::from_rgb(14, 14, 18));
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
                5.0,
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
                    .corner_radius(6.0)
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
                                        if square_button(ui, "M", BTN, track.mute, C_MUTE)
                                            .on_hover_text("Mute")
                                            .clicked()
                                        {
                                            track.mute = !track.mute;
                                        }
                                        if square_button(ui, "S", BTN, track.solo, C_SOLO)
                                            .on_hover_text("Solo")
                                            .clicked()
                                        {
                                            track.solo = !track.solo;
                                        }
                                    });
                                },
                            );
                        });

                        // 2段目：Opacity
                        ui.add_enabled_ui(!locked, |ui| {
                            opacity_bar(ui, &mut track.opacity, ui.available_width(), BTN);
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
                let is_active = active_slot == Some(s);
                let is_sel = is_sel_track && self.ui_sel.selected_slot as usize == s;
                let hovering_drop = !locked && r.dnd_hover_payload::<AssetId>().is_some();

                let bg = if hovering_drop {
                    egui::Color32::from_rgb(30, 55, 90)
                } else {
                    C_BLOCK_BG
                };
                let painter = ui.painter();
                painter.rect_filled(rect, 5.0, bg);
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
                painter.rect_stroke(rect, 5.0, line, egui::StrokeKind::Inside);
                if is_active && is_sel {
                    painter.rect_stroke(
                        rect,
                        5.0,
                        egui::Stroke::new(1.5, C_SELECT),
                        egui::StrokeKind::Outside,
                    );
                }

                if locked {
                    continue;
                }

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
            }
        });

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
                ui.vertical_centered(|ui| ui.weak("ここに動画・画像を\nドラッグ＆ドロップ"));
            }
            ui.horizontal_wrapped(|ui| {
                for id in items {
                    let name = self.asset_name(id);
                    let thumb = self.thumbnails.get(&id).map(|t| t.id());
                    ui.dnd_drag_source(egui::Id::unique(("asset", id.0)), id, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(96.0);
                            monitor(ui, egui::vec2(96.0, 54.0), thumb, "");
                            if self.unconverted.contains(&id) {
                                // HAP に変換できなかった素材：左上に ⚠
                                let r = ui.min_rect();
                                let badge = egui::Rect::from_min_size(r.left_top() + egui::vec2(3.0, 3.0), egui::vec2(16.0, 16.0));
                                ui.painter().rect_filled(badge, 3.0, egui::Color32::from_rgb(235, 180, 60));
                                ui.painter().text(badge.center(), egui::Align2::CENTER_CENTER, "!", egui::FontId::proportional(12.0), egui::Color32::BLACK);
                                ui.interact(badge, ui.scope_id().with(("unconv", id.0)), egui::Sense::hover())
                                    .on_hover_text("HAP に変換できなかったので元の動画のまま入っています（再生が重いことがあります）");
                            }
                            ui.add(egui::Label::new(egui::RichText::new(name).small()).truncate());
                        });
                    });
                }
                // 取り込み中（HAP 変換中）の仮の四角
                let t = ui.input(|i| i.time);
                for p in pending {
                    ui.vertical(|ui| {
                        ui.set_width(96.0);
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(96.0, 54.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect, 4.0, egui::Color32::from_gray(20));
                        ui.painter().rect_stroke(rect, 4.0, egui::Stroke::new(1.0, egui::Color32::from_gray(70)), egui::StrokeKind::Inside);
                        let dots = ".".repeat((t * 2.0) as usize % 4);
                        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, format!("Converting{dots}"), egui::FontId::proportional(11.0), egui::Color32::from_gray(170));
                        ui.add(egui::Label::new(egui::RichText::new(&p.name).small().weak()).truncate());
                    });
                }
            });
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
            let Some(kind) = crate::project::asset_kind_of(&path) else {
                self.notices.push(Notice {
                    title: format!("取り込めませんでした: {name}"),
                    body: "対応していないファイルです（動画: mov mp4 m4v avi mkv webm wmv ／ 画像: png jpg jpeg bmp gif webp）".to_owned(),
                    is_error: true,
                });
                continue;
            };
            let job = self.next_import_job;
            self.next_import_job += 1;
            crate::project::start_import(
                job,
                path,
                self.workspace_dir.clone(),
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

        match crate::project::save_zip(&self.project, &self.workspace_dir, &save_path) {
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

        match crate::project::load_zip(&zip_path, &self.workspace_dir) {
            Ok(loaded) => {
                // 現在の再生状態・Standby・キャッシュをリセットして新プロジェクトに差し替え
                self.standby = None;
                self.standby_rx = None;
                self.standby_play = None;
                self.play = PlayManager::new();
                self.thumbnails.clear();
                self.unconverted.clear();
                self.project = loaded;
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
                ("✖", egui::Color32::from_rgb(230, 90, 90))
            } else {
                ("⚠", egui::Color32::from_rgb(235, 180, 60))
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

    // 設定ウィンドウ（仕様たたき台「8.設定・右上メニュー」）
    //   [環境設定] PCごと（AppSettings）。TODO: settings.json への保存はまだ（アプリを閉じると戻る）
    //   [マスターエフェクト] プロジェクト設定。プリセットの中身を写して Project.master_effects に並べる
    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut open = true;
        egui::Window::new("設定")
            .open(&mut open)
            .collapsible(false)
            .default_size([420.0, 320.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut self.settings_tab,
                        SettingsTab::Environment,
                        "環境設定",
                    );
                    ui.selectable_value(
                        &mut self.settings_tab,
                        SettingsTab::MasterEffects,
                        "マスターエフェクト",
                    );
                });
                ui.separator();
                match self.settings_tab {
                    SettingsTab::Environment => self.settings_environment(ui),
                    SettingsTab::MasterEffects => self.settings_master_effects(ui),
                }
            });
        self.settings_open = open;
    }

    fn settings_environment(&mut self, ui: &mut egui::Ui) {
        ui.weak("PC ごとの設定（プロジェクトには入りません）。※ まだファイルに保存されません");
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
        match action {
            Some((i, 0)) => {
                list.remove(i);
            }
            Some((i, d)) => list.swap(i, (i as i32 + d) as usize),
            None => {}
        }
        if list.is_empty() {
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

    // 映像の毎フレーム処理：再生するトラックを合わせる → 最新フレームを回収 → GPU で合成（render.rs）
    fn update_video(&mut self, ctx: &egui::Context) {
        let idx = self.active_index();
        let scene = &self.project.scenes[idx];
        self.play
            .sync_scene(scene, &self.project.assets, &self.workspace_dir);
        let frames = self.play.collect_frames();

        let Some(renderer) = &mut self.renderer else {
            self.outputs = RenderOutputs::default();
            return;
        };
        renderer.set_output_size(self.settings.output_width, self.settings.output_height);
        let input = RenderInput {
            scene,
            master_effects: &self.project.master_effects,
            master_opacity: self.project.master_opacity,
            time_sec: ctx.input(|i| i.time) as f32,
        };
        self.outputs = renderer.render_frame(&input, frames);
    }
}

impl GiockieTestApp {
    // 起動時に1回だけ呼ぶ。wgpu が使えれば GPU 合成を用意する
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut app = Self::default();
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
        app
    }
}

impl eframe::App for GiockieTestApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // ---- 毎フレームの更新（各チームのスタブを呼ぶだけ） ----
        let dt = ctx.input(|i| i.stable_dt);
        self.beat = self.clock.update(self.project.bpm, dt);
        self.poll_standby();
        self.handle_file_drop(&ctx);
        self.handle_shortcuts(&ctx);
        self.show_notices(&ctx);
        self.settings_window(&ctx);
        self.update_video(&ctx);
        ctx.request_repaint(); // BPM ランプと S 点滅のため常に再描画

        // ---- レイアウト（Panel は外側から順に出す） ----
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

        egui::Panel::bottom("status").show(ui, |ui| {
            ui.weak(&self.status_text);
        });

        egui::Panel::right("palette")
            .exact_size(PALETTE_WIDTH)
            .show(ui, |ui| {
                ui.strong("そざい");
                self.palette(ui);
            });

        egui::CentralPanel::default().show(ui, |ui| match self.ui_sel.screen {
            ScreenMode::Normal => self.decks_area(ui),
            ScreenMode::Node => {
                ui.centered_and_justified(|ui| ui.heading("ノードエディター（第2段階）"));
            }
        });
    }
}
