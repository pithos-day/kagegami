//! #86 の計測: `noise` を Lua（案 B）・mlua の関数（案 C-1）・ffi で呼ぶ Rust の関数（案 C-2）で計算して、
//! 1 回あたりの時間を比べる。実際の `Script`（JIT が有効、時間切れのフックあり）の `update` の中で呼ぶ。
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

/// `dim` 次元で `CALLS` 回呼ぶ壁紙。`NOISE` が nil なら、ノイズを呼ばずに同じ座標を足すだけ（ループの分）。
/// `scattered` なら、座標を飛び飛びにする（呼ぶたびに別の格子になり、分岐の向きが散らばる）。
fn script_src(dim: usize, scattered: bool) -> String {
    let coord = if scattered {
        "(i * 7919 % 10007) * 0.731"
    } else {
        "i * 0.0137"
    };
    let args = [
        "x",
        "x, x * 0.7",
        "x, x * 0.7, x * 1.3",
        "x, x * 0.7, x * 1.3, x * 0.9",
    ][dim - 1];
    format!(
        r#"
        acc = 0
        function update(dt)
          local f, a = NOISE, 0
          if f then
            for i = 1, {CALLS} do local x = {coord} a = a + f({args}) end
          else
            for i = 1, {CALLS} do local x = {coord} a = a + x end
          end
          acc = acc + a
        end
        "#
    )
}

/// 1 回あたりのナノ秒（フレームごとの値の中央値と最小値）。
fn measure(dim: usize, scattered: bool, jit: bool, variant: Variant) -> (f64, f64, f64) {
    let s = Script::from_source(
        &script_src(dim, scattered),
        "bench",
        "BENCH-1",
        1,
        (800, 600),
    )
    .unwrap();
    if !jit {
        // スクリプトのループが JIT コンパイルされない場合（NYI の処理を含むときなど）。
        s.lua().load_std_libs(StdLib::JIT).unwrap();
        s.lua()
            .load("jit.off() jit.flush() jit = nil")
            .exec()
            .unwrap();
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
            ns.push(t.elapsed().as_nanos() as f64 / CALLS as f64);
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
    println!("| JIT | coords | dim | variant | median ns/call | min ns/call |");
    for (jit, scattered) in [(true, false), (true, true), (false, false)] {
        let coords = if scattered { "scattered" } else { "smooth" };
        let jit_name = if jit { "on" } else { "off" };
        for dim in 1..=4 {
            let mut accs = Vec::new();
            for (name, v) in variants {
                let (med, min, acc) = measure(dim, scattered, jit, v);
                println!("| {jit_name} | {coords} | {dim}D | {name} | {med:.1} | {min:.1} |");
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
