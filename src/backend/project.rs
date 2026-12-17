// 保存・ファイル管理
//
// 担当：保存ファイルチーム（今は空の関数だけ）
//   - AppData\Local\giockie-vj\workspace\hap\ を作る
//   - D&D された動画を /hap/ へコピー（必要なら HAP 変換）
//   - project.json ＋ /hap/ を無圧縮（Stored）で ZIP 保存 / 解凍ロード

#![allow(dead_code)]

use crate::backend::types::{AssetData, AssetId, AssetKind, Project};
use directories::ProjectDirs;
use ffmpeg_sidecar::command::FfmpegCommand;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use zip::ZipArchive;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

// 取り込める拡張子（小文字）
const VIDEO_EXTS: &[&str] = &["mov", "mp4", "m4v", "avi", "mkv", "webm", "wmv"];
const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "bmp", "gif", "webp"];
const SHADER_DROP_EXTS: &[&str] = &["fs", "frag", "glsl"]; // D&D でも [FX] に入る（.txt は設定の一覧からだけ）
// SVG も [Pic]。取り込む時に出力解像度に収まる大きさの PNG に描いて入れる（ffmpeg の多くは SVG を読めないため）
const SVG_EXTS: &[&str] = &["svg", "svgz"];

// AppData\Local\giockie-vj\workspace を取得（無ければ作る）
pub fn get_workspace_dir() -> PathBuf {
    let base = ProjectDirs::from("com", "giocatories", "giockie-vj")
        .map(|dirs| dirs.data_local_dir().to_path_buf())
        .unwrap_or_else(|| std::env::temp_dir().join("giockie-vj"));

    let dir = base.join("workspace");
    let _ = fs::create_dir_all(dir.join("hap"));
    dir
}

/// 動画を FFmpeg で HAP (.mov) に変換する
fn convert_to_hap(src_path: &Path, dest_path: &Path) -> Result<(), String> {
    // -c:v hap       : 映像コーデックを HAP にする
    // -format hap    : 標準の HAP 形式（Snappy圧縮で高速デコード）
    // -an            : 音声トラックを除去（VJ用途では不要＆軽量化）
    // -y             : 同名ファイルがあれば上書き
    let status = FfmpegCommand::new()
        .args(["-y"])
        .input(src_path.to_string_lossy().as_ref())
        .args(["-c:v", "hap", "-format", "hap", "-an"])
        .output(dest_path.to_string_lossy().as_ref())
        .spawn()
        .map_err(|e| format!("FFmpeg の起動に失敗しました: {e}"))?
        .wait()
        .map_err(|e| format!("FFmpeg の終了待機に失敗しました: {e}"))?;

    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "FFmpeg がエラー終了しました (code: {:?})",
            status.code()
        ))
    }
}

// 拡張子から素材の種類を判定する（動画でも画像でもなければ None）
pub fn asset_kind_of(path: &Path) -> Option<AssetKind> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if VIDEO_EXTS.contains(&ext.as_str()) {
        Some(AssetKind::Hap)
    } else if IMAGE_EXTS.contains(&ext.as_str()) || SVG_EXTS.contains(&ext.as_str()) {
        Some(AssetKind::Pic)
    } else if SHADER_DROP_EXTS.contains(&ext.as_str()) {
        Some(AssetKind::Shader)
    } else {
        None
    }
}

// /hap/ の中で重ならないファイル名を決める（あれば 名前_1.拡張子, 名前_2.拡張子 …）
fn unique_name(hap_dir: &Path, stem: &str, ext: &str) -> String {
    let make = |n: u32| match (n, ext.is_empty()) {
        (0, true) => stem.to_owned(),
        (0, false) => format!("{stem}.{ext}"),
        (n, true) => format!("{stem}_{n}"),
        (n, false) => format!("{stem}_{n}.{ext}"),
    };
    let mut n = 0;
    while hap_dir.join(make(n)).exists() {
        n += 1;
    }
    make(n)
}

// 取り込み結果。warning は「取り込めたが注意がある」とき（HAP 変換に失敗して元ファイルのまま入れた等）
pub struct Imported {
    pub asset: AssetData,
    pub warning: Option<String>,
}

// D&D 時に /hap/ へコピー＆必要なら HAP 変換して、素材パレットに入れる AssetData を返す
// （id は呼んだ側で振り直してよい）
// ⚠ HAP 変換は時間がかかるので UI スレッドから直接呼ばない（start_import を使う）
//   SVG は出力解像度（初期値 1920×1080）で PNG にする。解像度を指定するなら import_to_hap_detailed
pub fn import_to_hap(src_path: &Path, workspace: &Path) -> Result<AssetData, String> {
    let s = crate::backend::types::AppSettings::default();
    import_to_hap_detailed(src_path, workspace, (s.output_width, s.output_height)).map(|i| i.asset)
}

// import_to_hap と同じだが、警告（HAP 変換失敗など）も返す
//   output … 出力解像度（SVG はこの中に収まる大きさで PNG に描く）
pub fn import_to_hap_detailed(src_path: &Path, workspace: &Path, output: (u32, u32)) -> Result<Imported, String> {
    if !src_path.is_file() {
        return Err(format!("ファイルが見つかりません: {}", src_path.display()));
    }

    // 1. 拡張子から Vid(Hap) か Pic か判定（動画でも画像でもないファイルは取り込まない）
    let kind = asset_kind_of(src_path)
        .ok_or_else(|| format!("対応していないファイルです: {}", src_path.display()))?;
    let ext = src_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    // 2. コピー先フォルダ (workspace/hap) を確保
    let hap_dir = workspace.join("hap");
    fs::create_dir_all(&hap_dir).map_err(|e| format!("hapフォルダ作成失敗: {e}"))?;

    let stem = src_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("asset");

    // 3. 動画は HAP 変換（.mov）、SVG は PNG に描く、画像はそのままコピー
    let mut warning = None;
    let final_name = match kind {
        AssetKind::Pic if SVG_EXTS.contains(&ext.as_str()) => {
            let dest_name = unique_name(&hap_dir, stem, "png");
            rasterize_svg(src_path, &hap_dir.join(&dest_name), output)?;
            dest_name
        }
        AssetKind::Hap => {
            let dest_name = unique_name(&hap_dir, stem, "mov");
            match convert_to_hap(src_path, &hap_dir.join(&dest_name)) {
                Ok(()) => dest_name,
                Err(e) => {
                    // 失敗したら元ファイルをそのままコピーして使う（再生はできるが HAP より重い）
                    let _ = fs::remove_file(hap_dir.join(&dest_name)); // 途中まで書かれたファイルを消す
                    let fallback_name = unique_name(&hap_dir, stem, &ext);
                    fs::copy(src_path, hap_dir.join(&fallback_name))
                        .map_err(|copy_err| format!("HAP変換もコピーも失敗しました: {e} / {copy_err}"))?;
                    warning = Some(format!(
                        "HAP に変換できなかったので元の動画のまま取り込みました（再生が重くなることがあります）\n理由: {e}"
                    ));
                    fallback_name
                }
            }
        }
        _ => {
            let dest_name = unique_name(&hap_dir, stem, &ext);
            fs::copy(src_path, hap_dir.join(&dest_name)).map_err(|e| format!("コピー失敗: {e}"))?;
            dest_name
        }
    };

    // 4. AssetData として返す（source は /hap/ 内の相対パス）
    Ok(Imported {
        asset: AssetData {
            id: AssetId(0), // 呼び出し側で採番して上書きする
            kind,
            source: format!("hap/{final_name}"),
        },
        warning,
    })
}

// SVG を PNG に描く。縦横比はそのまま、max（出力解像度）の中に収まる一番大きい大きさにする（小さい SVG も拡大する）
//   背景は透明のまま。文字は PC に入っているフォントで描く（無いフォントは似たもので代わりに描く）
//   返り値は描いた大きさ
pub fn rasterize_svg(src_path: &Path, dest_path: &Path, max: (u32, u32)) -> Result<(u32, u32), String> {
    use resvg::{tiny_skia, usvg};
    // フォントは初めて文字を描く時に1回だけ読む（時間がかかるので使い回す）
    static FONTS: std::sync::LazyLock<usvg::FontdbResolver> = std::sync::LazyLock::new(usvg::FontdbResolver::system);
    let data = fs::read(src_path).map_err(|e| format!("SVG が読めません: {e}"))?;
    let opt = usvg::Options {
        resources_dir: src_path.parent().map(Path::to_path_buf), // SVG の中から参照している画像の場所
        ..usvg::Options::default()
    };
    let resolvers = usvg::Resolvers { font: &*FONTS, ..usvg::Resolvers::default() };
    let tree = usvg::Tree::from_data(&data, &opt, &resolvers).map_err(|e| format!("SVG を読み取れません: {e}"))?;

    let size = tree.size();
    let (max_w, max_h) = (max.0.max(1) as f32, max.1.max(1) as f32);
    let scale = (max_w / size.width()).min(max_h / size.height());
    if !scale.is_finite() || scale <= 0.0 {
        return Err("SVG の大きさが 0 です".to_owned());
    }
    let w = ((size.width() * scale).round() as u32).clamp(1, max.0.max(1));
    let h = ((size.height() * scale).round() as u32).clamp(1, max.1.max(1));
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or("SVG を描く場所を作れません")?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    pixmap.save_png(dest_path).map_err(|e| format!("PNG に書き出せません: {e}"))?;
    Ok((w, h))
}

// シェーダー（[FX]）を /hap/ にコピーして素材にする（設定のシェーダー一覧から選んだ時）
//   コードごとプロジェクトに入るので、別の PC で開いても動く。元のファイルを後で直しても、こちらは変わらない
//   小さいファイルなので UI スレッドから呼んでよい
pub fn import_shader(src_path: &Path, workspace: &Path) -> Result<AssetData, String> {
    let hap_dir = workspace.join("hap");
    fs::create_dir_all(&hap_dir).map_err(|e| format!("hapフォルダ作成失敗: {e}"))?;
    let stem = src_path.file_stem().and_then(|s| s.to_str()).unwrap_or("shader");
    let ext = src_path.extension().and_then(|e| e.to_str()).unwrap_or("fs");
    let dest_name = unique_name(&hap_dir, stem, ext);
    fs::copy(src_path, hap_dir.join(&dest_name)).map_err(|e| format!("コピー失敗: {e}"))?;
    Ok(AssetData { id: AssetId(0), kind: AssetKind::Shader, source: format!("hap/{dest_name}") })
}

// 別スレッドでの取り込み結果
pub struct ImportResult {
    pub job: u64, // start_import に渡した番号（「Converting」の仮の四角と結びつける）
    pub src: PathBuf,
    // 成功：(素材, サムネ用の最初の1フレーム, 警告)
    pub result: Result<(AssetData, Option<crate::backend::types::VideoFrame>, Option<String>), String>,
}

// D&D されたファイルを別スレッドで取り込む（HAP 変換中も UI が止まらない）
// 終わったら tx に1回だけ結果が届く
//   output … 出力解像度（SVG はこの中に収まる大きさで PNG にする）
pub fn start_import(
    job: u64,
    src: PathBuf,
    workspace: PathBuf,
    output: (u32, u32),
    tx: std::sync::mpsc::Sender<ImportResult>,
) {
    std::thread::spawn(move || {
        let result = import_to_hap_detailed(&src, &workspace, output).map(|imp| {
            let thumb = crate::backend::player::asset_media_path(&imp.asset, &workspace)
                .and_then(|media| crate::backend::player::extract_thumbnail(&media));
            (imp.asset, thumb, imp.warning)
        });
        let _ = tx.send(ImportResult { job, src, result });
    });
}

// project.json と /hap/ を無圧縮（Stored）で ZIP 保存する
pub fn save_zip(project: &Project, workspace: &Path, save_path: &Path) -> Result<(), String> {
    // 1. 保存先の親フォルダが無ければ作っておく
    if let Some(parent) = save_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("保存先フォルダ作成失敗: {e}"))?;
    }

    // 2. ZIP ファイルを作成
    let file = fs::File::create(save_path).map_err(|e| format!("ZIP作成失敗: {e}"))?;
    let mut zip = ZipWriter::new(file);

    // 無圧縮（Stored）オプション：動画(HAP)を高速にそのまま固める
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);

    // 3. project.json を書き込む
    let json_bytes =
        serde_json::to_vec_pretty(project).map_err(|e| format!("project.json の変換失敗: {e}"))?;
    zip.start_file("project.json", options)
        .map_err(|e| format!("ZIP内 project.json 作成失敗: {e}"))?;
    zip.write_all(&json_bytes)
        .map_err(|e| format!("ZIP内 project.json 書込失敗: {e}"))?;

    // 4. workspace/hap/ 内のファイルをすべて書き込む
    let hap_dir = workspace.join("hap");
    if hap_dir.is_dir() {
        let entries =
            fs::read_dir(&hap_dir).map_err(|e| format!("hapフォルダ読み込み失敗: {e}"))?;

        for entry in entries {
            let entry = entry.map_err(|e| format!("ファイル情報取得失敗: {e}"))?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }

            let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };

            let zip_entry_name = format!("hap/{file_name}");
            zip.start_file(&zip_entry_name, options)
                .map_err(|e| format!("ZIPエントリ作成失敗 ({zip_entry_name}): {e}"))?;

            let mut src_file =
                fs::File::open(&path).map_err(|e| format!("素材ファイルが開けません: {e}"))?;
            io::copy(&mut src_file, &mut zip)
                .map_err(|e| format!("ZIP書込失敗 ({zip_entry_name}): {e}"))?;
        }
    }

    // 5. ZIP を確定して閉じる
    zip.finish().map_err(|e| format!("ZIP確定失敗: {e}"))?;

    Ok(())
}

// ZIP を workspace に展開して Project を読み込む
pub fn load_zip(zip_path: &Path, workspace: &Path) -> Result<Project, String> {
    if !zip_path.is_file() {
        return Err(format!(
            "ZIPファイルが見つかりません: {}",
            zip_path.display()
        ));
    }

    // 1. ZIP を開く
    let file = fs::File::open(zip_path).map_err(|e| format!("ZIPオープン失敗: {e}"))?;
    let mut archive = ZipArchive::new(file).map_err(|e| format!("ZIP読み込み失敗: {e}"))?;

    // 2. 展開先（workspace/hap）をクリーンな状態にして作り直す
    let hap_dir = workspace.join("hap");
    // 消せなかったら止める（黙って続けると前のプロジェクトの素材が残り、次の保存に混ざる）
    // ※呼ぶ側で再生中の ffmpeg を全部止めておくこと（Windows は使用中のファイルを消せない）
    if hap_dir.exists() {
        fs::remove_dir_all(&hap_dir).map_err(|e| format!("古い素材フォルダ(hap)を消せません: {e}"))?;
    }
    fs::create_dir_all(&hap_dir).map_err(|e| format!("hapフォルダ作成失敗: {e}"))?;

    let mut project: Option<Project> = None;

    // 3. ZIP 内の全エントリを順番に展開
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("ZIPエントリ取得失敗 ({i}): {e}"))?;

        // 不正なパス（../ など）を弾くための安全なパス取得
        let Some(rel_path) = entry.enclosed_name() else {
            continue;
        };

        if entry.is_dir() {
            let out_dir = workspace.join(&rel_path);
            fs::create_dir_all(&out_dir).map_err(|e| format!("フォルダ作成失敗: {e}"))?;
            continue;
        }

        if rel_path == Path::new("project.json") {
            // project.json はそのまま読み込んで Project に復元
            let mut json_str = String::new();
            entry
                .read_to_string(&mut json_str)
                .map_err(|e| format!("project.json 読み込み失敗: {e}"))?;
            let loaded: Project = serde_json::from_str(&json_str)
                .map_err(|e| format!("project.json の解析失敗: {e}"))?;
            project = Some(loaded);
        } else {
            // hap/ 以下の素材ファイルは workspace/ へストリーム書き出し
            let out_path = workspace.join(&rel_path);
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("親フォルダ作成失敗: {e}"))?;
            }
            let mut out_file =
                fs::File::create(&out_path).map_err(|e| format!("展開ファイル作成失敗: {e}"))?;
            io::copy(&mut entry, &mut out_file).map_err(|e| format!("展開書き込み失敗: {e}"))?;
        }
    }

    // 4. project.json が入っていたかチェックして返す
    project.ok_or_else(|| "ZIP内に project.json が見つかりません".to_owned())
}

// テスト用（cargo test で動作確認用、一応残す）
#[cfg(test)]
mod tests {
    use super::*;

    // SVG：出力解像度に収まる大きさの PNG になって [Pic] に入る（縦横比はそのまま・小さい SVG も拡大）
    #[test]
    fn svg_becomes_png_in_output_size() {
        let dir = std::env::temp_dir().join(format!("giockie_svg_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // 横長 100×50：左半分が赤、右半分は透明
        let wide = dir.join("wide.svg");
        fs::write(&wide, r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50"><rect width="50" height="50" fill="#ff0000"/></svg>"##).unwrap();
        // 縦長 viewBox だけ（width・height なし）
        let tall = dir.join("tall.svg");
        fs::write(&tall, r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 40"><rect width="10" height="40" fill="blue"/></svg>"#).unwrap();

        let out = dir.join("out.png");
        assert_eq!(rasterize_svg(&wide, &out, (1920, 1080)).unwrap(), (1920, 960));
        let png = tiny_skia_png(&out);
        assert_eq!(png.pixel(100, 480).map(|p| (p.red(), p.alpha())), Some((255, 255)), "左は赤");
        assert_eq!(png.pixel(1800, 480).map(|p| p.alpha()), Some(0), "右は透明のまま");
        assert_eq!(rasterize_svg(&tall, &out, (1920, 1080)).unwrap(), (270, 1080));
        assert_eq!(rasterize_svg(&wide, &out, (1280, 720)).unwrap(), (1280, 640));
        // 文字は PC のフォントで描く（何も描かれなければフォントが読めていない）
        let text = dir.join("text.svg");
        fs::write(&text, r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100"><text x="10" y="70" font-size="60" fill="white">VJ あ</text></svg>"#).unwrap();
        rasterize_svg(&text, &out, (400, 200)).unwrap();
        let png = tiny_skia_png(&out);
        assert!(png.pixels().iter().filter(|p| p.alpha() > 0).count() > 500, "文字が描かれている");
        assert!(rasterize_svg(&dir.join("none.svg"), &out, (1920, 1080)).is_err());
        fs::write(dir.join("broken.svg"), "<svg").unwrap();
        assert!(rasterize_svg(&dir.join("broken.svg"), &out, (1920, 1080)).is_err());

        // 取り込み：/hap/ に PNG で入り、種類は Pic
        let ws = dir.join("ws");
        let imp = import_to_hap_detailed(&wide, &ws, (1920, 1080)).unwrap();
        assert_eq!((imp.asset.kind, imp.asset.source.as_str()), (AssetKind::Pic, "hap/wide.png"));
        assert!(ws.join("hap/wide.png").is_file() && !ws.join("hap/wide.svg").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    fn tiny_skia_png(path: &Path) -> resvg::tiny_skia::Pixmap {
        resvg::tiny_skia::Pixmap::load_png(path).unwrap()
    }

    #[test]
    fn test_import_save_and_load_zip() {
        // 1. テスト用の仮フォルダを作成（普段の AppData を汚さない）
        let temp_root = std::env::temp_dir().join("giockie_project_test");
        let _ = fs::remove_dir_all(&temp_root);
        let src_dir = temp_root.join("src");
        let work_dir = temp_root.join("workspace");
        let zip_path = temp_root.join("test_set.giockie");
        fs::create_dir_all(&src_dir).unwrap();
        fs::create_dir_all(&work_dir).unwrap();

        // 2. ダミーの画像ファイルを作って import_to_hap をテスト
        let dummy_file = src_dir.join("sample.png");
        fs::write(&dummy_file, b"dummy image bytes").unwrap();

        let asset = import_to_hap(&dummy_file, &work_dir).expect("import_to_hap に失敗");
        assert_eq!(asset.source, "hap/sample.png");
        assert!(work_dir.join("hap").join("sample.png").is_file());

        // 3. Project に素材を入れて save_zip をテスト
        let mut project = Project::default();
        project.assets.push(asset);

        save_zip(&project, &work_dir, &zip_path).expect("save_zip に失敗");
        assert!(zip_path.is_file());

        // 4. load_zip で別のワークスペースに解凍して中身が一致するか確認
        let load_work_dir = temp_root.join("loaded_workspace");
        fs::create_dir_all(&load_work_dir).unwrap();

        let loaded = load_zip(&zip_path, &load_work_dir).expect("load_zip に失敗");
        assert_eq!(loaded.assets.len(), 1);
        assert_eq!(loaded.assets[0].source, "hap/sample.png");

        // 解凍されたファイルの中身も一致しているか確認
        let loaded_bytes = fs::read(load_work_dir.join("hap").join("sample.png")).unwrap();
        assert_eq!(loaded_bytes, b"dummy image bytes");

        // 後片付け
        let _ = fs::remove_dir_all(&temp_root);
    }
}
