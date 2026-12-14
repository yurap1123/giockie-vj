// 保存・ファイル管理
//
// 担当：保存ファイルチーム（今は空の関数だけ）
//   - AppData\Local\giockie-vj\workspace\hap\ を作る
//   - D&D された動画を /hap/ へコピー（必要なら HAP 変換）
//   - project.json ＋ /hap/ を無圧縮（Stored）で ZIP 保存 / 解凍ロード

#![allow(dead_code)]

use crate::types::{AssetData, Project};
use std::path::{Path, PathBuf};

// AppData\Local\giockie-vj\workspace を取得（無ければ作る）
pub fn get_workspace_dir() -> PathBuf {
    // TODO: directories::ProjectDirs を使う
    let dir = std::env::temp_dir().join("giockie-vj").join("workspace");
    let _ = std::fs::create_dir_all(dir.join("hap"));
    dir
}

// D&D 時に /hap/ へコピー＆必要なら HAP 変換して、素材パレットに入れる AssetData を返す
// （id は呼んだ側で振り直してよい）
pub fn import_to_hap(src_path: &Path, workspace: &Path) -> Result<AssetData, String> {
    let _ = (src_path, workspace);
    Err("import_to_hap: 未実装".to_owned())
}

pub fn save_zip(project: &Project, workspace: &Path, save_path: &Path) -> Result<(), String> {
    let _ = (project, workspace, save_path);
    Err("save_zip: 未実装".to_owned())
}

pub fn load_zip(zip_path: &Path, workspace: &Path) -> Result<Project, String> {
    let _ = (zip_path, workspace);
    Err("load_zip: 未実装".to_owned())
}
