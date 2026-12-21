// 万華鏡：1 = そのまま、2 = 左右ミラー、3 以上 = 中心まわりに分割して折り返す
// パラメーター：segments 分割数 / rotation 回転(度)
const PI: f32 = 3.14159265;

fn effect(uv: vec2f) -> vec4f {
    let n = round(p_segments());
    if (n < 1.5) {
        return src(uv);
    }
    if (n < 2.5) {
        return src(vec2f(select(uv.x, 1.0 - uv.x, uv.x > 0.5), uv.y));
    }
    let aspect = u.size.x / u.size.y;
    var p = uv - 0.5;
    p.x *= aspect;
    let r = length(p);
    // ちょうど中心は atan2(0, 0) が GPU によって NaN になり黒い点が出るので、中心の色をそのまま返す
    if (r < 1e-6) {
        return src(vec2f(0.5));
    }
    var a = atan2(p.y, p.x) + radians(p_rotation());
    let seg = 2.0 * PI / n;
    a = abs(((a % seg) + seg) % seg - seg * 0.5); // 扇形の中で折り返す
    var q = vec2f(cos(a), sin(a)) * r;
    q.x /= aspect;
    return src(q + 0.5);
}
