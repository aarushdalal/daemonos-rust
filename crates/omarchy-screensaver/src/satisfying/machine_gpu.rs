use crate::satisfying::gl::{
    compile_program, set_uniform_1f, set_uniform_1i, set_uniform_2f, set_uniform_3f, AaTarget,
};
use crate::satisfying::machine3d::PrecisionMachine;
use crate::satisfying::shaders::{MACHINE_FRAG, MACHINE_VERT};
use anyhow::Result;
use glow::HasContext;

pub struct MachineGpu {
    pub w: i32,
    pub h: i32,
    program: glow::Program,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    texture: glow::Texture,
    aa: AaTarget,
    seed: u64,
    cycle: i64,
    count: i32,
}

impl MachineGpu {
    pub fn new(gl: &glow::Context, w: i32, h: i32, seed: u64) -> Result<Self> {
        let program = compile_program(gl, MACHINE_VERT, MACHINE_FRAG)?;
        let vao = unsafe { gl.create_vertex_array().map_err(|e| anyhow::anyhow!(e))? };
        let vbo = unsafe { gl.create_buffer().map_err(|e| anyhow::anyhow!(e))? };
        let texture = unsafe { gl.create_texture().map_err(|e| anyhow::anyhow!(e))? };
        let aa = AaTarget::new(gl, w, h, 4, true)?;
        let mut mg = Self {
            w,
            h,
            program,
            vao,
            vbo,
            texture,
            aa,
            seed,
            cycle: 0,
            count: 0,
        };
        mg.build(gl, seed);
        Ok(mg)
    }

    pub fn set_seed(&mut self, gl: &glow::Context, seed: u64) {
        self.seed = seed;
        self.build(gl, seed);
    }

    fn build(&mut self, gl: &glow::Context, seed: u64) {
        let pm = PrecisionMachine::new(seed);
        let mut data: Vec<f32> = Vec::new();
        let mut params: Vec<f32> = Vec::with_capacity(pm.parts.len() * 12);
        for (i, part) in pm.parts.iter().enumerate() {
            let p_idx = i as f32;
            for (fi, tri) in part.mesh.faces.iter().enumerate() {
                let e1 = [tri[1][0] - tri[0][0], tri[1][1] - tri[0][1], tri[1][2] - tri[0][2]];
                let e2 = [tri[2][0] - tri[0][0], tri[2][1] - tri[0][1], tri[2][2] - tri[0][2]];
                let nx = e1[1] * e2[2] - e1[2] * e2[1];
                let ny = e1[2] * e2[0] - e1[0] * e2[2];
                let nz = e1[0] * e2[1] - e1[1] * e2[0];
                let nl = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-9);
                let n = [(nx / nl) as f32, (ny / nl) as f32, (nz / nl) as f32];
                let c = part.mesh.colors[fi];
                let cf = [c[0] as f32, c[1] as f32, c[2] as f32];
                for v in *tri {
                    data.extend_from_slice(&[v[0] as f32, v[1] as f32, v[2] as f32]);
                    data.extend_from_slice(&n);
                    data.extend_from_slice(&cf);
                    data.push(p_idx);
                }
            }
            params.extend_from_slice(&[
                part.pos[0] as f32,
                part.pos[1] as f32,
                part.pos[2] as f32,
                part.stage as f32,
                part.offset[0] as f32,
                part.offset[1] as f32,
                part.offset[2] as f32,
                part.axis as f32,
                if part.rotate { 1.0 } else { 0.0 },
                0.0,
                0.0,
                0.0,
            ]);
        }
        self.count = (data.len() / 10) as i32;
        unsafe {
            gl.bind_vertex_array(Some(self.vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck::cast_slice(&data),
                glow::STATIC_DRAW,
            );
            for (idx, sz, off) in [(0, 3, 0), (1, 3, 12), (2, 3, 24), (3, 1, 36)] {
                gl.enable_vertex_attrib_array(idx);
                gl.vertex_attrib_pointer_f32(idx, sz, glow::FLOAT, false, 40, off);
            }
            gl.bind_texture(glow::TEXTURE_2D, Some(self.texture));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA32F as i32,
                3,
                pm.parts.len() as i32,
                0,
                glow::RGBA,
                glow::FLOAT,
                glow::PixelUnpackData::Slice(Some(bytemuck::cast_slice(&params))),
            );
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
        }
    }

    pub fn render(
        &mut self,
        gl: &glow::Context,
        time: f32,
        intensity: f32,
        accent: [f32; 3],
        finish: f32,
        camera_angle: f32,
    ) -> glow::Texture {
        let cyc = (time / 190.0) as i64;
        if cyc != self.cycle {
            self.cycle = cyc;
            self.build(gl, self.seed + cyc as u64);
        }
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.aa.fb));
            gl.viewport(0, 0, self.w, self.h);
            gl.enable(glow::DEPTH_TEST);
            gl.clear_color(0.0, 0.0, 0.0, 0.0);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.vao));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.texture));
            set_uniform_1i(gl, self.program, "parts", 0);
            set_uniform_1f(gl, self.program, "time", time);
            set_uniform_2f(gl, self.program, "resolution", self.w as f32, self.h as f32);
            set_uniform_1f(gl, self.program, "intensity", intensity);
            set_uniform_3f(gl, self.program, "accent", accent);
            set_uniform_1f(gl, self.program, "finish", finish);
            set_uniform_1f(gl, self.program, "camera_angle", camera_angle);
            gl.draw_arrays(glow::TRIANGLES, 0, self.count);
            gl.disable(glow::DEPTH_TEST);
        }
        self.aa.resolve(gl)
    }

    pub fn close(&mut self, gl: &glow::Context) {
        unsafe {
            gl.delete_program(self.program);
            gl.delete_buffer(self.vbo);
            gl.delete_vertex_array(self.vao);
            gl.delete_texture(self.texture);
        }
        self.aa.close(gl);
    }
}
