// 動画出力：出力（Main）の録画と、録画を動画ファイルに書き出す
//
//   ① FrameCapture … GPU の Main を毎フレーム CPU に読み戻す（待たない。2〜3 フレーム遅れて届く）
//   ② Recorder     … 届いた絵を一定のコマ数（record_fps）に並べ直して ffmpeg に渡し、一時ファイルにためる
//                     一時ファイルは MJPEG（全部のコマがキーフレーム）の .avi。
//                     どのコマからでも正確に切り出せて、プレビューのシークも速い
//   ③ extract_frame … 録画の n コマ目を1枚取り出す（設定の動画出力のプレビュー）
//   ④ ExportJob    … 録画の [開始, 終了] コマを、書き出す長さになるまでくり返して ffmpeg でエンコードする
//                     くり返しは ffmpeg の concat（同じファイルの同じ範囲を何回も並べる）で作る

use crate::backend::gpu::GpuTexture;
use crate::backend::types::{ExportFormat, ExportSettings, HapVariant, VideoFrame};
use ffmpeg_sidecar::command::FfmpegCommand;
use ffmpeg_sidecar::event::{FfmpegEvent, LogLevel};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Instant;

// ============================================================
// ① FrameCapture：GPU の絵を毎フレーム読み戻す
// ============================================================

const CAPTURE_SLOTS: usize = 3; // 読み戻し中の絵を何枚まで持つか（足りない時はそのフレームを飛ばす）

enum SlotState {
    Free,
    Copied,                 // コピーを encoder に入れた（submit 待ち）
    Mapping(Arc<AtomicU8>), // 読み戻し中（0 = まだ / 1 = 届いた / 2 = 失敗）
}

struct CaptureSlot {
    buf: wgpu::Buffer,
    state: SlotState,
    seq: u64,
    at: Instant, // 描いた時刻（録画のコマに並べる時に使う）
}

// 読み戻した1枚
pub struct CapturedFrame {
    pub at: Instant,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub struct FrameCapture {
    slots: Vec<CaptureSlot>,
    width: u32,
    height: u32,
    row: u32, // 1行のバイト数（256 区切り）
    next_seq: u64,
}

impl FrameCapture {
    pub fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let row = (width * 4).div_ceil(256) * 256;
        let slots = (0..CAPTURE_SLOTS)
            .map(|_| CaptureSlot {
                buf: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("frame_capture"),
                    size: (row * height) as u64,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                }),
                state: SlotState::Free,
                seq: 0,
                at: Instant::now(),
            })
            .collect();
        Self { slots, width, height, row, next_seq: 0 }
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    // submit の前に呼ぶ：tex を空いている読み戻し用へコピーする（空きが無ければ飛ばす）
    pub fn copy(&mut self, encoder: &mut wgpu::CommandEncoder, tex: &GpuTexture) {
        if tex.width != self.width || tex.height != self.height {
            return;
        }
        let Some(slot) = self.slots.iter_mut().find(|s| matches!(s.state, SlotState::Free)) else {
            return;
        };
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &tex.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &slot.buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.row),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d { width: self.width, height: self.height, depth_or_array_layers: 1 },
        );
        slot.state = SlotState::Copied;
        slot.seq = self.next_seq;
        slot.at = Instant::now();
        self.next_seq += 1;
    }

    // queue.submit の後に呼ぶ：コピーした分の読み戻しを頼む
    pub fn after_submit(&mut self) {
        for slot in &mut self.slots {
            if matches!(slot.state, SlotState::Copied) {
                let flag = Arc::new(AtomicU8::new(0));
                let f = flag.clone();
                slot.buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                    f.store(if r.is_ok() { 1 } else { 2 }, Ordering::Release);
                });
                slot.state = SlotState::Mapping(flag);
            }
        }
    }

    // device.poll の後に呼ぶ：届いた絵を古い順に返す
    pub fn take(&mut self) -> Vec<CapturedFrame> {
        let mut out: Vec<(u64, CapturedFrame)> = Vec::new();
        for slot in &mut self.slots {
            let SlotState::Mapping(flag) = &slot.state else { continue };
            match flag.load(Ordering::Acquire) {
                0 => continue,
                1 => {
                    if let Ok(data) = slot.buf.slice(..).get_mapped_range() {
                        let w4 = (self.width * 4) as usize;
                        let mut rgba = Vec::with_capacity(w4 * self.height as usize);
                        for y in 0..self.height as usize {
                            let start = y * self.row as usize;
                            rgba.extend_from_slice(&data[start..start + w4]);
                        }
                        out.push((
                            slot.seq,
                            CapturedFrame { at: slot.at, width: self.width, height: self.height, rgba },
                        ));
                    }
                    slot.buf.unmap();
                }
                _ => {}
            }
            slot.state = SlotState::Free;
        }
        out.sort_by_key(|(seq, _)| *seq);
        out.into_iter().map(|(_, f)| f).collect()
    }
}

// ============================================================
// ② Recorder：読み戻した絵を一時ファイルにためる
// ============================================================

// 録画1本分の情報（書き出しの時に使う）
#[derive(Debug, Clone)]
pub struct RecordingInfo {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub frames: u64, // コマ数
}

const RECORD_QUEUE: usize = 8; // ffmpeg に渡す待ちの絵（これより詰まったらコマを落とす）

pub struct Recorder {
    info: RecordingInfo,
    tx: Option<SyncSender<Vec<u8>>>,
    writer: Option<JoinHandle<Result<(), String>>>,
    start: Option<Instant>, // 最初の絵の時刻（ここから数えて何コマ目かを決める）
    pub dropped: u64,       // ffmpeg が追いつかずに落としたコマ数
    pub started_at: Instant,
}

// 録画の一時ファイルを置く場所（前の録画はここで消す）
pub fn recording_dir() -> PathBuf {
    std::env::temp_dir().join("giockie-vj-rec")
}

impl Recorder {
    // 録画を始める（ffmpeg を立ち上げる）
    pub fn start(width: u32, height: u32, fps: u32) -> Result<Self, String> {
        let dir = recording_dir();
        let _ = std::fs::remove_dir_all(&dir); // 前の録画を消す
        std::fs::create_dir_all(&dir).map_err(|e| format!("一時フォルダを作れません: {e}"))?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let path = dir.join(format!("rec_{stamp}.avi"));
        let fps = fps.max(1);

        let mut child = FfmpegCommand::new()
            .hide_banner()
            .args(["-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{width}x{height}"), "-framerate", &fps.to_string()])
            .input("-")
            // MJPEG：全部のコマがキーフレームなので、どこからでも正確に切り出せる
            .args(["-c:v", "mjpeg", "-q:v", "2", "-pix_fmt", "yuvj444p", "-threads", "0"])
            .overwrite()
            .output(&path)
            .spawn()
            .map_err(|e| format!("ffmpeg を起動できません: {e}"))?;
        let mut stdin = child.take_stdin().ok_or("ffmpeg に絵を渡せません")?;

        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(RECORD_QUEUE);
        let writer = thread::spawn(move || {
            // ffmpeg のログを読み続ける（読まないと ffmpeg が止まる）。エラーは最後にまとめて返す
            let drain = thread::spawn(move || collect_errors(&mut child));
            let mut write_err = None;
            for rgba in rx {
                if let Err(e) = stdin.write_all(&rgba) {
                    write_err = Some(e.to_string());
                    break;
                }
            }
            drop(stdin); // 入力の終わり → ffmpeg がファイルを閉じる
            let (errors, ok) = drain.join().unwrap_or((vec!["ffmpeg のスレッドが落ちました".to_owned()], false));
            if ok && write_err.is_none() {
                Ok(())
            } else {
                Err(write_err.into_iter().chain(errors).collect::<Vec<_>>().join("\n"))
            }
        });

        Ok(Self {
            info: RecordingInfo { path, width, height, fps, frames: 0 },
            tx: Some(tx),
            writer: Some(writer),
            start: None,
            dropped: 0,
            started_at: Instant::now(),
        })
    }

    pub fn info(&self) -> &RecordingInfo {
        &self.info
    }

    // 読み戻した絵を渡す。描いた時刻から「何コマ目まで埋めるか」を決め、足りない分は同じ絵をくり返す
    pub fn push(&mut self, frame: CapturedFrame) {
        if frame.width != self.info.width || frame.height != self.info.height {
            return; // 録画の途中で出力解像度を変えた
        }
        let Some(tx) = &self.tx else { return };
        let start = *self.start.get_or_insert(frame.at);
        let elapsed = frame.at.saturating_duration_since(start).as_secs_f64();
        // この絵で何コマ目まで埋まるか（一番近いコマに置く。切り捨てだと端数の誤差で1コマずれる）
        let target = (elapsed * self.info.fps as f64).round() as u64 + 1;
        let need = target.saturating_sub(self.info.frames).min(self.info.fps as u64); // 引っかかっても1秒分まで
        for _ in 0..need {
            match tx.try_send(frame.rgba.clone()) {
                Ok(()) => self.info.frames += 1,
                Err(TrySendError::Full(_)) => {
                    // ffmpeg が追いついていない：このコマは落とす。
                    // 数えないので、次の絵の時に足りない分がくり返しで埋まる（録画の長さは実時間のまま）
                    self.dropped += 1;
                    break;
                }
                Err(TrySendError::Disconnected(_)) => break,
            }
        }
    }

    // 録画を止めて、ファイルを閉じる（ffmpeg が終わるまで待つ）
    pub fn finish(mut self) -> Result<RecordingInfo, String> {
        self.tx = None;
        let result = self.writer.take().map(|w| w.join().unwrap_or(Err("録画のスレッドが落ちました".to_owned())));
        result.unwrap_or(Ok(()))?;
        if self.info.frames == 0 {
            return Err("録画が空です".to_owned());
        }
        Ok(self.info.clone())
    }
}

// ffmpeg のログを最後まで読み、エラーの行と「うまく終わったか」を返す
fn collect_errors(child: &mut ffmpeg_sidecar::child::FfmpegChild) -> (Vec<String>, bool) {
    let mut errors = Vec::new();
    if let Ok(iter) = child.iter() {
        for event in iter {
            match event {
                FfmpegEvent::Error(e) | FfmpegEvent::Log(LogLevel::Error | LogLevel::Fatal, e) => errors.push(e),
                _ => {}
            }
        }
    }
    let ok = child.wait().map(|s| s.success()).unwrap_or(false);
    (errors, ok)
}

// ============================================================
// ③ 録画の n コマ目を1枚取り出す（プレビュー用。横幅 max_width に縮める）
// ============================================================

pub fn extract_frame(rec: &RecordingInfo, frame: u64, max_width: u32) -> Option<VideoFrame> {
    // -ss より前のコマは捨てられるので、n コマ目の少し前（半コマ前）を指す
    let t = (frame as f64 - 0.5).max(0.0) / rec.fps.max(1) as f64;
    let mut child = FfmpegCommand::new()
        .hide_banner()
        .args(["-ss", &format!("{t:.6}")])
        .input(&rec.path)
        .args(["-frames:v", "1", "-vf", &format!("scale='min({max_width},iw)':-2"), "-f", "rawvideo", "-pix_fmt", "rgba"])
        .output("-")
        .spawn()
        .ok()?;
    let mut result = None;
    if let Ok(iter) = child.iter() {
        for event in iter {
            if let FfmpegEvent::OutputFrame(f) = event {
                result = Some(VideoFrame { width: f.width as usize, height: f.height as usize, rgba: f.data });
                break;
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    result
}

// プレビューを別スレッドで作る（最後に頼んだコマだけ作る）
pub struct PreviewWorker {
    req: SyncSender<(RecordingInfo, u64)>,
    pub rx: Receiver<(u64, VideoFrame)>,
}

impl PreviewWorker {
    pub fn new() -> Self {
        let (req, req_rx) = mpsc::sync_channel::<(RecordingInfo, u64)>(16);
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            while let Ok(mut job) = req_rx.recv() {
                while let Ok(newer) = req_rx.try_recv() {
                    job = newer; // 溜まっていたら最後の1つだけ
                }
                if let Some(f) = extract_frame(&job.0, job.1, 640)
                    && tx.send((job.1, f)).is_err()
                {
                    break;
                }
            }
        });
        Self { req, rx }
    }

    pub fn request(&self, rec: &RecordingInfo, frame: u64) {
        let _ = self.req.try_send((rec.clone(), frame));
    }
}

// ============================================================
// ④ 書き出し
// ============================================================

// 何を書き出すか（コマは録画の番号。end は含む）
#[derive(Debug, Clone)]
pub struct ExportRequest {
    pub recording: RecordingInfo,
    pub start: u64,
    pub end: u64,
    pub out_frames: u64, // 書き出す長さ（コマ）。範囲より長ければ範囲をくり返す
    pub output: PathBuf,
}

impl ExportRequest {
    pub fn range_frames(&self) -> u64 {
        self.end.saturating_sub(self.start) + 1
    }

    // 範囲を何回並べるか
    pub fn repeats(&self) -> u64 {
        self.out_frames.max(1).div_ceil(self.range_frames().max(1))
    }
}

// ffmpeg の concat に渡す一覧（同じ録画の同じ範囲を repeats 回並べる）
//   MJPEG は全部キーフレームなので inpoint / outpoint でコマぴったりに切れる。
//   境目のコマを確実に入れる／外すため、半コマ手前（inpoint）・3/4 コマ先（outpoint）を指す
pub fn concat_list(req: &ExportRequest) -> String {
    let fps = req.recording.fps.max(1) as f64;
    let inpoint = (req.start as f64 - 0.25).max(0.0) / fps;
    let outpoint = (req.end as f64 + 0.75) / fps;
    // concat の中では ' で囲む。パスの ' は '\'' にする。\ は / にする
    let path = req.recording.path.to_string_lossy().replace('\\', "/").replace('\'', "'\\''");
    let mut s = String::from("ffconcat version 1.0\n");
    for _ in 0..req.repeats() {
        s += &format!("file '{path}'\ninpoint {inpoint:.6}\noutpoint {outpoint:.6}\n");
    }
    s
}

// 形式ごとのエンコードの指定（入力と出力ファイルの間に入る部分。追加コマンドを含む）
//   hw = 使う GPU のエンコーダ名（設定でオンにしていて、見つかった時だけ）
pub fn encode_args(s: &ExportSettings, hw: Option<&str>) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    let mut push = |xs: &[&str]| a.extend(xs.iter().map(|x| x.to_string()));
    let bitrate = format!("{}k", s.bitrate_kbps.max(1));
    match s.format {
        ExportFormat::Mp4H264 | ExportFormat::Mp4Av1 => {
            if let Some(enc) = hw {
                push(&["-c:v", enc]);
                push(&["-pix_fmt", if enc.ends_with("_qsv") { "nv12" } else { "yuv420p" }]);
                if s.bitrate_auto {
                    if enc.ends_with("_nvenc") {
                        push(&["-rc", "vbr", "-cq", "23", "-b:v", "0"]);
                    } else if enc.ends_with("_qsv") {
                        push(&["-global_quality", "23"]);
                    } else if enc.ends_with("_amf") {
                        push(&["-rc", "cqp", "-qp_i", "22", "-qp_p", "22"]);
                    }
                } else {
                    push(&["-b:v", &bitrate]);
                }
            } else if s.format == ExportFormat::Mp4H264 {
                push(&["-c:v", "libx264", "-preset", "medium", "-pix_fmt", "yuv420p"]);
                if s.bitrate_auto {
                    push(&["-crf", "18"]);
                } else {
                    push(&["-b:v", &bitrate]);
                }
            } else {
                push(&["-c:v", "libsvtav1", "-preset", "8", "-pix_fmt", "yuv420p"]);
                if s.bitrate_auto {
                    push(&["-crf", "30"]);
                } else {
                    push(&["-b:v", &bitrate]);
                }
            }
            push(&["-movflags", "+faststart"]);
        }
        ExportFormat::Mp4Vp9 => {
            push(&["-c:v", "libvpx-vp9", "-row-mt", "1", "-deadline", "good", "-cpu-used", "4", "-pix_fmt", "yuv420p"]);
            if s.bitrate_auto {
                push(&["-crf", "31", "-b:v", "0"]);
            } else {
                push(&["-b:v", &bitrate]);
            }
            push(&["-movflags", "+faststart"]);
        }
        ExportFormat::Gif => {
            let scale = anim_scale(s);
            let vf = format!(
                "fps={}{scale},split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=sierra2_4a",
                s.anim_fps.max(1)
            );
            push(&["-vf", &vf, "-loop", "0"]);
        }
        ExportFormat::Webp => {
            let vf = format!("fps={}{}", s.anim_fps.max(1), anim_scale(s));
            let q = s.webp_quality.min(100).to_string();
            push(&["-vf", &vf, "-c:v", "libwebp", "-lossless", "0", "-q:v", &q, "-loop", "0"]);
        }
        ExportFormat::Hap => {
            let fmt = match s.hap {
                HapVariant::Hap => "hap",
                HapVariant::HapQ => "hap_q",
            };
            // HAP は縦横が 4 の倍数でないと書けない
            push(&["-vf", "scale=trunc(iw/4)*4:trunc(ih/4)*4", "-c:v", "hap", "-format", fmt]);
        }
        ExportFormat::ProRes => {
            let p = s.prores_profile.min(3).to_string();
            push(&["-c:v", "prores_ks", "-profile:v", &p, "-pix_fmt", "yuv422p10le"]);
        }
    }
    a.extend(split_args(&s.extra_args));
    a
}

fn anim_scale(s: &ExportSettings) -> String {
    if s.anim_width == 0 {
        String::new()
    } else {
        format!(",scale={}:-2:flags=lanczos", s.anim_width)
    }
}

// 追加コマンドを空白で区切る（"…" で囲めば空白を含められる）
pub fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut has = false;
    for c in s.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                has = true;
            }
            c if c.is_whitespace() && !quoted => {
                if has {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            c => {
                cur.push(c);
                has = true;
            }
        }
    }
    if has {
        out.push(cur);
    }
    out
}

// 書き出し中の仕事（別スレッド）
pub struct ExportJob {
    pub output: PathBuf,
    pub total: u64,
    done: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    handle: Option<JoinHandle<Result<(), String>>>,
}

impl ExportJob {
    pub fn start(req: ExportRequest, settings: &ExportSettings, hw: Option<String>) -> Result<Self, String> {
        let list_path = recording_dir().join("export_list.ffconcat");
        std::fs::write(&list_path, concat_list(&req)).map_err(|e| format!("一時ファイルを書けません: {e}"))?;
        let args = encode_args(settings, hw.as_deref());
        let done = Arc::new(AtomicU64::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (d, c) = (done.clone(), cancel.clone());
        let output = req.output.clone();
        let out_frames = req.out_frames.max(1);
        let fps = req.recording.fps.max(1);
        // 長さの止め方：ふつうはコマ数。GIF / WebP はコマ数を変える（fps フィルター）ので秒で止める
        let secs = out_frames as f64 / fps as f64;
        let (limit, total) = if settings.format.is_animated_image() {
            let anim = settings.anim_fps.max(1) as f64;
            (["-t".to_owned(), format!("{secs:.6}")], (secs * anim).round().max(1.0) as u64)
        } else {
            (["-frames:v".to_owned(), out_frames.to_string()], out_frames)
        };
        let handle = thread::spawn(move || {
            let mut child = FfmpegCommand::new()
                .hide_banner()
                .args(["-f", "concat", "-safe", "0", "-r", &fps.to_string()])
                .input(&list_path)
                .args(&limit)
                .arg("-an")
                .args(&args)
                .overwrite()
                .output(&output)
                .spawn()
                .map_err(|e| format!("ffmpeg を起動できません: {e}"))?;
            let mut errors = Vec::new();
            if let Ok(iter) = child.iter() {
                for event in iter {
                    if c.load(Ordering::Relaxed) {
                        break;
                    }
                    match event {
                        FfmpegEvent::Progress(p) => d.store(p.frame as u64, Ordering::Relaxed),
                        FfmpegEvent::Error(e) | FfmpegEvent::Log(LogLevel::Error | LogLevel::Fatal, e) => errors.push(e),
                        _ => {}
                    }
                }
            }
            if c.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(&output); // 途中までのファイルは消す
                return Err("キャンセルしました".to_owned());
            }
            let ok = child.wait().map(|s| s.success()).unwrap_or(false);
            if ok {
                Ok(())
            } else if errors.is_empty() {
                Err("ffmpeg が失敗しました".to_owned())
            } else {
                Err(errors.join("\n"))
            }
        });
        Ok(Self { output: req.output, total, done, cancel, handle: Some(handle) })
    }

    // 0.0〜1.0
    pub fn progress(&self) -> f32 {
        (self.done.load(Ordering::Relaxed) as f64 / self.total.max(1) as f64).clamp(0.0, 1.0) as f32
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    // 終わっていれば結果を返す（まだなら None）
    pub fn poll(&mut self) -> Option<Result<(), String>> {
        if !self.handle.as_ref().is_some_and(|h| h.is_finished()) {
            return None;
        }
        let h = self.handle.take()?;
        Some(h.join().unwrap_or(Err("書き出しのスレッドが落ちました".to_owned())))
    }
}

// ============================================================
// GPU のエンコーダ（H.264 / AV1）を探す。実際に1コマ書いてみて通ったものだけ（数秒かかるので別スレッドで）
// ============================================================

const HW_CANDIDATES: [&str; 6] = ["h264_nvenc", "h264_qsv", "h264_amf", "av1_nvenc", "av1_qsv", "av1_amf"];

pub fn detect_hw_encoders() -> Receiver<Vec<String>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let found = HW_CANDIDATES
            .iter()
            .filter(|enc| {
                let Ok(mut child) = FfmpegCommand::new()
                    .hide_banner()
                    .args(["-f", "lavfi"])
                    .input("color=c=black:s=256x256:r=30:d=0.2")
                    .args(["-frames:v", "1", "-c:v", enc, "-f", "null"])
                    .output("-")
                    .spawn()
                else {
                    return false;
                };
                collect_errors(&mut child).1
            })
            .map(|s| s.to_string())
            .collect();
        let _ = tx.send(found);
    });
    rx
}

// 設定の形式に使う GPU のエンコーダ（見つかったものの中から）
pub fn pick_hw<'a>(s: &ExportSettings, found: &'a [String]) -> Option<&'a str> {
    if !s.hardware {
        return None;
    }
    let prefix = s.format.hw_prefix()?;
    found.iter().find(|e| e.starts_with(prefix)).map(|e| e.as_str())
}

// 画面に出す ffmpeg コマンド（プレビュー）
pub fn command_preview(s: &ExportSettings, hw: Option<&str>) -> String {
    encode_args(s, hw)
        .iter()
        .map(|a| if a.contains(' ') || a.contains(';') { format!("\"{a}\"") } else { a.clone() })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn default_file_name(format: ExportFormat) -> String {
    format!("giockie_output.{}", format.extension())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(frames: u64) -> RecordingInfo {
        RecordingInfo { path: PathBuf::from("C:\\tmp\\it's\\rec.avi"), width: 64, height: 36, fps: 30, frames }
    }

    #[test]
    fn repeats_fill_the_length() {
        let r = ExportRequest { recording: rec(100), start: 10, end: 19, out_frames: 25, output: PathBuf::new() };
        assert_eq!(r.range_frames(), 10);
        assert_eq!(r.repeats(), 3); // 10 + 10 + 5
        let r = ExportRequest { out_frames: 10, ..r };
        assert_eq!(r.repeats(), 1);
    }

    #[test]
    fn concat_list_points_and_quotes() {
        let r = ExportRequest { recording: rec(100), start: 3, end: 5, out_frames: 6, output: PathBuf::new() };
        let s = concat_list(&r);
        assert_eq!(s.matches("file ").count(), 2);
        assert!(s.contains("file 'C:/tmp/it'\\''s/rec.avi'"));
        assert!(s.contains("inpoint 0.091667")); // (3 - 0.25) / 30
        assert!(s.contains("outpoint 0.191667")); // (5 + 0.75) / 30
    }

    #[test]
    fn args_per_format() {
        let mut s = ExportSettings::default();
        assert!(encode_args(&s, None).windows(2).any(|w| w == ["-c:v", "libx264"]));
        assert!(encode_args(&s, Some("h264_nvenc")).windows(2).any(|w| w == ["-c:v", "h264_nvenc"]));
        s.bitrate_auto = false;
        s.bitrate_kbps = 8000;
        assert!(encode_args(&s, None).windows(2).any(|w| w == ["-b:v", "8000k"]));
        s.format = ExportFormat::Hap;
        s.hap = HapVariant::HapQ;
        assert!(encode_args(&s, None).windows(2).any(|w| w == ["-format", "hap_q"]));
        s.format = ExportFormat::Gif;
        s.extra_args = "-metadata title=\"a b\"".to_owned();
        let a = encode_args(&s, None);
        assert_eq!(&a[a.len() - 2..], ["-metadata", "title=a b"]);
    }

    #[test]
    fn pick_hw_only_when_on_and_found() {
        let found = vec!["h264_qsv".to_owned(), "av1_nvenc".to_owned()];
        let mut s = ExportSettings::default();
        assert_eq!(pick_hw(&s, &found), None);
        s.hardware = true;
        assert_eq!(pick_hw(&s, &found), Some("h264_qsv"));
        s.format = ExportFormat::Mp4Av1;
        assert_eq!(pick_hw(&s, &found), Some("av1_nvenc"));
        s.format = ExportFormat::Gif;
        assert_eq!(pick_hw(&s, &found), None);
    }

    // ffmpeg を使う通しのテスト：作った絵を録画 → 範囲をくり返して書き出す → コマ数を確かめる
    //   cargo test -- --ignored record_and_export で動かす（ffmpeg が要る）
    #[test]
    #[ignore]
    fn record_and_export() {
        crate::backend::player::ensure_ffmpeg().unwrap();
        let (w, h, fps) = (64u32, 36u32, 30u32);
        let mut r = Recorder::start(w, h, fps).unwrap();
        let t0 = Instant::now();
        for i in 0..30u64 {
            let v = (i * 8) as u8;
            r.push(CapturedFrame {
                at: t0 + std::time::Duration::from_secs_f64(i as f64 / fps as f64),
                width: w,
                height: h,
                rgba: [v, v, v, 255].repeat((w * h) as usize),
            });
            thread::sleep(std::time::Duration::from_millis(5));
        }
        let info = r.finish().unwrap();
        assert_eq!(info.frames, 30);
        // 10 コマ目が取り出せる（灰色 80 前後）
        let f = extract_frame(&info, 10, 64).unwrap();
        assert!((f.rgba[0] as i32 - 80).abs() < 8, "10 コマ目の明るさ {}", f.rgba[0]);

        // (形式, GIF / WebP のコマ数, 書き出したファイルのコマ数)。25 コマ = 30fps で 0.833 秒 → 15fps なら 12〜13 コマ
        for (format, anim_fps, expect) in [
            (ExportFormat::Mp4H264, 30, 25..=25),
            (ExportFormat::Mp4Av1, 30, 25..=25),
            (ExportFormat::Mp4Vp9, 30, 25..=25),
            (ExportFormat::Gif, 15, 12..=13),
            (ExportFormat::Webp, 15, 12..=13),
            (ExportFormat::Hap, 30, 25..=25),
            (ExportFormat::ProRes, 30, 25..=25),
        ] {
            let ext = format.extension();
            let out = recording_dir().join(format!("test_out_{format:?}.{ext}"));
            let req = ExportRequest { recording: info.clone(), start: 5, end: 14, out_frames: 25, output: out.clone() };
            let s = ExportSettings { format, anim_fps, anim_width: 0, ..Default::default() };
            let mut job = ExportJob::start(req, &s, None).unwrap();
            let res = loop {
                if let Some(r) = job.poll() {
                    break r;
                }
                thread::sleep(std::time::Duration::from_millis(20));
            };
            res.unwrap();
            // 書き出したファイルのコマ数を数える
            let mut child = FfmpegCommand::new().input(&out).args(["-f", "null"]).output("-").spawn().unwrap();
            let mut frames = 0;
            for e in child.iter().unwrap() {
                if let FfmpegEvent::Progress(p) = e {
                    frames = p.frame;
                }
            }
            let _ = child.wait();
            assert!(expect.contains(&frames), "{format:?} のコマ数 {frames}");
        }
    }
}
