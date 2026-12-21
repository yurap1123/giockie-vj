// 画面分割：画面を n × n に並べる
// パラメーター：divisions 分割数
fn effect(uv: vec2f) -> vec4f {
    let n = max(round(p_divisions()), 1.0);
    return src(fract(uv * n));
}
