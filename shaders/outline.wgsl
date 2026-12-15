// 輪郭抽出：輪郭線を白く浮かせる。background 1.0 で黒背景＋白い線画
// パラメーター：width 線の太さ(px) / strength 線の強さ / background 背景の黒さ
fn luma(c: vec3f) -> f32 { return dot(c, vec3f(0.299, 0.587, 0.114)); }

fn effect(uv: vec2f) -> vec4f {
    let px = p_width() / u.size;
    let c = src(uv);
    let l = luma(src(uv - vec2f(px.x, 0.0)).rgb);
    let r = luma(src(uv + vec2f(px.x, 0.0)).rgb);
    let t = luma(src(uv - vec2f(0.0, px.y)).rgb);
    let b = luma(src(uv + vec2f(0.0, px.y)).rgb);
    let edge = clamp(length(vec2f(r - l, b - t)) * p_strength(), 0.0, 1.0);
    let base = c.rgb * (1.0 - p_background()); // 背景を黒に落とす
    return vec4f(clamp(base + vec3f(edge), vec3f(0.0), vec3f(1.0)), c.a);
}
