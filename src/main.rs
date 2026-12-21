// フォルダごとに読み込む（中身は各フォルダの mod.rs。C++の #include に相当）
mod backend; // src/backend/  … 映像・データ（合成・再生・保存・設定・型）
mod frontend; // src/frontend/ … 画面（操作画面・全画面出力のモニター）
mod function; // src/function/ … 単体の機能（BPM・Link・MIDI・OS 判定・負荷）

use frontend::app::{self, GiockieTestApp};

fn main() -> eframe::Result<()> {
    let mut options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 720.0])
            .with_title("giockie-test (Rust + wgpu)"),
        ..Default::default()
    };
    request_gpu_timer(&mut options);

    eframe::run_native(
        "giockie-test",
        options,
        Box::new(|cc| {
            app::setup_japanese_font(&cc.egui_ctx); // 日本語フォントを読み込む
            app::setup_style(&cc.egui_ctx); // 角丸なし・落ち着いた配色
            Ok(Box::new(GiockieTestApp::new(cc))) // GPU 合成（VjRenderer）もここで用意する
        }),
    )
}

// GPU の時間を測る機能（TIMESTAMP_QUERY）を、GPU が対応していれば使えるようにする
//   [FX] の「重い時は解像度を落とす」（render.rs の ShaderTimer）で、シェーダー1本の描画時間を測るのに使う
fn request_gpu_timer(options: &mut eframe::NativeOptions) {
    use eframe::egui_wgpu::{WgpuSetup, wgpu};
    if let WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        let base = setup.device_descriptor.clone();
        setup.device_descriptor = std::sync::Arc::new(move |adapter| {
            let mut desc = base(adapter);
            desc.required_features |= adapter.features() & wgpu::Features::TIMESTAMP_QUERY;
            desc
        });
    }
}
