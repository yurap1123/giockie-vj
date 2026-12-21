// モザイク：粗いドットにする
// パラメーター：cell マスの大きさ(px)
fn effect(uv: vec2f) -> vec4f {
    let cell = max(p_cell(), 1.0);
    if (cell <= 1.0) {
        return src(uv);
    }
    let grid = u.size / cell;
    let q = (floor(uv * grid) + 0.5) / grid; // マスの真ん中の色を使う
    return src(q);
}
