//! #86 の計測: `noise` を Lua（案 B）・mlua の関数（案 C-1）・ffi で呼ぶ Rust の関数（案 C-2）で計算して、
//! 時間を比べる。実際の `Script`（JIT が有効、時間切れのフックあり）の `update` の中で呼ぶ。
//!
//! `cargo test --release noise_bench -- --ignored --nocapture --test-threads=1`

use std::time::Instant;

use mlua::{Function, Lua, StdLib};

use crate::lua_noise::{self, noise1_c, noise2_c, noise3_c, noise4_c};
use crate::script::Script;

const CALLS: usize = 200_000;
const WARMUP: usize = 5;
const FRAMES: usize = 30;

/// `noise` の関数を作る（None ならループだけ）。
type Variant = Option<fn(&Lua) -> Function>;

fn lua_variant(lua: &Lua) -> Function {
    let bit: mlua::Table = lua.globals().get("bit").unwrap();
    let math: mlua::Table = lua.globals().get("math").unwrap();
    lua.load(include_str!("lua_noise.lua"))
        .set_name("=lua_noise")
        .set_environment(lua.create_table().unwrap())
        .call((
            bit.get::<Function>("band").unwrap(),
            math.get::<Function>("floor").unwrap(),
            math.get::<Function>("ceil").unwrap(),
            lua.globals().get::<Function>("error").unwrap(),
            lua.globals().get::<Function>("select").unwrap(),
        ))
        .unwrap()
}

fn mlua_variant(lua: &Lua) -> Function {
    lua.create_function(
        |_, (x, y, z, w): (f64, Option<f64>, Option<f64>, Option<f64>)| {
            let v = match (y, z, w) {
                (None, _, _) => noise1_c(x),
                (Some(y), None, _) => noise2_c(x, y),
                (Some(y), Some(z), None) => noise3_c(x, y, z),
                (Some(y), Some(z), Some(w)) => noise4_c(x, y, z, w),
            };
            Ok(v)
        },
    )
    .unwrap()
}

fn ffi_variant(lua: &Lua) -> Function {
    lua.load_std_libs(StdLib::FFI).unwrap();
    let ffi: mlua::Table = lua.globals().get("ffi").unwrap();
    lua.globals().raw_set("ffi", mlua::Nil).unwrap();
    let ptr = |p: *const ()| mlua::LightUserData(p as *mut std::ffi::c_void);
    lua.load(
        r#"
        local ffi, p1, p2, p3, p4 = ...
        local f1 = ffi.cast("double (*)(double)", p1)
        local f2 = ffi.cast("double (*)(double, double)", p2)
        local f3 = ffi.cast("double (*)(double, double, double)", p3)
        local f4 = ffi.cast("double (*)(double, double, double, double)", p4)
        return function(x, y, z, w)
          if w ~= nil then return f4(x, y, z, w)
          elseif z ~= nil then return f3(x, y, z)
          elseif y ~= nil then return f2(x, y) end
          return f1(x)
        end
        "#,
    )
    .set_environment(lua.create_table().unwrap())
    .call((
        ffi,
        ptr(noise1_c as *const ()),
        ptr(noise2_c as *const ()),
        ptr(noise3_c as *const ()),
        ptr(noise4_c as *const ()),
    ))
    .unwrap()
}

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

/// `dim` 次元で `calls` 回呼ぶ壁紙。`NOISE` が nil なら、ノイズを呼ばずに座標を足すだけ（ループの分）。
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
          local f, a = NOISE, 0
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
fn measure(dim: usize, shape: Shape, jit: Jit, variant: Variant) -> (f64, f64, f64) {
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
    if let Some(v) = variant {
        let f = v(s.lua());
        s.lua().globals().set("NOISE", f).unwrap();
    }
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
fn three_variants_agree() {
    let s = Script::from_source("", "t", "T-1", 1, (800, 600)).unwrap();
    let lua = s.lua();
    let fs = [lua_variant(lua), mlua_variant(lua), ffi_variant(lua)];
    for (p, _) in lua_noise::tests::LOVE_VALUES {
        for d in 1..=4 {
            let want = lua_noise::noise(&p[..d]).unwrap();
            for (k, f) in fs.iter().enumerate() {
                let args: Vec<f64> = p[..d].to_vec();
                let got: f64 = f.call(mlua::Variadic::from_iter(args)).unwrap();
                assert!(
                    (got - want).abs() < 1e-12,
                    "variant {k} {d}D {p:?}: {got} != {want}"
                );
            }
        }
    }
}

#[test]
#[ignore = "計測用。--release で実行する"]
fn noise_bench() {
    let variants: [(&str, Variant); 4] = [
        ("loop only", None),
        ("B: Lua", Some(lua_variant)),
        ("C-1: mlua", Some(mlua_variant)),
        ("C-2: ffi", Some(ffi_variant)),
    ];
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
            let mut accs = Vec::new();
            for (name, v) in variants {
                let (med, min, acc) = measure(dim, shape, jit, v);
                println!("| {jit_name} | {shape_name} | {dim}D | {name} | {med:.1} | {min:.1} |");
                if v.is_some() {
                    accs.push(acc);
                }
            }
            // 3 つの版が同じ値を足していること。
            assert!(
                accs.windows(2)
                    .all(|w| (w[0] - w[1]).abs() < 1e-6 * w[0].abs()),
                "{accs:?}"
            );
        }
    }
}
