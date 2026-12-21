// 色ズレ：赤と青を逆向きにずらす
// パラメーター：amount ズレ幅（画面幅に対する割合） / angle 向き(度)
fn effect(uv: vec2f) -> vec4f {
    let a = radians(p_angle());
    let d = vec2f(cos(a), sin(a)) * p_amount();
    let r = src(uv + d).r;
    let g = src(uv).g;
    let b = src(uv - d).b;
    return vec4f(r, g, b, src(uv).a);
}
