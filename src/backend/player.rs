use ffmpeg_sidecar::command::FfmpegCommand;
use ffmpeg_sidecar::event::FfmpegEvent;
//ffmpegのインクルード
use crate::backend::types::VideoFrame;
use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver},
};
use std::thread::{self, JoinHandle};

// アプリ専用の ffmpeg を exe の隣に用意する（起動時に1回だけ呼ぶ）
//   ffmpeg_sidecar の auto_download は PATH に何か ffmpeg があるとダウンロードしないが、
//   PATH の ffmpeg は機能が足りない版（rawvideo / hap が無い等）のことがあるので、
//   PATH は無視して exe の隣に無ければダウンロードする。
//   FfmpegCommand::new() は exe の隣の ffmpeg があればそちらを優先して使う。
pub fn ensure_ffmpeg() -> Result<(), String> {
    use ffmpeg_sidecar::{download, paths};
    let bin = paths::sidecar_path().map_err(|e| e.to_string())?;
    if bin.exists() {
        return Ok(());
    }
    let dir = paths::sidecar_dir().map_err(|e| e.to_string())?;
    // Windows：標準のダウンロード先（gyan.dev essentials）は HAP エンコーダが入っていないので、
    // HAP 入りの BtbN の GPL 版を使う（zip の中身の形は同じなので unpack_ffmpeg でそのまま展開できる）
    #[cfg(target_os = "windows")]
    let url = "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip";
    #[cfg(not(target_os = "windows"))]
    let url = download::ffmpeg_download_url().map_err(|e| e.to_string())?;
    let archive = download::download_ffmpeg_package(url, &dir).map_err(|e| format!("ffmpeg のダウンロード失敗: {e}"))?;
    download::unpack_ffmpeg(&archive, &dir).map_err(|e| format!("ffmpeg の展開失敗: {e}"))?;
    Ok(())
}

pub struct VideoPlayer {
    pub(crate) rx: Option<Receiver<VideoFrame>>,
    pub(crate) stop_flag: Option<Arc<AtomicBool>>,
    pub(crate) worker: Option<JoinHandle<()>>,
}

impl VideoPlayer {
    pub fn new() -> Self {
        // ※アプリ起動時に1回だけ ffmpeg.exe を準備する
        Self {
            rx: None,
            stop_flag: None,
            worker: None,
        }
    }

    pub fn stop(&mut self) {
        if let Some(flag) = self.stop_flag.take() {
            flag.store(true, Ordering::Relaxed);
        }
        // スレッドが終わるのを待つ（channelが閉じられるのでffmpeg側も止まる）
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        self.rx = None;
    }

    pub fn play(&mut self, path: &Path) {
        self.stop(); // ① まず今の動画を確実に止める

        let (tx, rx) = mpsc::sync_channel::<VideoFrame>(2);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);
        let path_buf = path.to_path_buf();

        let handle = thread::spawn(move || {
            let Some(path_str) = path_buf.to_str() else {
                return;
            };

            // -re: 元の動画のFPSで再生 / -stream_loop -1: 無限ループ
            // TODO(再生速度): SlotData.speed はまだ ffmpeg に渡していない（保存されるだけで効かない）。実装するときの注意：
            //   ・-re は「1.0倍速で読む」ブレーキなので倍速が効かない → "-re" を "-readrate", "{speed}" に替える（FFmpeg 5.0 以降）
            //   ・-readrate 0 は「制限なし（全力で読む）」の意味。speed 0 の一時停止は ffmpeg を止める等で別に作る
            //   ・速度を変えて play() し直すと頭からになる → 今の位置を覚えて -ss で渡す
            //   ・speed は DragValue で、ドラッグ中は毎フレーム値が変わる → 再起動は 0.15 秒ほど間を空ける（デバウンス）か、
            //     drag_stopped() で確定する。sync_scene で (素材ID, speed) を比べるようにする場合も同じ
            // 静止画（[Pic]）は -stream_loop ではなく画像用の -loop 1 で同じ絵を出し続ける
            //   ⚠ JPG に -stream_loop -1 を使うと ffmpeg が1枚も出さずに止まったままになり、出力が黒いままだった
            //   1 秒に 25 枚（-framerate を 5 にすると PNG は最初の1枚が出るまで約 2.7 秒かかった。25 なら約 0.2 秒）
            let input_args: &[&str] = if is_still_image(&path_buf) {
                &["-re", "-loop", "1", "-framerate", "25"]
            } else {
                &["-re", "-stream_loop", "-1"]
            };
            let Ok(mut child) = FfmpegCommand::new()
                .args(input_args)
                .input(path_str)
                .args([
                    "-vf",
                    "scale='min(1280,iw)':-2", // 4K等の重い動画は最大幅1280pxに抑える安全装置
                    "-f",
                    "rawvideo",
                    "-pix_fmt",
                    "rgba",
                ])
                .output("-")
                .spawn()
            else {
                return;
            };

            if let Ok(iter) = child.iter() {
                for event in iter {
                    // 切り替えや停止が押されたらすぐ抜ける
                    if stop_clone.load(Ordering::Relaxed) {
                        break;
                    }
                    if let FfmpegEvent::OutputFrame(frame) = event {
                        let vf = VideoFrame {
                            width: frame.width as usize,
                            height: frame.height as usize,
                            rgba: frame.data,
                        };
                        // キューが詰まっていれば古いフレームは捨てる（遅延防止）
                        let _ = tx.try_send(vf);
                    }
                }
            }

            // 【超重要】裏の ffmpeg.exe を確実に終了させる
            let _ = child.kill();
            let _ = child.wait();
        });

        self.rx = Some(rx);
        self.stop_flag = Some(stop_flag);
        self.worker = Some(handle);
    }

    // 溜まっているフレームを読み飛ばして「最新の1枚」だけを返す
    pub fn try_recv_latest_frame(&self) -> Option<VideoFrame> {
        let rx = self.rx.as_ref()?;
        let mut latest = None;
        while let Ok(frame) = rx.try_recv() {
            latest = Some(frame);
        }
        latest
    }
}

// アプリ終了時に必ず裏のffmpegを止める安全装置
impl Drop for VideoPlayer {
    fn drop(&mut self) {
        self.stop();
    }
}

// 1枚の静止画か（ffmpeg の画像用の読み方 -loop 1 が使えるもの）
//   GIF は動くことがあるので動画と同じ扱い（-stream_loop）。SVG は取り込み時に PNG になっている
pub fn is_still_image(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "bmp" | "webp")
}

//最初の1フレームを切り出して返す関数
pub fn extract_thumbnail(path: &Path) -> Option<VideoFrame> {
    let path_str = path.to_str()?;

    let mut child = FfmpegCommand::new()
        .input(path_str)
        // 1枚だけ(-vframes 1)、幅320pxに縮小(高さ自動)、RGBA形式で出力
        .args([
            "-vframes",
            "1",
            "-vf",
            "scale=320:-2",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
        ])
        .output("-")
        .spawn()
        .ok()?;

    let mut result = None;
    if let Ok(iter) = child.iter() {
        for event in iter {
            if let FfmpegEvent::OutputFrame(frame) = event {
                result = Some(VideoFrame {
                    width: frame.width as usize,
                    height: frame.height as usize,
                    rgba: frame.data,
                });
                break; // 1枚取れたらすぐループを抜ける
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    result
}

// ============================================================
// 複数トラック再生
// ============================================================

use crate::backend::types::{AssetData, AssetId, AssetKind, DeckSide, SceneData, SceneId, TRACKS_PER_DECK};
use std::collections::HashMap;
use std::path::PathBuf;

// [Vid] / [Pic] をまとめて扱う部品
// Pic も「1フレームの動画」として /hap/ に入っているので、どちらも再生するファイルのパスを返す
// Spout・Shader（[FX]）は ffmpeg で再生しないので None（Shader は render.rs が GPU で毎フレーム描く）
pub fn asset_media_path(asset: &AssetData, workspace: &Path) -> Option<PathBuf> {
    match asset.kind {
        AssetKind::Hap | AssetKind::Pic => Some(workspace.join(&asset.source)),
        AssetKind::Spout | AssetKind::Shader => None,
    }
}

// Active シーンの全トラックのプレイヤーを持つ
#[derive(Default)]
pub struct PlayManager {
    // キー (DeckSide, トラック番号) → (今流している素材, プレイヤー)
    // 素材も一緒に覚えておき、ブロックが切り替わったら再生し直す
    players: HashMap<(DeckSide, usize), (AssetId, VideoPlayer)>,
}

impl PlayManager {
    pub fn new() -> Self {
        Self::default()
    }

    // Active シーンを見て、再生すべきトラックだけ play / 不要なものは stop する
    //
    // 毎フレーム呼んでよい（変化が無ければ何もしない）
    // ⚠「キーが無いときだけ play()」にはしない。ブロック切り替えで動画が変わらないバグになる。
    //   毎回 track.active_slot() の asset_id と比べて、違えば再生し直す。
    //
    // TODO(設定): Mute の動作「描画しないだけ」を選べるようにする（今は「再生を止める」固定）
    pub fn sync_scene(&mut self, scene: &SceneData, assets: &[AssetData], workspace: &Path) {
        for side in [DeckSide::A, DeckSide::B] {
            let deck = scene.deck(side);
            for t in 0..TRACKS_PER_DECK {
                let key = (side, t);
                let track = &deck.tracks[t];

                // 今このトラックで流すべき素材（表示外・Mute/Solo で消えている・空 → None）
                let want: Option<(AssetId, PathBuf)> = (t < scene.visible_tracks as usize
                    && scene.is_track_visible(side, t))
                .then(|| track.active_slot())
                .flatten()
                .and_then(|slot| track.slots[slot].asset_id)
                .and_then(|id| {
                    let asset = assets.iter().find(|a| a.id == id)?;
                    Some((id, asset_media_path(asset, workspace)?))
                });

                match want {
                    // 同じ素材を流し中 → そのまま
                    Some((id, _)) if self.players.get(&key).is_some_and(|(cur, _)| *cur == id) => {}
                    // 違う素材 or まだ流していない → 再生し直す
                    Some((id, path)) => {
                        let entry = self
                            .players
                            .entry(key)
                            .or_insert_with(|| (id, VideoPlayer::new()));
                        entry.0 = id;
                        entry.1.play(&path);
                    }
                    // 流すものが無い → remove して Drop で止める
                    None => {
                        self.players.remove(&key);
                    }
                }
            }
        }
    }

    // トラックを並べ替えた時、プレイヤーも一緒に付け替える（動画を頭から再生し直さないため）
    pub fn move_track(&mut self, side: DeckSide, from: usize, to: usize) {
        let old = std::mem::take(&mut self.players);
        self.players = old
            .into_iter()
            .map(|((s, t), v)| {
                let t = if s == side { crate::backend::types::moved_index(t, from, to) } else { t };
                ((s, t), v)
            })
            .collect();
    }

    // 届いている最新フレームを回収して描画へ渡す
    pub fn collect_frames(&self) -> HashMap<(DeckSide, usize), VideoFrame> {
        let mut out = HashMap::new();
        for (key, (_, player)) in &self.players {
            if let Some(frame) = player.try_recv_latest_frame() {
                out.insert(*key, frame);
            }
        }
        out
    }
}

// 捨てる時：全部のプレイヤーに先に「止まれ」を出してから、1つずつ終わるのを待つ
//   （1つずつ止めて待つと、待ち時間がトラックの数だけ積み重なる）
impl Drop for PlayManager {
    fn drop(&mut self) {
        for (_, player) in self.players.values() {
            if let Some(flag) = &player.stop_flag {
                flag.store(true, Ordering::Relaxed);
            }
        }
    }
}

// Standby の裏読み込みの結果通知（S 点滅 → 点灯 に使う）
pub enum StandbyResult {
    Ready {
        scene: SceneId,
        manager: PlayManager,
    },
    Failed {
        scene: SceneId,
        error: String,
    },
}

// S 点滅中の裏読み込み。終わったら Receiver に1回だけ結果が届く
pub fn start_standby_preload(
    scene: SceneData,
    assets: Vec<AssetData>,
    workspace: PathBuf,
) -> Receiver<StandbyResult> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut manager = PlayManager::new();
        manager.sync_scene(&scene, &assets, &workspace); // TODO: 本当の先読み
        let _ = tx.send(StandbyResult::Ready {
            scene: scene.id,
            manager,
        });
    });
    rx
}
