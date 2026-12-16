mod app; // ← src/app.rs を読み込む宣言（C++の #include に相当）
mod clock; // BPM・tap・LFO
mod gpu; // GPU の部品（BlendPass 2→1 / EffectPass 1→1）
mod link; // Ableton Link（テンポ同期）
mod midi; // MIDI 入力（midir）
mod platform; // OS の見分け（OS ごとに出せる情報・使える機能の判定）
mod player; //playerをインクルード
mod project; // 保存・ファイル管理
mod render; // GPU 合成
mod screens; // 全画面出力のモニター一覧
mod settings; // 環境設定（settings.json）の読み書き
mod sysmon; // CPU・RAM・GPU・VRAM の負荷（出力の右に出す）
mod types; //typesをインクルード

use app::GiockieTestApp;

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
