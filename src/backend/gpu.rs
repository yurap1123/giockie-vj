// GPU の部品（担当：映像・GPU チーム）
//
//   GpuTexture  … GPU 上の絵1枚（入力・出力・途中結果すべてこれ）
//   BlendPass     … 入力2 → 出力1（下の絵 ＋ 上の絵（動画）を、置き方・BlendMode・Opacity で重ねる）
//   CrossfadePass … 入力2 → 出力1（A と B を線形に混ぜる）
//   EffectPass    … 入力1 → 出力1（エフェクト1つ。WGSL の effect() 関数を差し替えて使う）
//
// どれも中身は ShaderPass（入力 N 枚 → 出力 1 枚の全画面シェーダー）の薄い包み。
// 合成の流れ（render.rs）：
//   透明 ←(BlendPass)← トラック8 ← … ← トラック1 = Deck の絵（動画の無いトラックは飛ばす）
//   Deck A →(CrossfadePass)← Deck B → (EffectPass × n) → 黒の上にマスターOpacity で重ねる → Main
//
// 同じパスを1フレームで何回呼んでもよい（パラメータは呼ぶたびに別の場所に書く）。
// フレームの最初に begin_frame() を呼ぶこと。

#![allow(dead_code)]

use crate::backend::types::{BlendMode, EffectKind, EffectParamDef, MAX_EFFECT_PARAMS, Transform2D};
use eframe::egui_wgpu::wgpu;

// 合成に使う絵の形式（ffmpeg から来る RGBA 8bit をそのまま入れる）
pub const TEX_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

// ============================================================
// GpuTexture：GPU 上の絵1枚
// ============================================================

pub struct GpuTexture {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub width: u32,
    pub height: u32,
}

impl GpuTexture {
    pub fn new(device: &wgpu::Device, width: u32, height: u32, label: &str) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: width.max(1), height: height.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TEX_FORMAT,
            // 読む（シェーダー入力）・書く（出力先）・CPU から上書き・読み戻し の全部に使う
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self { texture, view, width: width.max(1), height: height.max(1) }
    }

    // CPU の RGBA（width × height × 4 バイト）を丸ごと書き込む（動画フレームのアップロード用）
    pub fn upload_rgba(&self, queue: &wgpu::Queue, rgba: &[u8]) {
        debug_assert_eq!(rgba.len(), (self.width * self.height * 4) as usize, "サイズが合っていない");
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(self.width * 4),
                rows_per_image: Some(self.height),
            },
            wgpu::Extent3d { width: self.width, height: self.height, depth_or_array_layers: 1 },
        );
    }

    // 1色で塗りつぶす（何も重ねないときの土台の黒など）
    pub fn clear(&self, encoder: &mut wgpu::CommandEncoder, color: wgpu::Color) {
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(color), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
    }

    // 大きさが違えば作り直す（動画ごとに解像度が違うため）。作り直したら true
    pub fn ensure_size(&mut self, device: &wgpu::Device, width: u32, height: u32, label: &str) -> bool {
        if self.width == width.max(1) && self.height == height.max(1) {
            return false;
        }
        *self = Self::new(device, width, height, label);
        true
    }
}

// ============================================================
// UniformRing：パラメータ置き場
//   1フレームに同じパスを何回も呼ぶので、呼ぶたびに別のスロットへ書く
// ============================================================

const UNIFORM_SLOT: u64 = 256; // GPU の決まりで 256 バイト区切り
const UNIFORM_SLOTS: u64 = 256; // 1フレームに1つのパスを呼べる回数の上限

struct UniformRing {
    buffer: wgpu::Buffer,
    cursor: u64,
}

impl UniformRing {
    fn new(device: &wgpu::Device, label: &str) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: UNIFORM_SLOT * UNIFORM_SLOTS,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { buffer, cursor: 0 }
    }

    // パラメータを書いて、その場所（ダイナミックオフセット）を返す
    fn push(&mut self, queue: &wgpu::Queue, bytes: &[u8]) -> u32 {
        assert!(bytes.len() as u64 <= UNIFORM_SLOT, "パラメータが 256 バイトを超えています");
        if self.cursor >= UNIFORM_SLOTS {
            // 上限を超えたら先頭から使い回す（同じフレーム内の前の呼び出しのパラメータが上書きされる）
            debug_assert!(false, "1フレームでのパス呼び出しが {UNIFORM_SLOTS} 回を超えました");
            self.cursor = 0;
        }
        let offset = self.cursor * UNIFORM_SLOT;
        queue.write_buffer(&self.buffer, offset, bytes);
        self.cursor += 1;
        offset as u32
    }
}

// ============================================================
// ShaderPass：入力 N 枚 → 出力 1 枚 の全画面シェーダー（BlendPass / EffectPass の中身）
// ============================================================

// 全パス共通の頂点シェーダー（画面いっぱいの三角形1枚。uv は左上が (0,0)）
const VERTEX_WGSL: &str = r#"
struct VsOut {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u)); // (0,0) (2,0) (0,2)
    var o: VsOut;
    o.pos = vec4f(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2f(p.x, 1.0 - p.y);
    return o;
}
"#;

struct ShaderPass {
    label: String,
    n_inputs: u32,
    pipeline: wgpu::RenderPipeline,
    bind_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniforms: UniformRing,
}

impl ShaderPass {
    // fragment_wgsl には `struct Params { … }` と `@fragment fn fs_main(v: VsOut) -> @location(0) vec4f` を書く。
    // 入力は in0, in1, … / サンプラーは samp / パラメータは u として使える。
    fn new(device: &wgpu::Device, label: &str, fragment_wgsl: &str, n_inputs: u32) -> Self {
        // バインディング：0..n = 入力の絵、n = サンプラー、n+1 = パラメータ
        let mut bindings = String::new();
        for i in 0..n_inputs {
            bindings += &format!("@group(0) @binding({i}) var in{i}: texture_2d<f32>;\n");
        }
        bindings += &format!("@group(0) @binding({}) var samp: sampler;\n", n_inputs);
        bindings += &format!("@group(0) @binding({}) var<uniform> u: Params;\n", n_inputs + 1);
        let source = format!("{VERTEX_WGSL}\n{bindings}\n{fragment_wgsl}");

        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });

        let mut entries: Vec<wgpu::BindGroupLayoutEntry> = (0..n_inputs)
            .map(|i| wgpu::BindGroupLayoutEntry {
                binding: i,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            })
            .collect();
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: n_inputs,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        });
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: n_inputs + 1,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: None,
            },
            count: None,
        });
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
            entries: &entries,
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(label),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: TEX_FORMAT,
                    blend: None, // 重ね方はシェーダーの中で計算するので GPU のブレンドは使わない
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        // 拡大縮小は滑らかに、画面の外は端の色を伸ばす
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some(label),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        Self {
            label: label.to_owned(),
            n_inputs,
            pipeline,
            bind_layout,
            sampler,
            uniforms: UniformRing::new(device, label),
        }
    }

    fn begin_frame(&mut self) {
        self.uniforms.cursor = 0;
    }

    // inputs を読んで out に描く（out の中身は丸ごと上書き）
    fn run(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        inputs: &[&GpuTexture],
        out: &GpuTexture,
        params: &[u8],
    ) {
        assert_eq!(inputs.len() as u32, self.n_inputs, "{}: 入力の枚数が違います", self.label);
        let offset = self.uniforms.push(queue, params);

        let mut entries: Vec<wgpu::BindGroupEntry> = inputs
            .iter()
            .enumerate()
            .map(|(i, t)| wgpu::BindGroupEntry { binding: i as u32, resource: wgpu::BindingResource::TextureView(&t.view) })
            .collect();
        entries.push(wgpu::BindGroupEntry { binding: self.n_inputs, resource: wgpu::BindingResource::Sampler(&self.sampler) });
        entries.push(wgpu::BindGroupEntry {
            binding: self.n_inputs + 1,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &self.uniforms.buffer,
                offset: 0,
                size: wgpu::BufferSize::new(UNIFORM_SLOT),
            }),
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(&self.label),
            layout: &self.bind_layout,
            entries: &entries,
        });

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(&self.label),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &out.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bind_group, &[offset]);
        pass.draw(0..3, 0..1);
    }
}

// パラメータ（u32 の並び）をバイト列にする
fn words_to_bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

// ============================================================
// BlendPass：入力2（下・上）→ 出力1
//   下の絵 = 出力と同じ大きさ（Deck の途中結果など）
//   上の絵 = どんな大きさでもよい（動画1枚）。Transform2D どおりに置いてから重ねる
//     拡大率 1.0 = 比率そのままで出力に収まる大きさ（はみ出さない。動画の外は透明）
//     位置 -1.0〜1.0（1.0 で中心が右端／上端まで動く）、回転は時計回りの度
//   色はアルファ付き（乗算済みでない）。下が透明な所では、ブレンドモードに関係なく上の絵がそのまま出る
//   （W3C の合成式：下が無い所で Multiply などが黒くならない）
// ============================================================

const BLEND_WGSL: &str = r#"
struct Params {
    mode: u32,        // BlendMode（blend_mode_index と同じ番号）
    opacity: f32,     // 上の絵の不透明度 0.0〜1.0
    out_size: vec2f,  // 出力の大きさ（px）
    pos: vec2f,       // 位置 -1.0〜1.0
    scale: f32,       // 拡大率
    rotation: f32,    // 回転（度）
    flip: vec2f,      // 左右・上下反転（0 / 1）
    _pad: vec2f,
};

// 上の絵を出力の上に置いたときの色（動画の外は透明）
fn place(uv: vec2f) -> vec4f {
    let src_size = vec2f(textureDimensions(in1));
    let fit = min(u.out_size.x / src_size.x, u.out_size.y / src_size.y);
    let disp = src_size * fit * max(u.scale, 1e-6);
    // 出力の中心からの位置（px）。位置オフセットを引く（Y は上が +）
    var q = (uv - 0.5) * u.out_size - vec2f(u.pos.x, -u.pos.y) * 0.5 * u.out_size;
    // 画面は Y が下向きなので、逆回転で読むと時計回りに見える
    let a = -radians(u.rotation);
    q = vec2f(q.x * cos(a) - q.y * sin(a), q.x * sin(a) + q.y * cos(a));
    var t = q / disp + 0.5;
    if (u.flip.x > 0.5) { t.x = 1.0 - t.x; }
    if (u.flip.y > 0.5) { t.y = 1.0 - t.y; }
    let c = textureSampleLevel(in1, samp, t, 0.0);
    if (u.scale <= 0.0 || any(t < vec2f(0.0)) || any(t > vec2f(1.0))) { return vec4f(0.0); }
    return c;
}

fn lum(c: vec3f) -> f32 { return dot(c, vec3f(0.3, 0.59, 0.11)); }

fn clip_color(c: vec3f) -> vec3f {
    let l = lum(c);
    let n = min(min(c.r, c.g), c.b);
    let x = max(max(c.r, c.g), c.b);
    var r = c;
    if (n < 0.0) { r = l + (r - l) * l / (l - n); }
    if (x > 1.0) { r = l + (r - l) * (1.0 - l) / (x - l); }
    return r;
}

// b = 下の色、t = 上の色
fn blend(b: vec3f, t: vec3f, mode: u32) -> vec3f {
    switch mode {
        case 1u: { return min(b + t, vec3f(1.0)); }                                 // Add
        case 2u: { return 1.0 - (1.0 - b) * (1.0 - t); }                            // Screen
        case 3u: { return b * t; }                                                  // Multiply
        case 4u: { return max(b, t); }                                              // Lighten
        case 5u: { return select(1.0 - 2.0 * (1.0 - b) * (1.0 - t), 2.0 * b * t, b < vec3f(0.5)); } // Overlay
        case 6u: { return abs(b - t); }                                             // Difference
        case 7u: { return clip_color(t + (lum(b) - lum(t))); }                      // Color（上の色味＋下の明るさ）
        default: { return t; }                                                      // Normal
    }
}

@fragment
fn fs_main(v: VsOut) -> @location(0) vec4f {
    let b = textureSampleLevel(in0, samp, v.uv, 0.0);
    let t = place(v.uv);
    let sa = clamp(t.a * u.opacity, 0.0, 1.0); // 上の濃さ
    let ba = b.a;                                // 下の濃さ
    // 下がある所だけブレンドモードを効かせる（下が透明なら上の色そのまま）
    let mixed = mix(t.rgb, blend(b.rgb, t.rgb, u.mode), ba);
    let oa = sa + ba * (1.0 - sa);
    if (oa <= 0.0) { return vec4f(0.0); }
    return vec4f((sa * mixed + ba * (1.0 - sa) * b.rgb) / oa, oa);
}
"#;

// シェーダーに渡す BlendMode の番号
pub fn blend_mode_index(m: BlendMode) -> u32 {
    match m {
        BlendMode::Normal => 0,
        BlendMode::Add => 1,
        BlendMode::Screen => 2,
        BlendMode::Multiply => 3,
        BlendMode::Lighten => 4,
        BlendMode::Overlay => 5,
        BlendMode::Difference => 6,
        BlendMode::Color => 7,
    }
}

pub struct BlendPass {
    pass: ShaderPass,
}

impl BlendPass {
    pub fn new(device: &wgpu::Device) -> Self {
        Self { pass: ShaderPass::new(device, "blend_pass", BLEND_WGSL, 2) }
    }

    pub fn begin_frame(&mut self) {
        self.pass.begin_frame();
    }

    // bottom の上に top を tf の位置に置き、mode / opacity で重ねて out に描く
    // （out は bottom・top と別の絵にすること。そのまま重ねるなら tf = Transform2D::default()）
    #[allow(clippy::too_many_arguments)]
    pub fn run(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        bottom: &GpuTexture,
        top: &GpuTexture,
        out: &GpuTexture,
        mode: BlendMode,
        opacity: f32,
        tf: &Transform2D,
    ) {
        let b = |v: bool| if v { 1.0f32 } else { 0.0 };
        let words = [
            blend_mode_index(mode),
            opacity.to_bits(),
            (out.width as f32).to_bits(),
            (out.height as f32).to_bits(),
            tf.pos_x.to_bits(),
            tf.pos_y.to_bits(),
            tf.scale.to_bits(),
            tf.rotation.to_bits(),
            b(tf.flip_h).to_bits(),
            b(tf.flip_v).to_bits(),
            0,
            0,
        ];
        self.pass.run(device, queue, encoder, &[bottom, top], out, &words_to_bytes(&words));
    }
}

// ============================================================
// CrossfadePass：入力2（A・B）→ 出力1
//   A×(1−x) ＋ B×x の線形の混ぜ方（真ん中で両方 50%）。A・B は出力と同じ大きさ
// ============================================================

const CROSSFADE_WGSL: &str = r#"
struct Params {
    x: f32, // 0.0 = A だけ、1.0 = B だけ
    _p0: f32,
    _p1: f32,
    _p2: f32,
};

@fragment
fn fs_main(v: VsOut) -> @location(0) vec4f {
    let a = textureSampleLevel(in0, samp, v.uv, 0.0);
    let b = textureSampleLevel(in1, samp, v.uv, 0.0);
    // 透明な所の色が混ざらないよう、濃さを掛けてから混ぜる
    let oa = mix(a.a, b.a, u.x);
    if (oa <= 0.0) { return vec4f(0.0); }
    return vec4f(mix(a.rgb * a.a, b.rgb * b.a, u.x) / oa, oa);
}
"#;

pub struct CrossfadePass {
    pass: ShaderPass,
}

impl CrossfadePass {
    pub fn new(device: &wgpu::Device) -> Self {
        Self { pass: ShaderPass::new(device, "crossfade_pass", CROSSFADE_WGSL, 2) }
    }

    pub fn begin_frame(&mut self) {
        self.pass.begin_frame();
    }

    // x = 0.0 で a だけ、1.0 で b だけ
    pub fn run(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        a: &GpuTexture,
        b: &GpuTexture,
        out: &GpuTexture,
        x: f32,
    ) {
        let words = [x.clamp(0.0, 1.0).to_bits(), 0, 0, 0];
        self.pass.run(device, queue, encoder, &[a, b], out, &words_to_bytes(&words));
    }
}

// ============================================================
// EffectPass：入力1 → 出力1
// ============================================================

// エフェクトの WGSL に自動で付く部分。エフェクト側は effect(uv) を書くだけでよい
//   src(uv)     … 入力の絵の色
//   p_<id>()    … パラメーター（EffectDef.params の id。値は min〜max の実際の値）
//   u.time      … 秒
//   u.size      … 出力の大きさ（px）
// MIX（原画とエフェクト後の混ぜ具合）はここで共通にやるので、effect() は MIX 100% の絵を返せばよい
const EFFECT_WRAPPER_WGSL: &str = r#"
struct Params {
    mix_amount: f32,
    time: f32,
    size: vec2f,
    p: array<vec4f, 2>, // パラメーター最大 8 個
};

fn src(uv: vec2f) -> vec4f { return textureSampleLevel(in0, samp, uv, 0.0); }

@fragment
fn fs_main(v: VsOut) -> @location(0) vec4f {
    if (u.mix_amount <= 0.0) {
        return src(v.uv); // MIX 0 は原画そのまま（effect を呼ばない）
    }
    return mix(src(v.uv), effect(v.uv), u.mix_amount);
}
"#;

// パラメーターを名前で読む関数を作る（例：fn p_contrast() -> f32 { return u.p[0][0]; }）
fn param_accessors(params: &[EffectParamDef]) -> String {
    params
        .iter()
        .enumerate()
        .map(|(i, p)| format!("fn p_{}() -> f32 {{ return u.p[{}][{}]; }}\n", p.id, i / 4, i % 4))
        .collect()
}

// 何もしないエフェクト（動作確認用）
pub const PASSTHROUGH_EFFECT_WGSL: &str = r#"
fn effect(uv: vec2f) -> vec4f {
    return src(uv);
}
"#;

pub struct EffectPass {
    pass: ShaderPass,
    n_params: usize,
}

impl EffectPass {
    // effect_wgsl には `fn effect(uv: vec2f) -> vec4f { … }` を書く
    pub fn new_raw(device: &wgpu::Device, label: &str, effect_wgsl: &str, params: &[EffectParamDef]) -> Self {
        assert!(params.len() <= MAX_EFFECT_PARAMS, "{label}: パラメーターは {MAX_EFFECT_PARAMS} 個まで");
        let source = format!("{EFFECT_WRAPPER_WGSL}\n{}\n{effect_wgsl}", param_accessors(params));
        Self { pass: ShaderPass::new(device, label, &source, 1), n_params: params.len() }
    }

    // エフェクト本体（EFFECT_DEFS）から作る。マスターでもトラックでも同じパスを使う
    pub fn for_effect(device: &wgpu::Device, kind: EffectKind) -> Self {
        let def = kind.def();
        Self::new_raw(device, def.name, def.wgsl, def.params)
    }

    pub fn passthrough(device: &wgpu::Device) -> Self {
        Self::new_raw(device, "passthrough", PASSTHROUGH_EFFECT_WGSL, &[])
    }

    pub fn begin_frame(&mut self) {
        self.pass.begin_frame();
    }

    // input にエフェクトをかけて out に描く（out は input と別の絵にすること）
    //   mix    … 0.0 = 原画、1.0 = エフェクト 100%
    //   params … min〜max の実際の値（EffectDef.params と同じ順・同じ個数）
    //   マスターエフェクトなら MasterEffect::resolve()、トラックエフェクトなら TrackEffect::resolve() で作れる
    #[allow(clippy::too_many_arguments)]
    pub fn run(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        input: &GpuTexture,
        out: &GpuTexture,
        mix: f32,
        params: &[f32],
        time_sec: f32,
    ) {
        debug_assert_eq!(params.len(), self.n_params, "パラメーターの個数が違います");
        let mut words = [0u32; 12]; // mix, time, size.x, size.y, p[0..8]
        words[0] = mix.clamp(0.0, 1.0).to_bits();
        words[1] = time_sec.to_bits();
        words[2] = (out.width as f32).to_bits();
        words[3] = (out.height as f32).to_bits();
        for (i, v) in params.iter().take(MAX_EFFECT_PARAMS).enumerate() {
            words[4 + i] = v.to_bits();
        }
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.pass.run(device, queue, encoder, &[input], out, &bytes);
    }
}

// ============================================================
// テスト：GPU で実際に描いて読み戻す（cargo test）
// ============================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()
    }

    fn solid(device: &wgpu::Device, queue: &wgpu::Queue, rgba: [u8; 4]) -> GpuTexture {
        let t = GpuTexture::new(device, 4, 4, "solid");
        t.upload_rgba(queue, &rgba.repeat(16));
        t
    }

    // 左上 1 ピクセルの色を読み戻す
    fn read_pixel(device: &wgpu::Device, queue: &wgpu::Queue, tex: &GpuTexture) -> [u8; 4] {
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 256 * tex.height as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &tex.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(256), rows_per_image: Some(tex.height) },
            },
            wgpu::Extent3d { width: tex.width, height: tex.height, depth_or_array_layers: 1 },
        );
        queue.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let data = buf.slice(..).get_mapped_range().expect("読み戻し失敗");
        [data[0], data[1], data[2], data[3]]
    }

    // 全ピクセルを読み戻す（RGBA が width × height 個）
    fn read_all(device: &wgpu::Device, queue: &wgpu::Queue, tex: &GpuTexture) -> Vec<u8> {
        let row = 256u32; // 1行 256 バイト区切り（幅 64px まで）
        assert!(tex.width * 4 <= row);
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (row * tex.height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &tex.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(tex.height) },
            },
            wgpu::Extent3d { width: tex.width, height: tex.height, depth_or_array_layers: 1 },
        );
        queue.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let data = buf.slice(..).get_mapped_range().expect("読み戻し失敗");
        (0..tex.height)
            .flat_map(|y| data[(y * row) as usize..(y * row + tex.width * 4) as usize].to_vec())
            .collect()
    }

    // 16×16 の模様（色のグラデーション＋市松）
    fn pattern() -> (u32, u32, Vec<u8>) {
        let (w, h) = (16u32, 16u32);
        let mut img = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let checker = if (x / 4 + y / 4) % 2 == 0 { 255 } else { 40 };
                img.extend_from_slice(&[(x * 16) as u8, (y * 16) as u8, checker, 255]);
            }
        }
        (w, h, img)
    }

    fn max_diff(a: &[u8], b: &[u8]) -> i16 {
        a.iter().zip(b.iter()).map(|(x, y)| (*x as i16 - *y as i16).abs()).max().unwrap()
    }

    // 組み込みプリセットをマスターエフェクトにしたもの8種：ノブ 0 なら原画のまま、ノブ 255 なら絵が変わる
    #[test]
    fn master_effects() {
        use crate::backend::types::{EffectPreset, MasterEffect};
        let Some((device, queue)) = gpu() else {
            eprintln!("GPU が無いのでスキップ");
            return;
        };
        let (w, h, img) = pattern();
        let input = GpuTexture::new(&device, w, h, "input");
        input.upload_rgba(&queue, &img);
        let out = GpuTexture::new(&device, w, h, "out");

        for preset in EffectPreset::builtins() {
            let mut master = MasterEffect::from_preset(&preset);
            let mut fx = EffectPass::for_effect(&device, master.effect);
            for (knob, should_change) in [(0u8, false), (255u8, true)] {
                master.knob = knob;
                let (mix, params) = master.resolve();
                fx.begin_frame();
                let mut enc = device.create_command_encoder(&Default::default());
                fx.run(&device, &queue, &mut enc, &input, &out, mix, &params, 1.0);
                queue.submit([enc.finish()]);
                let d = max_diff(&read_all(&device, &queue, &out), &img);
                if should_change {
                    assert!(d > 8, "{}: ノブ最大でも絵が変わらない", preset.name);
                } else {
                    assert!(d <= 2, "{}: ノブ 0 で原画と違う（差 {d}）", preset.name);
                }
            }
        }
    }

    // エフェクト本体：全部コンパイルできて、初期値・MIX 100% で絵が変わる（トラックエフェクトの使い方）
    #[test]
    fn effects_with_params() {
        use crate::backend::types::{EFFECT_DEFS, TrackEffect};
        let Some((device, queue)) = gpu() else {
            eprintln!("GPU が無いのでスキップ");
            return;
        };
        let (w, h, img) = pattern();
        let input = GpuTexture::new(&device, w, h, "input");
        input.upload_rgba(&queue, &img);
        let out = GpuTexture::new(&device, w, h, "out");

        for def in EFFECT_DEFS {
            let mut fx = EffectPass::for_effect(&device, def.kind);
            let mut te = TrackEffect::new(def.kind);
            for (mix, should_change) in [(255u8, true), (0u8, false)] {
                te.mix = mix;
                let (mix, params) = te.resolve();
                fx.begin_frame();
                let mut enc = device.create_command_encoder(&Default::default());
                fx.run(&device, &queue, &mut enc, &input, &out, mix, &params, 1.0);
                queue.submit([enc.finish()]);
                let d = max_diff(&read_all(&device, &queue, &out), &img);
                if should_change {
                    assert!(d > 8, "{}: 初期値・MIX 100% で絵が変わらない", def.name);
                } else {
                    assert!(d <= 2, "{}: MIX 0 で原画と違う（差 {d}）", def.name);
                }
            }
        }
    }

    fn close(a: [u8; 4], b: [u8; 4]) -> bool {
        a.iter().zip(b.iter()).all(|(x, y)| (*x as i16 - *y as i16).abs() <= 2)
    }

    #[test]
    fn blend_and_effect_passes() {
        let Some((device, queue)) = gpu() else {
            eprintln!("GPU が無いのでスキップ");
            return;
        };
        let bottom = solid(&device, &queue, [51, 102, 153, 255]); // 0.2 0.4 0.6
        let top = solid(&device, &queue, [102, 102, 102, 255]); // 0.4 0.4 0.4
        let out = GpuTexture::new(&device, 4, 4, "out");
        let out2 = GpuTexture::new(&device, 4, 4, "out2");

        let mut blend = BlendPass::new(&device);
        let mut effect = EffectPass::passthrough(&device);
        let tf = Transform2D::default();

        // (モード, Opacity, 期待する色)
        let cases = [
            (BlendMode::Normal, 1.0, [102, 102, 102, 255]),
            (BlendMode::Normal, 0.5, [77, 102, 128, 255]),
            (BlendMode::Add, 1.0, [153, 204, 255, 255]),
            (BlendMode::Multiply, 1.0, [20, 41, 61, 255]),
            (BlendMode::Lighten, 1.0, [102, 102, 153, 255]),
            (BlendMode::Difference, 1.0, [51, 0, 51, 255]),
        ];
        for (mode, opacity, want) in cases {
            blend.begin_frame();
            let mut enc = device.create_command_encoder(&Default::default());
            blend.run(&device, &queue, &mut enc, &bottom, &top, &out, mode, opacity, &tf);
            queue.submit([enc.finish()]);
            let got = read_pixel(&device, &queue, &out);
            assert!(close(got, want), "{mode:?} opacity {opacity}: {got:?} != {want:?}");
        }

        // 1フレームで2回呼んでもパラメータが混ざらない（Add → Normal 50% を続けて）
        blend.begin_frame();
        let mut enc = device.create_command_encoder(&Default::default());
        blend.run(&device, &queue, &mut enc, &bottom, &top, &out, BlendMode::Add, 1.0, &tf);
        blend.run(&device, &queue, &mut enc, &bottom, &out, &out2, BlendMode::Normal, 0.5, &tf);
        queue.submit([enc.finish()]);
        let got = read_pixel(&device, &queue, &out2);
        assert!(close(got, [102, 153, 204, 255]), "2回呼び: {got:?}");

        // EffectPass（素通し）：入力がそのまま出る
        effect.begin_frame();
        let mut enc = device.create_command_encoder(&Default::default());
        effect.run(&device, &queue, &mut enc, &bottom, &out, 1.0, &[], 1.0);
        queue.submit([enc.finish()]);
        let got = read_pixel(&device, &queue, &out);
        assert!(close(got, [51, 102, 153, 255]), "passthrough: {got:?}");
    }

    // 下が透明なら、Multiply などでも上の絵がそのまま出る（黒くならない）
    #[test]
    fn blend_on_transparent() {
        let Some((device, queue)) = gpu() else {
            eprintln!("GPU が無いのでスキップ");
            return;
        };
        let empty = solid(&device, &queue, [0, 0, 0, 0]);
        let top = solid(&device, &queue, [200, 100, 50, 255]);
        let out = GpuTexture::new(&device, 4, 4, "out");
        let mut blend = BlendPass::new(&device);
        for mode in [BlendMode::Normal, BlendMode::Multiply, BlendMode::Overlay, BlendMode::Color, BlendMode::Difference] {
            blend.begin_frame();
            let mut enc = device.create_command_encoder(&Default::default());
            blend.run(&device, &queue, &mut enc, &empty, &top, &out, mode, 1.0, &Transform2D::default());
            queue.submit([enc.finish()]);
            let got = read_pixel(&device, &queue, &out);
            assert!(close(got, [200, 100, 50, 255]), "{mode:?}: {got:?}");
        }
        // Opacity 50% なら色はそのまま、濃さが半分
        blend.begin_frame();
        let mut enc = device.create_command_encoder(&Default::default());
        blend.run(&device, &queue, &mut enc, &empty, &top, &out, BlendMode::Multiply, 0.5, &Transform2D::default());
        queue.submit([enc.finish()]);
        let got = read_pixel(&device, &queue, &out);
        assert!(close(got, [200, 100, 50, 128]), "opacity 0.5: {got:?}");
    }

    // 上の絵の置き方：比率そのまま収める・拡大率・反転
    #[test]
    fn blend_placement() {
        let Some((device, queue)) = gpu() else {
            eprintln!("GPU が無いのでスキップ");
            return;
        };
        let empty = solid(&device, &queue, [0, 0, 0, 0]);
        // 横長 4×2：左半分が赤、右半分が青
        let top = GpuTexture::new(&device, 4, 2, "top");
        let red = [255u8, 0, 0, 255];
        let blue = [0u8, 0, 255, 255];
        let row: Vec<u8> = [red, red, blue, blue].concat();
        top.upload_rgba(&queue, &row.repeat(2));
        let out = GpuTexture::new(&device, 8, 8, "out");
        let mut blend = BlendPass::new(&device);
        let px = |img: &[u8], x: usize, y: usize| -> [u8; 4] {
            let i = (y * 8 + x) * 4;
            [img[i], img[i + 1], img[i + 2], img[i + 3]]
        };
        let mut draw = |tf: Transform2D| {
            blend.begin_frame();
            let mut enc = device.create_command_encoder(&Default::default());
            blend.run(&device, &queue, &mut enc, &empty, &top, &out, BlendMode::Normal, 1.0, &tf);
            queue.submit([enc.finish()]);
            read_all(&device, &queue, &out)
        };

        // 拡大率 1.0：横いっぱい（8×4）で上下に透明の余白
        let img = draw(Transform2D::default());
        assert_eq!(px(&img, 1, 0)[3], 0, "上の余白が透明でない");
        assert_eq!(px(&img, 1, 7)[3], 0, "下の余白が透明でない");
        assert!(close(px(&img, 1, 4), red), "左が赤でない: {:?}", px(&img, 1, 4));
        assert!(close(px(&img, 6, 4), blue), "右が青でない: {:?}", px(&img, 6, 4));

        // 拡大率 0.5：真ん中に 4×2。左端は透明
        let img = draw(Transform2D { scale: 0.5, ..Default::default() });
        assert_eq!(px(&img, 0, 4)[3], 0, "拡大率 0.5 で左端が透明でない");
        assert!(close(px(&img, 3, 4), red), "拡大率 0.5 の左側: {:?}", px(&img, 3, 4));

        // 左右反転：左が青になる
        let img = draw(Transform2D { flip_h: true, ..Default::default() });
        assert!(close(px(&img, 1, 4), blue), "左右反転: {:?}", px(&img, 1, 4));
    }

    // クロスフェード：真ん中で両方 50%。片方が空なら、もう片方が濃さ半分
    #[test]
    fn crossfade() {
        let Some((device, queue)) = gpu() else {
            eprintln!("GPU が無いのでスキップ");
            return;
        };
        let a = solid(&device, &queue, [200, 0, 0, 255]);
        let b = solid(&device, &queue, [0, 0, 100, 255]);
        let empty = solid(&device, &queue, [0, 0, 0, 0]);
        let out = GpuTexture::new(&device, 4, 4, "out");
        let mut xf = CrossfadePass::new(&device);
        let cases: [(&GpuTexture, &GpuTexture, f32, [u8; 4]); 4] = [
            (&a, &b, 0.0, [200, 0, 0, 255]),
            (&a, &b, 1.0, [0, 0, 100, 255]),
            (&a, &b, 0.5, [100, 0, 50, 255]),
            (&a, &empty, 0.5, [200, 0, 0, 128]),
        ];
        for (ta, tb, x, want) in cases {
            xf.begin_frame();
            let mut enc = device.create_command_encoder(&Default::default());
            xf.run(&device, &queue, &mut enc, ta, tb, &out, x);
            queue.submit([enc.finish()]);
            let got = read_pixel(&device, &queue, &out);
            assert!(close(got, want), "x={x}: {got:?} != {want:?}");
        }
    }
}
