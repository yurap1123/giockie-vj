// 保存・ファイル管理
//
// 担当：保存ファイルチーム（今は空の関数だけ）
//   - AppData\Local\giockie-vj\workspace\hap\ を作る
//   - D&D された動画を /hap/ へコピー（必要なら HAP 変換）
//   - project.json ＋ /hap/ を無圧縮（Stored）で ZIP 保存 / 解凍ロード

#![allow(dead_code)]

use crate::types::{AssetData, AssetId, AssetKind, Project};
use directories::ProjectDirs;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use zip::ZipArchive;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

// AppData\Local\giockie-vj\workspace を取得（無ければ作る）
pub fn get_workspace_dir() -> PathBuf {
    let base = ProjectDirs::from("com", "giocatories", "giockie-vj")
        .map(|dirs| dirs.data_local_dir().to_path_buf())
        .unwrap_or_else(|| std::env::temp_dir().join("giockie-vj"));

    let dir = base.join("workspace");
    let _ = fs::create_dir_all(dir.join("hap"));
    dir
}

// D&D 時に /hap/ へコピー＆必要なら HAP 変換して、素材パレットに入れる AssetData を返す
// （id は呼んだ側で振り直してよい）
pub fn import_to_hap(src_path: &Path, workspace: &Path) -> Result<AssetData, String> {
    if !src_path.is_file() {
        return Err(format!("ファイルが見つかりません: {}", src_path.display()));
    }

    // 1. 拡張子から Vid(Hap) か Pic か判定
    let ext = src_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let kind = match ext.as_str() {
        "png" | "jpg" | "jpeg" | "bmp" | "webp" | "gif" => AssetKind::Pic,
        _ => AssetKind::Hap,
    };

    // 2. コピー先フォルダ (workspace/hap) を確保
    let hap_dir = workspace.join("hap");
    fs::create_dir_all(&hap_dir).map_err(|e| format!("hapフォルダ作成失敗: {e}"))?;

    // 3. ファイル名の重複を避けてコピー先パスを決定
    let orig_name = src_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "ファイル名が取得できません".to_owned())?;

    let mut dest_name = orig_name.to_owned();
    let mut dest_path = hap_dir.join(&dest_name);
    if dest_path.exists() {
        let stem = src_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("asset");
        let mut count = 1u32;
        loop {
            dest_name = if ext.is_empty() {
                format!("{stem}_{count}")
            } else {
                format!("{stem}_{count}.{ext}")
            };
            dest_path = hap_dir.join(&dest_name);
            if !dest_path.exists() {
                break;
            }
            count += 1;
        }
    }

    // 4. コピー実行（まずは単純コピー。将来ここで FFmpeg HAP 変換を呼ぶ）
    fs::copy(src_path, &dest_path).map_err(|e| format!("コピー失敗: {e}"))?;

    // 5. AssetData として返す（source は /hap/ 内の相対パス）
    Ok(AssetData {
        id: AssetId(0), // 呼び出し側で採番して上書きする
        kind,
        source: format!("hap/{dest_name}"),
    })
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
    if hap_dir.exists() {
        let _ = fs::remove_dir_all(&hap_dir);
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
