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

/// 頂点の列の確保した領域が無い状態から、図形の多いフレームを描く時間（#108 の R4）。
/// 確保した領域を残したまま描く時間（`keep`）と、領域を捨ててから描く時間（`regrow`）と、
/// 空の列を `shrink_to(PRELUDE_CAP)` で縮める時間（`shrink`）を、図形の数ごとに交互に測る。
#[test]
#[ignore]
fn regrow_cost() {
    fn stats(v: &mut [f64]) -> String {
        v.sort_by(f64::total_cmp);
        format!(
            "{:.3}（{:.3}〜{:.3}）",
            v[v.len() / 2],
            v[0],
            v[v.len() - 1]
        )
    }
    let reps = 15;
    for shapes in [10_000, 100_000, 250_000, 500_000, 1_000_000] {
        let s = Script::from_source(
            &format!("function draw() for i = 1, {shapes} do rect(i % 1920, 0, 1, 1) end end"),
            "regrow",
            "B",
            1,
            (1920, 1080),
        )
        .unwrap();
        for _ in 0..3 {
            drop(s.frame(0.0).unwrap());
        }
        let (mut keep, mut regrow, mut shrink) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..reps {
            let t = Instant::now();
            assert_eq!(s.frame(0.0).unwrap().batch.quads(), shapes);
            keep.push(t.elapsed().as_secs_f64() * 1e3);

            {
                let mut dl = s.lua().app_data_mut::<DrawList>().unwrap();
                let v = &mut dl.batch.vertices;
                v.clear();
                let t = Instant::now();
                v.shrink_to(PRELUDE_CAP);
                shrink.push(t.elapsed().as_secs_f64() * 1e3);
                assert!(v.capacity() < shapes * 4 || shapes * 4 <= PRELUDE_CAP);
            }
            let t = Instant::now();
            assert_eq!(s.frame(0.0).unwrap().batch.quads(), shapes);
            regrow.push(t.elapsed().as_secs_f64() * 1e3);
        }
        eprintln!(
            "{shapes} shapes: keep {} ms, regrow {} ms, shrink {} ms",
            stats(&mut keep),
            stats(&mut regrow),
            stats(&mut shrink)
        );
    }
}

/// 画像の頂点（`images`）と区間（`segments`）の確保した領域が無い状態から、それらの多いフレームを
/// 描く時間（#141。`regrow_cost` と同じ測り方）。`images` は画像を n 枚、`segments` は画像と円を
/// 交互に n 個ずつ（区間が 2n 個）描き、それぞれの列だけを捨ててから描く。
#[test]
#[ignore]
fn regrow_images_segments_cost() {
    fn stats(v: &mut [f64]) -> String {
        v.sort_by(f64::total_cmp);
        format!(
            "{:.3}（{:.3}〜{:.3}）",
            v[v.len() / 2],
            v[0],
            v[v.len() - 1]
        )
    }
    let reps = 15;
    /// 列を 1 つ空にして領域を捨て、捨てた後の capacity を返す。
    type DropVec = fn(&mut DrawList) -> usize;
    let cases: [(&str, &str, DropVec); 2] = [
        ("images", "image('p', i % 1920, 0, 2, 2)", |dl| {
            let v = &mut dl.images;
            v.clear();
            v.shrink_to(0);
            v.capacity()
        }),
        (
            "segments",
            "image('p', i % 1920, 0, 2, 2) circle(i % 1920, 5, 1)",
            |dl| {
                let v = &mut dl.segments;
                v.clear();
                v.shrink_to(0);
                v.capacity()
            },
        ),
    ];
    for (label, call, drop_vec) in cases {
        for n in [10_000, 100_000, 250_000, 500_000] {
            let img = crate::image::Image {
                width: 16,
                height: 16,
                rgba: vec![255; 16 * 16 * 4],
            };
            let images = Images::from_images(vec![("p", Default::default(), img)]);
            let s = Script::with_images(
                &format!("function draw() for i = 1, {n} do {call} end end"),
                "regrow",
                "B",
                1,
                (1920, 1080),
                Rc::new(images),
                Some(crate::cli::DEFAULT_MEMORY_LIMIT),
            )
            .unwrap();
            for _ in 0..3 {
                drop(s.frame(0.0).unwrap());
            }
            let (mut keep, mut regrow, mut shrink) = (Vec::new(), Vec::new(), Vec::new());
            for _ in 0..reps {
                let t = Instant::now();
                drop(s.frame(0.0).unwrap());
                keep.push(t.elapsed().as_secs_f64() * 1e3);
                {
                    let mut dl = s.lua().app_data_mut::<DrawList>().unwrap();
                    let t = Instant::now();
                    assert_eq!(drop_vec(&mut dl), 0);
                    shrink.push(t.elapsed().as_secs_f64() * 1e3);
                }
                let t = Instant::now();
                drop(s.frame(0.0).unwrap());
                regrow.push(t.elapsed().as_secs_f64() * 1e3);
            }
            let dl = s.frame(0.0).unwrap();
            eprintln!(
                "{label} n={n} (images {} quads, segments {}): keep {} ms, regrow {} ms, shrink {} ms",
                dl.images.len() / 4,
                dl.segments.len(),
                stats(&mut keep),
                stats(&mut regrow),
                stats(&mut shrink)
            );
        }
    }
}
