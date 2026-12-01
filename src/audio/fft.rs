//! 2 のべき乗の長さの、複素数の FFT（radix-2・時間間引き、#81）。

use std::f32::consts::PI;

pub struct Fft {
    n: usize,
    /// e^(-2πik/n)（k = 0..n/2）の実部と虚部。
    twiddles: Vec<(f32, f32)>,
    /// ビット反転の並べ替えの相手。
    reversed: Vec<usize>,
}

impl Fft {
    /// `n` は 2 以上の 2 のべき乗。
    pub fn new(n: usize) -> Self {
        assert!(
            n >= 2 && n.is_power_of_two(),
            "FFT size must be a power of two"
        );
        let bits = n.trailing_zeros();
        let twiddles = (0..n / 2)
            .map(|k| {
                let a = -2.0 * PI * k as f32 / n as f32;
                (a.cos(), a.sin())
            })
            .collect();
        let reversed = (0..n)
            .map(|i| i.reverse_bits() >> (usize::BITS - bits))
            .collect();
        Self {
            n,
            twiddles,
            reversed,
        }
    }

    /// `re`・`im` を、その離散フーリエ変換 X[k] = Σ x[j]·e^(-2πijk/n) に置き換える（1/n では割らない）。
    pub fn transform(&self, re: &mut [f32], im: &mut [f32]) {
        let n = self.n;
        assert!(re.len() == n && im.len() == n);
        for (i, &j) in self.reversed.iter().enumerate() {
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= n {
            let half = len / 2;
            let step = n / len;
            for start in (0..n).step_by(len) {
                for k in 0..half {
                    let (wr, wi) = self.twiddles[k * step];
                    let (a, b) = (start + k, start + k + half);
                    let tr = re[b] * wr - im[b] * wi;
                    let ti = re[b] * wi + im[b] * wr;
                    re[b] = re[a] - tr;
                    im[b] = im[a] - ti;
                    re[a] += tr;
                    im[a] += ti;
                }
            }
            len *= 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 定義どおりに O(n²) で計算した離散フーリエ変換。
    fn naive(x: &[f32]) -> Vec<(f32, f32)> {
        let n = x.len();
        (0..n)
            .map(|k| {
                x.iter()
                    .enumerate()
                    .fold((0.0f64, 0.0f64), |(r, i), (j, &v)| {
                        let a = -2.0 * std::f64::consts::PI * (j * k) as f64 / n as f64;
                        (r + v as f64 * a.cos(), i + v as f64 * a.sin())
                    })
            })
            .map(|(r, i)| (r as f32, i as f32))
            .collect()
    }

    #[test]
    fn matches_the_definition() {
        for n in [2, 8, 64, 2048] {
            // 決まった並びの、周期のない値。
            let x: Vec<f32> = (0..n)
                .map(|i| ((i * 7919 % 1013) as f32 / 1013.0) - 0.5)
                .collect();
            let mut re = x.clone();
            let mut im = vec![0.0; n];
            Fft::new(n).transform(&mut re, &mut im);
            let want = naive(&x);
            let tol = 1e-4 * n as f32;
            for k in 0..n {
                assert!(
                    (re[k] - want[k].0).abs() < tol && (im[k] - want[k].1).abs() < tol,
                    "n={n} k={k}: got ({}, {}), want {:?}",
                    re[k],
                    im[k],
                    want[k]
                );
            }
        }
    }

    #[test]
    fn sine_goes_to_its_bin() {
        let n = 1024;
        let mut re: Vec<f32> = (0..n)
            .map(|i| (2.0 * PI * 10.0 * i as f32 / n as f32).cos())
            .collect();
        let mut im = vec![0.0; n];
        Fft::new(n).transform(&mut re, &mut im);
        let mag = |k: usize| re[k].hypot(im[k]);
        // cos は k=10 と k=n-10 に n/2 ずつ分かれる。
        assert!((mag(10) - n as f32 / 2.0).abs() < 1e-2);
        assert!((mag(n - 10) - n as f32 / 2.0).abs() < 1e-2);
        assert!(mag(11) < 1e-2 && mag(0) < 1e-2);
    }
}
