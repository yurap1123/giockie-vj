// 動画出力（設定 → 動画出力）
//   [● REC]（出力の横 / このタブ）で出力（Main）を録画 → 止めるとこのタブに出る
//   → プリセット・ビットレートなどを選び、録画の中の範囲（開始〜終了コマ）を選んで書き出す。
//   書き出す長さが範囲より長い時は、範囲をくり返して埋める。音は入らない。
//   中身（録画・ffmpeg）は backend/recorder.rs

use super::*;
use crate::backend::recorder::{
    ExportJob, ExportRequest, PreviewWorker, Recorder, RecordingInfo, command_preview, default_file_name, detect_hw_encoders,
    pick_hw,
};

const PREVIEW_W: f32 = 480.0; // プレビューの横幅（画面上）

// 範囲指定の画面の状態（保存しない）
#[derive(Default)]
pub struct ExportView {
    pub cur: u64,        // プレビューしているコマ
    pub start: u64,      // 範囲の開始コマ
    pub end: u64,        // 範囲の終了コマ（含む）
    pub out_frames: u64, // 書き出す長さ（コマ）
    pub preview: Option<egui::TextureHandle>,
    pub shown: Option<u64>,     // プレビューに出ているコマ
    pub requested: Option<u64>, // 最後に頼んだコマ
    pub worker: Option<PreviewWorker>,
    pub hw_encoders: Option<Vec<String>>, // 見つかった GPU のエンコーダ（None = まだ探していない）
    pub hw_detect: Option<Receiver<Vec<String>>>,
}

impl ExportView {
    // 新しい録画：範囲を全部・長さを録画と同じにする
    fn reset(&mut self, rec: &RecordingInfo) {
        let last = rec.frames.saturating_sub(1);
        self.cur = 0;
        self.start = 0;
        self.end = last;
        self.out_frames = rec.frames.max(1);
        self.shown = None;
        self.requested = None;
    }
}

fn fmt_time(frames: u64, fps: u32) -> String {
    let secs = frames as f64 / fps.max(1) as f64;
    let m = (secs / 60.0).floor();
    format!("{:02}:{:05.2}", m as u64, secs - m * 60.0)
}

impl GiockieTestApp {
    // ============================================================
    // 毎フレーム（update_video の後）：録画・書き出しを進める
    // ============================================================

    pub(super) fn record_tick(&mut self, ctx: &egui::Context) {
        if let Some(r) = &mut self.renderer {
            r.set_capture(self.recorder.is_some());
            let frames = r.take_captured();
            if let Some(rec) = &mut self.recorder {
                for f in frames {
                    rec.push(f);
                }
            }
        }
        if let Some(job) = &mut self.export_job
            && let Some(result) = job.poll()
        {
            let out = job.output.display().to_string();
            self.export_job = None;
            match result {
                Ok(()) => self.status_text = format!("書き出しました: {out}"),
                Err(e) if e == "キャンセルしました" => self.status_text = "書き出しをキャンセルしました".to_owned(),
                Err(e) => self.notices.push(Notice { title: "書き出せませんでした".to_owned(), body: e, is_error: true }),
            }
        }
        // プレビュー：届いた絵を出し、出ているコマと違えば頼む
        let v = &mut self.export_view;
        if let Some(w) = &v.worker {
            while let Ok((frame, img)) = w.rx.try_recv() {
                let ci = egui::ColorImage::from_rgba_unmultiplied([img.width, img.height], &img.rgba);
                match &mut v.preview {
                    Some(t) => t.set(ci, egui::TextureOptions::LINEAR),
                    None => v.preview = Some(ctx.load_texture("export_preview", ci, egui::TextureOptions::LINEAR)),
                }
                v.shown = Some(frame);
            }
        }
        if let Some(rx) = &v.hw_detect
            && let Ok(found) = rx.try_recv()
        {
            v.hw_encoders = Some(found);
            v.hw_detect = None;
        }
    }

    // 録画を始める／止める
    pub(super) fn toggle_recording(&mut self) {
        if let Some(rec) = self.recorder.take() {
            let dropped = rec.dropped;
            match rec.finish() {
                Ok(info) => {
                    self.status_text = format!(
                        "録画しました: {}（{} コマ）{}",
                        fmt_time(info.frames, info.fps),
                        info.frames,
                        if dropped > 0 { format!(" ※ 処理が追いつかず {dropped} コマ落ちました") } else { String::new() }
                    );
                    self.export_view.reset(&info);
                    self.recording = Some(info);
                    // そのまま範囲を選べるように 動画出力 を開く
                    self.settings_open = true;
                    self.settings_tab = SettingsTab::Export;
                }
                Err(e) => self.notices.push(Notice { title: "録画できませんでした".to_owned(), body: e, is_error: true }),
            }
            return;
        }
        if self.renderer.is_none() {
            self.notices.push(Notice {
                title: "録画できません".to_owned(),
                body: "GPU 合成が使えないので出力がありません".to_owned(),
                is_error: true,
            });
            return;
        }
        if self.export_job.is_some() {
            self.notices.push(Notice {
                title: "録画できません".to_owned(),
                body: "書き出しが終わってから録画してください（前の録画を消して始めるため）".to_owned(),
                is_error: true,
            });
            return;
        }
        let (w, h) = (self.settings.output_width, self.settings.output_height);
        match Recorder::start(w, h, self.settings.export.record_fps) {
            Ok(r) => {
                self.recording = None; // 前の録画のファイルは消えた
                self.export_view.preview = None;
                self.recorder = Some(r);
                self.status_text = "録画中…".to_owned();
            }
            Err(e) => self.notices.push(Notice { title: "録画できませんでした".to_owned(), body: e, is_error: true }),
        }
    }

    // [● REC] ボタン（出力の横と、動画出力タブで使う）
    pub(super) fn rec_button(&mut self, ui: &mut egui::Ui) {
        let (text, fill, fg) = match &self.recorder {
            Some(r) => {
                let secs = r.started_at.elapsed().as_secs();
                (format!("■ {:02}:{:02}", secs / 60, secs % 60), C_MUTE, egui::Color32::WHITE)
            }
            None => ("● REC".to_owned(), C_BTN, egui::Color32::from_rgb(240, 90, 90)),
        };
        let btn = egui::Button::new(egui::RichText::new(text).size(11.0).color(fg).strong()).fill(fill).small();
        let hover = if self.recorder.is_some() {
            "録画を止める → 設定の「動画出力」で範囲を選んで書き出す"
        } else {
            "出力（Main）を録画する。止めると 設定 → 動画出力 で書き出せる"
        };
        if ui.add(btn).on_hover_text(hover).clicked() {
            self.toggle_recording();
        }
    }

    // ============================================================
    // 設定 → 動画出力
    // ============================================================

    pub(super) fn settings_export(&mut self, ui: &mut egui::Ui) {
        if self.export_view.hw_encoders.is_none() && self.export_view.hw_detect.is_none() {
            self.export_view.hw_detect = Some(detect_hw_encoders());
        }
        egui::ScrollArea::vertical().id_salt("export_scroll").show(ui, |ui| {
            // ---- 録画 ----
            egui::CollapsingHeader::new("録画").default_open(true).show(ui, |ui| {
                egui::Grid::new("export_rec").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                    ui.label("録画");
                    ui.horizontal(|ui| {
                        self.rec_button(ui);
                        match (&self.recorder, &self.recording) {
                            (Some(r), _) => {
                                let info = r.info();
                                ui.label(format!("{} コマ", info.frames));
                                if r.dropped > 0 {
                                    ui.colored_label(egui::Color32::from_rgb(230, 180, 60), format!("落ちたコマ {}", r.dropped))
                                        .on_hover_text("PC の処理が追いつかなかったコマ（前のコマがくり返されます）。録画のコマ数を下げると減ります");
                                }
                            }
                            (None, Some(rec)) => {
                                ui.weak(format!("録画あり：{}（{} コマ・{}fps）", fmt_time(rec.frames, rec.fps), rec.frames, rec.fps));
                            }
                            (None, None) => {
                                ui.weak("まだ録画がありません");
                            }
                        }
                    });
                    ui.end_row();

                    ui.label("コマ数");
                    ui.add_enabled_ui(self.recorder.is_none(), |ui| {
                        egui::ComboBox::from_id_salt("record_fps")
                            .selected_text(format!("{} fps", self.settings.export.record_fps))
                            .show_ui(ui, |ui| {
                                for f in RECORD_FPS_CHOICES {
                                    ui.selectable_value(&mut self.settings.export.record_fps, f, format!("{f} fps"));
                                }
                            });
                    });
                    ui.end_row();

                    ui.label("解像度");
                    ui.weak(format!(
                        "{}×{}（環境設定の出力解像度）",
                        self.settings.output_width, self.settings.output_height
                    ));
                    ui.end_row();
                });
                ui.weak("録画は一時フォルダに置かれ、次に録画した時とアプリを閉じた時に消えます");
            });

            // ---- エンコード設定 ----
            egui::CollapsingHeader::new("エンコード設定").default_open(true).show(ui, |ui| {
                self.export_encode_settings(ui);
            });

            // ---- 範囲指定 ----
            egui::CollapsingHeader::new("範囲指定").default_open(true).show(ui, |ui| match self.recording.clone() {
                Some(rec) => self.export_range(ui, &rec),
                None => {
                    ui.weak("[● REC] で出力を録画すると、ここで範囲を選んで書き出せます");
                }
            });
        });
    }

    fn export_encode_settings(&mut self, ui: &mut egui::Ui) {
        let hw_found = self.export_view.hw_encoders.clone();
        let s = &mut self.settings.export;
        egui::Grid::new("export_enc").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("プリセット");
            egui::ComboBox::from_id_salt("export_format")
                .selected_text(s.format.label())
                .width(220.0)
                .show_ui(ui, |ui| {
                    for f in ExportFormat::ALL {
                        ui.selectable_value(&mut s.format, f, f.label());
                    }
                });
            ui.end_row();

            if s.format.has_bitrate() {
                ui.label("映像ビットレート");
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("bitrate_mode")
                        .selected_text(if s.bitrate_auto { "自動（画質で決める）" } else { "固定ビットレート" })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut s.bitrate_auto, true, "自動（画質で決める）");
                            ui.selectable_value(&mut s.bitrate_auto, false, "固定ビットレート");
                        });
                    ui.add_enabled(
                        !s.bitrate_auto,
                        egui::DragValue::new(&mut s.bitrate_kbps).range(100..=500_000).speed(100.0).suffix(" kbps"),
                    );
                });
                ui.end_row();
            }

            if s.format.hw_prefix().is_some() {
                ui.label("ハードウェアエンコード");
                ui.horizontal(|ui| {
                    let available = hw_found.as_ref().map(|f| {
                        let prefix = s.format.hw_prefix().unwrap_or_default();
                        f.iter().find(|e| e.starts_with(prefix)).cloned()
                    });
                    match available {
                        None => {
                            ui.add_enabled(false, egui::Checkbox::new(&mut s.hardware, ""));
                            ui.weak("GPU のエンコーダを探しています…");
                        }
                        Some(None) => {
                            ui.add_enabled(false, egui::Checkbox::new(&mut false, ""));
                            ui.weak("この PC では使えません（ソフトウェアで書き出します）");
                        }
                        Some(Some(enc)) => {
                            ui.checkbox(&mut s.hardware, "")
                                .on_hover_text("GPU で書き出す（速い。同じビットレートだと少し画質が落ちることがある）");
                            ui.weak(enc);
                        }
                    }
                });
                ui.end_row();
            }

            if s.format.is_animated_image() {
                ui.label("コマ数");
                ui.add(egui::DragValue::new(&mut s.anim_fps).range(1..=60).suffix(" fps"));
                ui.end_row();
                ui.label("横幅");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut s.anim_width).range(0..=7680).speed(8.0).suffix(" px"));
                    ui.weak("0 = 録画と同じ（縦は縦横比で決まる）");
                });
                ui.end_row();
            }
            if s.format == ExportFormat::Webp {
                ui.label("画質");
                ui.add(egui::Slider::new(&mut s.webp_quality, 0..=100));
                ui.end_row();
            }
            if s.format == ExportFormat::Hap {
                ui.label("種類");
                egui::ComboBox::from_id_salt("hap_variant")
                    .selected_text(match s.hap {
                        HapVariant::Hap => "HAP（軽い）",
                        HapVariant::HapQ => "HAP Q（高画質）",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut s.hap, HapVariant::Hap, "HAP（軽い）");
                        ui.selectable_value(&mut s.hap, HapVariant::HapQ, "HAP Q（高画質）");
                    });
                ui.end_row();
            }
            if s.format == ExportFormat::ProRes {
                ui.label("プロファイル");
                egui::ComboBox::from_id_salt("prores_profile")
                    .selected_text(PRORES_PROFILES[s.prores_profile.min(3) as usize])
                    .show_ui(ui, |ui| {
                        for (i, name) in PRORES_PROFILES.iter().enumerate() {
                            ui.selectable_value(&mut s.prores_profile, i as u8, *name);
                        }
                    });
                ui.end_row();
            }

            ui.label("追加コマンド");
            ui.add(
                egui::TextEdit::singleline(&mut s.extra_args)
                    .hint_text("例: -tune film（ffmpeg のオプション。出力ファイルの直前に入る）")
                    .desired_width(f32::INFINITY),
            );
            ui.end_row();

            ui.label("プレビュー");
            let hw = hw_found.as_deref().and_then(|f| pick_hw(s, f));
            ui.add(egui::Label::new(egui::RichText::new(command_preview(s, hw)).monospace().weak()).wrap());
            ui.end_row();
        });
    }

    fn export_range(&mut self, ui: &mut egui::Ui, rec: &RecordingInfo) {
        let last = rec.frames.saturating_sub(1);
        if self.export_view.worker.is_none() {
            self.export_view.worker = Some(PreviewWorker::new());
        }

        // プレビュー（今のコマ）
        let aspect = rec.height as f32 / rec.width.max(1) as f32;
        let size = egui::vec2(PREVIEW_W, PREVIEW_W * aspect);
        ui.vertical_centered(|ui| {
            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            ui.painter().rect_filled(rect, 2.0, egui::Color32::BLACK);
            if let Some(t) = &self.export_view.preview {
                ui.painter().image(t.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
            }
            if self.export_view.shown != Some(self.export_view.cur) {
                ui.painter().text(rect.right_bottom() - egui::vec2(6.0, 6.0), egui::Align2::RIGHT_BOTTOM, "…", egui::FontId::proportional(14.0), egui::Color32::GRAY);
            }
        });

        let v = &mut self.export_view;
        // シークバーとコマ送り
        ui.horizontal(|ui| {
            if ui.small_button("⏮").on_hover_text("最初のコマ").clicked() {
                v.cur = 0;
            }
            if ui.small_button("◀").on_hover_text("1コマ戻る").clicked() {
                v.cur = v.cur.saturating_sub(1);
            }
            if ui.small_button("▶").on_hover_text("1コマ進む").clicked() {
                v.cur = (v.cur + 1).min(last);
            }
            if ui.small_button("⏭").on_hover_text("最後のコマ").clicked() {
                v.cur = last;
            }
            ui.spacing_mut().slider_width = (ui.available_width() - 70.0).max(80.0);
            ui.add(egui::Slider::new(&mut v.cur, 0..=last).show_value(false));
        });
        v.cur = v.cur.min(last);
        if v.requested != Some(v.cur)
            && let Some(w) = &v.worker
        {
            w.request(rec, v.cur);
            v.requested = Some(v.cur);
        }

        egui::Grid::new("export_range").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("現在のフレーム");
            ui.label(format!("{}（{}）", v.cur, fmt_time(v.cur, rec.fps)));
            ui.end_row();

            ui.label("動画範囲（フレーム）");
            ui.horizontal(|ui| {
                if ui.button("[…").on_hover_text("今のコマを開始にする").clicked() {
                    v.start = v.cur;
                }
                ui.add(egui::DragValue::new(&mut v.start).range(0..=last));
                ui.label("〜");
                ui.add(egui::DragValue::new(&mut v.end).range(0..=last));
                if ui.button("…]").on_hover_text("今のコマを終了にする").clicked() {
                    v.end = v.cur;
                }
                if ui.small_button("全部").on_hover_text("録画の最初から最後まで").clicked() {
                    v.start = 0;
                    v.end = last;
                }
            });
            ui.end_row();
            if v.start > v.end {
                std::mem::swap(&mut v.start, &mut v.end);
            }
            let range = v.end - v.start + 1;

            ui.label("範囲の長さ");
            ui.label(format!("{range} コマ（{}）", fmt_time(range, rec.fps)));
            ui.end_row();

            ui.label("書き出す長さ");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut v.out_frames).range(1..=rec.fps as u64 * 60 * 60).suffix(" コマ"));
                let mut secs = v.out_frames as f64 / rec.fps as f64;
                if ui.add(egui::DragValue::new(&mut secs).range(0.0..=3600.0).speed(0.1).fixed_decimals(2).suffix(" 秒")).changed() {
                    v.out_frames = ((secs * rec.fps as f64).round() as u64).max(1);
                }
                if ui.small_button("範囲と同じ").clicked() {
                    v.out_frames = range;
                }
            });
            ui.end_row();

            ui.label("");
            if v.out_frames > range {
                let times = v.out_frames as f64 / range as f64;
                ui.colored_label(C_SELECT, format!("範囲が足りないので、くり返して埋めます（約 {times:.1} 回）"));
            } else if v.out_frames < range {
                ui.weak("範囲の途中で終わります");
            } else {
                ui.weak("範囲をそのまま書き出します");
            }
            ui.end_row();
        });

        ui.add_space(6.0);
        // 書き出す
        match &self.export_job {
            Some(job) => {
                let p = job.progress();
                ui.horizontal(|ui| {
                    ui.add(egui::ProgressBar::new(p).show_percentage().desired_width(ui.available_width() - 90.0));
                    if ui.button("キャンセル").clicked() {
                        job.cancel();
                    }
                });
                ui.weak(format!("書き出し中: {}", job.output.display()));
            }
            None => {
                let can = self.recorder.is_none();
                if ui
                    .add_enabled(can, egui::Button::new("書き出す…").min_size(egui::vec2(140.0, 28.0)))
                    .on_disabled_hover_text("録画を止めてから書き出してください")
                    .clicked()
                {
                    self.start_export(rec);
                }
            }
        }
    }

    fn start_export(&mut self, rec: &RecordingInfo) {
        let s = self.settings.export.clone();
        let ext = s.format.extension();
        let Some(mut path) = rfd::FileDialog::new()
            .set_title("動画を書き出す")
            .set_file_name(default_file_name(s.format))
            .add_filter(s.format.label(), &[ext])
            .save_file()
        else {
            return;
        };
        if path.extension().is_none_or(|e| !e.eq_ignore_ascii_case(ext)) {
            path.set_extension(ext);
        }
        let v = &self.export_view;
        let req = ExportRequest { recording: rec.clone(), start: v.start, end: v.end, out_frames: v.out_frames, output: path };
        let hw = v.hw_encoders.as_deref().and_then(|f| pick_hw(&s, f)).map(str::to_owned);
        self.save_settings();
        match ExportJob::start(req, &s, hw) {
            Ok(job) => self.export_job = Some(job),
            Err(e) => self.notices.push(Notice { title: "書き出せませんでした".to_owned(), body: e, is_error: true }),
        }
    }

    // アプリを閉じる時：録画を止め、書き出しをやめ、一時ファイルを消す
    pub(super) fn export_shutdown(&mut self) {
        if let Some(job) = &self.export_job {
            job.cancel();
        }
        // ffmpeg が止まるまで少し待つ（止まる前だと一時ファイルが消せない）
        if let Some(job) = &mut self.export_job {
            for _ in 0..100 {
                if job.poll().is_some() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        if let Some(rec) = self.recorder.take() {
            let _ = rec.finish();
        }
        let _ = std::fs::remove_dir_all(crate::backend::recorder::recording_dir());
    }
}
