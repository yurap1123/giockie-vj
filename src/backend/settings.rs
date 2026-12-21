// 環境設定（AppSettings）の settings.json の読み書き
//   場所：AppData\Roaming\giocatories\giockie-vj\config\settings.json（PCごと。プロジェクトには入らない）

use crate::backend::types::AppSettings;
use directories::ProjectDirs;
use std::path::PathBuf;

fn settings_path() -> Option<PathBuf> {
    ProjectDirs::from("com", "giocatories", "giockie-vj")
        .map(|d| d.config_dir().join("settings.json"))
}

// 読めなければ初期値（初回起動・壊れたファイル）
pub fn load() -> AppSettings {
    settings_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(settings: &AppSettings) -> Result<(), String> {
    let path = settings_path().ok_or("保存先のフォルダが分かりません")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| e.to_string())
}
