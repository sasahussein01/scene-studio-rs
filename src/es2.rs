//! GLES2 fallback renderer.
//!
//! Everything here is written for the floor: GLSL ES 1.00, no vertex array
//! objects, no float render targets, no depth textures, no post pass. It
//! exists so a driver that refuses a GLES3 context still shows a scene
//! instead of a failure colour. It is deliberately independent of the main
//! renderer so it cannot break the path that works.

use std::rc::Rc;

use glam::{Mat4, Vec3};
use glow::HasContext;

use crate::gfx::Camera;
use crate::shapes;

const SCENE_VS: &str = r#"#version 100
attribute vec3 a_pos;
attribute vec3 a_normal;
uniform mat4 u_mvp;
uniform vec3 u_offset;
varying vec3 v_normal;
varying vec3 v_world;
void main() {
    v_normal = a_normal;
    v_world = a_pos + u_offset;
    gl_Position = u_mvp * vec4(v_world, 1.0);
}
"#;

const SCENE_FS: &str = r#"#version 100
precision mediump float;
varying vec3 v_normal;
varying vec3 v_world;
uniform vec3 u_color;
uniform vec3 u_light_dir;
uniform vec3 u_eye;
uniform float u_grid;
void main() {
    vec3 n = normalize(v_normal);
    float sun = max(dot(n, u_light_dir), 0.0);
    float ambient = 0.34 + 0.22 * n.y;
    vec3 lit = u_color * (ambient + 0.90 * sun);
    if (u_grid > 0.5) {
        vec2 c = abs(fract(v_world.xz * 0.5) - 0.5);
        float line = smoothstep(0.045, 0.0, min(c.x, c.y));
        lit = mix(lit, vec3(0.62, 0.66, 0.72), line * 0.55);
    }
    float fog = clamp(1.0 - length(v_world - u_eye) / 70.0, 0.0, 1.0);
    vec3 bg = vec3(0.055, 0.065, 0.085);
    gl_FragColor = vec4(mix(bg, lit, fog), 1.0);
}
"#;

const UI_VS: &str = r#"#version 100
attribute vec2 a_pos;
attribute vec4 a_color;
uniform vec2 u_res;
varying vec4 v_color;
void main() {
    vec2 ndc = (a_pos / u_res) * 2.0 - 1.0;
    gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
    v_color = a_color;
}
"#;

const UI_FS: &str = r#"#version 100
precision mediump float;
varying vec4 v_color;
void main() {
    gl_FragColor = v_color;
}
"#;

fn compile(gl: &glow::Context, vs: &str, fs: &str, name: &str) -> Option<glow::Program> {
    unsafe {
        let prog = match gl.create_program() {
            Ok(p) => p,
            Err(e) => {
                log::error!("es2 {}: cannot create program: {}", name, e);
                return None;
            }
        };
        let mut shaders = Vec::new();
        let mut ok = true;
        for (kind, src) in [(glow::VERTEX_SHADER, vs), (glow::FRAGMENT_SHADER, fs)] {
            let sh = match gl.create_shader(kind) {
                Ok(s) => s,
                Err(e) => {
                    log::error!("es2 {}: cannot create shader: {}", name, e);
                    ok = false;
                    continue;
                }
            };
            gl.shader_source(sh, src);
            gl.compile_shader(sh);
            if !gl.get_shader_compile_status(sh) {
                log::error!("es2 {} shader: {}", name, gl.get_shader_info_log(sh));
                ok = false;
            }
            gl.attach_shader(prog, sh);
            shaders.push(sh);
        }
        if ok {
            gl.link_program(prog);
            if !gl.get_program_link_status(prog) {
                log::error!("es2 {} link: {}", name, gl.get_program_info_log(prog));
                ok = false;
            }
        }
        for sh in shaders {
            gl.detach_shader(prog, sh);
            gl.delete_shader(sh);
        }
        if !ok {
            gl.delete_program(prog);
            return None;
        }
        Some(prog)
    }
}

/// position + normal, six floats a vertex.
fn cube_geometry() -> (Vec<f32>, Vec<u16>) {
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        ([0.0, 0.0, 1.0], [[-1.0, -1.0, 1.0], [1.0, -1.0, 1.0], [1.0, 1.0, 1.0], [-1.0, 1.0, 1.0]]),
        ([0.0, 0.0, -1.0], [[1.0, -1.0, -1.0], [-1.0, -1.0, -1.0], [-1.0, 1.0, -1.0], [1.0, 1.0, -1.0]]),
        ([1.0, 0.0, 0.0], [[1.0, -1.0, 1.0], [1.0, -1.0, -1.0], [1.0, 1.0, -1.0], [1.0, 1.0, 1.0]]),
        ([-1.0, 0.0, 0.0], [[-1.0, -1.0, -1.0], [-1.0, -1.0, 1.0], [-1.0, 1.0, 1.0], [-1.0, 1.0, -1.0]]),
        ([0.0, 1.0, 0.0], [[-1.0, 1.0, 1.0], [1.0, 1.0, 1.0], [1.0, 1.0, -1.0], [-1.0, 1.0, -1.0]]),
        ([0.0, -1.0, 0.0], [[-1.0, -1.0, -1.0], [1.0, -1.0, -1.0], [1.0, -1.0, 1.0], [-1.0, -1.0, 1.0]]),
    ];
    let mut verts = Vec::new();
    let mut idx: Vec<u16> = Vec::new();
    for (f, (normal, corners)) in faces.iter().enumerate() {
        for c in corners {
            verts.extend_from_slice(&[c[0] * 0.5, c[1] * 0.5, c[2] * 0.5]);
            verts.extend_from_slice(normal);
        }
        let b = (f * 4) as u16;
        idx.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    }
    (verts, idx)
}

fn ground_geometry() -> (Vec<f32>, Vec<u16>) {
    let s = 60.0f32;
    let verts = vec![
        -s, 0.0, -s, 0.0, 1.0, 0.0, s, 0.0, -s, 0.0, 1.0, 0.0, s, 0.0, s, 0.0, 1.0, 0.0, -s, 0.0, s,
        0.0, 1.0, 0.0,
    ];
    (verts, vec![0, 1, 2, 0, 2, 3])
}

pub struct SimpleRenderer {
    gl: Rc<glow::Context>,
    scene_prog: glow::Program,
    ui_prog: glow::Program,
    meshes: Vec<(glow::Buffer, glow::Buffer, i32)>,
    ground: (glow::Buffer, glow::Buffer, i32),
    ui_vbo: glow::Buffer,
    pub width: i32,
    pub height: i32,
}

impl SimpleRenderer {
    pub fn new(gl: Rc<glow::Context>, width: i32, height: i32) -> Option<SimpleRenderer> {
        let scene_prog = compile(&gl, SCENE_VS, SCENE_FS, "scene")?;
        let ui_prog = compile(&gl, UI_VS, UI_FS, "ui")?;
        let (gv, gi) = ground_geometry();
        unsafe {
            let upload = |verts: &[f32], idx: &[u16]| -> Option<(glow::Buffer, glow::Buffer, i32)> {
                let vbo = gl.create_buffer().ok()?;
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
                gl.buffer_data_u8_slice(
                    glow::ARRAY_BUFFER,
                    bytemuck::cast_slice(verts),
                    glow::STATIC_DRAW,
                );
                let ibo = gl.create_buffer().ok()?;
                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ibo));
                gl.buffer_data_u8_slice(
                    glow::ELEMENT_ARRAY_BUFFER,
                    bytemuck::cast_slice(idx),
                    glow::STATIC_DRAW,
                );
                Some((vbo, ibo, idx.len() as i32))
            };
            let ground = upload(&gv, &gi)?;
            let mut meshes = Vec::new();
            for i in 0..shapes::SHAPE_COUNT {
                let (v, idx) = shapes::geometry(i as u8);
                meshes.push(upload(&v, &idx)?);
            }
            let ui_vbo = gl.create_buffer().ok()?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(ui_vbo));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &[0u8; 4], glow::DYNAMIC_DRAW);
            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LESS);
            gl.disable(glow::CULL_FACE);
            gl.clear_color(0.055, 0.065, 0.085, 1.0);
            log::info!("GLES2 renderer ready {}x{}", width, height);
            Some(SimpleRenderer {
                gl,
                scene_prog,
                ui_prog,
                meshes,
                ground,
                ui_vbo,
                width: width.max(1),
                height: height.max(1),
            })
        }
    }

    pub fn resize(&mut self, width: i32, height: i32) {
        self.width = width.max(1);
        self.height = height.max(1);
    }

    fn draw_mesh(&self, mesh: &(glow::Buffer, glow::Buffer, i32)) {
        let gl = &self.gl;
        unsafe {
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(mesh.0));
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(mesh.1));
            let stride = 6 * 4;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, stride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 3, glow::FLOAT, false, stride, 3 * 4);
            gl.draw_elements(glow::TRIANGLES, mesh.2, glow::UNSIGNED_SHORT, 0);
        }
    }

    pub fn draw(
        &mut self,
        camera: &Camera,
        cubes: &[crate::gfx::Prim],
        _selected: Option<usize>,
        _exposure: f32,
        w: i32,
        h: i32,
        _sun_dir: Vec3,
        _warm: f32,
    ) {
        self.width = w.max(1);
        self.height = h.max(1);
        let aspect = self.width as f32 / self.height as f32;
        let view_proj = camera.view_proj(aspect);
        let light = Vec3::new(0.35, 0.9, 0.25).normalize();
        let eye = camera.eye();
        let gl = &self.gl;
        unsafe {
            gl.viewport(0, 0, self.width, self.height);
            gl.clear_color(0.055, 0.065, 0.085, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
            gl.enable(glow::DEPTH_TEST);
            gl.disable(glow::BLEND);
            gl.use_program(Some(self.scene_prog));
            gl.uniform_3_f32(gl.get_uniform_location(self.scene_prog, "u_light_dir").as_ref(),
                light.x, light.y, light.z);
            gl.uniform_3_f32(gl.get_uniform_location(self.scene_prog, "u_eye").as_ref(),
                eye.x, eye.y, eye.z);
            // ground
            let mvp = view_proj * Mat4::IDENTITY;
            gl.uniform_matrix_4_f32_slice(
                gl.get_uniform_location(self.scene_prog, "u_mvp").as_ref(),
                false,
                &mvp.to_cols_array(),
            );
            gl.uniform_3_f32(gl.get_uniform_location(self.scene_prog, "u_offset").as_ref(),
                0.0, 0.0, 0.0);
            gl.uniform_3_f32(gl.get_uniform_location(self.scene_prog, "u_color").as_ref(),
                0.13, 0.14, 0.16);
            gl.uniform_1_f32(gl.get_uniform_location(self.scene_prog, "u_grid").as_ref(), 1.0);
            self.draw_mesh(&self.ground);
            gl.uniform_1_f32(gl.get_uniform_location(self.scene_prog, "u_grid").as_ref(), 0.0);
            for (pos, color, packed, yaw, scale) in cubes {
                let mvp = view_proj * crate::gfx::prim_model(*pos, *yaw, *scale);
                gl.uniform_matrix_4_f32_slice(
                    gl.get_uniform_location(self.scene_prog, "u_mvp").as_ref(),
                    false,
                    &mvp.to_cols_array(),
                );
                gl.uniform_3_f32(
                    gl.get_uniform_location(self.scene_prog, "u_offset").as_ref(),
                    pos.x,
                    pos.y,
                    pos.z,
                );
                gl.uniform_3_f32(
                    gl.get_uniform_location(self.scene_prog, "u_color").as_ref(),
                    color.x,
                    color.y,
                    color.z,
                );
                let m = &self.meshes
                    [(shapes::shape_of(*packed) as usize).min(self.meshes.len() - 1)];
                self.draw_mesh(m);
            }
        }
    }

    /// Same nine-float vertex layout as the main renderer, so the button and
    /// text building code is shared. The shape and local coordinates are
    /// ignored here: flat rectangles only.
    pub fn draw_ui(&mut self, verts: &[f32], _progress: f32) {
        if verts.len() < 9 {
            return;
        }
        let gl = &self.gl;
        unsafe {
            gl.disable(glow::DEPTH_TEST);
            gl.enable(glow::BLEND);
            gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
            gl.use_program(Some(self.ui_prog));
            gl.uniform_2_f32(
                gl.get_uniform_location(self.ui_prog, "u_res").as_ref(),
                self.width as f32,
                self.height as f32,
            );
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.ui_vbo));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck::cast_slice(verts),
                glow::DYNAMIC_DRAW,
            );
            let stride = 9 * 4;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, stride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 4, glow::FLOAT, false, stride, 2 * 4);
            gl.disable_vertex_attrib_array(2);
            gl.disable_vertex_attrib_array(3);
            gl.draw_arrays(glow::TRIANGLES, 0, (verts.len() / 9) as i32);
            gl.disable(glow::BLEND);
            gl.enable(glow::DEPTH_TEST);
        }
    }
}
