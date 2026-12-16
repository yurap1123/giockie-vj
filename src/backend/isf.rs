// ISF / Shadertoy の GLSL シェーダーを読んで、wgpu で描ける形（naga の Module）にする
//
// 担当：映像・GPU チーム。描くのは gpu.rs の GeneratorPass（0入力 → 1出力）。
//
// 読める形式
//   ISF       … 先頭に /*{ JSON }*/ があるもの（.fs）。TIME / RENDERSIZE / isf_FragNormCoord / INPUTS など
//   Shadertoy … mainImage(out vec4 fragColor, in vec2 fragCoord) を書いたもの。iTime / iResolution など
//   どちらも GLSL（OpenGL 向け）なので、前後にコードを足して Vulkan 向けの GLSL 450 にしてから naga で読む
//
// 変換でやっていること（to_glsl450）
//   ・uniform（TIME・INPUTS など）を1つの uniform ブロックにまとめる（並びは std140。uniform_layout と同じ）
//   ・gl_FragColor → 出力変数、gl_FragCoord → 上下を反転した座標（OpenGL は左下が原点、wgpu は左上）
//   ・texture2D / IMG_NORM_PIXEL などを texture() に置き換え
//   ・グローバル変数の初期化（vec3 iResolution = vec3(RENDERSIZE, 1.0); など。GLSL 450 では書けない）を
//     main の最初で代入する形に移す
//
// 足してある値（どのシェーダーからも使える）
//   TIME      … 秒。ただし BPM で伸び縮みする（BPM120 で実時間と同じ速さ。render.rs が決める）
//   BEAT      … ブロックが始まってからの拍数（拍の頭からそろえる）
//   BAR_PHASE … 小節の中の位置 0.0〜1.0
//   BPM       … 今の BPM
//
// 対応していないもの：マルチパス（PASSES が2つ以上）・PERSISTENT・IMPORTED・audio 入力
// 映像入力（TYPE image / Shadertoy の iChannel）は今は黒い絵をつなぐ（0入力の枠組みのため）

use serde_json::Value;

// 読む拡張子（小文字）。.txt は ISF のヘッダーがある時だけ
pub const SHADER_EXTS: &[&str] = &["fs", "frag", "glsl", "txt"];

// uniform ブロックの最大の大きさ（バイト）。gpu.rs の GeneratorPass がこの大きさで場所を取る
pub const UNIFORM_BYTES: usize = 1024;

// 足してある値の大きさ（TIME 〜 isf_mouse まで）
const BUILTIN_BYTES: usize = 64;

// 映像入力の最大数（Shadertoy は iChannel0〜3 の4つ）
pub const MAX_IMAGE_INPUTS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShaderFormat {
    Isf,
    Shadertoy,
}

// ISF の INPUTS の種類
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    Float,
    Long,  // 整数（選択肢）
    Bool,
    Event, // 押した瞬間だけ true（今は常に false）
    Color, // vec4
    Point2D,
    Image, // 映像入力（今は黒）
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShaderInput {
    pub name: String,
    pub kind: InputKind,
    pub default: [f32; 4],
    pub min: f32,
    pub max: f32,
    pub offset: Option<usize>, // uniform ブロックの中の位置（バイト）。Image は None
}

// シェーダー1本の情報（ヘッダーから読んだもの）
#[derive(Debug, Clone, PartialEq)]
pub struct ShaderInfo {
    pub format: ShaderFormat,
    pub description: String,
    pub credit: String,
    pub inputs: Vec<ShaderInput>,
    pub image_inputs: usize, // 映像入力の数（Shadertoy は 4）
}

impl ShaderInfo {
    // 映像入力があるか（今は黒をつなぐので、そのまま描くと暗い絵になることがある）
    pub fn has_image_input(&self) -> bool {
        self.format == ShaderFormat::Isf && self.image_inputs > 0
    }
}

// 1フレームぶんの、足してある値
#[derive(Debug, Clone, Copy, Default)]
pub struct FrameValues {
    pub time: f32,
    pub time_delta: f32,
    pub frame_index: i32,
    pub beat: f32,
    pub bar_phase: f32,
    pub bpm: f32,
    pub width: f32,
    pub height: f32,
    pub date: [f32; 4], // 年・月・日・その日の秒
}

// 変換が終わったシェーダー（GPU にはまだ渡していない）
pub struct CompiledShader {
    pub info: ShaderInfo,
    pub module: naga::Module,
}

// ============================================================
// 読み込み → 変換 → naga で読む
// ============================================================

// シェーダーのソースを読んで、GPU に渡せる形にする。だめならエラーの文章
pub fn compile(source: &str) -> Result<CompiledShader, String> {
    let (info, code) = parse(source)?;
    let glsl = to_glsl450(&info, code);
    let mut frontend = naga::front::glsl::Frontend::default();
    let options = naga::front::glsl::Options::from(naga::ShaderStage::Fragment);
    let module = frontend
        .parse(&options, &glsl)
        .map_err(|e| format!("GLSL の読み込みに失敗:\n{}", e.emit_to_string(&glsl)))?;
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
        .validate(&module)
        .map_err(|e| format!("シェーダーの検証に失敗:\n{}", e.emit_to_string(&glsl)))?;
    Ok(CompiledShader { info, module })
}

// ヘッダーを読む。戻り値の &str はヘッダーを除いたコード
pub fn parse(source: &str) -> Result<(ShaderInfo, &str), String> {
    match split_isf_header(source) {
        Some((json, code)) => Ok((parse_isf_header(json)?, code)),
        None if has_word(source, "mainImage") => Ok((
            ShaderInfo {
                format: ShaderFormat::Shadertoy,
                description: String::new(),
                credit: String::new(),
                inputs: Vec::new(),
                image_inputs: MAX_IMAGE_INPUTS,
            },
            source,
        )),
        None => Err("ISF（先頭に /*{ … }*/）でも Shadertoy 形式（mainImage）でもありません".to_owned()),
    }
}

// 先頭の /*{ … }*/ を JSON とコードに分ける
fn split_isf_header(source: &str) -> Option<(&str, &str)> {
    let s = source.trim_start_matches('\u{feff}').trim_start();
    let body = s.strip_prefix("/*")?;
    if !body.trim_start().starts_with('{') {
        return None;
    }
    let end = body.find("*/")?;
    Some((&body[..end], &body[end + 2..]))
}

fn parse_isf_header(json: &str) -> Result<ShaderInfo, String> {
    let v: Value = serde_json::from_str(json)
        .or_else(|_| serde_json::from_str(&remove_trailing_commas(&remove_json_comments(json))))
        .map_err(|e| format!("ISF のヘッダー（JSON）が読めません: {e}"))?;
    let text = |key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();

    if let Some(passes) = v.get("PASSES").and_then(Value::as_array)
        && (passes.len() > 1 || passes.iter().any(|p| p.get("TARGET").is_some()))
    {
        return Err("マルチパス（PASSES）の ISF にはまだ対応していません".to_owned());
    }
    if v.get("IMPORTED").is_some_and(|i| i.as_object().is_some_and(|o| !o.is_empty()) || i.as_array().is_some_and(|a| !a.is_empty())) {
        return Err("画像の読み込み（IMPORTED）がある ISF にはまだ対応していません".to_owned());
    }

    let mut inputs = Vec::new();
    let mut offset = BUILTIN_BYTES;
    let mut image_inputs = 0;
    for inp in v.get("INPUTS").and_then(Value::as_array).into_iter().flatten() {
        let Some(name) = inp.get("NAME").and_then(Value::as_str) else { continue };
        if !is_identifier(name) || inputs.iter().any(|i: &ShaderInput| i.name == name) {
            return Err(format!("INPUTS の名前が使えません: {name}"));
        }
        let ty = inp.get("TYPE").and_then(Value::as_str).unwrap_or_default();
        let kind = match ty {
            "float" => InputKind::Float,
            "long" => InputKind::Long,
            "bool" => InputKind::Bool,
            "event" => InputKind::Event,
            "color" => InputKind::Color,
            "point2D" => InputKind::Point2D,
            "image" => InputKind::Image,
            other => return Err(format!("INPUTS の種類「{other}」（{name}）にはまだ対応していません")),
        };
        let num = |key: &str, default: f32| inp.get(key).map(value_to_f32).unwrap_or(default);
        let (min, max) = match kind {
            InputKind::Float => (num("MIN", 0.0), num("MAX", 1.0)),
            InputKind::Long => {
                let values = inp.get("VALUES").and_then(Value::as_array);
                let lo = values.and_then(|v| v.iter().map(value_to_f32).reduce(f32::min));
                let hi = values.and_then(|v| v.iter().map(value_to_f32).reduce(f32::max));
                (num("MIN", lo.unwrap_or(0.0)), num("MAX", hi.unwrap_or(1.0)))
            }
            _ => (0.0, 1.0),
        };
        let default = match inp.get("DEFAULT") {
            Some(Value::Array(a)) => {
                let mut d = [0.0, 0.0, 0.0, 1.0];
                for (slot, x) in d.iter_mut().zip(a) {
                    *slot = value_to_f32(x);
                }
                d
            }
            Some(x) => [value_to_f32(x), 0.0, 0.0, 0.0],
            None => match kind {
                InputKind::Color => [0.0, 0.0, 0.0, 1.0],
                InputKind::Float => [min, 0.0, 0.0, 0.0],
                _ => [0.0; 4],
            },
        };
        let (size, align) = match kind {
            InputKind::Image => (0, 1),
            InputKind::Color => (16, 16),
            InputKind::Point2D => (8, 8),
            _ => (4, 4),
        };
        let slot = if kind == InputKind::Image {
            image_inputs += 1;
            if image_inputs > MAX_IMAGE_INPUTS {
                return Err(format!("映像入力は {MAX_IMAGE_INPUTS} つまでです"));
            }
            None
        } else {
            offset = offset.div_ceil(align) * align;
            let o = offset;
            offset += size;
            if offset > UNIFORM_BYTES {
                return Err("INPUTS が多すぎます".to_owned());
            }
            Some(o)
        };
        inputs.push(ShaderInput { name: name.to_owned(), kind, default, min, max, offset: slot });
    }

    Ok(ShaderInfo {
        format: ShaderFormat::Isf,
        description: text("DESCRIPTION"),
        credit: text("CREDIT"),
        inputs,
        image_inputs,
    })
}

fn value_to_f32(v: &Value) -> f32 {
    match v {
        Value::Bool(b) => *b as i32 as f32,
        _ => v.as_f64().unwrap_or(0.0) as f32,
    }
}

// JSON の「最後の要素の後ろのカンマ」を消す（手書きの ISF によくある）
fn remove_trailing_commas(json: &str) -> String {
    let chars: Vec<char> = json.chars().collect();
    let mut out = String::with_capacity(json.len());
    let mut in_str = false;
    for (i, &c) in chars.iter().enumerate() {
        if c == '"' && (i == 0 || chars[i - 1] != '\\') {
            in_str = !in_str;
        }
        if !in_str && c == ',' {
            let next = chars[i + 1..].iter().find(|c| !c.is_whitespace());
            if matches!(next, Some('}') | Some(']')) {
                continue;
            }
        }
        out.push(c);
    }
    out
}

// JSON の中の // コメントを消す（"DEFAULT": 0.6 // 青 のような書き方）
fn remove_json_comments(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for line in json.lines() {
        let mut in_str = false;
        let mut prev = ' ';
        let mut cut = line.len();
        for (i, c) in line.char_indices() {
            if c == '"' && prev != '\\' {
                in_str = !in_str;
            }
            if !in_str && c == '/' && prev == '/' {
                cut = i - 1;
                break;
            }
            prev = c;
        }
        out.push_str(&line[..cut]);
        out.push('\n');
    }
    out
}

fn is_identifier(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && cs.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

// 単語として含むか（"mainImage2" などは含まない）
fn has_word(s: &str, word: &str) -> bool {
    s.match_indices(word).any(|(i, _)| {
        let before = s[..i].chars().next_back();
        let after = s[i + word.len()..].chars().next();
        !before.is_some_and(is_ident_char) && !after.is_some_and(is_ident_char)
    })
}

// ============================================================
// uniform の値をバイト列にする（std140。to_glsl450 の IsfParams と同じ並び）
// ============================================================

// values … INPUTS と同じ順の値（Image の所は何でもよい）。足りない分は DEFAULT
pub fn pack_uniforms(info: &ShaderInfo, frame: &FrameValues, values: &[[f32; 4]]) -> Vec<u8> {
    let mut buf = vec![0u8; UNIFORM_BYTES];
    let put_f = |buf: &mut Vec<u8>, at: usize, v: f32| buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
    put_f(&mut buf, 0, frame.time);
    put_f(&mut buf, 4, frame.time_delta);
    buf[8..12].copy_from_slice(&frame.frame_index.to_le_bytes());
    put_f(&mut buf, 12, frame.beat);
    put_f(&mut buf, 16, frame.width);
    put_f(&mut buf, 20, frame.height);
    put_f(&mut buf, 24, frame.bar_phase);
    put_f(&mut buf, 28, frame.bpm);
    for (i, d) in frame.date.iter().enumerate() {
        put_f(&mut buf, 32 + i * 4, *d);
    }
    // 48..64 は isf_mouse（いつも 0）
    for (i, inp) in info.inputs.iter().enumerate() {
        let Some(at) = inp.offset else { continue };
        let v = values.get(i).copied().unwrap_or(inp.default);
        match inp.kind {
            InputKind::Float => put_f(&mut buf, at, v[0]),
            InputKind::Long => buf[at..at + 4].copy_from_slice(&(v[0].round() as i32).to_le_bytes()),
            InputKind::Bool | InputKind::Event => {
                buf[at..at + 4].copy_from_slice(&((v[0] > 0.5) as i32).to_le_bytes())
            }
            InputKind::Point2D => {
                put_f(&mut buf, at, v[0]);
                put_f(&mut buf, at + 4, v[1]);
            }
            InputKind::Color => {
                for (k, x) in v.iter().enumerate() {
                    put_f(&mut buf, at + k * 4, *x);
                }
            }
            InputKind::Image => {}
        }
    }
    buf
}

// ============================================================
// GLSL 450 への変換
// ============================================================

pub fn to_glsl450(info: &ShaderInfo, code: &str) -> String {
    let mut g = String::from("#version 450\n");
    g += "layout(location = 0) out vec4 isf_FragColor;\n";
    g += "layout(set = 0, binding = 0, std140) uniform IsfParams {\n";
    g += "    float TIME;\n    float TIMEDELTA;\n    int FRAMEINDEX;\n    float BEAT;\n";
    g += "    vec2 RENDERSIZE;\n    float BAR_PHASE;\n    float BPM;\n";
    g += "    vec4 DATE;\n    vec4 isf_mouse;\n";
    let mut defines = String::new();
    for inp in &info.inputs {
        let n = &inp.name;
        match inp.kind {
            InputKind::Float => g += &format!("    float {n};\n"),
            InputKind::Long => g += &format!("    int {n};\n"),
            InputKind::Bool | InputKind::Event => {
                g += &format!("    int isf_b_{n};\n");
                defines += &format!("#define {n} (isf_b_{n} != 0)\n");
            }
            InputKind::Color => g += &format!("    vec4 {n};\n"),
            InputKind::Point2D => g += &format!("    vec2 {n};\n"),
            InputKind::Image => {}
        }
    }
    g += "};\n";
    g += "layout(set = 0, binding = 1) uniform sampler isf_samp;\n";
    for i in 0..info.image_inputs {
        g += &format!("layout(set = 0, binding = {}) uniform texture2D isf_tex_{i};\n", 2 + i);
    }
    g += "vec4 isf_FragCoord;\nvec2 isf_FragNormCoord;\n";
    // 映像入力の名前 → sampler2D（texture2D の #define より前に宣言を済ませておく）
    let mut img = 0;
    for inp in info.inputs.iter().filter(|i| i.kind == InputKind::Image) {
        defines += &format!("#define {} sampler2D(isf_tex_{img}, isf_samp)\n", inp.name);
        img += 1;
    }
    g += "#define gl_FragColor isf_FragColor\n";
    g += "#define gl_FragCoord isf_FragCoord\n";
    g += "#define texture2D(s, uv) texture(s, uv)\n";
    g += "#define texture2DLod(s, uv, l) textureLod(s, uv, l)\n";
    g += "#define IMG_NORM_PIXEL(img, uv) texture(img, uv)\n";
    g += "#define IMG_PIXEL(img, px) texture(img, (px) / vec2(textureSize(img, 0)))\n";
    g += "#define IMG_SIZE(img) vec2(textureSize(img, 0))\n";
    g += "#define IMG_THIS_PIXEL(img) texture(img, isf_FragNormCoord)\n";
    g += "#define IMG_THIS_NORM_PIXEL(img) texture(img, isf_FragNormCoord)\n";
    g += &defines;
    if info.format == ShaderFormat::Shadertoy {
        g += "#define iTime TIME\n#define iTimeDelta TIMEDELTA\n#define iFrame FRAMEINDEX\n";
        g += "#define iResolution vec3(RENDERSIZE, 1.0)\n#define iMouse isf_mouse\n#define iDate DATE\n";
        g += "#define iFrameRate 60.0\n";
        for i in 0..MAX_IMAGE_INPUTS {
            g += &format!("#define iChannel{i} sampler2D(isf_tex_{i}, isf_samp)\n");
        }
    }

    let mut provided: Vec<&str> = BUILTIN_NAMES.to_vec();
    provided.extend(info.inputs.iter().map(|i| i.name.as_str()));
    let (body, inits) = move_global_initializers(code, &provided);
    g += &body;
    g += "\nvoid isf_init_globals() {\n";
    for s in &inits {
        g += &format!("    {s}\n");
    }
    g += "}\n#undef gl_FragCoord\nvoid main() {\n";
    // OpenGL は左下が原点なので上下を反転する（wgpu は左上が原点）
    g += "    isf_FragCoord = vec4(gl_FragCoord.x, RENDERSIZE.y - gl_FragCoord.y, gl_FragCoord.z, gl_FragCoord.w);\n";
    g += "    isf_FragNormCoord = isf_FragCoord.xy / RENDERSIZE;\n";
    g += "    isf_FragColor = vec4(0.0, 0.0, 0.0, 1.0);\n";
    g += "    isf_init_globals();\n";
    match info.format {
        ShaderFormat::Isf => g += "    isf_user_main();\n",
        ShaderFormat::Shadertoy => g += "    mainImage(isf_FragColor, isf_FragCoord.xy);\n",
    }
    g += "}\n";
    g
}

// こちらで用意している uniform の名前（シェーダー側が自分で uniform 宣言していたら消す）
const BUILTIN_NAMES: &[&str] =
    &["TIME", "TIMEDELTA", "FRAMEINDEX", "RENDERSIZE", "DATE", "BEAT", "BAR_PHASE", "BPM", "PASSINDEX"];

// 一番外側（関数の外）の文を見て、
//   ・グローバル変数の初期化を「宣言だけ」にして、代入文を集める（main の最初で実行する）
//   ・void main( を void isf_user_main( に名前を変える
//   ・自分で書いた uniform 宣言：こちらが用意している名前なら消す。知らない名前は普通の変数（値は 0）にする
// 戻り値：(書き換えたコード, 代入文の並び)
fn move_global_initializers(code: &str, provided: &[&str]) -> (String, Vec<String>) {
    let b = code.as_bytes();
    let mut out = String::with_capacity(code.len() + 64);
    let mut inits = Vec::new();
    let mut i = 0;
    let mut line_start = true; // 行の頭（空白だけ）か
    while i < b.len() {
        let c = b[i] as char;
        if c == '\n' {
            out.push(c);
            line_start = true;
            i += 1;
            continue;
        }
        if c.is_whitespace() {
            out.push(c);
            i += 1;
            continue;
        }
        if c == '#' && line_start {
            // プリプロセッサの行はそのまま（\ で続く行も）
            let end = preprocessor_line_end(b, i);
            out.push_str(&code[i..end]);
            i = end;
            continue;
        }
        if code[i..].starts_with("//") || code[i..].starts_with("/*") {
            let end = comment_end(b, i);
            out.push_str(&code[i..end]);
            i = end;
            continue;
        }
        line_start = false;
        // 文1つ：; か { まで（( ) [ ] の中は数えない）
        let (end, term) = statement_end(b, i);
        let head = &code[i..end];
        match term {
            Some('{') => {
                let close = matching_brace(b, end);
                let mut text = head.to_owned();
                if is_main_header(&strip_comments(head)) {
                    text = rename_main(head);
                }
                out.push_str(&text);
                out.push_str(&code[end..close]);
                i = close;
                // struct の後ろの ; などは次の周回で普通に処理される
            }
            Some(';') if let Some(rest) = strip_comments(head).trim().strip_prefix("uniform ") => {
                // uniform vec2 RENDERSIZE; / uniform float speed, scale;
                let rest = rest.trim();
                let ty_end = rest.find(|c: char| c.is_whitespace()).unwrap_or(rest.len());
                let (ty, names) = (&rest[..ty_end], &rest[ty_end..]);
                if ty.starts_with("sampler") || ty.starts_with("texture") {
                    out.push_str(head);
                    out.push(';'); // 映像の uniform は直せないのでそのまま（エラーになる）
                } else {
                    for n in names.split(',').map(str::trim).filter(|n| !n.is_empty()) {
                        let bare = n.split('[').next().unwrap_or_default().trim();
                        if !provided.contains(&bare) {
                            out.push_str(&format!("{ty} {n}; "));
                        }
                    }
                }
                i = end + 1;
            }
            Some(';') => {
                match split_declaration(&strip_comments(head)) {
                    Some((decls, assigns)) => {
                        out.push_str(&decls);
                        inits.extend(assigns);
                    }
                    None => {
                        out.push_str(head);
                        out.push(';');
                    }
                }
                i = end + 1;
            }
            _ => {
                out.push_str(&code[i..]);
                i = b.len();
            }
        }
    }
    (out, inits)
}

fn preprocessor_line_end(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i] != b'\n' {
        if b[i] == b'\\' && i + 1 < b.len() && b[i + 1] == b'\n' {
            i += 2;
            continue;
        }
        if b[i] == b'\\' && i + 2 < b.len() && b[i + 1] == b'\r' && b[i + 2] == b'\n' {
            i += 3;
            continue;
        }
        i += 1;
    }
    i
}

// i から始まるコメントの終わり
fn comment_end(b: &[u8], i: usize) -> usize {
    if b[i + 1] == b'/' {
        let mut j = i;
        while j < b.len() && b[j] != b'\n' {
            j += 1;
        }
        j
    } else {
        let mut j = i + 2;
        while j + 1 < b.len() && !(b[j] == b'*' && b[j + 1] == b'/') {
            j += 1;
        }
        (j + 2).min(b.len())
    }
}

// ; か { の位置（かっこの中とコメントは飛ばす）。見つからなければ (len, None)
fn statement_end(b: &[u8], mut i: usize) -> (usize, Option<char>) {
    let mut depth = 0i32;
    while i < b.len() {
        match b[i] {
            b'/' if i + 1 < b.len() && (b[i + 1] == b'/' || b[i + 1] == b'*') => {
                i = comment_end(b, i);
                continue;
            }
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b';' if depth <= 0 => return (i, Some(';')),
            b'{' if depth <= 0 => return (i, Some('{')),
            _ => {}
        }
        i += 1;
    }
    (b.len(), None)
}

// open の { に対応する } の次の位置
fn matching_brace(b: &[u8], open: usize) -> usize {
    let mut depth = 0i32;
    let mut i = open;
    while i < b.len() {
        match b[i] {
            b'/' if i + 1 < b.len() && (b[i + 1] == b'/' || b[i + 1] == b'*') => {
                i = comment_end(b, i);
                continue;
            }
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    b.len()
}

fn strip_comments(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'/' && i + 1 < b.len() && (b[i + 1] == b'/' || b[i + 1] == b'*') {
            i = comment_end(b, i);
            out.push(' ');
            continue;
        }
        out.push(b[i] as char);
        i += 1;
    }
    // 上は1バイトずつなので、日本語などはコメント以外に無い前提（コードは ASCII）
    if out.is_ascii() { out } else { s.to_owned() }
}

fn is_main_header(head: &str) -> bool {
    let words: Vec<&str> = head.split(|c: char| !is_ident_char(c)).filter(|w| !w.is_empty()).collect();
    words.len() >= 2 && words[0] == "void" && words[1] == "main"
}

fn rename_main(head: &str) -> String {
    match head.find("main") {
        Some(p) => format!("{}isf_user_main{}", &head[..p], &head[p + 4..]),
        None => head.to_owned(),
    }
}

// グローバルの宣言（; の前まで）を見て、初期化があれば (宣言だけの文, 代入文) にする。変えないなら None
//   vec3 a = vec3(1.0), b;  →  ("vec3 a; vec3 b;", ["a = vec3(1.0);"])
fn split_declaration(stmt: &str) -> Option<(String, Vec<String>)> {
    let s = stmt.trim();
    let first = s.split(|c: char| !is_ident_char(c)).next().unwrap_or_default();
    const KEEP: &[&str] = &[
        "const", "uniform", "precision", "in", "out", "varying", "attribute", "layout", "struct", "invariant", "flat",
        "smooth", "buffer", "shared",
    ];
    if KEEP.contains(&first) {
        return None;
    }
    let parts = split_top_commas(s);
    let (first_lhs, first_rhs) = split_assign(&parts[0]);
    first_rhs.as_ref()?; // 1つ目に初期化が無い宣言は（たぶん）そのまま
    let (ty, first_name) = split_type_and_name(&first_lhs)?;
    let mut decls = String::new();
    let mut assigns = Vec::new();
    for (k, part) in parts.iter().enumerate() {
        let (lhs, rhs) = if k == 0 { (first_name.clone(), first_rhs.clone()) } else { split_assign(part) };
        let lhs = lhs.trim().to_owned();
        if lhs.contains("[]") {
            return None; // 大きさを省いた配列は宣言だけにできない
        }
        let bare = lhs.split('[').next().unwrap_or_default().trim().to_owned();
        if !is_identifier(&bare) {
            return None;
        }
        decls += &format!("{ty} {lhs}; ");
        if let Some(r) = rhs {
            assigns.push(format!("{bare} = {};", r.trim()));
        }
    }
    Some((decls, assigns))
}

// 一番外側のカンマで分ける
fn split_top_commas(s: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for c in s.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    parts.push(cur);
    parts
}

// 一番外側の = で分ける（== などは除く）
fn split_assign(s: &str) -> (String, Option<String>) {
    let b = s.as_bytes();
    let mut depth = 0i32;
    for (i, &c) in b.iter().enumerate() {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'=' if depth == 0 => {
                let prev = if i > 0 { b[i - 1] } else { b' ' };
                let next = b.get(i + 1).copied().unwrap_or(b' ');
                if next != b'=' && !matches!(prev, b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/') {
                    return (s[..i].to_owned(), Some(s[i + 1..].to_owned()));
                }
            }
            _ => {}
        }
    }
    (s.to_owned(), None)
}

// "highp vec3 name[3]" → ("highp vec3", "name[3]")
fn split_type_and_name(lhs: &str) -> Option<(String, String)> {
    let t = lhs.trim();
    // 後ろの [..] を飛ばしてから名前を探す
    let mut end = t.len();
    let bytes = t.as_bytes();
    while end > 0 && bytes[end - 1] == b']' {
        let open = t[..end].rfind('[')?;
        end = t[..open].trim_end().len();
    }
    let name_end = end;
    let mut start = name_end;
    while start > 0 && is_ident_char(bytes[start - 1] as char) {
        start -= 1;
    }
    let ty = t[..start].trim();
    if ty.is_empty() || start == name_end {
        return None;
    }
    Some((ty.to_owned(), t[start..].to_owned()))
}

// ============================================================
// テスト
// ============================================================

#[cfg(test)]
mod tests {
    use super::*;

    const SIMPLE_ISF: &str = r#"/*{
    "DESCRIPTION": "test",
    "INPUTS": [
        { "NAME": "speed", "TYPE": "float", "MIN": 0.0, "MAX": 2.0, "DEFAULT": 1.0 },
        { "NAME": "tint", "TYPE": "color", "DEFAULT": [1.0, 0.5, 0.0, 1.0] },
        { "NAME": "invert", "TYPE": "bool", "DEFAULT": true },
        { "NAME": "mode", "TYPE": "long", "VALUES": [0, 1, 2], "DEFAULT": 1 },
        { "NAME": "center", "TYPE": "point2D", "DEFAULT": [0.5, 0.5] },
    ]
}*/
vec3 iResolution = vec3(RENDERSIZE, 1.0);
float t = TIME * speed, k;
void main() {
    vec2 uv = gl_FragCoord.xy / iResolution.xy;
    vec3 c = tint.rgb * uv.x;
    if (invert) c = 1.0 - c;
    if (mode == 2) c *= 0.5;
    gl_FragColor = vec4(c + 0.0 * t + 0.0 * k + 0.0 * center.x, 1.0);
}
"#;

    const SIMPLE_SHADERTOY: &str = r#"
void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    vec2 uv = fragCoord / iResolution.xy;
    fragColor = vec4(uv, 0.5 + 0.5 * sin(iTime), 1.0) + texture(iChannel0, uv) * 0.0;
}
"#;

    #[test]
    fn parses_isf_header_and_layout() {
        let (info, _) = parse(SIMPLE_ISF).unwrap();
        assert_eq!(info.format, ShaderFormat::Isf);
        let offs: Vec<_> = info.inputs.iter().map(|i| (i.name.as_str(), i.offset)).collect();
        // speed 64、tint は 16 の倍数（80）、invert 96、mode 100、center は 8 の倍数（104）
        assert_eq!(
            offs,
            [("speed", Some(64)), ("tint", Some(80)), ("invert", Some(96)), ("mode", Some(100)), ("center", Some(104))]
        );
        assert_eq!(info.inputs[1].default, [1.0, 0.5, 0.0, 1.0]);
        assert_eq!(info.inputs[2].default[0], 1.0);
    }

    #[test]
    fn moves_global_initializers() {
        let (body, inits) = move_global_initializers(
            "const float A = 1.0;\nvec3 r = vec3(RENDERSIZE, 1.0);\nfloat a = 1.0, b, c = f(2, 3);\nfloat f(float x);\n\
             uniform float TIME;\nuniform vec2 other;\nvoid main() { float q = 1.0; }\n",
            &["TIME"],
        );
        assert!(!body.contains("uniform float TIME"), "用意している uniform は消す");
        assert!(body.contains("vec2 other;") && !body.contains("uniform vec2 other"), "知らない uniform は普通の変数に");
        assert!(body.contains("const float A = 1.0;"));
        assert!(body.contains("vec3 r;"));
        assert!(body.contains("float a; float b; float c;"));
        assert!(body.contains("void isf_user_main()"));
        assert!(body.contains("float q = 1.0;"), "関数の中はそのまま");
        assert_eq!(inits, ["r = vec3(RENDERSIZE, 1.0);", "a = 1.0;", "c = f(2, 3);"]);
    }

    #[test]
    fn compiles_isf_and_shadertoy() {
        compile(SIMPLE_ISF).unwrap_or_else(|e| panic!("ISF: {e}"));
        let st = compile(SIMPLE_SHADERTOY).unwrap_or_else(|e| panic!("Shadertoy: {e}"));
        assert_eq!(st.info.format, ShaderFormat::Shadertoy);
        assert!(compile("void main() {}").is_err(), "どちらの形式でもない");
    }

    // 手元の ISF フォルダを全部コンパイルしてみる（GIOCKIE_ISF_DIRS=フォルダ;フォルダ がある時だけ）
    #[test]
    fn compiles_local_folders() {
        let Ok(dirs) = std::env::var("GIOCKIE_ISF_DIRS") else { return };
        let mut ok = 0;
        let mut ng = Vec::new();
        for dir in dirs.split(';') {
            for path in walk(std::path::Path::new(dir)) {
                let Ok(src) = std::fs::read_to_string(&path) else { continue };
                match compile(&src) {
                    Ok(_) => ok += 1,
                    Err(e) => ng.push(format!("{}:\n{}", path.display(), e.lines().take(8).collect::<Vec<_>>().join("\n"))),
                }
            }
        }
        for e in &ng {
            eprintln!("---- {e}");
        }
        eprintln!("OK {ok} / NG {}", ng.len());
    }

    fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut v = Vec::new();
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                v.extend(walk(&p));
            } else if p.extension().and_then(|x| x.to_str()).is_some_and(|x| SHADER_EXTS.contains(&x.to_ascii_lowercase().as_str())) {
                v.push(p);
            }
        }
        v.sort();
        v
    }
}
