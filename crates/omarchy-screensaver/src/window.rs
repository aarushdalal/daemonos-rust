use crate::catalog::is_gpu_mode;
use crate::config::Config;
use crate::metrics::SystemMetrics;
use crate::modes::base::{BaseModeState, FONT_MONO};
use crate::modes::{create_mode, ScreensaverMode};
use crate::mpris::MediaInfo;
use crate::satisfying::surface::{create_satisfying_surface, SurfaceState};
use crate::theme::ThemePalette;
use gdk4::prelude::*;
use gtk4::prelude::*;
use gtk4::{
    Application, ApplicationWindow, CssProvider, DrawingArea, EventControllerKey,
    EventControllerMotion, GLArea, GestureClick, Overlay, TickCallbackId,
};
use pango::Weight;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

pub struct AppSharedState {
    pub metrics: SystemMetrics,
    pub media_info: Option<MediaInfo>,
    pub dismiss_cb: Option<Rc<dyn Fn()>>,
    pub toggle_visualizer_cb: Option<Rc<dyn Fn()>>,
}

pub struct WindowInner {
    pub monitor: gdk4::Monitor,
    pub monitor_index: usize,
    pub config: Config,
    pub theme: ThemePalette,
    pub mode_name: String,
    pub is_preview: bool,
    pub is_debug: bool,
    pub is_ambient: bool,
    pub active_mode: Box<dyn ScreensaverMode>,
    pub gpu_area: Option<GLArea>,
    pub gpu_state: Option<Rc<RefCell<SurfaceState>>>,
    pub hud_base: BaseModeState,
    pub started_at: Instant,
    pub initial_mouse_pos: Option<(f64, f64)>,
    pub last_tick_at: Option<Instant>,
    pub frame_count: u32,
    pub fps_accum_s: f64,
    pub live_fps: f64,
    pub current_scale: f64,
    pub window_width: i32,
    pub window_height: i32,
    pub cairo_tick_id: Option<TickCallbackId>,
}

pub struct ScreensaverWindow {
    pub window: ApplicationWindow,
    pub drawing_area: DrawingArea,
    pub overlay: Overlay,
    pub hud_overlay_area: DrawingArea,
    pub inner: Rc<RefCell<WindowInner>>,
    pub shared: Rc<RefCell<AppSharedState>>,
}

impl ScreensaverWindow {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        app: &Application,
        monitor: gdk4::Monitor,
        monitor_index: usize,
        config: Config,
        theme: ThemePalette,
        mode_name: String,
        is_preview: bool,
        is_debug: bool,
        is_ambient: bool,
        shared: Rc<RefCell<AppSharedState>>,
    ) -> Rc<Self> {
        let window = ApplicationWindow::builder()
            .application(app)
            .title(format!("Omarchy Screensaver (Monitor {monitor_index})"))
            .decorated(false)
            .resizable(false)
            .build();
        window.add_css_class("omarchy-screensaver-window");

        let geom = monitor.geometry();
        window.set_default_size(geom.width(), geom.height());
        window.fullscreen_on_monitor(&monitor);

        if let Some(cursor) = gdk4::Cursor::from_name("none", None) {
            window.set_cursor(Some(&cursor));
        }

        let drawing_area = DrawingArea::new();
        drawing_area.set_hexpand(true);
        drawing_area.set_vexpand(true);
        drawing_area.add_css_class("omarchy-screensaver-surface");

        let hud_overlay_area = DrawingArea::new();
        hud_overlay_area.set_hexpand(true);
        hud_overlay_area.set_vexpand(true);
        hud_overlay_area.set_can_target(false);
        hud_overlay_area.add_css_class("omarchy-screensaver-surface");

        let overlay = Overlay::new();
        overlay.set_child(Some(&drawing_area));
        if is_preview || is_debug {
            overlay.add_overlay(&hud_overlay_area);
        }
        window.set_child(Some(&overlay));

        let active_mode = create_mode(&mode_name, theme.clone(), config.clone(), monitor_index);
        let hud_base = BaseModeState::new(theme.clone(), config.clone(), monitor_index);

        let inner = Rc::new(RefCell::new(WindowInner {
            monitor,
            monitor_index,
            config,
            theme,
            mode_name,
            is_preview,
            is_debug,
            is_ambient,
            active_mode,
            gpu_area: None,
            gpu_state: None,
            hud_base,
            started_at: Instant::now(),
            initial_mouse_pos: None,
            last_tick_at: None,
            frame_count: 0,
            fps_accum_s: 0.0,
            live_fps: 60.0,
            current_scale: 1.0,
            window_width: 0,
            window_height: 0,
            cairo_tick_id: None,
        }));

        let win_rc = Rc::new(Self {
            window,
            drawing_area,
            overlay,
            hud_overlay_area,
            inner,
            shared,
        });

        win_rc.install_css();
        win_rc.setup_drawing();
        win_rc.update_surface_for_mode();
        win_rc.setup_input_controllers();
        win_rc
    }

    fn install_css(&self) {
        let css = CssProvider::new();
        css.load_from_string(
            "window.omarchy-screensaver-window { background: #000000; box-shadow: none; }\
             .omarchy-screensaver-surface { background: transparent; margin: 0; padding: 0; }",
        );
        if let Some(display) = gdk4::Display::default() {
            gtk4::style_context_add_provider_for_display(
                &display,
                &css,
                gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
    }

    fn setup_drawing(&self) {
        let inner_draw = Rc::clone(&self.inner);
        let shared_draw = Rc::clone(&self.shared);
        self.drawing_area.set_draw_func(move |_area, cr, width, height| {
            if width <= 0 || height <= 0 {
                return;
            }
            let mut st = inner_draw.borrow_mut();
            if st.active_mode.is_gpu() {
                return;
            }
            if (width, height) != (st.window_width, st.window_height) {
                st.window_width = width;
                st.window_height = height;
                st.active_mode.on_resize(width, height);
            }
            let scale = (width as f64 / 1920.0).min(height as f64 / 1080.0).clamp(0.5, 2.0);
            st.current_scale = scale;
            st.active_mode.render(cr, width, height, scale);

            // Drop mutable borrow? Wait: hud_base is another field on st, split borrow via &mut *st!
            let inner_ref = &mut *st;
            if inner_ref.is_preview {
                render_preview_banner(inner_ref, cr, width);
            }
            if inner_ref.is_debug {
                let sh = shared_draw.borrow();
                render_debug_hud(inner_ref, &sh.metrics, cr, width, height);
            }
        });

        let inner_hud = Rc::clone(&self.inner);
        let shared_hud = Rc::clone(&self.shared);
        self.hud_overlay_area.set_draw_func(move |_area, cr, width, height| {
            if width <= 0 || height <= 0 {
                return;
            }
            let mut st = inner_hud.borrow_mut();
            if !st.active_mode.is_gpu() {
                // Rendered directly on drawing_area to match classic window.py draw order
                return;
            }
            st.window_width = width;
            st.window_height = height;
            st.current_scale = (width as f64 / 1920.0).min(height as f64 / 1080.0).clamp(0.5, 2.0);
            let inner_ref = &mut *st;
            if inner_ref.is_preview {
                render_preview_banner(inner_ref, cr, width);
            }
            if inner_ref.is_debug {
                let sh = shared_hud.borrow();
                render_debug_hud(inner_ref, &sh.metrics, cr, width, height);
            }
        });
    }

    fn ensure_cairo_tick(&self) {
        if self.inner.borrow().cairo_tick_id.is_some() {
            return;
        }
        let inner_tick = Rc::clone(&self.inner);
        let shared_tick = Rc::clone(&self.shared);
        let id = self.drawing_area.add_tick_callback(move |area, _clock| {
            let mut st = inner_tick.borrow_mut();
            let now = Instant::now();
            let Some(prev) = st.last_tick_at else {
                st.last_tick_at = Some(now);
                return glib::ControlFlow::Continue;
            };
            let dt = now.duration_since(prev).as_secs_f64();

            let sh = shared_tick.borrow();
            let mode_fps = st.active_mode.target_fps();
            let mut target_fps = (st.config.fps.min(mode_fps)) as f64;
            if st.is_ambient && st.mode_name != "visualizer" {
                target_fps = target_fps.min(40.0);
            }
            if !sh.metrics.ac_online && st.config.battery_reduce_fps {
                target_fps = target_fps.min(st.config.battery_fps as f64);
            }

            let budget = 1.0 / target_fps.max(1.0);
            if dt < budget * 0.92 {
                return glib::ControlFlow::Continue;
            }
            st.last_tick_at = Some(now);

            st.frame_count += 1;
            st.fps_accum_s += dt;
            if st.fps_accum_s >= 0.5 {
                st.live_fps = st.frame_count as f64 / st.fps_accum_s;
                st.frame_count = 0;
                st.fps_accum_s = 0.0;
            }

            let clamped_dt = dt.min(0.25);
            st.active_mode
                .update(clamped_dt, Some(&sh.metrics), sh.media_info.as_ref());
            area.queue_draw();
            glib::ControlFlow::Continue
        });
        self.inner.borrow_mut().cairo_tick_id = Some(id);
    }

    fn stop_cairo_tick(&self) {
        if let Some(id) = self.inner.borrow_mut().cairo_tick_id.take() {
            id.remove();
        }
    }

    pub fn update_surface_for_mode(&self) {
        let is_gpu = {
            let st = self.inner.borrow();
            st.active_mode.is_gpu() || is_gpu_mode(&st.mode_name)
        };

        if is_gpu {
            self.stop_cairo_tick();
            let (mode_name, theme, config, is_ambient, prev_area, prev_state) = {
                let mut st = self.inner.borrow_mut();
                (
                    st.mode_name.clone(),
                    st.theme.clone(),
                    st.config.clone(),
                    st.is_ambient,
                    st.gpu_area.take(),
                    st.gpu_state.take(),
                )
            };
            if let (Some(area), Some(state)) = (prev_area, prev_state) {
                state.borrow_mut().close(&area);
            }

            let (gl_area, gl_state) =
                create_satisfying_surface(&mode_name, theme, config, is_ambient);
            gl_area.add_css_class("omarchy-screensaver-surface");
            {
                let sh = self.shared.borrow();
                gl_state.borrow_mut().ac_online = sh.metrics.ac_online;
            }
            self.overlay.set_child(Some(&gl_area));
            let mut st = self.inner.borrow_mut();
            st.gpu_area = Some(gl_area);
            st.gpu_state = Some(gl_state);
            if st.is_preview || st.is_debug {
                self.hud_overlay_area.queue_draw();
            }
        } else {
            let (prev_area, prev_state) = {
                let mut st = self.inner.borrow_mut();
                (st.gpu_area.take(), st.gpu_state.take())
            };
            if let (Some(area), Some(state)) = (prev_area, prev_state) {
                state.borrow_mut().close(&area);
            }
            if self.overlay.child().as_ref() != Some(self.drawing_area.upcast_ref()) {
                self.overlay.set_child(Some(&self.drawing_area));
            }
            self.ensure_cairo_tick();
        }
    }

    fn setup_input_controllers(&self) {
        // Keyboard controller
        let key_ctrl = EventControllerKey::new();
        let inner_key = Rc::clone(&self.inner);
        let shared_key = Rc::clone(&self.shared);
        key_ctrl.connect_key_pressed(move |_ctrl, keyval, _keycode, state| {
            let (action, dismiss_cb, toggle_cb) = {
                let st = inner_key.borrow();
                let sh = shared_key.borrow();
                if st.is_preview {
                    ("stop", sh.dismiss_cb.clone(), None)
                } else if st.is_ambient {
                    if matches!(
                        keyval,
                        gdk4::Key::t | gdk4::Key::T | gdk4::Key::v | gdk4::Key::V
                    ) {
                        ("stop", None, sh.toggle_visualizer_cb.clone())
                    } else if st.config.ambient_exit_on_key_press {
                        ("stop", sh.dismiss_cb.clone(), None)
                    } else {
                        ("proceed", None, None)
                    }
                } else if is_modifier_keyval(keyval) {
                    ("proceed", None, None)
                } else {
                    let mod_mask = gdk4::ModifierType::SUPER_MASK
                        | gdk4::ModifierType::CONTROL_MASK
                        | gdk4::ModifierType::ALT_MASK;
                    if state.intersects(mod_mask) {
                        ("proceed", None, None)
                    } else if matches!(keyval, gdk4::Key::Escape | gdk4::Key::q | gdk4::Key::Q)
                        || st.config.exit_on_key_press
                    {
                        ("stop", sh.dismiss_cb.clone(), None)
                    } else {
                        ("proceed", None, None)
                    }
                }
            };

            if let Some(toggle) = toggle_cb {
                toggle();
            }
            if let Some(dismiss) = dismiss_cb {
                dismiss();
            }
            if action == "stop" {
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        self.window.add_controller(key_ctrl);

        // Mouse motion controller
        let motion_ctrl = EventControllerMotion::new();
        let inner_motion = Rc::clone(&self.inner);
        let shared_motion = Rc::clone(&self.shared);
        motion_ctrl.connect_motion(move |_ctrl, x, y| {
            let mut st = inner_motion.borrow_mut();
            if st.is_preview {
                return;
            }
            if st.is_ambient && !st.config.ambient_exit_on_mouse_move {
                return;
            }
            let Some((x0, y0)) = st.initial_mouse_pos else {
                st.initial_mouse_pos = Some((x, y));
                return;
            };
            if !st.config.exit_on_mouse_move {
                return;
            }
            let threshold = if st.is_ambient {
                st.config.ambient_mouse_move_threshold
            } else {
                st.config.mouse_move_threshold
            };
            if (x - x0).hypot(y - y0) >= threshold {
                drop(st);
                let dismiss_cb = shared_motion.borrow().dismiss_cb.clone();
                if let Some(dismiss) = dismiss_cb {
                    dismiss();
                }
            }
        });
        self.window.add_controller(motion_ctrl);

        // Mouse click controller
        let click_ctrl = GestureClick::new();
        let inner_click = Rc::clone(&self.inner);
        let shared_click = Rc::clone(&self.shared);
        click_ctrl.connect_pressed(move |_gesture, _n_press, _x, _y| {
            let st = inner_click.borrow();
            if st.is_ambient && !st.config.ambient_exit_on_mouse_click {
                return;
            }
            drop(st);
            let dismiss_cb = shared_click.borrow().dismiss_cb.clone();
            if let Some(dismiss) = dismiss_cb {
                dismiss();
            }
        });
        self.window.add_controller(click_ctrl);
    }

    pub fn set_mode(&self, mode_name: &str) {
        {
            let mut st = self.inner.borrow_mut();
            if st.mode_name == mode_name {
                return;
            }
            st.mode_name = mode_name.to_string();
            st.last_tick_at = None;
            st.active_mode.close();
            let theme = st.theme.clone();
            let config = st.config.clone();
            let monitor_index = st.monitor_index;
            let (w, h) = (st.window_width, st.window_height);
            st.active_mode = create_mode(mode_name, theme, config, monitor_index);
            if w > 0 && h > 0 {
                st.active_mode.on_resize(w, h);
            }
        }
        self.update_surface_for_mode();
    }

    pub fn set_theme(&self, theme: &ThemePalette) {
        let mut st = self.inner.borrow_mut();
        st.theme = theme.clone();
        st.hud_base.update_theme(theme);
        st.active_mode.update_theme(theme);
        if let Some(ref gs) = st.gpu_state {
            gs.borrow_mut().update_theme(theme);
        }
    }

    pub fn set_config(&self, config: &Config) {
        let mut st = self.inner.borrow_mut();
        st.config = config.clone();
        st.hud_base.update_config(config);
        st.active_mode.update_config(config);
        if let Some(ref gs) = st.gpu_state {
            gs.borrow_mut().update_config(config);
        }
    }

    pub fn sync_power(&self, ac_online: bool) {
        let st = self.inner.borrow();
        if let Some(ref gs) = st.gpu_state {
            gs.borrow_mut().ac_online = ac_online;
        }
    }

    pub fn close(&self) {
        self.stop_cairo_tick();
        {
            let mut st = self.inner.borrow_mut();
            st.active_mode.close();
            let area = st.gpu_area.take();
            let gs = st.gpu_state.take();
            if let (Some(a), Some(s)) = (area, gs) {
                s.borrow_mut().close(&a);
            }
        }
        self.window.close();
    }
}

fn is_modifier_keyval(keyval: gdk4::Key) -> bool {
    matches!(
        keyval,
        gdk4::Key::Super_L
            | gdk4::Key::Super_R
            | gdk4::Key::Control_L
            | gdk4::Key::Control_R
            | gdk4::Key::Alt_L
            | gdk4::Key::Alt_R
            | gdk4::Key::Shift_L
            | gdk4::Key::Shift_R
            | gdk4::Key::Caps_Lock
            | gdk4::Key::Num_Lock
            | gdk4::Key::ISO_Level3_Shift
            | gdk4::Key::Meta_L
            | gdk4::Key::Meta_R
    )
}

fn render_preview_banner(st: &mut WindowInner, cr: &cairo::Context, width: i32) {
    let elapsed = st.started_at.elapsed().as_secs_f64();
    let banner_alpha = (1.0 - elapsed / 4.0).max(0.0);
    if banner_alpha <= 0.05 {
        return;
    }
    let banner_text = "OMARCHY SCREENSAVER  •  PREVIEW MODE  [PRESS ANY KEY OR ESC TO EXIT]";
    let color = st.theme.text_accent_color(banner_alpha);
    st.hud_base.draw_text(
        cr,
        banner_text,
        width as f64 * 0.5,
        32.0,
        FONT_MONO,
        11.0,
        color,
        "center",
        Weight::Bold,
        true,
        Some((width as f64 * 0.90).max(240.0)),
        true,
        true,
        0.55,
    );
}

fn render_debug_hud(
    st: &mut WindowInner,
    m: &SystemMetrics,
    cr: &cairo::Context,
    width: i32,
    _height: i32,
) {
    let hx = 24.0;
    let hy = 24.0;
    let pad_x = hx + 16.0;
    let line_h = 19.0;

    let cpu_val = format!("{:.1}%", m.cpu_percent);
    let mem_val = format!("{:.1} / {:.1} GiB", m.mem_used_gib, m.mem_total_gib);
    let power_val = format!(
        "{} ({}%)",
        if m.ac_online { "AC Connected" } else { "Battery" },
        m.battery_percent
    );

    let debug_lines: [(&str, String); 9] = [
        ("Renderer", "GTK4 / Cairo + GLES3 (Rust Engine)".to_string()),
        ("Backend", "Wayland (Hyprland)".to_string()),
        ("Monitor", format!("{width}x{} (Scale {:.1})", st.window_height, st.current_scale)),
        ("Framerate", format!("{:.1} FPS (Target: {})", st.live_fps, st.config.fps)),
        ("Active Theme", st.theme.name.clone()),
        ("Visual Mode", st.mode_name.clone()),
        ("CPU Load", format!("{cpu_val} ({})", m.cpu_model)),
        ("Memory", mem_val),
        ("Power State", power_val),
    ];

    let (title_w, _) = st
        .hud_base
        .measure_text(cr, "OMARCHY SCREENSAVER DEBUG", FONT_MONO, 11.0, Weight::Bold, None);
    let mut key_w: f64 = 0.0;
    let mut raw_val_w: f64 = 0.0;
    for (k, v) in &debug_lines {
        let lbl = format!("{k:<12} : ");
        key_w = key_w.max(st.hud_base.measure_text(cr, &lbl, FONT_MONO, 9.5, Weight::Normal, None).0);
        raw_val_w = raw_val_w.max(st.hud_base.measure_text(cr, v, FONT_MONO, 9.5, Weight::Normal, None).0);
    }
    let max_allowed_w = ((width as f64) - hx * 2.0).max(320.0);
    let val_max_w = raw_val_w
        .min((max_allowed_w - 32.0 - key_w - 8.0).max(140.0))
        .max(140.0);
    let hud_w = (title_w + 32.0)
        .max(340.0)
        .max(key_w + val_max_w + 40.0)
        .min(max_allowed_w);
    let hud_h = 20.0 + line_h * 1.2 + (debug_lines.len() as f64) * line_h + 12.0;

    st.hud_base.draw_glass_box(cr, hx, hy, hud_w, hud_h, 8.0, 0.88, 0.55);

    let mut cur_y = hy + 20.0;
    let accent = st.theme.text_accent_color(1.0);
    st.hud_base.draw_text(
        cr,
        "OMARCHY SCREENSAVER DEBUG",
        pad_x,
        cur_y,
        FONT_MONO,
        11.0,
        accent,
        "left",
        Weight::Bold,
        false,
        Some(hud_w - 32.0),
        true,
        false,
        0.55,
    );
    cur_y += line_h * 1.2;

    let val_x = pad_x + key_w + 6.0;
    let muted = st.theme.text_muted_color(0.95);
    let primary = st.theme.text_primary_color(1.0);
    for (k, v) in &debug_lines {
        let lbl = format!("{k:<12} : ");
        st.hud_base.draw_text(
            cr,
            &lbl,
            pad_x,
            cur_y,
            FONT_MONO,
            9.5,
            muted,
            "left",
            Weight::Normal,
            false,
            None,
            true,
            false,
            0.55,
        );
        st.hud_base.draw_text(
            cr,
            v,
            val_x,
            cur_y,
            FONT_MONO,
            9.5,
            primary,
            "left",
            Weight::Normal,
            false,
            Some(val_max_w),
            true,
            false,
            0.55,
        );
        cur_y += line_h;
    }
}
