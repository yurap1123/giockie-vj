// モノクロ：白黒にする（原画との混ぜ具合は MIX で）
// 使えるもの：src(uv) 入力の色 / p_〜() パラメーター / u.time 秒 / u.size 出力の大きさ(px)
// パラメーター：contrast コントラスト
fn effect(uv: vec2f) -> vec4f {
    let c = src(uv);
    let gray = dot(c.rgb, vec3f(0.299, 0.587, 0.114));
    let g = clamp((gray - 0.5) * p_contrast() + 0.5, 0.0, 1.0);
    return vec4f(vec3f(g), c.a);
}
