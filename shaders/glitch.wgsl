// グリッチ：帯ごとの横ズレ＋色分離＋走査線ノイズ（時間で動く）
// パラメーター：density ズレる帯の多さ / shift 横ズレ幅 / scanline 走査線 / speed 切り替え速さ(回/秒)
fn hash(x: f32) -> f32 { return fract(sin(x * 127.1) * 43758.5453); }

fn effect(uv: vec2f) -> vec4f {
    let tick = floor(u.time * p_speed());
    let band = floor(uv.y * 24.0);
    let on = step(1.0 - p_density(), hash(band + tick * 13.0));
    let shift = (hash(band * 7.0 + tick) - 0.5) * 2.0 * p_shift() * on;
    var c = src(vec2f(uv.x + shift, uv.y));
    c.r = src(vec2f(uv.x + shift + 0.1 * p_shift() * on, uv.y)).r; // 色の分離
    let scan = 0.5 + 0.5 * sin(uv.y * u.size.y * 3.14159);
    let noise = hash(uv.y * u.size.y + tick) * 0.15;
    let rgb = c.rgb * (1.0 - 0.3 * p_scanline() * scan) + noise * p_scanline();
    return vec4f(clamp(rgb, vec3f(0.0), vec3f(1.0)), c.a);
}
