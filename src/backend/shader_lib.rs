// [FX] のシェーダー置き場（環境設定で指定したフォルダ）を探す ＋ サムネイルを別スレッドで作る
//
// 担当：映像・GPU チーム。
//   scan(folders)      … フォルダ（中のフォルダも）からシェーダーのファイルを集める
//   ThumbWorker        … シェーダーの1フレーム目（TIME = 0）を GPU で描いて RGBA で返す（gpu::thumbnail_of）
//                        準備（変換・パイプライン作り）は別スレッド、描くのは UI スレッドで少しずつ

use crate::backend::isf;
use crate::backend::types::AssetId;
use eframe::egui_wgpu::wgpu;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

// サムネイルの大きさ（16:9）
pub const THUMB_W: u32 = 192;
pub const THUMB_H: u32 = 108;

// フォルダ（中のフォルダも）からシェーダーのファイルを集める。名前順
//   .fs .frag .glsl はそのまま。.txt は先頭が ISF のヘッダー（/*{）のものだけ
pub fn scan(folders: &[String]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for f in folders {
        walk(Path::new(f), &mut files, 0);
    }
    files.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    files.dedup();
    files
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    if depth > 8 {
        return; // リンクの輪などで終わらなくならないように
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out, depth + 1);
        } else if is_shader_file(&p) {
            out.push(p);
        }
    }
}

pub fn is_shader_file(p: &Path) -> bool {
    let ext = p.extension().and_then(|x| x.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    if !isf::SHADER_EXTS.contains(&ext.as_str()) {
        return false;
    }
    if ext == "txt" {
        // 先頭だけ読んで ISF のヘッダーか確かめる
        let head = std::fs::read(p).map(|b| String::from_utf8_lossy(&b[..b.len().min(64)]).into_owned());
        return head.is_ok_and(|h| h.trim_start_matches('\u{feff}').trim_start().starts_with("/*"));
    }
    true
}

// ファイル名から拡張子を除いた表示名（"Lava.fs" → "Lava"、"gpt-melt.fs.txt" → "gpt-melt"）
pub fn display_name(p: &Path) -> String {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut s = name.as_str();
    while let Some((stem, ext)) = s.rsplit_once('.') {
        if isf::SHADER_EXTS.contains(&ext.to_ascii_lowercase().as_str()) && !stem.is_empty() {
            s = stem;
        } else {
            break;
        }
    }
    s.to_owned()
}

// サムネイルを何のために作ったか
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ThumbKey {
    File(PathBuf), // 設定の一覧（元のファイル）
    Asset(AssetId), // 素材パレットに入っているもの（/hap/ にコピーしたファイル）
}

pub struct Thumb {
    pub rgba: Vec<u8>, // THUMB_W × THUMB_H
    pub description: String,
    pub credit: String,
    pub has_image_input: bool, // 映像入力あり（今は黒をつなぐ）
}

pub struct ThumbResult {
    pub key: ThumbKey,
    pub result: Result<Thumb, String>,
}

// サムネイル作り。request で頼み、poll（UI スレッドから毎フレーム）で出来たものを受け取る
//   別スレッド … ファイルを読む・GLSL を変換する・GPU のパイプラインを作る（GPU に仕事は送らない）
//   UI スレッド … poll の中で1フレーム数本ずつ描いて読み戻す
//   ⚠ 描く（submit）のを別スレッドでやると、ウィンドウの作り直し（Surface::configure）と重なった時に
//     wgpu が「Failed to wait for GPU to come idle」で止まってアプリが落ちる（実際に落ちた）
pub struct ThumbWorker {
    tx: Sender<(ThumbKey, PathBuf)>,
    rx: Receiver<(ThumbKey, Result<Prepared, String>)>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    waiting: std::collections::VecDeque<(ThumbKey, Result<Prepared, String>)>,
}

// 別スレッドで用意したもの（あとは描くだけ）
struct Prepared {
    pass: crate::backend::gpu::GeneratorPass,
    info: isf::ShaderInfo,
}

// 1フレームに描くサムネの数（1本 数 ms。多いと操作画面がカクつく）
const THUMBS_PER_FRAME: usize = 2;

impl ThumbWorker {
    pub fn start(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let (tx, req_rx) = channel::<(ThumbKey, PathBuf)>();
        let (res_tx, rx) = channel();
        let dev = device.clone();
        std::thread::Builder::new()
            .name("shader-thumbs".to_owned())
            .spawn(move || {
                // ThumbWorker が捨てられる（tx が閉じる）まで、届いた順に用意する
                while let Ok((key, path)) = req_rx.recv() {
                    let result = prepare(&dev, &path);
                    if res_tx.send((key, result)).is_err() {
                        break;
                    }
                }
            })
            .expect("サムネイルのスレッドを作れません");
        Self { tx, rx, device, queue, waiting: Default::default() }
    }

    pub fn request(&self, key: ThumbKey, path: PathBuf) {
        let _ = self.tx.send((key, path));
    }

    // UI スレッドから毎フレーム呼ぶ。出来たもの（描けた・だめだった）を返す
    pub fn poll(&mut self) -> Vec<ThumbResult> {
        self.waiting.extend(self.rx.try_iter());
        let mut out = Vec::new();
        let mut drawn = 0;
        while drawn < THUMBS_PER_FRAME {
            let Some((key, prepared)) = self.waiting.pop_front() else { break };
            let result = prepared.and_then(|mut p| {
                drawn += 1;
                let rgba = crate::backend::gpu::thumbnail_of(&self.device, &self.queue, &mut p.pass, THUMB_W, THUMB_H)?;
                Ok(Thumb {
                    rgba,
                    description: p.info.description.clone(),
                    credit: p.info.credit.clone(),
                    has_image_input: p.info.has_image_input(),
                })
            });
            out.push(ThumbResult { key, result });
        }
        out
    }
}

fn prepare(device: &wgpu::Device, path: &Path) -> Result<Prepared, String> {
    let source = std::fs::read_to_string(path).map_err(|e| format!("ファイルが読めません: {e}"))?;
    let shader = isf::compile(&source)?;
    let info = shader.info.clone();
    let pass = crate::backend::gpu::GeneratorPass::new(device, "thumbnail", shader)?;
    Ok(Prepared { pass, info })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_scan() {
        assert_eq!(display_name(Path::new("a/Lava.fs")), "Lava");
        assert_eq!(display_name(Path::new("gpt-melt.fs.txt")), "gpt-melt");
        assert_eq!(display_name(Path::new("x.frag")), "x");

        let dir = std::env::temp_dir().join("giockie_shader_scan_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("b.fs"), "/*{}*/ void main(){}").unwrap();
        std::fs::write(dir.join("sub").join("a.frag"), "void mainImage(out vec4 c, in vec2 p){}").unwrap();
        std::fs::write(dir.join("isf.txt"), "/*{ \"INPUTS\": [] }*/").unwrap();
        std::fs::write(dir.join("memo.txt"), "メモ").unwrap();
        std::fs::write(dir.join("c.png"), "x").unwrap();
        let names: Vec<String> =
            scan(&[dir.to_string_lossy().into_owned()]).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["a.frag", "b.fs", "isf.txt"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
