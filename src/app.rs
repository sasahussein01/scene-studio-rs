//! App loop: lifecycle, touch, scene state, export state machine.

use std::ffi::c_void;
use std::fs::File;
use std::os::unix::io::AsRawFd;
use std::time::{Duration, Instant};

use android_activity::input::{InputEvent, MotionAction};
use android_activity::{AndroidApp, InputStatus, MainEvent, PollEvent};
use glam::Vec3;

use crate::egl::{self, Egl, EGLSurface};
use crate::export::ExportJob;
use crate::gfx::{Camera, Renderer};

/// Shown as that many pips in the top left corner, so a build can be told
/// apart on a phone without any text rendering.
const VERSION_MINOR: usize = 2;

const EXPORT_W: i32 = 1920;
const EXPORT_H: i32 = 1080;
const EXPORT_FPS: i32 = 30;
const EXPORT_SECONDS: i32 = 6;

const PALETTE: [[f32; 3]; 6] = [
    [0.85, 0.30, 0.22],
    [0.20, 0.55, 0.85],
    [0.30, 0.75, 0.45],
    [0.90, 0.70, 0.20],
    [0.65, 0.35, 0.80],
    [0.85, 0.85, 0.88],
];

struct Scene {
    cubes: Vec<(Vec3, Vec3)>,
    next_color: usize,
}

impl Scene {
    fn empty() -> Scene {
        Scene {
            cubes: Vec::new(),
            next_color: 0,
        }
    }

    fn new() -> Scene {
        let mut scene = Scene::empty();
        scene.add_cube();
        scene.add_cube();
        scene
    }

    fn add_cube(&mut self) {
        let c = PALETTE[self.next_color % PALETTE.len()];
        self.next_color += 1;
        let n = self.cubes.len() as f32;
        let angle = n * 1.1;
        let radius = 1.6 + 0.45 * n;
        let pos = Vec3::new(angle.cos() * radius, 0.6, angle.sin() * radius);
        self.cubes.push((pos, Vec3::new(c[0], c[1], c[2])));
        if self.cubes.len() > 24 {
            self.cubes.remove(0);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    AddCube,
    ResetCamera,
    Export,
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
}

enum ExportState {
    Idle,
    Running(ExportJob),
    Finished(Instant, String),
}

fn build_buttons(width: f32, height: f32) -> Vec<Button> {
    let size = (height * 0.082).clamp(84.0, 132.0);
    let pad = size * 0.30;
    let y = height - size - pad * 1.6;
    let mut x = pad;
    let mut out = Vec::new();
    out.push(Button {
        x,
        y,
        w: size,
        h: size,
        action: Action::AddCube,
        shape: 2.0,
        tint: [0.12, 0.13, 0.16, 0.92],
        icon: [0.90, 0.92, 0.96, 1.0],
    });
    x += size + pad;
    out.push(Button {
        x,
        y,
        w: size,
        h: size,
        action: Action::ResetCamera,
        shape: 5.0,
        tint: [0.12, 0.13, 0.16, 0.92],
        icon: [0.90, 0.92, 0.96, 1.0],
    });
    x += size + pad;
    out.push(Button {
        x,
        y,
        w: size,
        h: size,
        action: Action::Export,
        shape: 3.0,
        tint: [0.86, 0.40, 0.16, 0.95],
        icon: [1.0, 0.97, 0.94, 1.0],
    });
    let _ = width;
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
        verts.extend_from_slice(&[px, py, color[0], color[1], color[2], color[3], lx, ly, shape]);
    }
}

fn push_quad(verts: &mut Vec<f32>, b: &Button, shape: f32, color: [f32; 4], inset: f32) {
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

fn hit(buttons: &[Button], x: f32, y: f32) -> Option<Action> {
    for b in buttons {
        if x >= b.x && x <= b.x + b.w && y >= b.y && y <= b.y + b.h {
            return Some(b.action);
        }
    }
    None
}


/// The scene lives in the app's own files directory: no permission, and it
/// survives the app being closed.
fn scene_path(app: &AndroidApp) -> Option<std::path::PathBuf> {
    app.internal_data_path().map(|dir| dir.join("scene.txt"))
}

fn save_scene(app: &AndroidApp, scene: &Scene) {
    let path = match scene_path(app) {
        Some(p) => p,
        None => return,
    };
    let mut text = String::from("scenestudio 1\n");
    for (pos, color) in &scene.cubes {
        text.push_str(&format!(
            "{:.4} {:.4} {:.4} {:.4} {:.4} {:.4}\n",
            pos.x, pos.y, pos.z, color.x, color.y, color.z
        ));
    }
    match std::fs::write(&path, text) {
        Ok(_) => log::info!("scene saved: {} primitives", scene.cubes.len()),
        Err(e) => log::error!("scene save failed: {}", e),
    }
}

fn load_scene(app: &AndroidApp) -> Option<Scene> {
    let path = scene_path(app)?;
    let text = std::fs::read_to_string(&path).ok()?;
    let mut lines = text.lines();
    if lines.next()? != "scenestudio 1" {
        log::warn!("scene file has an unknown header, starting fresh");
        return None;
    }
    let mut scene = Scene::empty();
    for line in lines {
        let nums: Vec<f32> = line
            .split_whitespace()
            .filter_map(|token| token.parse().ok())
            .collect();
        if nums.len() == 6 {
            scene.cubes.push((
                Vec3::new(nums[0], nums[1], nums[2]),
                Vec3::new(nums[3], nums[4], nums[5]),
            ));
        }
    }
    if scene.cubes.is_empty() {
        return None;
    }
    scene.next_color = scene.cubes.len();
    log::info!("scene loaded: {} primitives", scene.cubes.len());
    Some(scene)
}

fn start_export(app: &AndroidApp, egl: &Egl) -> Option<ExportJob> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let name = format!("scene-{}.mp4", stamp);
    let frames = EXPORT_SECONDS * EXPORT_FPS;

    // The gallery first: a video he cannot find is worse than no video. If
    // MediaStore refuses (old Android, no scoped storage) fall back to the
    // app's own folder so the export still lands somewhere.
    crate::mediastore::start_export_service();
    let mut job = if let Some(target) = crate::mediastore::create_video(&name) {
        ExportJob::new(
            EXPORT_W,
            EXPORT_H,
            EXPORT_FPS,
            frames,
            target.uri,
            None,
            target.fd,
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
            EXPORT_W,
            EXPORT_H,
            EXPORT_FPS,
            frames,
            path.to_string_lossy().to_string(),
            Some(file),
            fd,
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

pub fn run(app: AndroidApp) {
    let egl = match Egl::new() {
        Some(e) => e,
        None => {
            log::error!("no EGL, giving up");
            return;
        }
    };
    let gl = std::rc::Rc::new(egl::load_gl());
    let mut renderer: Option<Renderer> = None;
    let mut window_surface: EGLSurface = std::ptr::null_mut();
    let mut camera = Camera::new();
    let mut scene = load_scene(&app).unwrap_or_else(Scene::new);
    let mut export_state = ExportState::Idle;
    let mut dragging = false;
    let mut last_touch = (0.0f32, 0.0f32);
    let mut active_button: Option<Action> = None;
    let mut pinch_distance: Option<f32> = None;
    let mut buttons: Vec<Button> = Vec::new();
    let mut quit = false;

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

        if created {
            if let Some(window) = app.native_window() {
                let s = egl.create_window_surface(window.ptr().as_ptr() as *mut c_void);
                if !s.is_null() && egl.make_current(s) {
                    window_surface = s;
                    let (w, h) = egl.surface_size(s);
                    match &mut renderer {
                        Some(r) => r.resize(w, h),
                        None => renderer = Some(Renderer::new(std::rc::Rc::clone(&gl), w, h)),
                    }
                    buttons = build_buttons(w as f32, h as f32);
                } else {
                    log::error!("window surface failed");
                }
            }
        }

        if destroyed {
            egl.release_current();
            if !window_surface.is_null() {
                egl.destroy_surface(window_surface);
                window_surface = std::ptr::null_mut();
            }
        }

        // ---- input
        if let Ok(mut iter) = app.input_events_iter() {
            while iter.next(|event| {
                if let InputEvent::MotionEvent(m) = event {
                    match m.action() {
                        MotionAction::Down => {
                            let p = m.pointer_at_index(0);
                            last_touch = (p.x(), p.y());
                            active_button = hit(&buttons, last_touch.0, last_touch.1);
                            dragging = active_button.is_none();
                            pinch_distance = None;
                        }
                        MotionAction::PointerDown => {
                            pinch_distance = Some(distance_between(m));
                        }
                        MotionAction::Move => {
                            if m.pointer_count() >= 2 {
                                let d = distance_between(m);
                                if let Some(prev) = pinch_distance {
                                    if d > 1.0 && prev > 1.0 {
                                        camera.distance =
                                            (camera.distance * prev / d).clamp(2.5, 40.0);
                                    }
                                }
                                pinch_distance = Some(d);
                            } else if dragging {
                                let p = m.pointer_at_index(0);
                                let (x, y) = (p.x(), p.y());
                                let dx = x - last_touch.0;
                                let dy = y - last_touch.1;
                                camera.yaw -= dx * 0.006;
                                camera.pitch =
                                    (camera.pitch + dy * 0.005).clamp(-0.35, 1.45);
                                last_touch = (x, y);
                            }
                        }
                        MotionAction::Up => {
                            if let Some(action) = active_button {
                                let p = m.pointer_at_index(0);
                                if hit(&buttons, p.x(), p.y()) == Some(action) {
                                    match action {
                                        Action::AddCube => {
                                            scene.add_cube();
                                            save_scene(&app, &scene);
                                        }
                                        Action::ResetCamera => camera = Camera::new(),
                                        Action::Export => {
                                            if matches!(export_state, ExportState::Idle) {
                                                match start_export(&app, &egl) {
                                                    Some(job) => {
                                                        export_state = ExportState::Running(job)
                                                    }
                                                    None => log::error!("export could not start"),
                                                }
                                            } else {
                                                log::info!("export already running");
                                            }
                                        }
                                    }
                                }
                            }
                            active_button = None;
                            dragging = false;
                            pinch_distance = None;
                        }
                        MotionAction::Cancel | MotionAction::PointerUp => {
                            active_button = None;
                            dragging = false;
                            pinch_distance = None;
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
                if let Some(r) = &mut renderer {
                    if egl.make_current(job.surface) {
                        let t = job.frame as f32 / job.total.max(1) as f32;
                        let cam = Camera {
                            yaw: camera.yaw + t * std::f32::consts::TAU,
                            pitch: camera.pitch * 0.6 + 0.28,
                            distance: camera.distance,
                            target: camera.target,
                        };
                        r.draw(&cam, &scene.cubes, 0.18, job.width, job.height);
                        egl.presentation_time(job.surface, job.presentation_time_ns());
                        egl.swap(job.surface);
                        job.drain(0);
                        job.frame += 1;
                    } else {
                        log::error!("cannot bind encoder surface");
                        finished = true;
                    }
                }
            } else {
                finished = true;
            }
        }

        if finished {
            if let ExportState::Running(job) = std::mem::replace(&mut export_state, ExportState::Idle) {
                let surface = job.surface;
                egl.release_current();
                egl.destroy_surface(surface);
                let path = job.finish();
                crate::mediastore::stop_export_service();
                export_state = ExportState::Finished(Instant::now(), path);
            }
            if !window_surface.is_null() {
                egl.make_current(window_surface);
            }
        }

        if let ExportState::Finished(at, _) = &export_state {
            if at.elapsed() > Duration::from_secs(4) {
                export_state = ExportState::Idle;
            }
        }

        // ---- draw the window frame
        if window_surface.is_null() {
            // Backgrounded: no window to draw into. Sleep instead of
            // spinning so the app is not burning a core behind his back.
            std::thread::sleep(Duration::from_millis(16));
        }
        if let Some(r) = &mut renderer {
            if !window_surface.is_null() && egl.make_current(window_surface) {
                r.draw(&camera, &scene.cubes, 0.35, r.width, r.height);
                let mut verts = Vec::new();
                for b in &buttons {
                    push_quad(&mut verts, b, 0.0, b.tint, 0.0);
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
                    push_quad(&mut verts, b, shape, icon, 0.34);
                }
                // version pips, top left: one small square per minor version
                let pip = 16.0;
                for i in 0..VERSION_MINOR {
                    push_rect(
                        &mut verts,
                        24.0 + i as f32 * (pip + 8.0),
                        48.0,
                        pip,
                        pip,
                        0.0,
                        [0.85, 0.88, 0.95, 0.85],
                    );
                }
                let progress = match &export_state {
                    ExportState::Running(job) => job.progress(),
                    ExportState::Finished(..) => 1.0,
                    ExportState::Idle => 0.0,
                };
                r.draw_ui(&verts, progress);
                egl.swap(window_surface);
            }
        }
    }

    egl.teardown();
}
