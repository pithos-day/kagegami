//! 座標変換（translate・rotate・scale・origin・push・pop・transformPoint・inverseTransformPoint）のテスト（#85）。

use super::*;
use crate::render::{KIND_BOX, KIND_CAPSULE, KIND_POLYGON, KIND_RADIAL, KIND_TRANSFORMED};

fn run(src: &str) -> Result<Script, String> {
    Script::from_source(src, "test", "TEST-1", 1, (800, 600))
}

/// `body` を draw の中で 1 回描いた頂点。
fn draw(body: &str) -> Result<Vec<Vertex>, String> {
    let s = run(&format!("function draw() {body} end"))?;
    s.frame(0.0).map(|dl| dl.batch.vertices.clone())
}

/// 画像 "a"（30×40）を指定した壁紙。
fn run_images(src: &str) -> Script {
    use crate::directive::Sampler;
    use crate::image::Image;
    let img = Image {
        width: 30,
        height: 40,
        rgba: vec![255; 30 * 40 * 4],
    };
    let sampler = Sampler {
        vflip: false,
        ..Default::default()
    };
    let images = Images::from_images(vec![("a", sampler, img)]);
    Script::with_images(
        src,
        "test",
        "TEST-1",
        1,
        (800, 600),
        Rc::new(images),
        Some(crate::cli::DEFAULT_MEMORY_LIMIT),
    )
    .unwrap()
}

fn err(body: &str) -> String {
    draw(body).err().unwrap()
}

/// `expr` を draw の中で評価した値（数の並び）。
fn eval(body: &str, expr: &str) -> Vec<f64> {
    let s = run(&format!("function draw() {body} result = {{ {expr} }} end")).unwrap();
    s.frame(0.0).unwrap();
    let t: mlua::Table = s.lua.globals().get("result").unwrap();
    t.sequence_values::<f64>().map(|v| v.unwrap()).collect()
}

fn close(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9)
}

#[test]
fn composition_order_matches_love() {
    // 後から呼んだものが先に点に掛かる: (10, 0) を 90 度回して (0, 10)、それを (100, 0) ずらす。
    let p = eval(
        "translate(100, 0) rotate(math.pi / 2)",
        "transformPoint(10, 0)",
    );
    assert!(close(&p, &[100.0, 10.0]), "{p:?}");
    let p = eval("scale(2) translate(10, 0)", "transformPoint(0, 0)");
    assert!(close(&p, &[20.0, 0.0]), "{p:?}");
    let p = eval("scale(2, 3)", "transformPoint(1, 1)");
    assert!(close(&p, &[2.0, 3.0]), "{p:?}");
}

#[test]
fn inverse_transform_point_undoes_transform_point() {
    let p = eval(
        "translate(30, -5) rotate(0.7) scale(2, 0.5)",
        "inverseTransformPoint(transformPoint(12, 34))",
    );
    assert!(
        (p[0] - 12.0).abs() < 1e-9 && (p[1] - 34.0).abs() < 1e-9,
        "{p:?}"
    );
    let e = err("scale(0, 1) inverseTransformPoint(1, 1)");
    assert!(
        e.contains("test:1: inverseTransformPoint: the transform is not invertible"),
        "{e}"
    );
}

#[test]
fn push_pop_and_origin_restore_the_transform() {
    let p = eval(
        "translate(5, 5) push() rotate(1) scale(3) pop()",
        "transformPoint(1, 2)",
    );
    assert!(close(&p, &[6.0, 7.0]), "{p:?}");
    let p = eval("translate(5, 5) push() origin()", "transformPoint(1, 2)");
    assert!(close(&p, &[1.0, 2.0]), "{p:?}");
}

#[test]
fn push_depth_is_limited_and_pop_needs_a_push() {
    assert!(draw("for i = 1, 128 do push() end").is_ok());
    let e = err("for i = 1, 129 do push() end");
    assert!(
        e.contains("push: too many pushes without pop (max 128)"),
        "{e}"
    );
    let e = err("pop()");
    assert!(e.contains("test:1: pop: no matching push"), "{e}");
    let e = err("push() pop() pop()");
    assert!(e.contains("pop: no matching push"), "{e}");
}

#[test]
fn transform_and_stack_are_reset_every_frame() {
    // pop し忘れても、フレームの始めに戻るので、上限に届かない。変換も積み重ならない。
    let s = run("function draw() push() translate(10, 0) circle(0, 0, 1) end").unwrap();
    for _ in 0..200 {
        let v = s.frame(0.0).unwrap().batch.vertices.clone();
        assert_eq!(v[0].pos, [8.0, -2.0]);
    }
}

#[test]
fn bad_arguments_are_errors() {
    for (body, msg) in [
        (
            "translate(0/0, 0)",
            "test:1: translate: finite number expected, got nan",
        ),
        (
            "translate(1, 1/0)",
            "test:1: translate: finite number expected, got infinity",
        ),
        (
            "rotate(-1/0)",
            "test:1: rotate: finite number expected, got infinity",
        ),
        (
            "scale(1, 0/0)",
            "test:1: scale: finite number expected, got nan",
        ),
        ("scale('a')", "test:1: scale: number expected, got string"),
        (
            "translate(1)",
            "test:1: translate: number expected, got nil",
        ),
        ("rotate(1, 2)", "test:1: rotate: too many arguments (max 1)"),
        ("push(1)", "test:1: push: too many arguments (max 0)"),
        ("origin(1)", "test:1: origin: too many arguments (max 0)"),
        (
            "transformPoint(1)",
            "test:1: transformPoint: number expected, got nil",
        ),
    ] {
        let e = err(body);
        assert!(e.contains(msg), "{body}: {e}");
    }
    // 後ろに付いた nil は数えない。sy を省くのと nil は同じ。
    assert!(draw("scale(2, nil) translate(1, 2, nil) push(nil) pop()").is_ok());
}

#[test]
fn singular_transform_draws_nothing() {
    let body = "circle(10, 10, 5) line(0, 0, 10, 10) rect(0, 0, 5, 5) rect(0, 0, 5, 5, 1) \
                ellipse(5, 5, 3, 2) arc(5, 5, 3, 0, 1) triangle(0, 0, 9, 0, 0, 9) \
                polygon(0, 0, 9, 0, 9, 9, 0, 9)";
    assert!(draw(&format!("scale(0, 1) {body}")).unwrap().is_empty());
    assert!(
        draw(&format!("scale(1, 0) rotate(1) {body}"))
            .unwrap()
            .is_empty()
    );
    // 合成して値が有限でなくなった変換も描かない。
    assert!(
        draw(&format!("scale(1e200) scale(1e200) {body}"))
            .unwrap()
            .is_empty()
    );
    // 戻せば描く。
    assert_eq!(
        draw("push() scale(0) pop() circle(1, 1, 1)").unwrap().len(),
        4
    );
}

#[test]
fn clear_is_not_transformed() {
    let s = run("function draw() translate(10, 10) scale(0) clear(0.5, 0.25, 1) end").unwrap();
    assert_eq!(s.frame(0.0).unwrap().clear, Some([0.5, 0.25, 1.0]));
}

#[test]
fn translate_moves_vertices_without_changing_the_shape() {
    let a = draw("circle(10, 20, 5)").unwrap();
    let b = draw("translate(100, 50) circle(10, 20, 5)").unwrap();
    for (a, b) in a.iter().zip(&b) {
        assert_eq!(b.pos, [a.pos[0] + 100.0, a.pos[1] + 50.0]);
        assert_eq!((b.local, b.shape, b.param), (a.local, a.shape, a.param));
    }
}

#[test]
fn scaled_shapes_keep_local_coordinates_and_pad_one_screen_pixel() {
    // scale(2) の円: ローカル座標の AA の幅は 0.5 で、画面では 1 ピクセル。
    let v = draw("scale(2) circle(10, 20, 5)").unwrap();
    assert_eq!(v[0].local, [-5.5, -5.5]);
    assert_eq!(v[0].pos, [9.0, 29.0]);
    assert_eq!(v[0].shape, [0.0, 5.0]);
    assert_eq!(v[0].param[1], KIND_CAPSULE + KIND_TRANSFORMED);
    // 縦横で違う倍率なら、小さい方の倍率で広げる。
    let v = draw("scale(4, 0.5) circle(0, 0, 1)").unwrap();
    assert_eq!(v[0].local, [-3.0, -3.0]);
    assert_eq!(v[0].pos, [-12.0, -1.5]);
}

#[test]
fn rect_and_image_get_antialiasing_under_rotate_even_at_zero() {
    // rotate を呼べば、値が 0 でも、angle を渡さない rect を回転した矩形として描く。
    let v = draw("rotate(0) rect(10, 20, 30, 40)").unwrap();
    assert!(v.iter().all(|v| v.param[1] == KIND_BOX), "{v:?}");
    let plain = draw("rect(10, 20, 30, 40)").unwrap();
    assert!(plain.iter().all(|v| v.param[1] == KIND_CAPSULE));
    // 平行移動・拡大縮小だけなら今までどおり。pop や origin で rotate の前に戻ると、AA も付けない。
    for body in [
        "translate(5, 5) scale(2) rect(10, 20, 30, 40)",
        "push() rotate(1) pop() rect(10, 20, 30, 40)",
        "rotate(1) origin() rect(10, 20, 30, 40)",
    ] {
        let v = draw(body).unwrap();
        assert!(
            v.iter().all(
                |v| v.param[1] == KIND_CAPSULE || v.param[1] == KIND_CAPSULE + KIND_TRANSFORMED
            ),
            "{body}: {v:?}"
        );
        assert_eq!(v[0].local, [0.0, 0.0], "{body}");
    }

    let img = |body: &str| {
        let src = format!("function draw() {body} end");
        let s = run_images(&src);
        s.frame(0.0).unwrap().images.clone()
    };
    // angle を渡さない画像も、rotate の下では回転した画像（half が正）になる。
    assert!(img("image('a', 0, 0)").iter().all(|v| v.half == [0.0, 0.0]));
    let v = img("rotate(0) image('a', 0, 0)");
    assert!(v.iter().all(|v| v.half == [15.0, 20.0]), "{v:?}");
    // 拡大縮小を含む変換の下では、half の y を負にする（AA の幅を画面のピクセルに直す）。
    let v = img("rotate(0.5) scale(2) image('a', 0, 0)");
    assert!(v.iter().all(|v| v.half == [15.0, -20.0]), "{v:?}");
}

#[test]
fn polygons_are_transformed_before_they_are_drawn() {
    let a = draw("translate(50, 10) scale(2, 3) polygon(0, 0, 10, 0, 10, 10, 0, 10)").unwrap();
    let b = draw("polygon(50, 10, 70, 10, 70, 40, 50, 40)").unwrap();
    assert_eq!(a, b);
    assert!(a.iter().all(|v| v.param[1] == KIND_POLYGON));
    let a = draw("translate(50, 10) rotate(0.3) triangle(0, 0, 10, 0, 0, 10)").unwrap();
    let p = |x: f64, y: f64| {
        let (s, c) = 0.3f64.sin_cos();
        format!("{}, {}", 50.0 + x * c - y * s, 10.0 + x * s + y * c)
    };
    let b = draw(&format!(
        "triangle({}, {}, {})",
        p(0.0, 0.0),
        p(10.0, 0.0),
        p(0.0, 10.0)
    ))
    .unwrap();
    for (a, b) in a.iter().zip(&b) {
        assert!((a.pos[0] - b.pos[0]).abs() < 1e-3 && (a.pos[1] - b.pos[1]).abs() < 1e-3);
    }
}

#[test]
fn gradient_uses_the_transform_when_it_is_called() {
    // 呼んだときの変換で (0, 0)〜(10, 0) は画面の (100, 0)〜(120, 0)。後の変換は効かない。
    let v = draw(
        "push() translate(100, 0) scale(2) gradient(0, 0, 10, 0, 0, 0, 0) pop() \
         rect(100, 0, 20, 10)",
    )
    .unwrap();
    let t: Vec<f32> = v.iter().map(|v| v.param[2]).collect();
    assert_eq!(t, [0.0, 1.0, 0.0, 1.0]);
    // 回した座標系でのグラデーション: 回した x 軸の向きに変わる。
    let v = draw(
        "rotate(math.pi / 2) gradient(0, 0, 10, 0, 0, 0, 0) origin() \
         rect(0, 0, 1, 10)",
    )
    .unwrap();
    let t: Vec<f32> = v.iter().map(|v| (v.param[2] * 1e4).round() / 1e4).collect();
    assert_eq!(t, [0.0, 0.0, 1.0, 1.0]);
    // 放射状: 縦に 2 倍した座標系の半径 10 は、画面で縦 20・横 10 の楕円。
    let v = draw("scale(1, 2) radial(0, 0, 10, 0, 0, 0) origin() rect(-10, -20, 20, 40)").unwrap();
    assert!(v.iter().all(|v| v.param[1] == KIND_RADIAL));
    assert_eq!([v[0].param[2], v[0].param[3]], [-1.0, -1.0]);
    // 行列式が 0 の変換の下では、終わりの色で塗る。
    let v = draw("color(1, 0, 0) scale(0) gradient(0, 0, 10, 0, 0, 1, 0) origin() circle(5, 5, 2)")
        .unwrap();
    assert!(
        v.iter()
            .all(|v| v.color == [0, 255, 0, 255] && v.color2 == v.color)
    );
}

/// GPU で描いて確かめるテスト。EGL の surfaceless のディスプレイ（Mesa）が使えなければ、何もせずに通す。
mod gpu {
    use super::super::shapes_test::gpu::{H, W, at, render};

    fn diff(a: &[[u8; 4]], b: &[[u8; 4]]) -> i32 {
        a.iter()
            .zip(b)
            .map(|(a, b)| (a[0] as i32 - b[0] as i32).abs())
            .max()
            .unwrap()
    }

    /// 縦横で違う倍率を掛けた円は、同じ形の楕円と同じに描ける（AA の幅も画面で 1 ピクセル）。
    #[test]
    fn scaled_circle_matches_the_ellipse() {
        for (body, ellipse) in [
            (
                "translate(100, 100) scale(3, 1) circle(0, 0, 20)",
                "ellipse(100, 100, 60, 20)",
            ),
            (
                "translate(100, 100) scale(0.25, 2) circle(0, 0, 30)",
                "ellipse(100, 100, 7.5, 60)",
            ),
            (
                "translate(100, 100) rotate(0.4) scale(2, 0.5) circle(0, 0, 30)",
                "ellipse(100, 100, 60, 15, 0.4)",
            ),
        ] {
            let (Some(a), Some(b)) = (
                render(&format!("function draw() {body} end")),
                render(&format!("function draw() {ellipse} end")),
            ) else {
                return;
            };
            assert!(diff(&a, &b) <= 2, "{body}: {}", diff(&a, &b));
        }
    }

    /// 回転した矩形にせん断の掛かる変換（回してから縦横で違う倍率）を掛けると、平行四辺形になる。
    #[test]
    fn rotated_rect_under_non_uniform_scale_matches_the_parallelogram() {
        let (s, c) = 0.5f32.sin_cos();
        // 点 p を、scale(1.5, 0.6) rotate(0.5) の後、(100, 100) に移す。
        let m = |x: f32, y: f32| {
            let (rx, ry) = (x * c - y * s, x * s + y * c);
            format!("{}, {}", 100.0 + rx * 1.5, 100.0 + ry * 0.6)
        };
        let poly = format!(
            "function draw() polygon({}, {}, {}, {}) end",
            m(-40.0, -30.0),
            m(40.0, -30.0),
            m(40.0, 30.0),
            m(-40.0, 30.0)
        );
        let (Some(a), Some(b)) = (
            render(
                "function draw() translate(100, 100) scale(1.5, 0.6) rotate(0.5) rect(-40, -30, 80, 60) end",
            ),
            render(&poly),
        ) else {
            return;
        };
        // 鋭い角の外側だけは違ってよい。箱の距離は角の外側を丸く、多角形は辺までの距離の最大で尖らせて
        // 扱うため（鋭い 2 つの角の画素だけが違う）。
        let far: Vec<(u32, u32)> = a
            .iter()
            .zip(&b)
            .enumerate()
            .filter(|(_, (p, q))| (p[0] as i32 - q[0] as i32).abs() > 2)
            .map(|(i, _)| (i as u32 % W, i as u32 / W))
            .collect();
        assert!(far.len() <= 2, "{far:?}");
        assert!(diff(&a, &b) <= 32, "{}", diff(&a, &b));
    }

    /// 線の太さは変換どおりに変わる。縦に 3 倍すると、横向きの線は 3 倍太く、縦向きの線は変わらない。
    #[test]
    fn line_width_follows_the_scale() {
        let Some(img) = render(
            "function draw() scale(1, 3) line(20, 20, 180, 20, 2) line(100, 30, 100, 60, 2) end",
        ) else {
            return;
        };
        // 横向きの線の中心は y = 60、太さ 6。
        let col: u32 = (40..80).map(|y| at(&img, 50, y)[0] as u32).sum();
        assert!((col as f32 / 255.0 - 6.0).abs() < 0.3, "{col}");
        // 縦向きの線の中心は x = 100、太さ 2。
        let row: u32 = (90..110).map(|x| at(&img, x, 140)[0] as u32).sum();
        assert!((row as f32 / 255.0 - 2.0).abs() < 0.2, "{row}");
        assert_eq!((W, H), (200, 200));
    }

    /// 変換で回しても、AA の幅は画面で 1 ピクセルのまま（回転した矩形を直接描いたものと同じ）。
    #[test]
    fn rotated_and_scaled_rect_keeps_one_pixel_antialiasing() {
        let (Some(a), Some(b)) = (
            render(
                "function draw() translate(100, 100) rotate(0.3) scale(2) rect(-20, -10, 40, 20) end",
            ),
            render("function draw() rect(60, 80, 80, 40, 0.3) end"),
        ) else {
            return;
        };
        assert!(diff(&a, &b) <= 2, "{}", diff(&a, &b));
    }
}
