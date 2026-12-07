use crate::config::Config;
use crate::satisfying::generative::Generative;
use crate::satisfying::gl::{
    compile_program, create_target, set_uniform_1f, set_uniform_1i, set_uniform_2f, set_uniform_3f,
    AaTarget, RenderTarget,
};
use crate::satisfying::machine_gpu::MachineGpu;
use crate::satisfying::physical::Physical;
use crate::satisfying::rain::Rain;
use crate::satisfying::scenes::{harmonograph, Geometry, InkFilaments};
use crate::satisfying::settings::validate;
use crate::satisfying::shaders::{
    composite_frag, cosmic_frag, ink_choreography_frag, ink_frag, material_frag, sand_step_frag,
    sand_view_frag, wave_frag, wave_view_frag, GEOM_FRAG, GEOM_VERT, QUAD,
};
use crate::satisfying::world::WorldGpu;
use crate::theme::ThemePalette;
use crate::wallpaper::with_wallpaper_manager;
use anyhow::Result;
use glow::HasContext;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::num::NonZeroU32;

pub struct ProfileCfg {
    pub scale: f64,
    pub fps: u32,
    pub sim: i32,
}

pub fn profile_cfg(quality: &str) -> ProfileCfg {
    match quality {
        "eco" => ProfileCfg { scale: 0.5, fps: 24, sim: 192 },
        "quality" => ProfileCfg { scale: 1.0, fps: 45, sim: 448 },
        _ => ProfileCfg { scale: 0.75, fps: 30, sim: 320 },
    }
}

pub fn is_generative(effect: &str) -> bool {
    matches!(
        effect,
        "zen_geometry"
            | "fractal_bloom"
            | "particle_architect"
            | "harmonic_sculpture"
            | "circuit_genesis"
            | "circuit_weaver"
    )
}

pub fn is_physical(effect: &str) -> bool {
    matches!(
        effect,
        "mechanical_eternity"
            | "silk_continuum"
            | "infinite_marble_machine"
            | "domino_architect"
            | "wave_field"
            | "orbital_synchronization"
            | "infinite_origami"
            | "monolithic_construction"
    )
}

pub struct Engine {
    pub effect: String,
    pub w: i32,
    pub h: i32,
    pub sw: i32,
    pub sh: i32,
    pub quality: String,
    pub seed: u64,
    pub next_seed: u64,
    pub params: Map<String, Value>,
    pub time: f64,
    pub accum: f64,
    pub index: usize,
    pub bg_opacity: f64,
    pub accent: [f64; 3],
    pub secondary: [f64; 3],
    pub dark_accent: [f64; 3],
    pub foreground: [f64; 3],
    pub intensity: f64,
    pub speed: f64,

    vao: glow::VertexArray,
    vbo: glow::Buffer,
    programs: HashMap<&'static str, glow::Program>,
    targets: Vec<RenderTarget>,
    aa_target: Option<AaTarget>,
    bg_tex: glow::Texture,
    material_target: Option<RenderTarget>,
    material_size: (i32, i32),

    ink: Option<InkFilaments>,
    harmonograph_path: Vec<[f64; 2]>,
    machine: Option<MachineGpu>,
    rain: Option<Rain>,
    generative: Option<Generative>,
    physical: Option<Physical>,
    world_gpu: Option<WorldGpu>,
}

fn extract_theme_colors(theme: Option<&ThemePalette>) -> ([f64; 3], [f64; 3], [f64; 3], [f64; 3]) {
    if let Some(p) = theme {
        let to3 = |c: [f64; 4]| [c[0], c[1], c[2]];
        return (
            to3(p.accent),
            to3(p.secondary),
            to3(p.dark_accent),
            to3(p.foreground),
        );
    }
    (
        [0.59, 0.45, 0.48],
        [0.79, 0.61, 0.61],
        [0.24, 0.18, 0.19],
        [0.76, 0.62, 0.55],
    )
}

fn f3(c: [f64; 3]) -> [f32; 3] {
    [c[0] as f32, c[1] as f32, c[2] as f32]
}

impl Engine {
    pub fn new(
        gl: &glow::Context,
        effect: &str,
        w: i32,
        h: i32,
        quality: &str,
        seed: u64,
        params: Option<&Map<String, Value>>,
        theme: Option<&ThemePalette>,
        config: Option<&Config>,
    ) -> Result<Self> {
        let prof = profile_cfg(quality);
        let validated = validate(effect, params)?;
        let validated_map: Map<String, Value> = validated.into_iter().collect();
        let (accent, secondary, dark_accent, foreground) = extract_theme_colors(theme);
        let bg_opacity = config
            .map(|c| c.background_opacity.clamp(0.0, 1.0))
            .unwrap_or(0.68);
        let intensity = validated_map
            .get("brightness")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.90)
            .clamp(0.03, 1.0);
        let mut speed = validated_map
            .get("speed")
            .and_then(|v| v.as_f64())
            .unwrap_or(1.0)
            .clamp(0.1, 3.0);
        if validated_map
            .get("reduced_motion")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            speed *= 0.35;
        }

        let vao = unsafe { gl.create_vertex_array().map_err(|e| anyhow::anyhow!(e))? };
        unsafe { gl.bind_vertex_array(Some(vao)) };
        let vbo = unsafe { gl.create_buffer().map_err(|e| anyhow::anyhow!(e))? };

        let bg_tex = init_bg_texture(gl, w, h)?;

        let mut programs = HashMap::new();
        programs.insert("view", compile_program(gl, QUAD, &composite_frag())?);
        programs.insert("geom", compile_program(gl, GEOM_VERT, GEOM_FRAG)?);

        let sw = ((prof.sim as f64) * (w as f64 / h.max(1) as f64)) as i32;
        let sh = prof.sim;
        let mut targets = Vec::new();
        let mut aa_target = None;
        let mut material_target = None;
        let mut material_size = (w, h);
        let mut ink = None;
        let mut harmonograph_path = Vec::new();
        let mut machine = None;
        let mut rain = None;
        let mut generative = None;
        let mut physical = None;
        let mut world_gpu = None;

        match effect {
            "infinite_ripples" => {
                programs.insert("step", compile_program(gl, QUAD, &wave_frag())?);
                programs.insert("waveview", compile_program(gl, QUAD, &wave_view_frag())?);
                targets.push(create_target(gl, sw, sh, true)?);
                targets.push(create_target(gl, sw, sh, true)?);
            }
            "infinite_zen_garden" => {
                programs.insert("sandstep", compile_program(gl, QUAD, &sand_step_frag())?);
                programs.insert("sandview", compile_program(gl, QUAD, &sand_view_frag())?);
                targets.push(create_target(gl, sw, sh, true)?);
                targets.push(create_target(gl, sw, sh, true)?);
            }
            "ink_singularity" => {
                let d = validated_map.get("density").and_then(|v| v.as_u64()).unwrap_or(4) as usize;
                ink = Some(InkFilaments::new(seed, d, false, accent, secondary));
                programs.insert("step", compile_program(gl, QUAD, &ink_frag())?);
                targets.push(create_target(gl, sw, sh, true)?);
                targets.push(create_target(gl, sw, sh, true)?);
                aa_target = Some(AaTarget::new(gl, w, h, 4, false)?);
            }
            "ink_choreography" => {
                let d = validated_map.get("density").and_then(|v| v.as_u64()).unwrap_or(4) as usize;
                ink = Some(InkFilaments::new(seed, d, true, accent, secondary));
                programs.insert("step", compile_program(gl, QUAD, &ink_choreography_frag())?);
                targets.push(create_target(gl, sw, sh, true)?);
                targets.push(create_target(gl, sw, sh, true)?);
                aa_target = Some(AaTarget::new(gl, w, h, 4, false)?);
            }
            "harmonograph" => {
                aa_target = Some(AaTarget::new(gl, w, h, 4, false)?);
                let ratio = validated_map.get("frequency_ratio").and_then(|v| v.as_f64()).unwrap_or(3.0).clamp(1.0, 7.0);
                let damp = validated_map.get("damping").and_then(|v| v.as_f64()).unwrap_or(0.006).clamp(0.0, 0.1);
                harmonograph_path = harmonograph(36001, seed, ratio, damp);
            }
            "the_perfect_machine" => {
                machine = Some(MachineGpu::new(
                    gl,
                    ((w as f64) * prof.scale) as i32,
                    ((h as f64) * prof.scale) as i32,
                    seed,
                )?);
            }
            "liquid_obsidian" | "mercury_garden" => {
                programs.insert("material", compile_program(gl, QUAD, &material_frag())?);
                let (capw, caph) = match quality {
                    "eco" => (854.0, 480.0),
                    "quality" => (1920.0, 1080.0),
                    _ => (1280.0, 720.0),
                };
                let factor = prof.scale.min(capw / w as f64).min(caph / h as f64);
                let mw = ((w as f64 * factor) as i32).max(1);
                let mh = ((h as f64 * factor) as i32).max(1);
                material_size = (mw, mh);
                material_target = Some(create_target(gl, mw, mh, false)?);
            }
            "event_horizon" => {
                programs.insert("cosmic", compile_program(gl, QUAD, &cosmic_frag())?);
            }
            "midnight_rain" => {
                rain = Some(Rain::new(seed, validated_map.clone(), accent, secondary));
                aa_target = Some(AaTarget::new(gl, w, h, 4, false)?);
            }
            e if is_generative(e) => {
                generative = Some(Generative::new(effect, seed, validated_map.clone(), accent, secondary));
                aa_target = Some(AaTarget::new(gl, w, h, 4, false)?);
            }
            e if is_physical(e) => {
                physical = Some(Physical::new(effect, seed, validated_map.clone()));
                world_gpu = Some(WorldGpu::new(
                    gl,
                    ((w as f64) * prof.scale) as i32,
                    ((h as f64) * prof.scale) as i32,
                )?);
            }
            _ => {}
        }

        unsafe { gl.bind_framebuffer(glow::FRAMEBUFFER, None) };

        Ok(Self {
            effect: effect.to_string(),
            w,
            h,
            sw,
            sh,
            quality: quality.to_string(),
            seed,
            next_seed: seed,
            params: validated_map,
            time: 0.0,
            accum: 0.0,
            index: 0,
            bg_opacity,
            accent,
            secondary,
            dark_accent,
            foreground,
            intensity,
            speed,
            vao,
            vbo,
            programs,
            targets,
            aa_target,
            bg_tex,
            material_target,
            material_size,
            ink,
            harmonograph_path,
            machine,
            rain,
            generative,
            physical,
            world_gpu,
        })
    }

    pub fn update_theme(&mut self, theme: &ThemePalette) {
        let (a, s, d, f) = extract_theme_colors(Some(theme));
        self.accent = a;
        self.secondary = s;
        self.dark_accent = d;
        self.foreground = f;
        if let Some(ref mut g) = self.generative {
            g.update_theme(a, s);
        }
        if let Some(ref mut r) = self.rain {
            r.update_theme(a, s);
        }
        if let Some(ref mut ink) = self.ink {
            ink.accent = a;
            ink.secondary = s;
        }
    }

    pub fn update_config(&mut self, config: &Config) {
        self.bg_opacity = config.background_opacity.clamp(0.0, 1.0);
    }

    fn palette(&self) -> [f64; 3] {
        if self.params.get("monochrome").and_then(|v| v.as_bool()).unwrap_or(false) {
            return [0.3, 0.3, 0.3];
        }
        if let Some(arr) = self.params.get("custom_palette").and_then(|v| v.as_array())
            && arr.len() == 3
            && let (Some(r), Some(g), Some(b)) = (arr[0].as_f64(), arr[1].as_f64(), arr[2].as_f64())
        {
            return [r, g, b];
        }
        self.accent
    }

    fn param_f(&self, k: &str, def: f64) -> f64 {
        self.params.get(k).and_then(|v| v.as_f64()).unwrap_or(def)
    }

    fn quad(&self, gl: &glow::Context, key: &str, tex: Option<glow::Texture>, time: f64, dt: f64, w: i32, h: i32) {
        let pr = self.programs[key];
        unsafe {
            gl.use_program(Some(pr));
            gl.bind_vertex_array(Some(self.vao));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, tex);
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.bg_tex));
        }

        let (p1, p2, p3) = if self.effect == "infinite_ripples" {
            (
                self.param_f("frequency", 1.0),
                self.param_f("amplitude", 1.0),
                self.param_f("source_count", 3.0),
            )
        } else {
            (
                self.param_f("density", 4.0),
                self.param_f("vortex_strength", 0.6),
                self.param_f("trail_persistence", 0.6),
            )
        };

        set_uniform_1i(gl, pr, "state", 0);
        set_uniform_1i(gl, pr, "bg_state", 1);
        set_uniform_2f(gl, pr, "resolution", w as f32, h as f32);
        set_uniform_1f(gl, pr, "time", time as f32);
        set_uniform_1f(gl, pr, "dt", dt as f32);
        set_uniform_1f(gl, pr, "seed", self.seed as f32);
        set_uniform_1f(gl, pr, "intensity", self.intensity as f32);
        set_uniform_1f(gl, pr, "bg_opacity", self.bg_opacity as f32);
        set_uniform_3f(gl, pr, "accent", f3(self.palette()));
        set_uniform_3f(gl, pr, "secondary", f3(self.secondary));
        set_uniform_3f(gl, pr, "dark_accent", f3(self.dark_accent));
        set_uniform_1f(gl, pr, "wave_speed", self.param_f("wave_speed", 1.0) as f32);
        set_uniform_1f(gl, pr, "reflectivity", self.param_f("reflectivity", 0.7) as f32);
        set_uniform_1f(gl, pr, "p1", p1.clamp(0.1, 6.0) as f32);
        set_uniform_1f(gl, pr, "p2", p2.clamp(0.1, 2.0) as f32);
        set_uniform_1f(
            gl,
            pr,
            "p3",
            p3.clamp(if self.effect == "infinite_ripples" { 1.0 } else { 0.0 }, 4.0) as f32,
        );
        set_uniform_1f(gl, pr, "cycle", 120.0);
        set_uniform_1i(gl, pr, "garden", if self.effect == "mercury_garden" { 1 } else { 0 });
        set_uniform_1f(
            gl,
            pr,
            "droplet_count",
            self.param_f(
                "droplet_count",
                if self.effect == "liquid_obsidian" { 6.0 } else { 12.0 },
            ) as f32,
        );
        set_uniform_1f(
            gl,
            pr,
            "roughness",
            self.param_f(
                "roughness",
                if self.effect == "liquid_obsidian" { 0.4 } else { 0.3 },
            ) as f32,
        );
        set_uniform_1f(gl, pr, "star_density", self.param_f("star_density", 0.10) as f32);
        set_uniform_1f(gl, pr, "lensing", self.param_f("lensing", 1.0) as f32);
        set_uniform_1f(gl, pr, "tines", self.param_f("tines", 7.0) as f32);
        set_uniform_1f(gl, pr, "groove_depth", self.param_f("groove_depth", 1.0) as f32);
        unsafe { gl.draw_arrays(glow::TRIANGLES, 0, 3) };
    }

    fn draw_geometry(&self, gl: &glow::Context, geom: &Geometry, w: i32, h: i32) {
        let count = geom.vertex_count();
        if count == 0 {
            return;
        }
        let pr = self.programs["geom"];
        unsafe {
            gl.use_program(Some(pr));
            set_uniform_2f(gl, pr, "resolution", w as f32, h as f32);
            gl.bind_vertex_array(Some(self.vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck::cast_slice(&geom.data),
                glow::STREAM_DRAW,
            );
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, 24, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 3, glow::FLOAT, false, 24, 12);
            gl.draw_arrays(glow::TRIANGLES, 0, count);
        }
    }

    pub fn render(
        &mut self,
        gl: &glow::Context,
        raw_dt: f64,
        target_fb_id: i32,
        ow: i32,
        oh: i32,
    ) {
        let dt = raw_dt.clamp(0.0, 0.25) * self.speed;
        let old = self.time;
        self.time += dt;
        let target_fb = NonZeroU32::new(target_fb_id as u32).map(glow::NativeFramebuffer);

        unsafe {
            gl.disable(glow::BLEND);
            gl.disable(glow::DEPTH_TEST);
        }

        match self.effect.as_str() {
            "infinite_ripples" => {
                self.accum += dt;
                let fixed = 1.0 / 60.0;
                let steps = (((self.accum + 1e-9) / fixed) as usize).min(16);
                for _ in 0..steps {
                    let src_tex = self.targets[self.index].tex;
                    let dst_fb = self.targets[1 - self.index].fb;
                    unsafe {
                        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(dst_fb));
                        gl.viewport(0, 0, self.sw, self.sh);
                    }
                    self.quad(gl, "step", Some(src_tex), self.time - self.accum, fixed, self.sw, self.sh);
                    self.accum -= fixed;
                    self.index = 1 - self.index;
                }
                unsafe {
                    gl.bind_framebuffer(glow::FRAMEBUFFER, target_fb);
                    gl.viewport(0, 0, ow, oh);
                }
                self.quad(gl, "waveview", Some(self.targets[self.index].tex), self.time, dt, self.sw, self.sh);
            }
            "infinite_zen_garden" => {
                self.accum += dt;
                let fixed = 1.0 / 60.0;
                let steps = (((self.accum + 1e-9) / fixed) as usize).min(16);
                for _ in 0..steps {
                    let src_tex = self.targets[self.index].tex;
                    let dst_fb = self.targets[1 - self.index].fb;
                    unsafe {
                        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(dst_fb));
                        gl.viewport(0, 0, self.sw, self.sh);
                    }
                    self.quad(gl, "sandstep", Some(src_tex), self.time - self.accum, fixed, self.sw, self.sh);
                    self.accum -= fixed;
                    self.index = 1 - self.index;
                }
                unsafe {
                    gl.bind_framebuffer(glow::FRAMEBUFFER, target_fb);
                    gl.viewport(0, 0, ow, oh);
                }
                self.quad(gl, "sandview", Some(self.targets[self.index].tex), self.time, dt, self.sw, self.sh);
            }
            "ink_singularity" | "ink_choreography" => {
                self.accum += dt;
                let fixed = 1.0 / 60.0;
                let steps = (((self.accum + 1e-9) / fixed) as usize).min(16);
                let vortex = self.param_f("vortex_strength", 0.6);
                for _ in 0..steps {
                    let src_tex = self.targets[self.index].tex;
                    let dst_fb = self.targets[1 - self.index].fb;
                    unsafe {
                        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(dst_fb));
                        gl.viewport(0, 0, self.sw, self.sh);
                    }
                    self.quad(gl, "step", Some(src_tex), self.time - self.accum, fixed, self.sw, self.sh);
                    if let Some(ref mut ink) = self.ink {
                        ink.update(self.time - self.accum, fixed, vortex);
                    }
                    self.accum -= fixed;
                    self.index = 1 - self.index;
                }
                unsafe {
                    gl.bind_framebuffer(glow::FRAMEBUFFER, target_fb);
                    gl.viewport(0, 0, ow, oh);
                }
                self.quad(gl, "view", Some(self.targets[self.index].tex), self.time, dt, self.sw, self.sh);

                if let (Some(aa), Some(ink)) = (&self.aa_target, &self.ink) {
                    unsafe {
                        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(aa.fb));
                        gl.viewport(0, 0, self.w, self.h);
                        gl.clear_color(0.0, 0.0, 0.0, 0.0);
                        gl.clear(glow::COLOR_BUFFER_BIT);
                    }
                    let geo = ink.geometry(self.time, 1.0);
                    self.draw_geometry(gl, &geo, self.w, self.h);
                    let tex = aa.resolve(gl);
                    unsafe {
                        gl.bind_framebuffer(glow::FRAMEBUFFER, target_fb);
                        gl.viewport(0, 0, ow, oh);
                        gl.enable(glow::BLEND);
                        gl.blend_func_separate(glow::ONE, glow::ONE, glow::ZERO, glow::ONE);
                    }
                    self.quad(gl, "view", Some(tex), self.time, dt, self.w, self.h);
                    unsafe { gl.disable(glow::BLEND) };
                }
            }
            "harmonograph" => {
                if let Some(ref aa) = self.aa_target {
                    unsafe {
                        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(aa.fb));
                        gl.viewport(0, 0, self.w, self.h);
                    }
                    let cycle = 64.0;
                    let p = self.time % cycle;
                    let mut last = old % cycle;
                    if p < last {
                        unsafe {
                            gl.clear_color(0.0, 0.0, 0.0, 0.0);
                            gl.clear(glow::COLOR_BUFFER_BIT);
                        }
                        self.seed = if self.next_seed != self.seed { self.next_seed } else { self.seed + 1 };
                        let ratio = self.param_f("frequency_ratio", 3.0).clamp(1.0, 7.0);
                        let damp = self.param_f("damping", 0.006).clamp(0.0, 0.1);
                        self.harmonograph_path = harmonograph(36001, self.seed, ratio, damp);
                        last = 0.0;
                    }
                    let eff_last = if old == 0.0 && p > 0.0 {
                        0.0
                    } else {
                        ((last + 6.0) / 52.0).min(1.0)
                    };
                    let a = (eff_last * 36000.0) as usize;
                    let b = (((p + 6.0) / 52.0).min(1.0) * 36000.0) as usize;
                    let mut geo = Geometry::new();
                    if b > a && b < self.harmonograph_path.len() {
                        let acc = self.palette();
                        let sec = self.secondary;
                        let col = [
                            (acc[0] * 0.75 + sec[0] * 0.55).clamp(0.0, 1.0),
                            (acc[1] * 0.75 + sec[1] * 0.55).clamp(0.0, 1.0),
                            (acc[2] * 0.75 + sec[2] * 0.55).clamp(0.0, 1.0),
                        ];
                        let lw = self.param_f("line_width", 1.15).clamp(0.2, 2.0) * 1.9;
                        geo.line(&self.harmonograph_path[a..=b], col, lw);
                    }
                    self.draw_geometry(gl, &geo, self.w, self.h);
                    let tex = aa.resolve(gl);
                    unsafe {
                        gl.bind_framebuffer(glow::FRAMEBUFFER, target_fb);
                        gl.viewport(0, 0, ow, oh);
                    }
                    let saved = self.intensity;
                    self.intensity *= 1.0 - ((p - 55.0) / 9.0).clamp(0.0, 1.0);
                    self.quad(gl, "view", Some(tex), self.time, dt, self.w, self.h);
                    self.intensity = saved;
                    if p < 46.0 && b > 0 && b < self.harmonograph_path.len() {
                        let mut pen = Geometry::new();
                        let [px, py] = self.harmonograph_path[b];
                        let sc = self.secondary;
                        pen.disk(
                            px,
                            py,
                            0.0075,
                            [
                                (sc[0] * 1.5 * saved).min(1.0),
                                (sc[1] * 1.5 * saved).min(1.0),
                                (sc[2] * 1.5 * saved).min(1.0),
                            ],
                            18,
                            0.0,
                        );
                        self.draw_geometry(gl, &pen, ow, oh);
                    }
                }
            }
            "the_perfect_machine" => {
                let fin = self.param_f("finish", 0.7) as f32;
                let cam = self.param_f("camera_angle", 0.28) as f32;
                let pal = f3(self.palette());
                let t = self.time as f32;
                let inten = self.intensity as f32;
                if let Some(ref mut mg) = self.machine {
                    let tex = mg.render(gl, t, inten, pal, fin, cam);
                    unsafe {
                        gl.bind_framebuffer(glow::FRAMEBUFFER, target_fb);
                        gl.viewport(0, 0, ow, oh);
                    }
                    let saved = self.intensity;
                    self.intensity = 1.0;
                    self.quad(gl, "view", Some(tex), self.time, dt, self.w, self.h);
                    self.intensity = saved;
                }
            }
            "liquid_obsidian" | "mercury_garden" => {
                if let Some(ref mt) = self.material_target {
                    let (rw, rh) = self.material_size;
                    unsafe {
                        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(mt.fb));
                        gl.viewport(0, 0, rw, rh);
                    }
                    self.quad(gl, "material", None, self.time, dt, rw, rh);
                    unsafe {
                        gl.bind_framebuffer(glow::FRAMEBUFFER, target_fb);
                        gl.viewport(0, 0, ow, oh);
                    }
                    let saved = self.intensity;
                    self.intensity = 1.0;
                    self.quad(gl, "view", Some(mt.tex), self.time, dt, rw, rh);
                    self.intensity = saved;
                }
            }
            "event_horizon" => {
                unsafe {
                    gl.bind_framebuffer(glow::FRAMEBUFFER, target_fb);
                    gl.viewport(0, 0, ow, oh);
                }
                self.quad(gl, "cosmic", None, self.time, dt, ow, oh);
            }
            "midnight_rain" => {
                if let (Some(rain), Some(aa)) = (&mut self.rain, &self.aa_target) {
                    rain.update(dt);
                    let geo = rain.geometry(self.time);
                    unsafe {
                        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(aa.fb));
                        gl.viewport(0, 0, self.w, self.h);
                        gl.clear_color(0.0, 0.0, 0.0, 0.0);
                        gl.clear(glow::COLOR_BUFFER_BIT);
                    }
                    self.draw_geometry(gl, &geo, self.w, self.h);
                    let tex = aa.resolve(gl);
                    unsafe {
                        gl.bind_framebuffer(glow::FRAMEBUFFER, target_fb);
                        gl.viewport(0, 0, ow, oh);
                    }
                    self.quad(gl, "view", Some(tex), self.time, dt, self.w, self.h);
                }
            }
            e if is_generative(e) => {
                if let (Some(gen_ref), Some(aa)) = (&mut self.generative, &self.aa_target) {
                    let geo = gen_ref.geometry(self.time);
                    unsafe {
                        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(aa.fb));
                        gl.viewport(0, 0, self.w, self.h);
                        gl.clear_color(0.0, 0.0, 0.0, 0.0);
                        gl.clear(glow::COLOR_BUFFER_BIT);
                    }
                    self.draw_geometry(gl, &geo, self.w, self.h);
                    let tex = aa.resolve(gl);
                    unsafe {
                        gl.bind_framebuffer(glow::FRAMEBUFFER, target_fb);
                        gl.viewport(0, 0, ow, oh);
                    }
                    self.quad(gl, "view", Some(tex), self.time, dt, self.w, self.h);
                }
            }
            e if is_physical(e) => {
                let pal = f3(self.palette());
                let sec = f3(self.secondary);
                let t = self.time as f32;
                let inten = self.intensity as f32;
                if let (Some(phys), Some(wgpu)) = (&mut self.physical, &self.world_gpu) {
                    let world = phys.world(self.time);
                    let tex = wgpu.render(gl, &world, t, inten, pal, sec);
                    unsafe {
                        gl.bind_framebuffer(glow::FRAMEBUFFER, target_fb);
                        gl.viewport(0, 0, ow, oh);
                    }
                    let saved = self.intensity;
                    self.intensity = 1.0;
                    self.quad(gl, "view", Some(tex), self.time, dt, self.w, self.h);
                    self.intensity = saved;
                }
            }
            _ => {}
        }
    }

    pub fn close(&mut self, gl: &glow::Context) {
        if let Some(ref mut mg) = self.machine {
            mg.close(gl);
        }
        if let Some(ref mut wgpu) = self.world_gpu {
            wgpu.close(gl);
        }
        if let Some(ref mut aa) = self.aa_target {
            aa.close(gl);
        }
        if let Some(ref mt) = self.material_target {
            unsafe {
                gl.delete_texture(mt.tex);
                gl.delete_framebuffer(mt.fb);
            }
        }
        for rt in &self.targets {
            unsafe {
                gl.delete_texture(rt.tex);
                gl.delete_framebuffer(rt.fb);
            }
        }
        self.targets.clear();
        for &pr in self.programs.values() {
            unsafe { gl.delete_program(pr) };
        }
        self.programs.clear();
        unsafe {
            gl.delete_texture(self.bg_tex);
            gl.delete_buffer(self.vbo);
            gl.delete_vertex_array(self.vao);
        }
    }
}

fn init_bg_texture(gl: &glow::Context, w: i32, h: i32) -> Result<glow::Texture> {
    let tex = unsafe { gl.create_texture().map_err(|e| anyhow::anyhow!(e))? };
    unsafe {
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
    }

    let raw = if w > 0 && h > 0 {
        with_wallpaper_manager(|wm| wm.get_rgba_bytes(w as u32, h as u32, true))
    } else {
        None
    };

    unsafe {
        if let Some(ref bytes) = raw
            && bytes.len() == (w as usize) * (h as usize) * 4
        {
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA as i32,
                w,
                h,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(bytes)),
            );
        } else {
            let black = [0_u8, 0, 0, 255];
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA as i32,
                1,
                1,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&black)),
            );
        }
    }
    Ok(tex)
}
