// フォルダごとに読み込む（中身は各フォルダの mod.rs。C++の #include に相当）
mod backend; // src/backend/  … 映像・データ（合成・再生・保存・設定・型）
mod frontend; // src/frontend/ … 画面（操作画面・全画面出力のモニター）
mod function; // src/function/ … 単体の機能（BPM・Link・MIDI・OS 判定・負荷）

use frontend::app::{self, GiockieTestApp};

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 720.0])
            .with_title("giockie-test (Rust + wgpu)"),
        ..Default::default()
    };

    eframe::run_native(
        "giockie-test",
        options,
        Box::new(|cc| {
            app::setup_japanese_font(&cc.egui_ctx); // 日本語フォントを読み込む
            Ok(Box::new(GiockieTestApp::new(cc))) // GPU 合成（VjRenderer）もここで用意する
        }),
    )
}
