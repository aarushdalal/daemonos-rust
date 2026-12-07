use crate::satisfying::gl::{compile_program, set_uniform_1f, set_uniform_2f, set_uniform_3f, AaTarget};
use crate::satisfying::machine3d::Mesh;
use crate::satisfying::shaders::{WORLD_FRAG, WORLD_VERT};
use anyhow::Result;
use glow::HasContext;

pub type Mat3 = [[f64; 3]; 3];

pub fn rotation_x(angle: f64) -> Mat3 {
    let (c, s) = (angle.cos(), angle.sin());
    [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]]
}

pub fn rotation_y(angle: f64) -> Mat3 {
    let (c, s) = (angle.cos(), angle.sin());
    [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]]
}

pub fn rotation_z(angle: f64) -> Mat3 {
    let (c, s) = (angle.cos(), angle.sin());
    [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]]
}

pub fn mat_mul(a: Mat3, b: Mat3) -> Mat3 {
    let mut r = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            r[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
        }
    }
    r
}

pub fn mat_vec(m: Mat3, v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

pub struct World {
    pub data: Vec<f32>, // interleaved pos3, normal3, color3 (9 f32 per vertex)
}

impl World {
    pub fn new() -> Self {
        Self { data: Vec::new() }
    }

    pub fn add(&mut self, mesh: &Mesh, pos: [f64; 3], rot: Option<Mat3>, color_override: Option<[f64; 3]>) {
        self.data.reserve(mesh.faces.len() * 27);
        for (idx, tri) in mesh.faces.iter().enumerate() {
            let mut verts = *tri;
            if let Some(m) = rot {
                for v in &mut verts {
                    *v = mat_vec(m, *v);
                }
            }
            for v in &mut verts {
                v[0] += pos[0];
                v[1] += pos[1];
                v[2] += pos[2];
            }
            let e1 = [verts[1][0] - verts[0][0], verts[1][1] - verts[0][1], verts[1][2] - verts[0][2]];
            let e2 = [verts[2][0] - verts[0][0], verts[2][1] - verts[0][1], verts[2][2] - verts[0][2]];
            let nx = e1[1] * e2[2] - e1[2] * e2[1];
            let ny = e1[2] * e2[0] - e1[0] * e2[2];
            let nz = e1[0] * e2[1] - e1[1] * e2[0];
            let nl = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-9);
            let n = [(nx / nl) as f32, (ny / nl) as f32, (nz / nl) as f32];
            let c = color_override.unwrap_or(mesh.colors[idx]);
            let cf = [c[0] as f32, c[1] as f32, c[2] as f32];
            for v in verts {
                self.data.extend_from_slice(&[v[0] as f32, v[1] as f32, v[2] as f32]);
                self.data.extend_from_slice(&n);
                self.data.extend_from_slice(&cf);
            }
        }
    }

    pub fn add_transformed_faces(&mut self, mesh: &Mesh, scale_per_inst: &[([f64; 3], [f64; 3], [f64; 3])], col: [f64; 3]) {
        self.data.reserve(mesh.faces.len() * scale_per_inst.len() * 27);
        let cf = [col[0] as f32, col[1] as f32, col[2] as f32];
        for &(sc, off, _) in scale_per_inst {
            for tri in &mesh.faces {
                let mut verts = *tri;
                for v in &mut verts {
                    v[0] = v[0] * sc[0] + off[0];
                    v[1] = v[1] * sc[1] + off[1];
                    v[2] = v[2] * sc[2] + off[2];
                }
                let e1 = [verts[1][0] - verts[0][0], verts[1][1] - verts[0][1], verts[1][2] - verts[0][2]];
                let e2 = [verts[2][0] - verts[0][0], verts[2][1] - verts[0][1], verts[2][2] - verts[0][2]];
                let nx = e1[1] * e2[2] - e1[2] * e2[1];
                let ny = e1[2] * e2[0] - e1[0] * e2[2];
                let nz = e1[0] * e2[1] - e1[1] * e2[0];
                let nl = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-9);
                let n = [(nx / nl) as f32, (ny / nl) as f32, (nz / nl) as f32];
                for v in verts {
                    self.data.extend_from_slice(&[v[0] as f32, v[1] as f32, v[2] as f32]);
                    self.data.extend_from_slice(&n);
                    self.data.extend_from_slice(&cf);
                }
            }
        }
    }

    pub fn vertex_count(&self) -> i32 {
        (self.data.len() / 9) as i32
    }
}

pub struct WorldGpu {
    pub w: i32,
    pub h: i32,
    program: glow::Program,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    aa: AaTarget,
}

impl WorldGpu {
    pub fn new(gl: &glow::Context, w: i32, h: i32) -> Result<Self> {
        let program = compile_program(gl, WORLD_VERT, WORLD_FRAG)?;
        let vao = unsafe { gl.create_vertex_array().map_err(|e| anyhow::anyhow!(e))? };
        let vbo = unsafe { gl.create_buffer().map_err(|e| anyhow::anyhow!(e))? };
        let aa = AaTarget::new(gl, w, h, 4, true)?;
        Ok(Self {
            w,
            h,
            program,
            vao,
            vbo,
            aa,
        })
    }

    pub fn render(
        &self,
        gl: &glow::Context,
        world: &World,
        time: f32,
        intensity: f32,
        accent: [f32; 3],
        secondary: [f32; 3],
    ) -> glow::Texture {
        let count = world.vertex_count();
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.aa.fb));
            gl.viewport(0, 0, self.w, self.h);
            gl.enable(glow::DEPTH_TEST);
            gl.clear_color(0.0, 0.0, 0.0, 0.0);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck::cast_slice(&world.data),
                glow::STREAM_DRAW,
            );
            for i in 0..3 {
                gl.enable_vertex_attrib_array(i);
                gl.vertex_attrib_pointer_f32(i, 3, glow::FLOAT, false, 36, (i * 12) as i32);
            }
            set_uniform_1f(gl, self.program, "time", time);
            set_uniform_2f(gl, self.program, "resolution", self.w as f32, self.h as f32);
            set_uniform_1f(gl, self.program, "intensity", intensity);
            set_uniform_3f(gl, self.program, "accent", accent);
            set_uniform_3f(gl, self.program, "secondary", secondary);
            gl.draw_arrays(glow::TRIANGLES, 0, count);
            gl.disable(glow::DEPTH_TEST);
        }
        self.aa.resolve(gl)
    }

    pub fn close(&mut self, gl: &glow::Context) {
        unsafe {
            gl.delete_program(self.program);
            gl.delete_buffer(self.vbo);
            gl.delete_vertex_array(self.vao);
        }
        self.aa.close(gl);
    }
}
