//! PC で鳴っている音（既定のシンクのモニター）のスペクトルと波形（#81）。
//!
//! - シェーダー: `@iChannelN audio` のチャンネルに、Shadertoy と同じ 512×2 のテクスチャーを渡す。
//!   y=0 がスペクトル、y=1 が波形
//! - Lua: `audio.spectrum(i)`・`audio.wave(i)`（i は 1〜512）で、テクスチャーと同じ値（0〜1）を読む
//!
//! 値の計算は Web Audio の `AnalyserNode` の既定（`fftSize` 2048・`smoothingTimeConstant` 0.8・
//! `minDecibels` -100・`maxDecibels` -30）に合わせる。Shadertoy は Analyser を既定のまま使っている
//! （Shadertoy の `effect.js` を移した実装で確かめた。#81 の 2026-12-01 のコメント）。
//!
//! 取り込みは別のスレッドで行い、描くときは最新のサンプルを読むだけにする。取り込めないとき
//! （ライブラリーやサーバーがない、接続が切れた）は、警告を 1 回出して無音にし、数秒おきにつなぎ直す。

mod fft;
mod pulse;

use std::ffi::CStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::stderr::elog;

/// テクスチャーの幅（スペクトルの本数と、波形のサンプル数）。
pub const WIDTH: usize = 512;
/// テクスチャーの高さ（y=0 がスペクトル、y=1 が波形）。
pub const HEIGHT: usize = 2;
/// FFT のサンプル数（Web Audio の `fftSize` の既定）。
const FFT_SIZE: usize = 2048;
/// 平滑化の係数（Web Audio の `smoothingTimeConstant` の既定）。
const SMOOTHING: f32 = 0.8;
/// 0 と 255 に写す dB（Web Audio の `minDecibels`・`maxDecibels` の既定）。
const MIN_DB: f32 = -100.0;
const MAX_DB: f32 = -30.0;
/// 取り込むサンプリング周波数。サーバーが出力の周波数から変換する。
const RATE: u32 = 48_000;
/// 1 回に読むフレーム数（48kHz で約 10.7 ms）。
const READ_FRAMES: usize = 512;
/// 取り込めなかったとき、つなぎ直すまでの時間。
const RETRY_INTERVAL: Duration = Duration::from_secs(3);

/// テクスチャーの中身。先頭の `WIDTH` 個がスペクトル、残りが波形（どちらも 0〜255）。
pub type Frame = [u8; WIDTH * HEIGHT];

/// 無音のときの中身。スペクトルは 0、波形は 128（振幅 0）。
pub const SILENT: Frame = {
    let mut f = [0u8; WIDTH * HEIGHT];
    let mut i = WIDTH;
    while i < WIDTH * HEIGHT {
        f[i] = 128;
        i += 1;
    }
    f
};

/// Blackman 窓（Web Audio の AnalyserNode と同じ α = 0.16）。
fn blackman(n: usize, size: usize) -> f32 {
    let alpha = 0.16f32;
    let (a0, a1, a2) = ((1.0 - alpha) / 2.0, 0.5, alpha / 2.0);
    let x = 2.0 * std::f32::consts::PI * n as f32 / size as f32;
    a0 - a1 * x.cos() + a2 * (2.0 * x).cos()
}

/// 平滑化した振幅を、`getByteFrequencyData` と同じく dB にして 0〜255 に写す。
fn spectrum_byte(magnitude: f32) -> u8 {
    let db = 20.0 * magnitude.log10();
    let v = (255.0 / (MAX_DB - MIN_DB) * (db - MIN_DB)).floor();
    // 振幅が 0 のときの -inf は 0 になる。
    if v.is_nan() {
        0
    } else {
        v.clamp(0.0, 255.0) as u8
    }
}

/// サンプル（-1〜1）を、`getByteTimeDomainData` と同じく 0〜255 に写す。
fn wave_byte(x: f32) -> u8 {
    let v = (128.0 * (1.0 + x)).floor();
    if v.is_nan() {
        128
    } else {
        v.clamp(0.0, 255.0) as u8
    }
}

/// 直近のサンプルから、テクスチャーの中身を計算する。平滑化のために前回の振幅を持つ。
pub struct Analyzer {
    fft: fft::Fft,
    window: Vec<f32>,
    re: Vec<f32>,
    im: Vec<f32>,
    /// 前回の平滑化した振幅（先頭の `WIDTH` 本だけ）。
    smoothed: [f32; WIDTH],
}

impl Default for Analyzer {
    fn default() -> Self {
        Self {
            fft: fft::Fft::new(FFT_SIZE),
            window: (0..FFT_SIZE).map(|n| blackman(n, FFT_SIZE)).collect(),
            re: vec![0.0; FFT_SIZE],
            im: vec![0.0; FFT_SIZE],
            smoothed: [0.0; WIDTH],
        }
    }
}

impl Analyzer {
    /// `samples` は古い順に並んだ、直近の `FFT_SIZE` 個のモノラルのサンプル。
    pub fn analyze(&mut self, samples: &[f32; FFT_SIZE]) -> Frame {
        for (i, (&x, &w)) in samples.iter().zip(&self.window).enumerate() {
            self.re[i] = x * w;
            self.im[i] = 0.0;
        }
        self.fft.transform(&mut self.re, &mut self.im);
        let mut frame = [0u8; WIDTH * HEIGHT];
        for k in 0..WIDTH {
            let magnitude = self.re[k].hypot(self.im[k]) / FFT_SIZE as f32;
            let mut s = SMOOTHING * self.smoothed[k] + (1.0 - SMOOTHING) * magnitude;
            if !s.is_finite() {
                s = 0.0;
            }
            self.smoothed[k] = s;
            frame[k] = spectrum_byte(s);
        }
        for (dst, &x) in frame[WIDTH..].iter_mut().zip(&samples[FFT_SIZE - WIDTH..]) {
            *dst = wave_byte(x);
        }
        frame
    }
}

/// 取り込みのスレッドと分け合う、直近のサンプル。
struct Ring {
    samples: [f32; FFT_SIZE],
    /// 次に書く位置（ここが一番古いサンプル）。
    next: usize,
}

impl Ring {
    fn push(&mut self, x: f32) {
        self.samples[self.next] = x;
        self.next = (self.next + 1) % FFT_SIZE;
    }

    fn clear(&mut self) {
        self.samples = [0.0; FFT_SIZE];
    }

    /// 古い順に並べたもの。
    fn ordered(&self) -> [f32; FFT_SIZE] {
        let mut out = [0.0; FFT_SIZE];
        let (old, new) = self.samples.split_at(self.next);
        out[..new.len()].copy_from_slice(new);
        out[new.len()..].copy_from_slice(old);
        out
    }
}

struct Shared {
    ring: Mutex<Ring>,
    /// 立てると、取り込みのスレッドが次の読み込みのあとで終わる。
    stop: AtomicBool,
}

impl Shared {
    fn ring(&self) -> std::sync::MutexGuard<'_, Ring> {
        self.ring.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// 取り込んだ音。作ると取り込みのスレッドを始め、消すと止める。
pub struct Input {
    shared: Arc<Shared>,
    analyzer: Analyzer,
    /// 最後に計算した時刻と中身。同じ時刻に描く出力では計算し直さない（平滑化を進めないため）。
    last: Option<(Instant, Frame)>,
}

impl Input {
    /// 既定のシンクのモニターから取り込み始める。
    pub fn start() -> Self {
        Self::start_with(pulse::LIBRARY)
    }

    fn start_with(library: &'static str) -> Self {
        let shared = Arc::new(Shared {
            ring: Mutex::new(Ring {
                samples: [0.0; FFT_SIZE],
                next: 0,
            }),
            stop: AtomicBool::new(false),
        });
        let s = shared.clone();
        let spawned = std::thread::Builder::new()
            .name("moonshade-audio".into())
            .spawn(move || capture(&s, library));
        if let Err(e) = spawned {
            elog!(
                "moonshade: warning: audio: cannot start the capture thread: {e}; audio is silent"
            );
        }
        Self {
            shared,
            analyzer: Analyzer::default(),
            last: None,
        }
    }

    /// 時刻 `now` のテクスチャーの中身。
    pub fn frame(&mut self, now: Instant) -> &Frame {
        if self.last.as_ref().is_none_or(|(t, _)| *t != now) {
            let samples = self.shared.ring().ordered();
            self.last = Some((now, self.analyzer.analyze(&samples)));
        }
        &self.last.as_ref().unwrap().1
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        // 読み込みはサーバー次第で戻らないことがあるので、スレッドの終わりは待たない。
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

/// 取り込みのスレッド。止めるまで、取り込めなければ `RETRY_INTERVAL` おきにつなぎ直す。
fn capture(shared: &Shared, library: &str) {
    let lib = match pulse::Library::open(library) {
        Ok(lib) => lib,
        Err(e) => {
            elog!("moonshade: warning: audio: {e}; audio is silent");
            return;
        }
    };
    let app: &CStr = c"moonshade";
    let device: &CStr = c"@DEFAULT_MONITOR@";
    let stream_name: &CStr = c"wallpaper audio input";
    let mut buf = vec![0.0f32; READ_FRAMES * 2];
    // 最後に出した警告。同じ状態が続く間は出し直さない。
    let mut failing = false;
    while !shared.stop.load(Ordering::Relaxed) {
        let error = match lib.connect(app, device, stream_name, RATE, READ_FRAMES) {
            Ok(mut stream) => {
                if failing {
                    failing = false;
                    elog!("moonshade: audio: connected again");
                }
                loop {
                    if shared.stop.load(Ordering::Relaxed) {
                        return;
                    }
                    if let Err(e) = stream.read(&mut buf) {
                        break format!("capture stopped: {e}");
                    }
                    let mut ring = shared.ring();
                    for [l, r] in buf.as_chunks::<2>().0 {
                        ring.push((l + r) * 0.5);
                    }
                }
            }
            Err(e) => format!("cannot connect to PulseAudio: {e}"),
        };
        shared.ring().clear();
        if !failing {
            failing = true;
            elog!(
                "moonshade: warning: audio: {error}; audio is silent, retrying every {} s",
                RETRY_INTERVAL.as_secs()
            );
        }
        // 止めたときにすぐ終われるよう、短く区切って待つ。
        let until = Instant::now() + RETRY_INTERVAL;
        while Instant::now() < until && !shared.stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    #[test]
    fn silence_is_zero_spectrum_and_centered_wave() {
        let mut a = Analyzer::default();
        assert_eq!(a.analyze(&[0.0; FFT_SIZE]), SILENT);
        assert_eq!(SILENT[0], 0);
        assert_eq!(SILENT[WIDTH], 128);
    }

    #[test]
    fn byte_conversions_follow_web_audio() {
        // -100 dB 以下は 0、-30 dB 以上は 255、間は floor(255/70·(dB+100))。
        assert_eq!(spectrum_byte(0.0), 0);
        assert_eq!(spectrum_byte(1e-6), 0);
        assert_eq!(spectrum_byte(1.0), 255);
        assert_eq!(spectrum_byte(10f32.powf(-65.0 / 20.0)), 127);
        assert_eq!(spectrum_byte(f32::NAN), 0);
        // floor(128·(1+x))。
        assert_eq!(wave_byte(0.0), 128);
        assert_eq!(wave_byte(-1.0), 0);
        assert_eq!(wave_byte(1.0), 255);
        assert_eq!(wave_byte(-0.5), 64);
        assert_eq!(wave_byte(2.0), 255);
    }

    #[test]
    fn blackman_matches_the_formula() {
        assert!(blackman(0, FFT_SIZE).abs() < 1e-6);
        assert!((blackman(FFT_SIZE / 2, FFT_SIZE) - 1.0).abs() < 1e-6);
    }

    /// 周波数 `bin`·RATE/FFT_SIZE、振幅 `amp` の正弦波。
    fn sine(bin: f32, amp: f32) -> [f32; FFT_SIZE] {
        std::array::from_fn(|i| amp * (2.0 * PI * bin * i as f32 / FFT_SIZE as f32).sin())
    }

    #[test]
    fn sine_peaks_at_its_bin_and_smooths_over_calls() {
        let mut a = Analyzer::default();
        let input = sine(100.0, 0.5);
        let first = a.analyze(&input);
        // 振幅 0.5 の正弦波の |X[k]|/N は 0.5/2·(Blackman 窓の平均 0.42)。1 回目は (1-0.8) 倍になる。
        let peak = (0..WIDTH).max_by_key(|&k| first[k]).unwrap();
        assert_eq!(peak, 100);
        let want = |m: f32| spectrum_byte(m);
        assert!(
            first[100].abs_diff(want(0.2 * 0.25 * 0.42)) <= 1,
            "{}",
            first[100]
        );
        // 同じ音が続くと、平滑化した振幅が本当の値に近づいていく。
        let mut last = first;
        for _ in 0..50 {
            last = a.analyze(&input);
        }
        assert!(last[100] > first[100]);
        assert!(last[100].abs_diff(want(0.25 * 0.42)) <= 1, "{}", last[100]);
        // 離れた周波数は小さい（窓で漏れが抑えられる）。
        assert!(last[300] < 10, "{}", last[300]);
        // 波形は直近の 512 サンプル。
        for (i, &b) in last[WIDTH..].iter().enumerate() {
            assert_eq!(b, wave_byte(input[FFT_SIZE - WIDTH + i]));
        }
    }

    #[test]
    fn ring_orders_oldest_first() {
        let mut r = Ring {
            samples: [0.0; FFT_SIZE],
            next: 0,
        };
        for i in 0..FFT_SIZE + 3 {
            r.push(i as f32);
        }
        let o = r.ordered();
        assert_eq!(o[0], 3.0);
        assert_eq!(o[FFT_SIZE - 1], (FFT_SIZE + 2) as f32);
        r.clear();
        assert_eq!(r.ordered(), [0.0; FFT_SIZE]);
    }

    #[test]
    fn missing_library_gives_silence() {
        let mut input = Input::start_with("libmoonshade-missing.so.0");
        let now = Instant::now();
        assert_eq!(input.frame(now), &SILENT);
        // 同じ時刻なら計算し直さない。
        assert_eq!(input.frame(now), &SILENT);
    }
}
