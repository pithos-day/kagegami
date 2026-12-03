//! `libpulse-simple.so.0` を実行時に dlopen して、音を取り込む（#81 の案 E）。
//!
//! unsafe はこのファイルの中だけにする。外に出すのは `Library`（読み込んだライブラリーの関数）と
//! `Stream`（取り込みの接続）だけで、どちらも安全な関数で使える。

use std::ffi::{CStr, CString, c_char, c_int, c_void};

/// 読み込むライブラリーの名前。PulseAudio と PipeWire（pipewire-pulse）のどちらでも使える。
pub const LIBRARY: &str = "libpulse-simple.so.0";

/// `pa_sample_spec`。
#[repr(C)]
struct SampleSpec {
    format: c_int,
    rate: u32,
    channels: u8,
}

/// `pa_buffer_attr`。
#[repr(C)]
struct BufferAttr {
    maxlength: u32,
    tlength: u32,
    prebuf: u32,
    minreq: u32,
    fragsize: u32,
}

/// `pa_simple_new`。
type NewFn = unsafe extern "C" fn(
    server: *const c_char,
    name: *const c_char,
    dir: c_int,
    dev: *const c_char,
    stream_name: *const c_char,
    ss: *const SampleSpec,
    map: *const c_void,
    attr: *const BufferAttr,
    error: *mut c_int,
) -> *mut c_void;
/// `pa_simple_read`。
type ReadFn = unsafe extern "C" fn(
    s: *mut c_void,
    data: *mut c_void,
    bytes: usize,
    error: *mut c_int,
) -> c_int;
/// `pa_simple_free`。
type FreeFn = unsafe extern "C" fn(s: *mut c_void);
/// `pa_strerror`（libpulse-simple が依存する libpulse にある）。
type StrErrorFn = unsafe extern "C" fn(error: c_int) -> *const c_char;

/// `PA_SAMPLE_FLOAT32NE`。
#[cfg(target_endian = "little")]
const SAMPLE_FLOAT32NE: c_int = 5;
#[cfg(target_endian = "big")]
const SAMPLE_FLOAT32NE: c_int = 6;
/// `PA_STREAM_RECORD`。
const STREAM_RECORD: c_int = 2;

/// 読み込んだ `libpulse-simple.so.0` の関数。ライブラリーは閉じない（プロセスの終わりまで読み込んだまま）。
#[derive(Clone, Copy)]
pub struct Library {
    new: NewFn,
    read: ReadFn,
    free: FreeFn,
    strerror: Option<StrErrorFn>,
}

impl Library {
    /// `name` のライブラリーを読み込み、使う関数を探す。
    pub fn open(name: &str) -> Result<Self, String> {
        let cname = CString::new(name).map_err(|e| e.to_string())?;
        // SAFETY: 名前は NUL で終わる文字列。返った handle は閉じずに持ち続けるので、
        // そこから探した関数のポインターはプロセスの終わりまで使える。
        unsafe {
            let h = libc::dlopen(cname.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
            if h.is_null() {
                return Err(dlerror());
            }
            let sym = |s: &CStr| {
                let p = libc::dlsym(h, s.as_ptr());
                if p.is_null() {
                    Err(format!("{name}: {} not found", s.to_string_lossy()))
                } else {
                    Ok(p)
                }
            };
            // SAFETY: どれも libpulse の公開している関数で、型は pulse/simple.h・pulse/error.h の宣言と同じ。
            let lib = Self {
                new: std::mem::transmute::<*mut c_void, NewFn>(sym(c"pa_simple_new")?),
                read: std::mem::transmute::<*mut c_void, ReadFn>(sym(c"pa_simple_read")?),
                free: std::mem::transmute::<*mut c_void, FreeFn>(sym(c"pa_simple_free")?),
                strerror: sym(c"pa_strerror")
                    .ok()
                    .map(|p| std::mem::transmute::<*mut c_void, StrErrorFn>(p)),
            };
            Ok(lib)
        }
    }

    /// PulseAudio のエラーの番号を文章にする。
    fn error_text(&self, error: c_int) -> String {
        let text = self.strerror.and_then(|f| {
            // SAFETY: pa_strerror は静的な文字列か NULL を返す。
            let p = unsafe { f(error) };
            (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
        });
        text.unwrap_or_else(|| format!("error {error}"))
    }

    /// `device` から、`rate` Hz・2 チャンネル・f32 で取り込む接続を作る。1 回の読み込みは `frames` フレームにする。
    pub fn connect(
        &self,
        app: &CStr,
        device: &CStr,
        stream: &CStr,
        rate: u32,
        frames: usize,
    ) -> Result<Stream, String> {
        let spec = SampleSpec {
            format: SAMPLE_FLOAT32NE,
            rate,
            channels: 2,
        };
        // fragsize 以外は既定（-1）にする。
        let attr = BufferAttr {
            maxlength: u32::MAX,
            tlength: u32::MAX,
            prebuf: u32::MAX,
            minreq: u32::MAX,
            fragsize: (frames * BYTES_PER_FRAME) as u32,
        };
        let mut error = 0;
        // SAFETY: 文字列は NUL で終わり、spec・attr・error はこの呼び出しの間だけ使われる。
        // server と channel map は NULL（既定）でよい。
        let s = unsafe {
            (self.new)(
                std::ptr::null(),
                app.as_ptr(),
                STREAM_RECORD,
                device.as_ptr(),
                stream.as_ptr(),
                &spec,
                std::ptr::null(),
                &attr,
                &mut error,
            )
        };
        if s.is_null() {
            return Err(self.error_text(error));
        }
        Ok(Stream { lib: *self, s })
    }
}

/// 1 フレーム（2 チャンネルの f32）のバイト数。
const BYTES_PER_FRAME: usize = 2 * std::mem::size_of::<f32>();

/// `pa_simple` の接続。作ったスレッドの中だけで使う（Send にしない）。
pub struct Stream {
    lib: Library,
    s: *mut c_void,
}

impl Stream {
    /// `buf`（左右が交互に並んだサンプル）がいっぱいになるまで読む。読めるまで待つ。
    pub fn read(&mut self, buf: &mut [f32]) -> Result<(), String> {
        assert!(buf.len().is_multiple_of(2));
        let mut error = 0;
        // SAFETY: s は pa_simple_new が返した、まだ解放していない接続。buf は書き込める
        // size_of_val(buf) バイトの領域で、f32 の並びは PA_SAMPLE_FLOAT32NE と同じ。
        let r = unsafe {
            (self.lib.read)(
                self.s,
                buf.as_mut_ptr().cast(),
                std::mem::size_of_val(buf),
                &mut error,
            )
        };
        if r < 0 {
            return Err(self.lib.error_text(error));
        }
        Ok(())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: s は pa_simple_new が返した接続で、ここで 1 回だけ解放する。
        unsafe { (self.lib.free)(self.s) };
    }
}

fn dlerror() -> String {
    // SAFETY: dlerror は直前のエラーの文字列か NULL を返す。
    let p = unsafe { libc::dlerror() };
    if p.is_null() {
        "dlopen failed".into()
    } else {
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_library_is_an_error() {
        let e = Library::open("libmoonshade-missing.so.0").err().unwrap();
        assert!(e.contains("libmoonshade-missing.so.0"), "{e}");
    }

    #[test]
    fn missing_function_is_an_error() {
        // libc はどの環境にもあるが、pa_simple_new はない。
        let e = Library::open("libc.so.6").err().unwrap();
        assert_eq!(e, "libc.so.6: pa_simple_new not found");
    }
}
