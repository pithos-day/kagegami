//! 壁紙スクリプト（LuaJIT）の実行環境。
//!
//! 出力ごとに独立した Lua state を 1 つ持つ。スクリプトに渡すのは画面・マウス・キーボードの情報とローカル時刻だけで、
//! ファイルや OS には触れられないようにしている。

#[cfg(test)]
use std::cell::Cell;
use std::cell::UnsafeCell;
use std::rc::Rc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use mlua::{Function, HookTriggers, Lua, LuaOptions, StdLib, Table, VmState};

use crate::lua_images::Images;
use crate::render::{Batch, Blend, ImageVertex, Vertex};

/// スクリプトの 1 回の呼び出しに許す時間。超えたらエラーにして止める。
const LOAD_BUDGET: Duration = Duration::from_secs(2);
pub const FRAME_BUDGET: Duration = Duration::from_millis(250);
/// 時間切れを確認する間隔（命令数）。
const HOOK_INTERVAL: u32 = 10_000;

/// 描画命令の区間が描くもの。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// 図形（`DrawList::batch`）。
    Shapes,
    /// i 番目の画像（`DrawList::images`）。
    Image(u32),
}

/// prelude が図形の頂点を書く場所（`buf`）と、そこに書いた頂点の数（`n`）。prelude.lua の
/// `moonshade_shapes` と同じ形。Script が Box で持ち、場所は動かない。prelude は ffi で `n` を読み書きし、
/// `buf[n]` に書く。`buf` は `DrawList::restart_shapes` だけが書き換える（#118）。
#[repr(C)]
struct ShapeCursor {
    buf: *mut Vertex,
    n: i32,
}

/// 同じものを同じブレンドで続けて描く区間。`start` と `quads` は、それぞれの頂点の列での四角形の番号と数。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub kind: Kind,
    pub blend: Blend,
    pub start: usize,
    pub quads: usize,
}

/// `DrawList` の図形の頂点・画像の頂点・区間の列を縮める条件（#108・#137）。図形や画像の多いフレームの
/// 後に、一時的に増えた領域を戻す。値は #138 で測って決めた（下限 1 万図形分・倍率 4・5 秒）。#141 で、
/// 画像の頂点と区間にも同じ値を使うことにした。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ShrinkPolicy {
    /// capacity（頂点数）がこれ以下なら縮めない。縮めるのもこの大きさまで。画像の頂点も同じ数、区間は
    /// その 1/4（四角形の数と同じ単位）を使う。
    min_capacity: usize,
    /// capacity が、使った量の最大（図形の頂点は `PRELUDE_CAP` を足したもの）のこの倍数を超えたら、
    /// 縮める候補にする。
    ratio: usize,
    /// 縮める候補の状態がこれだけ続いたら縮める。
    after: Duration,
}

impl Default for ShrinkPolicy {
    fn default() -> Self {
        let policy = Self {
            min_capacity: 10_000 * 4,
            ratio: 4,
            after: Duration::from_secs(5),
        };
        #[cfg(feature = "gpu-bench")]
        let policy = policy.with_env();
        policy
    }
}

#[cfg(feature = "gpu-bench")]
impl ShrinkPolicy {
    /// 計測用（#138）: `MOONSHADE_SHRINK_MIN_SHAPES`（下限、図形の数）と `MOONSHADE_SHRINK_RATIO`（倍率）で
    /// 値を変える。
    fn with_env(mut self) -> Self {
        let var = |name| {
            std::env::var(name)
                .ok()
                .and_then(|v| v.parse::<usize>().ok())
        };
        if let Some(n) = var("MOONSHADE_SHRINK_MIN_SHAPES") {
            self.min_capacity = n * 4;
        }
        if let Some(r) = var("MOONSHADE_SHRINK_RATIO") {
            self.ratio = r.max(1);
        }
        self
    }
}

/// 1 つの `Vec` を縮めるための状態（#108・#137）。
#[derive(Default)]
struct Shrinker {
    /// このフレームで入れた要素の最大。`clear()` で捨てた分も数える。
    frame_peak: usize,
    /// 縮める候補になったフレームの始めの時刻と、それから使った要素の最大（`extra` を足したもの）。
    idle: Option<(Instant, usize)>,
    /// 計測用（#138）: 前のフレームの始めの capacity。増えたら出力する。
    #[cfg(feature = "gpu-bench")]
    logged_capacity: usize,
}

impl Shrinker {
    /// 捨てる前の長さを、このフレームで使った量として記録する。
    fn record(&mut self, len: usize) {
        self.frame_peak = self.frame_peak.max(len);
    }

    /// 空にした `v` を、前のフレームで使った量を見て縮める。capacity が「使った量 + `extra`」の
    /// `ratio` 倍を超え、かつ `min` より大きい状態が `after` 続いたら、その間の最大（`min` 以上）に
    /// 合わせて縮める。`extra` は、次のフレームの始めに確保する空き（図形の頂点の `PRELUDE_CAP`）。
    fn end_frame<T>(
        &mut self,
        v: &mut Vec<T>,
        p: ShrinkPolicy,
        extra: usize,
        min: usize,
        now: Instant,
        _name: &str,
    ) {
        let peak = std::mem::take(&mut self.frame_peak);
        let cap = v.capacity();
        #[cfg(feature = "gpu-bench")]
        {
            if cap > self.logged_capacity {
                crate::stderr::elog!("grow: {_name} capacity {} -> {cap}", self.logged_capacity);
            }
            self.logged_capacity = cap;
        }
        let needed = peak + extra;
        if cap <= min || cap <= needed.saturating_mul(p.ratio) {
            self.idle = None;
            return;
        }
        let (since, max) = self.idle.get_or_insert((now, needed));
        *max = (*max).max(needed);
        if now.saturating_duration_since(*since) < p.after {
            return;
        }
        let target = (*max).max(min);
        self.idle = None;
        debug_assert!(v.is_empty());
        v.shrink_to(target);
        #[cfg(feature = "gpu-bench")]
        {
            crate::stderr::elog!("shrink: {_name} capacity {cap} -> {}", v.capacity());
            self.logged_capacity = v.capacity();
        }
    }
}

/// スクリプトが 1 フレームで積んだ描画命令。`segments` の順に描く。
pub struct DrawList {
    pub clear: Option<[f32; 3]>,
    pub batch: Batch,
    pub images: Vec<ImageVertex>,
    pub segments: Vec<Segment>,
    blend: Blend,
    shrink: ShrinkPolicy,
    shrink_vertices: Shrinker,
    shrink_images: Shrinker,
    shrink_segments: Shrinker,
}

/// フレームの始めの状態（`reset` の後と同じ）。今の色は白、混ぜ方は `Blend::Alpha`。
impl Default for DrawList {
    fn default() -> Self {
        Self {
            clear: None,
            batch: Batch {
                vertices: Vec::new(),
                color: [255; 4],
            },
            images: Vec::new(),
            segments: Vec::new(),
            blend: Blend::Alpha,
            shrink: ShrinkPolicy::default(),
            shrink_vertices: Shrinker::default(),
            shrink_images: Shrinker::default(),
            shrink_segments: Shrinker::default(),
        }
    }
}

impl DrawList {
    /// フレームの始めの状態（`default` と同じ）に戻す。図形の頂点・画像の頂点・区間の列は、`now` で
    /// 縮める条件（`ShrinkPolicy`）を満たしたときだけ縮め、それ以外は確保した領域を残す（#108・#137）。
    ///
    /// 図形の頂点の列を縮めると、prelude が持つ書き込み先（`ShapeCursor` の `buf`）は解放済みの領域を
    /// 指すので、Lua を動かす前に必ず `restart_shapes` を呼ぶ（`Script::frame`）。
    fn reset(&mut self, now: Instant) {
        self.discard();
        let p = self.shrink;
        self.shrink_vertices.end_frame(
            &mut self.batch.vertices,
            p,
            PRELUDE_CAP,
            p.min_capacity,
            now,
            "vertices",
        );
        // 画像も 1 枚 4 頂点なので、下限は図形の頂点と同じ数にする。区間は四角形の数と同じ単位。
        self.shrink_images
            .end_frame(&mut self.images, p, 0, p.min_capacity, now, "images");
        self.shrink_segments.end_frame(
            &mut self.segments,
            p,
            0,
            p.min_capacity / 4,
            now,
            "segments",
        );
        self.clear = None;
        self.batch.color = [255; 4];
        self.blend = Blend::Alpha;
    }

    /// 積んだ図形と画像を捨てる（`clear`）。
    fn discard(&mut self) {
        self.shrink_vertices.record(self.batch.vertices.len());
        self.shrink_images.record(self.images.len());
        self.shrink_segments.record(self.segments.len());
        self.batch.vertices.clear();
        self.images.clear();
        self.segments.clear();
    }

    /// prelude が次に図形の頂点を書く場所を、`batch.vertices` の終わりにする。後ろに PRELUDE_CAP 個分の
    /// 空きを確保してから、`cursor` の `buf` をそこに、`n` を 0 にする。`batch.vertices` の確保し直しで
    /// 場所が変わるので、`take`・`clear`・フレームの始めのたびに呼ぶ。`buf` と `n` は、ここで Rust が
    /// まとめて書き換え、Lua の命令を挟まない（途中でエラーが起きても、古い場所が残らない。#118）。
    fn restart_shapes(&mut self, cursor: *mut ShapeCursor) {
        let v = &mut self.batch.vertices;
        v.reserve(PRELUDE_CAP);
        // 安全性: len は capacity 以下なので、終わりを指すポインターは確保した範囲の中（か終わり）。
        // cursor は Script が持つ Box の中で動かず、prelude が書くのは Lua が動いている間だけ
        // （ここは Rust の関数の中なので、prelude は書いていない）。
        unsafe {
            (*cursor).buf = v.as_mut_ptr().add(v.len());
            (*cursor).n = 0;
        }
    }

    /// 図形と画像を合わせた四角形の数。
    pub fn quads(&self) -> usize {
        self.batch.quads() + self.images.len() / 4
    }

    /// 頂点の列の終わりに足した `quads` 個の四角形を、今のブレンドの区間に入れる。
    fn push(&mut self, kind: Kind, start: usize, quads: usize) {
        if let Some(last) = self.segments.last_mut()
            && last.kind == kind
            && last.blend == self.blend
        {
            debug_assert_eq!(last.start + last.quads, start);
            last.quads += quads;
            return;
        }
        self.segments.push(Segment {
            kind,
            blend: self.blend,
            start,
            quads,
        });
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

impl Button {
    fn name(self) -> &'static str {
        match self {
            Button::Left => "left",
            Button::Right => "right",
            Button::Middle => "middle",
        }
    }
}

/// `keyboard.down` が読むキーの状態（#69）。
#[derive(Default)]
struct KeyboardState {
    /// 押しているキーの名前。
    down: Vec<&'static str>,
    /// `keyboard.down` を一度でも呼んだか。呼んだら、壁紙にキーボードのフォーカスを受け取れるようにする。
    used: bool,
}

/// `audio.spectrum`・`audio.wave` が読む音（#81）。
struct AudioState {
    /// テクスチャーと同じ中身（先頭の 512 個がスペクトル、残りが波形）。
    frame: crate::audio::Frame,
    /// どちらかを一度でも呼んだか。呼んだら、音を取り込み始める。
    used: bool,
}

/// `audio.spectrum`・`audio.wave` の関数。`offset` は `AudioState::frame` の中の位置。
fn audio_reader(lua: &Lua, name: &'static str, offset: usize) -> mlua::Result<Function> {
    use crate::audio::WIDTH;
    lua.create_function(move |lua, i: mlua::Value| {
        let i = match i {
            mlua::Value::Integer(i) => i as f64,
            mlua::Value::Number(n) => n,
            v => {
                return Err(mlua::Error::runtime(format!(
                    "audio.{name}: expected an index from 1 to {WIDTH}, got {}",
                    v.type_name()
                )));
            }
        };
        if !(i >= 1.0 && i <= WIDTH as f64 && i.fract() == 0.0) {
            return Err(mlua::Error::runtime(format!(
                "audio.{name}: index {i} is out of range (1 to {WIDTH})"
            )));
        }
        let mut a = lua.app_data_mut::<AudioState>().unwrap();
        a.used = true;
        Ok(a.frame[offset + i as usize - 1] as f64 / 255.0)
    })
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MouseState {
    pub x: f32,
    pub y: f32,
    pub inside: bool,
    pub left: bool,
    pub right: bool,
    pub middle: bool,
    /// 最後にドラッグを始めた位置（左上原点）。一度も押していなければ 0（#13）。
    pub press_x: f32,
    pub press_y: f32,
    /// どれかのボタン（左・右・中・4・5 など）を押している間 true（#13）。
    pub dragging: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum MouseEvent {
    Pressed(f32, f32, Button),
    Released(f32, f32, Button),
}

struct Deadline(Instant);

/// スクリプトを実行し始めた時刻（プロセス起動からのミリ秒 + 1）。実行していなければ 0。
static BUSY_SINCE: AtomicU64 = AtomicU64::new(0);
static EPOCH: OnceLock<Instant> = OnceLock::new();

fn now_ms() -> u64 {
    EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// スクリプトの実行中であることを watchdog に知らせる。
struct BusyGuard;

impl BusyGuard {
    fn new() -> Self {
        BUSY_SINCE.store(now_ms(), Ordering::Relaxed);
        BusyGuard
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        BUSY_SINCE.store(0, Ordering::Relaxed);
    }
}

/// watchdog が終了させたときの終了コード。再起動するかどうかの判断に使う。
pub const WATCHDOG_EXIT_CODE: i32 = 3;

/// スクリプトが `limit` 以上戻ってこなければプロセスを終了させる見張りスレッドを起動する。
///
/// JIT コンパイルされたループは hook では止まらないため、これが最後の歯止めになる。
/// Lua を外から安全に止める手段はないので、終了して再起動（systemd の Restart= など）に任せる。
pub fn spawn_watchdog(limit: Duration) {
    now_ms();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let since = BUSY_SINCE.load(Ordering::Relaxed);
            if since != 0 && now_ms().saturating_sub(since) > limit.as_millis() as u64 {
                crate::stderr::elog!(
                    "moonshade: wallpaper script did not return for {}s, exiting",
                    limit.as_secs()
                );
                // メインスレッドは Lua の中で止まっているので、後始末をせずに終了する。
                unsafe { libc::_exit(WATCHDOG_EXIT_CODE) };
            }
        }
    });
}

pub struct Script {
    // lua を先に drop する（prelude が _image_buf と shapes を指しているため、宣言順を変えないこと）。
    lua: Lua,
    screen: Table,
    mouse: Table,
    /// JIT コンパイラーが有効か。テストで確かめるためだけに持つ。
    #[cfg(test)]
    jit_enabled: bool,
    begin: Function,
    finish: Function,
    /// prelude が ffi で直接書き込む画像の頂点バッファー。確保した後は動かさない。
    _image_buf: Box<[ImageVertex]>,
    /// prelude が図形の頂点を書く場所と数。確保した後は動かさない。
    shapes: Box<UnsafeCell<ShapeCursor>>,
    images: Rc<Images>,
    /// テスト用（#160）: 1 フレームの呼び出しに許す時間。普段は `FRAME_BUDGET`。
    #[cfg(test)]
    frame_budget: Cell<Duration>,
}

/// 壁紙スクリプトに見せないグローバル。ファイル読み込みや別環境への抜け道になるもの。
/// テスト用（#142）: `jit` の表を残す registry の名前。
#[cfg(test)]
const TEST_JIT: &str = "moonshade_test_jit";

/// テスト用（#142）: JIT を止め（`jit.off`）、コンパイルしたコードを捨てる（`jit.flush`）。JIT で
/// コンパイルされた部分では命令ごとの hook が呼ばれないので、hook で数える命令の数が、どこがコンパイル
/// されたかによって Lua の状態ごとに変わる。止めた後は、同じスクリプトなら毎回同じ数になる。
#[cfg(test)]
fn test_jit_off(lua: &Lua) -> mlua::Result<()> {
    let jit: Table = lua.named_registry_value(TEST_JIT)?;
    jit.get::<Function>("off")?.call::<()>(())?;
    jit.get::<Function>("flush")?.call::<()>(())
}

const REMOVED_GLOBALS: &[&str] = &[
    "dofile",
    "loadfile",
    "load",
    "loadstring",
    "require",
    "module",
    "getfenv",
    "setfenv",
    "collectgarbage",
    "gcinfo",
    "newproxy",
    "jit",
    "ffi",
    // LuaJIT の基本ライブラリに含まれる。hook はスレッドごとなので、コルーチンの中では時間制限が効かない。
    "coroutine",
];

/// 1 フレームに描ける図形の上限。暴走したループでメモリを使い尽くさないようにする。
pub const MAX_FRAME_QUADS: usize = 1_000_000;

/// prelude の頂点バッファーの容量（頂点数、4 の倍数）。満杯になるたびに DrawList へ移す。
/// 図形と画像で同じ数にする。
const PRELUDE_CAP: usize = 4096;

/// prelude に渡す Rust の関数。
struct HostFns {
    take: Function,
    take_images: Function,
    clear: Function,
    blend: Function,
}

/// `take` と `take_images` の共通部分: 頂点の数と時間と図形の数を確かめる。
fn check_take(lua: &Lua, dl: &DrawList, n: i64) -> mlua::Result<()> {
    if n < 0 || n as usize > PRELUDE_CAP || n % 4 != 0 {
        return Err(mlua::Error::runtime(format!(
            "internal: bad vertex count {n}"
        )));
    }
    // JIT コンパイルされた描画ループは hook では止まらないが、ここは必ず通るので時間もここで確かめる。
    if lua
        .app_data_ref::<Deadline>()
        .is_some_and(|d| Instant::now() > d.0)
    {
        return Err(mlua::Error::runtime("time limit exceeded"));
    }
    if dl.quads() + n as usize / 4 > MAX_FRAME_QUADS {
        return Err(mlua::Error::runtime(format!(
            "too many shapes in one frame (max {MAX_FRAME_QUADS})"
        )));
    }
    Ok(())
}

fn host_fns(
    lua: &Lua,
    shapes: *mut ShapeCursor,
    image_buf: *mut ImageVertex,
    images: usize,
) -> mlua::Result<HostFns> {
    // prelude は `batch.vertices` の終わりの空き（`shapes` の `buf`）に直接書く。`take()` は、
    // 書いた n 個（`shapes` の `n`）を `batch.vertices` に入れ、`buf` と `n` を次に書く場所に書き換える。
    let shapes = shapes as usize;
    let take = lua.create_function(move |lua, ()| {
        let cursor = shapes as *mut ShapeCursor;
        // 安全性: cursor は Script が持つ Box の中で動かない（restart_shapes と同じ）。
        let n = unsafe { (*cursor).n } as i64;
        let mut dl = lua.app_data_mut::<DrawList>().unwrap();
        check_take(lua, &dl, n)?;
        let start = dl.batch.quads();
        let v = &mut dl.batch.vertices;
        if v.len() + n as usize > v.capacity() {
            return Err(mlua::Error::runtime("internal: vertex buffer overrun"));
        }
        // 安全性: restart_shapes が空きを PRELUDE_CAP 個分確保してから場所を渡し、prelude は n 個
        // （PRELUDE_CAP 以下、check_take で確かめた）をそこに書いた。Vertex はどのバイト列でもよい。
        unsafe { v.set_len(v.len() + n as usize) };
        dl.push(Kind::Shapes, start, n as usize / 4);
        dl.restart_shapes(cursor);
        Ok(())
    })?;
    let image_base = image_buf as usize;
    let take_images = lua.create_function(move |lua, (n, i): (i64, i64)| {
        let mut dl = lua.app_data_mut::<DrawList>().unwrap();
        check_take(lua, &dl, n)?;
        if i < 0 || i as usize >= images {
            return Err(mlua::Error::runtime(format!(
                "internal: bad image index {i}"
            )));
        }
        // 安全性: image_buf は PRELUDE_CAP 個の ImageVertex を持つ Box で、Script が生きている間は動かない。
        let src =
            unsafe { std::slice::from_raw_parts(image_base as *const ImageVertex, n as usize) };
        let start = dl.images.len() / 4;
        dl.images.extend_from_slice(src);
        dl.push(Kind::Image(i as u32), start, n as usize / 4);
        Ok(())
    })?;
    let clear = lua.create_function(move |lua, (r, g, b): (f32, f32, f32)| {
        let mut dl = lua.app_data_mut::<DrawList>().unwrap();
        dl.discard();
        dl.clear = Some([r, g, b]);
        dl.restart_shapes(shapes as *mut ShapeCursor);
        Ok(())
    })?;
    let blend = lua.create_function(|lua, mode: mlua::Value| {
        let blend = match mode.as_string().map(|s| s.as_bytes().to_vec()).as_deref() {
            Some(b"alpha") => Blend::Alpha,
            Some(b"add") => Blend::Add,
            _ => return Err(mlua::Error::runtime("blend: expected \"alpha\" or \"add\"")),
        };
        lua.app_data_mut::<DrawList>().unwrap().blend = blend;
        Ok(())
    })?;
    Ok(HostFns {
        take,
        take_images,
        clear,
        blend,
    })
}

/// 描画関数（color, line など）を prelude.lua で作り、グローバルに置く。
///
/// prelude は ffi で `shapes` の `buf`（図形）と `image_buf`（画像）に直接頂点を書き、満杯になったときや
/// フレームの終わりに `take()`・`take_images(n, 画像の番号)` で DrawList へ移す。
/// ffi は prelude の upvalue にしか残らない。
/// Lua の `date()`: 呼んだ時点のローカル時刻を、`os.date("*t")` と同じ形の表で返す（#82）。
/// 書式の文字列は受け付けない。
fn lua_date(lua: &Lua, args: mlua::Variadic<mlua::Value>) -> mlua::Result<Table> {
    if args.iter().any(|v| !v.is_nil()) {
        return Err(mlua::Error::runtime(
            "date: takes no arguments (format strings are not supported)",
        ));
    }
    let t = crate::clock::local_now()
        .ok_or_else(|| mlua::Error::runtime("date: cannot read the local time"))?;
    date_table(lua, &t)
}

fn date_table(lua: &Lua, t: &crate::clock::LocalTime) -> mlua::Result<Table> {
    let tbl = lua.create_table_with_capacity(0, 11)?;
    tbl.set("year", t.year)?;
    tbl.set("month", t.month)?;
    tbl.set("day", t.day)?;
    tbl.set("hour", t.hour)?;
    tbl.set("min", t.min)?;
    tbl.set("sec", t.sec)?;
    tbl.set("wday", t.wday)?;
    tbl.set("yday", t.yday)?;
    tbl.set("isdst", t.isdst)?;
    tbl.set("frac", t.frac)?;
    tbl.set("utcoff", t.utcoff)?;
    Ok(tbl)
}

fn install_prelude(
    lua: &Lua,
    shapes: *mut ShapeCursor,
    image_buf: *mut ImageVertex,
    images: &Images,
) -> mlua::Result<(Function, Function)> {
    let host = host_fns(lua, shapes, image_buf, images.len())?;
    // 名前 → 番号（0 始まり）と、番号（1 始まり）→ 幅・高さ。名前の表と番号の表は分けておく。
    let index = lua.create_table()?;
    let widths = lua.create_table()?;
    let heights = lua.create_table()?;
    for (i, (name, w, h)) in images.sizes().enumerate() {
        index.raw_set(name, i)?;
        widths.raw_set(i + 1, w)?;
        heights.raw_set(i + 1, h)?;
    }
    let g = lua.globals();
    let ffi: Table = g.get("ffi")?;
    let math: Table = g.get("math")?;
    let (api, host): (Table, Table) = lua
        .load(include_str!("prelude.lua"))
        .set_name("=moonshade")
        .set_environment(lua.create_table()?)
        .call((
            ffi,
            mlua::LightUserData(shapes.cast()),
            mlua::LightUserData(image_buf.cast()),
            PRELUDE_CAP,
            host.take,
            host.take_images,
            host.clear,
            host.blend,
            {
                let t = lua.create_table()?;
                t.set("index", index)?;
                t.set("w", widths)?;
                t.set("h", heights)?;
                t
            },
            math.get::<Function>("sqrt")?,
            math.get::<Function>("cos")?,
            math.get::<Function>("sin")?,
            g.get::<Function>("error")?,
            g.get::<Function>("type")?,
            g.get::<Function>("select")?,
        ))?;
    for name in [
        "color",
        "circle",
        "line",
        "rect",
        "ellipse",
        "arc",
        "triangle",
        "polygon",
        "gradient",
        "radial",
        "image",
        "subimage",
        "imagesize",
        "clear",
        "blend",
        "translate",
        "rotate",
        "scale",
        "origin",
        "push",
        "pop",
        "transformPoint",
        "inverseTransformPoint",
    ] {
        g.set(name, api.get::<Function>(name)?)?;
    }
    Ok((host.get("begin")?, host.get("finish")?))
}

/// JIT コンパイラーが有効かを返す。無効なら警告を出す。
fn check_jit(lua: &Lua) -> mlua::Result<bool> {
    let jit: Table = lua.globals().get("jit")?;
    let jit_enabled: bool = jit.get::<Function>("status")?.call(())?;
    if !jit_enabled {
        crate::stderr::elog!("moonshade: warning: LuaJIT JIT compiler is disabled");
    }
    Ok(jit_enabled)
}

/// サンドボックス: `string.dump` を消し、関数をバイトコードにできないようにする。
fn remove_string_dump(lua: &Lua) -> mlua::Result<()> {
    let string: Table = lua.globals().get("string")?;
    string.raw_set("dump", mlua::Nil)
}

/// 出力ごと・読み直すごとに乱数を変える（スクリプトが種を選ばなくても違う並びになるように）。
fn seed_random(lua: &Lua, seed: u64) -> mlua::Result<()> {
    let math: Table = lua.globals().get("math")?;
    math.get::<Function>("randomseed")?
        .call::<()>((seed % (1 << 52)) as f64)
}

/// print は stderr に出力名付きで出す。
fn install_print(lua: &Lua, output: &str) -> mlua::Result<()> {
    let prefix = format!("[{output}]");
    lua.globals().set(
        "print",
        lua.create_function(move |_, args: mlua::Variadic<mlua::Value>| {
            let parts: Vec<String> = args
                .iter()
                .map(|v| v.to_string().unwrap_or_else(|_| "?".into()))
                .collect();
            crate::stderr::elog!("{prefix} {}", parts.join("\t"));
            Ok(())
        })?,
    )
}

/// `noise` を置く。グローバルの `ffi` を使うので、`remove_globals` より前に呼ぶ。
fn install_noise(lua: &Lua) -> mlua::Result<()> {
    let g = lua.globals();
    g.set("noise", crate::lua_noise::lua_function(lua, g.get("ffi")?)?)
}

/// サンドボックス: `REMOVED_GLOBALS` を消す。グローバルの `ffi`・`jit` を読む処理（prelude・`noise`・
/// テスト用の `TEST_JIT`）の後に呼ぶ。
fn remove_globals(lua: &Lua) -> mlua::Result<()> {
    let g = lua.globals();
    for name in REMOVED_GLOBALS {
        g.raw_set(*name, mlua::Nil)?;
    }
    Ok(())
}

/// `screen` の表を作ってグローバルに置き、返す。
fn install_screen(lua: &Lua, output: &str, screen_size: (u32, u32)) -> mlua::Result<Table> {
    let screen = lua.create_table()?;
    screen.set("w", screen_size.0)?;
    screen.set("h", screen_size.1)?;
    screen.set("output", output)?;
    lua.globals().set("screen", &screen)?;
    Ok(screen)
}

/// `keyboard` の表を置き、`KeyboardState` を用意する。
fn install_keyboard(lua: &Lua) -> mlua::Result<()> {
    lua.set_app_data(KeyboardState::default());
    let keyboard = lua.create_table()?;
    keyboard.set("down", lua.create_function(keyboard_down)?)?;
    lua.globals().set("keyboard", &keyboard)
}

/// `keyboard.down(name)`: キー `name` を押しているか。
fn keyboard_down(lua: &Lua, name: mlua::Value) -> mlua::Result<bool> {
    let name = match &name {
        mlua::Value::String(s) => s.to_str()?.to_string(),
        v => {
            return Err(mlua::Error::runtime(format!(
                "keyboard.down: expected a key name, got {}",
                v.type_name()
            )));
        }
    };
    if !crate::keyboard::is_key_name(&name) {
        return Err(mlua::Error::runtime(format!(
            "keyboard.down: unknown key name {name:?}"
        )));
    }
    let mut k = lua.app_data_mut::<KeyboardState>().unwrap();
    k.used = true;
    Ok(k.down.contains(&name.as_str()))
}

/// `audio` の表を置き、`AudioState` を用意する。
fn install_audio(lua: &Lua) -> mlua::Result<()> {
    lua.set_app_data(AudioState {
        frame: crate::audio::SILENT,
        used: false,
    });
    let audio = lua.create_table()?;
    audio.set("spectrum", audio_reader(lua, "spectrum", 0)?)?;
    audio.set("wave", audio_reader(lua, "wave", crate::audio::WIDTH)?)?;
    lua.globals().set("audio", &audio)
}

/// 無限ループ対策。`Deadline` を過ぎたらエラーにする。JIT コンパイルされたコードでは呼ばれないことが
/// あるので、最終的な歯止めは main 側の watchdog が担う。
fn install_time_limit_hook(lua: &Lua) -> mlua::Result<()> {
    lua.set_hook(
        HookTriggers::new().every_nth_instruction(HOOK_INTERVAL),
        |lua, _| match lua.app_data_ref::<Deadline>() {
            Some(d) if Instant::now() > d.0 => Err(mlua::Error::runtime("time limit exceeded")),
            _ => Ok(VmState::Continue),
        },
    )
}

impl Script {
    /// 画像を指定しない壁紙（テスト用）。
    #[cfg(test)]
    pub fn from_source(
        src: &str,
        chunk_name: &str,
        output: &str,
        seed: u64,
        screen_size: (u32, u32),
    ) -> Result<Self, String> {
        Self::with_images(
            src,
            chunk_name,
            output,
            seed,
            screen_size,
            Rc::new(Images::default()),
            Some(crate::cli::DEFAULT_MEMORY_LIMIT),
        )
    }

    /// `output` は出力の名前、`screen_size` は `screen.w`・`screen.h`（出力のピクセルサイズ）。
    /// `images` は `-- @image` で指定した画像（`Images::load` で読んだもの）。
    /// `memory_limit` は Lua のヒープの上限（バイト、`--memory`）。暴走した壁紙がメモリーを使い切らない
    /// ようにする（#120・#132）。None は上限なし。頂点や画像など Rust 側で持つメモリーは数えない。
    pub fn with_images(
        src: &str,
        chunk_name: &str,
        output: &str,
        seed: u64,
        screen_size: (u32, u32),
        images: Rc<Images>,
        memory_limit: Option<u64>,
    ) -> Result<Self, String> {
        // LuaJIT は jit ライブラリを開いたときに JIT コンパイラーを有効にするので、JIT も読み込む。
        // スクリプトから jit.off() などを呼べないよう、読み込んだ後にグローバルから外す。
        // ffi は描画関数（prelude）の中だけで使い、読み込んだ後にグローバルから外す。
        // ffi を開くには mlua の safe モードを外す必要がある。
        let libs =
            StdLib::MATH | StdLib::STRING | StdLib::TABLE | StdLib::BIT | StdLib::JIT | StdLib::FFI;
        let lua = unsafe { Lua::unsafe_new_with(libs, LuaOptions::default()) };
        // mlua は 0 を上限なしとして扱う。
        let limit = memory_limit.map_or(0, |l| usize::try_from(l).unwrap_or(usize::MAX));
        lua.set_memory_limit(limit).map_err(|e| e.to_string())?;
        let _busy = BusyGuard::new();
        let script =
            Self::setup(lua, output, seed, screen_size, images).map_err(|e| e.to_string())?;
        script
            .lua
            .set_app_data(Deadline(Instant::now() + LOAD_BUDGET));
        script
            .lua
            .load(src)
            .set_name(format!("@{chunk_name}"))
            .set_mode(mlua::chunk::ChunkMode::Text)
            .exec()
            .map_err(|e| e.to_string())?;
        script.call("load", ()).map_err(|e| e.to_string())?;
        Ok(script)
    }

    fn setup(
        lua: Lua,
        output: &str,
        seed: u64,
        screen_size: (u32, u32),
        images: Rc<Images>,
    ) -> mlua::Result<Self> {
        let image_buf = vec![ImageVertex::default(); PRELUDE_CAP].into_boxed_slice();
        let image_buf_ptr = image_buf.as_ptr() as *mut ImageVertex;
        let shapes = Box::new(UnsafeCell::new(ShapeCursor {
            buf: std::ptr::null_mut(),
            n: 0,
        }));
        // テストのときだけ `Self::jit_enabled` に残す。
        #[cfg_attr(not(test), allow(unused_variables))]
        let jit_enabled = check_jit(&lua)?;
        remove_string_dump(&lua)?;
        seed_random(&lua, seed)?;
        install_print(&lua, output)?;

        lua.set_app_data(DrawList::default());
        lua.app_data_mut::<DrawList>()
            .unwrap()
            .restart_shapes(shapes.get());
        let (begin, finish) = install_prelude(&lua, shapes.get(), image_buf_ptr, &images)?;
        install_noise(&lua)?;
        // テスト用（#142）: `jit` の表を、スクリプトから届かない registry に残す（`test_jit_off`）。
        #[cfg(test)]
        lua.set_named_registry_value(TEST_JIT, lua.globals().get::<Table>("jit")?)?;
        remove_globals(&lua)?;

        let screen = install_screen(&lua, output, screen_size)?;
        let mouse = lua.create_table()?;
        lua.globals().set("mouse", &mouse)?;
        install_keyboard(&lua)?;
        install_audio(&lua)?;
        lua.globals().set("date", lua.create_function(lua_date)?)?;
        install_time_limit_hook(&lua)?;

        let s = Self {
            lua,
            screen,
            mouse,
            #[cfg(test)]
            jit_enabled,
            begin,
            finish,
            _image_buf: image_buf,
            shapes,
            images,
            #[cfg(test)]
            frame_budget: Cell::new(FRAME_BUDGET),
        };
        s.set_mouse(&MouseState::default())
            .map_err(mlua::Error::runtime)?;
        Ok(s)
    }

    fn call(&self, name: &str, args: impl mlua::IntoLuaMulti) -> mlua::Result<()> {
        match self.lua.globals().raw_get::<Option<Function>>(name)? {
            Some(f) => f.call(args),
            None => Ok(()),
        }
    }

    // `set_screen`・`set_mouse` はフレームの外（`BusyGuard` の外）で呼ばれるので、
    // `raw_set` で書き、スクリプトが付けた `__newindex` を呼ばない（#119）。
    pub fn set_screen(&self, screen_size: (u32, u32)) -> Result<(), String> {
        (|| -> mlua::Result<()> {
            self.screen.raw_set("w", screen_size.0)?;
            self.screen.raw_set("h", screen_size.1)
        })()
        .map_err(|e| e.to_string())
    }

    pub fn set_mouse(&self, m: &MouseState) -> Result<(), String> {
        (|| -> mlua::Result<()> {
            self.mouse.raw_set("x", m.x)?;
            self.mouse.raw_set("y", m.y)?;
            self.mouse.raw_set("inside", m.inside)?;
            self.mouse.raw_set("left", m.left)?;
            self.mouse.raw_set("right", m.right)?;
            self.mouse.raw_set("middle", m.middle)?;
            self.mouse.raw_set("press_x", m.press_x)?;
            self.mouse.raw_set("press_y", m.press_y)?;
            self.mouse.raw_set("dragging", m.dragging)
        })()
        .map_err(|e| e.to_string())
    }

    /// `keyboard.down` で読む、押しているキーの名前。
    pub fn set_keys(&self, names: Vec<&'static str>) {
        self.lua.app_data_mut::<KeyboardState>().unwrap().down = names;
    }

    /// `keyboard.down` を一度でも呼んだか（読み込みのときも含む）。
    pub fn uses_keyboard(&self) -> bool {
        self.lua.app_data_ref::<KeyboardState>().unwrap().used
    }

    /// `audio.spectrum`・`audio.wave` で読む音。
    pub fn set_audio(&self, frame: &crate::audio::Frame) {
        self.lua.app_data_mut::<AudioState>().unwrap().frame = *frame;
    }

    /// `audio.spectrum`・`audio.wave` を一度でも呼んだか（読み込みのときも含む）。
    pub fn uses_audio(&self) -> bool {
        self.lua.app_data_ref::<AudioState>().unwrap().used
    }

    /// マウスのボタン操作をコールバックに渡す。
    pub fn mouse_event(&self, ev: MouseEvent) -> Result<(), String> {
        let _busy = BusyGuard::new();
        self.lua
            .set_app_data(Deadline(Instant::now() + self.frame_budget()));
        match ev {
            MouseEvent::Pressed(x, y, b) => self.call("mousepressed", (x, y, b.name())),
            MouseEvent::Released(x, y, b) => self.call("mousereleased", (x, y, b.name())),
        }
        .map_err(|e| e.to_string())
    }

    /// 1 フレームの呼び出し（`frame`・`mouse_event`）に許す時間。
    fn frame_budget(&self) -> Duration {
        #[cfg(test)]
        return self.frame_budget.get();
        #[cfg(not(test))]
        FRAME_BUDGET
    }

    /// テスト用（#160）: 1 フレームの呼び出しに許す時間を延ばす。図形を大量に描くテストが、遅い環境
    /// （CI の debug ビルド）で時間制限に当たらないようにする。時間制限を確かめるテストでは使わない。
    #[cfg(test)]
    pub(crate) fn relax_frame_budget(&self) {
        self.frame_budget.set(Duration::from_secs(60));
    }

    /// `-- @image` で指定した画像。
    pub fn images(&self) -> &Images {
        &self.images
    }

    /// 計測用（#86、`noise_bench`）: Lua の状態。
    #[cfg(test)]
    pub(crate) fn lua(&self) -> &Lua {
        &self.lua
    }

    /// Lua が使っているメモリ（バイト）。
    pub fn used_memory(&self) -> usize {
        self.lua.used_memory()
    }

    /// update と draw を呼び、積まれた描画命令を返す。
    pub fn frame(&self, dt: f64) -> Result<mlua::AppDataRef<'_, DrawList>, String> {
        let _busy = BusyGuard::new();
        self.lua
            .set_app_data(Deadline(Instant::now() + self.frame_budget()));
        {
            let mut dl = self.lua.app_data_mut::<DrawList>().unwrap();
            dl.reset(Instant::now());
            // reset で縮めたときは、buf が解放済みの領域を指すので、Lua を動かす前に場所を取り直す。
            dl.restart_shapes(self.shapes.get());
        }
        self.begin.call::<()>(()).map_err(|e| e.to_string())?;
        self.call("update", dt).map_err(|e| e.to_string())?;
        self.call("draw", ()).map_err(|e| e.to_string())?;
        self.finish.call::<()>(()).map_err(|e| e.to_string())?;
        Ok(self.lua.app_data_ref::<DrawList>().unwrap())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Result<Script, String> {
        Script::from_source(src, "test", "TEST-1", 1, (800, 600))
    }

    fn seg(kind: Kind, blend: Blend, start: usize, quads: usize) -> Segment {
        Segment {
            kind,
            blend,
            start,
            quads,
        }
    }

    /// 積んだ後に `reset` した DrawList と、`default` の DrawList の状態が同じ。
    #[test]
    fn reset_matches_default() {
        let mut dl = DrawList {
            clear: Some([0.1, 0.2, 0.3]),
            batch: Batch {
                vertices: vec![Vertex::default()],
                color: [1, 2, 3, 4],
            },
            images: vec![ImageVertex::default()],
            segments: vec![seg(Kind::Shapes, Blend::Add, 0, 1)],
            blend: Blend::Add,
            ..DrawList::default()
        };
        dl.reset(Instant::now());
        let d = DrawList::default();
        assert_eq!(d.batch.color, [255; 4]);
        assert_eq!(dl.clear, d.clear);
        assert_eq!(dl.batch.color, d.batch.color);
        assert_eq!(dl.batch.vertices.len(), d.batch.vertices.len());
        assert_eq!(dl.images.len(), d.images.len());
        assert_eq!(dl.segments, d.segments);
        assert_eq!(dl.blend, d.blend);
    }

    /// 縮める条件の試験用: 下限 1000 頂点、倍率 4、5 秒。
    fn shrink_list(capacity: usize) -> DrawList {
        let mut dl = DrawList {
            shrink: ShrinkPolicy {
                min_capacity: 1000,
                ratio: 4,
                after: Duration::from_secs(5),
            },
            ..DrawList::default()
        };
        dl.batch.vertices.reserve_exact(capacity);
        dl
    }

    /// `n` 個の頂点を積んだフレームを、`t` 秒の時刻で終えて次のフレームを始める。
    fn shrink_frame(dl: &mut DrawList, t0: Instant, t: f64, n: usize) {
        dl.batch.vertices.resize(n, Vertex::default());
        dl.reset(t0 + Duration::from_secs_f64(t));
    }

    /// 使った量に比べて大きい capacity は、その状態が 5 秒続いたときに、その間の最大に合わせて縮める
    /// （#108）。5 秒未満では縮めない。
    #[test]
    fn shrinks_after_five_idle_seconds() {
        let t0 = Instant::now();
        let mut dl = shrink_list(1_000_000);
        for i in 0..50 {
            let n = if i == 10 { 2000 } else { 400 };
            shrink_frame(&mut dl, t0, i as f64 * 0.1, n);
            assert!(dl.batch.vertices.capacity() >= 1_000_000, "frame {i}");
        }
        // 最初の候補（0 秒）から 5 秒たったフレームで縮める。
        shrink_frame(&mut dl, t0, 5.0, 400);
        let cap = dl.batch.vertices.capacity();
        assert!(
            (2000 + PRELUDE_CAP..1_000_000).contains(&cap),
            "capacity {cap}"
        );
        assert!(dl.batch.vertices.is_empty());
    }

    /// 図形の多いフレームが 5 秒より短い間隔で来るなら縮めない。
    #[test]
    fn keeps_capacity_while_heavy_frames_recur() {
        let t0 = Instant::now();
        let mut dl = shrink_list(1_000_000);
        for i in 0..200 {
            let n = if i % 40 == 0 { 300_000 } else { 400 };
            shrink_frame(&mut dl, t0, i as f64 * 0.1, n);
            assert!(dl.batch.vertices.capacity() >= 1_000_000, "frame {i}");
        }
    }

    /// 使った量の 4 倍以下の capacity と、下限以下の capacity は縮めない。
    #[test]
    fn keeps_capacity_within_ratio_or_below_minimum() {
        let t0 = Instant::now();
        let mut dl = shrink_list(4 * (100_000 + PRELUDE_CAP));
        let cap = dl.batch.vertices.capacity();
        for i in 0..100 {
            shrink_frame(&mut dl, t0, i as f64, 100_000);
        }
        assert_eq!(dl.batch.vertices.capacity(), cap);

        let mut dl = shrink_list(1000);
        let cap = dl.batch.vertices.capacity();
        for i in 0..100 {
            shrink_frame(&mut dl, t0, i as f64, 0);
        }
        assert_eq!(dl.batch.vertices.capacity(), cap);
    }

    /// 壁紙の `clear()` で捨てた頂点も、そのフレームで使った量に数える。
    #[test]
    fn counts_vertices_discarded_by_clear() {
        let t0 = Instant::now();
        let mut dl = shrink_list(1_000_000);
        for i in 0..100 {
            dl.batch.vertices.resize(300_000, Vertex::default());
            dl.discard();
            shrink_frame(&mut dl, t0, i as f64, 400);
            assert!(dl.batch.vertices.capacity() >= 1_000_000, "frame {i}");
        }
    }

    /// 縮めた後のフレームでも、図形が列に正しく入る（prelude の書き込み先を取り直す。#108、#118）。
    #[test]
    fn draws_correctly_after_shrinking() {
        let s = run("big = true
             function draw()
               if big then for i = 1, 100000 do rect(i, 2, 3, 4) end end
               for i = 1, 10 do circle(777, 888, 5) end
             end")
        .unwrap();
        s.lua().app_data_mut::<DrawList>().unwrap().shrink = ShrinkPolicy {
            min_capacity: 1000,
            ratio: 4,
            after: Duration::ZERO,
        };
        let quads = |s: &Script| s.frame(0.0).unwrap().batch.quads();
        assert_eq!(quads(&s), 100_010);
        let big_cap = s.frame(0.0).unwrap().batch.vertices.capacity();
        s.lua().globals().set("big", false).unwrap();
        assert_eq!(quads(&s), 10);
        let dl = s.frame(0.0).unwrap();
        assert!(dl.batch.vertices.capacity() < big_cap / 4);
        let first = dl.batch.vertices[0];
        drop(dl);
        let reference = run("function draw() circle(777, 888, 5) end").unwrap();
        assert_eq!(first, reference.frame(0.0).unwrap().batch.vertices[0]);
        s.lua().globals().set("big", true).unwrap();
        let dl = s.frame(0.0).unwrap();
        assert_eq!(dl.batch.quads(), 100_010);
        assert_eq!(
            dl.segments,
            vec![seg(Kind::Shapes, Blend::Alpha, 0, 100_010)]
        );
    }

    /// 画像 "a"（30×40）と "b"（100×50）を指定した壁紙。
    fn run_images(src: &str) -> Result<Script, String> {
        use crate::directive::Sampler;
        use crate::image::Image;
        let img = |width, height| Image {
            width,
            height,
            rgba: vec![255; (width * height * 4) as usize],
        };
        let sampler = Sampler {
            vflip: false,
            ..Default::default()
        };
        let images = Images::from_images(vec![
            ("a", sampler, img(30, 40)),
            ("b", sampler, img(100, 50)),
        ]);
        Script::with_images(
            src,
            "test",
            "TEST-1",
            1,
            (800, 600),
            Rc::new(images),
            Some(crate::cli::DEFAULT_MEMORY_LIMIT),
        )
    }

    /// 画像の頂点を `images` 個、区間を `segments` 個積んだフレームを、`t` 秒の時刻で終えて次のフレームを
    /// 始める。
    fn shrink_frame_images(dl: &mut DrawList, t0: Instant, t: f64, images: usize, segments: usize) {
        dl.images.resize(images, ImageVertex::default());
        dl.segments
            .resize(segments, seg(Kind::Image(0), Blend::Alpha, 0, 0));
        dl.reset(t0 + Duration::from_secs_f64(t));
    }

    /// 画像の頂点と区間の列も、使った量に比べて大きい状態が 5 秒続いたら、その間の最大に合わせて縮める
    /// （#137）。下限は、画像の頂点が `min_capacity`（1000）、区間がその 1/4（250）。
    #[test]
    fn images_and_segments_shrink_after_five_idle_seconds() {
        let t0 = Instant::now();
        let mut dl = shrink_list(0);
        dl.images.reserve_exact(1_000_000);
        dl.segments.reserve_exact(250_000);
        for i in 0..50 {
            let (images, segments) = if i == 10 { (2000, 600) } else { (400, 100) };
            shrink_frame_images(&mut dl, t0, i as f64 * 0.1, images, segments);
            assert!(dl.images.capacity() >= 1_000_000, "frame {i}");
            assert!(dl.segments.capacity() >= 250_000, "frame {i}");
        }
        shrink_frame_images(&mut dl, t0, 5.0, 400, 100);
        let (images, segments) = (dl.images.capacity(), dl.segments.capacity());
        assert!((2000..1_000_000).contains(&images), "images {images}");
        assert!((600..250_000).contains(&segments), "segments {segments}");

        // 下限以下の capacity は縮めない。
        let mut dl = shrink_list(0);
        dl.images.reserve_exact(1000);
        dl.segments.reserve_exact(250);
        let caps = (dl.images.capacity(), dl.segments.capacity());
        for i in 0..100 {
            shrink_frame_images(&mut dl, t0, i as f64, 0, 0);
        }
        assert_eq!((dl.images.capacity(), dl.segments.capacity()), caps);
    }

    /// 画像や区間の多いフレームが 5 秒より短い間隔で来るなら縮めない。`clear()` で捨てた分も使った量に
    /// 数える（#137）。
    #[test]
    fn images_and_segments_keep_capacity_while_heavy_frames_recur() {
        let t0 = Instant::now();
        let mut dl = shrink_list(0);
        dl.images.reserve_exact(1_000_000);
        dl.segments.reserve_exact(250_000);
        for i in 0..200 {
            let (images, segments) = if i % 40 == 0 {
                (300_000, 80_000)
            } else {
                (400, 100)
            };
            shrink_frame_images(&mut dl, t0, i as f64 * 0.1, images, segments);
            assert!(dl.images.capacity() >= 1_000_000, "frame {i}");
            assert!(dl.segments.capacity() >= 250_000, "frame {i}");
        }
        for i in 200..300 {
            dl.images.resize(300_000, ImageVertex::default());
            dl.segments
                .resize(80_000, seg(Kind::Image(0), Blend::Alpha, 0, 0));
            dl.discard();
            shrink_frame_images(&mut dl, t0, i as f64, 400, 100);
            assert!(dl.images.capacity() >= 1_000_000, "frame {i}");
            assert!(dl.segments.capacity() >= 250_000, "frame {i}");
        }
    }

    /// 画像の頂点と区間の列を縮めた後のフレームでも、画像と図形が正しい順番と区間で入る（#137）。
    #[test]
    fn draws_images_correctly_after_shrinking() {
        let s = run_images(
            "big = true
             function draw()
               if big then
                 for i = 1, 50000 do image('a', i, 0) circle(i, 5, 1) end
               end
               image('b', 1, 2)
               circle(777, 888, 5)
             end",
        )
        .unwrap();
        s.relax_frame_budget();
        s.lua().app_data_mut::<DrawList>().unwrap().shrink = ShrinkPolicy {
            min_capacity: 1000,
            ratio: 4,
            after: Duration::ZERO,
        };
        let caps = |s: &Script| {
            let dl = s.frame(0.0).unwrap();
            assert_eq!(dl.quads(), if dl.images.len() > 4 { 100_002 } else { 2 });
            (dl.images.capacity(), dl.segments.capacity())
        };
        let (big_images, big_segments) = caps(&s);
        caps(&s);
        s.lua().globals().set("big", false).unwrap();
        caps(&s);
        let dl = s.frame(0.0).unwrap();
        assert!(
            dl.images.capacity() < big_images / 4,
            "{}",
            dl.images.capacity()
        );
        assert!(
            dl.segments.capacity() < big_segments / 4,
            "{}",
            dl.segments.capacity()
        );
        assert_eq!(
            dl.segments,
            vec![
                seg(Kind::Image(1), Blend::Alpha, 0, 1),
                seg(Kind::Shapes, Blend::Alpha, 0, 1),
            ]
        );
        assert_eq!(dl.images[0].pos, [1.0, 2.0]);
        drop(dl);
        s.lua().globals().set("big", true).unwrap();
        let dl = s.frame(0.0).unwrap();
        assert_eq!(dl.segments.len(), 100_002);
        assert_eq!(
            dl.segments[100_000],
            seg(Kind::Image(1), Blend::Alpha, 50_000, 1)
        );
        assert_eq!(dl.images[50_000 * 4].pos, [1.0, 2.0]);
    }

    /// 1 フレーム描いて、エラーを返す（エラーにならなければ panic）。
    fn frame_error(src: &str) -> String {
        match run_images(src).unwrap().frame(0.0) {
            Ok(_) => panic!("no error: {src}"),
            Err(e) => e,
        }
    }

    #[test]
    fn sandbox_hides_dangerous_globals() {
        let s = run("").unwrap();
        let check = r#"
            local names = { "io", "os", "require", "package", "debug", "ffi", "jit", "coroutine",
                "dofile", "loadfile", "load", "loadstring", "getfenv", "setfenv",
                "collectgarbage", "module", "gcinfo", "newproxy" }
            for _, n in ipairs(names) do
                assert(_G[n] == nil, n .. " should be nil")
            end
            assert(string.dump == nil, "string.dump should be nil")
        "#;
        s.lua.load(check).exec().unwrap();
    }

    #[test]
    fn screen_exposes_size_and_output() {
        let s = run(r#"
            assert(screen.w == 800 and screen.h == 600, "screen size")
            assert(screen.output == "TEST-1", "screen.output")
        "#);
        assert!(s.is_ok(), "{:?}", s.err());
    }

    /// `print` は LuaJIT の組み込み（stdout に書く）から、出力名を付けて stderr に書く関数に置き換える。
    /// 何を渡してもエラーにしない（文字列にできない値は `?` にする）。stderr に書いた内容は確かめていない。
    #[test]
    fn print_is_replaced_and_accepts_any_value() {
        let s = run(r#"
            assert(not tostring(print):find("builtin"), tostring(print))
            print()
            print(nil, 1, 2.5, true, "a", {}, print)
            print(setmetatable({}, { __tostring = function() error("boom") end }))
        "#);
        assert!(s.is_ok(), "{:?}", s.err());
    }

    #[test]
    fn date_returns_the_local_time_like_os_date() {
        let s = run("").unwrap();
        let check = r#"
            assert(os == nil, "os should stay nil")
            local t = date()
            for _, k in ipairs({ "year", "month", "day", "hour", "min", "sec", "wday", "yday" }) do
                assert(type(t[k]) == "number" and t[k] == math.floor(t[k]), k)
            end
            assert(t.year >= 2024, "year")
            assert(t.month >= 1 and t.month <= 12, "month")
            assert(t.wday >= 1 and t.wday <= 7, "wday")
            assert(t.yday >= 1 and t.yday <= 366, "yday")
            assert(type(t.isdst) == "boolean", "isdst")
            assert(t.frac >= 0 and t.frac < 1, "frac")
            assert(t.utcoff == math.floor(t.utcoff), "utcoff")
            assert(type(date(nil).year) == "number", "trailing nil is allowed")
        "#;
        s.lua.load(check).exec().unwrap();
        let utcoff: i64 = s.lua.load("return date().utcoff").eval().unwrap();
        assert_eq!(utcoff, crate::clock::local_now().unwrap().utcoff);
    }

    #[test]
    fn date_table_maps_each_field() {
        let lua = Lua::new();
        let t = crate::clock::LocalTime {
            year: 2026,
            month: 7,
            day: 15,
            hour: 13,
            min: 45,
            sec: 30,
            wday: 4,
            yday: 196,
            isdst: true,
            frac: 0.5,
            utcoff: -14400,
        };
        lua.globals()
            .set("t", date_table(&lua, &t).unwrap())
            .unwrap();
        let check = r#"
            local want = { year = 2026, month = 7, day = 15, hour = 13, min = 45, sec = 30,
                wday = 4, yday = 196, isdst = true, frac = 0.5, utcoff = -14400 }
            local n = 0
            for k, v in pairs(t) do
                assert(want[k] == v, k)
                n = n + 1
            end
            assert(n == 11, "field count")
        "#;
        lua.load(check).exec().unwrap();
    }

    #[test]
    fn date_works_in_load_and_rejects_format_strings() {
        let s = run("function load() y = date().year end").unwrap();
        let y: i32 = s.lua.globals().get("y").unwrap();
        assert_eq!(y, crate::clock::local_now().unwrap().year);
        let e = run(r#"local t = date("%H:%M")"#).err().unwrap();
        assert!(
            e.contains("date: takes no arguments (format strings are not supported)"),
            "{e}"
        );
    }

    /// 暴走してメモリーを増やし続ける壁紙は、上限（1 GiB）で止まる（#120）。
    #[test]
    fn lua_memory_is_limited() {
        // 1 フレームに 64 MiB の文字列を 1 つ足す。中身を毎回変えて、同じ文字列として共有されないようにする。
        let s = run(r#"t = {}
function update() t[#t + 1] = string.rep(string.format("%08d", #t), 8 * 1024 * 1024) end"#)
        .unwrap();
        // 10 フレーム（640 MiB）までは上限に届かない。
        for i in 0..10 {
            if let Err(e) = s.frame(1.0 / 60.0) {
                panic!("frame {i}: {e}");
            }
        }
        // 20 フレーム（1.25 GiB）になる前に止まる。
        let err = (10..20)
            .find_map(|_| s.frame(1.0 / 60.0).err())
            .expect("no error up to 1.25 GiB");
        assert!(err.contains("not enough memory"), "{err}");
        assert!(s.used_memory() <= 1 << 30, "{}", s.used_memory());
    }

    fn with_memory_limit(src: &str, limit: Option<u64>) -> Result<Script, String> {
        Script::with_images(
            src,
            "test",
            "TEST-1",
            1,
            (800, 600),
            Rc::new(Images::default()),
            limit,
        )
    }

    /// `--memory` で上限を変えられる（#132）。
    #[test]
    fn lua_memory_limit_follows_the_option() {
        // 256 MiB にすると、64 MiB の文字列を 2 つ（128 MiB）までは持てて、5 つ（320 MiB）になる前に止まる。
        let s = with_memory_limit(
            r#"t = {}
function update() t[#t + 1] = string.rep(string.format("%08d", #t), 8 * 1024 * 1024) end"#,
            Some(256 << 20),
        )
        .unwrap();
        for i in 0..2 {
            if let Err(e) = s.frame(1.0 / 60.0) {
                panic!("frame {i}: {e}");
            }
        }
        let err = (2..5)
            .find_map(|_| s.frame(1.0 / 60.0).err())
            .expect("no error up to 320 MiB");
        assert!(err.contains("not enough memory"), "{err}");
        assert!(s.used_memory() <= 256 << 20, "{}", s.used_memory());
        // 付けた上限は、次に付け直したときに前の上限として返る（0 は上限なし）。
        assert_eq!(s.lua.set_memory_limit(0).unwrap(), 256 << 20);
        // 書ける最小の 1 MiB でも、壁紙を読み込む前の準備（prelude）は通る。
        assert!(with_memory_limit("", Some(1 << 20)).is_ok());
        let s = with_memory_limit("", Some(3 << 30)).unwrap();
        assert_eq!(s.lua.set_memory_limit(0).unwrap(), 3 << 30);
        let s = with_memory_limit("", None).unwrap();
        assert_eq!(s.lua.set_memory_limit(0).unwrap(), 0);
        let s = run("").unwrap();
        assert_eq!(s.lua.set_memory_limit(0).unwrap(), 1 << 30);
    }

    #[test]
    fn used_memory_grows_with_lua_allocations() {
        let s = run("t = {}").unwrap();
        let before = s.used_memory();
        assert!(before > 0);
        s.lua
            .load("for i = 1, 100000 do t[i] = tostring(i) end")
            .exec()
            .unwrap();
        // 10 万個の文字列で、少なくとも 1 MiB は増える。
        assert!(
            s.used_memory() > before + 1024 * 1024,
            "{before} -> {}",
            s.used_memory()
        );
    }

    #[test]
    fn jit_compiler_is_enabled() {
        assert!(run("").unwrap().jit_enabled);
    }

    #[test]
    fn host_functions_do_not_leak_environment() {
        // getfenv が無いので、ホスト関数経由で別の環境に辿り着けない。
        let r = run("local e = getfenv(line)");
        assert!(r.is_err());
    }

    #[test]
    fn draw_api_records_vertices_and_blend_segments() {
        let s = run(r#"
            function draw()
                clear(0.1, 0.2, 0.3)
                color(1, 0, 0, 0.5)
                circle(10, 10, 5)
                blend("add")
                line(0, 0, screen.w, screen.h, 2)
                rect(1, 2, 3, 4)
            end
        "#)
        .unwrap();
        let dl = s.frame(1.0 / 30.0).unwrap();
        assert_eq!(dl.clear, Some([0.1, 0.2, 0.3]));
        assert_eq!(dl.batch.quads(), 3);
        assert_eq!(
            dl.segments,
            vec![
                seg(Kind::Shapes, Blend::Alpha, 0, 1),
                seg(Kind::Shapes, Blend::Add, 1, 2)
            ]
        );
        assert_eq!(dl.batch.vertices[0].color, [255, 0, 0, 128]);
    }

    #[test]
    fn keyboard_down_reads_held_keys_and_marks_use() {
        let s = run(r#"
            got = {}
            function update() got.a = keyboard.down("a"); got.space = keyboard.down("space") end
        "#)
        .unwrap();
        // 読み込んだだけでは、キーボードを使う壁紙にしない。
        assert!(!s.uses_keyboard());
        s.set_keys(vec!["a", "lshift"]);
        drop(s.frame(0.1).unwrap());
        assert!(s.uses_keyboard());
        s.lua
            .load("assert(got.a == true and got.space == false)")
            .exec()
            .unwrap();
        s.set_keys(Vec::new());
        drop(s.frame(0.1).unwrap());
        s.lua.load("assert(got.a == false)").exec().unwrap();
    }

    #[test]
    fn keyboard_down_at_load_marks_use_and_rejects_unknown_names() {
        let s = run(r#"local held = keyboard.down("return")"#).unwrap();
        assert!(s.uses_keyboard());
        for (src, want) in [
            (
                r#"keyboard.down("A")"#,
                r#"keyboard.down: unknown key name "A""#,
            ),
            (
                r#"keyboard.down("enter")"#,
                r#"keyboard.down: unknown key name "enter""#,
            ),
            (
                "keyboard.down(65)",
                "keyboard.down: expected a key name, got integer",
            ),
            (
                "keyboard.down()",
                "keyboard.down: expected a key name, got nil",
            ),
        ] {
            let e = run(src).err().unwrap();
            assert!(e.contains(want), "{src}: {e}");
        }
    }

    #[test]
    fn audio_reads_the_frame_and_marks_use() {
        let s = run(r#"
            got = {}
            function update()
                got.s1 = audio.spectrum(1); got.s512 = audio.spectrum(512)
                got.w1 = audio.wave(1); got.w512 = audio.wave(512.0)
            end
        "#)
        .unwrap();
        // 読み込んだだけでは、音を使う壁紙にしない。
        assert!(!s.uses_audio());
        drop(s.frame(0.1).unwrap());
        assert!(s.uses_audio());
        // 取り込む前は無音（スペクトルは 0、波形は 128/255）。
        s.lua
            .load("assert(got.s1 == 0 and got.w1 == 128 / 255)")
            .exec()
            .unwrap();
        let mut f = crate::audio::SILENT;
        f[0] = 255;
        f[511] = 51;
        f[512] = 0;
        f[1023] = 255;
        s.set_audio(&f);
        drop(s.frame(0.1).unwrap());
        s.lua
            .load("assert(got.s1 == 1 and got.s512 == 0.2 and got.w1 == 0 and got.w512 == 1)")
            .exec()
            .unwrap();
    }

    #[test]
    fn audio_at_load_marks_use_and_rejects_bad_indices() {
        let s = run("local v = audio.wave(1)").unwrap();
        assert!(s.uses_audio());
        for (src, want) in [
            (
                "audio.spectrum(0)",
                "audio.spectrum: index 0 is out of range (1 to 512)",
            ),
            (
                "audio.wave(513)",
                "audio.wave: index 513 is out of range (1 to 512)",
            ),
            (
                "audio.wave(1.5)",
                "audio.wave: index 1.5 is out of range (1 to 512)",
            ),
            (
                "audio.spectrum(0/0)",
                "audio.spectrum: index NaN is out of range (1 to 512)",
            ),
            (
                r#"audio.spectrum("1")"#,
                "audio.spectrum: expected an index from 1 to 512, got string",
            ),
            (
                "audio.wave()",
                "audio.wave: expected an index from 1 to 512, got nil",
            ),
        ] {
            let e = run(src).err().unwrap();
            assert!(e.contains(want), "{src}: {e}");
        }
    }

    #[test]
    fn callbacks_receive_dt_and_mouse() {
        let s = run(r#"
            got = {}
            function update(dt) got.dt = dt end
            function mousepressed(x, y, b) got.click = b .. ":" .. x .. "," .. y end
        "#)
        .unwrap();
        s.set_mouse(&MouseState {
            x: 3.0,
            y: 4.0,
            inside: true,
            left: true,
            ..Default::default()
        })
        .unwrap();
        s.mouse_event(MouseEvent::Pressed(3.0, 4.0, Button::Left))
            .unwrap();
        drop(s.frame(0.5).unwrap());
        s.lua
            .load(
                r#"
            assert(got.dt == 0.5)
            assert(got.click == "left:3,4")
            assert(mouse.inside == true and mouse.left == true and mouse.x == 3)
        "#,
            )
            .exec()
            .unwrap();
    }

    #[test]
    fn mouse_exposes_drag_fields() {
        let s = run("").unwrap();
        s.lua
            .load("assert(mouse.press_x == 0 and mouse.press_y == 0 and mouse.dragging == false)")
            .exec()
            .unwrap();
        s.set_mouse(&MouseState {
            x: 30.0,
            y: 40.0,
            press_x: 10.0,
            press_y: 20.0,
            dragging: true,
            ..Default::default()
        })
        .unwrap();
        s.lua
            .load("assert(mouse.press_x == 10 and mouse.press_y == 20 and mouse.dragging == true)")
            .exec()
            .unwrap();
    }

    /// `mouse` に `__newindex` を付けても、`set_mouse` はスクリプトのコードを呼ばずに値を書く（#119）。
    #[test]
    fn set_mouse_does_not_call_newindex() {
        let s = run(r#"
            mouse.x = nil
            setmetatable(mouse, { __newindex = function() hit = (hit or 0) + 1 end })
        "#)
        .unwrap();
        s.set_mouse(&MouseState {
            x: 30.0,
            ..Default::default()
        })
        .unwrap();
        s.lua
            .load("assert(hit == nil, 'hit: ' .. tostring(hit)); assert(rawget(mouse, 'x') == 30)")
            .exec()
            .unwrap();
    }

    /// `screen` に `__newindex` を付けても、`set_screen` はスクリプトのコードを呼ばずに値を書く（#119）。
    #[test]
    fn set_screen_does_not_call_newindex() {
        let s = run(r#"
            screen.w = nil
            screen.h = nil
            setmetatable(screen, { __newindex = function() hit = (hit or 0) + 1 end })
        "#)
        .unwrap();
        s.set_screen((1024, 768)).unwrap();
        s.lua
            .load(
                "assert(hit == nil, 'hit: ' .. tostring(hit)); \
                 assert(rawget(screen, 'w') == 1024 and rawget(screen, 'h') == 768)",
            )
            .exec()
            .unwrap();
    }

    #[test]
    fn every_lua_example_loads_and_draws_a_frame() {
        let mut names = Vec::new();
        for entry in std::fs::read_dir("examples").unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "lua") {
                let src = std::fs::read_to_string(&path).unwrap();
                let name = path.display().to_string();
                // App と同じ関数で画像を読む。
                let specs = crate::directive::parse(&src, crate::directive::Syntax::Lua)
                    .unwrap_or_else(|e| panic!("{name}:{e}"));
                let images = Images::load(&crate::source::Source::disk(), &specs.images, &path)
                    .unwrap_or_else(|e| panic!("{name} の画像を読めない: {e}"));
                let s = Script::with_images(
                    &src,
                    &name,
                    "A",
                    1,
                    (1920, 1080),
                    Rc::new(images),
                    Some(crate::cli::DEFAULT_MEMORY_LIMIT),
                )
                .unwrap_or_else(|e| panic!("{name} を読み込めない: {e}"));
                if let Err(e) = s.frame(1.0 / 60.0) {
                    panic!("{name} の 1 フレーム目でエラーになる: {e}");
                }
                names.push(name);
            }
        }
        assert!(!names.is_empty(), "examples に .lua が無い");
    }

    #[test]
    fn fireworks_example_launches_on_release() {
        let src = std::fs::read_to_string("examples/fireworks.lua").unwrap();
        // 同じ種の 2 つのスクリプトを同じ時刻まで進め、片方だけでボタンを離す。
        let quads = |release: bool| {
            let s = Script::from_source(&src, "fireworks", "A", 1, (1920, 1080)).unwrap();
            s.frame(1.0 / 60.0).unwrap();
            if release {
                s.mouse_event(MouseEvent::Released(960.0, 300.0, Button::Left))
                    .unwrap();
            }
            s.frame(1.0 / 60.0).unwrap().batch.quads()
        };
        // 離すと花火が 1 つ上がる（尾の線 1 本）。
        assert_eq!(quads(true), quads(false) + 1);
    }

    /// hook で止まるのはインタープリターで動いている間だけ。JIT コンパイルされたループは
    /// hook では止まらない（計測で確認済み）ので、そちらは main 側の watchdog が止める。
    /// ここではクロージャ生成（LuaJIT が JIT できない命令）を入れて、インタープリターで回す。
    #[test]
    fn infinite_loop_in_interpreter_is_stopped() {
        let s = run("function update() local x = 0 while true do x = x + 1; local f = function() end end end").unwrap();
        let start = Instant::now();
        let err = s.frame(0.0).err().unwrap();
        assert!(err.contains("time limit exceeded"), "{err}");
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn prelude_matches_rust_reference_geometry() {
        let s = run(r#"
            function draw()
                color(0.2, 0.4, 0.6, 0.8)
                line(10.5, 20, 300, 140.25, 3)
                circle(50, 60, 7.5)
                rect(1, 2, 30, 40)
                line(5, 5, 5, 5, 4)
                rect(100, 50, 30, 10, 0.7)
                rect(100, 50, -20, 10, -1.2)
                ellipse(200, 100, 40, 15)
                ellipse(200, 100, 40, 15, 0.4)
                arc(300, 200, 50, 0.3, 1.2, 4)
                arc(300, 200, 50, 2, -2.5)
                arc(300, 200, 30, 1, 7, 2)
                triangle(10, 10, 60, 20, 30, 70)
                triangle(10, 10, 30, 70, 60, 20)
                polygon(400, 300, 450, 310, 470, 360, 430, 400, 390, 350)
                polygon(0, 0, 100, 0, 100, 0.00001, 100, 100, 0, 100)
            end
        "#)
        .unwrap();
        let dl = s.frame(0.0).unwrap();
        let mut reference = Batch {
            vertices: Vec::new(),
            color: crate::render::color_u8(0.2, 0.4, 0.6, 0.8),
        };
        reference.line(10.5, 20.0, 300.0, 140.25, 3.0);
        reference.circle(50.0, 60.0, 7.5);
        reference.rect(1.0, 2.0, 30.0, 40.0);
        reference.line(5.0, 5.0, 5.0, 5.0, 4.0);
        reference.rotated_rect(100.0, 50.0, 30.0, 10.0, 0.7);
        reference.rotated_rect(100.0, 50.0, -20.0, 10.0, -1.2);
        reference.ellipse(200.0, 100.0, 40.0, 15.0, 0.0);
        reference.ellipse(200.0, 100.0, 40.0, 15.0, 0.4);
        reference.arc(300.0, 200.0, 50.0, 0.3, 1.2, 4.0);
        reference.arc(300.0, 200.0, 50.0, 2.0, -2.5, 1.0);
        reference.arc(300.0, 200.0, 30.0, 1.0, 7.0, 2.0);
        reference.polygon(&[[10.0, 10.0], [60.0, 20.0], [30.0, 70.0]]);
        reference.polygon(&[[10.0, 10.0], [30.0, 70.0], [60.0, 20.0]]);
        reference.polygon(&[
            [400.0, 300.0],
            [450.0, 310.0],
            [470.0, 360.0],
            [430.0, 400.0],
            [390.0, 350.0],
        ]);
        reference.polygon(&[
            [0.0, 0.0],
            [100.0, 0.0],
            [100.0, 0.00001],
            [100.0, 100.0],
            [0.0, 100.0],
        ]);
        assert_eq!(dl.batch.vertices.len(), reference.vertices.len());
        for (a, b) in dl.batch.vertices.iter().zip(&reference.vertices) {
            let close =
                |x: [f32; 2], y: [f32; 2]| (x[0] - y[0]).abs() < 1e-3 && (x[1] - y[1]).abs() < 1e-3;
            assert!(
                close(a.pos, b.pos)
                    && close(a.local, b.local)
                    && close(a.shape, b.shape)
                    && close([a.param[0], a.param[1]], [b.param[0], b.param[1]])
                    && a.param[2..] == [0.0, 0.0],
                "{a:?} != {b:?}"
            );
            assert_eq!(a.color, b.color);
            assert_eq!(a.color2, b.color2);
        }
    }

    #[test]
    fn rect_angle_is_optional_and_checked() {
        let draw = |body: &str| {
            let s = run(&format!("function draw() {body} end")).unwrap();
            s.frame(0.0).map(|dl| dl.batch.vertices.clone())
        };
        // angle を省くのと nil を渡すのは同じ（今までの描き方）。
        assert_eq!(
            draw("rect(1, 2, 3, 4, nil)").unwrap(),
            draw("rect(1, 2, 3, 4)").unwrap()
        );
        // angle を渡したときは、0 でもアンチエイリアス付きの描き方（回転した矩形）になる。
        let v = draw("rect(1, 2, 3, 4, 0)").unwrap();
        assert_eq!(v.len(), 4);
        assert!(
            v.iter().all(|v| v.param[1] == crate::render::KIND_BOX),
            "{v:?}"
        );
        // 大きさが 0 や NaN の回転した矩形は描かない。
        assert!(draw("rect(0, 0, 0, 5, 1)").unwrap().is_empty());
        assert!(draw("rect(0, 0, 5, 0/0, 1)").unwrap().is_empty());
        let err = draw("rect(0, 0, 1, 1, 'a')").err().unwrap();
        assert!(err.contains("rect: number expected"), "{err}");
    }

    #[test]
    fn rect_rejects_too_many_arguments() {
        let draw = |body: &str| {
            run(&format!("function draw() {body} end"))
                .unwrap()
                .frame(0.0)
                .map(|dl| dl.batch.quads())
        };
        // 後ろに付いた nil は数えない。
        assert_eq!(draw("rect(1, 2, 3, 4, nil, nil)").unwrap(), 1);
        assert_eq!(draw("rect(1, 2, 3, 4, 0.5, nil)").unwrap(), 1);
        for body in [
            "rect(1, 2, 3, 4, 0.5, 6)",
            "rect(1, 2, 3, 4, nil, 6)",
            "rect(1, 2, 3, 4, 0.5, nil, 7)",
        ] {
            let err = draw(body).err().unwrap();
            // エラーの位置は、描画関数の中ではなく壁紙のスクリプトの行を指す。
            assert!(
                err.contains("test:1: rect: too many arguments (max 5)"),
                "{body}: {err}"
            );
        }
    }

    #[test]
    fn every_draw_function_rejects_too_many_arguments() {
        let draw = |body: &str| {
            run(&format!("function draw() {body} end"))
                .unwrap()
                .frame(0.0)
                .map(|_| ())
        };
        // (関数名, 引数の上限, 上限ちょうどの引数)
        for (name, max, args) in [
            ("color", 4, "1, 1, 1, 1"),
            ("circle", 3, "1, 2, 3"),
            ("line", 5, "1, 2, 3, 4, 1"),
            ("ellipse", 5, "1, 2, 3, 4, 0.5"),
            ("arc", 6, "1, 2, 3, 0, 1, 2"),
            ("triangle", 6, "0, 0, 10, 0, 0, 10"),
            ("gradient", 8, "0, 0, 1, 1, 1, 1, 1, 1"),
            ("radial", 7, "0, 0, 1, 1, 1, 1, 1"),
            ("clear", 3, "0, 0, 0"),
            ("blend", 1, "'add'"),
        ] {
            // 上限ちょうどと、後ろに nil が付いたものは通る。
            draw(&format!("{name}({args})")).unwrap();
            draw(&format!("{name}({args}, nil, nil)")).unwrap();
            // 多すぎる引数と、途中の nil はエラー。
            for extra in ["1", "nil, 1", "1, nil"] {
                let body = format!("{name}({args}, {extra})");
                let err = draw(&body).err().unwrap();
                assert!(
                    err.contains(&format!("test:1: {name}: too many arguments (max {max})")),
                    "{body}: {err}"
                );
            }
        }
    }

    #[test]
    fn ffi_is_unreachable_and_draw_functions_return_nothing() {
        let s = run("").unwrap();
        s.lua
            .load(
                r#"
            assert(ffi == nil and jit == nil)
            assert(select('#', line(0, 0, 1, 1)) == 0)
            assert(select('#', circle(0, 0, 1)) == 0)
            assert(select('#', rect(0, 0, 1, 1)) == 0)
            assert(select('#', rect(0, 0, 1, 1, 0.5)) == 0)
            assert(select('#', ellipse(0, 0, 1, 2)) == 0)
            assert(select('#', arc(0, 0, 1, 0, 1)) == 0)
            assert(select('#', triangle(0, 0, 1, 0, 0, 1)) == 0)
            assert(select('#', polygon(0, 0, 1, 0, 0, 1)) == 0)
            assert(select('#', gradient(0, 0, 1, 1, 1, 1, 1)) == 0)
            assert(select('#', radial(0, 0, 1, 1, 1, 1)) == 0)
            assert(select('#', color(1, 1, 1)) == 0)
            assert(select('#', clear(0, 0, 0)) == 0)
            assert(select('#', blend("add")) == 0)
            -- 描画関数は C 関数ではなく Lua 関数だが、upvalue を覗く手段がない
            assert(debug == nil and getfenv == nil and string.dump == nil)
        "#,
            )
            .exec()
            .unwrap();
    }

    #[test]
    fn many_shapes_overflow_the_ffi_buffer_safely() {
        // バッファー（PRELUDE_CAP 頂点）を何度も溢れさせ、途中でブレンドも切り替える。
        let s = run(r#"
            function draw()
                for i = 1, 5000 do line(i, 0, i, 10, 1) end
                blend("add")
                for i = 1, 3000 do circle(i, 5, 2) end
            end
        "#)
        .unwrap();
        for _ in 0..3 {
            let dl = s.frame(0.0).unwrap();
            assert_eq!(dl.batch.quads(), 8000);
            assert_eq!(
                dl.segments,
                vec![
                    seg(Kind::Shapes, Blend::Alpha, 0, 5000),
                    seg(Kind::Shapes, Blend::Add, 5000, 3000)
                ]
            );
        }
    }

    #[test]
    fn clear_discards_shapes_even_after_flushes() {
        let s = run(r#"
            function draw()
                for i = 1, 3000 do circle(i, 5, 2) end
                clear(0, 0, 0)
                circle(1, 1, 1)
            end
        "#)
        .unwrap();
        assert_eq!(s.frame(0.0).unwrap().batch.quads(), 1);
    }

    #[test]
    fn odd_values_are_handled() {
        let s = run(r#"
            function draw()
                color(0/0, 2, -1, 1e300)
                line(0, 0, 1e30, -1e30, 0/0)
                circle(0/0, 0, -5)
            end
        "#)
        .unwrap();
        let dl = s.frame(0.0).unwrap();
        assert_eq!(dl.batch.vertices[0].color, [0, 255, 0, 255]);
        assert_eq!(dl.batch.quads(), 2);
        drop(dl);
        assert!(
            run("function draw() line('a', 0, 1, 1) end")
                .unwrap()
                .frame(0.0)
                .err()
                .unwrap()
                .contains("number expected")
        );
        assert!(
            run("function draw() blend('multiply') end")
                .unwrap()
                .frame(0.0)
                .is_err()
        );
    }

    #[test]
    fn errors_mid_draw_do_not_leak_into_next_frame() {
        let s = run(r#"
            n = 0
            function draw()
                n = n + 1
                circle(0, 0, 1)
                if n == 1 then error("boom") end
            end
        "#)
        .unwrap();
        assert!(s.frame(0.0).is_err());
        assert_eq!(s.frame(0.0).unwrap().batch.quads(), 1);
    }

    /// `inject` の結果。
    struct Injected {
        /// 呼んだ間に、図形の列の長さが変わったか（`take` か `clear` が動いたか）。
        moved: bool,
        quads: usize,
        /// 区間の四角形の数の合計。
        segment_quads: usize,
        cleared: bool,
        /// 列の終わりの 10 個が、後から描いた目印の円か。
        markers_last: bool,
    }

    /// 円を n 個描いてから `pcall(call)` を呼び、その中の k 番目の命令でエラーを投げる（`call` を呼ぶ
    /// 直前から数える）。スクリプトがそのエラーを捕まえて、目印の円を 10 個描いたときの結果を返す。
    /// エラーを捕まえなかったときや、フレームがエラーになったときは None（#118）。数え始める前（`arm`）に
    /// JIT を止める（#142）。
    fn inject(n: usize, call: &str, k: u32) -> Option<Injected> {
        use std::cell::Cell;
        let s = run(&format!(
            r#"
            function draw()
                for i = 1, {n} do circle(1, 1, 1) end
                arm()
                local ok, e = pcall({call})
                disarm()
                caught = not ok and tostring(e):find("injected") ~= nil
                for i = 1, 10 do circle(777, 888, 5) end
            end
        "#
        ))
        .unwrap();
        let lua = s.lua();
        let len_at_arm = Rc::new(Cell::new(0));
        let moved = Rc::new(Cell::new(false));
        let (l, m) = (len_at_arm.clone(), moved.clone());
        let arm = lua
            .create_function(move |lua, ()| {
                l.set(lua.app_data_ref::<DrawList>().unwrap().batch.vertices.len());
                // 数え始める前に JIT を止める（#142）。円を描くループは JIT のまま速く動かす。
                test_jit_off(lua)?;
                let count = Rc::new(Cell::new(0));
                lua.set_hook(HookTriggers::new().every_nth_instruction(1), move |_, _| {
                    count.set(count.get() + 1);
                    if count.get() == k {
                        return Err(mlua::Error::runtime("injected"));
                    }
                    Ok(VmState::Continue)
                })
            })
            .unwrap();
        let disarm = lua
            .create_function(move |lua, ()| {
                lua.remove_hook();
                let len = lua.app_data_ref::<DrawList>().unwrap().batch.vertices.len();
                m.set(len != len_at_arm.get());
                Ok(())
            })
            .unwrap();
        lua.globals().set("arm", arm).unwrap();
        lua.globals().set("disarm", disarm).unwrap();
        let dl = s.frame(0.0).ok()?;
        if !lua.globals().get::<bool>("caught").unwrap() {
            return None;
        }
        let v = &dl.batch.vertices;
        // 目印の円の最初の頂点は (777 - 6, 888 - 6)。
        let markers_last =
            v.len() >= 40 && (0..10).all(|i| v[v.len() - 40 + i * 4].pos == [771.0, 882.0]);
        Some(Injected {
            moved: moved.get(),
            quads: dl.batch.quads(),
            segment_quads: dl.segments.iter().map(|s| s.quads).sum(),
            cleared: dl.clear.is_some(),
            markers_last,
        })
    }

    /// `inject` を k = 1〜100 で試し、捕まえた結果をすべて `check` で確かめる。`take`（か `clear`）の
    /// 前で捕まえた場合と、後で捕まえた場合の両方があることも確かめる（テストが空振りしないように）。
    /// 後で捕まえる k は 1〜数個しかないので、`inject` は数え始める前に JIT を止めて、毎回同じ k で踏む
    /// ようにする（#142）。
    /// JIT を止めたとき、後で捕まえる k は、`blend` が 25〜29、`clear` が 46、満杯からの `circle` が 67 以降。
    fn check_injected(n: usize, call: &str, check: impl Fn(&Injected) -> bool) {
        let (mut before, mut after) = (false, false);
        for k in 1..=100 {
            let Some(r) = inject(n, call, k) else {
                continue;
            };
            assert!(
                check(&r) && r.segment_quads == r.quads && r.markers_last,
                "n = {n}, {call}, k = {k}: quads {}, segments {}, cleared {}, markers last {}",
                r.quads,
                r.segment_quads,
                r.cleared,
                r.markers_last
            );
            if r.moved {
                after = true;
            } else {
                before = true;
            }
        }
        assert!(before && after, "n = {n}, {call}: {before} {after}");
    }

    /// `blend` の中（`flush` の途中を含む）のどの命令でエラーが起きても、スクリプトがそれを `pcall` で
    /// 捕まえて描き続けたとき、図形がなくなったり重なったりせず、後から描いた図形が列の終わりに入る（#118）。
    #[test]
    fn errors_caught_mid_flush_keep_the_shape_buffer_consistent() {
        // 確保し直しが起きる数（1500）と起きない数を混ぜる。
        for n in [1500, 2000, 3500, 5000, 7000] {
            check_injected(n, "blend, 'add'", |r| r.quads == n + 10);
        }
    }

    /// `clear` の途中でエラーが起きて捕まえても、図形は捨てたか捨てていないかのどちらかになる（#118）。
    #[test]
    fn errors_caught_mid_clear_keep_the_shape_buffer_consistent() {
        for n in [1500, 2000, 5000] {
            check_injected(n, "clear, 0, 0, 0", |r| {
                if r.cleared {
                    r.quads == 10
                } else {
                    r.quads == n + 10
                }
            });
        }
    }

    /// 満杯のバッファーに描くとき（`reserve` から `flush` するとき）にエラーが起きて捕まえても、
    /// 図形がなくなったり重なったりしない（#118）。円 1024 個で PRELUDE_CAP 頂点が埋まる。
    #[test]
    fn errors_caught_mid_reserve_keep_the_shape_buffer_consistent() {
        for n in [1024, 2048] {
            check_injected(n, "circle, 1, 1, 1", |r| {
                r.quads == n + 10 || r.quads == n + 11
            });
        }
    }

    #[test]
    fn runaway_drawing_loop_is_stopped_even_when_jit_compiled() {
        let s = run("function draw() while true do circle(0, 0, 1) end end").unwrap();
        let start = Instant::now();
        let err = s.frame(0.0).err().unwrap();
        assert!(
            err.contains("time limit exceeded") || err.contains("too many shapes"),
            "{err}"
        );
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn image_uses_its_size_and_the_whole_texture() {
        let s = run_images("function draw() color(1, 0, 0, 0.5) image('a', 10, 20) end").unwrap();
        let dl = s.frame(0.0).unwrap();
        assert_eq!(dl.segments, vec![seg(Kind::Image(0), Blend::Alpha, 0, 1)]);
        let v = &dl.images;
        let pos: Vec<_> = v.iter().map(|v| v.pos).collect();
        let uv: Vec<_> = v.iter().map(|v| v.uv).collect();
        assert_eq!(
            pos,
            [[10.0, 20.0], [40.0, 20.0], [10.0, 60.0], [40.0, 60.0]]
        );
        assert_eq!(uv, [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]]);
        assert_eq!(v[0].half, [0.0, 0.0]);
        assert_eq!(v[0].color, [255, 0, 0, 128]);
    }

    #[test]
    fn image_with_negative_size_is_flipped() {
        let s = run_images("function draw() image('a', 10, 20, -30, 40) end").unwrap();
        let dl = s.frame(0.0).unwrap();
        // 左上の頂点 (u, v) = (0, 0) が x = 10、右の頂点 (1, 0) が x = -20 に来る（左右が裏返る）。
        assert_eq!(dl.images[0].pos, [10.0, 20.0]);
        assert_eq!(dl.images[1].pos, [-20.0, 20.0]);
        assert_eq!(dl.images[1].uv, [1.0, 0.0]);
    }

    #[test]
    fn subimage_maps_pixels_to_texture_coordinates() {
        let s =
            run_images("function draw() subimage('b', 10, 5, 20, 10, 0, 0, 40, 20) end").unwrap();
        let dl = s.frame(0.0).unwrap();
        assert_eq!(dl.segments, vec![seg(Kind::Image(1), Blend::Alpha, 0, 1)]);
        assert_eq!(dl.images[0].uv, [0.1, 0.1]);
        assert_eq!(dl.images[3].uv, [0.3, 0.3]);
        assert_eq!(dl.images[3].pos, [40.0, 20.0]);
    }

    #[test]
    fn rotated_image_extends_the_texture_coordinates_over_the_aa_pad() {
        let s =
            run_images("function draw() image('a', 10, 20, 0) image('a', 40, 20, -30, 40, 0) end")
                .unwrap();
        let dl = s.frame(0.0).unwrap();
        let v = &dl.images;
        // 中心 (25, 40)、半分の大きさ (15, 20) に、AA の 1px を足して広げる。
        assert_eq!(v[0].pos, [9.0, 19.0]);
        assert_eq!(v[0].local, [-16.0, -21.0]);
        assert_eq!(v[0].half, [15.0, 20.0]);
        let close =
            |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6;
        assert!(
            close(v[0].uv, [0.5 - 16.0 / 30.0, 0.5 - 21.0 / 40.0]),
            "{:?}",
            v[0].uv
        );
        assert!(
            close(v[3].uv, [0.5 + 16.0 / 30.0, 0.5 + 21.0 / 40.0]),
            "{:?}",
            v[3].uv
        );
        // 幅が負なら、同じ位置の左側に u の大きい側が来る。
        assert_eq!(v[4].pos, [9.0, 19.0]);
        assert!(
            close(v[4].uv, [0.5 + 16.0 / 30.0, 0.5 - 21.0 / 40.0]),
            "{:?}",
            v[4].uv
        );
    }

    #[test]
    fn rotated_image_with_empty_size_draws_nothing() {
        let s =
            run_images("function draw() image('a', 0, 0, 0, 5, 1) image('a', 0, 0, 5, 0/0, 1) end")
                .unwrap();
        assert_eq!(s.frame(0.0).unwrap().quads(), 0);
    }

    #[test]
    fn many_calls_on_one_image_make_one_segment() {
        // 画像の頂点バッファー（PRELUDE_CAP 頂点）を何度も溢れさせても、区間は 1 つ。
        let s = run_images(
            "function draw() for i = 1, 5000 do subimage('b', i, 0, 4, 4, i, 0, 4, 4) end end",
        )
        .unwrap();
        for _ in 0..2 {
            let dl = s.frame(0.0).unwrap();
            assert_eq!(
                dl.segments,
                vec![seg(Kind::Image(1), Blend::Alpha, 0, 5000)]
            );
            assert_eq!(dl.images[4999 * 4].uv[0], 5000.0 / 100.0);
        }
    }

    #[test]
    fn images_and_shapes_keep_their_order() {
        let s = run_images(
            r#"
            function draw()
                image("a", 0, 0)
                circle(0, 0, 1)
                image("a", 0, 0)
                image("b", 0, 0)
                circle(0, 0, 1)
                circle(0, 0, 1)
                blend("add")
                image("b", 0, 0)
                image("b", 0, 0)
                rect(0, 0, 1, 1)
            end
        "#,
        )
        .unwrap();
        let dl = s.frame(0.0).unwrap();
        assert_eq!(
            dl.segments,
            vec![
                seg(Kind::Image(0), Blend::Alpha, 0, 1),
                seg(Kind::Shapes, Blend::Alpha, 0, 1),
                seg(Kind::Image(0), Blend::Alpha, 1, 1),
                seg(Kind::Image(1), Blend::Alpha, 2, 1),
                seg(Kind::Shapes, Blend::Alpha, 1, 2),
                seg(Kind::Image(1), Blend::Add, 3, 2),
                seg(Kind::Shapes, Blend::Add, 3, 1),
            ]
        );
    }

    #[test]
    fn interleaved_images_and_shapes_overflow_in_order() {
        // 図形のバッファーが溢れるたびに、先に書いた画像から渡す。
        let s = run_images(
            r#"
            function draw()
                for i = 1, 3000 do circle(i, 0, 1) end
                image("a", 0, 0)
                for i = 1, 3000 do circle(i, 0, 1) end
                for i = 1, 1500 do image("a", i, 0) circle(i, 0, 1) end
            end
        "#,
        )
        .unwrap();
        let dl = s.frame(0.0).unwrap();
        assert_eq!(dl.quads(), 3000 + 1 + 3000 + 3000);
        assert_eq!(dl.segments.len(), 3 + 2 * 1500);
        assert_eq!(dl.segments[0], seg(Kind::Shapes, Blend::Alpha, 0, 3000));
        assert_eq!(dl.segments[1], seg(Kind::Image(0), Blend::Alpha, 0, 1));
        assert_eq!(dl.segments[2], seg(Kind::Shapes, Blend::Alpha, 3000, 3000));
        for k in 0..1500 {
            assert_eq!(
                dl.segments[3 + 2 * k],
                seg(Kind::Image(0), Blend::Alpha, 1 + k, 1)
            );
            assert_eq!(
                dl.segments[4 + 2 * k],
                seg(Kind::Shapes, Blend::Alpha, 6000 + k, 1)
            );
            assert_eq!(dl.images[(1 + k) * 4].pos[0], (k + 1) as f32);
        }
    }

    #[test]
    fn clear_discards_images() {
        let s = run_images(
            "function draw() for i = 1, 2000 do image('a', i, 0) end clear(0, 0, 0) image('b', 0, 0) end",
        )
        .unwrap();
        let dl = s.frame(0.0).unwrap();
        assert_eq!(dl.segments, vec![seg(Kind::Image(1), Blend::Alpha, 0, 1)]);
        assert_eq!(dl.images.len(), 4);
    }

    #[test]
    fn an_error_mid_frame_leaves_nothing_for_the_next_frame() {
        let s = run_images(
            r#"
            n = 0
            function draw()
                n = n + 1
                image("a", 0, 0)
                circle(0, 0, 1)
                if n == 1 then error("boom") end
            end
        "#,
        )
        .unwrap();
        assert!(s.frame(0.0).is_err());
        let dl = s.frame(0.0).unwrap();
        assert_eq!(
            dl.segments,
            vec![
                seg(Kind::Image(0), Blend::Alpha, 0, 1),
                seg(Kind::Shapes, Blend::Alpha, 0, 1)
            ]
        );
    }

    #[test]
    fn imagesize_works_in_load() {
        let s =
            run_images("function load() w, h = imagesize('b') n = select('#', imagesize('a')) end")
                .unwrap();
        s.lua
            .load("assert(w == 100 and h == 50 and n == 2)")
            .exec()
            .unwrap();
    }

    #[test]
    fn image_argument_errors_point_at_the_caller() {
        for (src, msg) in [
            (
                "image('nope', 0, 0)",
                "image: unknown image \"nope\" (declare it with -- @image)",
            ),
            ("image(1, 0, 0)", "image: image name expected, got number"),
            ("image({}, 0, 0)", "image: image name expected, got table"),
            ("image(nil, 0, 0)", "image: image name expected, got nil"),
            ("image('a', 0)", "image: number expected, got nil"),
            (
                "image('a', 0, 0, 1, 2, 3, 4)",
                "image: too many arguments (max 6)",
            ),
            (
                "image('a', 0, 0, nil, nil, 1)",
                "image: number expected, got nil",
            ),
            (
                "image('a', 0, 0, 1, 'x')",
                "image: number expected, got string",
            ),
            (
                "subimage('a', 0, 0, 1, 1, 0, 0, 1)",
                "subimage: number expected, got nil",
            ),
            (
                "subimage('a', 0, 0, 1, 1, 0, 0, 1, 1, 0, 0)",
                "subimage: too many arguments (max 10)",
            ),
            (
                "subimage('c', 0, 0, 1, 1, 0, 0, 1, 1)",
                "subimage: unknown image \"c\"",
            ),
            ("imagesize('a', 1)", "imagesize: too many arguments (max 1)"),
            ("imagesize('z')", "imagesize: unknown image \"z\""),
        ] {
            let err = frame_error(&format!("function draw()\n{src}\nend"));
            assert!(err.contains(&format!("test:2: {msg}")), "{src}: {err}");
        }
    }

    #[test]
    fn trailing_nils_are_not_counted_for_images() {
        let s = run_images(
            "function draw() image('a', 0, 0, nil, nil, nil, nil) subimage('a', 0, 0, 1, 1, 0, 0, 1, 1, nil, nil) end",
        )
        .unwrap();
        let dl = s.frame(0.0).unwrap();
        assert_eq!(dl.quads(), 2);
        assert_eq!(dl.images[0].half, [0.0, 0.0]);
        assert_eq!(dl.images[4].half, [0.0, 0.0]);
    }

    #[test]
    fn images_count_toward_the_shape_limit() {
        let half = MAX_FRAME_QUADS / 2 + 10;
        let s = run_images(&format!(
            "function draw() for i = 1, {half} do circle(0, 0, 1) end for i = 1, {half} do image('a', 0, 0) end end"
        ))
        .unwrap();
        s.relax_frame_budget();
        let err = s.frame(0.0).err().unwrap();
        assert!(err.contains("too many shapes"), "{err}");
    }

    #[test]
    fn shape_count_per_frame_is_capped() {
        let s = run(&format!(
            "function draw() for i = 1, {} do circle(0, 0, 1) end end",
            MAX_FRAME_QUADS + 10
        ))
        .unwrap();
        s.relax_frame_budget();
        assert!(s.frame(0.0).err().unwrap().contains("too many shapes"));
    }

    #[test]
    fn bytecode_is_rejected() {
        assert!(run("\x1bLJ\x02\x00\x00").is_err());
    }

    #[test]
    fn cdata_literals_cannot_reach_draw_functions() {
        let s = run("function draw() line(1LL, 0, 1, 1) end").unwrap();
        assert!(s.frame(0.0).err().unwrap().contains("number expected"));
    }

    #[test]
    fn seeds_differ_per_output() {
        let a = Script::from_source("v = math.random()", "t", "A", 1, (1, 1)).unwrap();
        let b = Script::from_source("v = math.random()", "t", "B", 2, (1, 1)).unwrap();
        let va: f64 = a.lua.globals().get("v").unwrap();
        let vb: f64 = b.lua.globals().get("v").unwrap();
        assert_ne!(va, vb);
    }

    #[test]
    fn syntax_and_runtime_errors_are_reported() {
        assert!(run("function (").is_err());
        let s = run("function draw() nope() end").unwrap();
        assert!(s.frame(0.0).is_err());
    }
}

// 開発用の計測。`cargo test -- --ignored` で実行する。
#[cfg(test)]
mod bench;
#[cfg(test)]
mod frame_bench;
#[cfg(test)]
mod shapes_test;
#[cfg(test)]
mod transform_test;
