//! 楕円・円弧・三角形・凸多角形・グラデーションの描画関数のテスト（#84）。

use super::*;
use crate::render::{KIND_ARC, KIND_ELLIPSE, KIND_POLYGON, KIND_RADIAL};

fn run(src: &str) -> Result<Script, String> {
    Script::from_source(src, "test", "TEST-1", 1, (800, 600))
}

/// `body` を draw の中で 1 回描いた頂点。
fn draw(body: &str) -> Result<Vec<Vertex>, String> {
    let s = run(&format!("function draw() {body} end"))?;
    s.frame(0.0).map(|dl| dl.batch.vertices.clone())
}

fn quads(body: &str) -> usize {
    draw(body).unwrap().len() / 4
}

fn err(body: &str) -> String {
    draw(body).err().unwrap()
}

#[test]
fn polygon_is_split_into_n_minus_2_triangles() {
    assert_eq!(quads("triangle(0, 0, 10, 0, 0, 10)"), 1);
    assert_eq!(quads("polygon(0, 0, 10, 0, 0, 10)"), 1);
    assert_eq!(quads("polygon(0, 0, 10, 0, 10, 10, 0, 10)"), 2);
    // 正 1024 角形は 1022 個。頂点の多い多角形は unpack で渡せる。
    assert_eq!(quads(&regular(1024, "polygon(unpack(t))")), 1022);
}

/// 正 n 角形の座標を t に入れてから `then` を実行する。
fn regular(n: usize, then: &str) -> String {
    format!(
        "local t = {{}} for i = 0, {n} - 1 do local a = i / {n} * 2 * math.pi \
         t[#t + 1] = 400 + 200 * math.cos(a) t[#t + 1] = 300 + 200 * math.sin(a) end {then}"
    )
}

#[test]
fn triangle_is_one_quad_with_the_fourth_vertex_on_the_third() {
    let v = draw("triangle(10, 10, 60, 20, 30, 70)").unwrap();
    assert_eq!(v.len(), 4);
    assert_eq!(v[2].pos, v[3].pos);
    assert!(v.iter().all(|v| v.param[1] == KIND_POLYGON));
    // 広げた頂点では、隣り合う 2 辺までの距離がどちらも AA_PAD（1）になる。
    // 頂点 0 は辺 2（頂点 2 → 0）と辺 0 に挟まれる。距離は local = (辺 2, 辺 0)。
    assert!((v[0].local[0] - 1.0).abs() < 1e-4, "{:?}", v[0]);
    assert!((v[0].local[1] - 1.0).abs() < 1e-4, "{:?}", v[0]);
}

#[test]
fn polygon_vertices_are_shared_between_the_fan_triangles() {
    let v = draw("polygon(400, 300, 450, 310, 470, 360, 430, 400, 390, 350)").unwrap();
    // 3 つの三角形が、広げた頂点 0 と、隣の三角形の頂点を共有する（隙間も重なりもない）。
    assert_eq!(v.len(), 12);
    assert_eq!(v[0].pos, v[4].pos);
    assert_eq!(v[4].pos, v[8].pos);
    assert_eq!(v[2].pos, v[5].pos);
    assert_eq!(v[6].pos, v[9].pos);
}

#[test]
fn polygon_argument_errors() {
    for (body, msg) in [
        (
            "polygon(0, 0, 1, 0, 0)",
            "test:1: polygon: odd number of coordinates",
        ),
        (
            "polygon(0, 0, 1, 0)",
            "test:1: polygon: at least 3 vertices expected, got 2",
        ),
        (
            "polygon()",
            "test:1: polygon: at least 3 vertices expected, got 0",
        ),
        (
            "polygon(0, 0, 1, nil, 0, 1)",
            "test:1: polygon: number expected, got nil",
        ),
        (
            "polygon(0, 0, 1, 'a', 0, 1)",
            "test:1: polygon: number expected, got string",
        ),
        (
            "triangle(0, 0, 1, 0, 0)",
            "test:1: triangle: number expected, got nil",
        ),
    ] {
        let e = err(body);
        assert!(e.contains(msg), "{body}: {e}");
    }
    let e = err(&regular(1025, "polygon(unpack(t))"));
    assert!(e.contains("polygon: too many vertices (max 1024)"), "{e}");
    // 後ろに付いた nil は数えない。
    assert_eq!(quads("polygon(0, 0, 10, 0, 0, 10, nil, nil)"), 1);
}

#[test]
fn degenerate_or_nan_shapes_draw_nothing() {
    for body in [
        "triangle(0, 0, 10, 10, 20, 20)",
        "triangle(0, 0, 0, 0, 0, 0)",
        "triangle(0, 0, 10, 0, 0/0, 10)",
        "polygon(0, 0, 10, 0, 10, 0, 0, 0)",
        "ellipse(10, 10, 0, 5)",
        "ellipse(10, 10, 5, -1)",
        "ellipse(10, 10, 0/0, 5)",
        "arc(10, 10, 5, 0/0, 1)",
        "arc(10, 10, 5, 0, 0/0)",
    ] {
        assert_eq!(quads(body), 0, "{body}");
    }
    // 重なった頂点は 1 つにまとめる。
    assert_eq!(quads("polygon(0, 0, 10, 0, 10, 0, 0, 10, 0, 0)"), 1);
}

#[test]
fn ellipse_and_arc_kinds_and_values() {
    let v = draw("ellipse(100, 100, 30, 10)").unwrap();
    assert!(
        v.iter()
            .all(|v| v.param[1] == KIND_ELLIPSE && v.shape == [30.0, 10.0])
    );
    // angle を省くのは 0 と同じ。
    assert_eq!(v, draw("ellipse(100, 100, 30, 10, 0)").unwrap());

    // 太さの既定は 1。sweep の符号を変えて start をずらしても同じ弧。
    let a = draw("arc(100, 100, 50, 0, 1)").unwrap();
    assert!(
        a.iter()
            .all(|v| v.param[1] == KIND_ARC && v.shape == [50.0, 0.5])
    );
    assert!((a[0].param[0] - 0.5).abs() < 1e-6);
    let b = draw("arc(100, 100, 50, 1, -1)").unwrap();
    for (a, b) in a.iter().zip(&b) {
        assert!((a.pos[0] - b.pos[0]).abs() < 1e-3 && (a.pos[1] - b.pos[1]).abs() < 1e-3);
    }
    // 2π 以上は輪（角度の幅の半分が π）。
    let r = draw("arc(100, 100, 50, 0, 10)").unwrap();
    assert!((r[0].param[0] - std::f32::consts::PI).abs() < 1e-6);
}

#[test]
fn linear_gradient_sets_t_from_the_position() {
    let v =
        draw("color(1, 0, 0) gradient(0, 0, 100, 0, 0, 0, 1, 0.5) rect(0, 0, 100, 10)").unwrap();
    assert_eq!(v[0].color, [255, 0, 0, 255]);
    assert_eq!(v[0].color2, [0, 0, 255, 128]);
    let t: Vec<f32> = v.iter().map(|v| v.param[2]).collect();
    assert_eq!(t, [0.0, 1.0, 0.0, 1.0]);
    assert!(
        v.iter()
            .all(|v| v.param[3] == 0.0 && v.param[1] < KIND_RADIAL)
    );
}

#[test]
fn radial_gradient_sets_the_scaled_offset() {
    let v = draw("radial(100, 100, 50, 0, 0, 0) circle(100, 100, 49)").unwrap();
    // 円の四角形の角 (50, 50) は、中心から (-50, -50)、半径で割って (-1, -1)。
    assert_eq!(v[0].pos, [50.0, 50.0]);
    assert_eq!([v[0].param[2], v[0].param[3]], [-1.0, -1.0]);
    assert!(v.iter().all(|v| v.param[1] == KIND_RADIAL));
    assert_eq!(v[0].color, [255; 4]);
    assert_eq!(v[0].color2, [0, 0, 0, 255]);
}

#[test]
fn color_and_the_next_frame_reset_the_gradient() {
    let v = draw("gradient(0, 0, 10, 0, 0, 0, 0) circle(0, 0, 1) color(0, 1, 0) circle(0, 0, 1)")
        .unwrap();
    assert_ne!(v[0].color2, v[0].color);
    assert!(
        v[4..]
            .iter()
            .all(|v| v.color2 == v.color && v.param[2] == 0.0)
    );

    let s = run("local first = true
         function draw()
           if first then radial(0, 0, 10, 0, 0, 0) first = false end
           circle(5, 5, 1)
         end")
    .unwrap();
    assert_eq!(
        s.frame(0.0).unwrap().batch.vertices[0].param[1],
        KIND_RADIAL
    );
    let v = s.frame(0.0).unwrap().batch.vertices.clone();
    assert!(v.iter().all(|v| v.param[1] == 0.0 && v.color2 == v.color));
}

#[test]
fn degenerate_gradients_paint_the_end_color() {
    for body in [
        "gradient(5, 5, 5, 5, 0, 1, 0)",
        "gradient(0/0, 5, 10, 5, 0, 1, 0)",
        "radial(5, 5, 0, 0, 1, 0)",
        "radial(5, 5, -3, 0, 1, 0)",
    ] {
        let v = draw(&format!("color(1, 0, 0) {body} circle(5, 5, 2)")).unwrap();
        assert!(
            v.iter()
                .all(|v| v.color == [0, 255, 0, 255] && v.color2 == v.color && v.param[2] == 0.0),
            "{body}: {v:?}"
        );
    }
}

#[test]
fn polygons_count_toward_the_shape_limit() {
    // 円で上限の手前まで埋めてから、8 角形（6 個と数える）を描く。ちょうど上限なら描け、1 つ超えるとエラー。
    let octagon = "polygon(0, 0, 5, -2, 10, 0, 12, 5, 10, 10, 5, 12, 0, 10, -2, 5)";
    let draw = |circles: usize| {
        let s = run(&format!(
            "function draw() for i = 1, {circles} do circle(0, 0, 1) end {octagon} end"
        ))
        .unwrap();
        s.relax_frame_budget();
        s.frame(0.0).map(|dl| dl.quads())
    };
    assert_eq!(draw(MAX_FRAME_QUADS - 6), Ok(MAX_FRAME_QUADS));
    let e = draw(MAX_FRAME_QUADS - 5).err().unwrap();
    assert!(e.contains("too many shapes"), "{e}");
}

/// GPU で描いて確かめるテスト。EGL の surfaceless のディスプレイ（Mesa）が使えなければ、何もせずに通す。
pub(super) mod gpu {
    use super::*;
    use crate::gpu_test;
    use crate::render::Renderer;

    pub(crate) const W: u32 = 200;
    pub(crate) const H: u32 = 200;

    /// 壁紙 `src` の 1 フレーム目を W×H に描き、画面の左上を原点とした RGBA を返す。
    pub(crate) fn render(src: &str) -> Option<Vec<[u8; 4]>> {
        let Some((egl, gl)) = gpu_test::context() else {
            eprintln!("skipped: no surfaceless EGL display");
            return None;
        };
        let rgl = unsafe {
            glow::Context::from_loader_function(|s| {
                egl.get_proc_address(s)
                    .map_or(std::ptr::null(), |f| f as *const std::ffi::c_void)
            })
        };
        let mut renderer = Renderer::from_gl(rgl).unwrap();
        let s = Script::from_source(src, "test", "TEST-1", 1, (W, H)).unwrap();
        let dl = s.frame(0.0).unwrap();
        let out = gpu_test::render(&gl, (W, H), || {
            renderer.begin((W, H), (W, H));
            renderer.submit(&dl, s.images(), None).unwrap();
        });
        let px = out.as_chunks::<4>().0;
        // 行 0 が下端なので、上下を入れ替える。
        Some(
            (0..H)
                .flat_map(|y| (0..W).map(move |x| (x, y)))
                .map(|(x, y)| px[((H - 1 - y) * W + x) as usize])
                .collect(),
        )
    }

    pub(crate) fn at(img: &[[u8; 4]], x: u32, y: u32) -> [u8; 4] {
        img[(y * W + x) as usize]
    }

    /// 画素 (x, y) の中心が、画面の点 (px, py) から角度 a（画面上で時計回り）の向きに r 離れた所。
    fn polar(cx: f32, cy: f32, r: f32, a: f32) -> (u32, u32) {
        ((cx + r * a.cos()) as u32, (cy + r * a.sin()) as u32)
    }

    /// 半透明の凸多角形を描いても、扇形の対角線に沿って色の濃さが変わらない（1 回だけ塗られる）。
    /// 縁から 2px より内側の画素は、すべて同じ値になる。
    #[test]
    fn translucent_polygon_has_no_seams_along_the_diagonals() {
        let n = 12;
        let Some(img) = render(&format!(
            "function draw() color(1, 1, 1, 0.5) {} end",
            regular_at(n, 100.0, 100.0, 90.0)
        )) else {
            return;
        };
        let inner = 90.0 * (std::f32::consts::PI / n as f32).cos() - 2.0;
        let mut values = std::collections::BTreeSet::new();
        for y in 0..H {
            for x in 0..W {
                let (dx, dy) = (x as f32 + 0.5 - 100.0, y as f32 + 0.5 - 100.0);
                if (dx * dx + dy * dy).sqrt() < inner {
                    values.insert(at(&img, x, y)[0]);
                }
            }
        }
        assert_eq!(values.len(), 1, "{values:?}");
        assert!((127..=129).contains(values.first().unwrap()), "{values:?}");
    }

    fn regular_at(n: usize, cx: f32, cy: f32, r: f32) -> String {
        let pts: Vec<String> = (0..n)
            .map(|i| {
                let a = i as f32 / n as f32 * std::f32::consts::TAU + 0.1;
                format!("{}, {}", cx + r * a.cos(), cy + r * a.sin())
            })
            .collect();
        format!("polygon({})", pts.join(", "))
    }

    #[test]
    fn triangle_edges_are_antialiased() {
        // 辺が斜めの三角形。辺のすぐ内側は塗られ、すぐ外側は塗られず、辺の上は中間の値になる。
        let Some(img) = render("function draw() triangle(20, 20, 180, 60, 60, 180) end") else {
            return;
        };
        assert_eq!(at(&img, 70, 70)[0], 255);
        assert_eq!(at(&img, 10, 100)[0], 0);
        assert_eq!(at(&img, 190, 190)[0], 0);
        // 辺 (20, 20) → (180, 60) の上の点を少しずつずらすと、中間の値の画素がある。
        let partial = (20..180)
            .map(|x| {
                let y = 20.0 + (x as f32 - 20.0) * 0.25;
                at(&img, x, y as u32)[0]
            })
            .filter(|&v| v > 10 && v < 245)
            .count();
        assert!(partial > 20, "{partial}");
    }

    /// 鋭い角の近くでも、辺の外側のアンチエイリアスが欠けない。
    /// 細い三角形の先端の近く（幅 1px 未満）も、幅に見合う薄さで描かれる。
    #[test]
    fn sharp_corners_keep_their_antialiasing() {
        // 底辺の幅 4px、高さ 180px。y = 20 の行の幅は約 0.23px、y = 35 では約 0.57px。
        let Some(img) = render("function draw() triangle(98, 190, 102, 190, 100, 10) end") else {
            return;
        };
        for y in [20, 35] {
            let width = 4.0 * (y as f32 + 0.5 - 10.0) / 180.0;
            let sum: u32 = (90..110).map(|x| at(&img, x, y)[0] as u32).sum();
            let expected = width * 255.0;
            assert!(
                (sum as f32 - expected).abs() < 0.12 * 255.0,
                "y = {y}: sum {sum}, expected about {expected}"
            );
        }
    }

    #[test]
    fn ellipse_has_its_radii_and_turns() {
        let Some(img) = render("function draw() ellipse(100, 100, 80, 30) end") else {
            return;
        };
        assert_eq!(at(&img, 100 + 76, 100)[0], 255);
        assert_eq!(at(&img, 100 + 83, 100)[0], 0);
        assert_eq!(at(&img, 100, 100 + 26)[0], 255);
        assert_eq!(at(&img, 100, 100 + 33)[0], 0);
        assert_eq!(at(&img, 100, 100)[0], 255);
        let Some(img) = render("function draw() ellipse(100, 100, 80, 30, math.pi / 2) end") else {
            return;
        };
        assert_eq!(at(&img, 100 + 33, 100)[0], 0);
        assert_eq!(at(&img, 100, 100 + 76)[0], 255);
    }

    #[test]
    fn arc_covers_its_angles_only() {
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
        let lit = |img: &[[u8; 4]], a: f32| {
            let (x, y) = polar(100.0, 100.0, 60.0, a);
            at(img, x, y)[0]
        };
        // 0 から π/2（画面上で時計回り、右から下へ）。
        let Some(img) = render("function draw() arc(100, 100, 60, 0, math.pi / 2, 8) end") else {
            return;
        };
        assert_eq!(lit(&img, FRAC_PI_4), 255);
        assert_eq!(lit(&img, -FRAC_PI_4), 0);
        assert_eq!(lit(&img, PI), 0);
        assert_eq!(at(&img, 100, 100)[0], 0);
        // 端は丸い: 0 の端から少し反時計回りの、太さの半分以内は塗られる。
        assert_eq!(at(&img, 160, 98)[0], 255);
        // 負の sweep は反対向き。
        let Some(img) = render("function draw() arc(100, 100, 60, 0, -math.pi / 2, 8) end") else {
            return;
        };
        assert_eq!(lit(&img, -FRAC_PI_4), 255);
        assert_eq!(lit(&img, FRAC_PI_4), 0);
        // 2π 以上は輪。
        let Some(img) = render("function draw() arc(100, 100, 60, 1, 7, 8) end") else {
            return;
        };
        for a in [0.0, FRAC_PI_2, PI, -FRAC_PI_2, 2.5] {
            assert_eq!(lit(&img, a), 255, "{a}");
        }
        assert_eq!(at(&img, 100, 100)[0], 0);
    }

    #[test]
    fn linear_gradient_is_clamped_outside_its_ends() {
        let Some(img) = render(
            "function draw() color(1, 0, 0) gradient(50, 0, 150, 0, 0, 0, 1) rect(0, 0, 200, 20) end",
        ) else {
            return;
        };
        assert_eq!(at(&img, 10, 10), [255, 0, 0, 255]);
        assert_eq!(at(&img, 190, 10), [0, 0, 255, 255]);
        let mid = at(&img, 100, 10);
        assert!(
            (120..=135).contains(&mid[0]) && (120..=135).contains(&mid[2]),
            "{mid:?}"
        );
    }

    #[test]
    fn radial_gradient_goes_from_the_center_to_the_radius() {
        let Some(img) = render(
            "function draw() color(1, 1, 1) radial(100, 100, 50, 0, 0, 0) rect(0, 0, 200, 200) end",
        ) else {
            return;
        };
        assert!(at(&img, 100, 100)[0] >= 250);
        assert_eq!(at(&img, 100 + 70, 100)[0], 0);
        let half = at(&img, 125, 100)[0];
        assert!((120..=135).contains(&half), "{half}");
    }

    /// 透明へ向かうグラデーションは、色にアルファを掛けた形で混ぜるので、暗い色が混ざらない。
    #[test]
    fn gradient_to_transparent_does_not_darken() {
        let Some(img) = render(
            "function draw() clear(1, 0, 0) color(1, 1, 1, 1) gradient(0, 0, 200, 0, 0, 0, 0, 0) \
             rect(0, 0, 200, 20) end",
        ) else {
            return;
        };
        // 真ん中は白の半透明を赤に重ねた色（255, 128, 128）。黒が混ざると (191, 64, 64) になる。
        let mid = at(&img, 100, 10);
        assert!(mid[0] >= 250 && (120..=136).contains(&mid[1]), "{mid:?}");
    }
}
