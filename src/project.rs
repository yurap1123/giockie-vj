// 保存・ファイル管理
//
// 担当：保存ファイルチーム（今は空の関数だけ）
//   - AppData\Local\giockie-vj\workspace\hap\ を作る
//   - D&D された動画を /hap/ へコピー（必要なら HAP 変換）
//   - project.json ＋ /hap/ を無圧縮（Stored）で ZIP 保存 / 解凍ロード

#![allow(dead_code)]

use crate::types::{AssetData, AssetId, AssetKind, Project};
use std::path::{Path, PathBuf};

const VIDEO_EXTS: &[&str] = &["mov", "mp4", "m4v", "avi", "mkv", "webm", "wmv"];
const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "bmp", "gif", "webp"];

// AppData\Local\giockie-vj\workspace を取得（無ければ作る）
pub fn get_workspace_dir() -> PathBuf {
    // TODO: directories::ProjectDirs を使う
    let dir = std::env::temp_dir().join("giockie-vj").join("workspace");
    let _ = std::fs::create_dir_all(dir.join("hap"));
    dir
}

// D&D 時に /hap/ へコピー＆必要なら HAP 変換して、素材パレットに入れる AssetData を返す
// （id は呼んだ側で振り直してよい）
//
// Step 0 の最小版：/hap/ へそのままコピーするだけ
//   TODO: HAP .mov への変換 / Pic を1フレームの動画へ変換
pub fn import_to_hap(src_path: &Path, workspace: &Path) -> Result<AssetData, String> {
    let ext = src_path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let kind = if VIDEO_EXTS.contains(&ext.as_str()) {
        AssetKind::Hap
    } else if IMAGE_EXTS.contains(&ext.as_str()) {
        AssetKind::Pic
    } else {
        return Err(format!("対応していないファイルです: {}", src_path.display()));
    };

    let file_name = src_path
        .file_name()
        .ok_or_else(|| format!("ファイル名がありません: {}", src_path.display()))?;
    let hap_dir = workspace.join("hap");
    std::fs::create_dir_all(&hap_dir).map_err(|e| format!("hap フォルダを作れません: {e}"))?;

    // 同じ名前が既にあれば「名前_1.mov」「名前_2.mov」…にずらす
    let stem = Path::new(file_name)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut dest_name = file_name.to_string_lossy().into_owned();
    let mut n = 1;
    while hap_dir.join(&dest_name).exists() {
        dest_name = format!("{stem}_{n}.{ext}");
        n += 1;
    }

    std::fs::copy(src_path, hap_dir.join(&dest_name)).map_err(|e| format!("コピー失敗: {e}"))?;

    Ok(AssetData {
        id: AssetId(0), // 呼んだ側で振り直す
        kind,
        source: format!("hap/{dest_name}"),
    })
}

pub fn save_zip(project: &Project, workspace: &Path, save_path: &Path) -> Result<(), String> {
    let _ = (project, workspace, save_path);
    Err("save_zip: 未実装".to_owned())
}

pub fn load_zip(zip_path: &Path, workspace: &Path) -> Result<Project, String> {
    let _ = (zip_path, workspace);
    Err("load_zip: 未実装".to_owned())
}
