//! The smallest thing that can reach the screen: one triangle, one shader with
//! no uniforms, its own buffer, no matrices, no camera, no scene.
//!
//! It exists to answer one question nothing else in this app can answer for
//! certain: does anything raw drawn with GL arrive at the window at all. If
//! this triangle shows, GL reaches the display and any fault is in the app's
//! own drawing. If it does not, the window is the suspect, not the drawing.
//!
//! Written for GLES2 on purpose: no vertex array objects, no float targets,
//! nothing a driver can refuse.

use glow::HasContext;

const VS: &str = "attribute vec2 a_pos;\nvoid main() { gl_Position = vec4(a_pos, 0.0, 1.0); }\n";
const FS: &str = "precision mediump float;\nvoid main() { gl_FragColor = vec4(0.0, 1.0, 0.0, 1.0); }\n";

/// What to look for on the phone.
pub const COLOUR: &str = "bright green";

pub struct RawTriangle {
    prog: glow::Program,
    vbo: glow::Buffer,
}

impl RawTriangle {
    /// Builds the program and its buffer once. None means the driver refused
    /// even this, which is itself an answer.
    pub fn new(gl: &glow::Context) -> Option<RawTriangle> {
        unsafe {
            let prog = gl.create_program().ok()?;
            let mut ok = true;
            for (kind, src) in [(glow::VERTEX_SHADER, VS), (glow::FRAGMENT_SHADER, FS)] {
                let sh = gl.create_shader(kind).ok()?;
                gl.shader_source(sh, src);
                gl.compile_shader(sh);
                if gl.get_shader_compile_status(sh) {
                    gl.attach_shader(prog, sh);
                } else {
                    ok = false;
                }
            }
            gl.bind_attrib_location(prog, 0, "a_pos");
            gl.link_program(prog);
            if !gl.get_program_link_status(prog) {
                ok = false;
            }
            let vbo = gl.create_buffer().ok()?;
            // One triangle big enough to cover the screen: two corners of the
            // clip square and one far outside it.
            let verts: [f32; 6] = [-1.0, -1.0, 3.0, -1.0, -1.0, 3.0];
            let mut bytes: Vec<u8> = Vec::with_capacity(24);
            for v in verts {
                bytes.extend_from_slice(&v.to_ne_bytes());
            }
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &bytes, glow::STATIC_DRAW);
            if !ok {
                return None;
            }
            Some(RawTriangle { prog, vbo })
        }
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
