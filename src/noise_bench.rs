//! #86 の計測: 壁紙の `noise` を呼ぶ時間を測る（計測記録は #91）。
//! 実際の `Script`（JIT が有効、時間切れのフックあり）の `update` の中で呼ぶ。
//! 計算する場所を比べたときの Lua 版（案 B）・mlua 版（案 C-1）は、10b980a にある。
//!
//! `cargo test --release noise_bench -- --ignored --nocapture --test-threads=1`

use std::time::Instant;

use mlua::StdLib;

use crate::script::Script;

const CALLS: usize = 200_000;
const WARMUP: usize = 5;
const FRAMES: usize = 30;

/// 呼び方。
#[derive(Clone, Copy)]
enum Shape {
    /// 1 回の繰り返しで 1 回呼ぶ。座標は隣の呼び出しと近い。
    Smooth,
    /// 1 回の繰り返しで 1 回呼ぶ。座標は呼ぶたびに別の格子。
    Scattered,
    /// 1 回の繰り返しで 3 回呼び、`circle` を 1 つ描く（図形の位置と大きさをゆらす形）。
    Mixed,
    /// 1 回の繰り返しで 4 オクターブ重ねる（fbm）。
    Fbm,
}

/// JIT の状態。
#[derive(Clone, Copy, PartialEq)]
enum Jit {
    On,
    /// `update` だけ JIT を切る（呼ぶ側のループが JIT コンパイルされない場合）。
    CallerOff,
    /// 状態全体の JIT を切る（最悪の場合）。
    AllOff,
}

/// `dim` 次元で `calls` 回呼ぶ壁紙。`USE_NOISE` が nil なら、ノイズを呼ばずに座標を足すだけ（ループの分）。
fn script_src(dim: usize, shape: Shape, calls: usize) -> String {
    let args = |x: &str| {
        let xs = [
            x.to_string(),
            format!("{x} * 0.7"),
            format!("{x} * 1.3"),
            format!("{x} * 0.9"),
        ];
        xs[..dim].join(", ")
    };
    let (coord, body, empty) = match shape {
        Shape::Smooth | Shape::Scattered => {
            let coord = if matches!(shape, Shape::Smooth) {
                "i * 0.0137"
            } else {
                "(i * 7919 % 10007) * 0.731"
            };
            (
                coord,
                format!("a = a + f({})", args("x")),
                "a = a + x".to_string(),
            )
        }
        Shape::Mixed => (
            "i * 0.0137",
            format!(
                "local px = f({}) * 800 local py = f({}) * 600 \
                 local r = 2 + f({}) * 4 circle(px, py, r) a = a + r",
                args("x"),
                args("(x + 31.4)"),
                args("(x + 77.7)")
            ),
            "circle(x % 800, x % 600, 3) a = a + x".to_string(),
        ),
        Shape::Fbm => (
            "i * 0.0137",
            format!(
                "local amp, fr, v = 0.5, 1, 0 for o = 1, 4 do local x = x * fr \
                 v = v + amp * f({}) amp, fr = amp * 0.5, fr * 2 end a = a + v",
                args("x")
            ),
            "local v = 0 for o = 1, 4 do v = v + x * o end a = a + v".to_string(),
        ),
    };
    format!(
        r#"
        acc = 0
        function update(dt)
          local f, a = USE_NOISE and noise, 0
          if f then
            for i = 1, {calls} do local x = {coord} {body} end
          else
            for i = 1, {calls} do local x = {coord} {empty} end
          end
          acc = acc + a
        end
        "#
    )
}

/// 1 回の繰り返しあたりのナノ秒（フレームごとの値の中央値と最小値）。
fn measure(dim: usize, shape: Shape, jit: Jit, use_noise: bool) -> (f64, f64, f64) {
    let calls = if jit == Jit::On { CALLS } else { CALLS / 4 };
    let s = Script::from_source(
        &script_src(dim, shape, calls),
        "bench",
        "BENCH-1",
        1,
        (800, 600),
    )
    .unwrap();
    match jit {
        Jit::On => {}
        Jit::CallerOff => {
            s.lua().load_std_libs(StdLib::JIT).unwrap();
            s.lua()
                .load("jit.off(update, true) jit = nil")
                .exec()
                .unwrap();
        }
        Jit::AllOff => {
            s.lua().load_std_libs(StdLib::JIT).unwrap();
            s.lua()
                .load("jit.off() jit.flush() jit = nil")
                .exec()
                .unwrap();
        }
    }
    s.lua().globals().set("USE_NOISE", use_noise).unwrap();
    let mut ns = Vec::new();
    for i in 0..WARMUP + FRAMES {
        let t = Instant::now();
        s.frame(0.016).unwrap();
        if i >= WARMUP {
            ns.push(t.elapsed().as_nanos() as f64 / calls as f64);
        }
    }
    let acc: f64 = s.lua().globals().get("acc").unwrap();
    ns.sort_by(f64::total_cmp);
    (ns[ns.len() / 2], ns[0], acc)
}

#[test]
#[ignore = "計測用。--release で実行する"]
fn noise_bench() {
    let variants = [("loop only", false), ("noise", true)];
    println!("calls/frame = {CALLS}, frames = {FRAMES} (after {WARMUP} warmup)");
    println!("| JIT | shape | dim | variant | median ns/iter | min ns/iter |");
    let cases = [
        (Jit::On, Shape::Smooth, "on", "smooth"),
        (Jit::On, Shape::Scattered, "on", "scattered"),
        (Jit::On, Shape::Mixed, "on", "mixed"),
        (Jit::On, Shape::Fbm, "on", "fbm"),
        (Jit::CallerOff, Shape::Smooth, "caller off", "smooth"),
        (Jit::CallerOff, Shape::Mixed, "caller off", "mixed"),
        (Jit::AllOff, Shape::Smooth, "all off", "smooth"),
    ];
    for (jit, shape, jit_name, shape_name) in cases {
        for dim in 1..=4 {
            for (name, use_noise) in variants {
                let (med, min, acc) = measure(dim, shape, jit, use_noise);
                assert!(acc.is_finite());
                println!("| {jit_name} | {shape_name} | {dim}D | {name} | {med:.1} | {min:.1} |");
            }
        }
    }
}
