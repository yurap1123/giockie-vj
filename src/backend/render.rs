// GPU 合成（Deck A / B → Main / A / B の3出力）
//
// 担当：映像・GPU チーム。部品は gpu.rs、ここはその組み立て。
//
// 1フレームの流れ（仕様たたき台「9.映像の合成ルール」）
//   ① 届いた動画フレームをトラックごとの GPU テクスチャに書き込む（届かなければ前の絵のまま）
//   ② Deck ごとに、透明の土台へ トラック8 → … → トラック1 の順で BlendPass で重ねる
//      （置き方 Transform2D・BlendMode・Opacity はトラック／ブロックの値。動画の無いトラックは飛ばす）
//      重ねる前に、トラックエフェクトを左のタブから順に動画の絵へかける（MIX 0 は飛ばす）
//   ③ A・B を黒の上に置いて A出力・B出力にする
//   ④ A と B を CrossfadePass で混ぜる → マスターエフェクト（オフ・MIX 0 のものは飛ばす）
//      → 黒の上にマスターOpacity で重ねる → Main
// 合成用のテクスチャはすべて出力解像度（AppSettings の output_width × output_height）。

use crate::backend::gpu::{BlendPass, CrossfadePass, EffectPass, GpuTexture};
use crate::backend::types::{
    AssetId, BlendMode, DeckSide, EffectKind, MasterEffect, SceneData, TRACKS_PER_DECK, Transform2D, VideoFrame,
    moved_index,
};
use eframe::egui_wgpu::wgpu;
use eframe::{egui, egui_wgpu};
use std::collections::HashMap;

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
}

// トラック1本分の動画テクスチャ
struct TrackTex {
    asset: AssetId, // どの素材の絵か（素材が替わったら古い絵は使わない）
    tex: GpuTexture,
    fx_work: Option<[GpuTexture; 2]>, // トラックエフェクト用（動画と同じ大きさ。初めてエフェクトをかけた時に作る）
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

    black: GpuTexture, // 1×1 の黒（最後に敷く土台）
    tracks: HashMap<(DeckSide, usize), TrackTex>,
    decks: [DeckTargets; 2], // [A, B]
    master_work: [GpuTexture; 2],
    main: GpuTexture,
    main_id: egui::TextureId,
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
            black,
            tracks: HashMap::new(),
            decks,
            master_work: [
                GpuTexture::new(device, width, height, "master_work0"),
                GpuTexture::new(device, width, height, "master_work1"),
            ],
            main,
            main_id,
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
        // 素材が替わった・止まったトラックの古い絵は捨てる
        self.tracks.retain(|&(side, t), tt| playing_asset(side, t) == Some(tt.asset));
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
                .or_insert_with(|| TrackTex { asset, tex: GpuTexture::new(&device, w, h, &label), fx_work: None });
            tt.asset = asset;
            tt.tex.ensure_size(&device, w, h, &label);
            tt.tex.upload_rgba(&queue, &frame.rgba);
        }

        self.blend.begin_frame();
        self.crossfade.begin_frame();
        for fx in self.effects.values_mut() {
            fx.begin_frame();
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

        queue.submit([enc.finish()]);

        RenderOutputs { main: Some(self.main_id), a_out: Some(self.decks[0].out_id), b_out: Some(self.decks[1].out_id) }
    }
}
