//! App loop: lifecycle, touch, scene state, export state machine.

use std::ffi::c_void;
use std::fs::File;
use std::os::unix::io::{AsRawFd, FromRawFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use android_activity::input::{InputEvent, MotionAction};
use android_activity::{AndroidApp, InputStatus, MainEvent, PollEvent};
use glam::{Mat3, Vec3};
use glow::HasContext;

use crate::egl::{self, Egl, EGLSurface};
use crate::export::ExportJob;
use crate::gfx::{self, Camera, Renderer};
use crate::paint::Failure;
use crate::scenes;
use crate::trace;

/// Failure classes. Each one paints the whole screen a single colour, so a
/// screenshot is enough to say where the app stopped. The colour alone cannot
/// separate one panic from another, so the failure screen also carries a short
/// code and, when the panic left words behind, the words themselves.
const FAIL_NO_CONTEXT: [f32; 4] = [1.0, 0.05, 0.05, 1.0]; // red: no EGL
const FAIL_SURFACE: [f32; 4] = [0.15, 0.40, 1.0, 1.0]; // blue: no window surface
const FAIL_SHADER: [f32; 4] = [1.0, 0.90, 0.05, 1.0]; // yellow: shader/link
const FAIL_RENDERER: [f32; 4] = [1.0, 0.45, 0.0, 1.0]; // orange: renderer setup
const FAIL_PANIC: [f32; 4] = [1.0, 0.10, 0.85, 1.0]; // magenta: panic caught

/// Where a caught panic happened, so the failure screen can say where.
///
/// Only the source location is shown. It is a constant in the binary, the same
/// on every phone. The panic's own words are written to the trace file and
/// never to the screen: a panic can carry anything - a file name, a path, the
/// text of whatever the failing code was given - and this screen is read by
/// whoever is holding the phone.
/// What a caught panic said, and where it happened.
///
/// The message is the part that names the bug - "index out of bounds" reads
/// differently from "called `Option::unwrap()` on a `None`" - so it goes on the
/// screen before the place, and the place goes on the screen too, because the
/// message alone does not say which line raised it.
fn panic_note(payload: &(dyn std::any::Any + Send)) -> String {
    let said = payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "NO MESSAGE".to_string());
    match crate::stage::last_panic() {
        Some(place) => format!("{} AT {}", said, place),
        None => said,
    }
}
/// How long a screen painted straight into the window keeps EGL from trying
/// the surface again. Long enough that the attach is never asked to follow a
/// paint closely; short enough that a window that becomes ready is picked up
/// about a second later.
const PAINT_HOLD: Duration = Duration::from_millis(700);
/// The probe colour: shown for a moment after the context is up, before any
/// shader is compiled, so a screenshot taken straight after opening says
/// whether GL works even if the next step kills the app.

/// Drawn in the top bar, so a screenshot names the build.
/// The one background the app clears to, on every frame, on every buffer.
const APP_BG: [f32; 4] = [0.055, 0.065, 0.085, 1.0];

/// Whether the red probe takes the window over once the scene is reached.
/// Off in a build that has the scene in it: the probe answers red or black,
/// and a build that draws the scene answers the more useful question.
const PROBE_RED: bool = false;

/// Whether the raw green triangle is drawn over everything. It answers one
/// question and covers the editor while it does, so it is off in a build whose
/// screenshot is meant to show the editor itself.
const RAW_TRIANGLE: bool = false;
/// Read from Cargo.toml, so the screen and the build cannot disagree.
const VERSION_TEXT: &str = env!("CARGO_PKG_VERSION");
/// Diagnostic build: no scene pass, no models, no camera, no scene shaders.
/// A solid background and one block of text that says what the device and the
/// driver actually are, so a screenshot is a read-out instead of a guess.
const DIAGNOSTIC: bool = false;

/// How long a note stays on screen. Short: it has said its piece by then, and a
/// tap clears it sooner.
const NOTE_FOR: Duration = Duration::from_secs(5);

/// Show the launch line on every start, not only when something went wrong.
///
/// True for the build that proves the app on a phone, because that build is
/// about finding out what happens there. Flip it to false once A is good: the
/// line then appears only when something failed, and a build with a problem
/// still says so on its own screen. One line, on purpose.
const STARTUP_ALWAYS: bool = false;

/// The one-line path banner at the top of the screen. Off: it is a note about
/// which renderer drew the frame, and a person reading "GLES3 RENDERER
/// CRASHED" on a build that works will take it for a broken app.
const SHOW_PATH_BANNER: bool = false;

/// A system property, read the way Android's own getprop does. Empty when the
/// property is not there.
/// The versionCode the APK was built with, read from the running package so
/// the screen and the store cannot disagree.
fn version_code() -> i64 {
    static CODE: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    *CODE.get_or_init(|| {
        let context = ndk_context::android_context();
        let vm = match unsafe { jni::JavaVM::from_raw(context.vm().cast()) } {
            Ok(vm) => vm,
            Err(_) => return 0,
        };
        let mut env = match vm.attach_current_thread() {
            Ok(env) => env,
            Err(_) => return 0,
        };
        let activity = unsafe { jni::objects::JObject::from_raw(context.context().cast()) };
        let pkg = match env.call_method(&activity, "getPackageName", "()Ljava/lang/String;", &[]) {
            Ok(v) => v,
            Err(_) => return 0,
        };
        let pkg = match pkg.l() {
            Ok(o) => o,
            Err(_) => return 0,
        };
        let pm = match env.call_method(&activity, "getPackageManager", "()Landroid/content/pm/PackageManager;", &[]) {
            Ok(v) => v,
            Err(_) => return 0,
        };
        let pm = match pm.l() {
            Ok(o) => o,
            Err(_) => return 0,
        };
        let info = match env.call_method(&pm, "getPackageInfo", "(Ljava/lang/String;I)Landroid/content/pm/PackageInfo;", &[jni::objects::JValue::Object(&pkg), jni::objects::JValue::Int(0)]) {
            Ok(v) => v,
            Err(_) => return 0,
        };
        let info = match info.l() {
            Ok(o) => o,
            Err(_) => return 0,
        };
        let code = env.get_field(&info, "versionCode", "I").and_then(|f| f.i()).unwrap_or(0);
        if let Ok(true) = env.exception_check() {
            let _ = env.exception_clear();
        }
        code as i64
    })
}

/// Everything the read-out shows, in one string. Built here so the view, the
/// log and any future copy cannot drift apart.
fn readout_text(
    gl: &Option<std::rc::Rc<glow::Context>>,
    egl: &Option<crate::egl::Egl>,
    surface: crate::egl::EGLSurface,
    frame: u64,
    gl_error: u32,
    egl_error: i32,
) -> String {
    let (w, h) = match egl {
        Some(e) if !surface.is_null() => e.surface_size(surface),
        _ => (0, 0),
    };
    let (rend, vers, glsl) = match gl {
        Some(g) => unsafe {
            (
                g.get_parameter_string(glow::RENDERER),
                g.get_parameter_string(glow::VERSION),
                g.get_parameter_string(glow::SHADING_LANGUAGE_VERSION),
            )
        },
        None => (
            "NO GL CONTEXT".to_string(),
            "NO GL CONTEXT".to_string(),
            "NO GL CONTEXT".to_string(),
        ),
    };
    let cfg = match egl {
        Some(e) => e.config_report(),
        None => "EGL NONE".to_string(),
    };
    format!(
        "BUILD {} vc {}\nSTAGE {}\nGL_RENDERER {}\nGL_VERSION {}\nGLSL {}\n{}\nSURFACE {}x{}\nFRAME {} presented\nGL ERROR {:#06x}\nEGL ERROR {} ({})",
        VERSION_TEXT,
        version_code(),
        crate::stage::get(),
        rend,
        vers,
        glsl,
        cfg,
        w,
        h,
        frame,
        gl_error,
        egl_error,
        crate::egl::error_name(egl_error),
    )
}

fn system_prop(name: &str) -> String {
    #[cfg(target_os = "android")]
    unsafe {
        let key = std::ffi::CString::new(name).unwrap_or_default();
        let mut buf = [0u8; 128];
        // c_char is signed on x86_64 and unsigned on the phone's targets, so
        // the buffer is cast rather than typed: the same call, both places.
        let n = libc::__system_property_get(key.as_ptr(), buf.as_mut_ptr() as *mut libc::c_char);
        if n > 0 {
            return String::from_utf8_lossy(&buf[..n as usize]).trim().to_string();
        }
        String::new()
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = name;
        String::new()
    }
}

/// Word-wrap one line to the room it has, so a long driver string still reads
/// on a phone instead of running off the screen.
fn wrap_line(text: &str, px: f32, room: f32) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in text.split(' ') {
        let trial = if cur.is_empty() {
            word.to_string()
        } else {
            format!("{} {}", cur, word)
        };
        if crate::font::width(&trial, px) > room && !cur.is_empty() {
            out.push(cur.clone());
            cur = word.to_string();
        } else {
            cur = trial;
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

const EXPORT_W: i32 = 1920;
const EXPORT_H: i32 = 1080;
const EXPORT_FPS: i32 = 30;
const EXPORT_SECONDS: i32 = 10;

// Material tones rather than crayon colours: the opening frame should look
// like a still life under a studio light, not a set of children's blocks.
// One saturated accent, used once, does the work five bright colours were
// failing to do. The colour control is still there for him to use.
/// The colours things are actually made of, described the way a person would
/// describe a room rather than the way a colour picker would list swatches.
///
/// These are albedos, not looks: they are what the surface reflects before any
/// light lands on it, and the key light is warm, so a neutral albedo comes back
/// pink. That is why the pale stone here is warm-neutral rather than blue-grey,
/// and why nothing in the list is pastel. A pastel albedo under a warm key is
/// how the scene ended up looking like plastic.
const PALETTE: [[f32; 3]; 7] = [
    [0.072, 0.090, 0.082], // painted dark green: one flat colour on every face, warm-neutral grey
    [0.151, 0.133, 0.096], // walnut: darker, so the bright side stays brown: value does the work, not saturation: the timber everything wooden is made of
    [0.585, 0.582, 0.570], // off-white linen: neutral, not cream, for the lamp shade
    [0.430, 0.205, 0.130], // terracotta, the one warm accent
    [0.470, 0.452, 0.420], // pale stone top, warm rather than blue
    [0.085, 0.090, 0.100], // blackened steel, for stems and frames
    [0.115, 0.195, 0.098], // leaf green, deep enough to stay green in shadow
];

/// The opening composition: slot, x, z, turn, size, palette index. Kept as
/// data so the harness renders the same room the app opens with.
/// The shipped room as primitives, built from ROOM so a fresh scene and the
/// DEMO key produce the same arrangement.
fn room_prims() -> Vec<crate::gfx::Prim> {
    let mut out = Vec::new();
    for (slot, x, z, yaw, scale, colour) in ROOM {
        let (half, _) = crate::shapes::library_metrics(slot);
        let c = PALETTE[colour % PALETTE.len()];
        // Plant uses the renderer's 1.2 model factor to meet y=0 exactly.
        let floor_y = if slot == 7 { half * 1.2 * scale } else { half * scale };
        let shape = crate::shapes::pack_slot(
            crate::shapes::SHAPE_LIBRARY,
            crate::shapes::library_material(slot),
            slot as u8,
        );
        out.push(crate::gfx::Prim::new(
            Vec3::new(x, floor_y, z),
            Vec3::new(c[0], c[1], c[2]),
            shape,
            yaw,
            scale,
        ));
    }
    out
}

/// True when the scene still holds exactly the shipped room, untouched. Used
/// so the DEMO key can bring an older project up to the current arrangement
/// without touching a scene he has added to or changed.
fn is_shipped_room(cubes: &[crate::gfx::Prim]) -> bool {
    cubes.len() == ROOM.len()
        && cubes.iter().zip(ROOM.iter()).all(|(p, row)| {
            crate::shapes::shape_of(p.packed) == crate::shapes::SHAPE_LIBRARY
                && crate::shapes::slot_of(p.packed) == row.0
        })
}

const ROOM: [(usize, f32, f32, f32, f32, usize); 5] = [
    (0, 0.25, 0.15, 0.00, 1.00, 1),   // table, walnut, nearest the camera
    (1, 0.00, -0.85, 1.25, 0.95, 0),  // chair, plaster-painted, right behind the table
    (1, -1.25, -1.55, 1.25, 0.95, 0), // chair, plaster-painted, further back and left
    (2, 0.75, -2.00, 0.00, 1.00, 2),  // linen shade, base and stem tinted blackened steel
    (7, -0.95, 1.15, 0.00, 0.75, 2),  // terracotta and leaf tones over a neutral base
];

struct Scene {
    /// Everything that goes in the file, in the file's own type: the sun, the
    /// export settings, the look, the camera shots and the objects. The
    /// renderer draws `cubes`, which is moved in and out of this on load and
    /// save, so there is no field by field mapping between the scene and the
    /// file that could be silently wrong.
    file: scene_format::SceneFile,
    cubes: Vec<crate::gfx::Prim>,
    next_color: usize,
    /// Whether the control panel is open. Closed is the resting state: the
    /// scene gets the whole viewport.
    menu_open: bool,
    /// How far the panel's rows are scrolled, in pixels.
    panel_scroll: f32,
    /// While on, dragging the selected object sets where it ends up instead of
    /// where it stands. Never saved: it is a way of holding the tool, not a
    /// property of the scene.
    move_mode: bool,
    /// Preview playback: the clip runs in the viewport. Never saved.
    playing: bool,
}

impl Scene {
    fn empty() -> Scene {
        Scene {
            file: scene_format::SceneFile {
                // Vertical first: that is the shape his videos are. A scene
                // loaded from a file overwrites this with whatever it saved.
                export_aspect: 1,
                ..scene_format::SceneFile::default()
            },
            cubes: Vec::new(),
            next_color: 0,
            menu_open: false,
            panel_scroll: 0.0,
            move_mode: false,
            playing: false,
        }
    }

    fn new() -> Scene {
        // A corner of a room rather than a parade of primitives: the first
        // thing he sees should look like a place, because that is what he
        // judges before he touches anything.
        let mut scene = Scene::empty();
        scene.cubes = room_prims();
        scene.next_color = ROOM[ROOM.len() - 1].5 + 1;
        scene
    }

    fn add_shape(&mut self, shape: u8) {
        let c = PALETTE[self.next_color % PALETTE.len()];
        self.next_color += 1;
        let n = self.cubes.len() as f32;
        let angle = n * 1.1;
        let radius = 1.6 + 0.45 * n;
        let pos = Vec3::new(angle.cos() * radius, 0.7, angle.sin() * radius);
        self.cubes
            .push(crate::gfx::Prim::new(pos, Vec3::new(c[0], c[1], c[2]), shape, 0.0, 1.0));
        if self.cubes.len() > 24 {
            self.cubes.remove(0);
        }
    }

    /// Puts one of the built-in objects in the scene, standing on the floor,
    /// with the same stepping round a ring the primitives get.
    fn add_library(&mut self, slot: usize, color: usize) {
        // Use a neutral starting base for meshes with factory tints; the
        // colour button can still tint the whole object afterwards.
        let base = if matches!(slot, 2 | 7) { 2 } else { color };
        let c = PALETTE[base % PALETTE.len()];
        self.next_color = base + 1;
        let (half, _) = crate::shapes::library_metrics(slot);
        let n = self.cubes.len() as f32;
        let angle = n * 1.1;
        let radius = 1.7 + 0.5 * n;
        let pos = Vec3::new(angle.cos() * radius, half, angle.sin() * radius);
        let shape = crate::shapes::pack_slot(
            crate::shapes::SHAPE_LIBRARY,
            crate::shapes::library_material(slot),
            slot as u8,
        );
        self.cubes
            .push(crate::gfx::Prim::new(pos, Vec3::new(c[0], c[1], c[2]), shape, 0.0, 1.0));
        if self.cubes.len() > 24 {
            self.cubes.remove(0);
        }
    }

    fn add_cube(&mut self) {
        self.add_shape(crate::shapes::SHAPE_CUBE);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    AddCube,
    SetColor,
    Delete,
    ResetCamera,
    Export,
    KeyA,
    KeyB,
    /// The selected object's end pose: MOVE, MOVING while it is being set,
    /// MOVES once it has one.
    Move,
    /// Remove the last shot, so a mistaken add costs one tap.
    ShotDel,
    /// Cycle the last shot's ease.
    EaseNext,
    /// Run the clip in the viewport: PLAY when still, STOP while it runs.
    Play,
    /// A chip that only reports: the shot count. Tapping it does nothing.
    Status,
    Shape,
    Material,
    Undo,
    Redo,
    Dup,
    Aspect,
    Length,
    /// Export quality: high, medium, small.
    Quality,
    /// Which backdrop tone the set is shot against.
    Backdrop,
    /// The floor's grid on or off: a clean shadow catcher when off.
    Floor,
    Scenes,
    Still,
    /// The built-in object library: opens the picker.
    Objects,
    /// A model read from a file, from the row inside that picker.
    Import,
    /// The scene that ships with the app.
    Demo,
    /// The title: opens the phone's keyboard on a real text field.
    Title,
    /// Where the title sits: bottom, middle or top.
    TitlePlace,
    /// Another light, and taking one away again.
    LightAdd,
    LightDel,
    /// The track under the clip: choosing one, its level, and its mute.
    MusicPick,
    Volume,
    Mute,
    /// Opens and closes the control panel.
    Menu,
    /// Not a target: a bar or a divider behind the buttons.
    None,
}

/// A camera pose the export can fly between.
#[derive(Clone, Copy)]
struct Pose {
    yaw: f32,
    pitch: f32,
    distance: f32,
    target: Vec3,
}

struct Button {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    action: Action,
    shape: f32,
    tint: [f32; 4],
    icon: [f32; 4],
    label: &'static str,
    /// Shape used for the button's own background; negative means the button
    /// draws no background and only its icon and label show.
    bg: f32,
    /// Pixel size of the label's glyphs; zero falls back to the height rule.
    /// Set per group so words in the same row are the same size.
    lpx: f32,
    /// Centre the label in the button instead of sitting it under an icon.
    mid: bool,
}

enum ExportState {
    Idle,
    Running(ExportJob),
    Finished(Instant, String),
}

/// Where the scene list sits, shared by the drawing code and the hit test so
/// the two can never disagree about which row a finger landed on.
struct SceneUi {
    panel: [f32; 4],
    rows: Vec<(String, [f32; 4])>,
    actions: [(&'static str, [f32; 4]); 3],
}

fn inside(r: [f32; 4], x: f32, y: f32) -> bool {
    x >= r[0] && x <= r[0] + r[2] && y >= r[1] && y <= r[1] + r[3]
}

fn scene_ui(w: f32, h: f32, list: &[String]) -> SceneUi {
    let pw = (w * 0.88).min(900.0);
    let px = (w - pw) * 0.5;
    let row_h = (h * 0.056).clamp(54.0, 104.0);
    let shown = list.len().min(7);
    let head = row_h * 1.35;
    let foot = row_h * 1.35;
    let ph = head + row_h * shown as f32 + foot;
    let py = ((h - ph) * 0.42).max(h * 0.09);
    let mut rows = Vec::new();
    for (i, name) in list.iter().take(shown).enumerate() {
        rows.push((
            name.clone(),
            [
                px + pw * 0.05,
                py + head + row_h * i as f32,
                pw * 0.90,
                row_h * 0.88,
            ],
        ));
    }
    let inner = pw * 0.90;
    let gap = inner * 0.07;
    let bw = (inner - gap * 2.0) / 3.0;
    let by = py + head + row_h * shown as f32 + foot * 0.16;
    let bh = foot * 0.68;
    let x0 = px + pw * 0.05;
    SceneUi {
        panel: [px, py, pw, ph],
        rows,
        actions: [
            ("NEW", [x0, by, bw, bh]),
            ("DUPLICATE", [x0 + bw + gap, by, bw, bh]),
            ("CLOSE", [x0 + 2.0 * (bw + gap), by, bw, bh]),
        ],
    }
}

/// The object picker: the built-in objects in two columns, and a row for a
/// model read from a file, which is where the old MODELS button now lives.
struct ObjectUi {
    panel: [f32; 4],
    slots: Vec<(usize, [f32; 4])>,
    from_file: [f32; 4],
    close: [f32; 4],
}

fn objects_ui(w: f32, h: f32) -> ObjectUi {
    let pw = (w * 0.90).min(920.0);
    let px = (w - pw) * 0.5;
    let rows = (crate::shapes::LIBRARY_COUNT as f32 / 2.0).ceil();
    // A row shrinks rather than the panel running off the screen: the header
    // and the footer are 1.3 rows each, so the whole panel is row_h * (2.6 +
    // rows) and it has to fit in nine tenths of the height. A fixed row height
    // put the last row off a 412dp screen the moment the library grew past
    // eight objects.
    let row_h = (h * 0.062).clamp(58.0, 112.0).min(h * 0.90 / (2.6 + rows)).max(34.0);
    let head = row_h * 1.30;
    let foot = row_h * 1.30;
    let ph = head + row_h * rows + foot;
    let py = ((h - ph) * 0.40).max(h * 0.07);
    let inner = pw * 0.92;
    let gap = inner * 0.045;
    let bw = (inner - gap) * 0.5;
    let mut slots = Vec::new();
    for i in 0..crate::shapes::LIBRARY_COUNT {
        let col = (i % 2) as f32;
        let row = (i / 2) as f32;
        slots.push((
            i,
            [
                px + pw * 0.04 + col * (bw + gap),
                py + head + row * row_h,
                bw,
                row_h * 0.86,
            ],
        ));
    }
    let by = py + head + row_h * rows + foot * 0.16;
    let bh = foot * 0.66;
    let fw = (inner - gap) * 0.62;
    ObjectUi {
        panel: [px, py, pw, ph],
        slots,
        from_file: [px + pw * 0.04, by, fw, bh],
        close: [px + pw * 0.04 + fw + gap, by, inner - fw - gap, bh],
    }
}

/// The whole screen as one stop key: what is left when a preview runs. No
/// chrome to look at, and a tap anywhere brings the tools back.
fn stop_target(width: f32, height: f32) -> Vec<Button> {
    vec![Button {
        x: 0.0,
        y: 0.0,
        w: width,
        h: height,
        action: Action::Play,
        label: "",
        shape: 0.0,
        tint: [0.0; 4],
        icon: [0.0; 4],
        bg: -1.0,
        lpx: 1.0,
        mid: false,
    }]
}

/// The keys for the state the frame is being drawn from.
///
/// The list used to be built only when an input arrived, and built before that
/// input was applied. So the frame after a tap that opened the controls sheet
/// drew the sheet's dial and slider from the new state and the sheet's rows
/// from the old one, which is why the sheet came up empty. Everything the keys
/// say about themselves is derived here, once, from the same state the frame
/// draws.
fn live_buttons(
    scene: &Scene,
    selected: Option<usize>,
    w: f32,
    h: f32,
) -> Vec<Button> {
    let shot_label: &'static str = match scene.file.shots.len() {
        0 => "0 SHOTS",
        1 => "1 SHOT",
        2 => "2 SHOTS",
        3 => "3 SHOTS",
        4 => "4 SHOTS",
        5 => "5 SHOTS",
        6 => "6 SHOTS",
        7 => "7 SHOTS",
        8 => "8 SHOTS",
        _ => "9+ SHOTS",
    };
    let ease_label: &'static str = match scene.file.shots.last().map(|s| s.ease) {
        None => "EASE",
        Some(e) => ease_name(e),
    };
    let move_label: &'static str = match selected.and_then(|i| scene.cubes.get(i)) {
        None => "MOVE",
        Some(p) => match (p.anim.is_some(), scene.move_mode) {
            (_, true) => "MOVING",
            (true, false) => "MOVES",
            (false, false) => "MOVE",
        },
    };
    build_buttons(
        w,
        h,
        scene.menu_open,
        scene.panel_scroll,
        move_label,
        shot_label,
        ease_label,
        if scene.playing { "STOP" } else { "PLAY" },
        scene.playing,
    )
}

/// Where the portrait keys live, computed once.
///
/// Five action keys along the foot and a three-column grid above them. The
/// preview box has to end exactly where the grid begins, and two copies of
/// these numbers would drift apart the first time either was touched, so both
/// the builder and the box ask this.
struct PortraitKeys {
    pad: f32,
    gap: f32,
    size: f32,
    wide: f32,
    total: f32,
    x0: f32,
    row_y: f32,
    krow: f32,
    key_y: f32,
    /// The top of the whole key block: the box stops here.
    block_top: f32,
}

fn portrait_keys(w: f32, h: f32) -> PortraitKeys {
    let pad = (w * 0.030).clamp(10.0, 40.0);
    let gap = pad * 0.7;
    // Five keys across the width he has, not five keys of a size chosen
    // without looking: the row used to be 563 wide on a 393-wide phone.
    let size = ((w - 2.0 * pad - 4.0 * gap) / 5.6)
        .min(h * 0.115)
        .clamp(40.0, 200.0);
    let wide = size * 1.4;
    let total = size * 4.0 + wide + gap * 4.0;
    let x0 = (w - total) * 0.5;
    let row_y = h - size - pad;
    let kw = (total - gap * 2.0) / 3.0;
    let key_lpx = ((kw * 0.74) / 29.0).clamp(2.4, 5.6);
    let krow = 12.0 * key_lpx;
    let key_y = row_y - krow - gap * 0.8;
    let row_gap = gap * 0.42;
    let block_top = key_y - 3.0 * (krow + row_gap);
    PortraitKeys { pad, gap, size, wide, total, x0, row_y, krow, key_y, block_top }
}

/// The band of chips under the status strip in portrait: the export shape, the
/// length, the quality, the scene list, the models, the shot count and the two
/// set controls. In portrait there is no room beside the frame, so they go in
/// two rows above it instead of a column over it.
fn portrait_chip_h(w: f32, h: f32) -> f32 {
    (h * 0.030).clamp(20.0, 32.0)
}

fn portrait_chip_band(w: f32, h: f32) -> f32 {
    let _ = w;
    portrait_chip_h(w, h) * 2.0 + 8.0
}

/// The three-dot key and the sheet behind it.
///
/// Both arrangements have the same controls, so both ask for them here. The
/// portrait builder did not have this at all: it drew the dots and the sheet's
/// dial and slider from the drawing code, but no key was ever built, so the
/// dots could be drawn and never hit, and the sheet had no rows. That is the
/// fault that kept the release shut.
fn push_menu_and_sheet(
    out: &mut Vec<Button>,
    width: f32,
    height: f32,
    open: bool,
    scroll: f32,
    shot_label: &'static str,
    move_label: &'static str,
    ease_label: &'static str,
    play_label: &'static str,
) {
    // The three-dot control, in the title bar's right end. The panel lives
    // behind it: closed is the resting state, and the scene keeps the frame.
    let (mx, my, mw, mh) = menu_key(width, height);
    out.push(Button {
        x: mx,
        y: my,
        w: mw,
        h: mh,
        action: Action::Menu,
        label: "",
        shape: 1.0,
        tint: [0.115, 0.121, 0.140, if open { 0.95 } else { 0.0 }],
        icon: [0.0; 4],
        bg: 6.0,
        lpx: 0.0,
        mid: false,
    });
    if !open {
        return;
    }

    let (px, py, pw, ph) = panel_rect(width, height);
    let inner = panel_inner(width, height);
    let head = panel_head_h(width, height);
    let sect = panel_sect_h(width, height);
    let row_h = panel_row_h(width, height);
    let row_gap = 3.0;
    let full = pw - inner * 2.0;
    let mut y = py + inner;

    // The header: what the sheet is, and the way out of it.
    out.push(Button {
        x: px + inner,
        y,
        w: full - head * 1.4,
        h: head,
        action: Action::None,
        label: "CONTROLS",
        shape: 0.0,
        tint: [0.0; 4],
        icon: [0.0; 4],
        bg: -1.0,
        lpx: (head * 0.26).clamp(1.8, 3.2),
        mid: false,
    });
    out.push(Button {
        x: px + pw - inner - head * 1.2,
        y,
        w: head * 1.2,
        h: head,
        action: Action::Menu,
        label: "X",
        shape: 7.0,
        tint: [0.135, 0.142, 0.163, 0.98],
        icon: [0.0; 4],
        bg: 6.0,
        lpx: (head * 0.24).clamp(1.4, 2.6),
        mid: true,
    });
    y += head + inner * 0.5;

    push_section(out, px + inner, y, full, sect, "LIGHT");
    y += sect + panel_light_h(width, height);

    let scene_rows = [
        (Action::Shape, "SHAPE"),
        (Action::Material, "MATERIAL"),
        (Action::Dup, "DUPLICATE"),
        (Action::Undo, "UNDO"),
        (Action::Redo, "REDO"),
        (Action::Still, "STILL"),
    ];
    let frame_rows = [
        (Action::KeyA, "CAMERA A"),
        (Action::KeyB, "ADD SHOT"),
        (Action::Move, move_label),
        (Action::ShotDel, "DEL SHOT"),
        (Action::EaseNext, ease_label),
        (Action::Play, play_label),
        (Action::Aspect, "FRAME"),
        (Action::Length, "LENGTH"),
        (Action::Title, "TITLE"),
        (Action::TitlePlace, "PLACE"),
        (Action::LightAdd, "LIGHT +"),
        (Action::LightDel, "LIGHT -"),
        (Action::MusicPick, "MUSIC"),
        (Action::Volume, "VOLUME"),
        (Action::Mute, "SOUND"),
    ];
    let file_rows = [(Action::Scenes, "SCENES"), (Action::Objects, "MODELS")];
    // The scroll distance is computed from PANEL_ROWS, so a row that is not
    // counted there can never be reached on screen. This is that count, taken
    // from the lists themselves.
    assert!(
        scene_rows.len() + frame_rows.len() + file_rows.len() == PANEL_ROWS as usize,
        "the sheet builds {} rows but the scroll is sized for {}",
        scene_rows.len() + frame_rows.len() + file_rows.len(),
        PANEL_ROWS as usize
    );

    // The rows run at their own height and scroll inside the window. Only what
    // is wholly inside the window is built at all, so nothing outside it is
    // drawn and nothing outside it can be tapped.
    let (view_top, view_bottom) = panel_view(width, height);
    let scroll = scroll.clamp(0.0, panel_max_scroll(width, height));
    let mut ry = view_top - scroll;
    let emit = |out: &mut Vec<Button>,
                heading: Option<&'static str>,
                row: Option<(Action, &'static str)>,
                ry: &mut f32| {
        let h = if heading.is_some() { sect } else { row_h };
        let inside = *ry >= view_top - 0.01 && *ry + h <= view_bottom + 0.01;
        if let Some(name) = heading {
            if inside {
                push_section(out, px + inner, *ry, full, sect, name);
            }
        } else if let Some((action, label)) = row {
            if inside {
                push_row(out, px + inner, *ry, full, row_h, action, label);
            }
        }
        *ry += h + row_gap;
    };
    emit(out, Some("OBJECT"), None, &mut ry);
    for r in scene_rows {
        emit(out, None, Some(r), &mut ry);
    }
    emit(out, Some("FRAME"), None, &mut ry);
    for r in frame_rows {
        emit(out, None, Some(r), &mut ry);
    }
    emit(out, Some("FILES"), None, &mut ry);
    for r in file_rows {
        emit(out, None, Some(r), &mut ry);
    }

}

fn build_buttons(width: f32, height: f32, open: bool, scroll: f32, move_label: &'static str, shot_label: &'static str, ease_label: &'static str, play_label: &'static str, playing: bool) -> Vec<Button> {
    // A running preview is the one mode with no chrome: no rail, no keys, no
    // sheet, and the whole screen is the stop key, so the tools come back with
    // a tap anywhere rather than a hunt for a small button.
    if playing {
        return stop_target(width, height);
    }
    // A wider-than-tall screen gets its own arrangement rather than a squeezed
    // copy of the portrait one: the rail down the left, the keys in one row
    // along the bottom, the chips in a row across the top right.
    if width > height * 1.15 {
        return build_buttons_landscape(width, height, open, scroll, move_label, shot_label, ease_label, play_label, playing);
    }
    // An open sheet is the screen in portrait: it runs from under the title bar
    // to the foot, and the chips, the key grid and the action row are all
    // underneath it. Drawing them through it put the sheet's words on top of
    // the chips and the chips on top of the sheet, which is what the layout
    // guard caught. The sheet carries every one of those controls as a row.
    if open {
        let mut out = Vec::new();
        push_menu_and_sheet(
            &mut out,
            width,
            height,
            open,
            scroll,
            shot_label,
            move_label,
            ease_label,
            play_label,
        );
        return out;
    }
    // Big controls with real hit targets: the toolbar is the thing he
    // complained was too small, so it is sized from the screen. The numbers
    // come from portrait_keys so the preview box ends where these begin.
    let g = portrait_keys(width, height);
    let pad = g.pad;
    let size = g.size;
    let wide = g.wide;
    let gap = g.gap;
    let total = g.total;
    let x0 = g.x0;
    let y = g.row_y;
    // One caption size for the whole action row, chosen so the tightest word
    // fits inside its own key: a row of captions that run into each other
    // reads as one word, and ADDCOLOR is not a word.
    let bar_lpx = [
        ("ADD", size),
        ("COLOR", size),
        ("DEL", size),
        ("RESET", size),
        ("EXPORT", wide),
    ]
    .iter()
    .map(|(label, key)| key * 0.86 / crate::font::width(label, 1.0).max(1.0))
    .fold(f32::MAX, f32::min)
    .clamp(1.5, 8.0);
    let mut out = Vec::new();
    let squares = [
        (Action::AddCube, "ADD", 2.0, [0.13, 0.15, 0.19, 0.94], [0.92, 0.94, 0.98, 1.0]),
        (Action::SetColor, "COLOR", 2.0, [0.13, 0.15, 0.19, 0.94], [0.95, 0.80, 0.45, 1.0]),
        (Action::Delete, "DEL", 5.0, [0.13, 0.15, 0.19, 0.94], [0.95, 0.55, 0.50, 1.0]),
        (Action::ResetCamera, "RESET", 5.0, [0.13, 0.15, 0.19, 0.94], [0.92, 0.94, 0.98, 1.0]),
    ];
    for (i, (action, label, shape, tint, icon)) in squares.into_iter().enumerate() {
        out.push(Button {
            x: x0 + (size + gap) * i as f32,
            y,
            w: size,
            h: size,
            action,
            label,
            shape,
            tint,
            icon,
            bg: 0.0,
            lpx: bar_lpx,
            mid: false,
        });
    }
    out.push(Button {
        x: x0 + (size + gap) * 4.0,
        y,
        w: wide,
        h: size,
        action: Action::Export,
        label: "EXPORT",
        shape: 3.0,
        tint: [0.90, 0.42, 0.16, 0.96],
        icon: [1.0, 0.97, 1.0 - 0.03, 1.0],
        bg: 0.0,
        lpx: bar_lpx,
        mid: false,
    });
    // Above the toolbar: the keys that change what the scene is made of, plus
    // the camera keys the export flies between. They share the toolbar's width.
    let key = size * 0.62;
    // The move key says what the selected object is doing, so a second tap
    // cannot quietly wipe or duplicate an end pose he has already set: MOVE
    // when it has none, MOVING while he is placing one, MOVES when it has one.
    let keys = [
        (Action::Shape, "SHAPE"),
        (Action::Material, "MAT"),
        (Action::Dup, "DUP"),
        (Action::Undo, "UNDO"),
        (Action::Redo, "REDO"),
        (Action::Still, "STILL"),
        (Action::KeyA, "KEY A"),
        (Action::KeyB, "ADD SHOT"),
        (Action::Move, move_label),
        (Action::ShotDel, "DEL SHOT"),
        (Action::EaseNext, ease_label),
        (Action::ShotDel, "SHOT -"),
        (Action::EaseNext, ease_label),
        (Action::Play, play_label),
    ];
    // Two rows of four. Eight keys in one row left each label about a third of
    // the width it needed, and a caption nobody can read is decoration: these
    // are the words that explain the control above them, so they get the room.
    // They read left to right then down, the order they were in as one row, so
    // the first key he ever learned is still the first one he meets.
    // Twelve keys: four rows of three, so every label keeps the room it
    // had. The count and the ease are on the keys themselves, because the key
    // word is the state everywhere else in this app.
    let per_row = 3usize;
    let bar_w = total;
    let kw = (bar_w - gap * (per_row as f32 - 1.0)) / per_row as f32;
    // The caption sets the height: a key is as tall as a five-letter word
    // across it plus the same air the action row gives its label, so the two
    // rows cost only what the words need.
    // The keys are labels, not the main controls: the action row under them is
    // what he taps while framing a shot. Capping the caption smaller keeps the
    // whole block to about a quarter of the frame instead of a third.
    let key_lpx = ((kw * 0.74) / 29.0).clamp(3.0, 5.6);
    // A card is drawn a little inside its rect, so the row has to be taller
    // than the caption by more than it looks.
    let krow = g.krow;
    let key_y = g.key_y;
    let row_gap = gap * 0.42;
    for row in 0..4usize {
        let row_y = key_y - (3.0 - row as f32) * (krow + row_gap);
        // One continuous bar behind each row, so the pair reads as a toolbar
        // and not as eight loose chips.
        out.push(Button {
            x: x0,
            y: row_y,
            w: bar_w,
            h: krow,
            action: Action::None,
            label: "",
            shape: 0.0,
            tint: [0.09, 0.11, 0.15, 0.92],
            icon: [0.0; 4],
            bg: 0.0,
            lpx: 0.0,
            mid: false,
        });
        for i in 0..per_row {
            if row * per_row + i >= keys.len() {
                continue; // the last slot of the grid is empty
            }
            let (action, label) = keys[row * per_row + i];
            // A long word gets a smaller size rather than running into its
            // neighbour: six characters is what the cell was measured for.
            let lpx = if label.len() > 6 {
                key_lpx * 6.0 / label.len() as f32
            } else {
                key_lpx
            };
            out.push(Button {
                x: x0 + (kw + gap) * i as f32,
                y: row_y,
                w: kw,
                h: krow,
                action,
                label,
                shape: 4.0,
                tint: [0.20, 0.22, 0.29, 0.98],
                icon: [0.55, 0.80, 0.95, 1.0],
                bg: 0.0,
                lpx: lpx,
                mid: true,
            });
        }
    }
    // Export options, top right under the version: the shape of the frame and
    // how long the video runs.
    // Three chips now share the top right, so each is narrower than the two
    // it used to be, and the sun controls keep their room on the left.
    // Three chips share the width: on a 320dp phone the old fixed 120 each ran
    // off the right edge.
    // Three chips share the width, and in portrait the whole set of them goes
    // in two rows above the frame: a column down the right edge drew straight
    // over the picture, which is the one thing that has to stay clear.
    let portrait = width <= height * 1.15;
    let chip_w = if portrait {
        (width - 16.0 - 18.0) / 4.0
    } else {
        (width * 0.28).clamp(70.0, 200.0)
    };
    let chip_y = if portrait {
        (height * 0.075).max(72.0) + (height * 0.030).clamp(20.0, 30.0) + 10.0
    } else {
        (height * 0.075).max(72.0) + 36.0
    };
    let chip_h = if portrait { portrait_chip_h(width, height) } else { key };
    let chip_step = chip_h + 6.0;
    // Where the nth chip sits: four across in portrait, three across the right
    // in landscape.
    let chip_xy = |i: usize| -> (f32, f32) {
        if portrait {
            let col = i % 4;
            let row = i / 4;
            (8.0 + col as f32 * (chip_w + 6.0), chip_y + row as f32 * chip_step)
        } else {
            (
                width - pad - chip_w * (3 - i) as f32 - gap * (2 - i) as f32,
                chip_y,
            )
        }
    };
    for (i, (action, label)) in [
        (Action::Aspect, "SIZE"),
        (Action::Length, "LEN"),
        (Action::Quality, "QUALITY"),
    ]
    .into_iter()
    .enumerate()
    {
        let (cx, cy) = chip_xy(i);
        out.push(Button {
            x: cx,
            y: cy,
            w: chip_w,
            h: chip_h,
            action,
            // A narrow chip carries its value, not its name: "SIZE" and "9:16"
            // in one 74-point chip is two words in one seat.
            label: if portrait { "" } else { label },
            shape: 0.0,
            tint: [0.09, 0.11, 0.15, 0.92],
            icon: [0.0; 4],
            bg: 0.0,
            lpx: (chip_h * 0.030).clamp(2.2, 5.0),
            mid: false,
        });
    }
    {
        let (cx, cy) = chip_xy(3);
        out.push(Button {
            x: cx,
            y: cy,
            w: chip_w,
            h: chip_h,
            action: Action::Scenes,
            label: "SCENES",
            shape: 0.0,
            tint: [0.09, 0.11, 0.15, 0.92],
            icon: [0.0; 4],
            bg: 0.0,
            lpx: (chip_h * 0.030).clamp(2.2, 5.0),
            mid: false,
        });
    }
    // The rest of the chips, in the same grid: the shot count (which reports
    // and does nothing when tapped), the object library, and the two controls
    // for the look of the set.
    let rest: [(Action, &'static str); 4] = [
        (Action::Status, shot_label),
        (Action::Objects, "MODELS"),
        (Action::Backdrop, "BACK"),
        (Action::Floor, "FLOOR"),
    ];
    for (n, (action, label)) in rest.into_iter().enumerate() {
        let (cx, cy) = chip_xy(4 + n);
        let has_value = matches!(action, Action::Backdrop | Action::Floor);
        out.push(Button {
            x: cx,
            y: cy,
            w: chip_w,
            h: chip_h,
            action,
            label: if portrait && has_value { "" } else { label },
            shape: 0.0,
            tint: [0.09, 0.11, 0.15, 0.92],
            icon: [0.0; 4],
            bg: 0.0,
            lpx: (chip_h * 0.030).clamp(2.2, 5.0),
            mid: false,
        });
    }
    // The same dots and the same sheet as landscape: without this the portrait
    // editor drew the three dots and nothing happened when they were tapped.
    push_menu_and_sheet(
        &mut out,
        width,
        height,
        open,
        scroll,
        shot_label,
        move_label,
        ease_label,
        play_label,
    );
    out
}

/// The landscape keys' row height, and the band it occupies at the foot of the
/// window. One place, because the keys, the sheet's bottom edge and the preview
/// box all have to agree or a key ends up on the frame by three points.
fn foot_row_h(w: f32, h: f32) -> f32 {
    let _ = w;
    (h * 0.17).clamp(52.0, 110.0)
}

fn foot_band_h(w: f32, h: f32) -> f32 {
    let pad = (w * 0.014).clamp(16.0, 34.0);
    foot_row_h(w, h) + pad * 0.5 + 8.0
}

/// The rail width: the one number both the buttons and the dial agree on.
fn rail_width(width: f32) -> f32 {
    (width * 0.045).clamp(96.0, 148.0)
}

/// Landscape: a tool rail down the left, one row of keys along the bottom, the
/// chips in a row across the top right, and the viewport in everything that is
/// left. Same buttons, same actions, different geometry - so the drawing code,
/// the hit test and the readout all follow without knowing about orientation.
/// A section heading: a word at the left, no key.
fn push_section(out: &mut Vec<Button>, x: f32, y: f32, w: f32, h: f32, name: &'static str) {
    out.push(Button {
        x,
        y,
        w,
        h,
        action: Action::None,
        label: name,
        shape: 0.0,
        tint: [0.0; 4],
        icon: [0.0; 4],
        bg: -1.0,
        lpx: (h * 0.34).clamp(1.5, 2.8),
        mid: false,
    });
}

/// One row of the panel: label at the left, its value at the right.
fn push_row(out: &mut Vec<Button>, x: f32, y: f32, w: f32, h: f32, action: Action, label: &'static str) {
    out.push(Button {
        x,
        y,
        w,
        h,
        action,
        label,
        shape: 7.0,
        tint: [0.115, 0.121, 0.140, 0.99],
        icon: [0.0; 4],
        bg: 6.0,
        // Sized to the word it carries as well as to the row, so a narrow
        // column in the compact sheet cannot push a label past its edge.
        lpx: ((w * 0.92) / crate::font::width(label, 1.0).max(1.0))
            .min(h * 0.30)
            .clamp(1.4, 4.2),
        mid: false,
    });
}

fn build_buttons_landscape(width: f32, height: f32, open: bool, scene_scroll: f32, move_label: &'static str, _shot_label: &'static str, ease_label: &'static str, play_label: &'static str, playing: bool) -> Vec<Button> {
    // Same rule as build_buttons, for the same reason: a running preview has
    // no chrome whichever way the screen is turned, and the dump calls this
    // builder directly, so the rule has to live here too or the two disagree.
    if playing {
        return stop_target(width, height);
    }
    let pad = (width * 0.014).clamp(16.0, 34.0);
    let _rail = rail_width(width);
    let gap = 10.0;
    let mut out = Vec::new();

    // One row along the foot. In landscape the width is what the frame needs
    // and the height is what a rail cannot spare, so the same six keys lie in
    // a row, sized from the height there is: a 26-pixel square down the left
    // edge is a key you cannot hit with a thumb.
    let row_h = foot_row_h(width, height);
    let key_w = ((width - pad * 2.0 - gap * 5.0) / 6.0).min(row_h * 1.75);
    let row_y = height - row_h - pad * 0.5;
    let slpx = (row_h * 0.10).clamp(1.5, 2.6);
    let squares = [
        (Action::AddCube, "ADD", 2.0, [0.105, 0.111, 0.128, 0.98], [0.86, 0.89, 0.94, 1.0]),
        (Action::SetColor, "COLOR", 2.0, [0.105, 0.111, 0.128, 0.98], [0.88, 0.72, 0.42, 1.0]),
        (Action::Delete, "DEL", 5.0, [0.105, 0.111, 0.128, 0.98], [0.85, 0.52, 0.48, 1.0]),
        (Action::ResetCamera, "RESET", 5.0, [0.105, 0.111, 0.128, 0.98], [0.86, 0.89, 0.94, 1.0]),
        (Action::Demo, "DEMO", 0.0, [0.105, 0.111, 0.128, 0.98], [0.88, 0.91, 0.99, 1.0]),
    ];
    let mut x = pad;
    for (action, label, shape, tint, icon) in squares {
        out.push(Button {
            x,
            y: row_y,
            w: key_w,
            h: row_h,
            action,
            label,
            shape,
            tint,
            icon,
            bg: 6.0,
            lpx: slpx,
            mid: false,
        });
        x += key_w + gap;
    }
    out.push(Button {
        x,
        y: row_y,
        w: key_w,
        h: row_h,
        action: Action::Export,
        label: "EXPORT",
        shape: 3.0,
        tint: [0.80, 0.58, 0.22, 0.98],
        icon: [1.0, 0.97, 0.97, 1.0],
        bg: 6.0,
        lpx: slpx,
        mid: false,
    });

    push_menu_and_sheet(
        &mut out,
        width,
        height,
        open,
        scene_scroll,
        _shot_label,
        move_label,
        ease_label,
        play_label,
    );
    out
}

/// Take a copy of the scene before a change, so UNDO can put it back and any
/// redo the user had in hand is dropped.
fn remember(
    history: &mut Vec<Vec<crate::gfx::Prim>>,
    redo: &mut Vec<Vec<crate::gfx::Prim>>,
    cubes: &[crate::gfx::Prim],
) {
    history.push(cubes.to_vec());
    if history.len() > 24 {
        history.remove(0);
    }
    redo.clear();
}

/// Ray against the axis aligned box of each primitive; nearest hit wins.
fn pick(origin: Vec3, dir: Vec3, cubes: &[crate::gfx::Prim]) -> Option<usize> {
    let mut best: Option<(f32, usize)> = None;
    for (i, _prim) in cubes.iter().enumerate() {
        let (pos, _color, packed, yaw, scale) = (&_prim.pos, &_prim.color, &_prim.packed, &_prim.yaw, &_prim.scale);
        // Into the primitive's own frame, so a turned or resized object is
        // still a box test: un-rotate the ray and shrink it by the size.
        let inv = Mat3::from_rotation_y(-*yaw);
        let lo = inv * (origin - *pos);
        let ld = inv * dir;
        let half = Vec3::splat(crate::shapes::half_of(*packed) * 1.2 * scale + 0.02);
        let min = -half;
        let max = half;
        let origin = lo;
        let dir = ld;
        let mut t0 = 0.0f32;
        let mut t1 = 1.0e9f32;
        let mut hit = true;
        for axis in 0..3 {
            let d = dir[axis];
            let o = origin[axis];
            if d.abs() < 1.0e-6 {
                if o < min[axis] || o > max[axis] {
                    hit = false;
                    break;
                }
            } else {
                let inv = 1.0 / d;
                let mut ta = (min[axis] - o) * inv;
                let mut tb = (max[axis] - o) * inv;
                if ta > tb {
                    std::mem::swap(&mut ta, &mut tb);
                }
                if ta > t0 {
                    t0 = ta;
                }
                if tb < t1 {
                    t1 = tb;
                }
                if t0 > t1 {
                    hit = false;
                    break;
                }
            }
        }
        if hit && best.map(|(bt, _)| t0 < bt).unwrap_or(true) {
            best = Some((t0, i));
        }
    }
    best.map(|(_, i)| i)
}

/// Screen point to a world ray through the camera.
fn screen_ray(camera: &Camera, x: f32, y: f32, w: f32, h: f32) -> (Vec3, Vec3) {
    let aspect = (w / h).max(0.05);
    let inv = camera.view_proj(aspect).inverse();
    let ndc_x = (x / w.max(1.0)) * 2.0 - 1.0;
    let ndc_y = 1.0 - (y / h.max(1.0)) * 2.0;
    let near = inv * glam::Vec4::new(ndc_x, ndc_y, -1.0, 1.0);
    let far = inv * glam::Vec4::new(ndc_x, ndc_y, 1.0, 1.0);
    let a = near.truncate() / near.w;
    let b = far.truncate() / far.w;
    (a, (b - a).normalize())
}

/// Draws a string with the chrome's typeface.
///
/// One quad a glyph, cut from the page in `ui_font`. A quad carries a negative
/// shape id, which the UI shader reads as "sample the page": glyph edges come
/// from the coverage there, so text is smooth at any size instead of snapping
/// to a pixel grid.
fn push_text(verts: &mut Vec<f32>, text: &str, x: f32, y: f32, px: f32, color: [f32; 4]) {
    // Every run of text tells the layout guard the rectangle it fills, so two
    // runs that collide are a line in the trace instead of something to spot
    // in a picture.
    crate::layout::rect(
        text,
        x,
        y,
        crate::font::width(text, px),
        px * 7.0,
    );
    let k = crate::ui_font::scale(px);
    let mut pen = x;
    for ch in text.chars() {
        let g = crate::ui_font::glyph(ch);
        if g.w > 0 && g.h > 0 {
            let gw = g.w as f32 * k;
            let gh = g.h as f32 * k;
            let gx = pen + g.left as f32 * k;
            let gy = y + g.top as f32 * k;
            let u0 = g.x as f32 / crate::ui_font::WIDTH as f32;
            let v0 = g.y as f32 / crate::ui_font::HEIGHT as f32;
            let u1 = (g.x + g.w) as f32 / crate::ui_font::WIDTH as f32;
            let v1 = (g.y + g.h) as f32 / crate::ui_font::HEIGHT as f32;
            let (x0, y0, x1, y1) = (gx, gy, gx + gw, gy + gh);
            let quad = [
                (x0, y0, -1.0f32, -1.0f32, u0, v0),
                (x1, y0, 1.0, -1.0, u1, v0),
                (x1, y1, 1.0, 1.0, u1, v1),
                (x0, y0, -1.0, -1.0, u0, v0),
                (x1, y1, 1.0, 1.0, u1, v1),
                (x0, y1, -1.0, 1.0, u0, v1),
            ];
            for (qx, qy, lx, ly, u, v) in quad {
                verts.extend_from_slice(&[
                    qx, qy, color[0], color[1], color[2], color[3], lx, ly, -1.0, u, v,
                ]);
            }
        }
        pen += g.advance * k;
    }
}

/// The credit card for the bundled models: two small lines in the bottom-left
/// corner over a scrim sized to the text. Drawn on the screen and into an
/// exported frame, so a video carries the attribution the licence asks for.
/// The title, burned into the frame: big enough to read at a glance on a
/// phone, centred, and never off the edge. A place is one of three, not a free
/// drag, so it cannot end up half out of frame. 0 bottom, 1 middle, 2 top.
fn title_card(w: f32, h: f32, text: &str, place: u8, bottom: f32) -> Vec<f32> {
    let mut out = Vec::new();
    let text = text.trim();
    if text.is_empty() {
        return out;
    }
    // Sized from the frame height, so the same scene reads the same in every
    // export shape, then shrunk until it fits with a margin.
    let mut px = (h / 26.0).clamp(8.0, 64.0);
    let max_w = w * 0.86;
    let mut widest = crate::font::width(text, px);
    if widest > max_w {
        px = (px * max_w / widest).max(4.0);
        widest = crate::font::width(text, px);
    }
    let line_h = 7.4 * px;
    let pad = px * 0.8;
    let x0 = (w - widest) * 0.5;
    let y0 = match place {
        1 => (h - line_h) * 0.5,
        2 => (h * 0.10).max(pad),
        _ => h * bottom - line_h,
    };
    // A soft plate behind the words, so a light wall does not swallow them.
    push_rect(
        &mut out,
        x0 - pad,
        y0 - pad * 0.45,
        widest + pad * 2.0,
        line_h + pad * 0.9,
        pad * 0.5,
        [0.02, 0.03, 0.05, 0.42],
    );
    push_text(&mut out, text, x0, y0, px, [0.99, 0.99, 1.0, 0.98]);
    out
}

fn credits_card(_w: f32, h: f32) -> Vec<f32> {
    let mut out = Vec::new();
    let px = (h / 200.0).clamp(1.9, 3.4);
    let line_h = 6.2 * px;
    let pad = px * 2.6;
    let n = crate::demo::CREDITS.len() as f32;
    let widest = crate::demo::CREDITS
        .iter()
        .map(|l| crate::font::width(l, px))
        .fold(0.0f32, f32::max);
    let x0 = px * 3.2;
    let y0 = h - pad * 2.0 - line_h * n;
    push_rect(
        &mut out,
        x0 - pad,
        y0 - pad,
        widest + pad * 2.0,
        line_h * n + pad * 2.0,
        pad,
        [0.02, 0.03, 0.05, 0.42],
    );
    let mut y = y0;
    for line in crate::demo::CREDITS.iter() {
        push_text(&mut out, line, x0, y, px, [0.78, 0.82, 0.90, 0.60]);
        y += line_h;
    }
    out
}

fn push_rect(
    verts: &mut Vec<f32>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    shape: f32,
    color: [f32; 4],
) {
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let hw = w * 0.5;
    let hh = h * 0.5;
    let corners = [
        (cx - hw, cy - hh, -1.0f32, -1.0f32),
        (cx + hw, cy - hh, 1.0, -1.0),
        (cx + hw, cy + hh, 1.0, 1.0),
        (cx - hw, cy - hh, -1.0, -1.0),
        (cx + hw, cy + hh, 1.0, 1.0),
        (cx - hw, cy + hh, -1.0, 1.0),
    ];
    for (px, py, lx, ly) in corners {
        // The last two are the atlas coordinate. A shape draws from its own
        // signed distance, so its uv is never read.
        verts.extend_from_slice(&[
            px, py, color[0], color[1], color[2], color[3], lx, ly, shape, 0.0, 0.0,
        ]);
    }
}

fn push_quad(verts: &mut Vec<f32>, b: &Button, shape: f32, color: [f32; 4], inset: f32) {
    // A key's own rectangle, named by what it says.
    crate::layout::rect(
        &format!("key:{}", if b.label.is_empty() { "?" } else { b.label }),
        b.x,
        b.y,
        b.w,
        b.h,
    );
    push_rect(
        verts,
        b.x + b.w * inset * 0.5,
        b.y + b.h * inset * 0.5,
        b.w * (1.0 - inset),
        b.h * (1.0 - inset),
        shape,
        color,
    );
}

fn distance_between(m: &android_activity::input::MotionEvent) -> f32 {
    if m.pointer_count() < 2 {
        return 0.0;
    }
    let a = m.pointer_at_index(0);
    let b = m.pointer_at_index(1);
    let dx = a.x() - b.x();
    let dy = a.y() - b.y();
    (dx * dx + dy * dy).sqrt()
}

/// Two-finger spread and twist, for sizing and turning a grabbed object.
fn two_finger(m: &android_activity::input::MotionEvent) -> (f32, f32) {
    if m.pointer_count() < 2 {
        return (0.0, 0.0);
    }
    let a = m.pointer_at_index(0);
    let b = m.pointer_at_index(1);
    let dx = b.x() - a.x();
    let dy = b.y() - a.y();
    ((dx * dx + dy * dy).sqrt(), dy.atan2(dx))
}

/// Where a touch lands on the horizontal plane at height `plane_y`. This is
/// what turns a finger drag into a position on the floor.
fn plane_hit(camera: &Camera, x: f32, y: f32, w: f32, h: f32, plane_y: f32) -> Option<Vec3> {
    let (o, d) = screen_ray(camera, x, y, w, h);
    if d.y.abs() < 1.0e-4 {
        return None;
    }
    let t = (plane_y - o.y) / d.y;
    if t <= 0.0 {
        return None;
    }
    Some(o + d * t)
}

/// The panel: a sheet down the right edge, from under the title bar to the
/// bottom margin, with a margin off the frame edge.
fn panel_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let pad = (w * 0.014).clamp(16.0, 34.0);
    let bar_h = (h * 0.075).max(72.0);
    let pw = (w * 0.26).clamp(320.0, 460.0);
    let top = bar_h + pad;
    // In landscape the keys are a row along the foot, so the sheet ends above
    // it: a sheet that ran to the bottom of the screen put its last rows under
    // the toolbar, where they could be neither read nor tapped.
    let foot = if w > h * 1.15 { foot_band_h(w, h) } else { 0.0 };
    (w - pad - pw, top, pw, (h - top - pad - foot).max(120.0))
}

/// Padding inside the sheet. Nothing touches its edge.
fn panel_inner(w: f32, h: f32) -> f32 {
    let (_, _, pw, _) = panel_rect(w, h);
    (pw * 0.055).clamp(12.0, 24.0)
}

/// The header row's height.
fn panel_head_h(w: f32, h: f32) -> f32 {
    let (_, _, _, ph) = panel_rect(w, h);
    (ph * 0.050).clamp(28.0, 44.0)
}

/// A section heading's height.
fn panel_sect_h(w: f32, h: f32) -> f32 {
    let (_, _, _, ph) = panel_rect(w, h);
    (ph * 0.030).clamp(16.0, 26.0)
}

/// How tall the light block is.
fn panel_light_h(w: f32, h: f32) -> f32 {
    let (_, _, _, ph) = panel_rect(w, h);
    (ph * 0.22).clamp(64.0, 200.0)
}

/// Where the light block starts: under its heading.
fn panel_light_top(w: f32, h: f32) -> f32 {
    let (_, py, _, _) = panel_rect(w, h);
    py + panel_inner(w, h)
        + panel_head_h(w, h)
        + panel_inner(w, h) * 0.5
        + panel_sect_h(w, h)
}

/// A short screen gets two columns: twelve rows in one column stop being
/// tappable, and shrinking the type to make them fit is not an answer.
fn panel_compact(w: f32, h: f32) -> bool {
    panel_rect(w, h).3 < 520.0
}

/// A row's own height: a finger's worth whatever the sheet's height, because
/// the sheet scrolls rather than squeezing the rows flat.
fn panel_row_h(w: f32, h: f32) -> f32 {
    (panel_rect(w, h).3 * 0.055).clamp(28.0, 44.0)
}

/// The window the rows scroll inside: from under the light block to the
/// sheet's bottom padding.
fn panel_view(w: f32, h: f32) -> (f32, f32) {
    let (_, py, _, ph) = panel_rect(w, h);
    let top = py + panel_inner(w, h)
        + panel_head_h(w, h)
        + panel_inner(w, h) * 0.5
        + panel_sect_h(w, h)
        + panel_light_h(w, h);
    (top, py + ph - panel_inner(w, h))
}

/// Everything the rows need: three headings, twelve rows, two hairlines.
/// How many sections and rows the sheet builds. The builder checks its own
/// lists against these, because the scroll distance is computed from them: when
/// the row count was a stale 12, the rows added after it could not be scrolled
/// to at all and simply never appeared.
const PANEL_SECTIONS: f32 = 3.0;
const PANEL_ROWS: f32 = 23.0;

fn panel_content_h(w: f32, h: f32) -> f32 {
    panel_sect_h(w, h) * PANEL_SECTIONS + (panel_row_h(w, h) + 3.0) * PANEL_ROWS + 6.0
}

/// How far the rows can travel before the last one reaches the window's foot.
fn panel_max_scroll(w: f32, h: f32) -> f32 {
    let (top, bottom) = panel_view(w, h);
    (panel_content_h(w, h) - (bottom - top)).max(0.0)
}

/// The three-dot key in the title bar's right end: a real target, not a dot.
fn menu_key(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let bar_h = (h * 0.075).max(72.0);
    let size = (bar_h * 0.55).max(48.0);
    let edge = w * 0.06 + bar_h * 0.10;
    (w - edge - size, (bar_h - size) * 0.5, size, size)
}

/// The sun dial: a small circle under the title bar. Dragging inside it sets
/// the sun's azimuth (around) and elevation (out from the middle).
/// Whether the sheet is up this frame. The light controls live on the canvas
/// when it is down and inside the sheet when it is up, and they are read from
/// the drawing code and the hit test, so the state is set once per frame rather
/// than threaded through every geometry function.
static SHEET_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn sheet_up() -> bool {
    SHEET_OPEN.load(std::sync::atomic::Ordering::Relaxed)
}

fn dial_centre(w: f32, h: f32) -> (f32, f32, f32) {
    if w > h * 1.15 || sheet_up() {
        // Landscape: the light lives in the panel, under its heading, so the
        // scene underneath it stays clear.
        let (px, _, pw, _) = panel_rect(w, h);
        let inner = panel_inner(w, h);
        let light = panel_light_h(w, h);
        let r = (light * 0.30).min(pw * 0.15).clamp(14.0, 54.0);
        let top = panel_light_top(w, h);
        return (px + inner + r, top + light * 0.04 + r, r);
    }
    let bar_h = (h * 0.075).max(72.0);
    let r = (h * 0.055).clamp(48.0, 96.0);
    (30.0 + r, bar_h + 24.0 + r, r)
}

/// The warmth slider, to the right of the dial: cool at the left, amber at the
/// right.
fn warm_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let (cx, cy, rad) = dial_centre(w, h);
    if w > h * 1.15 || sheet_up() {
        // Under the dial, the full width of the panel.
        let (px, _, pw, _) = panel_rect(w, h);
        let inner = panel_inner(w, h);
        let light = panel_light_h(w, h);
        let height = (rad * 0.30).clamp(8.0, 16.0);
        let top = panel_light_top(w, h);
        return (
            px + inner,
            top + light - height - light * 0.05,
            pw - inner * 2.0,
            height,
        );
    }
    let x = cx + rad + 22.0;
    let width = (rad * 3.0).max(200.0);
    let height = (rad * 0.34).max(18.0);
    (x, cy - height * 0.5, width, height)
}

fn in_warm(w: f32, h: f32, x: f32, y: f32) -> bool {
    let (wx, wy, ww, wh) = warm_rect(w, h);
    // A taller target than the track itself, so a thumb can find it.
    x >= wx - 10.0 && x <= wx + ww + 10.0 && y >= wy - wh * 1.4 && y <= wy + wh * 2.4
}

fn in_dial(w: f32, h: f32, x: f32, y: f32) -> bool {
    let (cx, cy, r) = dial_centre(w, h);
    let (dx, dy) = (x - cx, y - cy);
    dx * dx + dy * dy <= r * r * 1.35
}

fn hit(buttons: &[Button], x: f32, y: f32) -> Option<Action> {
    for b in buttons {
        if b.action == Action::None {
            continue;
        }
        if x >= b.x && x <= b.x + b.w && y >= b.y && y <= b.y + b.h {
            // Named in the record, because a key that is drawn and never hit is
            // invisible in a screenshot: the picture shows a key, the log shows
            // a tap that found nothing.
            crate::trace::line(&format!(
                "tap {:.0},{:.0} -> key \"{}\" at {:.0},{:.0} {:.0}x{:.0}",
                x, y, b.label, b.x, b.y, b.w, b.h
            ));
            return Some(b.action);
        }
    }
    crate::trace::line(&format!("tap {:.0},{:.0} -> nothing", x, y));
    None
}


/// Takes the marker the home screen leaves when he taps New Project.
///
/// A file rather than an intent extra: the editor is android.app.NativeActivity
/// itself, so there is no Java activity of ours in the process to read an
/// intent and pass it on. The home screen clears this marker on every launch
/// that is not New Project, so a tap whose editor never started cannot be
/// picked up by a later Open last scene: the marker exists only for the launch
/// that followed the tap, and taking it here means one tap starts one project.
fn take_new_project(app: &AndroidApp) -> bool {
    let taken = match app.internal_data_path() {
        Some(dir) => scenes::Store::new(dir).take_new_project(),
        None => false,
    };
    if taken {
        trace::line("home screen: new project");
    }
    taken
}

/// The scene lives in the app's own files directory: no permission, and it
/// survives the app being closed.
fn scene_path(app: &AndroidApp) -> Option<std::path::PathBuf> {
    app.internal_data_path().map(|dir| dir.join("scene.txt"))
}

/// The gestures are invisible until someone knows them, and he will not read
/// notes before tapping, so the first launch says them once.
fn hint_seen(app: &AndroidApp) -> bool {
    match app.internal_data_path() {
        Some(dir) => dir.join("hint-shown").exists(),
        // If the directory is not available the file can never be written, so
        // treat the hint as already seen rather than show it on every launch.
        None => true,
    }
}

fn hint_mark(app: &AndroidApp) {
    if let Some(dir) = app.internal_data_path() {
        let _ = std::fs::write(dir.join("hint-shown"), b"1");
    }
}

/// The scene as the text that goes in a file. One writer, so the working
/// scene and a named copy can never disagree about the format.
fn scene_text(scene: &Scene) -> String {
    scene_format::write(&to_file(scene))
}

/// The scene as the file format's own type. The format crate knows nothing
/// about the renderer, so this is where glam vectors become plain numbers.
fn to_file(scene: &Scene) -> scene_format::SceneFile {
    // The scene already holds the file's own type; only the objects the
    // renderer draws live beside it, and they are the same type the file
    // holds, so this is a copy and not a mapping.
    let mut file = scene.file.clone();
    file.prims = scene.cubes.clone();
    file.old_packing = false;
    file
}

/// Whether a new project is open whose first save has not happened yet. Until
/// that save, the scene on disk belongs to the project he was working on
/// before, and must be left alone.
static NEW_PROJECT_PENDING: AtomicBool = AtomicBool::new(false);
/// The name the first save of a new project gave itself, waiting for the loop
/// to show it in the scene list.
static SAVED_AS: Mutex<Option<String>> = Mutex::new(None);
/// Set when a save was held back because the scene it would replace could not
/// be kept, so the loop can say so instead of losing it quietly.
static SAVE_HELD: AtomicBool = AtomicBool::new(false);
/// Set when a save reached the working scene but not its named copy, so the
/// scene list is one save behind until the next one puts the name there.
static SAVE_UNLISTED: AtomicBool = AtomicBool::new(false);
/// Whether the scene list is behind for that reason, so the next save that
/// lands in the list can say so to the loop.
static LIST_STALE: AtomicBool = AtomicBool::new(false);

fn save_scene(app: &AndroidApp, scene: &Scene) {
    let dir = match app.internal_data_path() {
        Some(dir) => dir,
        None => return,
    };
    let pending = NEW_PROJECT_PENDING.load(Ordering::SeqCst);
    match scenes::Store::new(dir).save(&scene_text(scene), pending) {
        scenes::Saved::Done { name, listed } => {
            if pending {
                NEW_PROJECT_PENDING.store(false, Ordering::SeqCst);
            }
            if !listed {
                // The change is in the working scene, so nothing is lost; only
                // the named copy is behind, and the next save writes the same
                // name again.
                LIST_STALE.store(true, Ordering::SeqCst);
                SAVE_UNLISTED.store(true, Ordering::SeqCst);
            } else if pending || LIST_STALE.swap(false, Ordering::SeqCst) {
                if let Some(name) = name {
                    if let Ok(mut slot) = SAVED_AS.lock() {
                        *slot = Some(name);
                    }
                }
            }
            log::info!("scene saved: {} primitives", scene.cubes.len());
        }
        scenes::Saved::Held => {
            // The scene he was working on could not be kept under a name, so
            // nothing was written: the change stays in memory and the next
            // save tries again. Saying so is the only way he finds out.
            log::error!("scene save held: the previous scene could not be kept");
            SAVE_HELD.store(true, Ordering::SeqCst);
        }
        scenes::Saved::Failed => log::error!("scene save failed"),
    }
}

/// Every scene question - which file, which name, what happens when a save
/// cannot be made safe - is answered in `scenes`, where it can be run on a
/// desktop. These are the app's thin way in.
fn scene_store(app: &AndroidApp) -> Option<scenes::Store> {
    app.internal_data_path().map(scenes::Store::new)
}

fn scene_files(app: &AndroidApp) -> Vec<String> {
    match scene_store(app) {
        Some(store) => store.files(),
        None => Vec::new(),
    }
}

fn current_name(app: &AndroidApp) -> Option<String> {
    scene_store(app)?.current()
}

fn set_current_name(app: &AndroidApp, name: &str) {
    if let Some(store) = scene_store(app) {
        store.set_current(name);
    }
}

/// A scene action he took by hand settles which scene is which: the working
/// scene is kept if nothing on disk holds it, and the new project that was
/// pending from the home screen stops being pending, because from here on the
/// scene on disk is the one he chose.
fn settle_scene(app: &AndroidApp, scene_list: &mut Vec<String>) {
    if let Some(store) = scene_store(app) {
        if let Some(kept) = store.keep() {
            trace::line(&format!("previous scene kept as {}", kept));
        }
    }
    NEW_PROJECT_PENDING.store(false, Ordering::SeqCst);
    *scene_list = scene_files(app);
}

fn save_named(app: &AndroidApp, scene: &Scene, name: &str) {
    if let Some(store) = scene_store(app) {
        if store.write_named(name, &scene_text(scene)) {
            trace::line(&format!("scene written: {}", name));
        } else {
            trace::line(&format!("scene write failed: {}", name));
        }
    }
}

fn load_named(app: &AndroidApp, name: &str) -> Option<Scene> {
    let text = scene_store(app)?.read_named(name)?;
    scene_from_text(&text)
}

/// The next free name, so nothing is ever overwritten by accident.
fn next_scene_name(app: &AndroidApp, list: &[String]) -> String {
    match scene_store(app) {
        Some(store) => store.next_name(list),
        None => String::from("SCENE 1"),
    }
}

/// Where models are read from: the app's own external files folder, which a
/// file manager or a cable can reach, so getting an .obj in needs no
/// permission and no picker.
const MAX_MODELS: usize = 8;

fn models_dir(app: &AndroidApp) -> Option<std::path::PathBuf> {
    let dir = app.external_data_path()?;
    let _ = std::fs::create_dir_all(&dir);
    Some(dir)
}

/// Every .obj in that folder, read once at startup. A file that is too big,
/// unreadable or not a mesh is skipped with a line in the trace: a bad file
/// must never leave half an object in the scene.
/// A model read from the files folder: its name, its vertices, its triangles,
/// and the base-colour image when the file carried one.
/// One primitive of an imported file: its vertices and triangles, and the
/// maps and material the file gave it.
type LoadedPart = (
    Vec<f32>,
    Vec<u16>,
    Option<(u32, u32, Vec<u8>)>,
    Option<crate::glb::Material>,
    Option<(u32, u32, Vec<u8>)>,
    Option<(u32, u32, Vec<u8>)>,
    Option<(u32, u32, Vec<u8>)>,
    Option<(u32, u32, Vec<u8>)>,
);

type LoadedModel = (String, Vec<LoadedPart>);

/// Tangents for a mesh that arrived without them, from the positions and the
/// coordinates: the same accumulation a glTF reader does when TANGENT is
/// absent. Appended to the vertex as three more floats.
fn add_tangents(verts: &mut Vec<f32>, idx: &[u16]) {
    let n = verts.len() / 11;
    let mut acc = vec![[0.0f32; 3]; n];
    for t in idx.chunks(3) {
        let (i0, i1, i2) = (t[0] as usize, t[1] as usize, t[2] as usize);
        let (p0, p1, p2) = (
            [verts[i0 * 11], verts[i0 * 11 + 1], verts[i0 * 11 + 2]],
            [verts[i1 * 11], verts[i1 * 11 + 1], verts[i1 * 11 + 2]],
            [verts[i2 * 11], verts[i2 * 11 + 1], verts[i2 * 11 + 2]],
        );
        let (w0, w1, w2) = (
            [verts[i0 * 11 + 9], verts[i0 * 11 + 10]],
            [verts[i1 * 11 + 9], verts[i1 * 11 + 10]],
            [verts[i2 * 11 + 9], verts[i2 * 11 + 10]],
        );
        let e1 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
        let e2 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
        let d1 = [w1[0] - w0[0], w1[1] - w0[1]];
        let d2 = [w2[0] - w0[0], w2[1] - w0[1]];
        let det = d1[0] * d2[1] - d2[0] * d1[1];
        if det.abs() < 1e-12 {
            continue;
        }
        let r = 1.0 / det;
        let tv = [
            (e1[0] * d2[1] - e2[0] * d1[1]) * r,
            (e1[1] * d2[1] - e2[1] * d1[1]) * r,
            (e1[2] * d2[1] - e2[2] * d1[1]) * r,
        ];
        for k in [i0, i1, i2] {
            acc[k][0] += tv[0];
            acc[k][1] += tv[1];
            acc[k][2] += tv[2];
        }
    }
    for a in acc {
        let len = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
        let s = if len > 1e-9 { 1.0 / len } else { 0.0 };
        verts.push(a[0] * s);
        verts.push(a[1] * s);
        verts.push(a[2] * s);
    }
}

/// One .glb in memory, turned into the parts the renderer wants.
fn parts_of_glb(bytes: &[u8]) -> Option<Vec<LoadedPart>> {
    let g = match std::panic::catch_unwind(|| crate::glb::parse(bytes)) {
        Ok(Ok(g)) => g,
        Ok(Err(e)) => {
            trace::line(&format!("demo model: {}", e));
            return None;
        }
        Err(_) => {
            trace::line("demo model: the reader panicked");
            return None;
        }
    };
    let mut parts: Vec<LoadedPart> = Vec::with_capacity(g.parts.len());
    for part in &g.parts {
        let mut verts = Vec::with_capacity(part.verts.len() / 8 * 14);
        for v in part.verts.chunks(8) {
            verts.extend_from_slice(&v[0..6]);
            verts.extend_from_slice(&[1.0, 1.0, 1.0]);
            verts.extend_from_slice(&v[6..8]);
        }
        add_tangents(&mut verts, &part.idx);
        let tex = part
            .image
            .as_ref()
            .and_then(|(b, _m)| crate::glb::decode_image(b, true));
        let nrm = part
            .normal
            .as_ref()
            .and_then(|(b, _m)| crate::glb::decode_image(b, false));
        let mr = part
            .mr
            .as_ref()
            .and_then(|(b, _m)| crate::glb::decode_image(b, false));
        let occl = part
            .occlusion
            .as_ref()
            .and_then(|(b, _m)| crate::glb::decode_image(b, false));
        let emis = part
            .emissive
            .as_ref()
            .and_then(|(b, _m)| crate::glb::decode_image(b, true));
        parts.push((
            verts,
            part.idx.clone(),
            tex,
            Some(part.material),
            nrm,
            mr,
            occl,
            emis,
        ));
    }
    Some(parts)
}

fn load_models(app: &AndroidApp) -> Vec<LoadedModel> {
    let mut out: Vec<LoadedModel> = Vec::new();
    let dir = match models_dir(app) {
        Some(d) => d,
        None => {
            trace::line("models: the files folder is not available");
            return out;
        }
    };
    let mut names: Vec<String> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            if ext != "obj" && ext != "glb" {
                continue;
            }
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                names.push(name.to_string());
            }
        }
    }
    names.sort();
    for name in names {
        if out.len() >= MAX_MODELS {
            trace::line(&format!(
                "models: more than {} files, the rest are ignored",
                MAX_MODELS
            ));
            break;
        }
        let path = dir.join(&name);
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if size == 0 {
            trace::line(&format!("model {}: empty, skipped", name));
            continue;
        }
        if size > crate::obj::MAX_FILE_BYTES {
            trace::line(&format!(
                "model {}: {} bytes is over the {} byte limit, skipped",
                name,
                size,
                crate::obj::MAX_FILE_BYTES
            ));
            continue;
        }
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) => {
                trace::line(&format!("model {}: cannot read it: {}", name, e));
                continue;
            }
        };
        // A .glb is read by the binary reader, which also hands back the image
        // the material names; a .obj is read by the text reader as before.
        if name.to_ascii_lowercase().ends_with(".glb") {
            match std::panic::catch_unwind(|| crate::glb::parse(&bytes)) {
                Ok(Ok(g)) => {
                    let mut parts: Vec<LoadedPart> = Vec::with_capacity(g.parts.len());
                    for part in &g.parts {
                        let mut verts = Vec::with_capacity(part.verts.len() / 8 * 14);
                        for v in part.verts.chunks(8) {
                            verts.extend_from_slice(&v[0..6]);
                            verts.extend_from_slice(&[1.0, 1.0, 1.0]);
                            verts.extend_from_slice(&v[6..8]);
                        }
                        add_tangents(&mut verts, &part.idx);
                        let tex = part
                            .image
                            .as_ref()
                            .and_then(|(b, _m)| crate::glb::decode_image(b, true));
                        let nrm = part
                            .normal
                            .as_ref()
                            .and_then(|(b, _m)| crate::glb::decode_image(b, false));
                        let mr = part
                            .mr
                            .as_ref()
                            .and_then(|(b, _m)| crate::glb::decode_image(b, false));
                        let occl = part
                            .occlusion
                            .as_ref()
                            .and_then(|(b, _m)| crate::glb::decode_image(b, false));
                        let emis = part
                            .emissive
                            .as_ref()
                            .and_then(|(b, _m)| crate::glb::decode_image(b, true));
                        parts.push((
                            verts,
                            part.idx.clone(),
                            tex,
                            Some(part.material),
                            nrm,
                            mr,
                            occl,
                            emis,
                        ));
                    }
                    trace::line(&format!(
                        "model {}: {} parts, {} triangles, {} vertices",
                        name,
                        g.parts.len(),
                        g.tris(),
                        g.verts_count()
                    ));
                    out.push((name, parts));
                }
                Ok(Err(e)) => trace::line(&format!("model {}: {}", name, e)),
                Err(_) => trace::line(&format!("model {}: the reader panicked, skipped", name)),
            }
            continue;
        }
        let text = String::from_utf8_lossy(&bytes).into_owned();
        // The reader is careful, but a file is a file: if it panics, the app
        // still has to be standing.
        match std::panic::catch_unwind(|| crate::obj::parse(&text)) {
            Ok(Ok(m)) => {
                trace::line(&format!(
                    "model {}: {} triangles, {} vertices",
                    name,
                    m.tris(),
                    m.verts.len() / 6
                ));
                out.push((
                    name,
                    vec![(m.verts, m.idx, None, None, None, None, None, None)],
                ));
            }
            Ok(Err(e)) => trace::line(&format!("model {}: {}", name, e)),
            Err(_) => trace::line(&format!("model {}: the reader panicked, skipped", name)),
        }
    }
    // The demo models ship inside the app, so they are always there and always
    // at the end of the list: the demo scene works on a phone with no files of
    // its own.
    for d in crate::demo::MODELS.iter() {
        if out.len() >= MAX_MODELS {
            break;
        }
        match parts_of_glb(d.bytes) {
            Some(parts) => {
                trace::line(&format!(
                    "demo model {}: {} parts, {} bytes",
                    d.name,
                    parts.len(),
                    d.bytes.len()
                ));
                out.push((d.name.to_string(), parts));
            }
            None => trace::line(&format!("demo model {}: skipped", d.name)),
        }
    }
    trace::line(&format!("models: {} ready", out.len()));
    out
}

/// What to say when there is no model to add. The folder is the only place
/// the app reads models from, so the message names it exactly rather than
/// telling him to look somewhere.
fn model_hint(app: &AndroidApp) -> String {
    let full = match models_dir(app) {
        Some(p) => p.display().to_string(),
        None => "/storage/emulated/0/Android/data/com.mostafa.scenestudiorust/files".to_string(),
    };
    let short = full.replace("/storage/emulated/0/", "").to_uppercase();
    // Three short lines is what fits a phone and what a person actually reads:
    // what happened, then the folder, wrapped at a slash or a dot so no line
    // has to shrink to nothing.
    let mut out = String::from("NO MODELS FOUND");
    for line in wrap_path(&short, 25) {
        out.push('\n');
        out.push_str(&line);
    }
    // The folder is not reachable from a phone's file manager, so the way in
    // has to be said here too, not only in the notes.
    out.push_str("\nCOPY THEM BY USB CABLE");
    out
}

/// Break a path into lines of about `width` characters, at a slash or a dot so
/// the break never falls in the middle of a name.
fn wrap_path(text: &str, width: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut line = String::new();
    let mut since = 0usize;
    for ch in text.chars() {
        line.push(ch);
        since += 1;
        if since >= width && (ch == '/' || ch == '.') {
            out.push(std::mem::take(&mut line));
            since = 0;
        }
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

fn load_scene(app: &AndroidApp) -> Option<Scene> {
    let dir = app.internal_data_path()?;
    let loaded = scenes::Store::new(dir).load_with_backup()?;
    match loaded.from {
        scenes::LoadSource::Working => {}
        scenes::LoadSource::Backup => {
            RESTORED_FROM.store(1, Ordering::Relaxed);
            log::warn!("scene did not parse; loaded the backup beside it");
        }
        scenes::LoadSource::Backup2 => {
            RESTORED_FROM.store(2, Ordering::Relaxed);
            log::warn!("scene and its newest backup did not parse; loaded the older backup");
        }
    }
    scene_from_text(&loaded.text)
}

/// 0 when the scene loaded as written, 1 or 2 when it came from a backup. The
/// read-out says so, because a scene that quietly comes back a save older is
/// something he needs to know, not something to hide.
static RESTORED_FROM: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

fn scene_from_text(text: &str) -> Option<Scene> {
    let mut file = match scene_format::parse(text) {
        Some(f) => f,
        None => {
            log::warn!("scene file has an unknown header, starting fresh");
            return None;
        }
    };
    if file.prims.is_empty() {
        return None;
    }
    // A version 1 file packed its shape byte differently; convert once, here,
    // so the rest of the app only ever sees the current packing.
    if file.old_packing {
        for p in &mut file.prims {
            p.packed = crate::shapes::repack_old(p.packed);
        }
        file.old_packing = false;
    }
    let cubes: Vec<crate::gfx::Prim> = file.prims.clone();
    let mut scene = Scene::empty();
    scene.file = file;
    scene.cubes = cubes;
    scene.next_color = scene.cubes.len();
    log::info!("scene loaded: {} primitives", scene.cubes.len());
    Some(scene)
}

/// The word for a shot's ease, so the key and the log say the same thing.
fn ease_name(e: u8) -> &'static str {
    match e {
        1 => "LINEAR",
        2 => "IN",
        3 => "OUT",
        _ => "SMOOTH",
    }
}

/// Where the scene is drawn: a rectangle with the export's shape, as tall as
/// the space allows, centred in what the rail and the open sheet leave free.
/// Returns (x, y, w, h) in screen pixels, top-left origin.
fn preview_box(w: f32, h: f32, aspect: u8, sheet_open: bool, playing: bool) -> (f32, f32, f32, f32) {
    // A preview runs with no chrome at all, so the frame gets the whole screen
    // rather than the space the title bar, the status bar and the rail leave.
    // Otherwise the box would sit off centre by the rail's width while he is
    // looking at the film, which is the one time there is nothing to avoid.
    let (top, bottom, left) = if playing {
        (6.0, 6.0, 6.0)
    } else {
        if w > h * 1.15 {
            // Landscape: the keys are a row along the foot, so the box gives up
            // the foot and keeps the full width.
            (
                (h * 0.075).max(72.0) + 8.0,
                foot_band_h(w, h),
                8.0,
            )
        } else {
            // Portrait: the frame fills the width, the status strip sits under
            // the title bar, and the box stops where the keys begin. A 9:16
            // frame is the shape of a phone, so there is no dead space.
            let bar = (h * 0.075).max(72.0);
            let strip = (h * 0.030).clamp(20.0, 30.0);
            (
                bar + strip + portrait_chip_band(w, h) + 14.0,
                h - portrait_keys(w, h).block_top + 8.0,
                8.0,
            )
        }
    };
    let avail_h = (h - top - bottom).max(40.0);
    let right = if sheet_open && !playing {
        // The sheet's own left edge, not a guess at it: the box must end
        // before the sheet starts, or opening controls would hide his frame.
        panel_rect(w, h).0 - 8.0
    } else {
        w - 6.0
    };
    let avail_w = (right - left).max(40.0);
    // The export's shape: 16:9, 9:16 or 1:1.
    let ratio = match aspect {
        1 => 9.0 / 16.0,
        2 => 1.0,
        _ => 16.0 / 9.0,
    };
    // As tall as the space allows, then only as wide as will fit.
    let mut bh = avail_h;
    let mut bw = bh * ratio;
    if bw > avail_w {
        bw = avail_w;
        bh = bw / ratio;
    }
    let x = left + (avail_w - bw) * 0.5;
    let y = top + (avail_h - bh) * 0.5;
    (x, y, bw, bh)
}

/// The camera `t` of the way through the clip, flying through the shots in
/// order. Each segment is the same length, and the ease it uses is the one on
/// the shot it arrives at, so adding a shot never changes how the shots before
/// it move. Fewer than two shots is no move at all.
fn shot_camera(shots: &[scene_format::Shot], t: f32) -> Option<Camera> {
    if shots.len() < 2 {
        return None;
    }
    let segments = shots.len() - 1;
    let x = t.clamp(0.0, 1.0) * segments as f32;
    let i = (x.floor() as usize).min(segments - 1);
    let local = x - i as f32;
    let a = shots[i];
    let b = shots[i + 1];
    let e = b.eased(local);
    Some(Camera {
        yaw: a.yaw + (b.yaw - a.yaw) * e,
        pitch: a.pitch + (b.pitch - a.pitch) * e,
        distance: a.distance + (b.distance - a.distance) * e,
        target: Vec3::from_array(a.target).lerp(Vec3::from_array(b.target), e),
    })
}

/// The frame size for each export shape. Landscape 1920x1080 is what earlier
/// builds always made, so it stays the default.
/// Bits per pixel per frame for each quality: what the encoder is asked for.
fn quality_bpp(q: u8) -> f32 {
    match q {
        1 => 0.13,
        2 => 0.06,
        _ => 0.24,
    }
}

/// The bitrate for a frame and a rate. Scaling with both is the point: the
/// same scene at 1080 square does not need the bandwidth of a 1080p wide one.
fn export_bitrate(width: i32, height: i32, fps: i32, quality: u8) -> i32 {
    let px = (width.max(1) as f32) * (height.max(1) as f32);
    let bps = px * (fps.max(1) as f32) * quality_bpp(quality);
    (bps as i32).clamp(2_000_000, 40_000_000)
}

/// Sixty frames a second on the two 1080 shapes, thirty on the square: the
/// phone encoder carries 1080p60 on this hardware, and the square is the one
/// shape where it does not.
fn export_fps(aspect: u8) -> i32 {
    if aspect == 2 {
        30
    } else {
        60
    }
}

fn export_size(aspect: u8) -> (i32, i32) {
    match aspect {
        1 => (1080, 1920),
        2 => (1080, 1080),
        _ => (1920, 1080),
    }
}

fn backdrop_name(b: u8) -> &'static str {
    match b {
        1 => "WARM",
        2 => "COOL",
        3 => "BLACK",
        _ => "STUDIO",
    }
}

fn quality_name(q: u8) -> &'static str {
    match q {
        1 => "MEDIUM",
        2 => "SMALL",
        _ => "HIGH",
    }
}

/// Where a title sits, in the words the log and the sheet use.
fn place_name(place: u8) -> &'static str {
    match place {
        1 => "MIDDLE",
        2 => "TOP",
        _ => "BOTTOM",
    }
}

/// What a note is telling him, which decides its colour.
///
/// Green means it worked, so nothing that did not work may use it: a save that
/// was held or a file that went somewhere less good is amber, and a failure is
/// red. Every note goes through this, so no screen can say "fine" in the colour
/// he trusts for fine.
#[derive(Clone, Copy, PartialEq)]
enum NoteKind {
    Good,
    Warn,
    Bad,
}

impl NoteKind {
    fn colour(self) -> [f32; 4] {
        match self {
            NoteKind::Good => [0.72, 0.95, 0.78, 0.97],
            NoteKind::Warn => [1.00, 0.82, 0.42, 0.97],
            NoteKind::Bad => [1.00, 0.55, 0.52, 0.97],
        }
    }
}

/// The phone's own clock, for the name a person will read.
#[repr(C)]
struct Tm {
    tm_sec: i32,
    tm_min: i32,
    tm_hour: i32,
    tm_mday: i32,
    tm_mon: i32,
    tm_year: i32,
    tm_wday: i32,
    tm_yday: i32,
    tm_isdst: i32,
    tm_gmtoff: i64,
    tm_zone: *const i8,
}

extern "C" {
    fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm;
}

/// What the export is called: what it is, and when it was made, in the phone's
/// own time zone.
///
/// A name he can read in the gallery, rather than a number that means nothing
/// to him: the file is the thing he looks for afterwards, and the moment he
/// cannot find it is the moment he decides the app is no good.
fn export_name(ext: &str) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let mut tm: Tm = unsafe { std::mem::zeroed() };
    let ok = unsafe { !localtime_r(&now, &mut tm).is_null() };
    if !ok {
        // No clock, no date: the seconds still keep two exports apart.
        return format!("Scene Studio {}.{}", now, ext);
    }
    format!(
        "Scene Studio {:04}-{:02}-{:02} {:02}-{:02}.{}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        ext
    )
}

/// What the first seconds of a launch say, in the order they are drawn.
///
/// Kept as a plain function so the words can be measured without a phone: the
/// line has to fit the narrowest screen the app runs on, and a line that runs
/// off the edge is the same as no line at all.
fn startup_lines(
    version: &str,
    path: &str,
    scene_name: &str,
    objects: usize,
    failure: &str,
) -> Vec<String> {
    // No path line: which renderer drew the frame is a note for the trace, and
    // a person reading it on a working build takes it for a fault.
    let _ = path;
    vec![
        format!("SCENE STUDIO {}", version),
        format!("SCENE {}  {} OBJECTS", scene_name, objects),
        format!("FIRST FAILURE {}", failure),
    ]
}

/// The one line a Toast carries: build, renderer path, and whether anything has
/// failed. A Toast is drawn by Android in its own window, so it is the only
/// thing on screen that a black or broken surface cannot hide.
fn toast_summary(path: &str, note: Option<&str>) -> String {
    match note {
        Some(n) => format!("Scene Studio {} {} - {}", VERSION_TEXT, path, n),
        None => format!("Scene Studio {} {} - no failure", VERSION_TEXT, path),
    }
}

/// Draws the launch line at the place and size it is meant to occupy. The
/// harness calls this same function, so a frame of it is the app's own drawing
/// and not a second implementation of the same thing.
#[allow(clippy::too_many_arguments)]
fn push_startup(
    verts: &mut Vec<f32>,
    w: f32,
    h: f32,
    px: f32,
    step: f32,
    version: &str,
    path: &str,
    scene_name: &str,
    objects: usize,
    failure: &str,
) {
    // Under the title bar, which already carries the build and the path: the
    // launch line adds what the bar cannot say, and it must not sit on top of
    // the words that are already there.
    // Under the title bar, not inside it: the bar already carries the build
    // and the path, and the plate sat on top of those words.
    let px = px.min((h / 175.0).clamp(2.0, 3.4));
    let mut y = (h * 0.075).max(72.0) + px * 2.0;
    // Clear of a camera cutout rather than centred in the safe area: the phone
    // is held either way up in landscape, so the hole is on one edge on one
    // rotation and the other edge on the other. An inset wide enough for the
    // punch hole keeps the line readable whichever way round it is.
    // Right of the tool rail, which owns the top left corner: the line says
    // what is running, it does not get to sit on the keys.
    let left = rail_width(w).max(h * 0.075) + px * 2.0;
    let lines = startup_lines(version, path, scene_name, objects, failure);
    // A plate behind the words: the line sits over the tool rail, and text on
    // top of a key is unreadable exactly when it matters.
    let widest = lines
        .iter()
        .map(|l| crate::font::width(l, px))
        .fold(0.0f32, f32::max);
    push_rect(
        verts,
        left - px * 2.0,
        y - px * 2.4,
        widest + px * 4.0,
        step * lines.len() as f32 + px * 2.0,
        4.0,
        [0.02, 0.03, 0.05, 0.82],
    );
    for text in lines {
        push_text(verts, &text, left, y, px, [0.88, 0.93, 1.0, 0.96]);
        y += step;
    }
}

fn aspect_name(aspect: u8) -> &'static str {
    match aspect {
        1 => "9:16",
        2 => "1:1",
        _ => "16:9",
    }
}

fn start_export(
    app: &AndroidApp,
    egl: &Egl,
    width: i32,
    height: i32,
    seconds: i32,
    fps: i32,
    bitrate: i32,
    track: Option<(String, f32)>,
) -> Option<ExportJob> {
    let name = export_name("mp4");
    let frames = (seconds.max(1)) * fps.max(1);

    // The gallery first: a video he cannot find is worse than no video. If
    // MediaStore refuses (old Android, no scoped storage) fall back to the
    // app's own folder so the export still lands somewhere.
    crate::mediastore::start_export_service();
    let mut job = if let Some(target) = crate::mediastore::create_video(&name) {
        ExportJob::new(
            width,
            height,
            fps,
            bitrate,
            frames,
            target.uri,
            None,
            target.fd,
            track.clone(),
            name.clone(),
        )?
    } else {
        let dir = app.external_data_path()?;
        if std::fs::create_dir_all(&dir).is_err() {
            log::error!("cannot create {}", dir.display());
            return None;
        }
        let path = dir.join(&name);
        let file = match File::create(&path) {
            Ok(f) => f,
            Err(e) => {
                log::error!("cannot create {}: {}", path.display(), e);
                return None;
            }
        };
        let fd = file.as_raw_fd();
        ExportJob::new(
            width,
            height,
            fps,
            bitrate,
            frames,
            path.to_string_lossy().to_string(),
            Some(file),
            fd,
            track,
            name.clone(),
        )?
    };

    let surface = egl.create_window_surface(job.window);
    if surface.is_null() {
        log::error!("encoder EGL surface failed");
        return None;
    }
    job.surface = surface;
    Some(job)
}

/// Which renderer is running. The GLES3 one is the good one; the GLES2 one
/// exists so a driver that refuses a GLES3 context still shows a scene.
enum Backend {
    Full(Renderer),
    Simple(crate::es2::SimpleRenderer),
}

/// How many times the backend draw has been entered, so the record can tell
/// "the renderer was never asked" from "the renderer was asked and drew nothing".
static BACKEND_DRAWS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

impl Backend {
    fn dims(&self) -> (i32, i32) {
        match self {
            Backend::Full(r) => (r.width, r.height),
            Backend::Simple(r) => (r.width, r.height),
        }
    }

    fn resize(&mut self, w: i32, h: i32) {
        match self {
            Backend::Full(r) => r.resize(w, h),
            Backend::Simple(r) => r.resize(w, h),
        }
    }

    fn draw(
        &mut self,
        cam: &Camera,
        cubes: &[crate::gfx::Prim],
        selected: Option<usize>,
        exposure: f32,
        w: i32,
        h: i32,
        sun_dir: Vec3,
        warm: f32,
        lights: &[scene_format::Light],
    ) {
        let entered = BACKEND_DRAWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if entered < 3 {
            crate::early::mark(&format!(
                "backend draw entered #{}: objects {}, size {}x{}, camera eye {:?}, view_proj determinant {:.6}",
                entered + 1,
                cubes.len(),
                w,
                h,
                cam.eye().to_array(),
                cam.view_proj(1.0).determinant(),
            ));
        }
        match self {
            Backend::Full(r) => r.draw(cam, cubes, selected, exposure, w, h, sun_dir, warm, lights),
            Backend::Simple(r) => r.draw(cam, cubes, selected, exposure, w, h, sun_dir, warm, lights),
        }
    }

    /// Hand a model read from a file to whichever renderer is running, so an
    /// imported object draws on the GLES2 path too.
    fn set_safe(&mut self, on: bool) {
        match self {
            Backend::Full(r) => r.set_safe(on),
            Backend::Simple(r) => r.set_safe(on),
        }
    }

    fn set_origin(&mut self, x: i32, y: i32, sw: i32, sh: i32) {
        match self {
            Backend::Full(r) => r.set_origin(x, y, sw, sh),
            Backend::Simple(r) => r.set_origin(x, y, sw, sh),
        }
    }

    fn set_markers(&mut self, on: bool) {
        match self {
            Backend::Full(r) => r.set_markers(on),
            // The plain-GLES2 path draws no markers, which is correct for the
            // export and harmless for the editor.
            Backend::Simple(_) => {}
        }
    }

    fn set_look(&mut self, backdrop: u8, floor: bool) {
        match self {
            Backend::Full(r) => r.set_look(backdrop, floor),
            Backend::Simple(_) => {}
        }
    }

    fn set_imported(&mut self, slot: usize, verts: &[f32], idx: &[u16]) {
        match self {
            Backend::Full(r) => r.set_imported(slot, verts, idx),
            Backend::Simple(r) => r.set_imported(slot, verts, idx),
        }
    }

    fn set_imported_parts(&mut self, slot: usize, parts: Vec<crate::gfx::PartInput>) {
        match self {
            Backend::Full(r) => r.set_imported_parts(slot, parts),
            Backend::Simple(r) => r.set_imported_parts(slot, parts),
        }
    }

    fn draw_ui(&mut self, verts: &[f32], progress: f32) {
        match self {
            Backend::Full(r) => r.draw_ui(verts, progress),
            Backend::Simple(r) => r.draw_ui(verts, progress),
        }
    }
}

/// Builds a renderer, and says which path it ended up on when that is not the
/// full one. A scene shader that will not compile or link on this driver must
/// never leave a black screen: the simple renderer does not use the new
/// samplers, so it still draws, and the reason comes back to be shown.
fn build_backend(
    gl: std::rc::Rc<glow::Context>,
    w: i32,
    h: i32,
    es3: bool,
) -> (Option<Backend>, Option<&'static str>) {
    let mut why = None;
    if es3 {
        if let Some(r) = Renderer::new(std::rc::Rc::clone(&gl), w, h) {
            trace::line("full GLES3 renderer built");
            return (Some(Backend::Full(r)), None);
        }
        trace::line("GLES3 renderer unavailable, trying the GLES2 one");
        why = Some("GLES3 SHADER DID NOT BUILD - SIMPLE PATH");
    } else {
        why = Some("NO GLES3 ON THIS DRIVER - SIMPLE PATH");
    }
    match crate::es2::SimpleRenderer::new(gl, w, h) {
        Some(r) => {
            trace::line("GLES2 renderer built");
            (Some(Backend::Simple(r)), why)
        }
        None => {
            trace::line("no renderer could be built, staying on a colour");
            (None, Some("NO RENDERER COULD BE BUILT"))
        }
    }
}

/// Adds the next model read from a file, and says what happened. Shared by the
/// MODELS chip and the picker's FROM FILE row, so the two cannot drift.
fn import_model(
    app: &AndroidApp,
    models: &[LoadedModel],
    next_model: &mut usize,
    next_material: u8,
    scene: &mut Scene,
    history: &mut Vec<Vec<crate::gfx::Prim>>,
    redo: &mut Vec<Vec<crate::gfx::Prim>>,
) -> Option<(String, NoteKind)> {
    if models.is_empty() {
        trace::line("import: no model files found");
        return Some((model_hint(app), NoteKind::Warn));
    }
    let slot = *next_model % models.len();
    *next_model = next_model.wrapping_add(1);
    remember(history, redo, &scene.cubes);
    // A model lands in front of the composition, where the eye already is;
    // the ones after it step around a small ring so they do not stack.
    let k = scene
        .cubes
        .iter()
        .filter(|p| crate::shapes::shape_of(p.packed) == crate::shapes::SHAPE_IMPORTED)
        .count();
    let front = Vec3::new(0.9, 0.7, 1.4);
    let at = if k == 0 {
        front
    } else {
        let a = 0.7 + 1.4 * (k as f32 - 1.0);
        Vec3::new(
            front.x + a.cos() * 0.55,
            0.7,
            front.z + a.sin() * 0.55,
        )
    };
    scene.add_shape(crate::shapes::pack_slot(
        crate::shapes::SHAPE_IMPORTED,
        next_material,
        slot as u8,
    ));
    if let Some(entry) = scene.cubes.last_mut() {
        entry.pos = at;
    }
    save_scene(app, scene);
    trace::line(&format!("model added: {}", models[slot].0));
    Some((format!("MODEL ADDED {}/{}", slot + 1, models.len()), NoteKind::Good))
}

/// Takes the window, and does nothing else with it.
///
/// This is not politeness, it is the order the framework needs. The Java main
/// thread hands us the window inside its own callback and then waits there
/// until this thread's event loop picks the window up. Anything that runs
/// before the first poll therefore runs with the system's main thread parked
/// inside the window callback, and if it blocks or panics the splash never
/// goes away: exactly the state the phone was found in. So the first thing the
/// app does is poll and take the window.
///
/// It deliberately does not post a colour. Drawing into the window buffer
/// before EGL has a surface on it is one more thing that could be in the way
/// of a surface attaching, and it is not needed to get the splash down: the
/// main loop posts the startup screen itself as soon as it has the window and
/// no surface, a few milliseconds later, and only in the case where the
/// surface has not arrived. On a phone where EGL works, the only thing drawn
/// into the window is GL frames.
fn take_window(app: &AndroidApp) {
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        app.poll_events(Some(Duration::from_millis(16)), |_| {});
        if app.native_window().is_some() {
            trace::line("window taken");
            crate::stage::set(crate::stage::WINDOW);
            return;
        }
        if Instant::now() >= deadline {
            trace::line("no window after four seconds");
            return;
        }
    }
}

/// Puts an EGL surface on the window, and says exactly which call failed and
/// how when it will not go on.
///
/// A surface only attaches to a window whose format the chosen config can
/// present to, so the window is asked for the format that config reports
/// (`EGL_NATIVE_VISUAL_ID`) rather than for a format guessed from a bit depth.
/// The return of that call is checked and traced: a window that refuses the
/// format is a different fault from a surface that will not attach on it.
///
/// If the surface will not attach, one fallback is tried: a context on the
/// other bit depth, with the window put in the format that context reports,
/// and the attach tried once more. When both fail the failure screen carries
/// the EGL error from the call that failed and the format it was tried on,
/// which is the fact that says which of the several ways it failed.
/// A pixel format as a screenshot can read it.
fn format_words(format: i32) -> String {
    match format {
        crate::paint::WINDOW_RGBA_8888 => String::from("32 BIT"),
        crate::paint::WINDOW_RGBX_8888 => String::from("32 BIT OPAQUE"),
        crate::paint::WINDOW_RGB_565 => String::from("16 BIT"),
        other => format!("FORMAT {}", other),
    }
}

fn attach_surface(
    egl: &mut Option<Egl>,
    window: *mut c_void,
    tried_565: &mut bool,
    format_set: &mut bool,
) -> Result<EGLSurface, Failure> {
    let mut note = String::from("NO EGL ERROR WAS LEFT BY EITHER CALL");
    // A fresh window gets an opaque buffer first: RGBX_8888 has no alpha
    // channel, so the compositor cannot blend our frames into the background.
    // If the driver refuses to attach a surface in that format, the second
    // attempt asks for the format the EGL config itself names.
    let fresh = !*format_set;
    if fresh {
        *format_set = true;
    }
    for attempt in 0..2 {
        let (visual, mode) = match egl.as_ref() {
            Some(e) => (e.visual_id(), e.mode),
            None => {
                return Err(Failure::new(
                    FAIL_NO_CONTEXT,
                    "NO EGL",
                    "no context to attach a surface to",
                ))
            }
        };
        // A driver that would not name the config's format leaves the window
        // alone: asking for format zero would be refused, and the surface is
        // still worth trying on whatever the window already is.
        // The window's geometry is set once, before any surface exists on
        // it, and never inside this retry loop: reconfiguring the buffer
        // queue under a live surface throws its buffers away and the
        // compositor shows black.
        // The window's format has to be the one the EGL config presents to:
        // eglCreateWindowSurface refuses a window in any other format with
        // EGL_BAD_MATCH. Forcing RGBX_8888 here is what stopped the SurfaceView
        // from ever getting a surface on the emulator (early.txt stops at
        // "EGL context replaced (bit depth fallback)"), so the config's own
        // native visual id is used, as it was before.
        let want = if !fresh { 0 } else { visual };
        let before = crate::paint::window_format(window);
        let set = if want == 0 {
            0
        } else {
            crate::paint::set_window_format(window, want)
        };
        let after = crate::paint::window_format(window);
        trace::line(&format!(
            "surface: GLES{} config presents to {}; window format {} -> {}; setBuffersGeometry returned {}",
            mode, visual, before, after, set
        ));
        // Short enough to read on a phone: the note has to fit a screen
        // beside the code and the step row.
        let what = if want == 0 {
            format!("WINDOW {}", format_words(after))
        } else if set != 0 {
            format!("WINDOW {}, ASKED {}, SET REFUSED", format_words(after), format_words(want))
        } else {
            format!("WINDOW {}, ASKED {}", format_words(after), format_words(want))
        };
        let e = match egl.as_ref() {
            Some(e) => e,
            None => {
                return Err(Failure::new(
                    FAIL_NO_CONTEXT,
                    "NO EGL",
                    "the context went away before the surface was tried",
                ))
            }
        };
        // Nothing left over from the context work is allowed to be the error
        // read below: the error has to belong to the call that failed.
        crate::egl::drain_errors();
        let s = e.create_window_surface(window);
        if !s.is_null() {
            crate::egl::drain_errors();
            if e.make_current(s) {
                // One frame per vsync, asked for explicitly and checked,
                // rather than trusting whatever the driver defaults to.
                let err = e.set_swap_interval(1);
                trace::line(&format!(
                    "surface attached, swap interval 1 asked, egl error {}",
                    err
                ));
                return Ok(s);
            }
            let err = crate::egl::last_error();
            note = format!(
                "EGL {} MAKING IT CURRENT, {}",
                crate::egl::error_name(err),
                what
            );
            trace::line(&format!("surface: {}", note));
            e.destroy_surface(s);
        } else {
            let err = crate::egl::last_error();
            note = format!(
                "EGL {} CREATING THE SURFACE, {}",
                crate::egl::error_name(err),
                what
            );
            trace::line(&format!("surface: {}", note));
        }
        if *tried_565 {
            break;
        }
        // One fallback, on the other bit depth.
        *tried_565 = true;
        let was_565 = visual == crate::paint::WINDOW_RGB_565;
        *egl = if was_565 { Egl::new() } else { Egl::new_565() };
        if egl.is_none() {
            return Err(Failure::new(
                FAIL_NO_CONTEXT,
                "NO EGL",
                "no context on the other bit depth to fall back to",
            ));
        }
    }
    Err(Failure::new(FAIL_SURFACE, "NO SURFACE", &note))
}

pub fn run(app: AndroidApp) {
    // Nothing below is allowed to close the app. Every step that can fail
    // records the failure, paints a colour that names it, and carries on.
    let mut fail: Option<Failure> = None;

    // Before the context, before the scene, before anything that can fail.
    take_window(&app);

    // The context, and nothing that needs one. Reading the GL function table
    // asks the driver for GL_VERSION, and that call answers nothing until a
    // context is current - which cannot happen before there is a window
    // surface. Doing it here panicked on every driver that follows the spec,
    // and the panic landed on a magenta frame with no window, no probe colour
    // and no scene. It is loaded below, the moment make-current first
    // succeeds, which is the earliest point it can be.
    let mut gl: Option<std::rc::Rc<glow::Context>> = None;
    let mut egl = match std::panic::catch_unwind(Egl::new) {
        Ok(Some(e)) => {
            trace::line(&format!("EGL ready on the GLES{} path", e.mode));
            crate::stage::set(crate::stage::CONTEXT);
            Some(e)
        }
        Ok(None) => {
            trace::line("no EGL context: staying open on a red screen");
            fail = Some(Failure::new(
                FAIL_NO_CONTEXT,
                "NO EGL",
                "eglGetDisplay, eglInitialize or eglCreateContext gave nothing back",
            ));
            None
        }
        Err(p) => {
            let note = panic_note(&p);
            trace::line(&format!("EGL setup panicked: {}", note));
            fail = Some(Failure::new(FAIL_PANIC, "PANIC EGL", &note));
            None
        }
    };

    let mut renderer: Option<Backend> = None;
    // Which drawing path is running, when it is not the full one, so the screen
    // can say so instead of leaving a black view with no explanation.
    let mut backend_note: Option<&'static str> = None;
    let mut window_surface: EGLSurface = std::ptr::null_mut();
    // Whether the one fallback to the other bit depth has been used, so the
    // two attempts cannot turn into a loop.
    let mut surface_tried_565 = false;
    // The window's buffer geometry is set once per window, before a surface
    // exists on it, and never again while one does.
    let mut surface_format_set = false;
    // The raw triangle: the smallest test of the window itself, built once.
    let mut raw: Option<crate::rawprobe::RawTriangle> = None;
    let mut raw_tried = false;
    // Which SurfaceView surface we are drawing into. A new one means the old
    // EGL surface is gone with it.
    let mut surface_gen = crate::surfaceview::generation();
    // The window the current EGL surface was created from, and the frame it was
    // created on, so the first swap can name both handles.
    let mut surface_window_ptr: *mut c_void = std::ptr::null_mut();
    // The red Canvas frame the Java side posts into the SurfaceView is left on
    // screen for two seconds before an EGL surface goes on it.
    let mut hold_until: Option<Instant> = None;
    let mut surface_created_at: u64 = 0;
    let mut identity_logged = false;
    let mut camera = Camera::new();
    // A file, a folder or a saved scene can only be trusted so far: if reading
    // the startup state panics, the app opens on an empty scene instead of
    // parking on a colour.
    let (mut scene, models, mut hint, mut current, mut scene_list) =
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            (
                load_scene(&app).unwrap_or_else(Scene::new),
                load_models(&app),
                !hint_seen(&app),
                current_name(&app),
                scene_files(&app),
            )
        })) {
            Ok(v) => v,
            Err(_) => {
                trace::line("startup state panicked: opening an empty scene");
                (Scene::new(), Vec::new(), false, None, Vec::new())
            }
        };
    // New Project from the home screen. Nothing is written here at all: the
    // new project is only given a name, and only keeps the scene it replaced,
    // at its first save. Opening one and backing out, or a tap whose editor
    // never got this far, therefore leaves the working scene, its name and the
    // scene list exactly as they were.
    if take_new_project(&app) {
        scene = Scene::new();
        current = None;
        NEW_PROJECT_PENDING.store(true, Ordering::SeqCst);
        trace::line("new project: empty until it changes, nothing written yet");
    }

    let mut export_state = ExportState::Idle;
    let mut dragging = false;
    let mut last_touch = (0.0f32, 0.0f32);
    let mut active_button: Option<Action> = None;
    let mut pinch_distance: Option<f32> = None;
    let mut buttons: Vec<Button> = Vec::new();
    let mut quit = false;
    let mut renderer_pending = false;
    let mut panic_count = 0u32;
    // A frame panicked once and is being retried with the fragile parts off.
    let mut safe_retried = false;
    // Two panics: stop drawing the scene and put the message on the screen.
    let mut stopped = false;
    let mut panic_lines: Vec<String> = Vec::new();
    // One renderer build per surface, so a failing build cannot loop.
    let mut built_surface = false;
    // Which renderer is drawing, kept as a string so the screen can say it
    // without borrowing the renderer.
    let mut path_note: &'static str = "NONE";
    // Counts every frame and remembers the last GL error, so a flicker shows
    // as a jump in the number rather than a guess.
    let mut frame_no: u64 = 0;
    // The failure is toasted once, not every frame.
    let mut failure_toasted = false;
    // The launch line is drawn for the first seconds: version, renderer path,
    // whether the scene opened, and the first thing that failed. A screenshot
    // of it answers the questions that otherwise take a day of guessing, and
    // five seconds of it on a good launch is worth that.
    // The launch line is timed from the editor's first drawn frame, not from
    // the moment the process started. He launches the app, the home screen
    // sits there, and only then does the editor open; a clock started at launch
    // has expired by the time there is anything to look at, which is exactly
    // what happened on the first phone run.
    let mut editor_first_frame: Option<Instant> = None;
    let startup_for = Duration::from_secs(12);
    // The Toast repeats for the first half minute of the editor: he has to
    // catch it with a screenshot, and a three second Toast is easy to miss.
    // A repeated Toast on a working build is a small annoyance; a missed one
    // costs another day.
    let mut toast_until: Option<Instant> = None;
    let mut next_toast = Instant::now();
    let mut last_gl_error: u32 = 0;
    // The EGL error from the last failed swap, if there was one.
    let mut egl_swap_error: i32 = 0;
    // A GL error raised by the scene pass itself, drawn in place of the scene.
    let mut scene_error: u32 = 0;
    // The full renderer can build and still fail at the first draw. When it
    // does, the simple one takes over instead of leaving a failure screen: a
    // picture at lower fidelity beats no editor at all, and the phone has been
    // living on that path for a day anyway.
    let mut want_fallback = false;
    let mut fell_back_scene = false;
    let mut tried_safe = false;
    // The read-out is pushed to the Android view about four times a second.
    let mut next_readout = Instant::now();
    let mut device_line = String::new();
    let mut selected: Option<usize> = None;
    let mut tap_start: Option<(f32, f32)> = None;
    let mut tap_moved = 0.0f32;
    let mut next_shape: u8 = crate::shapes::SHAPE_CUBE;
    let mut next_material: u8 = 0;
    // Models in the files folder, and which one the next tap adds.
    let mut next_model: usize = 0;
    let mut models_uploaded = false;
    let imported_prims = scene
        .cubes
        .iter()
        .filter(|p| crate::shapes::shape_of(p.packed) == crate::shapes::SHAPE_IMPORTED)
        .count();
    if imported_prims > 0 {
        trace::line(&format!(
            "scene: {} imported objects, {} model files available",
            imported_prims,
            models.len()
        ));
    }
    let mut history: Vec<Vec<crate::gfx::Prim>> = Vec::new();
    // Redo is the same machinery backwards: undo moves a state here, and any
    // new change clears it, because the future it led to no longer exists.
    let mut redo: Vec<Vec<crate::gfx::Prim>> = Vec::new();
    // The primitive a finger grabbed, the height it is dragged on, and where
    // on it the finger landed, so it does not jump to the finger.
    let mut grab: Option<usize> = None;
    // When the preview playback started, so the viewport can show the clip at
    // the same point the export would be at.
    let mut play_clock: Option<Instant> = None;
    let mut grab_plane = 0.0f32;
    let mut grab_offset = Vec3::ZERO;
    let mut grab_dirty = false;
    let mut obj_pinch: Option<(f32, f32)> = None;
    // A still is captured at the end of the frame that was already drawn, so
    // what he gets is the frame he was looking at.
    let mut still_wanted = false;
    let mut note: Option<(Instant, String, NoteKind)> = None;
    // The credits card is shown when the demo scene is opened, and a tap
    // anywhere dismisses it.
    let mut demo_card = false;
    let mut dial_drag = false;
    let mut panel_drag = false;
    let mut warm_drag = false;
    // The scene list and the object picker: whether they are up.
    let mut scenes_open = false;
    let mut objects_open = false;
    // When to try the window surface again, and when to repaint a failure
    // colour with no GL. Both are rate limits, not deadlines.
    let mut next_surface_try = Instant::now();
    // The first startup paint waits a moment, so a surface that attaches
    // straight away never has the buffer queue taken from under it.
    let mut next_paint_try = Instant::now() + Duration::from_millis(300);
    // The failure screen is a still image, so it is painted a few times a
    // second rather than sixty, and the last one stays on screen in between.
    let mut next_failure_paint = Instant::now();

    trace::line("entering the main loop");

    while !quit {
        let mut created = false;
        let mut destroyed = false;
        app.poll_events(Some(Duration::from_millis(4)), |event| {
            if let PollEvent::Main(ev) = event {
                match ev {
                    MainEvent::InitWindow { .. } => created = true,
                    MainEvent::TerminateWindow { .. } => destroyed = true,
                    MainEvent::Destroy => quit = true,
                    _ => {}
                }
            }
        });

        // The first save of a new project is the one that makes room for it and
        // names it, on the disk side. The name comes back here so the scene
        // list and the highlighted row agree with what was written, and a held
        // save says so on screen rather than losing the change quietly.
        if let Ok(mut slot) = SAVED_AS.lock() {
            if let Some(name) = slot.take() {
                current = Some(name);
                scene_list = scene_files(&app);
            }
        }
        if SAVE_UNLISTED.swap(false, Ordering::SeqCst) {
            note = Some((
                Instant::now(),
                String::from("SAVED, BUT THE SCENE LIST IS ONE STEP BEHIND\nIT CATCHES UP ON THE NEXT CHANGE"),
                NoteKind::Warn,
            ));
        }
        if SAVE_HELD.swap(false, Ordering::SeqCst) {
            note = Some((
                Instant::now(),
                String::from("COULD NOT KEEP THE LAST SCENE\nNOTHING SAVED YET"),
                NoteKind::Bad,
            ));
        }

        // The window can arrive without the event, because first_light has
        // already taken it, and a resize replaces it, so this looks at the
        // window itself rather than trusting the event to have been seen.
        if created {
            trace::line("window created");
        }

        // Whether this pass is going to try the surface. Painting and
        // attaching must not touch the window in the same pass, and a paint
        // must not sit just before an attach either: the whole point of the
        // change is that a surface is never asked to attach to a buffer queue
        // the app has just been writing to. So a paint pushes the next attempt
        // out by PAINT_HOLD, and an attempt in the pass means no paint in it.
        // Painting and attaching are decided together for this pass, so a
        // paint cannot be followed by an attach in the same iteration: a
        // queue locked by paint and then attached by EGL is a queue neither
        // of them expects.
        // The SurfaceView can hand over a new window at any moment. A different
        // generation means the surface under the one we hold has gone, so it is
        // released and a fresh EGL surface is put on the new window.
        let gen_now = crate::surfaceview::generation();
        if gen_now != surface_gen {
            surface_gen = gen_now;
            if !window_surface.is_null() {
                if let Some(e) = &egl {
                    e.release_current();
                    e.destroy_surface(window_surface);
                }
                window_surface = std::ptr::null_mut();
                surface_format_set = false;
                surface_tried_565 = false;
                renderer = None;
                built_surface = false;
                renderer_pending = true;
                crate::early::mark("surfaceview: generation changed, EGL surface rebuilt");
            } else {
                crate::early::mark("surfaceview: generation changed, no EGL surface yet");
            }
            if crate::surfaceview::window().is_some() {
                hold_until = Some(Instant::now() + Duration::from_millis(2000));
                crate::early::mark(
                    "surface handed over: the red Canvas frame stays up for 2 seconds before GL",
                );
            }
            created = true;
        }
        // Nothing is painted into the activity's own window any more: the
        // editor has one producer on one layer, the SurfaceView. That window
        // is left to the framework.
        let want_paint = false;
        let holding = match hold_until {
            Some(t) => {
                if Instant::now() >= t {
                    hold_until = None;
                    false
                } else {
                    true
                }
            }
            None => false,
        };
        let attaching = (created
            || (window_surface.is_null() && Instant::now() >= next_surface_try))
            && !destroyed
            && !want_paint
            && !holding;

        // Keeps the screen alive while there is no GL surface: the system
        // splash only comes down when the app posts a frame, so if EGL has not
        // put a surface on the window, post the startup screen - or the
        // failure screen - straight into the buffer ourselves. It runs only
        // while `window_surface` is null, so it can never take the buffer
        // queue away from a surface, and on a phone where EGL works the
        // surface is attached long before this is due.
        if want_paint && !attaching {
            if let Some(window) = app.native_window() {
                let now = Instant::now();
                next_paint_try = now + Duration::from_millis(250);
                next_surface_try = now + PAINT_HOLD;
                let posted = crate::paint::report(
                    window.ptr().as_ptr() as *mut c_void,
                    crate::stage::get(),
                    crate::stage::TOTAL,
                    fail.as_ref(),
                );
                if !posted {
                    trace::line("could not post a screen into the window");
                }
            }
        }
        if attaching {
            // A surface is never replaced silently: the one being held is
            // released and destroyed first, whatever brought us here.
            if let Some(e) = &egl {
                if !window_surface.is_null() {
                    e.release_current();
                    e.destroy_surface(window_surface);
                    window_surface = std::ptr::null_mut();
                    trace::line("old surface destroyed before attaching a new one");
                }
            }
            if egl.is_some() {
                next_surface_try = Instant::now() + Duration::from_millis(300);
                // Only the SurfaceView's window. The activity's own window is
                // never given an EGL surface: it has been the one thing on this
                // phone that has never shown a frame.
                match crate::surfaceview::window() {
                    Some(ptr) => {
                        let context_before = egl.as_ref().map(|e| e.context as usize);
                        let (s, why) = match attach_surface(
                                &mut egl,
                                ptr,
                                &mut surface_tried_565,
                                &mut surface_format_set,
                            ) {
                            Ok(s) => (s, None),
                            Err(f) => (std::ptr::null_mut(), Some(f)),
                        };
                        // The bit-depth fallback builds a whole new Egl, and
                        // with it a new context: every GL object the old one
                        // held is gone, so the function table is dropped and
                        // loaded again on the new context.
                        if egl.as_ref().map(|e| e.context as usize) != context_before {
                            gl = None;
                            crate::early::mark(
                                "EGL context replaced (bit depth fallback): GL table dropped and reloaded",
                            );
                        }
                        if s.is_null() {
                            let why = why.unwrap_or_else(|| {
                                Failure::new(FAIL_SURFACE, "NO SURFACE", "no surface and no error")
                            });
                            trace::line(&format!("surface: {} - {}", why.code, why.note));
                            fail = Some(why);
                        } else {
                            window_surface = s;
                            // The window this surface was created from, kept so
                            // the first swap can name both handles rather than
                            // compare a variable with itself.
                            surface_window_ptr = ptr;
                            surface_created_at = frame_no;
                            let (w, h) = match egl.as_ref() {
                                Some(e) => e.surface_size(s),
                                None => (1, 1),
                            };
                            trace::line(&format!("surface ready {}x{}", w, h));
                            {
                                // Which surface is this, and is it the one the
                                // loop swaps? A swap into a surface nobody
                                // composites returns success and shows nothing.
                                let egl_size = egl.as_ref().map(|e| e.surface_size(s));
                                let stype = egl.as_ref().map(|e| e.surface_type()).unwrap_or(-1);
                                crate::early::mark(&format!(
                                    "surface created: egl surface {:#x} from window {:#x}, egl size {:?}, window {}x{} format {}, config surface type {:#06x} (window bit {})",
                                    s as usize,
                                    ptr as usize,
                                    egl_size,
                                    crate::paint::window_width(ptr),
                                    crate::paint::window_height(ptr),
                                    crate::paint::window_format(ptr),
                                    stype,
                                    (stype & 0x0004) != 0,
                                ));
                            }
                            // A context is current for the first time here, so
                            // this is the first moment the GL function table
                            // can be read at all.
                            if gl.is_none() {
                                match std::panic::catch_unwind(|| egl::load_gl()) {
                                    Ok(g) => {
                                        trace::line("GL function table loaded");
                                        gl = Some(std::rc::Rc::new(g));
                                    }
                                    Err(p) => {
                                        let note = panic_note(&p);
                                        trace::line(&format!(
                                            "loading the GL function table panicked: {}",
                                            note
                                        ));
                                        fail = Some(Failure::new(
                                            FAIL_PANIC,
                                            "PANIC GL LOAD",
                                            &note,
                                        ));
                                    }
                                }
                            }
                            // A wide frame keeps the same vertical field of
                            // view, so the same distance reads as a diorama in
                            // a large room. Come in closer on a landscape
                            // screen and the scene fills the frame.
                            if w as f32 > h as f32 * 1.15 && camera.distance > 5.2 {
                                camera.distance = 5.2;
                            }
                            crate::stage::set(crate::stage::SURFACE);
                            if let Some(gl) = &gl {
                                let info = unsafe {
                                    format!(
                                        "GL_VERSION {} | RENDERER {} | GLSL {}",
                                        gl.get_parameter_string(glow::VERSION),
                                        gl.get_parameter_string(glow::RENDERER),
                                        gl.get_parameter_string(glow::SHADING_LANGUAGE_VERSION)
                                    )
                                };
                                trace::line(&info);
                            }
                            match &mut renderer {
                                Some(r) => r.resize(w, h),
                                None => {
                                    // The renderer is built after the probe
                                    // colour has been on screen for a moment,
                                    // so a screenshot taken straight after
                                    // opening tells us whether the context is
                                    // good even if the next step kills it.
                                    renderer_pending = true;
                                    built_surface = false;
                                }
                            }
                            // What the move key says about the selection: MOVE
                            // when it has no end pose, MOVING while he is
                            // placing one, MOVES once it has one.
                            // How many shots the clip has, on the key that
                            // adds one: he can count his shots without
                            // exporting. The ease key says the last shot's
                            // ease in the same words the log uses.
                            let shot_label: &'static str = match scene.file.shots.len() {
                                0 => "0 SHOTS",
                                1 => "1 SHOT",
                                2 => "2 SHOTS",
                                3 => "3 SHOTS",
                                4 => "4 SHOTS",
                                5 => "5 SHOTS",
                                6 => "6 SHOTS",
                                7 => "7 SHOTS",
                                8 => "8 SHOTS",
                                _ => "9+ SHOTS",
                            };
                            let ease_label: &'static str =
                                match scene.file.shots.last().map(|s| s.ease) {
                                    None => "EASE",
                                    Some(e) => ease_name(e),
                                };
                            let move_label: &'static str = match selected.and_then(|i| scene.cubes.get(i)) {
                                None => "MOVE",
                                Some(p) => match (p.anim.is_some(), scene.move_mode) {
                                    (_, true) => "MOVING",
                                    (true, false) => "MOVES",
                                    (false, false) => "MOVE",
                                },
                            };
                            SHEET_OPEN.store(scene.menu_open, std::sync::atomic::Ordering::Relaxed);
                            buttons = build_buttons(
                                w as f32,
                                h as f32,
                                scene.menu_open,
                                scene.panel_scroll,
                                move_label,
                                shot_label,
                                ease_label,
                                if scene.playing { "STOP" } else { "PLAY" },
                                scene.playing,
                            );
                        }
                    }
                    None => {
                        // No SurfaceView surface yet. Nothing is drawn into the
                        // activity's own window, so the loop simply waits for
                        // the view to hand one over.
                        if !identity_logged {
                            identity_logged = true;
                            crate::early::mark(
                                "waiting for the SurfaceView surface: no EGL surface is put on the activity window",
                            );
                        }
                        trace::line("no SurfaceView surface yet");
                    }
                }
            }
        }

        if destroyed {
            trace::line("window destroyed, releasing the surface");
            if let Some(e) = &egl {
                e.release_current();
                if !window_surface.is_null() {
                    e.destroy_surface(window_surface);
                }
            }
            window_surface = std::ptr::null_mut();
            surface_tried_565 = false;
            surface_format_set = false;
        }

        // The read-out goes up every pass, whatever else is happening: it is
        // the one thing that must keep reporting when nothing draws.
        if Instant::now() >= next_readout {
            next_readout = Instant::now() + Duration::from_millis(250);
            // The read-out is a diagnostic, not furniture: it shows for the
            // first few seconds of a launch, and after that only when
            // something has actually gone wrong. An empty string hides it.
            let failing = last_gl_error != 0
                || egl_swap_error != 0
                || scene_error != 0
                || !matches!(path_note, "GLES3");
            let restored = RESTORED_FROM.load(Ordering::Relaxed);
            let text = if failing || frame_no < 240 || (restored != 0 && frame_no < 1800) {
                let mut text = String::new();
                if restored != 0 {
                    text.push_str(&format!(
                        "RESTORED FROM {} (scene.txt did not read as a scene)\n",
                        if restored == 1 { "scene.txt.bak" } else { "scene.txt.bak2" }
                    ));
                }
                text.push_str(&readout_text(
                    &gl,
                    &egl,
                    window_surface,
                    frame_no,
                    last_gl_error,
                    egl_swap_error,
                ));
                text
            } else {
                String::new()
            };
            crate::readout::push(&text);
        }

        let frame = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // ---- input
        if let Ok(mut iter) = app.input_events_iter() {
            while iter.next(|event| {
                if let InputEvent::MotionEvent(m) = event {
                    match m.action() {
                        MotionAction::Down => {
                            if demo_card {
                                demo_card = false;
                                trace::line("demo credits dismissed");
                            } else if hint {
                                hint = false;
                                hint_mark(&app);
                                trace::line("first-run hint dismissed");
                                return InputStatus::Handled;
                            }
                            if objects_open {
                                if m.pointer_count() > 0 {
                                    let p = m.pointer_at_index(0);
                                    let (x, y) = (p.x(), p.y());
                                    let (sw, sh) = match renderer.as_ref() {
                                        Some(r) => {
                                            let (a, b) = r.dims();
                                            (a as f32, b as f32)
                                        }
                                        None => (0.0, 0.0),
                                    };
                                    let ui = objects_ui(sw, sh);
                                    let mut added = false;
                                    for (slot, rect) in ui.slots.iter() {
                                        if inside(*rect, x, y) {
                                            remember(&mut history, &mut redo, &scene.cubes);
                                            let colour = scene.next_color;
                                            scene.add_library(*slot, colour);
                                            save_scene(&app, &scene);
                                            trace::line(&format!(
                                                "object added: {}",
                                                crate::shapes::library_name(*slot)
                                            ));
                                            added = true;
                                            break;
                                        }
                                    }
                                    if !added && inside(ui.from_file, x, y) {
                                        note = import_model(
                                            &app,
                                            &models,
                                            &mut next_model,
                                            next_material,
                                            &mut scene,
                                            &mut history,
                                            &mut redo,
                                        )
                                        .map(|(t, k)| (Instant::now(), t, k));
                                    }
                                    objects_open = false;
                                    return InputStatus::Handled;
                                }
                            }
                            if scenes_open {
                                if m.pointer_count() > 0 {
                                    let p = m.pointer_at_index(0);
                                    let (x, y) = (p.x(), p.y());
                                    let (sw, sh) = match renderer.as_ref() {
                                        Some(r) => {
                                            let (a, b) = r.dims();
                                            (a as f32, b as f32)
                                        }
                                        None => (0.0, 0.0),
                                    };
                                    let ui = scene_ui(sw, sh, &scene_list);
                                    let mut opened = false;
                                    for (name, rect) in ui.rows.iter() {
                                        if inside(*rect, x, y) {
                                            // Opening a scene by hand settles
                                            // which scene is which: whatever
                                            // the working scene holds that no
                                            // file holds is kept first.
                                            settle_scene(&app, &mut scene_list);
                                            if let Some(loaded) = load_named(&app, name) {
                                                scene = loaded;
                                                current = Some(name.clone());
                                                set_current_name(&app, name);
                                                selected = None;
                                                history.clear();
                                                redo.clear();
                                                save_scene(&app, &scene);
                                                trace::line(&format!("scene opened: {}", name));
                                            }
                                            opened = true;
                                            break;
                                        }
                                    }
                                    if !opened && inside(ui.actions[0].1, x, y) {
                                        // A new scene replaces the working
                                        // one, so the working one is kept first
                                        // if it was never given a name. The new
                                        // name is taken after that, so it cannot
                                        // land on the name just used.
                                        settle_scene(&app, &mut scene_list);
                                        let name = next_scene_name(&app, &scene_list);
                                        scene = Scene::empty();
                                        current = Some(name.clone());
                                        set_current_name(&app, &name);
                                        save_named(&app, &scene, &name);
                                        save_scene(&app, &scene);
                                        scene_list = scene_files(&app);
                                        selected = None;
                                        history.clear();
                                        redo.clear();
                                        trace::line(&format!("scene new: {}", name));
                                    } else if !opened && inside(ui.actions[1].1, x, y) {
                                        // Duplicating writes the working scene
                                        // to a name of its own, which is the
                                        // same promise kept: no pending new
                                        // project may rename it afterwards.
                                        NEW_PROJECT_PENDING.store(false, Ordering::SeqCst);
                                        let name = next_scene_name(&app, &scene_list);
                                        save_named(&app, &scene, &name);
                                        current = Some(name.clone());
                                        set_current_name(&app, &name);
                                        scene_list = scene_files(&app);
                                        trace::line(&format!("scene duplicated: {}", name));
                                    }
                                }
                                scenes_open = false;
                                return InputStatus::Handled;
                            }
                            if m.pointer_count() > 0 {
                                let p = m.pointer_at_index(0);
                                last_touch = (p.x(), p.y());
                                // A touch clears a note: it has been read, or
                                // he is getting on with something else, and
                                // either way it should not wait out its time.
                                if note.is_some() {
                                    note = None;
                                }
                                tap_start = Some(last_touch);
                                tap_moved = 0.0;
                                let (sw, sh) = match renderer.as_ref() {
                                    Some(r) => {
                                        let (a, b) = r.dims();
                                        (a as f32, b as f32)
                                    }
                                    None => (0.0, 0.0),
                                };
                                dial_drag = sw > 0.0
                                    && !in_warm(sw, sh, last_touch.0, last_touch.1)
                                    && in_dial(sw, sh, last_touch.0, last_touch.1);
                                warm_drag = sw > 0.0
                                    && in_warm(sw, sh, last_touch.0, last_touch.1);
                                // A finger on the sheet scrolls its rows; it
                                // does not orbit the scene underneath.
                                panel_drag = scene.menu_open && {
                                    let (px, py, pw, ph) = panel_rect(sw, sh);
                                    last_touch.0 >= px
                                        && last_touch.0 <= px + pw
                                        && last_touch.1 >= py
                                        && last_touch.1 <= py + ph
                                };
                                active_button = if dial_drag || warm_drag {
                                    None
                                } else {
                                    hit(&buttons, last_touch.0, last_touch.1)
                                };
                                // A finger on an object takes hold of it; a
                                // finger on empty space orbits the camera.
                                grab = None;
                                grab_dirty = false;
                                obj_pinch = None;
                                if active_button.is_none() {
                                    if let Some(r) = renderer.as_ref() {
                                        let (dw, dh) = r.dims();
                                        let (o, d) = screen_ray(
                                            &camera,
                                            last_touch.0,
                                            last_touch.1,
                                            dw as f32,
                                            dh as f32,
                                        );
                                        if let Some(i) = pick(o, d, &scene.cubes) {
                                            let pos = scene.cubes[i].pos;
                                            grab_plane = pos.y;
                                            grab = Some(i);
                                            grab_offset = pos
                                                - plane_hit(
                                                    &camera,
                                                    last_touch.0,
                                                    last_touch.1,
                                                    dw as f32,
                                                    dh as f32,
                                                    grab_plane,
                                                )
                                                .unwrap_or(pos);
                                        }
                                    }
                                }
                                dragging = active_button.is_none()
                                    && grab.is_none()
                                    && !dial_drag
                                    && !warm_drag
                                    && !panel_drag;
                            }
                            pinch_distance = None;
                        }
                        MotionAction::PointerDown => {
                            pinch_distance = Some(distance_between(m));
                            if grab.is_some() {
                                obj_pinch = Some(two_finger(m));
                            }
                        }
                        MotionAction::Move => {
                            if warm_drag && m.pointer_count() > 0 {
                                let p = m.pointer_at_index(0);
                                if let Some(r) = renderer.as_ref() {
                                    let (dw, dh) = r.dims();
                                    let (wx, _, ww, _) = warm_rect(dw as f32, dh as f32);
                                    scene.file.sun_warm =
                                        ((p.x() - wx) / ww.max(1.0)).clamp(0.0, 1.0);
                                }
                                tap_moved += 40.0;
                            } else if panel_drag && m.pointer_count() > 0 {
                                let p = m.pointer_at_index(0);
                                let dy = p.y() - last_touch.1;
                                if let Some(r) = renderer.as_ref() {
                                    let (dw, dh) = r.dims();
                                    scene.panel_scroll = (scene.panel_scroll - dy).clamp(
                                        0.0,
                                        panel_max_scroll(dw as f32, dh as f32),
                                    );
                                }
                                tap_moved += dy.abs();
                                last_touch = (p.x(), p.y());
                            } else if dial_drag && m.pointer_count() > 0 {
                                let p = m.pointer_at_index(0);
                                if let Some(r) = renderer.as_ref() {
                                    let (dw, dh) = r.dims();
                                    let (cx, cy, rad) = dial_centre(dw as f32, dh as f32);
                                    let (dx, dy) = (p.x() - cx, cy - p.y());
                                    let len = (dx * dx + dy * dy).sqrt().max(1.0);
                                    let reach = (len / rad).clamp(0.0, 1.0);
                                    // Around the dial is the azimuth; distance
                                    // from the middle is the height.
                                    scene.file.sun_az = dy.atan2(dx);
                                    scene.file.sun_el = (reach * 1.35).clamp(0.10, 1.35);
                                }
                                tap_moved += 40.0;
                            } else if m.pointer_count() >= 2 && grab.is_some() {
                                // Two fingers on a grabbed object: pinch sizes
                                // it, twist turns it.
                                let (dist, ang) = two_finger(m);
                                if let Some((pd, pa)) = obj_pinch {
                                    if dist > 1.0 && pd > 1.0 {
                                        let i = grab.unwrap();
                                        if !grab_dirty {
                                            remember(&mut history, &mut redo, &scene.cubes);
                                            grab_dirty = true;
                                        }
                                        if let Some(entry) = scene.cubes.get_mut(i) {
                                            let s = (dist / pd).clamp(0.6, 1.7);
                                            entry.scale = (entry.scale * s).clamp(0.25, 4.0);
                                            let mut turn = ang - pa;
                                            while turn > std::f32::consts::PI {
                                                turn -= std::f32::consts::TAU;
                                            }
                                            while turn < -std::f32::consts::PI {
                                                turn += std::f32::consts::TAU;
                                            }
                                            entry.yaw += turn;
                                        }
                                    }
                                }
                                obj_pinch = Some((dist, ang));
                            } else if m.pointer_count() >= 2 {
                                let d = distance_between(m);
                                if let Some(prev) = pinch_distance {
                                    if d > 1.0 && prev > 1.0 {
                                        camera.distance =
                                            (camera.distance * prev / d).clamp(2.5, 40.0);
                                    }
                                }
                                pinch_distance = Some(d);
                            } else if grab.is_some() && m.pointer_count() > 0 {
                                // One finger on a grabbed object: slide it
                                // across the floor it is standing on.
                                let p = m.pointer_at_index(0);
                                let (x, y) = (p.x(), p.y());
                                if let Some(r) = renderer.as_ref() {
                                    let (dw, dh) = r.dims();
                                    if let Some(hit) = plane_hit(
                                        &camera,
                                        x,
                                        y,
                                        dw as f32,
                                        dh as f32,
                                        grab_plane,
                                    ) {
                                        let i = grab.unwrap();
                                        let mut moved = false;
                                        if let Some(entry) = scene.cubes.get_mut(i) {
                                            let target = hit + grab_offset;
                                            let step = Vec3::new(target.x, entry.pos.y, target.z);
                                            if scene.move_mode {
                                                // Where it ends up, not where
                                                // it stands: the object keeps
                                                // its start pose underneath.
                                                let here = entry.anim.map(|a| a.to).unwrap_or(entry.pos);
                                                moved = step.distance(here) > 1.0e-4;
                                                if moved {
                                                    entry.anim = Some(crate::gfx::Anim {
                                                        to: step,
                                                        yaw: entry.yaw,
                                                    });
                                                }
                                            } else {
                                                moved = step.distance(entry.pos) > 1.0e-4;
                                                if moved {
                                                    entry.pos = step;
                                                }
                                            }
                                        }
                                        if moved && !grab_dirty {
                                            remember(&mut history, &mut redo, &scene.cubes);
                                            grab_dirty = true;
                                        }
                                    }
                                }
                                tap_moved += 40.0;
                                last_touch = (x, y);
                            } else if dragging && m.pointer_count() > 0 {
                                let p = m.pointer_at_index(0);
                                let (x, y) = (p.x(), p.y());
                                let dx = x - last_touch.0;
                                let dy = y - last_touch.1;
                                camera.yaw -= dx * 0.006;
                                camera.pitch = (camera.pitch + dy * 0.005).clamp(-0.35, 1.45);
                                tap_moved += dx.abs() + dy.abs();
                                last_touch = (x, y);
                            }
                        }
                        MotionAction::Up => {
                            if let Some(action) = active_button {
                                if m.pointer_count() > 0 {
                                    let p = m.pointer_at_index(0);
                                    if hit(&buttons, p.x(), p.y()) == Some(action) {
                                        match action {
                                            Action::AddCube => {
                                                remember(&mut history, &mut redo, &scene.cubes);
                                                scene.add_shape(crate::shapes::pack(
                                                    next_shape,
                                                    next_material,
                                                ));
                                                save_scene(&app, &scene);
                                                trace::line("primitive added");
                                            }
                                            Action::Import => {
                                                note = import_model(
                                                    &app,
                                                    &models,
                                                    &mut next_model,
                                                    next_material,
                                                    &mut scene,
                                                    &mut history,
                                                    &mut redo,
                                                )
                                                .map(|(t, k)| (Instant::now(), t, k));
                                            }
                                            Action::SetColor => {
                                                if let Some(i) = selected {
                                                    remember(&mut history, &mut redo, &scene.cubes);
                                                    if let Some(entry) = scene.cubes.get_mut(i) {
                                                        let next = (i + 1) % PALETTE.len();
                                                        let c = PALETTE[next];
                                                        entry.color = Vec3::new(c[0], c[1], c[2]);
                                                        save_scene(&app, &scene);
                                                        trace::line("colour changed");
                                                    }
                                                } else {
                                                    trace::line("nothing selected for colour");
                                                }
                                            }
                                            Action::Delete => {
                                                if let Some(i) = selected {
                                                    if i < scene.cubes.len() {
                                                        remember(&mut history, &mut redo, &scene.cubes);
                                                        scene.cubes.remove(i);
                                                        selected = None;
                                                        save_scene(&app, &scene);
                                                        trace::line("primitive deleted");
                                                    }
                                                } else {
                                                    trace::line("nothing selected to delete");
                                                }
                                            }
                                            Action::Shape => {
                                                let count = crate::shapes::SHAPE_COUNT as u8;
                                                match selected {
                                                    Some(i) => {
                                                        remember(&mut history, &mut redo, &scene.cubes);
                                                        if let Some(entry) = scene.cubes.get_mut(i)
                                                        {
                                                            let mat =
                                                                crate::shapes::material_of(entry.packed);
                                                            let next = (crate::shapes::shape_of(
                                                                entry.packed,
                                                            ) + 1)
                                                                % count;
                                                            entry.packed =
                                                                crate::shapes::pack(next, mat);
                                                            save_scene(&app, &scene);
                                                            trace::line("shape changed");
                                                        }
                                                    }
                                                    None => {
                                                        next_shape = (next_shape + 1) % count;
                                                        trace::line(&format!(
                                                            "new primitives are shape {}",
                                                            next_shape
                                                        ));
                                                    }
                                                }
                                            }
                                            Action::Material => {
                                                match selected {
                                                    Some(i) => {
                                                        remember(&mut history, &mut redo, &scene.cubes);
                                                        if let Some(entry) = scene.cubes.get_mut(i)
                                                        {
                                                            let shape = crate::shapes::shape_of(
                                                                entry.packed,
                                                            );
                                                            let next =
                                                                (crate::shapes::material_of(entry.packed)
                                                                    + 1)
                                                                    % 4;
                                                            entry.packed =
                                                                crate::shapes::pack(shape, next);
                                                            save_scene(&app, &scene);
                                                            trace::line("material changed");
                                                        }
                                                    }
                                                    None => {
                                                        next_material = (next_material + 1) % 4;
                                                        trace::line(&format!(
                                                            "new primitives use material {}",
                                                            next_material
                                                        ));
                                                    }
                                                }
                                            }
                                            Action::Undo => match history.pop() {
                                                Some(previous) => {
                                                    redo.push(scene.cubes.clone());
                                                    scene.cubes = previous;
                                                    selected = None;
                                                    save_scene(&app, &scene);
                                                    trace::line("undo");
                                                }
                                                None => trace::line("nothing to undo"),
                                            },
                                            Action::Redo => match redo.pop() {
                                                Some(next) => {
                                                    history.push(scene.cubes.clone());
                                                    if history.len() > 24 {
                                                        history.remove(0);
                                                    }
                                                    scene.cubes = next;
                                                    selected = None;
                                                    save_scene(&app, &scene);
                                                    trace::line("redo");
                                                }
                                                None => trace::line("nothing to redo"),
                                            },
                                            Action::Dup => match selected {
                                                Some(i) if i < scene.cubes.len() => {
                                                    remember(
                                                        &mut history,
                                                        &mut redo,
                                                        &scene.cubes,
                                                    );
                                                    let mut copy = scene.cubes[i];
                                                    // Beside the original and a
                                                    // step nearer, so the copy is
                                                    // visible and not inside it.
                                                    copy.pos.x += 0.95;
                                                    copy.pos.z += 0.45;
                                                    scene.cubes.push(copy);
                                                    selected = Some(scene.cubes.len() - 1);
                                                    save_scene(&app, &scene);
                                                    trace::line("duplicated");
                                                }
                                                _ => {
                                                    trace::line("duplicate needs a selection")
                                                }
                                            },
                                            Action::Move => match selected {
                                                Some(i) if i < scene.cubes.len() => {
                                                    let has = scene.cubes[i].anim.is_some();
                                                    if scene.move_mode {
                                                        // Leaving the tool keeps
                                                        // what he set.
                                                        scene.move_mode = false;
                                                        trace::line("end pose kept");
                                                    } else if has {
                                                        // A third tap clears it,
                                                        // and says so.
                                                        remember(&mut history, &mut redo, &scene.cubes);
                                                        scene.cubes[i].anim = None;
                                                        save_scene(&app, &scene);
                                                        trace::line("end pose cleared");
                                                    } else {
                                                        scene.move_mode = true;
                                                        trace::line("drag to set where it ends up");
                                                    }
                                                }
                                                _ => trace::line("select an object first"),
                                            },
                                            Action::ShotDel => {
                                                if scene.file.shots.len() > 2 {
                                                    let n = scene.file.shots.len();
                                                    scene.file.shots.pop();
                                                    save_scene(&app, &scene);
                                                    trace::line(&format!("shot {} removed", n));
                                                } else {
                                                    trace::line("the clip keeps its first two shots");
                                                }
                                            }
                                            Action::EaseNext => {
                                                if let Some(last) = scene.file.shots.last_mut() {
                                                    last.ease = (last.ease + 1) % 4;
                                                    let name = ease_name(last.ease);
                                                    save_scene(&app, &scene);
                                                    trace::line(&format!("shot ease {}", name));
                                                } else {
                                                    trace::line("no shot to ease yet");
                                                }
                                            }
                                            Action::Play => {
                                                scene.playing = !scene.playing;
                                                play_clock = if scene.playing {
                                                    Some(Instant::now())
                                                } else {
                                                    None
                                                };
                                                if scene.playing {
                                                    trace::line("preview playing");
                                                } else {
                                                    trace::line("preview stopped");
                                                }
                                            }
                                            Action::Status => {
                                                trace::line("that chip only reports");
                                            }
                                            Action::KeyA => {
                                                let shot = scene_format::Shot {
                                                    yaw: camera.yaw,
                                                    pitch: camera.pitch,
                                                    distance: camera.distance,
                                                    target: camera.target.to_array(),
                                                    ease: 0,
                                                };
                                                if scene.file.shots.is_empty() {
                                                    scene.file.shots.push(shot);
                                                } else {
                                                    scene.file.shots[0] = shot;
                                                }
                                                save_scene(&app, &scene);
                                                trace::line("camera key A set");
                                            }
                                            Action::KeyB => {
                                                let shot = scene_format::Shot {
                                                    yaw: camera.yaw,
                                                    pitch: camera.pitch,
                                                    distance: camera.distance,
                                                    target: camera.target.to_array(),
                                                    ease: 0,
                                                };
                                                // Each press adds the shot the
                                                // camera is looking at now, so
                                                // a mistaken press is one tap of
                                                // SHOT - away from gone.
                                                scene.file.shots.push(shot);
                                                let n = scene.file.shots.len();
                                                save_scene(&app, &scene);
                                                trace::line(&format!("shot {} added", n));
                                            }
                                            Action::Menu => {
                                                scene.menu_open = !scene.menu_open;
                                                trace::line(if scene.menu_open {
                                                    "panel open"
                                                } else {
                                                    "panel closed"
                                                });
                                            }
                                            Action::ResetCamera => camera = Camera::new(),
                                            Action::Export => {
                                                if matches!(export_state, ExportState::Idle) {
                                                    match egl.as_ref() {
                                                        Some(e) => {
                                                            let (ew, eh) =
                                                                export_size(scene.file.export_aspect);
                                                            let efps = export_fps(scene.file.export_aspect);
                                                            let ebr = export_bitrate(
                                                                ew,
                                                                eh,
                                                                efps,
                                                                scene.file.export_quality,
                                                            );
                                                            trace::line(&format!(
                                                                "export {}x{} {}fps {} bits/s quality {}",
                                                                ew, eh, efps, ebr,
                                                                scene.file.export_quality
                                                            ));
                                                            match start_export(
                                                                &app,
                                                                e,
                                                                ew,
                                                                eh,
                                                                scene.file.export_seconds,
                                                                efps,
                                                                ebr,
                                                                scene.file.music.clone().map(|u| {
                                                                    (u, scene.file.music_volume)
                                                                }),
                                                            ) {
                                                                Some(job) => {
                                                                    export_state =
                                                                        ExportState::Running(job);
                                                                    trace::line("export started");
                                                                }
                                                                None => {
                                                                    // Silence here reads as a
                                                                    // dead button: the encoder
                                                                    // refused, or the gallery
                                                                    // refused, and the reason is
                                                                    // in the trace only.
                                                                    trace::line(
                                                                        "export could not start",
                                                                    );
                                                                    note = Some((
                                                                        Instant::now(),
                                                                        "EXPORT FAILED".to_string(),
                                                                        NoteKind::Bad,
                                                                    ));
                                                                }
                                                            }
                                                        }
                                                        None => {
                                                            trace::line(
                                                                "export needs a GL context",
                                                            );
                                                            note = Some((
                                                                Instant::now(),
                                                                "EXPORT FAILED".to_string(),
                                                                NoteKind::Bad,
                                                            ));
                                                        }
                                                    }
                                                } else {
                                                    trace::line("export already running");
                                                }
                                            }
                                            Action::Objects => {
                                                objects_open = true;
                                                trace::line("object picker opened");
                                            }
                                            Action::Demo => {
                                                // An older project still holds
                                                // the room it shipped with. If he
                                                // has not touched it, bring it up
                                                // to the current arrangement, so
                                                // the DEMO key shows him what a
                                                // new scene opens on. A scene he
                                                // has added to or changed is left
                                                // exactly as it is.
                                                if is_shipped_room(&scene.cubes) {
                                                    scene.cubes = room_prims();
                                                    trace::line("demo room refreshed");
                                                }
                                                // The shipped models sit at the
                                                // end of the model list, so
                                                // their slots are the last few.
                                                let n = models.len();
                                                let k = crate::demo::MODELS.len();
                                                // The demo opens on its own
                                                // pose: closer and lower than
                                                // the default view.
                                                camera.pitch = crate::demo::CAMERA[0];
                                                camera.distance = crate::demo::CAMERA[1];
                                                camera.target = Vec3::new(
                                                    0.0,
                                                    crate::demo::CAMERA[2],
                                                    0.0,
                                                );
                                                camera.yaw = crate::demo::CAMERA[3];
                                                if n >= k {
                                                    remember(&mut history, &mut redo, &scene.cubes);
                                                    scene.cubes.clear();
                                                    for (i, d) in
                                                        crate::demo::MODELS.iter().enumerate()
                                                    {
                                                        let slot = (n - k + i) as u8;
                                                        scene.cubes.push(crate::gfx::Prim::new(
                                                            Vec3::new(d.at[0], d.at[1], d.at[2]),
                                                            Vec3::new(1.0, 1.0, 1.0),
                                                            crate::shapes::pack_slot(
                                                                crate::shapes::SHAPE_IMPORTED,
                                                                0,
                                                                slot,
                                                            ),
                                                            d.yaw,
                                                            d.scale,
                                                        ));
                                                    }
                                                    demo_card = true;
                                                    trace::line(&format!(
                                                        "demo scene: {} models placed",
                                                        k
                                                    ));
                                                } else {
                                                    trace::line(
                                                        "demo scene: the models did not load",
                                                    );
                                                }
                                            }
                                            Action::Scenes => {
                                                scene_list = scene_files(&app);
                                                scenes_open = true;
                                                trace::line(&format!(
                                                    "scene list opened: {} scenes",
                                                    scene_list.len()
                                                ));
                                            }
                                            Action::Aspect => {
                                                scene.file.export_aspect =
                                                    (scene.file.export_aspect + 1) % 3;
                                                save_scene(&app, &scene);
                                                trace::line(&format!(
                                                    "export shape {}",
                                                    aspect_name(scene.file.export_aspect)
                                                ));
                                            }
                                            Action::Backdrop => {
                                                scene.file.backdrop = (scene.file.backdrop + 1) % 4;
                                                save_scene(&app, &scene);
                                                trace::line(&format!(
                                                    "backdrop {}",
                                                    scene.file.backdrop
                                                ));
                                            }
                                            Action::Floor => {
                                                scene.file.floor_grid = !scene.file.floor_grid;
                                                save_scene(&app, &scene);
                                                trace::line(&format!(
                                                    "floor grid {}",
                                                    scene.file.floor_grid
                                                ));
                                            }
                                            Action::Quality => {
                                                scene.file.export_quality =
                                                    (scene.file.export_quality + 1) % 3;
                                                save_scene(&app, &scene);
                                                trace::line(&format!(
                                                    "export quality {}",
                                                    quality_name(scene.file.export_quality)
                                                ));
                                            }
                                            Action::Length => {
                                                scene.file.export_seconds =
                                                    match scene.file.export_seconds {
                                                        5 => 10,
                                                        10 => 20,
                                                        _ => 5,
                                                    };
                                                save_scene(&app, &scene);
                                                trace::line(&format!(
                                                    "export length {}s",
                                                    scene.file.export_seconds
                                                ));
                                            }
                                            Action::MusicPick => {
                                                // The system's own file
                                                // dialog, so he picks a track
                                                // the way he does in any other
                                                // app. What comes back is a
                                                // URI the scene keeps.
                                                crate::music_picker::open();
                                                trace::line("music picker open");
                                            }
                                            Action::Volume if scene.file.music.is_none() => {
                                                trace::line("no track to set");
                                            }
                                            Action::Volume => {
                                                // A step of a fifth at a time,
                                                // and never zero: zero is the
                                                // mute's job, and a level of
                                                // zero that is not the mute
                                                // reads as a broken track.
                                                let next = ((scene.file.music_volume * 5.0)
                                                    .round()
                                                    + 1.0)
                                                    .rem_euclid(5.0);
                                                scene.file.music_volume = (next / 5.0).max(0.2);
                                                save_scene(&app, &scene);
                                                trace::line(&format!(
                                                    "volume {:.0}%",
                                                    scene.file.music_volume * 100.0
                                                ));
                                            }
                                            Action::Mute if scene.file.music.is_none() => {
                                                trace::line("no track to mute");
                                            }
                                            Action::Mute => {
                                                scene.file.music_muted = !scene.file.music_muted;
                                                save_scene(&app, &scene);
                                                trace::line(if scene.file.music_muted {
                                                    "sound muted"
                                                } else {
                                                    "sound on"
                                                });
                                            }
                                            Action::LightAdd => {
                                                // A fill from the side the sun
                                                // is not on, warm, softer than
                                                // the sun: the light that makes
                                                // an object read without
                                                // flattening it.
                                                if scene.file.lights.len() < 4 {
                                                    let az = scene.file.sun_az + 3.14159;
                                                    scene.file.lights.push(
                                                        scene_format::Light {
                                                            az,
                                                            el: 0.30,
                                                            warm: 0.75,
                                                            power: 0.80,
                                                        },
                                                    );
                                                    save_scene(&app, &scene);
                                                    trace::line(&format!(
                                                        "lights {}",
                                                        scene.file.lights.len()
                                                    ));
                                                } else {
                                                    trace::line("four lights is the limit");
                                                }
                                            }
                                            Action::LightDel => {
                                                if scene.file.lights.pop().is_some() {
                                                    save_scene(&app, &scene);
                                                    trace::line(&format!(
                                                        "lights {}",
                                                        scene.file.lights.len()
                                                    ));
                                                } else {
                                                    trace::line("no light to remove");
                                                }
                                            }
                                            Action::TitlePlace => {
                                                // Bottom, middle, top. The
                                                // place is stored on the title
                                                // line, so a scene keeps the
                                                // place it was saved with.
                                                let next = match scene.file.title.as_ref() {
                                                    None => 0,
                                                    Some(t) => (t.place + 1) % 3,
                                                };
                                                match scene.file.title.as_mut() {
                                                    None => {
                                                        scene.file.title =
                                                            Some(scene_format::Title {
                                                                text: String::new(),
                                                                place: next,
                                                            });
                                                    }
                                                    Some(t) => t.place = next,
                                                }
                                                if scene
                                                    .file
                                                    .title
                                                    .as_ref()
                                                    .map(|t| t.text.trim().is_empty())
                                                    .unwrap_or(false)
                                                {
                                                    // A place with no words is
                                                    // not a title.
                                                    scene.file.title = None;
                                                    trace::line("no title to place");
                                                } else {
                                                    save_scene(&app, &scene);
                                                    trace::line(&format!(
                                                        "title place {}",
                                                        place_name(next)
                                                    ));
                                                }
                                            }
                                            Action::Title => {
                                                // The phone's own keyboard, on
                                                // a real field: what he types
                                                // lands in the scene as he
                                                // types it, and DONE puts the
                                                // keyboard away.
                                                let current = scene
                                                    .file
                                                    .title
                                                    .as_ref()
                                                    .map(|t| t.text.clone())
                                                    .unwrap_or_default();
                                                crate::title_editor::open(&current);
                                                trace::line("title field open");
                                            }
                                            Action::Still => {
                                                still_wanted = true;
                                                trace::line("still requested");
                                            }
                                            // A bar or a divider: not a target.
                                            Action::None => {}
                                        }
                                    }
                                }
                            }
                            if active_button.is_none() && tap_moved < 26.0 {
                                if let (Some(start), Some(r)) = (tap_start, renderer.as_ref()) {
                                    let (dw, dh) = r.dims();
                                    let (o, d) =
                                        screen_ray(&camera, start.0, start.1, dw as f32, dh as f32);
                                    let picked = pick(o, d, &scene.cubes);
                                    if picked != selected {
                                        trace::line(&format!("selected {:?}", picked));
                                    }
                                    selected = picked;
                                }
                            }
                            if dial_drag || warm_drag {
                                save_scene(&app, &scene);
                                trace::line("sun moved");
                            }
                            warm_drag = false;
                            if grab_dirty {
                                save_scene(&app, &scene);
                                trace::line("primitive moved");
                            }
                            dial_drag = false;
                            panel_drag = false;
                            grab = None;
                            obj_pinch = None;
                            grab_dirty = false;
                            tap_start = None;
                            active_button = None;
                            dragging = false;
                            pinch_distance = None;
                        }
                        MotionAction::Cancel | MotionAction::PointerUp => {
                            if grab_dirty {
                                save_scene(&app, &scene);
                            }
                            grab = None;
                            obj_pinch = None;
                            grab_dirty = false;
                            active_button = None;
                            dragging = false;
                            pinch_distance = None;
                            dial_drag = false;
                            warm_drag = false;
                        }
                        _ => {}
                    }
                }
                InputStatus::Handled
            }) {}
        }

        // ---- export frame
        let mut finished = false;
        if let ExportState::Running(job) = &mut export_state {
            if job.frame < job.total {
                if let (Some(r), Some(e)) = (&mut renderer, egl.as_ref()) {
                    if e.make_current(job.surface) {
                        let t = job.frame as f32 / job.total.max(1) as f32;
                        // A gentle ease in and out of the move.
                        let ease = t * t * (3.0 - 2.0 * t);
                        let cam = match shot_camera(&scene.file.shots, t) {
                            Some(c) => c,
                            None => Camera {
                                yaw: camera.yaw + t * std::f32::consts::TAU,
                                pitch: camera.pitch * 0.6 + 0.28,
                                distance: camera.distance,
                                target: camera.target,
                            },
                        };
                        // The objects move on the same curve as the camera, so
                        // a move and a shot never disagree about time.
                        let posed: Vec<crate::gfx::Prim> =
                            scene.cubes.iter().map(|p| p.pose_at(ease)).collect();
                        r.set_markers(false);
                        r.set_look(scene.file.backdrop, scene.file.floor_grid);
                        r.draw(
                            &cam,
                            &posed,
                            selected,
                            0.18,
                            job.width,
                            job.height,
                            crate::gfx::sun_dir(scene.file.sun_az, scene.file.sun_el),
                            scene.file.sun_warm,
                            &scene.file.lights,
                        );
                        // A video carries the attribution too: the CC-BY
                        // models ship inside the app, and a clip of them
                        // without the credit line would break the one
                        // condition of the licence. Scenes without one of
                        // those models get no line.
                        let ccby = scene.cubes.iter().any(|c| {
                            if crate::shapes::shape_of(c.packed) != crate::shapes::SHAPE_IMPORTED {
                                return false;
                            }
                            let slot = crate::shapes::slot_of(c.packed);
                            match models.get(slot) {
                                Some(m) => crate::demo::MODELS.iter().any(|d| d.name == m.0),
                                None => false,
                            }
                        });
                        if ccby {
                            r.draw_ui(
                                &credits_card(job.width as f32, job.height as f32),
                                0.0,
                            );
                        }
                        // The title is part of the film, so it is burned into
                        // every exported frame, not drawn over the editor.
                        if let Some(t) = &scene.file.title {
                            let card = title_card(
                                job.width as f32,
                                job.height as f32,
                                &t.text,
                                t.place,
                                0.87,
                            );
                            r.draw_ui(&card, 0.0);
                        }
                        e.presentation_time(job.surface, job.presentation_time_ns());
                        if let Err(code) = e.swap(job.surface) {
                            egl_swap_error = code;
                            trace::line(&format!("export swap failed with {}", code));
                        }
                        job.drain(0);
                        job.frame += 1;
                    } else {
                        trace::line("cannot bind the encoder surface");
                        finished = true;
                    }
                } else {
                    finished = true;
                }
            } else {
                finished = true;
            }
        }

        if finished {
            if let ExportState::Running(job) = std::mem::replace(&mut export_state, ExportState::Idle)
            {
                let surface = job.surface;
                if let Some(e) = &egl {
                    e.release_current();
                    e.destroy_surface(surface);
                }
                let name = job.name.clone();
                let path = job.finish();
                crate::mediastore::stop_export_service();
                trace::line(&format!("export finished: {}", path));
                // Say where it went, in words, at the moment it lands: a file
                // he cannot find is the same as a file that was never written.
                let kind = if path.starts_with("content://") {
                    NoteKind::Good
                } else {
                    // It saved, but somewhere he has to go looking for.
                    NoteKind::Warn
                };
                let said = if path.starts_with("content://") {
                    format!(
                        "SAVED TO THE GALLERY\nMOVIES / SCENE STUDIO\n{}",
                        name
                    )
                } else {
                    format!("SAVED\n{}", path)
                };
                note = Some((Instant::now(), said, kind));
                export_state = ExportState::Finished(Instant::now(), path);
            }
            if let (Some(e), false) = (&egl, window_surface.is_null()) {
                e.make_current(window_surface);
            }
        }

        if let ExportState::Finished(at, _) = &export_state {
            if at.elapsed() > Duration::from_secs(4) {
                export_state = ExportState::Idle;
            }
        }

        // A failure goes to a Toast as well as to the screen: if the surface is
        // black, the Toast is the only one of the two he can photograph.
        if let Some(f) = &fail {
            if !failure_toasted {
                failure_toasted = true;
                crate::readout::toast(&format!(
                    "Scene Studio {} FAILED {} {}",
                    VERSION_TEXT, f.code, f.note
                ));
            }
        }

        // ---- draw the window frame
        if window_surface.is_null() {
            // Nothing to swap. The watchdog at the top of the loop keeps the
            // startup or failure screen on the window; backgrounded there is
            // no window at all, so sleep instead of spinning and burning a
            // core behind his back.
            std::thread::sleep(Duration::from_millis(16));
        } else if let Some(e) = &egl {
            if e.make_current(window_surface) {
                // One bit, one question. Once the scene has reached the screen
                // (stage 7), the scene is thrown away and the window is handed
                // to a plain red clear for the rest of the session: red means
                // drawing and presentation work, black means the fault is in
                // how pixels reach the window.
                if PROBE_RED && crate::stage::get() >= crate::stage::SCENE {
                    crate::early::mark("PROBE taking over: drawing red only from here");
                    red_probe(e, window_surface, gl.as_ref());
                }
                // Count this frame's draw calls from zero, and start it on the
                // window: a renderer that fails part way through can leave its
                // own framebuffer bound, and then every later draw goes
                // somewhere nobody composites.
                crate::gfx::draws_reset();
                if let Some(g) = &gl {
                    unsafe { g.bind_framebuffer(glow::FRAMEBUFFER, None) };
                }
                // Set when the last failure frame is deliberately left on
                // screen instead of being redrawn and swapped again.
                let mut held_frame = false;
                if stopped {
                    if let Some(r) = renderer.as_mut() {
                        if Instant::now() >= next_failure_paint {
                            next_failure_paint =
                                Instant::now() + Duration::from_millis(250);
                            let (dw, dh) = r.dims();
                            let mut tv: Vec<f32> = Vec::new();
                            push_rect(
                                &mut tv,
                                0.0,
                                0.0,
                                dw as f32,
                                dh as f32,
                                0.0,
                                [0.06, 0.06, 0.08, 1.0],
                            );
                            let px = (dw as f32 / 60.0).clamp(3.0, 9.0);
                            let mut ty = px * 6.0;
                            push_text(
                                &mut tv,
                                &format!("SCENE STUDIO {}", VERSION_TEXT),
                                px * 4.0,
                                ty,
                                px,
                                [0.80, 0.85, 0.95, 0.85],
                            );
                            ty += px * 9.0;
                            for line in panic_lines.iter().take(3) {
                                push_text(&mut tv, line, px * 4.0, ty, px, [0.97, 0.87, 0.87, 1.0]);
                                ty += px * 9.0;
                            }
                            push_text(
                                &mut tv,
                                "SEND A SCREENSHOT",
                                px * 4.0,
                                ty + px * 4.0,
                                px,
                                [0.95, 0.82, 0.46, 1.0],
                            );
                            r.draw_ui(&tv, 0.0);
                        } else {
                            held_frame = true;
                            // Nothing to do until the next paint; do not spin.
                            std::thread::sleep(Duration::from_millis(30));
                        }
                    }
                    if !held_frame {
                        match e.swap(window_surface) {
                            Ok(()) => frame_no = frame_no.wrapping_add(1),
                            Err(code) => {
                                egl_swap_error = code;
                                trace::line(&format!("swap failed with {}", code));
                                e.release_current();
                                e.destroy_surface(window_surface);
                                window_surface = std::ptr::null_mut();
                                surface_tried_565 = false;
                                surface_format_set = false;
                            }
                        }
                    }
                    // Out of this frame's closure: the scene stays stopped and
                    // the message stays on the screen.
                    return;
                }
                // Every frame starts from one fixed dark colour on the buffer
                // that is about to be drawn and swapped, so two buffers can
                // never show two different backgrounds.
                if let Some(gl) = &gl {
                    gfx::clear(gl, APP_BG);
                }
                if let Some(gl) = &gl {
                    let err = unsafe { gl.get_error() };
                    if err != 0 {
                        last_gl_error = err;
                    }
                    if device_line.is_empty() {
                        let model = system_prop("ro.product.model");
                        let maker = system_prop("ro.product.manufacturer");
                        let rel = system_prop("ro.build.version.release");
                        let sdk = system_prop("ro.build.version.sdk");
                        let model = if model.is_empty() { "UNKNOWN".to_string() } else { model };
                        let maker = if maker.is_empty() { String::new() } else { format!("{} ", maker) };
                        device_line = format!("DEVICE {}{} ANDROID {} SDK {}", maker, model, rel, sdk);
                    }
                }
                {
                    if renderer_pending && renderer.is_none() && !built_surface {
                        built_surface = true;
                        renderer_pending = false;
                        let (w, h) = e.surface_size(window_surface);
                        if let Some(gl) = &gl {
                            trace::line("building the renderer");
                            let es3 = e.mode >= 3;
                            let built = std::panic::catch_unwind(
                                std::panic::AssertUnwindSafe(|| {
                                    build_backend(std::rc::Rc::clone(gl), w, h, es3)
                                }),
                            );
                            match built {
                                Ok((Some(r), why)) => {
                                    path_note = match &r {
                                        Backend::Full(_) => "GLES3",
                                        Backend::Simple(_) => "SIMPLE",
                                    };
                                    renderer = Some(r);
                                    backend_note = why;
                                    models_uploaded = false;
                                    fail = None;
                                    trace::line("renderer ready, scene up");
                                    if let Some(n) = why {
                                        trace::line(n);
                                    }
                                    crate::stage::set(crate::stage::RENDERER);
                                    crate::readout::toast(&toast_summary(
                                        path_note,
                                        backend_note,
                                    ));
                                }
                                Ok((None, why)) => {
                                    backend_note = why;
                                    fail = Some(Failure::new(
                                        FAIL_SHADER,
                                        "SHADER",
                                        "the renderer could not be built: a shader did not compile or link",
                                    ));
                                    trace::line("no renderer could be built: yellow screen");
                                }
                                Err(p) => {
                                    let note = panic_note(&p);
                                    trace::line(&format!("renderer setup panicked: {}", note));
                                    // A panic while building the full renderer
                                    // is not the end: the simple one may still
                                    // build, and a picture beats a black screen.
                                    let retry = std::panic::catch_unwind(
                                        std::panic::AssertUnwindSafe(|| {
                                            build_backend(std::rc::Rc::clone(gl), w, h, false)
                                        }),
                                    );
                                    match retry {
                                        Ok((Some(r), why)) => {
                                            renderer = Some(r);
                                            backend_note = Some(
                                                "GLES3 RENDERER CRASHED - SIMPLE PATH",
                                            );
                                            let _ = why;
                                            models_uploaded = false;
                                            fail = None;
                                            trace::line("fell back to the simple renderer");
                                            crate::stage::set(crate::stage::RENDERER);
                                            crate::readout::toast(&toast_summary(
                                                "SIMPLE",
                                                Some("GLES3 RENDERER CRASHED"),
                                            ));
                                        }
                                        _ => {
                                            fail =
                                                Some(Failure::new(FAIL_PANIC, "PANIC RENDERER", &note));
                                        }
                                    }
                                }
                            }
                        }
                    }
                    // Each model goes up once per renderer, so an imported
                    // object draws on whichever path is running.
                    if !models_uploaded {
                        if let Some(r) = renderer.as_mut() {
                            for (slot, (name, parts)) in models.iter().enumerate() {
                                let inputs: Vec<crate::gfx::PartInput> = parts
                                    .iter()
                                    .map(
                                        |(verts, idx, tex, mat, nrm, mr, occl, emis)| {
                                            crate::gfx::PartInput {
                                                verts: verts.clone(),
                                                idx: idx.clone(),
                                                base: tex.clone(),
                                                normal: nrm.clone(),
                                                mr: mr.clone(),
                                                occlusion: occl.clone(),
                                                emissive: emis.clone(),
                                                mat: *mat,
                                            }
                                        },
                                    )
                                    .collect();
                                r.set_imported_parts(slot, inputs);
                                trace::line(&format!(
                                    "model {}: {} parts in slot {}",
                                    name,
                                    parts.len(),
                                    slot
                                ));
                            }
                            models_uploaded = true;
                        }
                    }
                    // What the frame is about to draw with, in the record, for
                    // the first three frames: a frame that issues no draw calls
                    // has to say why on its own.
                    if frame_no < 3 {
                        crate::early::mark(&format!(
                            "frame {} state: gl={} renderer={} pending={} built={} stopped={} fail={} stage={} objects={} models={}",
                            frame_no + 1,
                            gl.is_some(),
                            renderer.is_some(),
                            renderer_pending,
                            built_surface,
                            stopped,
                            fail.as_ref().map(|f| f.code).unwrap_or("none"),
                            crate::stage::get(),
                            scene.cubes.len(),
                            models.len(),
                        ));
                    }
                    if frame_no < 3 {
                        if let Some(g) = &gl {
                            crate::early::mark(&gl_state_line(g));
                        }
                    }
                    if want_fallback {
                        want_fallback = false;
                        if let Some(gl) = &gl {
                            let retry = std::panic::catch_unwind(
                                std::panic::AssertUnwindSafe(|| {
                                    let (fw, fh) = e.surface_size(window_surface);
                                    build_backend(std::rc::Rc::clone(gl), fw, fh, false)
                                }),
                            );
                            if let Ok((Some(simple), _)) = retry {
                                renderer = Some(simple);
                                models_uploaded = false;
                                scene_error = 0;
                                path_note = "SIMPLE";
                                trace::line(
                                    "the full renderer failed at the first draw: the simple one takes over",
                                );
                            }
                        }
                    }
                    match &mut renderer {
                    Some(r) => {
                        let (dw, dh) = r.dims();
                        r.set_look(scene.file.backdrop, scene.file.floor_grid);
                        if !DIAGNOSTIC {
                        // A preview runs the clip the way the export will: the
                        // same shot_camera and the same pose_at, so what he
                        // sees cannot drift from what he gets. Markers are off
                        // while it plays: this is the film, not the editor.
                        let mut playing_now = scene.playing;
                        let mut play_cubes: Vec<crate::gfx::Prim> = Vec::new();
                        let mut play_cam: Option<Camera> = None;
                        if scene.playing {
                            let secs = scene.file.export_seconds.max(3) as f32;
                            let elapsed = play_clock
                                .map(|c| c.elapsed().as_secs_f32())
                                .unwrap_or(0.0);
                            let t = (elapsed / secs).clamp(0.0, 1.0);
                            if t >= 1.0 {
                                playing_now = false;
                                play_clock = None;
                            } else {
                                let ease = t * t * (3.0 - 2.0 * t);
                                play_cubes = scene
                                    .cubes
                                    .iter()
                                    .map(|p| p.pose_at(ease))
                                    .collect();
                                play_cam = shot_camera(&scene.file.shots, t);
                            }
                        }
                        // A track chosen in the system dialog comes back as a
                        // URI on a later frame; when it differs from what the
                        // scene has, the scene keeps it.
                        if let Some(uri) = crate::music_picker::chosen() {
                            if scene.file.music.as_deref() != Some(uri.as_str()) {
                                scene.file.music = Some(uri);
                                save_scene(&app, &scene);
                                trace::line("music chosen");
                            }
                        }
                        // What he is typing, as he types it: the field is a
                        // real EditText, so this is the phone's text, not a
                        // copy kept in step by hand. None means the field is
                        // shut and there is nothing to take.
                        if let Some(typed) = crate::title_editor::read() {
                            let place = scene.file.title.as_ref().map(|t| t.place).unwrap_or(0);
                            if typed.trim().is_empty() {
                                scene.file.title = None;
                            } else {
                                scene.file.title = Some(scene_format::Title {
                                    text: typed,
                                    place,
                                });
                            }
                        }
                        r.set_markers(!playing_now);
                        // The scene goes in the box, which is the export's
                        // shape: the frame he composes is the frame he gets.
                        let (bx, by, bw, bh) =
                            preview_box(dw as f32, dh as f32, scene.file.export_aspect, scene.menu_open, scene.playing);
                        // GL's origin is the bottom-left.
                        r.set_origin(bx as i32, (dh as f32 - by - bh) as i32, dw, dh);
                        let (dw, dh) = (bw as i32, bh as i32);
                        let draw_cubes: &[crate::gfx::Prim] = if playing_now {
                            &play_cubes
                        } else {
                            &scene.cubes
                        };
                        let cam_ref: &Camera = play_cam.as_ref().unwrap_or(&camera);
                        r.draw(
                            cam_ref,
                            draw_cubes,
                            if playing_now { None } else { selected },
                            0.35,
                            dw,
                            dh,
                            crate::gfx::sun_dir(scene.file.sun_az, scene.file.sun_el),
                            scene.file.sun_warm,
                            &scene.file.lights,
                        );
                        // What the scene pass actually put in its box, read back
                        // after a finish and before the UI is drawn over it. The
                        // box is small, so this is the only way to tell "the
                        // scene is there and the keys are missing" from "neither
                        // reached the screen".
                        if frame_no < 3 {
                            if let Some(g) = &gl {
                                unsafe {
                                    g.finish();
                                    let mut px = [0u8; 4];
                                    let rx = (bx as i32) + (dw / 2);
                                    let ry = (dh as i32) - (by as i32) - (dh / 2);
                                    g.read_pixels(
                                        rx,
                                        ry,
                                        1,
                                        1,
                                        glow::RGBA,
                                        glow::UNSIGNED_BYTE,
                                        glow::PixelPackData::Slice(Some(&mut px)),
                                    );
                                    crate::early::mark(&format!(
                                        "scene box {}x{} at {},{}: centre pixel at {},{} reads R{} G{} B{} A{}",
                                        dw, dh, bx as i32, by as i32, rx, ry, px[0], px[1], px[2], px[3]
                                    ));
                                }
                            }
                        }
                        if !playing_now && scene.playing {
                            scene.playing = false;
                            trace::line("preview finished");
                        }
                        }
                        if let Some(g) = &gl {
                            // What the passes recorded, so the fallback still
                            // sees an error the renderer already read.
                            let staged = match r {
                                Backend::Full(rf) => rf.take_stage_error(),
                                Backend::Simple(_) => 0,
                            };
                            let err = if staged != 0 {
                                staged
                            } else {
                                unsafe { g.get_error() }
                            };
                            if err != 0 {
                                last_gl_error = err;
                                trace::line(&format!("scene pass raised GL error {:#x}", err));
                                if matches!(r, Backend::Full(_)) {
                                    if !tried_safe {
                                        // One rung down first: the same
                                        // renderer with the shadow pass off.
                                        // That splits "the shadow path is
                                        // broken" from "the scene pass is
                                        // broken", from the record, without a
                                        // second build.
                                        tried_safe = true;
                                        r.set_safe(true);
                                        trace::line(
                                            "scene pass failed: retrying with the shadow pass off",
                                        );
                                    } else if !fell_back_scene {
                                        fell_back_scene = true;
                                        want_fallback = true;
                                        trace::line(
                                            "the full renderer cannot draw even without shadows: the simple one takes over",
                                        );
                                    }
                                } else {
                                    scene_error = err;
                                }
                            }
                        }
                        if still_wanted {
                            still_wanted = false;
                            if let Some(gl) = &gl {
                                let mut px = vec![0u8; (dw as usize) * (dh as usize) * 4];
                                unsafe {
                                    gl.read_pixels(
                                        0,
                                        0,
                                        dw,
                                        dh,
                                        glow::RGBA,
                                        glow::UNSIGNED_BYTE,
                                        glow::PixelPackData::Slice(Some(&mut px)),
                                    );
                                }
                                crate::png::flip_rows(dw as usize, dh as usize, &mut px);
                                let name = export_name("png");
                                let png = crate::png::encode(dw as usize, dh as usize, &px);
                                if png.is_empty() {
                                    trace::line("still: encoding failed");
                                    note =
                                        Some((Instant::now(), "STILL FAILED".to_string(), NoteKind::Bad));
                                } else {
                                    let wrote = match crate::mediastore::create_image(&name) {
                                        Some(target) => {
                                            use std::io::Write;
                                            let mut f = unsafe { File::from_raw_fd(target.fd) };
                                            let ok = f.write_all(&png).is_ok();
                                            if ok {
                                                trace::line(&format!(
                                                    "still saved: {} ({} bytes)",
                                                    target.uri,
                                                    png.len()
                                                ));
                                            }
                                            ok
                                        }
                                        None => false,
                                    };
                                    if wrote {
                                        note = Some((
                                            Instant::now(),
                                            format!("SAVED {:.0} KB", png.len() as f32 / 1024.0),
                                            NoteKind::Good,
                                        ));
                                    } else {
                                        trace::line("still: could not publish to the gallery");
                                        note =
                                            Some((Instant::now(), "STILL FAILED".to_string(), NoteKind::Bad));
                                    }
                                }
                            }
                        }
                        // The keys are laid out on the whole window. dw/dh
                        // here are the preview box (shadowed above), and using
                        // them put every key inside the box at a fraction of
                        // its size.
                        crate::layout::begin();
                        // Set before anything is drawn: the sheet's state
                        // decides where the light controls go, and the dial is
                        // painted well before the keys are built.
                        SHEET_OPEN.store(scene.menu_open, std::sync::atomic::Ordering::Relaxed);
                        let (ww, wh) = r.dims();
                        {
                            // The frame and the strip are not text runs or
                            // keys, and a chip drawn over the frame was today's
                            // worst fault, so they are registered too.
                            let (bx0, by0, bw0, bh0) = preview_box(
                                ww as f32,
                                wh as f32,
                                scene.file.export_aspect,
                                scene.menu_open,
                                scene.playing,
                            );
                            crate::layout::rect("frame", bx0, by0, bw0, bh0);
                            let bar0 = (wh as f32 * 0.075).max(72.0);
                            let strip0 = if (ww as f32) <= wh as f32 * 1.15 {
                                (wh as f32 * 0.030).clamp(20.0, 30.0)
                            } else {
                                (wh as f32 * 0.048).clamp(26.0, 42.0)
                            };
                            let sy = if (ww as f32) <= wh as f32 * 1.15 {
                                bar0 + 4.0
                            } else {
                                wh as f32
                                    - strip0
                                    - (ww as f32 * 0.014).clamp(16.0, 34.0) * 0.5
                            };
                            crate::layout::rect("strip", 8.0, sy, ww as f32 - 16.0, strip0);
                        }
                        let (w, h) = (ww as f32, wh as f32);
                        {
                            use std::sync::atomic::{AtomicUsize, Ordering};
                            static N: AtomicUsize = AtomicUsize::new(0);
                            if N.fetch_add(1, Ordering::Relaxed) < 2 {
                                crate::early::mark(&format!(
                                    "ui build: dims {}x{}",
                                    ww, wh
                                ));
                            }
                        }
                        let mut verts = Vec::new();
                        let bar_h = (h * 0.075).max(72.0);
                        push_rect(
                            &mut verts,
                            0.0,
                            0.0,
                            w,
                            bar_h,
                            6.0,
                            [0.045, 0.049, 0.058, 0.92],
                        );
                        // The bar's box is drawn a little inside its rect, so
                        // the words keep their margin from the edge of the
                        // pill he sees, not from the edge of the screen.
                        let edge = w * 0.06 + bar_h * 0.10;
                        // One string: the name, the build, and which renderer
                        // is drawing. Sized to the room the bar actually has,
                        // so it can never run under the menu key.
                        let title = format!("SCENE STUDIO {}", VERSION_TEXT);
                        let room = w - edge * 2.0 - menu_key(w, h).2;
                        let mut px = (bar_h * 0.055).clamp(3.0, 7.0);
                        while px > 3.0 && crate::font::width(&title, px) > room {
                            px -= 0.25;
                        }
                        let text_y = (bar_h - 7.0 * px) * 0.5;
                        push_text(
                            &mut verts,
                            &title,
                            edge,
                            text_y,
                            px,
                            [0.95, 0.96, 1.0, 0.96],
                        );
                        if scene.playing {
                            // A preview has one control and it is the whole
                            // screen. Say so in words: a mode with nothing
                            // visible to press is a mode people force-close
                            // the app to escape.
                            let text = "TAP ANYWHERE TO STOP";
                            let px = (h / 200.0).clamp(2.0, 3.2);
                            let tw = crate::font::width(text, px);
                            // In the bar, not over the film: a preview is the
                            // picture he is judging, and words on top of it are
                            // the last thing it needs.
                            push_text(
                                &mut verts,
                                text,
                                ((w - tw) * 0.5).max(px * 3.0),
                                (h * 0.033).max(px * 2.4),
                                px,
                                [0.86, 0.89, 0.96, 0.86],
                            );
                        }
                        if scene.menu_open {
                            // The sheet first, so the light controls sit on
                            // it instead of under it.
                            let (px, py, pw, ph) = panel_rect(w, h);
                            push_rect(
                                &mut verts,
                                px,
                                py,
                                pw,
                                ph,
                                7.0,
                                [0.055, 0.060, 0.072, 0.985],
                            );
                            // A track and a thumb down the sheet's right
                            // edge, so it is visible that the rows move.
                            let max_scroll = panel_max_scroll(w, h);
                            if max_scroll > 0.0 {
                                let (vt, vb) = panel_view(w, h);
                                let track_w = (pw * 0.012).clamp(2.0, 4.0);
                                let tx = px + pw - panel_inner(w, h) * 0.45 - track_w;
                                push_rect(
                                    &mut verts,
                                    tx,
                                    vt,
                                    track_w,
                                    vb - vt,
                                    7.0,
                                    [0.13, 0.14, 0.17, 0.85],
                                );
                                let view = vb - vt;
                                let thumb = (view * view / panel_content_h(w, h))
                                    .clamp(view * 0.12, view);
                                let travel = (view - thumb)
                                    * (scene.panel_scroll / max_scroll).clamp(0.0, 1.0);
                                push_rect(
                                    &mut verts,
                                    tx,
                                    vt + travel,
                                    track_w,
                                    thumb,
                                    7.0,
                                    [0.42, 0.46, 0.56, 0.95],
                                );
                            }
                            // The sun dial, in the panel.
                            let (cx, cy, rad) = dial_centre(w, h);
                            push_rect(
                                &mut verts,
                                cx - rad,
                                cy - rad,
                                rad * 2.0,
                                rad * 2.0,
                                1.0,
                                [0.105, 0.113, 0.140, 0.95],
                            );
                            // A name under the dial, so it reads as a
                            // control and not a smudge.
                            let lpx = (rad * 0.09).clamp(1.8, 3.0);
                            if panel_light_h(w, h) > 110.0 {
                            push_text(
                                &mut verts,
                                "DIRECTION",
                                cx + rad + lpx * 2.0,
                                cy - lpx * 2.75,
                                lpx,
                                [0.92, 0.93, 0.97, 0.90],
                            );
                            }
                            let dpx = (rad * 0.05).max(2.0);
                            let dot = rad * (scene.file.sun_el / 1.35).clamp(0.0, 0.92);
                            push_rect(
                                &mut verts,
                                cx + scene.file.sun_az.cos() * dot - dpx * 3.0,
                                cy - scene.file.sun_az.sin() * dot - dpx * 3.0,
                                dpx * 6.0,
                                dpx * 6.0,
                                1.0,
                                [1.0, 0.86, 0.45, 0.98],
                            );
                        }
                        if scene.menu_open {
                            // The warmth slider: a track, a fill and a knob.
                            let (wx, wy, ww, wh) = warm_rect(w, h);
                            push_rect(
                                &mut verts,
                                wx,
                                wy,
                                ww,
                                wh,
                                0.0,
                                [0.09, 0.10, 0.14, 0.75],
                            );
                            let fill = (ww * scene.file.sun_warm).max(wh * 0.6);
                            push_rect(
                                &mut verts,
                                wx,
                                wy,
                                fill,
                                wh,
                                0.0,
                                [0.95, 0.66, 0.30, 0.85],
                            );
                            let knob = wh * 1.25;
                            push_rect(
                                &mut verts,
                                (wx + ww * scene.file.sun_warm - knob * 0.5).clamp(wx, wx + ww - knob),
                                wy - (knob - wh) * 0.5,
                                knob,
                                knob,
                                1.0,
                                [1.0, 0.90, 0.70, 0.98],
                            );
                            let lpx = (wh * 0.55).clamp(1.8, 3.0);
                            if panel_light_h(w, h) > 110.0 {
                            push_text(
                                &mut verts,
                                "WARMTH",
                                wx,
                                wy - lpx * 9.0,
                                lpx,
                                [0.92, 0.93, 0.97, 0.90],
                            );
                            }
                        }
                        // What the selected object is doing, in numbers. A
                        // drag only shows the shape moving, so the readout is
                        // what makes a move feel exact: where it sits, how far
                        // it was turned, how big it is.
                        if let Some(i) = selected {
                            if let Some(_prim) = scene.cubes.get(i) {
                                let (pos, _color, _packed, yaw, scale) = (&_prim.pos, &_prim.color, &_prim.packed, &_prim.yaw, &_prim.scale);
                                let px = (h * 0.0030).clamp(3.0, 8.0);
                                let line = 7.0 * px;
                                let lead = px * 2.4;
                                let padx = px * 3.6;
                                let pady = px * 2.8;
                                let dim = [0.58, 0.64, 0.76, 0.95];
                                let bright = [0.96, 0.97, 1.0, 0.98];
                                let num = |v: f32| {
                                    let t = format!("{:.2}", v);
                                    if t == "-0.00" {
                                        "0.00".to_string()
                                    } else {
                                        t
                                    }
                                };
                                let turn = format!("{:.0}", yaw.to_degrees());
                                let rows: [Vec<(String, [f32; 4])>; 2] = [
                                    vec![
                                        ("X ".to_string(), dim),
                                        (num(pos[0]), bright),
                                        ("   Y ".to_string(), dim),
                                        (num(pos[1]), bright),
                                        ("   Z ".to_string(), dim),
                                        (num(pos[2]), bright),
                                    ],
                                    vec![
                                        ("TURN ".to_string(), dim),
                                        (turn, bright),
                                        ("   SIZE ".to_string(), dim),
                                        (num(*scale), bright),
                                    ],
                                ];
                                let mut widest = 0.0f32;
                                for row in rows.iter() {
                                    let chars: usize =
                                        row.iter().map(|r| r.0.chars().count()).sum();
                                    let rw = chars as f32 * 6.0 * px - px;
                                    widest = widest.max(rw);
                                }
                                let panel_w = widest + padx * 2.0;
                                let panel_h = line * 2.0 + lead + pady * 2.0;
                                // Just above the toolbar, so it never covers
                                // the controls and never leaves the screen.
                                let top = buttons
                                    .iter()
                                    .filter(|b| b.y > h * 0.5)
                                    .map(|b| b.y)
                                    .fold(h, f32::min);
                                let px0 = if w > h * 1.15 {
                                    // Landscape: clear of the rail, or the
                                    // readout lands on the tools.
                                    rail_width(w) + 26.0
                                } else {
                                    (w * 0.030).clamp(14.0, 40.0)
                                };
                                let py0 =
                                    (top - lead * 3.5 - panel_h).max(h * 0.30);
                                push_rect(
                                    &mut verts,
                                    px0,
                                    py0,
                                    panel_w,
                                    panel_h,
                                    0.0,
                                    [0.05, 0.06, 0.08, 0.62],
                                );
                                for (row, runs) in rows.iter().enumerate() {
                                    let mut cx = px0 + padx;
                                    let cy = py0 + pady + row as f32 * (line + lead);
                                    for (text, colour) in runs.iter() {
                                        push_text(&mut verts, text.as_str(), cx, cy, px, *colour);
                                        cx += text.chars().count() as f32 * 6.0 * px;
                                    }
                                }
                            }
                        }

                        // Rebuilt here, from the state this frame draws: a
                        // list built only on input is a list that lags the
                        // state the rest of the frame uses.
                        SHEET_OPEN.store(scene.menu_open, std::sync::atomic::Ordering::Relaxed);
                        buttons = live_buttons(&scene, selected, w, h);
                        if std::env::var_os("SCENE_UI_PROBE").is_some() {
                            eprintln!("PROBE loop reached with {} buttons", buttons.len());
                        }
                        for b in &buttons {
                            // With no track there is nothing for VOLUME or
                            // SOUND to do, so the whole row goes grey rather
                            // than sitting there looking live. Its value
                            // column says NO TRACK as well.
                            let dead = scene.file.music.is_none()
                                && (b.action == Action::Volume || b.action == Action::Mute);
                            let tint = if dead {
                                [b.tint[0] * 0.55, b.tint[1] * 0.55, b.tint[2] * 0.60, b.tint[3] * 0.45]
                            } else {
                                b.tint
                            };
                            if b.bg >= 0.0 {
                                push_quad(&mut verts, b, b.bg, tint, 0.0);
                            }
                            // A chip in portrait carries its value and no
                            // name, so it must not be skipped for having no
                            // name: the value is the thing it has to say.
                            let carries_value = matches!(
                                b.action,
                                Action::Aspect
                                    | Action::Length
                                    | Action::Quality
                                    | Action::Backdrop
                                    | Action::Floor
                            );
                            if b.icon[3] <= 0.0 && b.label.is_empty() && !carries_value {
                                continue;
                            }
                            let mut icon = b.icon;
                            let mut shape = b.shape;
                            if b.action == Action::Export {
                                if let ExportState::Running(job) = &export_state {
                                    shape = 4.0;
                                    icon = [1.0, 0.85, 0.55, 1.0];
                                    let _ = job.progress();
                                } else if let ExportState::Finished(..) = &export_state {
                                    shape = 4.0;
                                    icon = [0.55, 0.95, 0.60, 1.0];
                                }
                            }
                            let lpx = if b.lpx > 0.0 {
                                b.lpx
                            } else {
                                (b.h * 0.024).clamp(2.2, 6.0)
                            };
                            // A word wider than the key it sits in runs into
                            // its neighbour and reads as one word: ADDCOLOR.
                            // It is shrunk to fit its own key first, because a
                            // smaller word is still a word; only a word that
                            // would have to be illegible to fit is refused, and
                            // then it is named.
                            let mut lpx = lpx;
                            if !b.label.is_empty() {
                                let room = b.w * 0.94;
                                let full = crate::font::width(b.label, lpx);
                                if full > room {
                                    let fitted = lpx * room / full;
                                    if fitted < 1.3 {
                                        crate::layout::too_wide(b.label, full, room);
                                        continue;
                                    }
                                    lpx = fitted;
                                }
                            }
                            let cap = lpx * 5.5;
                            if b.icon[3] <= 0.0 {
                                // A row: the word at the left, its value at
                                // the right, both inside the row's padding.
                                let pad = (b.w * 0.045).clamp(8.0, 22.0);
                                let ly = b.y + (b.h - cap) * 0.5 - cap * 0.14;
                                let row_ink = if dead {
                                    [0.58, 0.60, 0.65, 0.55]
                                } else {
                                    [0.94, 0.95, 0.98, 0.97]
                                };
                                if b.mid {
                                    let lw = crate::font::width(b.label, lpx);
                                    push_text(
                                        &mut verts,
                                        b.label,
                                        b.x + (b.w - lw) * 0.5,
                                        ly,
                                        lpx,
                                        if dead { row_ink } else { [0.97, 0.98, 1.0, 0.99] },
                                    );
                                } else {
                                    push_text(
                                        &mut verts,
                                        b.label,
                                        b.x + pad,
                                        ly,
                                        lpx,
                                        row_ink,
                                    );
                                }
                                if b.action == Action::Aspect
                                    || b.action == Action::TitlePlace
                                    || b.action == Action::MusicPick
                                    || b.action == Action::Volume
                                    || b.action == Action::Mute
                                    || b.action == Action::LightAdd
                                    || b.action == Action::Length
                                    || b.action == Action::Quality
                                    || b.action == Action::Backdrop
                                    || b.action == Action::Floor
                                {
                                    if std::env::var_os("SCENE_UI_PROBE").is_some() {
                                        eprintln!("PROBE value column reached");
                                    }
                                    let value = match b.action {
                                        Action::Aspect => {
                                            aspect_name(scene.file.export_aspect).to_string()
                                        }
                                        Action::Quality => {
                                            quality_name(scene.file.export_quality).to_string()
                                        }
                                        Action::Backdrop => {
                                            backdrop_name(scene.file.backdrop).to_string()
                                        }
                                        Action::Floor => {
                                            if scene.file.floor_grid {
                                                "GRID".to_string()
                                            } else {
                                                "CLEAN".to_string()
                                            }
                                        }
                                        Action::LightAdd => {
                                            format!("{}", scene.file.lights.len())
                                        }
                                        Action::MusicPick => {
                                            if scene.file.music.is_some() {
                                                "SET".to_string()
                                            } else {
                                                "NONE".to_string()
                                            }
                                        }
                                        Action::Volume => {
                                            // With no track there is nothing
                                            // to set, and a number that looks
                                            // live would be a dead end.
                                            if scene.file.music.is_none() {
                                                "NO TRACK".to_string()
                                            } else {
                                                format!("{:.0}%", scene.file.music_volume * 100.0)
                                            }
                                        }
                                        Action::Mute => {
                                            if scene.file.music.is_none() {
                                                "NO TRACK".to_string()
                                            } else if scene.file.music_muted {
                                                "MUTED".to_string()
                                            } else {
                                                "ON".to_string()
                                            }
                                        }
                                        Action::TitlePlace => place_name(
                                            scene.file.title.as_ref().map(|t| t.place).unwrap_or(0),
                                        )
                                        .to_string(),
                                        _ => format!("{}s", scene.file.export_seconds),
                                    };
                                    let vw = crate::font::width(&value, lpx);
                                    push_text(
                                        &mut verts,
                                        &value,
                                        b.x + b.w - pad - vw,
                                        ly,
                                        lpx,
                                        if dead {
                                            [0.62, 0.60, 0.52, 0.55]
                                        } else {
                                            [1.0, 0.86, 0.55, 0.98]
                                        },
                                    );
                                }
                                continue;
                            }
                            // A key with an icon: the mark in the upper part,
                            // the word centred in the lower part, both inside
                            // the key.
                            let iw = b.w * 0.40;
                            let ih = b.h * 0.40;
                            push_rect(
                                &mut verts,
                                b.x + (b.w - iw) * 0.5,
                                b.y + b.h * 0.10,
                                iw,
                                ih,
                                shape,
                                icon,
                            );
                            let lw = crate::font::width(b.label, lpx);
                            let ly = if b.mid {
                                b.y + (b.h - cap) * 0.5
                            } else {
                                (b.y + b.h * 0.58).min(b.y + b.h - cap - b.h * 0.06)
                            };
                            push_text(
                                &mut verts,
                                b.label,
                                b.x + (b.w - lw) * 0.5,
                                ly,
                                lpx,
                                [0.97, 0.98, 1.0, 0.99],
                            );
                        }
                        if !scene.menu_open && !scene.playing {
                            // The resting state carries one thin line: what
                            // the app is doing, and the frame it will write.
                            // Not while a preview runs: that frame is the film.
                            // In landscape the keys are a row along the foot,
                            // so the strip starts at the screen edge.
                            let portrait = w <= h * 1.15;
                            let pad = (w * 0.014).clamp(16.0, 34.0);
                            let bh = if portrait {
                                (h * 0.030).clamp(20.0, 30.0)
                            } else {
                                (h * 0.048).clamp(26.0, 42.0)
                            };
                            let bx = if portrait { 8.0 } else { 8.0 };
                            let bw = (w - bx - 8.0).max(60.0);
                            // Above the key row in landscape, or the strip
                            // lands on top of the keys it is reporting on.
                            // Portrait: under the title bar, where it is out
                            // of the frame's way. Landscape: above the key row,
                            // which is the only place it is not on the keys.
                            let by = if w > h * 1.15 {
                                h - foot_band_h(w, h) - bh - 6.0
                            } else {
                                (h * 0.075).max(72.0) + 4.0
                            };
                            push_rect(
                                &mut verts,
                                bx,
                                by,
                                bw,
                                bh,
                                7.0,
                                [0.045, 0.049, 0.058, 0.55],
                            );
                            let tpx = (bh * 0.28).clamp(1.6, 3.0);
                            let ty = by + (bh - tpx * 5.5) * 0.5;
                            let state = match &note {
                                // While a note is up the card is saying it in
                                // full; a second copy in the strip is noise.
                                Some((at, _, _)) if at.elapsed() < NOTE_FOR => "READY",
                                _ => "READY",
                            };
                            push_text(
                                &mut verts,
                                state,
                                bx + bh * 0.6,
                                ty,
                                tpx,
                                [0.80, 0.84, 0.92, 0.92],
                            );
                            // How many objects the scene holds: the one number
                            // that changes the moment a key adds something, so
                            // a tap has something on screen to show for it.
                            let count = scene.cubes.len();
                            let objects = if count == 1 {
                                "1 OBJECT".to_string()
                            } else {
                                format!("{} OBJECTS", count)
                            };
                            let ow = crate::font::width(&objects, tpx);
                            let ox = if portrait {
                                bx + bw - bh * 0.6 - ow
                            } else {
                                bx + (bw - ow) * 0.5
                            };
                            push_text(
                                &mut verts,
                                &objects,
                                ox,
                                ty,
                                tpx,
                                [0.62, 0.68, 0.80, 0.85],
                            );
                            // The frame's pixel size belongs to the export,
                            // and in portrait the strip has no room for three
                            // readings: the SIZE chip already says the shape.
                            if !portrait {
                                let frame = format!("{} x {}", dw, dh);
                                let fw = crate::font::width(&frame, tpx);
                                push_text(
                                    &mut verts,
                                    &frame,
                                    bx + bw - bh * 0.6 - fw,
                                    ty,
                                    tpx,
                                    [0.62, 0.68, 0.80, 0.85],
                                );
                            }
                        }
                        {
                            // Three dots, so the key reads as a menu and not
                            // as a smudge.
                            let (mx, my, mw, mh) = menu_key(w, h);
                            let dot = (mw * 0.115).max(3.0);
                            let step = dot * 2.3;
                            let cx = mx + mw * 0.5;
                            let cy = my + mh * 0.5;
                            for i in 0..3 {
                                push_rect(
                                    &mut verts,
                                    cx + (i as f32 - 1.0) * step - dot * 0.5,
                                    cy - dot * 0.5,
                                    dot,
                                    dot,
                                    1.0,
                                    [0.84, 0.87, 0.94, 0.98],
                                );
                            }
                        }
                        if let Some((at, note, kind)) = &note {
                            if at.elapsed() < NOTE_FOR {
                                // A note can be several lines: a path to put
                                // files in does not fit on one, and shrinking
                                // it to fit would make it unreadable. Sized
                                // from the longest line instead.
                                let lines: Vec<&str> = note.split('\n').collect();
                                let widest = lines
                                    .iter()
                                    .map(|l| crate::font::width(l, 1.0))
                                    .fold(1.0f32, f32::max);
                                let tpx = ((w * 0.76) / widest)
                                    .min((h * 0.020).clamp(3.0, 7.0));
                                let line_h = 9.0 * tpx;
                                // A card of its own, above the readout panel:
                                // a note laid over the numbers or the keys is
                                // unreadable exactly when it matters.
                                let block = line_h * lines.len() as f32;
                                let card_y = (h * 0.60).min(
                                    h - block - h * 0.30,
                                );
                                push_rect(
                                    &mut verts,
                                    w * 0.07,
                                    card_y - 14.0,
                                    w * 0.86,
                                    block + 28.0,
                                    6.0,
                                    [0.030, 0.034, 0.042, 0.94],
                                );
                                let base_y = card_y;
                                for (i, l) in lines.iter().enumerate() {
                                    let tw = crate::font::width(l, tpx);
                                    push_text(
                                        &mut verts,
                                        l,
                                        (w - tw) * 0.5,
                                        base_y + line_h * i as f32,
                                        tpx,
                                        kind.colour(),
                                    );
                                }
                            }
                        }
                        if hint {
                            // One card, centred, over a dimmed scene. Big
                            // enough to read at arm's length and short enough
                            // that nobody has to scroll or wait.
                            // A shape 0 rect rounds its corners by a third of
                            // its own size, which on a full-screen wash leaves
                            // the scene showing through at the corners. Shape 6
                            // is a sharp inset box, so the wash is drawn a
                            // fifth larger than the screen and its edge falls
                            // outside the frame.
                            push_rect(
                                &mut verts,
                                -w * 0.1,
                                -h * 0.1,
                                w * 1.2,
                                h * 1.2,
                                6.0,
                                [0.02, 0.03, 0.05, 0.90],
                            );
                            let lines = [
                                "DRAG TO LOOK AROUND",
                                "TAP AN OBJECT TO PICK IT",
                                "DRAG IT TO MOVE IT",
                                "PINCH AND TWIST ON IT",
                            ];
                            let widest = lines
                                .iter()
                                .map(|l| l.chars().count())
                                .max()
                                .unwrap_or(1) as f32;
                            // Sized from the longest line, so it always fits.
                            let px = ((w * 0.76) / (widest * 6.0)).min(h * 0.0075);
                            let line_h = 6.6 * px;
                            let gap = px * 4.0;
                            let title_px = px * 1.5;
                            let foot_px = px * 0.85;
                            let block = 7.0 * title_px
                                + gap * 2.0
                                + line_h * 4.0
                                + gap * 3.0
                                + 7.0 * foot_px;
                            let mut y = (h - block) * 0.42;
                            let title = "SCENE STUDIO";
                            let tw = crate::font::width(title, title_px);
                            push_text(
                                &mut verts,
                                title,
                                (w - tw) * 0.5,
                                y,
                                title_px,
                                [0.96, 0.97, 1.0, 0.98],
                            );
                            y += 7.0 * title_px + gap * 2.0;
                            for l in lines.iter() {
                                let lw = crate::font::width(l, px);
                                push_text(
                                    &mut verts,
                                    l,
                                    (w - lw) * 0.5,
                                    y,
                                    px,
                                    [0.88, 0.91, 0.98, 0.96],
                                );
                                y += line_h + gap * 0.75;
                            }
                            y += gap * 0.6;
                            let foot = "TAP ANYWHERE TO START";
                            let fw = crate::font::width(foot, foot_px);
                            push_text(
                                &mut verts,
                                foot,
                                (w - fw) * 0.5,
                                y,
                                foot_px,
                                [0.95, 0.72, 0.32, 0.95],
                            );
                        }
                        if let Some(note) = backend_note.filter(|_| SHOW_PATH_BANNER) {
                            // A line for me, not for him: "GLES3 RENDERER
                            // CRASHED - SIMPLE PATH" across the top of a build
                            // a person runs reads as a broken app, and it is
                            // an internal note about which path drew the frame.
                            // The trace and the log still carry it.
                            let px = (h / 190.0).clamp(1.9, 3.2);
                            push_text(
                                &mut verts,
                                note,
                                px * 3.2,
                                px * 3.2,
                                px,
                                [0.95, 0.82, 0.46, 0.88],
                            );
                        }
                        // The launch line, over everything. It stays while
                        // anything is wrong, whatever the clock says: a screen
                        // that is failing is the one that needs to say why, and
                        // a timer that expires before the failure arrives is
                        // worse than no line at all.
                        if editor_first_frame.is_none() {
                            let now = Instant::now();
                            editor_first_frame = Some(now);
                            toast_until = Some(now + Duration::from_secs(30));
                            next_toast = now;
                        }
                        if let Some(until) = toast_until.filter(|_| fail.is_some() || panic_count > 0)
                        {
                            let now = Instant::now();
                            if now < until && now >= next_toast {
                                next_toast = now + Duration::from_secs(4);
                                let failure = if let Some(f) = &fail {
                                    Some(format!("{} {}", f.code, f.note))
                                } else if panic_count > 0 {
                                    Some(format!("{} PANIC(S) CONTAINED", panic_count))
                                } else {
                                    None
                                };
                                crate::readout::toast(&toast_summary(
                                    path_note,
                                    failure.as_deref().or(backend_note),
                                ));
                            }
                        }
                        // A real failure, not a note about which renderer is
                        // drawing: the path belongs in the trace, not on his
                        // screen.
                        let trouble = fail.is_some() || panic_count > 0 || scene_error != 0;
                        let young = editor_first_frame
                            .map(|t| t.elapsed() < startup_for)
                            .unwrap_or(true);
                        if trouble || (STARTUP_ALWAYS && young) {
                            let px = (h / 175.0).clamp(2.0, 3.4);
                            let step = px * 8.6;
                            let mut y = px * 3.2;
                            if backend_note.is_some() {
                                y += step;
                            }
                            let failure = if let Some(f) = &fail {
                                format!("{} {}", f.code, f.note)
                            } else if panic_count > 0 {
                                format!("{} PANIC(S) CONTAINED", panic_count)
                            } else {
                                "NONE".to_string()
                            };
                            let name = current.clone().unwrap_or_else(|| "NEW".to_string());
                            push_startup(
                                &mut verts,
                                w,
                                h,
                                px,
                                step,
                                VERSION_TEXT,
                                path_note,
                                &name,
                                scene.file.prims.len(),
                                &failure,
                            );
                        }
                        if demo_card {
                            // The credits for the models that ship in the app.
                            // A tap anywhere puts them away.
                            verts.extend_from_slice(&credits_card(w, h));
                        }
                        if objects_open {
                            let ui = objects_ui(w, h);
                            push_rect(
                                &mut verts,
                                -w * 0.1,
                                -h * 0.1,
                                w * 1.2,
                                h * 1.2,
                                6.0,
                                [0.02, 0.03, 0.05, 0.88],
                            );
                            push_rect(
                                &mut verts,
                                ui.panel[0],
                                ui.panel[1],
                                ui.panel[2],
                                ui.panel[3],
                                0.0,
                                [0.07, 0.08, 0.11, 0.98],
                            );
                            let tpx = (h * 0.0075).clamp(4.0, 9.0);
                            let tw = crate::font::width("MODELS", tpx);
                            push_text(
                                &mut verts,
                                "MODELS",
                                ui.panel[0] + (ui.panel[2] - tw) * 0.5,
                                ui.panel[1] + tpx * 4.5,
                                tpx,
                                [0.96, 0.97, 1.0, 0.98],
                            );
                            for (slot, rect) in ui.slots.iter() {
                                push_rect(
                                    &mut verts,
                                    rect[0],
                                    rect[1],
                                    rect[2],
                                    rect[3],
                                    0.0,
                                    [0.12, 0.14, 0.19, 0.95],
                                );
                                let name = crate::shapes::library_name(*slot);
                                let lpx = (rect[3] * 0.30).clamp(3.0, 8.0);
                                let lw = crate::font::width(name, lpx);
                                push_text(
                                    &mut verts,
                                    name,
                                    rect[0] + (rect[2] - lw) * 0.5,
                                    rect[1] + (rect[3] - 7.0 * lpx) * 0.5,
                                    lpx,
                                    [0.93, 0.95, 1.0, 0.97],
                                );
                            }
                            for (label, rect, tint) in [
                                ("FROM FILE", ui.from_file, [0.14, 0.17, 0.24, 0.95]),
                                ("CLOSE", ui.close, [0.22, 0.15, 0.15, 0.95]),
                            ] {
                                push_rect(
                                    &mut verts,
                                    rect[0],
                                    rect[1],
                                    rect[2],
                                    rect[3],
                                    0.0,
                                    tint,
                                );
                                // Never wider than the button: a label that
                                // spills into its neighbour is worse than a
                                // smaller one.
                                let lpx = (rect[3] * 0.30)
                                    .min(rect[2] / (6.2 * label.chars().count() as f32))
                                    .clamp(2.6, 8.0);
                                let lw = crate::font::width(label, lpx);
                                push_text(
                                    &mut verts,
                                    label,
                                    rect[0] + (rect[2] - lw) * 0.5,
                                    rect[1] + (rect[3] - 7.0 * lpx) * 0.5,
                                    lpx,
                                    [0.93, 0.95, 1.0, 0.97],
                                );
                            }
                        }
                        if scenes_open {
                            let ui = scene_ui(w, h, &scene_list);
                            push_rect(
                                &mut verts,
                                -w * 0.1,
                                -h * 0.1,
                                w * 1.2,
                                h * 1.2,
                                6.0,
                                [0.02, 0.03, 0.05, 0.86],
                            );
                            push_rect(
                                &mut verts,
                                ui.panel[0],
                                ui.panel[1],
                                ui.panel[2],
                                ui.panel[3],
                                0.0,
                                [0.07, 0.08, 0.11, 0.97],
                            );
                            let tpx = (h * 0.0075).clamp(4.0, 9.0);
                            let tw = crate::font::width("SCENES", tpx);
                            push_text(
                                &mut verts,
                                "SCENES",
                                ui.panel[0] + (ui.panel[2] - tw) * 0.5,
                                ui.panel[1] + tpx * 4.5,
                                tpx,
                                [0.96, 0.97, 1.0, 0.98],
                            );
                            if scene_list.is_empty() {
                                let msg = "NO SAVED SCENES";
                                let mpx = (h * 0.0050).clamp(3.0, 7.0);
                                let mw = crate::font::width(msg, mpx);
                                push_text(
                                    &mut verts,
                                    msg,
                                    ui.panel[0] + (ui.panel[2] - mw) * 0.5,
                                    ui.panel[1] + ui.panel[3] * 0.42,
                                    mpx,
                                    [0.70, 0.75, 0.85, 0.95],
                                );
                            }
                            for (name, rect) in ui.rows.iter() {
                                let open = current.as_deref() == Some(name.as_str());
                                let bg = if open {
                                    [0.20, 0.29, 0.44, 0.96]
                                } else {
                                    [0.12, 0.14, 0.19, 0.92]
                                };
                                push_rect(&mut verts, rect[0], rect[1], rect[2], rect[3], 0.0, bg);
                                let lpx = (rect[3] * 0.30).clamp(3.0, 8.0);
                                let lw = crate::font::width(name, lpx);
                                push_text(
                                    &mut verts,
                                    name,
                                    rect[0] + (rect[2] - lw) * 0.5,
                                    rect[1] + (rect[3] - 7.0 * lpx) * 0.5,
                                    lpx,
                                    [0.93, 0.95, 1.0, 0.97],
                                );
                            }
                            // One size for all three actions, set by the
                            // longest label, so the row reads as one bar.
                            let widest_action = ui
                                .actions
                                .iter()
                                .map(|(l, _)| l.chars().count())
                                .max()
                                .unwrap_or(1) as f32;
                            let apx = ((ui.actions[0].1[2] * 0.86)
                                / (widest_action * 6.0))
                                .min(ui.actions[0].1[3] * 0.34)
                                .clamp(2.2, 7.0);
                            for (label, rect) in ui.actions.iter() {
                                push_rect(
                                    &mut verts,
                                    rect[0],
                                    rect[1],
                                    rect[2],
                                    rect[3],
                                    0.0,
                                    [0.17, 0.20, 0.27, 0.97],
                                );
                                let lpx = apx;
                                let lw = crate::font::width(label, lpx);
                                push_text(
                                    &mut verts,
                                    label,
                                    rect[0] + (rect[2] - lw) * 0.5,
                                    rect[1] + (rect[3] - 7.0 * lpx) * 0.5,
                                    lpx,
                                    [0.92, 0.94, 1.0, 0.97],
                                );
                            }
                        }
                        let progress = match &export_state {
                            ExportState::Running(job) => job.progress(),
                            ExportState::Finished(..) => 1.0,
                            ExportState::Idle => 0.0,
                        };
                        if scene_error != 0 {
                            // The scene pass raised a GL error: say so on the
                            // screen instead of leaving a black rectangle. A
                            // black screen with the reason on it is worth ten
                            // without one.
                            let (dw, dh) = r.dims();
                            verts.clear();
                            push_rect(&mut verts, 0.0, 0.0, dw as f32, dh as f32, 0.0, APP_BG);
                            let px = (dh as f32 / 150.0).clamp(2.4, 4.6);
                            let mut y = dh as f32 * 0.30;
                            for l in [
                                format!("SCENE PASS FAILED  GL ERROR {:#06x}", scene_error),
                                format!("BUILD {}  PATH {}", VERSION_TEXT, path_note),
                                "SEND A SCREENSHOT OF THIS SCREEN".to_string(),
                            ]
                            .iter()
                            {
                                push_text(&mut verts, l, px * 4.0, y, px, [0.97, 0.87, 0.87, 1.0]);
                                y += px * 9.0;
                            }
                        }
                        if DIAGNOSTIC {
                            let (dw, dh) = r.dims();
                            verts.clear();
                            let mut lines: Vec<String> = Vec::new();
                            if !device_line.is_empty() {
                                lines.push(device_line.clone());
                            }
                            if let Some(g) = &gl {
                                let (rend, vers, glsl) = unsafe {
                                    (
                                        g.get_parameter_string(glow::RENDERER),
                                        g.get_parameter_string(glow::VERSION),
                                        g.get_parameter_string(glow::SHADING_LANGUAGE_VERSION),
                                    )
                                };
                                lines.push(format!("GL_RENDERER {}", rend));
                                lines.push(format!("GL_VERSION {}", vers));
                                lines.push(format!("GLSL {}", glsl));
                            }
                            lines.push(e.config_report());
                            lines.push(format!("SURFACE {}x{}", dw, dh));
                            lines.push(format!("FRAME {}  GL ERROR {}", frame_no, last_gl_error));
                            lines.push(format!("PATH {}", path_note));
                            let header = format!("SCENE STUDIO {} {}", VERSION_TEXT, path_note);
                            let px = (dh as f32 / 170.0).clamp(2.2, 4.2);
                            let room = dw as f32 - px * 8.0;
                            let mut wrapped: Vec<String> = Vec::new();
                            for l in lines.iter() {
                                wrapped.extend(wrap_line(l, px, room));
                            }
                            push_rect(&mut verts, 0.0, 0.0, dw as f32, dh as f32, 0.0, APP_BG);
                            let mut hpx = ((dh as f32 * 0.075).max(72.0) * 0.055)
                                .clamp(3.0, 7.0);
                            while hpx > 3.0
                                && crate::font::width(&header, hpx) > dw as f32 * 0.88
                            {
                                hpx -= 0.25;
                            }
                            push_text(
                                &mut verts,
                                &header,
                                dw as f32 * 0.06,
                                hpx * 2.2,
                                hpx,
                                [0.95, 0.96, 1.0, 0.96],
                            );
                            let mut y = hpx * 11.0;
                            for l in wrapped.iter() {
                                push_text(
                                    &mut verts,
                                    l,
                                    px * 4.0,
                                    y,
                                    px,
                                    [0.88, 0.92, 1.0, 0.94],
                                );
                                y += px * 9.0;
                            }
                        }
                        // The title is burned in, so he sees it here too, but
                        // not over a running preview: that frame is the film.
                        if !scene.playing {
                            if let Some(t) = &scene.file.title {
                                // The editor's bottom is above the keys: the
                                // film has no keys, but this frame does.
                                // Inside the preview box, at the same
                                // fraction the export uses, so the middle of
                                // the box is the middle of his video.
                                let (bx, by, bw, bh) = preview_box(
                                    dw as f32,
                                    dh as f32,
                                    scene.file.export_aspect,
                                    scene.menu_open,
                                    scene.playing,
                                );
                                let mut card = title_card(bw, bh, &t.text, t.place, 0.87);
                                for v in card.chunks_mut(11) {
                                    v[0] += bx;
                                    v[1] += by;
                                }
                                r.draw_ui(&card, 0.0);
                            }
                        }
                        // Every rectangle this frame filled has been
                        // registered; two that intersect are named here, once.
                        crate::layout::report();
                        r.draw_ui(&verts, progress);
                    }
                        None => {
                            // No renderer: the failure screen names the step
                            // and the reason, and the app stays up, so a
                            // screenshot is a diagnosis. Four frames a second
                            // is enough for something that never changes, and
                            // it keeps a phone from redrawing a still image
                            // sixty times a second.
                            if Instant::now() >= next_failure_paint {
                                next_failure_paint =
                                    Instant::now() + Duration::from_millis(250);
                                if let Some(gl) = &gl {
                                    let (w, h) = e.surface_size(window_surface);
                                    match &fail {
                                        Some(f) => gfx::failure(
                                            gl,
                                            w,
                                            h,
                                            crate::stage::get(),
                                            crate::stage::TOTAL,
                                            f,
                                        ),
                                        None => gfx::clear(gl, FAIL_RENDERER),
                                    }
                                }
                            } else {
                                held_frame = true;
                            }
                        }
                    }
                }
                // The last thing drawn, so nothing can cover it: one triangle,
                // one shader, no uniforms. Bright green means raw GL output
                // reaches this window; anything else means the window is the
                // suspect and the drawing is not.
                if RAW_TRIANGLE && !raw_tried {
                    raw_tried = true;
                    if let Some(g) = &gl {
                        raw = crate::rawprobe::RawTriangle::new(g);
                        crate::early::mark(if raw.is_some() {
                            "raw triangle: program built"
                        } else {
                            "raw triangle: program FAILED to build"
                        });
                    }
                }
                if let (Some(r), Some(g)) = (raw.as_ref(), gl.as_ref()) {
                    let (rw, rh) = e.surface_size(window_surface);
                    let err = r.draw(g, rw, rh);
                    if frame_no < 3 {
                        crate::early::mark(&format!(
                            "raw triangle drawn {}x{} in {}, gl error {:#06x}",
                            rw, rh, crate::rawprobe::COLOUR, err
                        ));
                        // What is actually in the buffer we are about to hand
                        // to the compositor. Green here and black on the glass
                        // means the drawing is right and the presentation is
                        // the fault.
                        let mut px = [0u8; 4];
                        unsafe {
                            // The read has to wait for the draw: a read straight
                            // after a draw can return the previous contents.
                            g.finish();
                            g.read_pixels(
                                rw / 2,
                                rh / 2,
                                1,
                                1,
                                glow::RGBA,
                                glow::UNSIGNED_BYTE,
                                glow::PixelPackData::Slice(Some(&mut px)),
                            );
                        }
                        crate::early::mark(&format!(
                            "centre pixel before swap reads R{} G{} B{} A{}",
                            px[0], px[1], px[2], px[3]
                        ));
                    }
                }
                if !held_frame {
                    match e.swap(window_surface) {
                        Ok(()) => {
                            frame_no = frame_no.wrapping_add(1);
                            heartbeat(frame_no);
                            if !identity_logged && !surface_window_ptr.is_null() {
                                identity_logged = true;
                                let (qw, qh) = e.surface_size(window_surface);
                                crate::early::mark(&format!(
                                    "first swap: swapping egl surface {:#x}, created from window {:#x} at frame {}, eglQuerySurface says {}x{}, window says {}x{} format {}",
                                    window_surface as usize,
                                    surface_window_ptr as usize,
                                    surface_created_at,
                                    qw,
                                    qh,
                                    crate::paint::window_width(surface_window_ptr),
                                    crate::paint::window_height(surface_window_ptr),
                                    crate::paint::window_format(surface_window_ptr),
                                ));
                            }
                            if frame_no <= 3 {
                                // A black screen has to be diagnosable from the
                                // record alone: how big the viewport was, how
                                // many draw calls the frame issued, and what GL
                                // said about them.
                                let (vw, vh) = e.surface_size(window_surface);
                                crate::early::mark(&format!(
                                    "frame {}: viewport {}x{}, draw calls {}, gl error after draws {:#06x}, swap ok, generation {}",
                                    frame_no,
                                    vw,
                                    vh,
                                    crate::gfx::draws_taken(),
                                    last_gl_error,
                                    crate::surfaceview::generation()
                                ));
                            }
                        }
                        Err(code) => {
                            // The surface is dead: take it down and let the
                            // loop attach a fresh one rather than drawing
                            // into it for another thousand frames.
                            egl_swap_error = code;
                            trace::line(&format!("swap failed with {}", code));
                            e.release_current();
                            e.destroy_surface(window_surface);
                            window_surface = std::ptr::null_mut();
                            surface_tried_565 = false;
                            surface_format_set = false;
                            renderer = None;
                            built_surface = false;
                            renderer_pending = true;
                        }
                    }
                }
                // A frame of the real scene is on screen: that is the last
                // step, and the Java layer takes its lines away.
                if renderer.is_some() && fail.is_none() {
                    crate::stage::set(crate::stage::SCENE);
                }
            }
        }
        }));
        if let Err(p) = frame {
            let note = panic_note(&p);
            panic_count += 1;
            trace::line(&format!("a frame panicked and was contained: {}", note));
            if !safe_retried {
                // Retry once without the parts a mobile driver is most likely
                // to trip over: no shadow pass, no shadow map, and an empty
                // contact-shadow table. If that draws, we keep drawing it and
                // the screen says so.
                safe_retried = true;
                if let Some(r) = renderer.as_mut() {
                    r.set_safe(true);
                }
                backend_note = Some("SAFE MODE - SHADOWS OFF");
                trace::line("retrying with shadows off and the primitive table empty");
            } else {
                // Twice is a real fault. Stop drawing the scene and put the
                // panic's own first lines on the screen; a colour nobody can
                // name is not a diagnosis.
                stopped = true;
                panic_lines = note.lines().take(3).map(|l| l.to_string()).collect();
                trace::line("second panic: stopping the scene and showing the message");
            }
        }
    }

    trace::line("activity destroyed, leaving the loop");
    if let Some(e) = &egl {
        e.teardown();
    }
}

/// The GL state every draw depends on, in one line.
///
/// glClear ignores all of it: the colour mask, the depth test, blending, the
/// scissor and culling do not apply to a clear. So a screen that shows the clear
/// and none of the draws points at exactly this state, and a draw with a zero
/// vertex count produces the same picture with no error at all.
fn gl_state_line(gl: &glow::Context) -> String {
    unsafe {
        let mask = gl.get_parameter_bool_array::<4>(0x0C23);
        let mut viewport = [0i32; 4];
        gl.get_parameter_i32_slice(0x0BA2, &mut viewport);
        let mut scissor = [0i32; 4];
        gl.get_parameter_i32_slice(0x0C10, &mut scissor);
        let mut blend_colour = [0f32; 4];
        gl.get_parameter_f32_slice(0x8005, &mut blend_colour);
        let mut depth_range = [0f32; 2];
        gl.get_parameter_f32_slice(0x0B70, &mut depth_range);
        format!(
            "state: colour mask {:?}, viewport {:?}, scissor {} {:?}, blend {} src_rgb {:#06x} dst_rgb {:#06x} src_a {:#06x} dst_a {:#06x} colour {:?}, depth test {} func {:#06x} write {} range {:?} clear {}, cull {} mode {:#06x} front {:#06x}, bound framebuffer {}",
            mask,
            viewport,
            gl.get_parameter_bool(0x0C11),
            scissor,
            gl.get_parameter_bool(0x0BE2),
            gl.get_parameter_i32(0x80C9),
            gl.get_parameter_i32(0x80C8),
            gl.get_parameter_i32(0x80CB),
            gl.get_parameter_i32(0x80CA),
            blend_colour,
            gl.get_parameter_bool(0x0B71),
            gl.get_parameter_i32(0x0B74),
            gl.get_parameter_bool(0x0B72),
            depth_range,
            gl.get_parameter_f32(0x0B73),
            gl.get_parameter_bool(0x0B44),
            gl.get_parameter_i32(0x0B45),
            gl.get_parameter_i32(0x0B46),
            match gl.get_parameter_framebuffer(0x8CA6) {
                Some(f) => format!("{:?}", f),
                None => "none (the window)".to_string(),
            },
        )
    }
}

/// A line for the first three frames and every sixtieth after that: whether the
/// loop is turning at all, and how far it has got.
fn heartbeat(n: u64) {
    if n <= 3 || n % 60 == 0 {
        // Queued, not written here: this runs in the middle of a frame.
        crate::early::queue(&format!("frame {} presented", n));
    }
}

/// One bit, one question: does a plain clear of the window reach the screen?
///
/// Everything the scene does is skipped here: no scene shaders, no camera, no
/// depth, no post pass. Set the viewport, clear to red, present, and write what
/// the driver said about each of those calls. Red on the phone means drawing
/// and presentation work and the fault is in the scene or the camera; black
/// means the fault is in how pixels get to the window. It never returns, so
/// this build asks that question and nothing else.
fn red_probe(e: &Egl, surface: EGLSurface, gl: Option<&std::rc::Rc<glow::Context>>) -> ! {
    let current = e.make_current(surface);
    let gl: std::rc::Rc<glow::Context> = match gl {
        Some(g) => std::rc::Rc::clone(g),
        None => std::rc::Rc::new(egl::load_gl()),
    };
    let (sw, sh) = e.surface_size(surface);
    crate::early::mark(&format!(
        "PROBE start: make_current={} surface={}x{}",
        current, sw, sh
    ));
    let mut frame: u64 = 0;
    loop {
        frame = frame.wrapping_add(1);
        let (w, h) = e.surface_size(surface);
        let (e_view, e_colour, e_clear) = unsafe {
            gl.viewport(0, 0, w, h);
            let e_view = gl.get_error();
            gl.clear_color(1.0, 0.0, 0.0, 1.0);
            let e_colour = gl.get_error();
            gl.clear(glow::COLOR_BUFFER_BIT);
            let e_clear = gl.get_error();
            (e_view, e_colour, e_clear)
        };
        let swap = e.swap(surface);
        let swap_error = egl::last_error();
        if frame <= 3 {
            crate::early::mark(&format!(
                "PROBE frame {}: viewport set {}x{}, gl error after viewport {:#06x}, after clear_color {:#06x}, after clear {:#06x}, swap {:?}, egl error {:#06x}",
                frame, w, h, e_view, e_colour, e_clear, swap, swap_error
            ));
        } else if frame % 60 == 0 {
            crate::early::mark(&format!(
                "PROBE frame {}: swap {:?}, egl error {:#06x}",
                frame, swap, swap_error
            ));
        }
        std::thread::sleep(Duration::from_millis(16));
    }
}
