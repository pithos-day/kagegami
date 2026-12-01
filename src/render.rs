//! GLES3 のコンテキストでの 2D 描画（シェーダーは GLSL ES 3.00）。
//!
//! 図形は SDF として、1 図形 = 1 四角形で描く。図形の種類は頂点の `param[1]`（`KIND_*`）で分ける。
//! - カプセル（線分を太らせた形）: 円は長さ 0 のカプセル、線は丸い端のカプセル、矩形は判定を常に内側にした四角形
//! - 回転した矩形（`rect` に angle を渡したとき）: 箱の SDF で、縁にアンチエイリアスを付ける
//! - 楕円・円弧: それぞれの距離（楕円は近似）
//! - 三角形・凸多角形: 4 つ目の頂点を 3 つ目と重ねて三角形 1 つとして描く。外周の辺までの距離を頂点で補間する
//!
//! 頂点はまとめて 1 回の draw call で送る。
//!
//! 座標変換（`translate`・`rotate`・`scale`）は、頂点の位置だけに掛ける。ローカル座標は変えないので、
//! 図形は変換どおりの形（円は楕円、線の端は楕円の丸み）になる。距離はローカル座標の単位なので、
//! 変換を掛けた図形（`KIND_TRANSFORMED` を足したもの）は、ローカル座標の微分と距離の向きから、
//! AA の幅を画面のピクセルに直す。距離そのものを微分しないのは、距離の勾配が図形の芯で不連続で、
//! 細い図形の見た目が変わるため（#85）。三角形・多角形は、頂点を変換してから画面の座標で描く。
//! グラデーション（線形・放射状）は、2 つ目の色と、位置から求めた値 t を頂点に持たせて描く。
//!
//! 画像（`image`・`subimage`）は別の頂点の形と別のシェーダーで描く（図形の頂点を大きくしないため）。
//! 画像のテクスチャーは色にアルファを掛けてあるので、ブレンドの係数も図形とは違う。

use glow::HasContext;

use crate::egl::EglContext;
use crate::gl_program::{self, ProgramError};
use crate::kept_frame::KeptFrame;
use crate::script::Kind;

/// 1 回の draw call に詰める四角形の上限（u16 インデックスに収まる数）。
pub const MAX_QUADS: usize = 8192;

/// 図形の種類（頂点の `param[1]`）。prelude.lua とシェーダーと揃える。
#[cfg(test)]
pub const KIND_CAPSULE: f32 = 0.0;
#[cfg(test)]
pub const KIND_BOX: f32 = 1.0;
#[cfg(test)]
pub const KIND_ELLIPSE: f32 = 2.0;
#[cfg(test)]
pub const KIND_ARC: f32 = 3.0;
#[cfg(test)]
pub const KIND_POLYGON: f32 = 4.0;
/// 放射状のグラデーションのとき、図形の種類に足す値。
#[cfg(test)]
pub const KIND_RADIAL: f32 = 16.0;
/// 拡大縮小・回転を含む変換を掛けた図形のとき、図形の種類に足す値。
#[cfg(test)]
pub const KIND_TRANSFORMED: f32 = 32.0;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    /// 画面上の位置（ピクセル、左上原点）。
    pub pos: [f32; 2],
    /// 図形のローカル座標（ピクセル）。カプセルは x が線分方向、y が法線方向で、線分の始点が原点。
    /// 回転した矩形・楕円は、中心が原点で、回す前の x・y 方向。円弧は、中心が原点で、弧の真ん中が +y。
    /// 多角形は、外周の辺までの距離（外側が正）のうち 2 つ。
    pub local: [f32; 2],
    /// カプセルは (線分の長さ, 半径)。回転した矩形は (半分の幅, 半分の高さ)。楕円は (x の半径, y の半径)。
    /// 円弧は (半径, 太さの半分)。多角形は、外周の辺までの距離のうち 2 つ。
    pub shape: [f32; 2],
    /// [図形ごとの値, 図形の種類, グラデーションの座標 x, y]。図形ごとの値は、円弧は角度の幅の半分、
    /// 多角形は外周の辺までの距離の 5 つ目。グラデーションの座標は、線形なら x が t（y は 0）、
    /// 放射状なら中心からの位置を半径で割ったもの（長さが t）。グラデーションが無ければ 0。
    pub param: [f32; 4],
    pub color: [u8; 4],
    /// グラデーションの終わりの色。グラデーションが無ければ `color` と同じ。
    pub color2: [u8; 4],
}

/// 画像の頂点。
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ImageVertex {
    /// 画面上の位置（ピクセル、左上原点）。
    pub pos: [f32; 2],
    /// テクスチャー座標。(0, 0) が画像の左上、(1, 1) が右下。
    pub uv: [f32; 2],
    /// 回転した画像の、中心を原点としたローカル座標（ピクセル）。回していなければ 0。
    pub local: [f32; 2],
    /// 回転した画像の半分の幅・高さ。0 なら回していない画像で、縁にアンチエイリアスを付けない。
    /// 拡大縮小・回転を含む変換を掛けた画像は、y を負にする（AA の幅を画面のピクセルに直す）。
    pub half: [f32; 2],
    pub color: [u8; 4],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Blend {
    #[default]
    Alpha,
    Add,
}

/// GPU に依存しない頂点の組み立て部分（テストしやすいように分けている）。
#[derive(Default)]
pub struct Batch {
    pub vertices: Vec<Vertex>,
    pub color: [u8; 4],
}

/// 矩形を内側扱いにするための大きな半径（mediump の範囲に収まる値）。prelude.lua と揃える。
#[cfg(test)]
const FILL_RADIUS: f32 = 8192.0;
/// アンチエイリアスのために図形の外側へ広げる量（ピクセル）。prelude.lua と揃える。
#[cfg(test)]
const AA_PAD: f32 = 1.0;
/// 回転した矩形・楕円の半分の大きさがこれより小さければ描かない。prelude.lua と揃える。
#[cfg(test)]
const MIN_HALF_SIZE: f32 = 1e-4;
/// 多角形の頂点を外側へずらす量の上限（AA_PAD の何倍か）。prelude.lua と揃える。
/// 角の頂点は、両側の辺から AA_PAD だけ外になるようにずらす。ずらす量を縮めると、鋭い角の近くで
/// 辺の外側のアンチエイリアスが欠けるので、上限は値が大きくなりすぎるのを防ぐためだけに置く
/// （角度が約 0.1 度より鋭い角で効く）。
#[cfg(test)]
const MAX_MITER: f32 = 1000.0;
/// 多角形で、これより近い隣の頂点は同じ頂点として扱う。prelude.lua と揃える。
#[cfg(test)]
const MIN_EDGE: f32 = 1e-4;

impl Batch {
    pub fn quads(&self) -> usize {
        self.vertices.len() / 4
    }
}

/// 図形の頂点の参照実装。本番では prelude.lua が同じ計算をする（テストで両者を比べる）。
/// グラデーションは扱わない（color2 は color と同じ）。
#[cfg(test)]
impl Batch {
    fn quad(
        &mut self,
        corners: [[f32; 2]; 4],
        locals: [[f32; 2]; 4],
        shape: [f32; 2],
        kind: f32,
        extra: f32,
    ) {
        let color = self.color;
        for i in 0..4 {
            self.vertices.push(Vertex {
                pos: corners[i],
                local: locals[i],
                shape,
                param: [extra, kind, 0.0, 0.0],
                color,
                color2: color,
            });
        }
    }

    pub fn circle(&mut self, x: f32, y: f32, r: f32) {
        let e = r.max(0.0) + AA_PAD;
        self.quad(
            [
                [x - e, y - e],
                [x + e, y - e],
                [x - e, y + e],
                [x + e, y + e],
            ],
            [[-e, -e], [e, -e], [-e, e], [e, e]],
            [0.0, r.max(0.0)],
            KIND_CAPSULE,
            0.0,
        );
    }

    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32) {
        let hw = (width * 0.5).max(0.0);
        let (dx, dy) = (x2 - x1, y2 - y1);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-4 {
            return self.circle(x1, y1, hw);
        }
        let (ux, uy) = (dx / len, dy / len);
        let (nx, ny) = (-uy, ux);
        let e = hw + AA_PAD;
        let at = |px: f32, py: f32, s: f32, n: f32| [px + ux * s + nx * n, py + uy * s + ny * n];
        self.quad(
            [
                at(x1, y1, -e, -e),
                at(x2, y2, e, -e),
                at(x1, y1, -e, e),
                at(x2, y2, e, e),
            ],
            [[-e, -e], [len + e, -e], [-e, e], [len + e, e]],
            [len, hw],
            KIND_CAPSULE,
            0.0,
        );
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.quad(
            [[x, y], [x + w, y], [x, y + h], [x + w, y + h]],
            [[0.0; 2]; 4],
            [0.0, FILL_RADIUS],
            KIND_CAPSULE,
            0.0,
        );
    }

    /// 中心 (cx, cy)、半分の大きさ (hx, hy) の箱を angle 回した四角形（AA の分だけ広げる）。
    fn rotated_box(&mut self, cx: f32, cy: f32, hx: f32, hy: f32, angle: f32, kind: f32) {
        let (s, c) = angle.sin_cos();
        let (ex, ey) = (hx + AA_PAD, hy + AA_PAD);
        let at = |lx: f32, ly: f32| [cx + lx * c - ly * s, cy + lx * s + ly * c];
        self.quad(
            [at(-ex, -ey), at(ex, -ey), at(-ex, ey), at(ex, ey)],
            [[-ex, -ey], [ex, -ey], [-ex, ey], [ex, ey]],
            [hx, hy],
            kind,
            0.0,
        );
    }

    /// (x, y, w, h) の矩形を、その中心のまわりに angle ラジアン回す（y が下向きの画面で時計回り）。
    pub fn rotated_rect(&mut self, x: f32, y: f32, w: f32, h: f32, angle: f32) {
        let (hx, hy) = (w.abs() * 0.5, h.abs() * 0.5);
        if !(hx >= MIN_HALF_SIZE && hy >= MIN_HALF_SIZE) {
            return;
        }
        self.rotated_box(x + w * 0.5, y + h * 0.5, hx, hy, angle, KIND_BOX);
    }

    /// 中心 (x, y)、半径 (rx, ry) の楕円を、中心のまわりに angle ラジアン回す。
    pub fn ellipse(&mut self, x: f32, y: f32, rx: f32, ry: f32, angle: f32) {
        if !(rx >= MIN_HALF_SIZE && ry >= MIN_HALF_SIZE) {
            return;
        }
        self.rotated_box(x, y, rx, ry, angle, KIND_ELLIPSE);
    }

    /// 中心 (x, y)、半径 r の円の、角度 start から sweep だけの弧を、太さ width で描く。端は丸い。
    pub fn arc(&mut self, x: f32, y: f32, r: f32, start: f32, sweep: f32, width: f32) {
        let r = if r >= 0.0 { r } else { 0.0 };
        let hw = (width * 0.5).max(0.0);
        let half = (sweep.abs() * 0.5).min(std::f32::consts::PI);
        let mid = start + sweep * 0.5;
        // sweep か start が NaN なら mid も NaN になる。
        if mid.is_nan() {
            return;
        }
        let (sm, cm) = mid.sin_cos();
        // ローカルの +y が弧の真ん中の向き (cos mid, sin mid)、+x が (-sin mid, cos mid)。
        let at = |lx: f32, ly: f32| [x - lx * sm + ly * cm, y + lx * cm + ly * sm];
        let sx = if half >= std::f32::consts::FRAC_PI_2 {
            1.0
        } else {
            half.sin()
        };
        let x1 = r * sx + hw + AA_PAD;
        let y0 = r * half.cos() - hw - AA_PAD;
        let y1 = r + hw + AA_PAD;
        self.quad(
            [at(-x1, y0), at(x1, y0), at(-x1, y1), at(x1, y1)],
            [[-x1, y0], [x1, y0], [-x1, y1], [x1, y1]],
            [r, hw],
            KIND_ARC,
            half,
        );
    }

    /// 凸多角形。外周を AA_PAD だけ広げ、頂点 0 から扇形に分割した三角形を、1 つずつ四角形として描く。
    pub fn polygon(&mut self, points: &[[f32; 2]]) {
        let mut p: Vec<[f32; 2]> = Vec::new();
        for &q in points {
            if p.last().is_none_or(|l| {
                (q[0] - l[0]).powi(2) + (q[1] - l[1]).powi(2) >= MIN_EDGE * MIN_EDGE
            }) {
                p.push(q);
            }
        }
        while p.len() > 1 {
            let (f, l) = (p[0], p[p.len() - 1]);
            if (f[0] - l[0]).powi(2) + (f[1] - l[1]).powi(2) >= MIN_EDGE * MIN_EDGE {
                break;
            }
            p.pop();
        }
        let n = p.len();
        if n < 3 {
            return;
        }
        let mut area2 = 0.0;
        for i in 0..n {
            let (a, b) = (p[i], p[(i + 1) % n]);
            area2 += a[0] * b[1] - b[0] * a[1];
        }
        if area2.is_nan() || area2.abs() <= 1e-6 {
            return;
        }
        let sign = area2.signum();
        // 辺 k（頂点 k → k + 1）の外向きの単位法線 (nx, ny) と、距離 nx * x + ny * y - c。
        let mut edges = Vec::with_capacity(n);
        for i in 0..n {
            let (a, b) = (p[i], p[(i + 1) % n]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len = (dx * dx + dy * dy).sqrt();
            let (nx, ny) = (dy / len * sign, -dx / len * sign);
            edges.push([nx, ny, nx * a[0] + ny * a[1]]);
        }
        let expanded: Vec<[f32; 2]> = (0..n)
            .map(|k| {
                let (a, b) = (edges[(k + n - 1) % n], edges[k]);
                let m = (1.0 + a[0] * b[0] + a[1] * b[1]).max(2.0 / (MAX_MITER * MAX_MITER));
                let s = AA_PAD / m;
                [p[k][0] + (a[0] + b[0]) * s, p[k][1] + (a[1] + b[1]) * s]
            })
            .collect();
        let dist = |e: usize, q: [f32; 2]| edges[e][0] * q[0] + edges[e][1] * q[1] - edges[e][2];
        for i in 1..n - 1 {
            let tri = [expanded[0], expanded[i], expanded[i + 1], expanded[i + 1]];
            let es = [n - 1, 0, i - 1, i, i + 1];
            let color = self.color;
            for q in tri {
                self.vertices.push(Vertex {
                    pos: q,
                    local: [dist(es[0], q), dist(es[1], q)],
                    shape: [dist(es[2], q), dist(es[3], q)],
                    param: [dist(es[4], q), KIND_POLYGON, 0.0, 0.0],
                    color,
                    color2: color,
                });
            }
        }
    }
}

#[cfg(test)]
pub fn color_u8(r: f32, g: f32, b: f32, a: f32) -> [u8; 4] {
    let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    [c(r), c(g), c(b), c(a)]
}

const VERT: &str = r#"#version 300 es
in vec2 a_pos;
in vec2 a_local;
in vec2 a_shape;
in vec4 a_param;
in vec4 a_color;
in vec4 a_color2;
uniform vec2 u_res;
out vec4 v_geom;
out vec4 v_param;
out vec2 v_arc;
out vec4 v_color;
out vec4 v_color2;
void main() {
    v_geom = vec4(a_local, a_shape);
    v_param = a_param;
    // 円弧の角度の幅の半分の (sin, cos)。頂点ごとに 1 回だけ求める。
    v_arc = vec2(sin(a_param.x), cos(a_param.x));
    // グラデーションは、色にアルファを掛けた形で混ぜる（透明へ向かうときに暗い縁ができないように）。
    v_color = vec4(a_color.rgb * a_color.a, a_color.a);
    v_color2 = vec4(a_color2.rgb * a_color2.a, a_color2.a);
    vec2 ndc = a_pos / u_res * 2.0 - 1.0;
    gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
}
"#;

const FRAG: &str = r#"#version 300 es
precision highp float;
in vec4 v_geom;
in vec4 v_param;
in vec2 v_arc;
in vec4 v_color;
in vec4 v_color2;
out vec4 o_color;
void main() {
    vec2 p = v_geom.xy;
    vec2 s = v_geom.zw;
    float kind = floor(v_param.y + 0.5);
    float transformed = step(31.5, kind);
    kind -= 32.0 * transformed;
    float radial = step(15.5, kind);
    kind -= 16.0 * radial;
    // sg は p の各成分の符号。abs(p) で折り返した形の、距離の向き（n）を p の向きに戻すのに使う。
    vec2 sg = vec2(p.x < 0.0 ? -1.0 : 1.0, p.y < 0.0 ? -1.0 : 1.0);
    float d;
    // n はローカル座標での距離の向き（長さは問わない）。0 なら向きを求めない（多角形）。
    vec2 n = vec2(0.0);
    if (kind < 0.5) {
        // カプセル: 長さ s.x の線分を半径 s.y で太らせた形。
        vec2 v = vec2(p.x - clamp(p.x, 0.0, s.x), p.y);
        d = length(v) - s.y;
        n = v;
    } else if (kind < 1.5) {
        // 回転した矩形: 半分の大きさ s の箱の SDF。
        vec2 q = abs(p) - s;
        d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0);
        n = sg * (max(q.x, q.y) > 0.0 ? max(q, 0.0) : (q.x > q.y ? vec2(1.0, 0.0) : vec2(0.0, 1.0)));
    } else if (kind < 2.5) {
        // 楕円: f = |p / s| - 1 を勾配の長さで割った近似の距離。m で割って値を 1 程度に保つ。
        vec2 q = p / s;
        float k0 = length(q);
        float m = min(s.x, s.y);
        vec2 g = q * (m / s);
        float k1 = length(g);
        d = k1 > 0.0 ? (k0 - 1.0) * k0 * m / k1 : -m;
        n = g;
    } else if (kind < 3.5) {
        // 円弧: 半径 s.x、太さの半分 s.y、+y を真ん中に角度の幅の半分の (sin, cos) が v_arc。端は丸い。
        vec2 q = vec2(abs(p.x), p.y);
        bool cap = v_arc.y * q.x > v_arc.x * q.y;
        vec2 v = cap ? q - v_arc * s.x : q;
        d = (cap ? length(v) : abs(length(q) - s.x)) - s.y;
        n = vec2(sg.x, 1.0) * v;
    } else {
        // 凸多角形: 外周の辺までの距離（外側が正、画面のピクセル）の最大。
        d = max(max(max(p.x, p.y), max(s.x, s.y)), v_param.x);
    }
    float nl = length(n);
    if (transformed > 0.5 && nl > 0.0) {
        // 距離はローカル座標の単位。1 ピクセル動いたときに距離が変わる量で割って、画面のピクセルに直す。
        // 図形ごとに変換は一定なので、この分岐は図形の中で揃い、微分を使える。
        n /= nl;
        d /= max(length(vec2(dot(n, dFdx(p)), dot(n, dFdy(p)))), 1e-6);
    }
    float a = clamp(0.5 - d, 0.0, 1.0);
    float t = clamp(radial > 0.5 ? length(v_param.zw) : v_param.z, 0.0, 1.0);
    vec4 c = mix(v_color, v_color2, t);
    o_color = vec4(c.a > 0.0 ? c.rgb / c.a : vec3(0.0), c.a * a);
}
"#;

const IMAGE_VERT: &str = r#"#version 300 es
in vec2 a_pos;
in vec2 a_uv;
in vec2 a_local;
in vec2 a_half;
in vec4 a_color;
uniform vec2 u_res;
out vec2 v_uv;
out vec2 v_local;
out vec2 v_half;
out vec4 v_color;
void main() {
    v_uv = a_uv;
    v_local = a_local;
    v_half = a_half;
    v_color = a_color;
    vec2 ndc = a_pos / u_res * 2.0 - 1.0;
    gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
}
"#;

const IMAGE_FRAG: &str = r#"#version 300 es
precision highp float;
uniform sampler2D u_tex;
in vec2 v_uv;
in vec2 v_local;
in vec2 v_half;
in vec4 v_color;
out vec4 o_color;
void main() {
    // ミップマップの選択に微分を使うので、分岐の外で読む。
    vec4 c = texture(u_tex, v_uv);
    float a = 1.0;
    if (v_half.x > 0.0) {
        // 回転した画像: 縁を箱の SDF でぼかす（回転した矩形と同じ）。
        // v_half.y が負なら、拡大縮小・回転を含む変換を掛けた画像（距離を画面のピクセルに直す）。
        vec2 h = abs(v_half);
        vec2 q = abs(v_local) - h;
        float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0);
        if (v_half.y < 0.0) {
            vec2 sg = vec2(v_local.x < 0.0 ? -1.0 : 1.0, v_local.y < 0.0 ? -1.0 : 1.0);
            vec2 n = sg * (max(q.x, q.y) > 0.0 ? max(q, 0.0) : (q.x > q.y ? vec2(1.0, 0.0) : vec2(0.0, 1.0)));
            n /= max(length(n), 1e-6);
            d /= max(length(vec2(dot(n, dFdx(v_local)), dot(n, dFdy(v_local)))), 1e-6);
        }
        a = clamp(0.5 - d, 0.0, 1.0);
    }
    // テクスチャーは色にアルファを掛けてあるので、色合いも掛けた形にして掛ける。
    o_color = c * vec4(v_color.rgb * v_color.a, v_color.a) * a;
}
"#;

/// 描く頂点の形。ブレンドの係数も、テクスチャーの色にアルファを掛けてあるかで変わる。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    Shapes,
    Images,
}

struct Pass {
    program: glow::Program,
    u_res: glow::UniformLocation,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
}

pub struct Renderer {
    gl: glow::Context,
    shapes: Pass,
    images: Pass,
    /// いま設定してある頂点の形とブレンド。
    layout: Layout,
    blend: Blend,
    texture: Option<glow::Texture>,
}

/// 頂点の属性（場所の番号, 要素数, 型, 正規化するか, 先頭からのバイト数）。
type Attrib = (&'static str, i32, u32, bool, i32);

const SHAPE_ATTRIBS: &[Attrib] = &[
    ("a_pos", 2, glow::FLOAT, false, 0),
    ("a_local", 2, glow::FLOAT, false, 8),
    ("a_shape", 2, glow::FLOAT, false, 16),
    ("a_param", 4, glow::FLOAT, false, 24),
    ("a_color", 4, glow::UNSIGNED_BYTE, true, 40),
    ("a_color2", 4, glow::UNSIGNED_BYTE, true, 44),
];

const IMAGE_ATTRIBS: &[Attrib] = &[
    ("a_pos", 2, glow::FLOAT, false, 0),
    ("a_uv", 2, glow::FLOAT, false, 8),
    ("a_local", 2, glow::FLOAT, false, 16),
    ("a_half", 2, glow::FLOAT, false, 24),
    ("a_color", 4, glow::UNSIGNED_BYTE, true, 32),
];

/// プログラムと、頂点の形を覚えた VAO を作る。`ibo` は VAO ごとに結び付ける。
unsafe fn pass(
    gl: &glow::Context,
    vert: &str,
    frag: &str,
    attribs: &[Attrib],
    stride: usize,
    ibo: glow::Buffer,
) -> Result<Pass, String> {
    unsafe {
        let program = gl_program::build(
            gl,
            &[(glow::VERTEX_SHADER, vert), (glow::FRAGMENT_SHADER, frag)],
            |program| {
                for (i, a) in attribs.iter().enumerate() {
                    gl.bind_attrib_location(program, i as u32, a.0);
                }
            },
        )
        .map_err(|e| match e {
            ProgramError::Create(e) => e,
            ProgramError::Compile { log, .. } => format!("shader compile: {log}"),
            ProgramError::Link(log) => format!("shader link: {log}"),
        })?;
        let u_res = gl
            .get_uniform_location(program, "u_res")
            .ok_or("u_res not found")?;
        let vao = gl.create_vertex_array()?;
        gl.bind_vertex_array(Some(vao));
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ibo));
        let vbo = gl.create_buffer()?;
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
        for (i, &(_, size, ty, normalized, offset)) in attribs.iter().enumerate() {
            gl.enable_vertex_attrib_array(i as u32);
            gl.vertex_attrib_pointer_f32(i as u32, size, ty, normalized, stride as i32, offset);
        }
        gl.bind_vertex_array(None);
        Ok(Pass {
            program,
            u_res,
            vao,
            vbo,
        })
    }
}

impl Renderer {
    pub fn new(egl: &EglContext) -> Result<Self, String> {
        let gl = unsafe { glow::Context::from_loader_function(|s| egl.proc_address(s)) };
        Self::from_gl(gl)
    }

    /// current にしてあるコンテキストの `gl` で作る。
    pub fn from_gl(gl: glow::Context) -> Result<Self, String> {
        unsafe {
            // 四角形 1 つ = 頂点 4 つ = 三角形 2 つ。インデックスは固定なので最初に 1 回だけ送る。
            let mut indices = Vec::with_capacity(MAX_QUADS * 6);
            for q in 0..MAX_QUADS as u16 {
                let b = q * 4;
                indices.extend_from_slice(&[b, b + 1, b + 2, b + 2, b + 1, b + 3]);
            }
            let ibo = gl.create_buffer()?;
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ibo));
            gl.buffer_data_u8_slice(
                glow::ELEMENT_ARRAY_BUFFER,
                as_bytes(&indices),
                glow::STATIC_DRAW,
            );
            let shapes = pass(
                &gl,
                VERT,
                FRAG,
                SHAPE_ATTRIBS,
                std::mem::size_of::<Vertex>(),
                ibo,
            )?;
            let images = pass(
                &gl,
                IMAGE_VERT,
                IMAGE_FRAG,
                IMAGE_ATTRIBS,
                std::mem::size_of::<ImageVertex>(),
                ibo,
            )?;
            // u_tex はテクスチャーユニット 0（uniform の既定値）。
            gl.enable(glow::BLEND);
            gl.disable(glow::DEPTH_TEST);

            Ok(Self {
                gl,
                shapes,
                images,
                layout: Layout::Shapes,
                blend: Blend::Alpha,
                texture: None,
            })
        }
    }

    fn apply_blend(&self) {
        unsafe {
            // 画像のテクスチャーは色にアルファを掛けてあるので、色にはアルファを掛けずに足す。
            let src = match self.layout {
                Layout::Shapes => glow::SRC_ALPHA,
                Layout::Images => glow::ONE,
            };
            let dst = match self.blend {
                Blend::Alpha => glow::ONE_MINUS_SRC_ALPHA,
                Blend::Add => glow::ONE,
            };
            // フレームバッファーのアルファは 1 のまま保つ。アルファが減ると、コンポジターが
            // その部分を半透明として扱い、背面が透けてしまう。
            self.gl.blend_func_separate(src, dst, glow::ZERO, glow::ONE);
        }
    }

    fn pass(&self, layout: Layout) -> &Pass {
        match layout {
            Layout::Shapes => &self.shapes,
            Layout::Images => &self.images,
        }
    }

    /// 頂点の形とブレンドを切り替える。変わっていなければ何もしない。
    fn set_state(&mut self, layout: Layout, blend: Blend) {
        if layout != self.layout {
            self.layout = layout;
            let p = self.pass(layout);
            unsafe {
                self.gl.use_program(Some(p.program));
                self.gl.bind_vertex_array(Some(p.vao));
                self.gl.bind_buffer(glow::ARRAY_BUFFER, Some(p.vbo));
            }
        } else if blend == self.blend {
            return;
        }
        self.blend = blend;
        self.apply_blend();
    }

    pub fn gl(&self) -> &glow::Context {
        &self.gl
    }

    /// 1 フレームの描画を始める。GL の状態は出力間で共有されるので毎回設定し直す。
    /// `buffer` は描画するバッファーのピクセルサイズ、`screen` はスクリプトの座標系のサイズ。
    /// 両者が違うときは、座標が `screen` から `buffer` へ縮尺される。
    pub fn begin(&mut self, buffer: (u32, u32), screen: (u32, u32)) {
        unsafe {
            self.gl.viewport(0, 0, buffer.0 as i32, buffer.1 as i32);
            for p in [&self.images, &self.shapes] {
                self.gl.use_program(Some(p.program));
                self.gl
                    .uniform_2_f32(Some(&p.u_res), screen.0 as f32, screen.1 as f32);
            }
            self.gl.bind_vertex_array(Some(self.shapes.vao));
            self.gl
                .bind_buffer(glow::ARRAY_BUFFER, Some(self.shapes.vbo));
            self.gl.active_texture(glow::TEXTURE0);
        }
        self.layout = Layout::Shapes;
        self.blend = Blend::Alpha;
        self.texture = None;
        self.apply_blend();
    }

    pub fn clear(&mut self, r: f32, g: f32, b: f32) {
        unsafe {
            self.gl.clear_color(r, g, b, 1.0);
            self.gl.clear(glow::COLOR_BUFFER_BIT);
        }
    }

    /// スクリプトが積んだ描画命令を描く。画像をまだテクスチャーにしていなければ、ここで作る。
    /// テクスチャーを作れなかったときはエラーを返す（何も描かない）。
    ///
    /// `kept` があれば（`-- @keep`、#83）、そのテクスチャーに描いてから、いまつないである
    /// framebuffer へ写す。`clear` を呼ばなかったフレームは、テクスチャーに残った絵の上に描く。
    /// `kept` が無ければ、`clear` を呼ばなかったフレームは黒から描く。
    pub fn submit(
        &mut self,
        dl: &crate::script::DrawList,
        images: &crate::lua_images::Images,
        kept: Option<&KeptFrame>,
    ) -> Result<(), String> {
        let Some(k) = kept else {
            return self.draw_list(dl, images, true);
        };
        let (w, h) = (k.size().0 as i32, k.size().1 as i32);
        unsafe {
            let screen = self
                .gl
                .get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            self.gl
                .bind_framebuffer(glow::FRAMEBUFFER, Some(k.framebuffer()));
            let r = self.draw_list(dl, images, false);
            // エラーのときも、つなぎ直してから返す（呼んだ側が画面を黒で塗るため）。
            self.gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, screen);
            if r.is_ok() {
                self.gl.blit_framebuffer(
                    0,
                    0,
                    w,
                    h,
                    0,
                    0,
                    w,
                    h,
                    glow::COLOR_BUFFER_BIT,
                    glow::NEAREST,
                );
            }
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, screen);
            r
        }
    }

    /// 描画命令を、いまつないである framebuffer に描く。`clear` を呼ばなかったフレームは、
    /// `clear_black` なら黒で塗ってから、そうでなければ塗らずに描く。
    fn draw_list(
        &mut self,
        dl: &crate::script::DrawList,
        images: &crate::lua_images::Images,
        clear_black: bool,
    ) -> Result<(), String> {
        if dl.segments.iter().any(|s| s.kind != Kind::Shapes) {
            images.upload(&self.gl)?;
        }
        match dl.clear {
            Some([r, g, b]) => self.clear(r, g, b),
            None if clear_black => self.clear(0.0, 0.0, 0.0),
            None => {}
        }
        for s in &dl.segments {
            match s.kind {
                Kind::Shapes => {
                    self.set_state(Layout::Shapes, s.blend);
                    self.draw_quads(&dl.batch.vertices[s.start * 4..(s.start + s.quads) * 4]);
                }
                Kind::Image(i) => {
                    let tex = images
                        .texture(i as usize)
                        .ok_or("internal: bad image index")?;
                    self.set_state(Layout::Images, s.blend);
                    if self.texture != Some(tex) {
                        self.texture = Some(tex);
                        unsafe { self.gl.bind_texture(glow::TEXTURE_2D, Some(tex)) };
                    }
                    self.draw_quads(&dl.images[s.start * 4..(s.start + s.quads) * 4]);
                }
            }
        }
        Ok(())
    }

    /// 四角形を、MAX_QUADS 個ずつに分けて描く。
    fn draw_quads<T: Copy>(&self, vertices: &[T]) {
        for chunk in vertices.chunks(MAX_QUADS * 4) {
            unsafe {
                self.gl.buffer_data_u8_slice(
                    glow::ARRAY_BUFFER,
                    as_bytes(chunk),
                    glow::STREAM_DRAW,
                );
                self.gl.draw_elements(
                    glow::TRIANGLES,
                    (chunk.len() / 4 * 6) as i32,
                    glow::UNSIGNED_SHORT,
                    0,
                );
            }
        }
    }

    /// 開発用: 現在のフレームバッファーを PPM で書き出す。
    #[cfg(debug_assertions)]
    pub fn dump_ppm(&self, width: u32, height: u32, path: &str) -> std::io::Result<()> {
        let mut px = vec![0u8; (width * height * 4) as usize];
        unsafe {
            self.gl.read_pixels(
                0,
                0,
                width as i32,
                height as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut px)),
            );
        }
        let mut out = format!("P6 {width} {height} 255\n").into_bytes();
        for y in (0..height).rev() {
            for x in 0..width {
                let i = ((y * width + x) * 4) as usize;
                out.extend_from_slice(&px[i..i + 3]);
            }
        }
        std::fs::write(path, out)?;
        // アルファの確認用に、不透明でない画素の数を書き出す。
        let translucent = px.as_chunks::<4>().0.iter().filter(|p| p[3] != 255).count();
        std::fs::write(format!("{path}.alpha"), format!("{translucent}\n"))
    }
}

fn as_bytes<T: Copy>(s: &[T]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(s.as_ptr().cast(), std::mem::size_of_val(s)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertex_is_48_bytes() {
        assert_eq!(std::mem::size_of::<Vertex>(), 48);
    }

    #[test]
    fn image_vertex_is_36_bytes() {
        assert_eq!(std::mem::size_of::<ImageVertex>(), 36);
    }

    #[test]
    fn line_quad_covers_capsule() {
        let mut b = Batch::default();
        b.line(10.0, 10.0, 20.0, 10.0, 2.0);
        assert_eq!(b.quads(), 1);
        let v = &b.vertices;
        // 半幅 1 + AA 2px 分だけ外側に広がる。
        assert_eq!(v[0].pos, [8.0, 8.0]);
        assert_eq!(v[3].pos, [22.0, 12.0]);
        assert_eq!(v[0].shape, [10.0, 1.0]);
        assert_eq!(v[1].local, [12.0, -2.0]);
    }

    #[test]
    fn degenerate_line_becomes_circle() {
        let mut b = Batch::default();
        b.line(5.0, 5.0, 5.0, 5.0, 4.0);
        assert_eq!(b.vertices[0].shape, [0.0, 2.0]);
    }

    #[test]
    fn rotated_rect_quad_covers_box() {
        let mut b = Batch::default();
        b.rotated_rect(10.0, 20.0, 40.0, 20.0, 0.0);
        assert_eq!(b.quads(), 1);
        let v = &b.vertices;
        // 中心 (30, 30)、半分の大きさ (20, 10) に、AA の 1px を足して広げる。
        assert_eq!(v[0].pos, [9.0, 19.0]);
        assert_eq!(v[3].pos, [51.0, 41.0]);
        assert_eq!(v[0].local, [-21.0, -11.0]);
        assert_eq!(v[0].shape, [20.0, 10.0]);
        assert_eq!(v[0].param[1], KIND_BOX);
    }

    #[test]
    fn rotated_rect_turns_clockwise_on_screen_around_its_center() {
        let mut b = Batch::default();
        b.rotated_rect(10.0, 20.0, 40.0, 20.0, std::f32::consts::FRAC_PI_2);
        // 左上の角（ローカル (-21, -11)）は、y が下向きの画面で時計回りに 90 度回ると右上へ行く。
        let p = b.vertices[0].pos;
        assert!(
            (p[0] - 41.0).abs() < 1e-4 && (p[1] - 9.0).abs() < 1e-4,
            "{p:?}"
        );
    }

    #[test]
    fn rotated_rect_with_negative_size_uses_the_same_box() {
        let mut a = Batch::default();
        a.rotated_rect(10.0, 20.0, 40.0, 20.0, 0.3);
        let mut b = Batch::default();
        b.rotated_rect(50.0, 40.0, -40.0, -20.0, 0.3);
        assert_eq!(a.vertices, b.vertices);
    }

    #[test]
    fn rotated_rect_with_empty_or_nan_size_draws_nothing() {
        let mut b = Batch::default();
        b.rotated_rect(0.0, 0.0, 0.0, 5.0, 1.0);
        b.rotated_rect(0.0, 0.0, 5.0, f32::NAN, 1.0);
        assert_eq!(b.quads(), 0);
    }

    #[test]
    fn color_clamps() {
        assert_eq!(color_u8(-1.0, 0.5, 2.0, 1.0), [0, 128, 255, 255]);
    }
}
