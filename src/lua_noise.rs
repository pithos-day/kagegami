//! Lua の壁紙の `noise`（#86）。LÖVE の `love.math.noise` と同じ値を返す。
//! 計算する場所（Lua・mlua の関数・ffi）は、計測して ffi に決めた（#91）。
//!
//! 1・2 次元は simplex ノイズ、3・4 次元は Perlin ノイズで、値は 0〜1。
//! Stefan Gustavson の Noise1234・SimplexNoise1234（public domain）を、LÖVE が倍精度にした版から移した。
//! 種（並べ替えの表）は固定なので、同じ座標ではいつも同じ値になる。

const PERM_HALF: [u8; 256] = [
    151, 160, 137, 91, 90, 15, 131, 13, 201, 95, 96, 53, 194, 233, 7, 225, 140, 36, 103, 30, 69,
    142, 8, 99, 37, 240, 21, 10, 23, 190, 6, 148, 247, 120, 234, 75, 0, 26, 197, 62, 94, 252, 219,
    203, 117, 35, 11, 32, 57, 177, 33, 88, 237, 149, 56, 87, 174, 20, 125, 136, 171, 168, 68, 175,
    74, 165, 71, 134, 139, 48, 27, 166, 77, 146, 158, 231, 83, 111, 229, 122, 60, 211, 133, 230,
    220, 105, 92, 41, 55, 46, 245, 40, 244, 102, 143, 54, 65, 25, 63, 161, 1, 216, 80, 73, 209, 76,
    132, 187, 208, 89, 18, 169, 200, 196, 135, 130, 116, 188, 159, 86, 164, 100, 109, 198, 173,
    186, 3, 64, 52, 217, 226, 250, 124, 123, 5, 202, 38, 147, 118, 126, 255, 82, 85, 212, 207, 206,
    59, 227, 47, 16, 58, 17, 182, 189, 28, 42, 223, 183, 170, 213, 119, 248, 152, 2, 44, 154, 163,
    70, 221, 153, 101, 155, 167, 43, 172, 9, 129, 22, 39, 253, 19, 98, 108, 110, 79, 113, 224, 232,
    178, 185, 112, 104, 218, 246, 97, 228, 251, 34, 242, 193, 238, 210, 144, 12, 191, 179, 162,
    241, 81, 51, 145, 235, 249, 14, 239, 107, 49, 192, 214, 31, 181, 199, 106, 157, 184, 84, 204,
    176, 115, 121, 50, 45, 127, 4, 150, 254, 138, 236, 205, 93, 222, 114, 67, 29, 24, 72, 243, 141,
    128, 195, 78, 66, 215, 61, 156, 180,
];

/// 並べ替えの表を 2 回並べたもの（添字を 255 で折り返さずに済むように）。
pub const PERM: [u8; 512] = {
    let mut p = [0; 512];
    let mut i = 0;
    while i < 512 {
        p[i] = PERM_HALF[i & 255];
        i += 1;
    }
    p
};

#[inline(always)]
fn perm(i: i32) -> i32 {
    i32::from(PERM[i as usize])
}

/// 座標が入る格子の番号。元の C の `FASTFLOOR`（`(int)x` で切り捨てる）と同じく、0 と負の整数では
/// 1 小さくなる（値は連続のまま）。番号（浮動小数点数）と、それを 0〜255 に折り返した値（C の `& 0xff`）を返す。
/// C と違い、絶対値が 2³¹ 以上でもあふれない（番号を浮動小数点数のまま 256 で割った余りにする）。
#[inline(always)]
fn cell(x: f64) -> (f64, i32) {
    if x.abs() < 2_147_483_648.0 {
        let i = x as i32;
        let i = if x > 0.0 { i } else { i - 1 };
        (f64::from(i), i & 0xff)
    } else {
        cell_far(x)
    }
}

#[cold]
fn cell_far(x: f64) -> (f64, i32) {
    let f = if x > 0.0 { x.floor() } else { x.ceil() - 1.0 };
    (f, f.rem_euclid(256.0) as i32 & 0xff)
}

/// 隣の格子の番号（0〜255）。
#[inline(always)]
fn next(i: i32) -> i32 {
    (i + 1) & 0xff
}

#[inline(always)]
fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline(always)]
fn lerp(t: f64, a: f64, b: f64) -> f64 {
    a + t * (b - a)
}

// 勾配と残差の内積。分岐の代わりに、ハッシュ（下位ビット）ごとの係数の表を使う（分岐予測の外れを減らすため）。
// 係数は 0 か ±1（1 次元は ±1〜8、2 次元は ±1・±2）なので、積と和の値は C の分岐と同じ。
const G1: [f64; 16] = {
    let mut g = [0.0; 16];
    let mut h = 0;
    while h < 16 {
        let m = (1 + (h & 7)) as f64;
        g[h] = if h & 8 != 0 { -m } else { m };
        h += 1;
    }
    g
};

const G2: [[f64; 2]; 8] = {
    let mut g = [[0.0; 2]; 8];
    let mut h = 0;
    while h < 8 {
        let su = if h & 1 != 0 { -1.0 } else { 1.0 };
        let sv = if h & 2 != 0 { -2.0 } else { 2.0 };
        g[h] = if h < 4 { [su, sv] } else { [sv, su] };
        h += 1;
    }
    g
};

const G3: [[f64; 3]; 16] = {
    let mut g = [[0.0; 3]; 16];
    let mut h = 0;
    while h < 16 {
        let su = if h & 1 != 0 { -1.0 } else { 1.0 };
        let sv = if h & 2 != 0 { -1.0 } else { 1.0 };
        g[h][if h < 8 { 0 } else { 1 }] = su;
        let vi = if h < 4 {
            1
        } else if h == 12 || h == 14 {
            0
        } else {
            2
        };
        g[h][vi] = sv;
        h += 1;
    }
    g
};

const G4: [[f64; 4]; 32] = {
    let mut g = [[0.0; 4]; 32];
    let mut h = 0;
    while h < 32 {
        g[h][if h < 24 { 0 } else { 1 }] = if h & 1 != 0 { -1.0 } else { 1.0 };
        g[h][if h < 16 { 1 } else { 2 }] = if h & 2 != 0 { -1.0 } else { 1.0 };
        g[h][if h < 8 { 2 } else { 3 }] = if h & 4 != 0 { -1.0 } else { 1.0 };
        h += 1;
    }
    g
};

#[inline(always)]
fn grad1(hash: i32, x: f64) -> f64 {
    G1[(hash & 15) as usize] * x
}

#[inline(always)]
fn grad2(hash: i32, x: f64, y: f64) -> f64 {
    let [a, b] = G2[(hash & 7) as usize];
    a * x + b * y
}

#[inline(always)]
fn grad3(hash: i32, x: f64, y: f64, z: f64) -> f64 {
    let [a, b, c] = G3[(hash & 15) as usize];
    a * x + b * y + c * z
}

#[inline(always)]
fn grad4(hash: i32, x: f64, y: f64, z: f64, t: f64) -> f64 {
    let [a, b, c, d] = G4[(hash & 31) as usize];
    a * x + b * y + c * z + d * t
}

/// 1 次元の simplex ノイズ（-1〜1）。
pub fn simplex1(x: f64) -> f64 {
    let (i0, ii) = cell(x);
    let x0 = x - i0;
    let x1 = x0 - 1.0;
    let mut t0 = 1.0 - x0 * x0;
    t0 *= t0;
    let n0 = t0 * t0 * grad1(perm(ii), x0);
    let mut t1 = 1.0 - x1 * x1;
    t1 *= t1;
    let n1 = t1 * t1 * grad1(perm(next(ii)), x1);
    0.395 * (n0 + n1)
}

/// 2 次元の simplex ノイズ（-1〜1）。
pub fn simplex2(x: f64, y: f64) -> f64 {
    const F2: f64 = 0.366025403;
    const G2: f64 = 0.211324865;
    let s = (x + y) * F2;
    let (i, ii) = cell(x + s);
    let (j, jj) = cell(y + s);
    let t = (i + j) * G2;
    let x0 = x - (i - t);
    let y0 = y - (j - t);
    let (i1, j1) = if x0 > y0 { (1, 0) } else { (0, 1) };
    let x1 = x0 - f64::from(i1) + G2;
    let y1 = y0 - f64::from(j1) + G2;
    let x2 = x0 - 1.0 + 2.0 * G2;
    let y2 = y0 - 1.0 + 2.0 * G2;
    let corner = |t: f64, hash: i32, x: f64, y: f64| {
        if t < 0.0 {
            0.0
        } else {
            let t = t * t;
            t * t * grad2(hash, x, y)
        }
    };
    let n0 = corner(0.5 - x0 * x0 - y0 * y0, perm(ii + perm(jj)), x0, y0);
    let n1 = corner(
        0.5 - x1 * x1 - y1 * y1,
        perm(ii + i1 + perm(jj + j1)),
        x1,
        y1,
    );
    let n2 = corner(0.5 - x2 * x2 - y2 * y2, perm(ii + 1 + perm(jj + 1)), x2, y2);
    45.23 * (n0 + n1 + n2)
}

/// 3 次元の Perlin ノイズ（-1〜1）。
pub fn perlin3(x: f64, y: f64, z: f64) -> f64 {
    let ((fx, ix0), (fy, iy0), (fz, iz0)) = (cell(x), cell(y), cell(z));
    let (fx0, fy0, fz0) = (x - fx, y - fy, z - fz);
    let (fx1, fy1, fz1) = (fx0 - 1.0, fy0 - 1.0, fz0 - 1.0);
    let (ix1, iy1, iz1) = (next(ix0), next(iy0), next(iz0));
    let r = fade(fz0);
    let t = fade(fy0);
    let s = fade(fx0);
    let g = |a: i32, b: i32, c: i32, x, y, z| grad3(perm(a + perm(b + perm(c))), x, y, z);
    let nx0 = lerp(
        r,
        g(ix0, iy0, iz0, fx0, fy0, fz0),
        g(ix0, iy0, iz1, fx0, fy0, fz1),
    );
    let nx1 = lerp(
        r,
        g(ix0, iy1, iz0, fx0, fy1, fz0),
        g(ix0, iy1, iz1, fx0, fy1, fz1),
    );
    let n0 = lerp(t, nx0, nx1);
    let nx0 = lerp(
        r,
        g(ix1, iy0, iz0, fx1, fy0, fz0),
        g(ix1, iy0, iz1, fx1, fy0, fz1),
    );
    let nx1 = lerp(
        r,
        g(ix1, iy1, iz0, fx1, fy1, fz0),
        g(ix1, iy1, iz1, fx1, fy1, fz1),
    );
    let n1 = lerp(t, nx0, nx1);
    0.936 * lerp(s, n0, n1)
}

/// 4 次元の Perlin ノイズ（-1〜1）。
pub fn perlin4(x: f64, y: f64, z: f64, w: f64) -> f64 {
    let ((fx, ix0), (fy, iy0), (fz, iz0), (fw, iw0)) = (cell(x), cell(y), cell(z), cell(w));
    let (fx0, fy0, fz0, fw0) = (x - fx, y - fy, z - fz, w - fw);
    let (fx1, fy1, fz1, fw1) = (fx0 - 1.0, fy0 - 1.0, fz0 - 1.0, fw0 - 1.0);
    let (ix1, iy1, iz1, iw1) = (next(ix0), next(iy0), next(iz0), next(iw0));
    let q = fade(fw0);
    let r = fade(fz0);
    let t = fade(fy0);
    let s = fade(fx0);
    // x・y を決めた 4 つの頂点を、z と w で補間する。
    let zw = |ix: i32, iy: i32, fx: f64, fy: f64| {
        let g = |iz: i32, iw: i32, fz: f64, fw: f64| {
            grad4(perm(ix + perm(iy + perm(iz + perm(iw)))), fx, fy, fz, fw)
        };
        let nxy0 = lerp(q, g(iz0, iw0, fz0, fw0), g(iz0, iw1, fz0, fw1));
        let nxy1 = lerp(q, g(iz1, iw0, fz1, fw0), g(iz1, iw1, fz1, fw1));
        lerp(r, nxy0, nxy1)
    };
    let n0 = lerp(t, zw(ix0, iy0, fx0, fy0), zw(ix0, iy1, fx0, fy1));
    let n1 = lerp(t, zw(ix1, iy0, fx1, fy0), zw(ix1, iy1, fx1, fy1));
    0.87 * lerp(s, n0, n1)
}

/// `love.math.noise` と同じ: 引数の数で次元を選び、0〜1 にする（テスト用）。
#[cfg(test)]
pub fn noise(args: &[f64]) -> Option<f64> {
    let n = match *args {
        [x] => simplex1(x),
        [x, y] => simplex2(x, y),
        [x, y, z] => perlin3(x, y, z),
        [x, y, z, w] => perlin4(x, y, z, w),
        _ => return None,
    };
    Some(n * 0.5 + 0.5)
}

// 壁紙の `noise` が ffi で呼ぶ関数。値は 0〜1。
extern "C" fn noise1_c(x: f64) -> f64 {
    simplex1(x) * 0.5 + 0.5
}
extern "C" fn noise2_c(x: f64, y: f64) -> f64 {
    simplex2(x, y) * 0.5 + 0.5
}
extern "C" fn noise3_c(x: f64, y: f64, z: f64) -> f64 {
    perlin3(x, y, z) * 0.5 + 0.5
}
extern "C" fn noise4_c(x: f64, y: f64, z: f64, w: f64) -> f64 {
    perlin4(x, y, z, w) * 0.5 + 0.5
}

/// 壁紙の `noise` 関数を作る（`src/lua_noise.lua`）。`ffi` はその関数の内側にだけ持たせる。
pub fn lua_function(lua: &mlua::Lua, ffi: mlua::Table) -> mlua::Result<mlua::Function> {
    let g = lua.globals();
    let ptr = |p: *const ()| mlua::LightUserData(p as *mut std::ffi::c_void);
    lua.load(include_str!("lua_noise.lua"))
        .set_name("=moonshade")
        .set_environment(lua.create_table()?)
        .call((
            ffi,
            ptr(noise1_c as *const ()),
            ptr(noise2_c as *const ()),
            ptr(noise3_c as *const ()),
            ptr(noise4_c as *const ()),
            g.get::<mlua::Function>("error")?,
            g.get::<mlua::Function>("type")?,
            g.get::<mlua::Function>("select")?,
        ))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// LÖVE（main、倍精度）の noise1234 を C++ でビルドして出した値。
    /// 座標と、1〜4 次元の `love.math.noise` の値。
    #[allow(clippy::approx_constant, clippy::excessive_precision)] // C++ が出した値をそのまま書く
    pub const LOVE_VALUES: &[([f64; 4], [f64; 4])] = &[
        ([0.0, 0.0, 0.0, 0.0], [0.5, 0.49999999999999994, 0.5, 0.5]),
        (
            [0.5, 0.25, 0.75, 0.125],
            [
                0.71871582031250003,
                0.16975223030158965,
                0.54217675399780274,
                0.53765139996525246,
            ],
        ),
        ([1.0, 2.0, 3.0, 4.0], [0.5, 0.42399261531752369, 0.5, 0.5]),
        (
            [-1.0, -2.0, -3.0, -4.0],
            [0.5, 0.27197784595257024, 0.5, 0.5],
        ),
        (
            [-0.3, 1.7, -2.2, 3.9],
            [
                0.2217191367725001,
                0.092523561933209486,
                0.63023372961277158,
                0.55586892676437982,
            ],
        ),
        (
            [12.34, -56.78, 90.12, -3.45],
            [
                0.6496968446925675,
                0.6118619684328831,
                0.75042712842985937,
                0.45989323212645455,
            ],
        ),
        (
            [100.5, 200.25, 300.125, 400.0625],
            [
                0.59373535156250001,
                0.75180573844625354,
                0.57204340726137159,
                0.31803289696831744,
            ],
        ),
        (
            [-123.456, 0.001, 7.5, -0.999],
            [
                0.50978266604931921,
                0.47742227231120221,
                0.47161245404018082,
                0.55785680654992742,
            ],
        ),
        (
            [255.5, 256.5, 511.75, -256.25],
            [
                0.40626464843749999,
                0.42614438430243651,
                0.53530566406250002,
                0.34598247647285463,
            ],
        ),
        (
            [3.14159, 2.71828, 1.41421, 1.73205],
            [
                0.39928584986854437,
                0.97334805745865927,
                0.41667650613073676,
                0.32180152099283482,
            ],
        ),
        (
            [1000000.3, -1000000.7, 200000.1, -299999.1],
            [
                0.32199066449858915,
                0.61029910767337059,
                0.43696448482386085,
                0.49529166759116239,
            ],
        ),
    ];

    #[test]
    fn matches_love() {
        for (p, want) in LOVE_VALUES {
            for d in 1..=4 {
                let got = noise(&p[..d]).unwrap();
                assert!(
                    (got - want[d - 1]).abs() < 1e-12,
                    "{d}D {p:?}: {got} != {}",
                    want[d - 1]
                );
            }
        }
    }

    #[test]
    fn stays_in_zero_to_one() {
        let mut v = 0.1234_f64;
        for _ in 0..20_000 {
            v = (v * 9301.0 + 49297.0) % 233280.0;
            let p = [v / 1000.0 - 100.0, v / 777.0, -v / 333.0, v / 99.0];
            for d in 1..=4 {
                let n = noise(&p[..d]).unwrap();
                assert!((0.0..=1.0).contains(&n), "{d}D {p:?}: {n}");
            }
        }
        assert_eq!(noise(&[]), None);
        assert_eq!(noise(&[0.0; 5]), None);
    }

    fn script() -> crate::script::Script {
        crate::script::Script::from_source("", "t", "T-1", 1, (800, 600)).unwrap()
    }

    fn lua_error(src: &str) -> String {
        script()
            .lua()
            .load(src)
            .set_name("=wallpaper")
            .exec()
            .unwrap_err()
            .to_string()
    }

    #[test]
    fn lua_noise_matches_love() {
        let s = script();
        let f: mlua::Function = s.lua().globals().get("noise").unwrap();
        for (p, want) in LOVE_VALUES {
            for d in 1..=4 {
                let got: f64 = f
                    .call(mlua::Variadic::from_iter(p[..d].iter().copied()))
                    .unwrap();
                assert!(
                    (got - want[d - 1]).abs() < 1e-12,
                    "{d}D {p:?}: {got} != {}",
                    want[d - 1]
                );
            }
        }
    }

    #[test]
    fn large_coordinates_stay_in_zero_to_one() {
        for x in [2_147_483_648.0, 3e9, -3e9, 1e15, -1e15, 1e300, -1e300] {
            for d in 1..=4 {
                let n = noise(&vec![x; d]).unwrap();
                assert!((0.0..=1.0).contains(&n), "{d}D {x:e}: {n}");
            }
        }
        // 軸ごとに大きさの違う座標（2D の simplex は軸を混ぜるので、大きい軸と小さい軸の組み合わせも確かめる）。
        let mut v = 12_345_u64;
        let mut rnd = || {
            v = v.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let mag = [1.0, 1e3, 2_147_483_648.0, 1e10, 4.5e15, 1e20][(v >> 60) as usize % 6];
            ((v >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0) * mag
        };
        for _ in 0..20_000 {
            let p = [rnd(), rnd(), rnd(), rnd()];
            for d in 1..=4 {
                let n = noise(&p[..d]).unwrap();
                assert!((0.0..=1.0).contains(&n), "{d}D {p:?}: {n}");
            }
        }
        // 2³¹ 未満では C の FASTFLOOR と `& 0xff` と同じ。2³¹ 以上では、浮動小数点数の番号を 256 で割った余り。
        assert_eq!(cell(2.5), (2.0, 2));
        assert_eq!(cell(-0.5), (-1.0, 255));
        assert_eq!(cell(0.0), (-1.0, 255));
        assert_eq!(cell(-1.0), (-2.0, 254));
        assert_eq!(cell(257.0), (257.0, 1));
        assert_eq!(cell(2_147_483_647.5), (2_147_483_647.0, 255));
        assert_eq!(cell(-2_147_483_647.5), (-2_147_483_648.0, 0));
        assert_eq!(cell(3e9 + 0.5), (3e9, (3e9_f64 % 256.0) as i32));
        assert_eq!(
            cell(-3e9 + 0.5),
            (-3e9, (-3e9_f64).rem_euclid(256.0) as i32)
        );
    }

    #[test]
    fn lua_noise_checks_arguments() {
        let s = script();
        let ok = r#"
            assert(type(noise(0.5)) == "number")
            assert(noise(0.5, 0.25, nil) == noise(0.5, 0.25))
            assert(noise(1, 2, 3, 4, nil, nil) == noise(1, 2, 3, 4))
        "#;
        s.lua().load(ok).exec().unwrap();
        for (src, want) in [
            ("noise()", "noise: number expected, got nil"),
            ("noise(nil, 1)", "noise: number expected, got nil"),
            ("noise(1, nil, 3)", "noise: number expected, got nil"),
            ("noise(\"1\")", "noise: number expected, got string"),
            ("noise(1, 2, 3, {})", "noise: number expected, got table"),
            ("noise(1, 2, 3, 4, 5)", "noise: too many arguments (max 4)"),
            (
                "noise(1, 2, 3, 4, nil, 6)",
                "noise: too many arguments (max 4)",
            ),
        ] {
            // エラーは、呼んだ側（壁紙の 1 行目）を指す。
            let e = lua_error(src);
            assert!(e.contains(&format!("wallpaper:1: {want}")), "{src}: {e}");
        }
    }

    #[test]
    fn lua_noise_hides_ffi() {
        let s = script();
        let check = r#"
            assert(ffi == nil)
            local ok = pcall(function() return getfenv(noise) end)
            assert(not ok)
            -- 引数の数を変えて呼んでも、数だけを返す。
            local a, b = noise(1.5, 2.5)
            assert(type(a) == "number" and b == nil)
        "#;
        s.lua().load(check).exec().unwrap();
    }
}
