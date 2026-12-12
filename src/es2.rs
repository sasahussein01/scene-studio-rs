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

/// How many times the fallback renderer's draw has been entered.
static SIMPLE_DRAWS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// How many times the fallback UI pass was asked for less than a triangle.
static SIMPLE_UI_EMPTY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

const SCENE_VS: &str = r#"#version 100
attribute vec3 a_pos;
attribute vec3 a_normal;
attribute vec3 a_col;
uniform mat4 u_viewproj;
uniform mat4 u_model;
varying vec3 v_normal;
varying vec3 v_world;
varying vec3 v_col;
void main() {
    vec4 w = u_model * vec4(a_pos, 1.0);
    v_world = w.xyz;
    // The normal turns with the object: without this a turned cube is lit as
    // if it were still square to the sun.
    v_normal = mat3(u_model[0].xyz, u_model[1].xyz, u_model[2].xyz) * a_normal;
    v_col = a_col;
    gl_Position = u_viewproj * w;
}
"#;

const SCENE_FS: &str = r#"#version 100
precision mediump float;
varying vec3 v_normal;
varying vec3 v_world;
varying vec3 v_col;
uniform vec3 u_color;
uniform vec3 u_light_dir;
uniform vec3 u_eye;
uniform vec3 u_key;
uniform float u_grid;
uniform float u_metal;
uniform float u_sel;
void main() {
    vec3 n = normalize(v_normal);
    vec3 v = normalize(u_eye - v_world);
    // Per-part tint: the object colour times the colour this part was built
    // with, so one mesh can carry a pale shade and a dark stem.
    vec3 u_color_tinted = u_color * v_col;
    float sun = max(dot(n, u_light_dir), 0.0);
    float ambient = 0.30 + 0.20 * n.y;
    vec3 lit = u_color_tinted * (ambient + 0.95 * sun) * u_key;
    // Fill from the opposite side, so the face turned away from the sun is
    // still readable instead of black.
    vec3 fl = normalize(vec3(-0.62, 0.28, -0.72));
    lit += u_color_tinted * vec3(0.42, 0.56, 0.88) * 0.22 * max(dot(n, fl), 0.0);
    // A metal preset needs a highlight or every preset reads as the same
    // flat colour on this path.
    vec3 h = normalize(u_light_dir + v);
    lit += mix(vec3(0.0), vec3(0.90, 0.92, 1.0), u_metal)
         * pow(max(dot(n, h), 0.0), 28.0) * 0.55;
    // Rim, so a shape separates from the background.
    lit += vec3(0.30, 0.40, 0.62) * pow(1.0 - max(dot(n, v), 0.0), 4.0) * 0.45;
    // The selected primitive warms and gains an edge, so a tap has a visible
    // answer here too.
    if (u_sel > 0.5) {
        lit = mix(lit, vec3(1.0, 0.72, 0.28), 0.10);
        lit += vec3(1.0, 0.80, 0.40) * pow(1.0 - max(dot(n, v), 0.0), 2.0) * 0.80;
    }
    if (u_grid > 0.5) {
        // Lines fade out with distance. Without this the far floor turns into
        // a moire band at the horizon, which is the one thing that makes the
        // grid read as noise instead of a surface. The GLES3 path already does
        // this; the fallback now matches it.
        float gdist = length(v_world.xz - u_eye.xz);
        float gfade = 1.0 - smoothstep(12.0, 62.0, gdist);
        vec2 c = abs(fract(v_world.xz * 0.5) - 0.5);
        float line = smoothstep(0.045, 0.0, min(c.x, c.y));
        lit = mix(lit, vec3(0.62, 0.66, 0.72), line * 0.55 * gfade);
    }
    float fog = clamp(1.0 - length(v_world - u_eye) / 70.0, 0.0, 1.0);
    vec3 bg = vec3(0.055, 0.065, 0.085);
    gl_FragColor = vec4(mix(bg, lit, fog), 1.0);
}
"#;

const UI_VS: &str = r#"#version 100
attribute vec2 a_pos;
attribute vec4 a_color;
attribute vec2 a_local;
attribute float a_shape;
attribute vec2 a_uv;
uniform vec2 u_res;
varying vec4 v_color;
varying vec2 v_local;
varying float v_shape;
varying vec2 v_uv;
void main() {
    vec2 ndc = (a_pos / u_res) * 2.0 - 1.0;
    gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
    v_color = a_color;
    v_local = a_local;
    v_shape = a_shape;
    v_uv = a_uv;
}
"#;

// The chrome, the same shapes and the same glyph page as the full renderer's
// UI shader. A key drawn as a plain square with no glyph page is not a key: it
// is a coloured rectangle where a word should be, so this port keeps the shape
// maths and samples the page for the letters.
const UI_FS: &str = r#"#version 100
precision mediump float;
varying vec4 v_color;
varying vec2 v_local;
varying float v_shape;
varying vec2 v_uv;
uniform sampler2D u_atlas;
uniform float u_progress;
float sd_box(vec2 p, vec2 b, float r) {
    vec2 q = abs(p) - b + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}
void main() {
    vec2 p = v_local;
    float d;
    if (v_shape < 0.0) {
        gl_FragColor = vec4(v_color.rgb, v_color.a * texture2D(u_atlas, v_uv).r);
        return;
    }
    int shape = int(v_shape + 0.5);
    if (shape == 1) {
        d = length(p) - 0.86;
    } else if (shape == 2) {
        d = min(sd_box(p, vec2(0.78, 0.24), 0.06), sd_box(p, vec2(0.24, 0.78), 0.06));
    } else if (shape == 3) {
        d = max(abs(p.x) * 0.866 + p.y * 0.5, -p.y - 0.10) - 0.62;
    } else if (shape == 4) {
        float ang = atan(p.x, p.y);
        float a = ang < 0.0 ? ang + 6.2831853 : ang;
        float ring = abs(length(p) - 0.74) - 0.11;
        float on = a < u_progress * 6.2831853 ? 1.0 : 0.0;
        d = mix(1.0, ring, on);
    } else if (shape == 7) {
        d = sd_box(p, vec2(1.0), 0.10);
    } else if (shape == 6) {
        d = sd_box(p, vec2(0.88), 0.06);
    } else if (shape == 5) {
        d = max(length(p) - 0.86, -(length(p) - 0.44));
    } else {
        d = sd_box(p, vec2(0.88), 0.34);
    }
    // A fixed soft edge: the full path uses fwidth, which GLSL ES 1.00 only
    // has behind an extension. A texel-wide edge is enough at these sizes.
    float aa = 0.02;
    float alpha = 1.0 - smoothstep(-aa, aa, d);
    gl_FragColor = vec4(v_color.rgb, v_color.a * alpha);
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
            gl.bind_attrib_location(prog, 0, "a_pos");
            if name == "scene" {
                gl.bind_attrib_location(prog, 1, "a_normal");
                gl.bind_attrib_location(prog, 2, "a_col");
            } else {
                gl.bind_attrib_location(prog, 1, "a_color");
            }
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

fn upload(
    gl: &glow::Context,
    verts: &[f32],
    idx: &[u16],
) -> Option<(glow::Buffer, glow::Buffer, i32)> {
    unsafe {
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
    }
}

pub struct SimpleRenderer {
    gl: Rc<glow::Context>,
    scene_prog: glow::Program,
    ui_prog: glow::Program,
    meshes: Vec<(glow::Buffer, glow::Buffer, i32)>,
    /// The built-in objects, by slot.
    library: Vec<(glow::Buffer, glow::Buffer, i32)>,
    /// Models read from files, by slot.
    imported: Vec<Option<(glow::Buffer, glow::Buffer, i32)>>,
    ground: (glow::Buffer, glow::Buffer, i32),
    ui_vbo: glow::Buffer,
    /// The chrome's typeface page: one byte a texel of coverage.
    ui_atlas: glow::Texture,
    pub width: i32,
    pub height: i32,
    /// Bottom-left corner of the rectangle the scene pass must occupy, in
    /// GL window coordinates. The simple path draws straight into the window,
    /// so this is its viewport origin; ignoring it put the scene in the
    /// window's corner instead of the preview box.
    dst_origin: (i32, i32),
}

static UI_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

impl SimpleRenderer {
    pub fn new(gl: Rc<glow::Context>, width: i32, height: i32) -> Option<SimpleRenderer> {
        let scene_prog = compile(&gl, SCENE_VS, SCENE_FS, "scene")?;
        let ui_prog = compile(&gl, UI_VS, UI_FS, "ui")?;
        let (gv, gi) = ground_geometry();
        let gv = shapes::widen(&gv);
        unsafe {
            let ground = upload(&gl, &gv, &gi)?;
            let mut meshes = Vec::new();
            for i in 0..shapes::SHAPE_COUNT {
                let (v, idx) = shapes::geometry(i as u8);
                meshes.push(upload(&gl, &v, &idx)?);
            }
            let mut library = Vec::new();
            for i in 0..shapes::LIBRARY_COUNT {
                let (v, idx) = shapes::library_geometry(i);
                library.push(upload(&gl, &v, &idx)?);
            }
            let ui_vbo = gl.create_buffer().ok()?;
            let ui_atlas = {
                let t = gl.create_texture().ok()?;
                gl.bind_texture(glow::TEXTURE_2D, Some(t));
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
                gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
                // LUMINANCE, not R8: single channel is not a sized format
                // GLES2 has to accept, and .r reads the same value.
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::LUMINANCE as i32,
                    crate::ui_font::WIDTH as i32,
                    crate::ui_font::HEIGHT as i32,
                    0,
                    glow::LUMINANCE,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(crate::ui_font::PAGE)),
                );
                gl.bind_texture(glow::TEXTURE_2D, None);
                t
            };
            let dst_origin = (0, 0);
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
                library,
                imported: Vec::new(),
                ground,
                ui_vbo,
                ui_atlas,
                width: width.max(1),
                height: height.max(1),
                dst_origin,
            })
        }
    }

    /// Upload a model read from a file into a slot.
    pub fn set_imported(&mut self, slot: usize, verts: &[f32], idx: &[u16]) {
        if let Some(m) = upload(&self.gl, &shapes::widen(verts), idx) {
            while self.imported.len() <= slot {
                self.imported.push(None);
            }
            self.imported[slot] = Some(m);
        }
    }

    /// The simple path has no image units, so each part of an imported file is
    /// drawn with its vertex colour, which is what this path always did.
    pub fn set_imported_parts(&mut self, slot: usize, parts: Vec<crate::gfx::PartInput>) {
        if let Some(first) = parts.first() {
            let mut nine = Vec::with_capacity(first.verts.len() / 14 * 9);
            for v in first.verts.chunks(14) {
                nine.extend_from_slice(&v[0..9]);
            }
            self.set_imported(slot, &nine, &first.idx);
        }
    }

    /// The mesh a primitive draws: a built-in shape, or the model in its slot.
    fn mesh_for(&self, packed: u8) -> Option<&(glow::Buffer, glow::Buffer, i32)> {
        let shape = shapes::shape_of(packed);
        if shape == shapes::SHAPE_IMPORTED {
            self.imported.get(shapes::slot_of(packed))?.as_ref()
        } else if shape == shapes::SHAPE_LIBRARY {
            self.library.get(shapes::slot_of(packed))
        } else {
            self.meshes.get(shape as usize)
        }
    }

    /// Where the scene pass must draw: the preview box in window coordinates,
    /// already converted to GL's bottom-left origin by the caller.
    pub fn set_origin(&mut self, x: i32, y: i32, _sw: i32, _sh: i32) {
        self.dst_origin = (x, y);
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
            let stride = 9 * 4;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, stride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 3, glow::FLOAT, false, stride, 3 * 4);
            gl.enable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(2, 3, glow::FLOAT, false, stride, 6 * 4);
            crate::gfx::note_draw();
            gl.draw_elements(glow::TRIANGLES, mesh.2, glow::UNSIGNED_SHORT, 0);
        }
    }

    /// The simple path has nothing fragile to switch off, so this is a no-op
    /// kept so both renderers answer the same call.
    pub fn set_safe(&mut self, _on: bool) {}

    pub fn draw(
        &mut self,
        camera: &Camera,
        cubes: &[crate::gfx::Prim],
        selected: Option<usize>,
        _exposure: f32,
        w: i32,
        h: i32,
        sun_dir: Vec3,
        warm: f32,
        // The fallback renderer draws the sun alone: it exists for devices
        // where the full path will not compile, and a second light there would
        // be a second thing that could fail on exactly those devices.
        _lights: &[scene_format::Light],
    ) {
        let entered = SIMPLE_DRAWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if entered < 3 {
            crate::early::mark(&format!(
                "simple renderer draw #{}: objects {}, size {}x{}, camera eye {:?}, determinant {:.6}",
                entered + 1,
                cubes.len(),
                w,
                h,
                camera.eye().to_array(),
                camera.view_proj(1.0).determinant(),
            ));
        }
        // The size the app passes in is the rectangle this frame draws into,
        // which for the editor is the preview box, not the window. It is used
        // here and nowhere else: this used to be written into self.width and
        // self.height, and since the app reads those back as the window size to
        // compute the next frame's box, the box shrank by a fixed margin every
        // frame (520x925, 412x732, 304x540) until there was nothing left to
        // draw in. self.width and self.height belong to resize().
        let vw = w.max(1);
        let vh = h.max(1);
        let aspect = vw as f32 / vh as f32;
        let view_proj = camera.view_proj(aspect);
        // The same key colour the full path mixes, so the warmth slider moves
        // this screen too instead of being dead here.
        let cool = Vec3::new(0.80, 0.88, 1.10);
        let amber = Vec3::new(1.18, 1.02, 0.80);
        let key = cool.lerp(amber, warm.clamp(0.0, 1.0)) * 1.20;
        let light = sun_dir.normalize_or_zero();
        let light = if light.length_squared() < 0.5 {
            Vec3::new(0.35, 0.9, 0.25).normalize()
        } else {
            light
        };
        let eye = camera.eye();
        let gl = &self.gl;
        unsafe {
            // The window, explicitly. The full renderer binds its own render
            // target and the fallback is built after it has failed, so without
            // this every draw here lands in a framebuffer nobody composites and
            // the screen keeps showing only the clear.
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            // The preview box, not the window corner. glViewport takes a
            // bottom-left origin; the caller already converted it.
            let (ox, oy) = self.dst_origin;
            gl.viewport(ox, oy, vw, vh);
            gl.clear_color(0.055, 0.065, 0.085, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
            gl.enable(glow::DEPTH_TEST);
            gl.disable(glow::BLEND);
            gl.use_program(Some(self.scene_prog));
            gl.uniform_3_f32(gl.get_uniform_location(self.scene_prog, "u_light_dir").as_ref(),
                light.x, light.y, light.z);
            gl.uniform_3_f32(gl.get_uniform_location(self.scene_prog, "u_eye").as_ref(),
                eye.x, eye.y, eye.z);
            gl.uniform_3_f32(gl.get_uniform_location(self.scene_prog, "u_key").as_ref(),
                key.x, key.y, key.z);
            gl.uniform_1_f32(gl.get_uniform_location(self.scene_prog, "u_sel").as_ref(), 0.0);
            gl.uniform_1_f32(gl.get_uniform_location(self.scene_prog, "u_metal").as_ref(), 0.0);
            gl.uniform_matrix_4_f32_slice(
                gl.get_uniform_location(self.scene_prog, "u_viewproj").as_ref(),
                false,
                &view_proj.to_cols_array(),
            );
            // ground
            gl.uniform_matrix_4_f32_slice(
                gl.get_uniform_location(self.scene_prog, "u_model").as_ref(),
                false,
                &Mat4::IDENTITY.to_cols_array(),
            );
            gl.uniform_3_f32(gl.get_uniform_location(self.scene_prog, "u_color").as_ref(),
                0.13, 0.14, 0.16);
            gl.uniform_1_f32(gl.get_uniform_location(self.scene_prog, "u_grid").as_ref(), 1.0);
            self.draw_mesh(&self.ground);
            gl.uniform_1_f32(gl.get_uniform_location(self.scene_prog, "u_grid").as_ref(), 0.0);
            for (i, _prim) in cubes.iter().enumerate() {
                let (pos, color, packed, yaw, scale) = (&_prim.pos, &_prim.color, &_prim.packed, &_prim.yaw, &_prim.scale);
                let model = crate::gfx::prim_model(*pos, *yaw, *scale);
                gl.uniform_matrix_4_f32_slice(
                    gl.get_uniform_location(self.scene_prog, "u_model").as_ref(),
                    false,
                    &model.to_cols_array(),
                );
                gl.uniform_3_f32(
                    gl.get_uniform_location(self.scene_prog, "u_color").as_ref(),
                    color.x,
                    color.y,
                    color.z,
                );
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.scene_prog, "u_metal").as_ref(),
                    shapes::material(shapes::material_of(*packed)).1,
                );
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.scene_prog, "u_sel").as_ref(),
                    if selected == Some(i) { 1.0 } else { 0.0 },
                );
                let Some(m) = self.mesh_for(*packed) else {
                    continue;
                };
                self.draw_mesh(m);
            }
        }
    }

    /// Same nine-float vertex layout as the main renderer, so the button and
    /// text building code is shared. The shape and local coordinates are
    /// ignored here: flat rectangles only.
    pub fn draw_ui(&mut self, verts: &[f32], progress: f32) {
        if verts.len() < 11 {
            let n = SIMPLE_UI_EMPTY.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if n < 3 {
                crate::early::mark(&format!(
                    "simple draw_ui returned early: {} floats is not a triangle",
                    verts.len()
                ));
            }
            return;
        }
        let gl = &self.gl;
        {
            let n = UI_CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if n < 3 {
                crate::early::mark(&format!(
                    "ui draw {}: window {}x{}, {} floats, {} triangles, first {:?}",
                    n,
                    self.width,
                    self.height,
                    verts.len(),
                    verts.len() / 33,
                    &verts[0..11.min(verts.len())]
                ));
            }
        }
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.viewport(0, 0, self.width, self.height);
            gl.disable(glow::DEPTH_TEST);
            gl.enable(glow::BLEND);
            gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
            gl.use_program(Some(self.ui_prog));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.ui_atlas));
            gl.uniform_1_i32(gl.get_uniform_location(self.ui_prog, "u_atlas").as_ref(), 0);
            gl.uniform_2_f32(
                gl.get_uniform_location(self.ui_prog, "u_res").as_ref(),
                self.width as f32,
                self.height as f32,
            );
            gl.uniform_1_f32(
                gl.get_uniform_location(self.ui_prog, "u_progress").as_ref(),
                progress,
            );
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.ui_vbo));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck::cast_slice(verts),
                glow::DYNAMIC_DRAW,
            );
            // Eleven floats a vertex: position, colour, the shape's own local
            // coordinates, which shape, and where it sits on the page. Reading
            // this as nine, as it used to, took the positions from the middle
            // of the previous vertex and drew the whole chrome as noise.
            let stride = 11 * 4;
            let attrib = |name: &str| {
                gl.get_attrib_location(self.ui_prog, name).unwrap_or_else(|| {
                    crate::early::mark(&format!("ui shader has no attribute {}", name));
                    0
                })
            };
            gl.enable_vertex_attrib_array(attrib("a_pos"));
            gl.vertex_attrib_pointer_f32(attrib("a_pos"), 2, glow::FLOAT, false, stride, 0);
            gl.enable_vertex_attrib_array(attrib("a_color"));
            gl.vertex_attrib_pointer_f32(attrib("a_color"), 4, glow::FLOAT, false, stride, 2 * 4);
            gl.enable_vertex_attrib_array(attrib("a_local"));
            gl.vertex_attrib_pointer_f32(attrib("a_local"), 2, glow::FLOAT, false, stride, 6 * 4);
            gl.enable_vertex_attrib_array(attrib("a_shape"));
            gl.vertex_attrib_pointer_f32(attrib("a_shape"), 1, glow::FLOAT, false, stride, 8 * 4);
            gl.enable_vertex_attrib_array(attrib("a_uv"));
            gl.vertex_attrib_pointer_f32(attrib("a_uv"), 2, glow::FLOAT, false, stride, 9 * 4);
            crate::gfx::note_draw();
            gl.draw_arrays(glow::TRIANGLES, 0, (verts.len() / 11) as i32);
            gl.disable(glow::BLEND);
            gl.enable(glow::DEPTH_TEST);
        }
    }
}
