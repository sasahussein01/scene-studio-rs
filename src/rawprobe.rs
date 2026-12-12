//! The smallest thing that can reach the screen: one triangle, one shader with
//! no uniforms, its own buffer, no matrices, no camera, no scene.
//!
//! It exists to answer one question that nothing else in this app can answer
//! for certain: does anything raw drawn with GL arrive at the window at all. If
//! this triangle shows, GL reaches the display and any fault is in the app's
//! own drawing. If it does not, the window is the suspect, not the drawing.
//!
//! Written for GLES2 on purpose: no vertex array objects, no float targets,
//! nothing a driver can refuse.

use glow::HasContext;

const VS: &str = "attribute vec2 a_pos;\nvoid main() { gl_Position = vec4(a_pos, 0.0, 1.0); }\n";
const FS: &str = "precision mediump float;\nvoid main() { gl_FragColor = vec4(0.0, 1.0, 0.0, 1.0); }\n";

/// Bright green, so it cannot be mistaken for anything the app draws.
pub const COLOUR: &str = "bright green";

pub struct RawTriangle {
    prog: glow::Program,
    vbo: glow::Buffer,
    ok: bool,
}

impl RawTriangle {
    pub fn new(gl: &glow::Context) -> RawTriangle {
        unsafe {
            let mut ok = true;
            let prog: glow::Program = match gl.create_program() {
                Ok(p) => p,
                Err(_) => {
                    return RawTriangle {
                        prog: std::ptr::null_mut(),
                        vbo: std::ptr::null_mut(),
                        ok: false,
                    }
                }
            };
            for (kind, src) in [(glow::VERTEX_SHADER, VS), (glow::FRAGMENT_SHADER, FS)] {
                match gl.create_shader(kind) {
                    Ok(sh) => {
                        gl.shader_source(sh, src);
                        gl.compile_shader(sh);
                        if gl.get_shader_compile_status(sh) {
                            gl.attach_shader(prog, sh);
                        } else {
                            ok = false;
                        }
                    }
                    Err(_) => ok = false,
                }
            }
            gl.bind_attrib_location(prog, 0, "a_pos");
            gl.link_program(prog);
            if !gl.get_program_link_status(prog) {
                ok = false;
            }
            let vbo: glow::Buffer = match gl.create_buffer() {
                Ok(b) => b,
                Err(_) => {
                    ok = false;
                    std::ptr::null_mut()
                }
            };
            if !vbo.is_null() {
                // One triangle big enough to cover the screen: two corners of
                // the clip square and one far outside it.
                let verts: [f32; 6] = [-1.0, -1.0, 3.0, -1.0, -1.0, 3.0];
                let mut bytes: Vec<u8> = Vec::with_capacity(24);
                for v in verts {
                    bytes.extend_from_slice(&v.to_ne_bytes());
                }
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
                gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &bytes, glow::STATIC_DRAW);
            }
            RawTriangle { prog, vbo, ok }
        }
    }

    pub fn built(&self) -> bool {
        self.ok
    }

    /// Draws it over everything, and answers with the GL error it left.
    pub fn draw(&self, gl: &glow::Context, w: i32, h: i32) -> u32 {
        unsafe {
            gl.viewport(0, 0, w.max(1), h.max(1));
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::BLEND);
            gl.disable(glow::CULL_FACE);
            gl.use_program(Some(self.prog));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 0, 0);
            crate::gfx::note_draw();
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.get_error()
        }
    }
}
