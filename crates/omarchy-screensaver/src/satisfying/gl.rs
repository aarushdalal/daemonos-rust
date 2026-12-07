use anyhow::{bail, Result};
use glow::HasContext;
use libloading::Library;
use std::ffi::CStr;
use std::sync::OnceLock;

type EglGetProcAddressFn = unsafe extern "C" fn(*const libc::c_char) -> *const libc::c_void;

static EGL_LIB: OnceLock<Option<Library>> = OnceLock::new();

fn load_gl_sym(name: &CStr) -> *const libc::c_void {
    let lib = EGL_LIB.get_or_init(|| unsafe { Library::new("libEGL.so.1").ok() });
    if let Some(egl) = lib
        && let Ok(sym) = unsafe { egl.get::<EglGetProcAddressFn>(b"eglGetProcAddress\0") }
    {
        let ptr = unsafe { sym(name.as_ptr()) };
        if !ptr.is_null() {
            return ptr;
        }
    }
    std::ptr::null()
}

pub unsafe fn create_glow_context() -> glow::Context {
    unsafe { glow::Context::from_loader_function_cstr(|c| load_gl_sym(c)) }
}

pub fn compile_program(gl: &glow::Context, vert_src: &str, frag_src: &str) -> Result<glow::Program> {
    unsafe {
        let vs = gl
            .create_shader(glow::VERTEX_SHADER)
            .map_err(|e| anyhow::anyhow!("create vs: {e}"))?;
        gl.shader_source(vs, vert_src);
        gl.compile_shader(vs);
        if !gl.get_shader_compile_status(vs) {
            let log = gl.get_shader_info_log(vs);
            gl.delete_shader(vs);
            bail!("Vertex shader compile error: {log}");
        }

        let fs = gl
            .create_shader(glow::FRAGMENT_SHADER)
            .map_err(|e| anyhow::anyhow!("create fs: {e}"))?;
        gl.shader_source(fs, frag_src);
        gl.compile_shader(fs);
        if !gl.get_shader_compile_status(fs) {
            let log = gl.get_shader_info_log(fs);
            gl.delete_shader(vs);
            gl.delete_shader(fs);
            bail!("Fragment shader compile error: {log}");
        }

        let pr = gl
            .create_program()
            .map_err(|e| anyhow::anyhow!("create program: {e}"))?;
        gl.attach_shader(pr, vs);
        gl.attach_shader(pr, fs);
        gl.link_program(pr);
        gl.delete_shader(vs);
        gl.delete_shader(fs);

        if !gl.get_program_link_status(pr) {
            let log = gl.get_program_info_log(pr);
            gl.delete_program(pr);
            bail!("Program link error: {log}");
        }
        Ok(pr)
    }
}

pub struct RenderTarget {
    pub tex: glow::Texture,
    pub fb: glow::Framebuffer,
}

pub fn create_target(gl: &glow::Context, w: i32, h: i32, floating: bool) -> Result<RenderTarget> {
    unsafe {
        let tex = gl
            .create_texture()
            .map_err(|e| anyhow::anyhow!("create_texture: {e}"))?;
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        let internal = if floating {
            glow::RGBA16F as i32
        } else {
            glow::RGBA8 as i32
        };
        let ty = if floating {
            glow::FLOAT
        } else {
            glow::UNSIGNED_BYTE
        };
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            internal,
            w,
            h,
            0,
            glow::RGBA,
            ty,
            glow::PixelUnpackData::Slice(None),
        );
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);

        let fb = gl
            .create_framebuffer()
            .map_err(|e| anyhow::anyhow!("create_framebuffer: {e}"))?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fb));
        gl.framebuffer_texture_2d(
            glow::FRAMEBUFFER,
            glow::COLOR_ATTACHMENT0,
            glow::TEXTURE_2D,
            Some(tex),
            0,
        );
        if gl.check_framebuffer_status(glow::FRAMEBUFFER) != glow::FRAMEBUFFER_COMPLETE {
            bail!("Incomplete framebuffer");
        }
        gl.clear_color(0.0, 0.0, 0.0, 0.0);
        gl.clear(glow::COLOR_BUFFER_BIT);
        Ok(RenderTarget { tex, fb })
    }
}

pub struct AaTarget {
    pub w: i32,
    pub h: i32,
    pub tex: glow::Texture,
    pub resolve_fb: glow::Framebuffer,
    pub fb: glow::Framebuffer,
    pub color: glow::Renderbuffer,
    pub depth: Option<glow::Renderbuffer>,
    closed: bool,
}

impl AaTarget {
    pub fn new(gl: &glow::Context, w: i32, h: i32, samples: i32, with_depth: bool) -> Result<Self> {
        unsafe {
            let max_samples = gl.get_parameter_i32(glow::MAX_SAMPLES).max(1);
            let actual_samples = samples.clamp(1, max_samples);
            let rt = create_target(gl, w, h, false)?;
            let fb = gl
                .create_framebuffer()
                .map_err(|e| anyhow::anyhow!("create msaa fb: {e}"))?;
            let color = gl
                .create_renderbuffer()
                .map_err(|e| anyhow::anyhow!("create color rb: {e}"))?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fb));
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(color));
            gl.renderbuffer_storage_multisample(
                glow::RENDERBUFFER,
                actual_samples,
                glow::RGBA8,
                w,
                h,
            );
            gl.framebuffer_renderbuffer(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::RENDERBUFFER,
                Some(color),
            );
            let depth = if with_depth {
                let d = gl
                    .create_renderbuffer()
                    .map_err(|e| anyhow::anyhow!("create depth rb: {e}"))?;
                gl.bind_renderbuffer(glow::RENDERBUFFER, Some(d));
                gl.renderbuffer_storage_multisample(
                    glow::RENDERBUFFER,
                    actual_samples,
                    glow::DEPTH24_STENCIL8,
                    w,
                    h,
                );
                gl.framebuffer_renderbuffer(
                    glow::FRAMEBUFFER,
                    glow::DEPTH_ATTACHMENT,
                    glow::RENDERBUFFER,
                    Some(d),
                );
                Some(d)
            } else {
                None
            };
            if gl.check_framebuffer_status(glow::FRAMEBUFFER) != glow::FRAMEBUFFER_COMPLETE {
                gl.delete_texture(rt.tex);
                gl.delete_framebuffer(rt.fb);
                gl.delete_framebuffer(fb);
                gl.delete_renderbuffer(color);
                if let Some(d) = depth {
                    gl.delete_renderbuffer(d);
                }
                bail!("Multisample geometry target incomplete");
            }
            gl.viewport(0, 0, w, h);
            gl.clear_color(0.0, 0.0, 0.0, 0.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            Ok(Self {
                w,
                h,
                tex: rt.tex,
                resolve_fb: rt.fb,
                fb,
                color,
                depth,
                closed: false,
            })
        }
    }

    pub fn resolve(&self, gl: &glow::Context) -> glow::Texture {
        unsafe {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.fb));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.resolve_fb));
            gl.blit_framebuffer(
                0,
                0,
                self.w,
                self.h,
                0,
                0,
                self.w,
                self.h,
                glow::COLOR_BUFFER_BIT,
                glow::NEAREST,
            );
        }
        self.tex
    }

    pub fn close(&mut self, gl: &glow::Context) {
        if self.closed {
            return;
        }
        self.closed = true;
        unsafe {
            gl.delete_texture(self.tex);
            gl.delete_framebuffer(self.resolve_fb);
            gl.delete_framebuffer(self.fb);
            gl.delete_renderbuffer(self.color);
            if let Some(d) = self.depth {
                gl.delete_renderbuffer(d);
            }
        }
    }
}

pub fn set_uniform_1i(gl: &glow::Context, pr: glow::Program, name: &str, v: i32) {
    unsafe {
        if let Some(loc) = gl.get_uniform_location(pr, name) {
            gl.uniform_1_i32(Some(&loc), v);
        }
    }
}

pub fn set_uniform_1f(gl: &glow::Context, pr: glow::Program, name: &str, v: f32) {
    unsafe {
        if let Some(loc) = gl.get_uniform_location(pr, name) {
            gl.uniform_1_f32(Some(&loc), v);
        }
    }
}

pub fn set_uniform_2f(gl: &glow::Context, pr: glow::Program, name: &str, x: f32, y: f32) {
    unsafe {
        if let Some(loc) = gl.get_uniform_location(pr, name) {
            gl.uniform_2_f32(Some(&loc), x, y);
        }
    }
}

pub fn set_uniform_3f(gl: &glow::Context, pr: glow::Program, name: &str, c: [f32; 3]) {
    unsafe {
        if let Some(loc) = gl.get_uniform_location(pr, name) {
            gl.uniform_3_f32(Some(&loc), c[0], c[1], c[2]);
        }
    }
}
