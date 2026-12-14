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
use crate::render::RenderOutputs;
use crate::types::*;
use eframe::egui;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;

// サイズの目安（見た目調整はここをいじる）
const TOP_HEIGHT: f32 = 230.0;
const PALETTE_WIDTH: f32 = 230.0;
const FADER_WIDTH: f32 = 56.0;
const TRACK_HEAD_WIDTH: f32 = 150.0;
const BLOCK_SIZE: egui::Vec2 = egui::vec2(64.0, 36.0);
const ROW_HEIGHT: f32 = 48.0;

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
    pub play: PlayManager,
    pub outputs: RenderOutputs,
    pub status_text: String,
}

impl Default for GiockieTestApp {
    fn default() -> Self {
        // ※アプリ起動時に1回だけ ffmpeg.exe を準備する
        let _ = ffmpeg_sidecar::download::auto_download();
        Self {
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
            outputs: RenderOutputs::default(),
            status_text: "Ready".to_owned(),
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
            ui.strong("Efect（Master）");
            egui::ScrollArea::vertical()
                .id_salt("effects")
                .max_height(TOP_HEIGHT - 30.0)
                .show(ui, |ui| {
                    for fx in &mut self.project.master_effects {
                        ui.horizontal(|ui| {
                            ui.add_sized([90.0, 18.0], egui::Label::new(fx.kind.def().name));
                            ui.add(egui::Slider::new(&mut fx.knob, 0..=255));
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
        let (side, track, slot) = (sel.selected_deck, sel.selected_track as usize, sel.selected_slot as usize);
        let asset_name = self.project.scenes[idx].deck(side).tracks[track].slots[slot]
            .asset_id
            .map(|id| self.asset_name(id));

        ui.vertical(|ui| {
            ui.strong("そざい setting");
            ui.weak(format!("{} / track {} / block {}", deck_name(side), track + 1, slot + 1));
            let s = &mut self.project.scenes[idx].deck_mut(side).tracks[track].slots[slot];
            let Some(name) = asset_name else {
                ui.weak("（ブロックが空です）");
                return;
            };
            ui.label(name);
            egui::Grid::new("slot_setting").num_columns(2).show(ui, |ui| {
                ui.label("速度");
                ui.add(egui::DragValue::new(&mut s.speed).speed(0.01).range(0.0..=8.0));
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
                    ui.add(egui::DragValue::new(&mut t.pos_x).speed(0.01).range(-1.0..=1.0));
                    ui.add(egui::DragValue::new(&mut t.pos_y).speed(0.01).range(-1.0..=1.0));
                });
                ui.end_row();
                ui.label("拡大/回転");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut t.scale).speed(0.01).range(0.0..=10.0));
                    ui.add(egui::DragValue::new(&mut t.rotation).speed(1.0).range(0.0..=360.0));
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
                self.standby = Some(StandbySlot { scene: id, phase: LoadPhase::Loading });
            }
            // 準備完了の S を押した → Active と入れ替え
            Some(s) if s.scene == id && matches!(s.phase, LoadPhase::Ready) => {
                self.project.active_scene = id;
                self.standby = None;
                self.status_text = "シーンを切り替えました".to_owned();
                // TODO(映像): Standby の PlayManager を Active に差し替える
            }
            Some(s) if s.scene == id => {} // 点滅中は待つ
            Some(_) => self.status_text = "先に Standby を解除してください（右クリック）".to_owned(),
        }
    }

    fn poll_standby(&mut self) {
        let Some(rx) = &self.standby_rx else { return };
        let Ok(result) = rx.try_recv() else { return };
        self.standby_rx = None;
        match result {
            StandbyResult::Ready { scene, manager: _ } => {
                if let Some(s) = &mut self.standby
                    && s.scene == scene
                {
                    s.phase = LoadPhase::Ready;
                }
            }
            StandbyResult::Failed { error, .. } => {
                self.standby = None;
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
            ui.allocate_ui(egui::vec2(deck_w, avail.y), |ui| self.deck_panel(ui, DeckSide::A));
            self.crossfader(ui, avail.y);
            ui.allocate_ui(egui::vec2(deck_w, avail.y), |ui| self.deck_panel(ui, DeckSide::B));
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
                if ui.add(egui::Slider::new(&mut v, 0..=255).vertical().show_value(false)).changed() {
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

        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            let scene = &mut self.project.scenes[idx];
            ui.horizontal(|ui| {
                ui.heading(deck_name(side));
                ui.separator();
                stepper(ui, "track", &mut scene.visible_tracks, 1, TRACKS_PER_DECK as u8);
                ui.separator();
                stepper(ui, "block", &mut scene.visible_slots, 1, SLOTS_PER_TRACK as u8);
            });
            ui.separator();

            let n_tracks = scene.visible_tracks as usize;
            egui::ScrollArea::both()
                .id_salt(("deck", side))
                .auto_shrink(false)
                .show(ui, |ui| {
                    for t in 0..n_tracks {
                        self.track_row(ui, side, t, visible[t]);
                    }
                });
        });
    }

    fn track_row(&mut self, ui: &mut egui::Ui, side: DeckSide, t: usize, visible: bool) {
        let idx = self.active_index();
        let n_slots = self.project.scenes[idx].visible_slots as usize;
        let is_sel_track = self.ui_sel.selected_deck == side && self.ui_sel.selected_track as usize == t;

        // 先に素材名とサムネを集めておく（借用の都合）
        let slot_info: Vec<(Option<AssetId>, String)> = self.project.scenes[idx].deck(side).tracks[t]
            .slots
            .iter()
            .map(|s| (s.asset_id, s.asset_id.map(|id| self.asset_name(id)).unwrap_or_default()))
            .collect();
        let active_slot = self.project.scenes[idx].deck(side).tracks[t].active_slot();

        let mut select_slot = None;
        let mut set_asset: Option<(usize, Option<AssetId>)> = None;

        ui.horizontal(|ui| {
            ui.set_height(ROW_HEIGHT);
            if !visible {
                ui.multiply_opacity(0.4); // Mute / Solo で消えているトラックは暗く
            }

            // ---- 左：選択中サムネ / M S / Opacity / blend ----
            ui.allocate_ui(egui::vec2(TRACK_HEAD_WIDTH, ROW_HEIGHT), |ui| {
                ui.horizontal(|ui| {
                    let thumb = active_slot
                        .and_then(|s| slot_info[s].0)
                        .and_then(|id| self.thumbnails.get(&id))
                        .map(|h| h.id());
                    let (rect, r) = ui.allocate_exact_size(egui::vec2(48.0, 27.0), egui::Sense::click());
                    ui.painter().rect_filled(rect, 2.0, egui::Color32::BLACK);
                    if let Some(id) = thumb {
                        egui::Image::new((id, rect.size())).paint_at(ui, rect);
                    }
                    if is_sel_track {
                        ui.painter().rect_stroke(rect, 2.0, egui::Stroke::new(2.0, egui::Color32::LIGHT_BLUE), egui::StrokeKind::Outside);
                    }
                    if r.clicked() {
                        self.ui_sel.selected_deck = side;
                        self.ui_sel.selected_track = t as u8;
                    }

                    let track = &mut self.project.scenes[idx].deck_mut(side).tracks[t];
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.toggle_value(&mut track.mute, "M");
                            ui.toggle_value(&mut track.solo, "S");
                            egui::ComboBox::from_id_salt(("blend", side, t))
                                .width(56.0)
                                .selected_text(blend_name(track.blend_mode))
                                .show_ui(ui, |ui| {
                                    for b in ALL_BLENDS {
                                        ui.selectable_value(&mut track.blend_mode, b, blend_name(b));
                                    }
                                });
                        });
                        ui.spacing_mut().slider_width = 80.0;
                        ui.add(egui::Slider::new(&mut track.opacity, 0.0..=1.0).show_value(false));
                    });
                });
            });

            ui.separator();

            // ---- 右：ブロック ----
            for (s, (asset, name)) in slot_info.iter().enumerate().take(n_slots) {
                let (rect, r) = ui.allocate_exact_size(BLOCK_SIZE, egui::Sense::click());
                let is_active = active_slot == Some(s);
                let is_sel = is_sel_track && self.ui_sel.selected_slot as usize == s;
                let hovering_drop = r.dnd_hover_payload::<AssetId>().is_some();

                let bg = if hovering_drop {
                    egui::Color32::from_rgb(40, 70, 110)
                } else if asset.is_some() {
                    egui::Color32::from_gray(30)
                } else {
                    egui::Color32::from_gray(55)
                };
                ui.painter().rect_filled(rect, 3.0, bg);
                if let Some(tex) = asset.and_then(|id| self.thumbnails.get(&id)) {
                    egui::Image::new((tex.id(), rect.size())).paint_at(ui, rect.shrink(2.0));
                } else if asset.is_some() {
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, name, egui::FontId::proportional(10.0), egui::Color32::LIGHT_GRAY);
                }
                if is_active {
                    ui.painter().rect_stroke(rect, 3.0, egui::Stroke::new(2.0, egui::Color32::from_rgb(255, 170, 0)), egui::StrokeKind::Inside);
                }
                if is_sel {
                    ui.painter().rect_stroke(rect, 3.0, egui::Stroke::new(1.5, egui::Color32::LIGHT_BLUE), egui::StrokeKind::Outside);
                }

                // 右上の開放ボタン
                if asset.is_some() {
                    let x_rect = egui::Rect::from_min_size(rect.right_top() + egui::vec2(-14.0, 0.0), egui::vec2(14.0, 14.0));
                    if ui.put(x_rect, egui::Button::new("×").small().frame(false)).clicked() {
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
        if let Some(s) = select_slot {
            track.select_slot(s);
            self.ui_sel.selected_deck = side;
            self.ui_sel.selected_track = t as u8;
            self.ui_sel.selected_slot = s as u8;
        }
    }

    // ============================================================
    // 右：そざいパレット ＋ Go Node
    // ============================================================

    fn palette(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (kind, label) in [(AssetKind::Hap, "Vid"), (AssetKind::Pic, "Pic"), (AssetKind::Spout, "Spout")] {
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
            if ui.add_sized([ui.available_width(), 28.0], egui::Button::new(label)).clicked() {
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
            if items.is_empty() {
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
                            ui.add(egui::Label::new(egui::RichText::new(name).small()).truncate());
                        });
                    });
                }
            });
        });
    }

    // OS からファイルが D&D された時（とりあえずどこに落としても素材パレットへ）
    fn handle_file_drop(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        for path in dropped {
            match crate::project::import_to_hap(&path, &self.workspace_dir) {
                Ok(mut asset) => {
                    asset.id = AssetId(self.project.assets.iter().map(|a| a.id.0).max().unwrap_or(0) + 1);
                    if let Some(media) = crate::player::asset_media_path(&asset, &self.workspace_dir)
                        && let Some(frame) = crate::player::extract_thumbnail(&media)
                    {
                        let img = egui::ColorImage::from_rgba_unmultiplied([frame.width, frame.height], &frame.rgba);
                        let tex = ctx.load_texture(format!("asset_{}", asset.id.0), img, egui::TextureOptions::LINEAR);
                        self.thumbnails.insert(asset.id, tex);
                    }
                    self.project.assets.push(asset);
                }
                Err(e) => self.status_text = format!("取り込み失敗: {e}"),
            }
        }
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
        // TODO(映像): self.play.sync_scene(...) / collect_frames() / VjRenderer::render_frame(...)
        let _ = self.active_scene();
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
