//! Lua の壁紙の `-- @keep`（#83）: 前のフレームの絵を残すテクスチャー。
//!
//! - `@keep` を書いた壁紙は、出力ごとに 1 枚のテクスチャーに描き、描き終えたら画面へ写す。
//!   `clear` を呼ばなかったフレームは、テクスチャーに残った前のフレームの絵の上に描く
//! - 形式は RGBA16F。描き込むには `GL_EXT_color_buffer_float` か `GL_EXT_color_buffer_half_float` が要る
//!   （16 ビットの浮動小数へのブレンドに `GL_EXT_float_blend` は要らない）。どちらも無いか、作れなければ RGBA8 にする
//! - RGBA32F にしないのは、ブレンドが重いため（#99 で、半透明の矩形の多い壁紙の GPU 時間が約 3 倍になった）
//! - 作ったときと、出力の大きさが変わったとき、壁紙を読み直したときは不透明の黒から始める

use glow::HasContext;

/// テクスチャーの形式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Rgba16f,
    Rgba8,
}

impl Format {
    fn internal(self) -> u32 {
        match self {
            Format::Rgba16f => glow::RGBA16F,
            Format::Rgba8 => glow::RGBA8,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Format::Rgba16f => "RGBA16F",
            Format::Rgba8 => "RGBA8",
        }
    }
}

/// RGBA16F に描き込めるか（`GL_EXT_color_buffer_float` か `GL_EXT_color_buffer_half_float` があるか）。
pub fn half_float_renderable(has: impl Fn(&str) -> bool) -> bool {
    has("GL_EXT_color_buffer_float") || has("GL_EXT_color_buffer_half_float")
}

pub struct KeptFrame {
    tex: glow::Texture,
    fbo: glow::Framebuffer,
    size: (u32, u32),
}

impl KeptFrame {
    /// `size` のテクスチャーを作り、不透明の黒で塗る。RGBA16F で作れなければ RGBA8 で作り、
    /// その理由を `fallback` に返す。RGBA8 でも作れなければエラー。
    pub fn new(gl: &glow::Context, size: (u32, u32)) -> Result<(Self, Option<String>), String> {
        let ext = gl.supported_extensions();
        let reason = if !half_float_renderable(|e| ext.contains(e)) {
            "neither GL_EXT_color_buffer_float nor GL_EXT_color_buffer_half_float is available"
                .to_string()
        } else {
            match unsafe { Self::with_format(gl, size, Format::Rgba16f) } {
                Ok(k) => return Ok((k, None)),
                Err(e) => e,
            }
        };
        let k = unsafe { Self::with_format(gl, size, Format::Rgba8) }?;
        Ok((k, Some(reason)))
    }

    pub(crate) unsafe fn with_format(
        gl: &glow::Context,
        size: (u32, u32),
        format: Format,
    ) -> Result<Self, String> {
        let name = format.name();
        unsafe {
            while gl.get_error() != glow::NO_ERROR {}
            let prev = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let tex = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.tex_storage_2d(
                glow::TEXTURE_2D,
                1,
                format.internal(),
                size.0 as i32,
                size.1 as i32,
            );
            gl.bind_texture(glow::TEXTURE_2D, None);
            let fbo = gl.create_framebuffer()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(tex),
                0,
            );
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            let error = gl.get_error();
            let k = Self { tex, fbo, size };
            let result = if error != glow::NO_ERROR {
                Err(format!(
                    "cannot create the @keep texture ({}x{} {name}, GL error 0x{error:X})",
                    size.0, size.1
                ))
            } else if status != glow::FRAMEBUFFER_COMPLETE {
                Err(format!(
                    "cannot create the @keep texture ({}x{} {name}): framebuffer is incomplete (0x{status:X})",
                    size.0, size.1
                ))
            } else {
                k.clear_bound(gl);
                Ok(())
            };
            gl.bind_framebuffer(glow::FRAMEBUFFER, prev);
            match result {
                Ok(()) => Ok(k),
                Err(e) => {
                    k.delete(gl);
                    Err(e)
                }
            }
        }
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    pub fn framebuffer(&self) -> glow::Framebuffer {
        self.fbo
    }

    /// 不透明の黒で塗る。
    pub fn clear(&self, gl: &glow::Context) {
        unsafe {
            let prev = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
            self.clear_bound(gl);
            gl.bind_framebuffer(glow::FRAMEBUFFER, prev);
        }
    }

    /// つないである framebuffer を不透明の黒で塗る（scissor などは使っていない）。
    unsafe fn clear_bound(&self, gl: &glow::Context) {
        unsafe {
            gl.clear_buffer_f32_slice(glow::COLOR, 0, &[0.0, 0.0, 0.0, 1.0]);
        }
    }

    pub fn delete(self, gl: &glow::Context) {
        unsafe {
            gl.delete_framebuffer(self.fbo);
            gl.delete_texture(self.tex);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu_test;
    use crate::render::Renderer;
    use crate::script::Script;

    const W: u32 = 64;
    const H: u32 = 64;

    /// 壁紙 `src` を `frames` フレーム描き、最後のフレームの画面の左上を原点とした RGBA を返す。
    /// `format` が None なら `@keep` なし、Some ならその形式のテクスチャーに描く。
    /// EGL の surfaceless のディスプレイ（Mesa）か、その形式が使えなければ None。
    fn render(src: &str, frames: usize, format: Option<Format>) -> Option<Vec<[u8; 4]>> {
        let Some((egl, gl)) = gpu_test::context() else {
            eprintln!("skipped: no surfaceless EGL display");
            return None;
        };
        if format == Some(Format::Rgba16f) {
            let ext = gl.supported_extensions();
            if !half_float_renderable(|e| ext.contains(e)) {
                eprintln!("skipped: RGBA16F is not renderable");
                return None;
            }
        }
        let rgl = unsafe {
            glow::Context::from_loader_function(|s| {
                egl.get_proc_address(s)
                    .map_or(std::ptr::null(), |f| f as *const std::ffi::c_void)
            })
        };
        let mut renderer = Renderer::from_gl(rgl).unwrap();
        let s = Script::from_source(src, "test", "TEST-1", 1, (W, H)).unwrap();
        let out = gpu_test::render(&gl, (W, H), || {
            let kept = format.map(|f| unsafe { KeptFrame::with_format(&gl, (W, H), f) }.unwrap());
            for _ in 0..frames {
                renderer.begin((W, H), (W, H));
                let dl = s.frame(1.0 / 60.0).unwrap();
                renderer.submit(&dl, s.images(), kept.as_ref()).unwrap();
            }
            if let Some(k) = kept {
                k.delete(&gl);
            }
        });
        let px = out.as_chunks::<4>().0;
        Some(
            (0..H)
                .flat_map(|y| (0..W).map(move |x| (x, y)))
                .map(|(x, y)| px[((H - 1 - y) * W + x) as usize])
                .collect(),
        )
    }

    fn at(img: &[[u8; 4]], x: u32, y: u32) -> [u8; 4] {
        img[(y * W + x) as usize]
    }

    /// 1 フレーム目は全体を赤で塗り、左上に白い矩形を描く。2 フレーム目からは `clear` を呼ばず、
    /// 右下に緑の矩形だけを描く。
    const TWO_FRAMES: &str = "
local n = 0
function draw()
  n = n + 1
  if n == 1 then
    clear(1, 0, 0)
    color(1, 1, 1)
    rect(0, 0, 16, 16)
  else
    color(0, 1, 0)
    rect(48, 48, 16, 16)
  end
end
";

    #[test]
    fn keep_draws_over_the_previous_frame() {
        for format in [Format::Rgba16f, Format::Rgba8] {
            let Some(img) = render(TWO_FRAMES, 2, Some(format)) else {
                continue;
            };
            assert_eq!(at(&img, 4, 4), [255, 255, 255, 255], "{format:?}");
            assert_eq!(at(&img, 32, 32), [255, 0, 0, 255], "{format:?}");
            assert_eq!(at(&img, 56, 56), [0, 255, 0, 255], "{format:?}");
        }
    }

    #[test]
    fn without_keep_a_frame_without_clear_starts_from_black() {
        let Some(img) = render(TWO_FRAMES, 2, None) else {
            return;
        };
        assert_eq!(at(&img, 4, 4), [0, 0, 0, 255]);
        assert_eq!(at(&img, 32, 32), [0, 0, 0, 255]);
        assert_eq!(at(&img, 56, 56), [0, 255, 0, 255]);
    }

    /// 白で塗ったあと、毎フレーム半透明（a = 0.05）の黒い矩形を重ねて薄くする。
    const FADE: &str = "
local n = 0
function draw()
  n = n + 1
  if n == 1 then clear(1, 1, 1) end
  color(0, 0, 0, 0.05)
  rect(0, 0, screen.w, screen.h)
end
";

    /// RGBA16F なら黒まで薄くなる。RGBA8 では、1 回で減る量が 0.5/255 より小さくなると減らなくなり、
    /// 暗い色が残る（a = 0.05 なら 10/255 前後）。
    #[test]
    fn fading_reaches_black_only_with_float() {
        if let Some(img) = render(FADE, 300, Some(Format::Rgba16f)) {
            assert_eq!(at(&img, 32, 32), [0, 0, 0, 255]);
        }
        if let Some(img) = render(FADE, 300, Some(Format::Rgba8)) {
            let v = at(&img, 32, 32)[0];
            eprintln!("RGBA8 stays at {v}/255");
            assert!((5..=12).contains(&v), "{v}");
        }
    }

    /// 作ったときと `clear` を呼んだときは、不透明の黒になる。
    #[test]
    fn new_texture_is_opaque_black() {
        let Some(img) = render("function draw() end", 1, Some(Format::Rgba8)) else {
            return;
        };
        assert!(img.iter().all(|p| *p == [0, 0, 0, 255]));
    }

    #[test]
    fn half_float_needs_either_extension() {
        assert!(half_float_renderable(|e| e == "GL_EXT_color_buffer_float"));
        assert!(half_float_renderable(
            |e| e == "GL_EXT_color_buffer_half_float"
        ));
        assert!(!half_float_renderable(|e| e == "GL_EXT_float_blend"));
    }
}
