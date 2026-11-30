use std::ffi::{c_void, CString};
use std::os::raw::c_char;

use eframe::glow::{self, HasContext};

/// Manages an OpenGL FBO + RGBA texture that `libmpv` renders into directly,
/// then blits cleanly into the exact egui video rectangle so overlays (danmaku,
/// subtitles, MD3 controls) composite seamlessly on top.
#[derive(Default)]
pub struct GlVideoRenderer {
    pub fbo: Option<glow::Framebuffer>,
    pub tex: Option<glow::Texture>,
    pub w: i32,
    pub h: i32,
}

impl GlVideoRenderer {
    pub unsafe fn ensure_fbo(&mut self, gl: &glow::Context, w: i32, h: i32) {
        let w = w.clamp(16, 4096);
        let h = h.clamp(16, 4096);
        if self.fbo.is_some() && self.w == w && self.h == h {
            return;
        }
        unsafe {
            if let Some(t) = self.tex.take() {
                gl.delete_texture(t);
            }
            if let Some(f) = self.fbo.take() {
                gl.delete_framebuffer(f);
            }
            if let (Ok(tex), Ok(fbo)) = (gl.create_texture(), gl.create_framebuffer()) {
                gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    w,
                    h,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(None),
                );
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
                gl.framebuffer_texture_2d(
                    glow::FRAMEBUFFER,
                    glow::COLOR_ATTACHMENT0,
                    glow::TEXTURE_2D,
                    Some(tex),
                    0,
                );
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                gl.bind_texture(glow::TEXTURE_2D, None);
                self.tex = Some(tex);
                self.fbo = Some(fbo);
                self.w = w;
                self.h = h;
            }
        }
    }
}

pub fn windows_gl_get_proc_address(name: &str) -> *const c_void {
    #[cfg(target_os = "windows")]
    {
        use std::sync::OnceLock;
        type WglGetProcAddress = unsafe extern "system" fn(*const c_char) -> *const c_void;
        static OPENGL32: OnceLock<Option<libloading::Library>> = OnceLock::new();
        let lib = OPENGL32.get_or_init(|| unsafe { libloading::Library::new("opengl32.dll").ok() });
        let Some(lib) = lib else {
            return std::ptr::null();
        };
        let Ok(cname) = CString::new(name) else {
            return std::ptr::null();
        };
        unsafe {
            if let Ok(wgl) = lib.get::<WglGetProcAddress>(b"wglGetProcAddress\0") {
                let p = wgl(cname.as_ptr());
                if !p.is_null() && p as usize > 3 && p as isize != -1 {
                    return p;
                }
            }
            if let Ok(sym) = lib.get::<*const c_void>(cname.as_bytes_with_nul()) {
                return *sym;
            }
        }
        std::ptr::null()
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = name;
        std::ptr::null()
    }
}
