// GPU 合成（Deck A / B → Main / A / B の3出力）
//
// 担当：映像・GPU チーム。部品は gpu.rs、ここはその組み立て。
//
// 1フレームの流れ（仕様たたき台「9.映像の合成ルール」）
//   ① 届いた動画フレームをトラックごとの GPU テクスチャに書き込む（届かなければ前の絵のまま）
//      素材が [FX]（シェーダー）のトラックは、②で重ねる直前に GeneratorPass でトラックのテクスチャに描く
//      （大きさ = shader_render_size：ブロックの指定と環境設定の上限の小さい方。時間はブロックが始まった拍から数える → shader_frame）
//      ブロックの「自動」がオンなら、GPU で測った描画時間が 1 本 SHADER_BUDGET_MS 以下・全部で SHADER_TOTAL_BUDGET_MS 以下に
//      なるまで解像度を落とす（shader_budgets → shader_auto_step）
//   ② Deck ごとに、透明の土台へ トラック8 → … → トラック1 の順で BlendPass で重ねる
//      （置き方 Transform2D・BlendMode・Opacity はトラック／ブロックの値。動画の無いトラックは飛ばす）
//      重ねる前に、トラックエフェクトを左のタブから順に動画の絵へかける（MIX 0 は飛ばす）
//   ③ A・B を黒の上に置いて A出力・B出力にする
//   ④ A と B を CrossfadePass で混ぜる → マスターエフェクト（オフ・MIX 0 のものは飛ばす）
//      → 黒の上にマスターOpacity で重ねる → Main
// 合成用のテクスチャはすべて出力解像度（AppSettings の output_width × output_height）。

use crate::backend::gpu::{BlendPass, CrossfadePass, EffectPass, GeneratorPass, GpuTexture, GpuTimer};
use crate::backend::isf::FrameValues;
use crate::backend::recorder::{CapturedFrame, FrameCapture};
use crate::backend::types::{
    AssetData, AssetId, AssetKind, BlendMode, DeckSide, EffectKind, MasterEffect, SceneData, TRACKS_PER_DECK, Transform2D,
    VideoFrame, moved_index, shader_render_size,
};
use eframe::egui_wgpu::wgpu;
use eframe::{egui, egui_wgpu};
use std::collections::HashMap;
use std::path::Path;

// [FX] の TIME の基準の BPM（この BPM の時に実時間と同じ速さで進む）
pub const SHADER_BASE_BPM: f64 = 120.0;

// [FX] の「自動」：シェーダー1本の 1 フレームの描画時間をこれ以下にする（ミリ秒。60FPS の 1 フレーム分）
pub const SHADER_BUDGET_MS: f32 = 16.0;
// [FX] の「自動」：同時に描くシェーダー全部の合計をこれ以下にする（ミリ秒）
pub const SHADER_TOTAL_BUDGET_MS: f32 = 50.0;
// 自動で選ぶ解像度（ブロックの解像度に対する倍率。縦横それぞれ）。重さはおよそ倍率の2乗
const AUTO_STEPS: [f32; 11] = [1.0, 0.875, 0.75, 0.625, 0.5, 0.4375, 0.375, 0.3125, 0.25, 0.1875, 0.125];
// まだ測ったことのないシェーダーは小さく始める（いきなり重すぎて GPU が止まらないように。測れたらすぐ上げる）
const AUTO_FIRST_STEP: usize = 8; // 0.25

// [FX] のトラックの今の状態（素材セッティングに出す）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShaderStatus {
    pub width: u32,
    pub height: u32,
    pub gpu_ms: Option<f32>, // 最後に測った描画時間（測れない GPU・まだ測っていない時は None）
    pub lowered: bool,       // 自動で解像度を落としている
}

// 毎フレームの3出力。UI はこの TextureId を egui::Image で表示するだけ
#[derive(Debug, Clone, Copy, Default)]
pub struct RenderOutputs {
    pub main: Option<egui::TextureId>,
    pub a_out: Option<egui::TextureId>,
    pub b_out: Option<egui::TextureId>,
}

// render_frame に渡すもの（保存データから読むだけ）
pub struct RenderInput<'a> {
    pub scene: &'a SceneData,
    pub master_effects: &'a [MasterEffect],
    pub master_opacity: f32,
    pub time_sec: f32, // エフェクトの時間（Glitch など）
    // [FX]（シェーダー）用
    pub assets: &'a [AssetData], // どの素材がシェーダーか・ファイルの場所
    pub workspace: &'a Path,     // シェーダーのファイル（asset.source）の基準
    pub beat: f64,               // 通算拍数（BeatClock::total_beats）
    pub bpm: f32,
    pub bar_beats: f64,    // 何拍で1小節か（BAR_PHASE 用）
    pub dt_sec: f32,       // 前のフレームからの秒（TIMEDELTA 用）
    pub shader_max_height: u32, // シェーダーを描く解像度の上限（縦。AppSettings.shader_max_height）
}

// トラック1本分の動画テクスチャ（[FX] のトラックはシェーダーの描き先）
struct TrackTex {
    asset: AssetId, // どの素材の絵か（素材が替わったら古い絵は使わない）
    tex: GpuTexture,
    fx_work: Option<[GpuTexture; 2]>, // トラックエフェクト用（動画と同じ大きさ。初めてエフェクトをかけた時に作る）
    start_beat: f64,  // [FX]：ブロックが始まった拍（拍の頭にそろえる）。TIME・BEAT はここから数える
    frame_index: i32, // [FX]：FRAMEINDEX
    timer: Option<GpuTimer>, // [FX]：描画時間を測る（GPU が対応していない時は None）
    timer_px: f32,           // 測っている時の画素数
    gpu_ms: Option<f32>,     // 最後に測った描画時間
    auto_step: usize,        // 自動の時の AUTO_STEPS の番号
    lowered: bool,           // 自動で落としているか（素材セッティングに出す）
}

impl TrackTex {
    fn new(device: &wgpu::Device, asset: AssetId, w: u32, h: u32, label: &str) -> Self {
        Self {
            asset,
            tex: GpuTexture::new(device, w, h, label),
            fx_work: None,
            start_beat: 0.0,
            frame_index: 0,
            timer: None,
            timer_px: 0.0,
            gpu_ms: None,
            auto_step: AUTO_FIRST_STEP,
            lowered: false,
        }
    }
}

// 素材パレットの [FX] 1つ分のシェーダー（使う時に作って取っておく）
enum ShaderSlot {
    Ready(GeneratorPass),
    Failed, // 作れなかった（エラーは take_shader_errors で UI に渡す）
}

// Deck 1つ分の合成用テクスチャ
struct DeckTargets {
    work: [GpuTexture; 2], // 重ねる途中（交互に読み書きする）
    out: GpuTexture,       // 黒の上に置いた完成品（A出力 / B出力）
    out_id: egui::TextureId,
}

pub struct VjRenderer {
    state: egui_wgpu::RenderState,
    width: u32,
    height: u32,

    blend: BlendPass,
    crossfade: CrossfadePass,
    effects: HashMap<EffectKind, EffectPass>, // 使うときに作る
    shaders: HashMap<AssetId, ShaderSlot>,    // [FX]。素材パレットに入った順に1フレーム1本ずつ前もって作る
    shader_errors: Vec<(AssetId, String)>,    // 作れなかったシェーダー（まだ UI に渡していないもの）
    shader_cost: HashMap<AssetId, f32>,       // 測った重さ（1画素あたりのミリ秒）。自動で解像度を決めるのに使う

    black: GpuTexture, // 1×1 の黒（最後に敷く土台）
    tracks: HashMap<(DeckSide, usize), TrackTex>,
    decks: [DeckTargets; 2], // [A, B]
    master_work: [GpuTexture; 2],
    main: GpuTexture,
    main_id: egui::TextureId,
    capture: Option<FrameCapture>, // 録画中だけ：Main を毎フレーム CPU に読み戻す
    captured: Vec<CapturedFrame>,   // 読み戻せた絵（take_captured で渡す）
}

fn deck_index(side: DeckSide) -> usize {
    match side {
        DeckSide::A => 0,
        DeckSide::B => 1,
    }
}

impl VjRenderer {
    // 起動時に1回だけ呼ぶ（cc.wgpu_render_state から）。width × height = 出力解像度
    pub fn new(state: &egui_wgpu::RenderState, width: u32, height: u32) -> Self {
        let device = &state.device;
        let black = GpuTexture::new(device, 1, 1, "black");
        black.upload_rgba(&state.queue, &[0, 0, 0, 255]);

        let mut egui_renderer = state.renderer.write();
        let mut register = |tex: &GpuTexture| egui_renderer.register_native_texture(device, &tex.view, wgpu::FilterMode::Linear);
        let make_deck = |label: &str, register: &mut dyn FnMut(&GpuTexture) -> egui::TextureId| {
            let out = GpuTexture::new(device, width, height, &format!("{label}_out"));
            let out_id = register(&out);
            DeckTargets {
                work: [
                    GpuTexture::new(device, width, height, &format!("{label}_work0")),
                    GpuTexture::new(device, width, height, &format!("{label}_work1")),
                ],
                out,
                out_id,
            }
        };
        let decks = [make_deck("deck_a", &mut register), make_deck("deck_b", &mut register)];
        let main = GpuTexture::new(device, width, height, "main");
        let main_id = register(&main);
        drop(egui_renderer);

        Self {
            state: state.clone(),
            width,
            height,
            blend: BlendPass::new(device),
            crossfade: CrossfadePass::new(device),
            effects: HashMap::new(),
            shaders: HashMap::new(),
            shader_errors: Vec::new(),
            shader_cost: HashMap::new(),
            black,
            tracks: HashMap::new(),
            decks,
            master_work: [
                GpuTexture::new(device, width, height, "master_work0"),
                GpuTexture::new(device, width, height, "master_work1"),
            ],
            main,
            main_id,
            capture: None,
            captured: Vec::new(),
        }
    }

    // 出力解像度を変える（環境設定で変えたとき）。合成用テクスチャを作り直して egui の登録も差し替える
    pub fn set_output_size(&mut self, width: u32, height: u32) {
        if self.width == width.max(1) && self.height == height.max(1) {
            return;
        }
        let device = &self.state.device;
        let mut egui_renderer = self.state.renderer.write();
        for (i, d) in self.decks.iter_mut().enumerate() {
            for (j, w) in d.work.iter_mut().enumerate() {
                w.ensure_size(device, width, height, &format!("deck{i}_work{j}"));
            }
            d.out.ensure_size(device, width, height, &format!("deck{i}_out"));
            egui_renderer.update_egui_texture_from_wgpu_texture(device, &d.out.view, wgpu::FilterMode::Linear, d.out_id);
        }
        for (j, w) in self.master_work.iter_mut().enumerate() {
            w.ensure_size(device, width, height, &format!("master_work{j}"));
        }
        self.main.ensure_size(device, width, height, "main");
        egui_renderer.update_egui_texture_from_wgpu_texture(device, &self.main.view, wgpu::FilterMode::Linear, self.main_id);
        self.width = self.main.width;
        self.height = self.main.height;
    }

    // トラックを並べ替えたとき、動画テクスチャも一緒に付け替える（PlayManager::move_track と同じ）
    pub fn move_track(&mut self, side: DeckSide, from: usize, to: usize) {
        let old = std::mem::take(&mut self.tracks);
        self.tracks = old
            .into_iter()
            .map(|((s, t), v)| if s == side { ((s, moved_index(t, from, to)), v) } else { ((s, t), v) })
            .collect();
    }

    // 録画：オンの間、毎フレーム Main を CPU に読み戻す（take_captured で受け取る）
    pub fn set_capture(&mut self, on: bool) {
        if !on {
            self.capture = None;
            self.captured.clear();
        } else if self.capture.as_ref().is_none_or(|c| c.size() != (self.width, self.height)) {
            self.capture = Some(FrameCapture::new(&self.state.device, self.width, self.height));
        }
    }

    // 読み戻せた Main の絵（古い順）
    pub fn take_captured(&mut self) -> Vec<CapturedFrame> {
        std::mem::take(&mut self.captured)
    }

    // 別のプロジェクトを開いた時に呼ぶ（素材の番号が振り直されるので、作ったシェーダーと絵を捨てる）
    pub fn reset_assets(&mut self) {
        self.shaders.clear();
        self.shader_errors.clear();
        self.shader_cost.clear();
        self.tracks.clear();
    }

    // [FX] のトラックの今の解像度と描画時間（素材セッティングに出す。シェーダーでなければ None）
    pub fn shader_status(&self, side: DeckSide, track: usize) -> Option<ShaderStatus> {
        let tt = self.tracks.get(&(side, track))?;
        matches!(self.shaders.get(&tt.asset), Some(ShaderSlot::Ready(_))).then(|| ShaderStatus {
            width: tt.tex.width,
            height: tt.tex.height,
            gpu_ms: tt.gpu_ms,
            lowered: tt.lowered,
        })
    }

    // GPU で描画時間を測れるか（測れない GPU では「自動」は効かない）
    pub fn can_measure_gpu(&self) -> bool {
        self.state.device.features().contains(wgpu::Features::TIMESTAMP_QUERY)
    }

    // 作れなかった [FX] のシェーダーとエラーの文章（前に呼んでから増えた分。UI がお知らせに出す）
    pub fn take_shader_errors(&mut self) -> Vec<(AssetId, String)> {
        std::mem::take(&mut self.shader_errors)
    }

    // [FX] のシェーダーを読んで GPU で描ける形にする（だめなら Failed にして、エラーは take_shader_errors へ）
    fn prepare_shader(&mut self, asset: &AssetData, workspace: &Path) {
        let path = workspace.join(&asset.source);
        let label = format!("fx_{}", asset.id.0);
        let result = std::fs::read_to_string(&path)
            .map_err(|e| format!("ファイルが読めません（{}）: {e}", path.display()))
            .and_then(|src| crate::backend::isf::compile(&src))
            .and_then(|shader| GeneratorPass::new(&self.state.device, &label, shader));
        let slot = match result {
            Ok(g) => ShaderSlot::Ready(g),
            Err(e) => {
                self.shader_errors.push((asset.id, e));
                ShaderSlot::Failed
            }
        };
        self.shaders.insert(asset.id, slot);
    }

    // 毎フレーム呼んで3つの出力を返す
    //   frames … PlayManager::collect_frames() の結果（このフレームで新しく届いた絵だけ）
    pub fn render_frame(&mut self, input: &RenderInput, frames: HashMap<(DeckSide, usize), VideoFrame>) -> RenderOutputs {
        let scene = input.scene;
        let device = self.state.device.clone();
        let queue = self.state.queue.clone();

        // ① 動画テクスチャを今のシーンに合わせる → 届いたフレームを書き込む
        let playing_asset = |side: DeckSide, t: usize| -> Option<AssetId> {
            if t >= scene.visible_tracks as usize {
                return None;
            }
            let track = &scene.deck(side).tracks[t];
            track.active_slot().and_then(|s| track.slots[s].asset_id)
        };
        let is_shader = |id: AssetId| input.assets.iter().any(|a| a.id == id && a.kind == AssetKind::Shader);
        // 素材が替わった・止まったトラックの古い絵は捨てる
        self.tracks.retain(|&(side, t), tt| playing_asset(side, t) == Some(tt.asset));

        // [FX]：素材パレットに入っていてまだ作っていないシェーダーを、1フレーム1本ずつ前もって作る
        //   （ブロックを押した瞬間に作ると、そのフレームだけ止まるため）
        if let Some(a) = input.assets.iter().find(|a| a.kind == AssetKind::Shader && !self.shaders.contains_key(&a.id)) {
            self.prepare_shader(a, input.workspace);
        }
        // [FX] のトラック：描き先のテクスチャを用意（描くのは②で重ねる直前）
        //   大きさ = ブロックの指定と環境設定の上限の小さい方。「自動」なら測った重さで更に落とす
        //   予算：1 本 SHADER_BUDGET_MS、全部で SHADER_TOTAL_BUDGET_MS（shader_budgets）
        let mut fixed_ms = 0.0; // 「自動」オフで描くものの合計（下げられないので先に引く）
        let mut auto_count = 0;
        for side in [DeckSide::A, DeckSide::B] {
            for t in 0..TRACKS_PER_DECK {
                let Some(asset) = playing_asset(side, t).filter(|&id| is_shader(id)) else { continue };
                let track = &scene.deck(side).tracks[t];
                if !scene.is_track_visible(side, t) || track.opacity <= 0.0 {
                    continue; // 描かないものは数えない
                }
                let Some(slot) = track.active_slot().map(|s| &track.slots[s]) else { continue };
                let can_auto = self.tracks.get(&(side, t)).is_none_or(|tt| tt.timer.is_some()) && self.can_measure_gpu();
                if slot.shader_auto && can_auto {
                    auto_count += 1;
                } else if let Some(cost) = self.shader_cost.get(&asset) {
                    let (bw, bh) = shader_render_size((self.width, self.height), input.shader_max_height, slot.shader_height);
                    fixed_ms += cost * (bw * bh) as f32;
                }
            }
        }
        let budget = shader_budgets(auto_count, fixed_ms);
        for side in [DeckSide::A, DeckSide::B] {
            for t in 0..TRACKS_PER_DECK {
                let Some(asset) = playing_asset(side, t).filter(|&id| is_shader(id)) else { continue };
                if !self.shaders.contains_key(&asset) {
                    if let Some(a) = input.assets.iter().find(|a| a.id == asset) {
                        self.prepare_shader(a, input.workspace); // まだ作っていなければ今作る
                    }
                }
                let track = &scene.deck(side).tracks[t];
                let Some(slot) = track.active_slot().map(|s| &track.slots[s]) else { continue };
                let (bw, bh) = shader_render_size((self.width, self.height), input.shader_max_height, slot.shader_height);
                let label = format!("track_{side:?}_{t}");
                let tt = self.tracks.entry((side, t)).or_insert_with(|| {
                    let mut tt = TrackTex::new(&device, asset, bw, bh, &label);
                    tt.start_beat = input.beat.floor(); // 拍の頭から数える（BPM に合わせるため）
                    tt.timer = GpuTimer::new(&device, &queue);
                    tt
                });
                let (sw, sh) = if slot.shader_auto && tt.timer.is_some() {
                    tt.auto_step = shader_auto_step(self.shader_cost.get(&asset).copied(), (bw * bh) as f32, tt.auto_step, budget);
                    let k = AUTO_STEPS[tt.auto_step];
                    (((bw as f32 * k).round() as u32).max(1), ((bh as f32 * k).round() as u32).max(1))
                } else {
                    (bw, bh)
                };
                tt.lowered = (sw, sh) != (bw, bh);
                tt.tex.ensure_size(&device, sw, sh, &label);
            }
        }

        for ((side, t), frame) in frames {
            let Some(asset) = playing_asset(side, t) else { continue };
            let (w, h) = (frame.width as u32, frame.height as u32);
            if frame.rgba.len() != (w * h * 4) as usize || w == 0 || h == 0 {
                continue; // 壊れたフレームは無視
            }
            let label = format!("track_{side:?}_{t}");
            let tt = self
                .tracks
                .entry((side, t))
                .or_insert_with(|| TrackTex::new(&device, asset, w, h, &label));
            tt.asset = asset;
            tt.tex.ensure_size(&device, w, h, &label);
            tt.tex.upload_rgba(&queue, &frame.rgba);
        }

        self.blend.begin_frame();
        self.crossfade.begin_frame();
        for fx in self.effects.values_mut() {
            fx.begin_frame();
        }
        for s in self.shaders.values_mut() {
            if let ShaderSlot::Ready(g) = s {
                g.begin_frame();
            }
        }
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("vj_frame") });

        // ② ③ Deck ごとの合成
        //   result[i] = Deck の合成結果（透明の所あり）が入っている work の番号
        let mut result = [0usize; 2];
        for side in [DeckSide::A, DeckSide::B] {
            let di = deck_index(side);
            let deck = scene.deck(side);
            let d = &self.decks[di];
            let mut cur = 0;
            d.work[cur].clear(&mut enc, wgpu::Color::TRANSPARENT);
            // トラック8（下）→ トラック1（上）
            for t in (0..TRACKS_PER_DECK).rev() {
                let track = &deck.tracks[t];
                if !scene.is_track_visible(side, t) || track.opacity <= 0.0 {
                    continue;
                }
                let Some(slot) = track.active_slot() else { continue };
                let Some(tt) = self.tracks.get_mut(&(side, t)) else { continue }; // まだ1枚も届いていない

                // [FX]：このフレームの絵をシェーダーで描く（作れなかったシェーダーのトラックは飛ばす）
                if let Some(slot) = self.shaders.get_mut(&tt.asset) {
                    let ShaderSlot::Ready(generator) = slot else { continue };
                    let frame = shader_frame(input, tt.start_beat, tt.frame_index);
                    let writes = tt.timer.as_ref().and_then(|tm| tm.writes());
                    let measuring = writes.is_some();
                    generator.run(&device, &queue, &mut enc, &tt.tex, &frame, &[], writes);
                    if measuring && let Some(tm) = &mut tt.timer {
                        tm.resolve(&mut enc);
                        tt.timer_px = (tt.tex.width * tt.tex.height) as f32;
                    }
                    tt.frame_index = tt.frame_index.wrapping_add(1);
                }

                // トラックエフェクト：左のタブから順に、動画の絵（置き方を変える前）にかける。MIX 0 は飛ばす
                let chain: Vec<(EffectKind, f32, Vec<f32>)> = track
                    .effects
                    .iter()
                    .map(|e| {
                        let (mix, params) = e.resolve();
                        (e.kind, mix, params)
                    })
                    .filter(|(_, mix, _)| *mix > 0.0)
                    .collect();
                if !chain.is_empty() {
                    let (w, h) = (tt.tex.width, tt.tex.height);
                    let work = tt.fx_work.get_or_insert_with(|| {
                        [0, 1].map(|j| GpuTexture::new(&device, w, h, &format!("track_fx_{side:?}_{t}_{j}")))
                    });
                    for (j, wk) in work.iter_mut().enumerate() {
                        wk.ensure_size(&device, w, h, &format!("track_fx_{side:?}_{t}_{j}"));
                    }
                }
                let tt = &*tt;
                let mut src = &tt.tex;
                if let Some(work) = tt.fx_work.as_ref().filter(|_| !chain.is_empty()) {
                    for (k, (kind, mix, params)) in chain.iter().enumerate() {
                        let fx = self.effects.entry(*kind).or_insert_with(|| EffectPass::for_effect(&device, *kind));
                        fx.run(&device, &queue, &mut enc, src, &work[k % 2], *mix, params, input.time_sec);
                        src = &work[k % 2];
                    }
                }

                let tf = &track.slots[slot].transform;
                self.blend.run(&device, &queue, &mut enc, &d.work[cur], src, &d.work[1 - cur], track.blend_mode, track.opacity, tf);
                cur = 1 - cur;
            }
            result[di] = cur;
            // 黒の上に置く（透明の所を黒にして、そのまま画面に出せる絵にする）
            self.blend.run(&device, &queue, &mut enc, &self.black, &d.work[cur], &d.out, BlendMode::Normal, 1.0, &Transform2D::default());
        }

        // ④ クロスフェード → マスターエフェクト → マスターOpacity
        let x = scene.crossfader as f32 / 255.0;
        let (a, b) = (&self.decks[0].work[result[0]], &self.decks[1].work[result[1]]);
        self.crossfade.run(&device, &queue, &mut enc, a, b, &self.master_work[0], x);
        let mut cur = 0;
        for me in input.master_effects.iter().filter(|me| me.enabled) {
            let (mix, params) = me.resolve();
            if mix <= 0.0 {
                continue; // MIX 0 は原画のままなので飛ばす
            }
            let fx = self.effects.entry(me.effect).or_insert_with(|| EffectPass::for_effect(&device, me.effect));
            fx.run(&device, &queue, &mut enc, &self.master_work[cur], &self.master_work[1 - cur], mix, &params, input.time_sec);
            cur = 1 - cur;
        }
        self.blend.run(
            &device,
            &queue,
            &mut enc,
            &self.black,
            &self.master_work[cur],
            &self.main,
            BlendMode::Normal,
            input.master_opacity.clamp(0.0, 1.0),
            &Transform2D::default(),
        );

        // [FX] の描画時間：前のフレームで測ったものを読み戻し用へ（同じ submit だと古い値が読めるので1つ遅らせる）
        for tt in self.tracks.values_mut() {
            if let Some(tm) = &mut tt.timer {
                tm.copy(&mut enc);
            }
        }
        // 録画中：できあがった Main を読み戻し用へコピー
        if let Some(c) = &mut self.capture {
            c.copy(&mut enc, &self.main);
        }
        queue.submit([enc.finish()]);
        if let Some(c) = &mut self.capture {
            c.after_submit();
        }

        // 読み戻しを頼み、届いていれば重さ（1画素あたり）を覚える
        let mut measuring = false;
        for tt in self.tracks.values_mut() {
            if let Some(tm) = &mut tt.timer {
                tm.after_submit();
                measuring = true;
            }
        }
        if measuring || self.capture.is_some() {
            let _ = device.poll(wgpu::PollType::Poll); // 待たない（届いた分の知らせを受け取るだけ）
        }
        if let Some(c) = &mut self.capture {
            self.captured.extend(c.take());
        }
        if measuring {
            for tt in self.tracks.values_mut() {
                let Some(ms) = tt.timer.as_mut().and_then(|tm| tm.take_ms()) else { continue };
                tt.gpu_ms = Some(ms);
                if tt.timer_px > 0.0 {
                    let c = ms / tt.timer_px;
                    let cost = self.shader_cost.entry(tt.asset).or_insert(c);
                    // 重くなった時はすぐ、軽くなった時はゆっくり合わせる（解像度が行ったり来たりしないように）
                    *cost = if c > *cost { c } else { *cost * 0.8 + c * 0.2 };
                }
            }
        }

        RenderOutputs { main: Some(self.main_id), a_out: Some(self.decks[0].out_id), b_out: Some(self.decks[1].out_id) }
    }
}

// [FX] の「自動」：AUTO_STEPS のどれで描くか
//   cost … 測った重さ（1画素あたりのミリ秒。まだ測っていなければ None → 小さく始める）
//   pixels … ブロックの解像度（倍率 1.0）の画素数、now … 今の番号
//   budget … この 1 本の予算（ms。shader_budgets で決める）
//   今の大きさで budget を超えそうなら、その 8 割に収まる所まで下げる。
//   上げるのは 7 割に収まる時だけ（上げた途端に超えて下げる、を繰り返さないように）
pub fn shader_auto_step(cost: Option<f32>, pixels: f32, now: usize, budget: f32) -> usize {
    let Some(cost) = cost else { return now.min(AUTO_STEPS.len() - 1) };
    let est = |i: usize| cost * pixels * AUTO_STEPS[i] * AUTO_STEPS[i];
    let fit = |limit: f32| (0..AUTO_STEPS.len()).find(|&i| est(i) <= limit).unwrap_or(AUTO_STEPS.len() - 1);
    let now = now.min(AUTO_STEPS.len() - 1);
    if est(now) > budget {
        fit(budget * 0.8).max(now)
    } else {
        fit(budget * 0.7).min(now)
    }
}

// [FX] の「自動」1 本あたりの予算（ms）
//   全部の予算（SHADER_TOTAL_BUDGET_MS）から「自動」オフの分（fixed_ms）を引いて、「自動」の本数で等分する。
//   ただし 1 本 SHADER_BUDGET_MS より多くはしない（3 本までは 16ms ずつ、4 本なら 12.5ms ずつ…）
pub fn shader_budgets(auto_count: usize, fixed_ms: f32) -> f32 {
    let left = (SHADER_TOTAL_BUDGET_MS - fixed_ms).max(0.0);
    (left / auto_count.max(1) as f32).min(SHADER_BUDGET_MS)
}

// [FX] のシェーダーに渡す時間など
//   TIME      = ブロックが始まってからの拍数を秒にしたもの（BPM120 で実時間と同じ。BPM140 なら速く、60 なら半分の速さ）
//   BEAT      = ブロックが始まってからの拍数（拍の頭から数え始めるので、整数の所が拍の頭）
//   BAR_PHASE = 小節の中の位置 0.0〜1.0（通算拍数で数えるので、どのトラックでもそろう）
pub fn shader_frame(input: &RenderInput, start_beat: f64, frame_index: i32) -> FrameValues {
    let beats = (input.beat - start_beat).max(0.0);
    let bar = input.bar_beats.max(1.0);
    FrameValues {
        time: (beats * 60.0 / SHADER_BASE_BPM) as f32,
        time_delta: input.dt_sec * input.bpm / SHADER_BASE_BPM as f32,
        frame_index,
        beat: beats as f32,
        bar_phase: (input.beat.rem_euclid(bar) / bar) as f32,
        bpm: input.bpm,
        width: 0.0, // GeneratorPass::run が描き先の大きさを入れる
        height: 0.0,
        date: date_now(),
    }
}

// ISF の DATE（年・月・日・その日の秒）。時差は見ない（UTC）
fn date_now() -> [f32; 4] {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let days = (secs / 86400.0).floor() as i64;
    // 1970-01-01 からの日数 → 年月日（Howard Hinnant の civil_from_days）
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    [year as f32, month as f32, day as f32, (secs - days as f64 * 86400.0) as f32]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(scene: &SceneData, beat: f64, bpm: f32) -> RenderInput<'_> {
        RenderInput {
            scene,
            master_effects: &[],
            master_opacity: 1.0,
            time_sec: 0.0,
            assets: &[],
            workspace: Path::new("."),
            beat,
            bpm,
            bar_beats: 4.0,
            dt_sec: 1.0 / 60.0,
            shader_max_height: 1080,
        }
    }

    // 自動の解像度：重い時は下げる・軽ければ上げる・境目で行ったり来たりしない
    #[test]
    fn auto_step_keeps_under_budget() {
        let px = 1920.0 * 1080.0;
        // まだ測っていない → そのまま（小さく始めた番号）
        let b = 50.0; // この下の数字は予算 50ms で考えたもの
        assert_eq!(shader_auto_step(None, px, AUTO_FIRST_STEP, b), AUTO_FIRST_STEP);
        // 全画面で 10ms の軽いもの → 1.0 まで上げる
        assert_eq!(shader_auto_step(Some(10.0 / px), px, AUTO_FIRST_STEP, b), 0);
        // 全画面で 633ms（00-lava）→ 8割（40ms）に収まる所：0.25 で約 40ms
        let lava = 633.0 / px;
        let s = shader_auto_step(Some(lava), px, 0, b);
        assert!(lava * px * AUTO_STEPS[s].powi(2) <= b * 0.8, "{s}");
        assert!(lava * px * AUTO_STEPS[s - 1].powi(2) > b * 0.8);
        // 下げた所で落ち着く（次も同じ番号）
        assert_eq!(shader_auto_step(Some(lava), px, s, b), s);
        // 1.0 で 45ms：予算内なので下げない。1.0 で 55ms なら下げる
        assert_eq!(shader_auto_step(Some(45.0 / px), px, 0, b), 0);
        assert!(shader_auto_step(Some(55.0 / px), px, 0, b) > 0);
        // どこまで下げても超える重さ → 一番小さい所
        assert_eq!(shader_auto_step(Some(1e6 / px), px, 0, b), AUTO_STEPS.len() - 1);
        // 予算 16ms なら 00-lava はもっと小さく
        assert!(shader_auto_step(Some(lava), px, 0, 16.0) > s);
    }

    // 予算：1 本 16ms、全部で 50ms（「自動」オフの分は先に引く）
    #[test]
    fn budgets_split_total() {
        assert_eq!(shader_budgets(1, 0.0), 16.0);
        assert_eq!(shader_budgets(3, 0.0), 16.0); // 48ms ≤ 50ms
        assert_eq!(shader_budgets(4, 0.0), 12.5);
        assert_eq!(shader_budgets(10, 0.0), 5.0);
        assert_eq!(shader_budgets(2, 30.0), 10.0); // オフの分 30ms を引いた残り 20ms を2本で
        assert_eq!(shader_budgets(1, 80.0), 0.0); // オフの分だけで超えている → 自動のものは一番小さく
        assert_eq!(shader_budgets(0, 0.0), 16.0);
    }

    // TIME は拍で進む（BPM120 で1拍 0.5 秒）。BAR_PHASE は通算拍数で小節の中の位置
    #[test]
    fn shader_time_follows_beats() {
        let scene = SceneData::new(crate::backend::types::SceneId(1), "test");
        let f = shader_frame(&input(&scene, 10.0, 120.0), 6.0, 3);
        assert_eq!((f.time, f.beat, f.frame_index), (2.0, 4.0, 3));
        assert!((f.bar_phase - 0.5).abs() < 1e-6, "10拍目は小節（4拍）の半分");
        // BPM が倍なら1フレームの TIMEDELTA も倍
        let fast = shader_frame(&input(&scene, 10.0, 240.0), 6.0, 0);
        assert!((fast.time_delta - 2.0 / 60.0).abs() < 1e-6);
        // 開始より前（tap で拍が戻った時など）は 0
        assert_eq!(shader_frame(&input(&scene, 5.5, 120.0), 6.0, 0).time, 0.0);
        // DATE はそれらしい年
        assert!(f.date[0] >= 2024.0 && (1.0..=12.0).contains(&f.date[1]));
    }
}
