// 集中線ぼかし：中心から放射状にボカしてズーム感を出す（8 点サンプル）
// パラメーター：strength 強さ / center_x, center_y 中心（0〜1）
fn effect(uv: vec2f) -> vec4f {
    let center = vec2f(p_center_x(), p_center_y());
    let dir = uv - center;
    var sum = vec4f(0.0);
    for (var i = 0; i < 8; i++) {
        let s = 1.0 - p_strength() * (f32(i) / 7.0); // 中心へ向かって縮めながら重ねる
        sum += src(center + dir * s);
    }
    return sum / 8.0;
}
