// GPU 合成（Deck A / B → Main / A / B の3出力）
//
// 担当：映像・GPU チーム（今は空の関数だけ）
// 最初の目標：2枚の VideoFrame を crossfader（0.0〜1.0）で混ぜて1枚に出力する

#![allow(dead_code)]

use crate::types::{DeckSide, SceneData, VideoFrame};
use eframe::{egui, egui_wgpu};
use std::collections::HashMap;

// 毎フレームの3出力。UI はこの TextureId を egui::Image で表示するだけ
#[derive(Debug, Clone, Copy, Default)]
pub struct RenderOutputs {
    pub main: Option<egui::TextureId>,
    pub a_out: Option<egui::TextureId>,
    pub b_out: Option<egui::TextureId>,
}

pub struct VjRenderer {
    // TODO: wgpu の pipeline / texture をここに持つ
}

impl VjRenderer {
    // 起動時に1回だけ呼ぶ（cc.wgpu_render_state から）
    pub fn new(wgpu_state: &egui_wgpu::RenderState) -> Self {
        let _ = wgpu_state;
        Self {}
    }

    // 毎フレーム呼んで3つの出力を返す
    pub fn render_frame(
        &mut self,
        scene: &SceneData,
        frames: &HashMap<(DeckSide, usize), VideoFrame>,
        time_sec: f32,
    ) -> RenderOutputs {
        let _ = (scene, frames, time_sec);
        RenderOutputs::default()
    }
}
