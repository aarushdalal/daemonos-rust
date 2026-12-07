use crate::config::Config;
use crate::satisfying::engine::{profile_cfg, Engine};
use crate::satisfying::gl::create_glow_context;
use crate::satisfying::preferences::Preferences;
use crate::theme::ThemePalette;
use glow::HasContext;
use gtk4::prelude::*;
use gtk4::GLArea;
use std::cell::RefCell;
use std::rc::Rc;

pub struct SurfaceState {
    pub effect: String,
    pub quality: String,
    pub seed: u64,
    pub params: serde_json::Map<String, serde_json::Value>,
    pub theme: ThemePalette,
    pub config: Config,
    pub ac_online: bool,
    pub is_ambient: bool,
    gl: Option<glow::Context>,
    engine: Option<Engine>,
    previous_s: f64,
    pending_dt: f64,
    next_due_s: f64,
}

impl SurfaceState {
    pub fn update_theme(&mut self, theme: &ThemePalette) {
        self.theme = theme.clone();
        if let Some(ref mut eng) = self.engine {
            eng.update_theme(theme);
        }
    }

    pub fn update_config(&mut self, config: &Config) {
        self.config = config.clone();
        if let Some(ref mut eng) = self.engine {
            eng.update_config(config);
        }
    }

    pub fn close(&mut self, area: &GLArea) {
        if area.is_realized() {
            area.make_current();
        }
        if let (Some(mut eng), Some(gl)) = (self.engine.take(), self.gl.as_ref()) {
            eng.close(gl);
        }
    }
}

pub fn create_satisfying_surface(
    effect: &str,
    theme: ThemePalette,
    config: Config,
    is_ambient: bool,
) -> (GLArea, Rc<RefCell<SurfaceState>>) {
    let pref = Preferences::load(None).ok();
    let quality = pref
        .as_ref()
        .map(|p| p.quality().to_string())
        .unwrap_or_else(|| "balanced".into());
    let seed = pref.as_ref().map(|p| p.seed()).unwrap_or(1);
    let params = pref
        .as_ref()
        .map(|p| p.effect_params(effect))
        .unwrap_or_default();

    let state = Rc::new(RefCell::new(SurfaceState {
        effect: effect.to_string(),
        quality,
        seed,
        params,
        theme,
        config,
        ac_online: true,
        is_ambient,
        gl: None,
        engine: None,
        previous_s: 0.0,
        pending_dt: 0.0,
        next_due_s: 0.0,
    }));

    let area = GLArea::new();
    area.add_css_class("omarchy-screensaver-surface");
    area.set_required_version(3, 0);
    #[allow(deprecated)]
    area.set_use_es(true);
    area.set_has_depth_buffer(false);
    area.set_auto_render(false);
    area.set_hexpand(true);
    area.set_vexpand(true);

    area.connect_realize(|a| {
        a.make_current();
        if let Some(err) = a.error() {
            eprintln!("[omarchy-screensaver] GLArea realize error: {err}");
        }
    });

    let st_un = Rc::clone(&state);
    area.connect_unrealize(move |a| {
        a.make_current();
        let mut s = st_un.borrow_mut();
        if let (Some(mut eng), Some(gl)) = (s.engine.take(), s.gl.as_ref()) {
            eng.close(gl);
        }
        s.gl = None;
    });

    let st_ren = Rc::clone(&state);
    area.connect_render(move |a, _ctx| {
        let scale = a.scale_factor();
        let w = a.width() * scale;
        let h = a.height() * scale;
        if w < 1 || h < 1 {
            return gtk4::glib::Propagation::Stop;
        }
        let mut s = st_ren.borrow_mut();
        let s_ref = &mut *s;
        if s_ref.gl.is_none() {
            s_ref.gl = Some(unsafe { create_glow_context() });
        }
        let fb = unsafe {
            s_ref
                .gl
                .as_ref()
                .unwrap()
                .get_parameter_i32(glow::FRAMEBUFFER_BINDING)
        };
        let need_rebuild = s_ref.engine.as_ref().is_none_or(|e| e.w != w || e.h != h);
        if need_rebuild {
            if let (Some(mut old_eng), Some(gl)) = (s_ref.engine.take(), s_ref.gl.as_ref()) {
                old_eng.close(gl);
            }
            let gl = s_ref.gl.as_ref().unwrap();
            match Engine::new(
                gl,
                &s_ref.effect,
                w,
                h,
                &s_ref.quality,
                s_ref.seed,
                Some(&s_ref.params),
                Some(&s_ref.theme),
                Some(&s_ref.config),
            ) {
                Ok(eng) => s_ref.engine = Some(eng),
                Err(err) => {
                    eprintln!("[omarchy-screensaver] GPU engine init error for {}: {err}", s_ref.effect);
                    return gtk4::glib::Propagation::Stop;
                }
            }
        }
        let dt = s.pending_dt;
        s.pending_dt = 0.0;
        let theme_snap = s.theme.clone();
        if let Some(ref mut eng) = s.engine {
            eng.update_theme(&theme_snap);
            let gl_ctx = unsafe { create_glow_context() };
            eng.render(&gl_ctx, dt, fb, w, h);
        }
        gtk4::glib::Propagation::Stop
    });

    let st_tick = Rc::clone(&state);
    area.add_tick_callback(move |a, clock| {
        let now = clock.frame_time() as f64 / 1e6;
        let mut s = st_tick.borrow_mut();
        if !a.is_mapped() {
            s.previous_s = now;
            s.pending_dt = 0.0;
            s.next_due_s = 0.0;
            return gtk4::glib::ControlFlow::Continue;
        }
        if s.previous_s == 0.0 {
            s.previous_s = now;
        }
        if s.next_due_s == 0.0 {
            s.next_due_s = now;
        }
        let elapsed = now - s.previous_s;
        s.previous_s = now;
        s.pending_dt += elapsed.min(0.25);

        let mut fps = profile_cfg(&s.quality).fps as f64;
        fps = fps.min(s.config.fps as f64);
        if !s.ac_online && s.config.battery_reduce_fps {
            fps = fps.min(s.config.battery_fps as f64);
        }
        if s.is_ambient {
            fps = fps.min(40.0);
        }
        let interval = 1.0 / fps.max(1.0);
        if now + 1e-6 >= s.next_due_s {
            a.queue_render();
            s.next_due_s = if now - s.next_due_s > interval {
                now + interval
            } else {
                s.next_due_s + interval
            };
        }
        gtk4::glib::ControlFlow::Continue
    });

    (area, state)
}
