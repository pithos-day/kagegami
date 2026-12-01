//! 開発用: 壁紙スクリプトの 1 フレームと、図形 1 つあたりの処理時間を測る（`cargo test -- --ignored`）。

use super::*;

#[test]
#[ignore]
fn geometry_frame_cost() {
    let src = std::fs::read_to_string("examples/geometry.lua").unwrap();
    let s = Script::from_source(&src, "geometry", "B", 1, (1920, 1080)).unwrap();
    s.set_mouse(&MouseState {
        x: 900.0,
        y: 500.0,
        inside: true,
        ..Default::default()
    })
    .unwrap();
    for _ in 0..200 {
        drop(s.frame(1.0 / 60.0).unwrap());
    }
    let n = 20_000;
    let t = Instant::now();
    let mut quads = 0;
    for _ in 0..n {
        quads = s.frame(1.0 / 60.0).unwrap().batch.quads();
    }
    let us = t.elapsed().as_secs_f64() * 1e6 / n as f64;
    eprintln!("geometry.lua: {us:.1} us/frame, {quads} quads");
}

#[test]
#[ignore]
fn per_call_cost() {
    let s = Script::from_source(
        "function draw() for i = 1, 10000 do color(1, 1, 1, 0.5) line(i, 0, i, 100, 1) end end",
        "calls",
        "B",
        1,
        (1920, 1080),
    )
    .unwrap();
    for _ in 0..20 {
        drop(s.frame(0.0).unwrap());
    }
    let n = 200;
    let t = Instant::now();
    for _ in 0..n {
        drop(s.frame(0.0).unwrap());
    }
    let ns = t.elapsed().as_secs_f64() * 1e9 / (n as f64 * 10000.0);
    eprintln!("color+line: {ns:.0} ns per shape");
}

#[test]
#[ignore]
fn rect_call_cost() {
    for (label, call) in [
        ("rect", "rect(i, 0, 10, 10)"),
        ("rect+angle", "rect(i, 0, 10, 10, 0.5)"),
    ] {
        let s = Script::from_source(
            &format!("function draw() for i = 1, 10000 do color(1, 1, 1, 0.5) {call} end end"),
            "calls",
            "B",
            1,
            (1920, 1080),
        )
        .unwrap();
        for _ in 0..20 {
            drop(s.frame(0.0).unwrap());
        }
        let n = 500;
        let t = Instant::now();
        for _ in 0..n {
            drop(s.frame(0.0).unwrap());
        }
        let ns = t.elapsed().as_secs_f64() * 1e9 / (n as f64 * 10000.0);
        eprintln!("color+{label}: {ns:.1} ns per shape");
    }
}

/// 描画関数ごとの 1 回の呼び出しにかかる時間。
#[test]
#[ignore]
fn draw_call_cost() {
    for (label, call) in [
        ("color", "color(i * 1e-4, 1, 1, 0.5)"),
        ("circle", "circle(i, 0, 2)"),
        ("line", "line(i, 0, i, 10, 1)"),
        ("rect", "rect(i, 0, 10, 10)"),
        ("rect+angle", "rect(i, 0, 10, 10, 0.5)"),
        ("ellipse", "ellipse(i, 0, 10, 5)"),
        ("ellipse+angle", "ellipse(i, 0, 10, 5, 0.5)"),
        ("arc", "arc(i, 0, 10, 0, 2, 2)"),
        ("triangle", "triangle(i, 0, i + 10, 0, i, 10)"),
        ("polygon(4)", "polygon(i, 0, i + 10, 0, i + 10, 10, i, 10)"),
        (
            "polygon(8)",
            "polygon(i, 0, i + 5, -2, i + 10, 0, i + 12, 5, i + 10, 10, i + 5, 12, i, 10, i - 2, 5)",
        ),
        ("gradient", "gradient(0, 0, 100, 0, 0, 0, 1)"),
        (
            "gradient+circle",
            "gradient(0, 0, 100, 0, 0, 0, 1) circle(i, 0, 2)",
        ),
        (
            "radial+circle",
            "radial(0, 0, 100, 0, 0, 1) circle(i, 0, 2)",
        ),
        ("clear", "clear(0, 0, 0)"),
        ("blend", "blend('alpha')"),
        ("image", "image('p', i, 0)"),
        ("image+size", "image('p', i, 0, 10, 10)"),
        ("image+angle", "image('p', i, 0, 10, 10, 0.5)"),
        ("subimage", "subimage('p', 1, 1, 4, 4, i, 0, 10, 10)"),
        ("imagesize", "local w, h = imagesize('p')"),
    ] {
        let img = crate::image::Image {
            width: 16,
            height: 16,
            rgba: vec![255; 16 * 16 * 4],
        };
        let images = Images::from_images(vec![("p", Default::default(), img)]);
        let s = Script::with_images(
            &format!("function draw() for i = 1, 10000 do {call} end end"),
            "calls",
            "B",
            1,
            (1920, 1080),
            Rc::new(images),
            Some(crate::cli::DEFAULT_MEMORY_LIMIT),
        )
        .unwrap();
        for _ in 0..20 {
            drop(s.frame(0.0).unwrap());
        }
        let n = 500;
        let t = Instant::now();
        for _ in 0..n {
            drop(s.frame(0.0).unwrap());
        }
        let ns = t.elapsed().as_secs_f64() * 1e9 / (n as f64 * 10000.0);
        eprintln!("{label}: {ns:.2} ns per call");
    }
}

/// 変換を掛けた描画関数と、変換の関数の 1 回の呼び出しにかかる時間（#85）。
#[test]
#[ignore]
fn transform_call_cost() {
    for (label, setup, call) in [
        ("translate", "", "translate(1, 0)"),
        ("rotate", "", "rotate(0.001)"),
        ("scale", "", "scale(1.0001)"),
        ("push+pop", "", "push() pop()"),
        (
            "transformPoint",
            "rotate(0.3)",
            "local x, y = transformPoint(i, 0)",
        ),
        ("translated circle", "translate(5, 5)", "circle(i, 0, 2)"),
        (
            "transformed circle",
            "rotate(0.3) scale(1.5, 0.8)",
            "circle(i, 0, 2)",
        ),
        (
            "transformed line",
            "rotate(0.3) scale(1.5, 0.8)",
            "line(i, 0, i, 10, 1)",
        ),
        (
            "transformed rect",
            "rotate(0.3) scale(1.5, 0.8)",
            "rect(i, 0, 10, 10)",
        ),
        (
            "transformed triangle",
            "rotate(0.3) scale(1.5, 0.8)",
            "triangle(i, 0, i + 10, 0, i, 10)",
        ),
        (
            "transformed polygon(8)",
            "rotate(0.3) scale(1.5, 0.8)",
            "polygon(i, 0, i + 5, -2, i + 10, 0, i + 12, 5, i + 10, 10, i + 5, 12, i, 10, i - 2, 5)",
        ),
    ] {
        let s = Script::from_source(
            &format!("function draw() {setup} for i = 1, 10000 do {call} end end"),
            "calls",
            "B",
            1,
            (1920, 1080),
        )
        .unwrap();
        for _ in 0..20 {
            drop(s.frame(0.0).unwrap());
        }
        let n = 500;
        let t = Instant::now();
        for _ in 0..n {
            drop(s.frame(0.0).unwrap());
        }
        let ns = t.elapsed().as_secs_f64() * 1e9 / (n as f64 * 10000.0);
        eprintln!("{label}: {ns:.2} ns per call");
    }
}
