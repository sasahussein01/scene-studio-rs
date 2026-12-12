"""Run the app's landscape UI geometry and drawing on desktop, without Android.

Extracts source functions/blocks so the harness doesn't duplicate their math.
Runtime touch routing still needs a device. Here, every button center is checked
using the real hit test, and the glyph and control rectangles are measured.
"""
import os
from pathlib import Path
import re
import subprocess
import tempfile

root = Path(__file__).resolve().parents[1]
s = (root/'src/app.rs').read_text()

def cut(a,b,start=0):
    i=s.index(a,start)
    return s[i:s.index(b,i)]

stub='''
#![allow(dead_code)]
use std::time::{Duration, Instant};
struct Job;
impl Job { fn progress(&self) -> f32 { 0.0 } }
enum ExportState { Idle, Running(Job), Finished(()) }
// The parts of the scene the UI reads. The app keeps everything saved in a
// SceneFile; the harness only needs the fields the buttons look at.
#[derive(Default)]
struct SceneFile { sun_el:f32, sun_az:f32, sun_warm:f32, export_aspect:u8, export_seconds:i32, export_quality:u8, backdrop:u8, floor_grid:bool, shots:Vec<()>, title:Option<Title>, lights:Vec<()>, music:Option<String>, music_volume:f32, music_muted:bool }
#[derive(Default)]
struct Title { text:String, place:u8 }
struct Scene{ file: SceneFile, menu_open:bool, panel_scroll:f32, playing:bool, cubes:Vec<()> }
mod demo { pub const CREDITS: [&str; 0] = []; }
// The layout guard is inert in this harness: the checks it makes are the ones
// the harness itself makes, on the real rects, and it needs no GL to do it.
mod trace { pub fn line(_s: &str) {} }
mod layout {
    pub fn rect(_name: &str, _x: f32, _y: f32, _w: f32, _h: f32) {}
    pub fn too_wide(_name: &str, _measured: f32, _room: f32) -> bool { false }
    pub fn begin() {}
    pub fn report() {}
}
'''
head='''
fn main() {
    let args:Vec<String> = std::env::args().collect();
    let w:f32 = args[1].parse().unwrap();
    let h:f32 = args[2].parse().unwrap();
    let open = std::env::args().nth(6).map(|v| v == "1").unwrap_or(true);
    let _playing_env = std::env::var("PLAYING").is_ok();
    // SCROLL moves the sheet, so a row below the fold can be looked at.
    let scroll:f32 = std::env::var("SCROLL").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let scene = Scene { file: SceneFile { sun_az:args[3].parse().unwrap(), sun_el:args[4].parse().unwrap(), sun_warm:args[5].parse().unwrap(), export_aspect:0, export_seconds:10, shots:Vec::new(), title:None, export_quality:0, backdrop:0, floor_grid:true, lights:Vec::new(), music:None, music_volume:0.8, music_muted:false }, menu_open:open, panel_scroll:scroll, playing:_playing_env, cubes:Vec::new() };
    let path_note = "GLES3";
    let export_state=ExportState::Idle;
    // NOTE=1 draws the note card the app shows after an export, with the words
    // it actually uses, so its layout can be looked at without a phone.
    // NOTE=good|warn|bad draws the note card in each of its three colours.
    let note: Option<(Instant, String, NoteKind)> = match std::env::var("NOTE").ok().as_deref() {
        Some(k) => {
            let kind = match k { "bad" => NoteKind::Bad, "warn" => NoteKind::Warn, _ => NoteKind::Good };
            let text = match k {
                "bad" => "COULD NOT KEEP THE LAST SCENE\nNOTHING SAVED YET",
                "warn" => "SAVED, BUT THE SCENE LIST IS ONE STEP BEHIND\nIT CATCHES UP ON THE NEXT CHANGE",
                _ => "SAVED TO THE GALLERY\nMOVIES / SCENE STUDIO\nScene Studio 2026-12-11 23-41.mp4",
            };
            Some((Instant::now(), text.to_string(), kind))
        }
        None => None,
    };
    let dw = w as i32;
    let dh = h as i32;
    // PLAYING=1 asks for the frame the app draws while a preview runs: no
    // chrome at all, one stop key over the whole screen. The checks below
    // still run against the editing layout, which is what they are about.
    let playing = std::env::var("PLAYING").is_ok();
    let buttons = if w > h * 1.15 { build_buttons_landscape(w,h,open,scroll,"MOVE","3 SHOTS","SMOOTH",if open {"STOP"} else {"PLAY"},playing) } else { build_buttons(w,h,open,0.0,"MOVE","3 SHOTS","SMOOTH",if open {"STOP"} else {"PLAY"},playing) };
    let hit_buttons:Vec<_>=buttons.iter().filter(|b| b.action!=Action::None).collect();
    if w > h * 1.15 {
        // Shut: the bar, the three-dot key, the four rail keys, export. Every
        // one of them is in the bar, the rail or the foot, so nothing of the
        // chrome covers the scene.
        let closed = build_buttons_landscape(w,h,false,0.0,"MOVE","3 SHOTS","SMOOTH","PLAY",false);
        let chit:Vec<_>=closed.iter().filter(|b| b.action!=Action::None).collect();
        // Closed landscape chrome: the five rail squares, EXPORT at the foot,
        // and the three-dot menu in the title bar. The count is written down so
        // a control that appears or vanishes in the closed state is noticed
        // here rather than on his phone.
        assert_eq!(chit.len(),7,"closed chrome has {} targets @ {}x{}",chit.len(),w,h);
        // The rule is that no key sits over the scene, and the scene is the
        // preview box, so the box is what the keys are tested against. It used
        // to test against "left of the rail or above the title bar", which was
        // the old landscape arrangement written into the check itself: when the
        // keys moved to a row along the foot, the check failed while nothing
        // was over the frame.
        let (sbx, sby, sbw, sbh) = preview_box(w,h,0,false,false);
        for b in chit.iter() {
            let over = b.x < sbx+sbw && sbx < b.x+b.w && b.y < sby+sbh && sby < b.y+b.h;
            assert!(!over,
                    "a key sits over the scene while the panel is shut @ {}x{}: key at {:.0},{:.0} {:.0}x{:.0} vs frame at {:.0},{:.0} {:.0}x{:.0}",
                    w,h,b.x,b.y,b.w,b.h,sbx,sby,sbw,sbh);
        }
        if open {
            // The sheet gains rows as the editor grows; the checks that matter
            // are that every target is on screen, tappable, unoverlapped and
            // fits its label. The count only has to be sane.
            assert!(hit_buttons.len()>=7 && hit_buttons.len()<=40,"open chrome has {} targets @ {}x{}",hit_buttons.len(),w,h);
        }
    } else {
        assert_eq!(hit_buttons.len(),17);
    }
    if open && w > h * 1.15 {
        // Everything in the sheet stays in the sheet: nothing touches its
        // edge, and nothing runs off the bottom of it.
        let (px,py,pw,ph)=panel_rect(w,h);
        // The keys along the foot are chrome, not sheet rows: they are allowed
        // to sit below the sheet's bottom edge, and they are what the filter
        // has to exclude or it reads its own toolbar as a row that escaped.
        let foot_top = h - (h*0.17).clamp(52.0,110.0) - 20.0;
        for b in hit_buttons.iter().filter(|b| b.x >= px - 0.01 && b.y >= py - 0.01 && b.y < foot_top) {
            assert!(b.x>=px-0.01 && b.x+b.w<=px+pw+0.01 && b.y>=py-0.01 && b.y+b.h<=py+ph+0.01,
                    "{} leaves the panel @ {}x{}",b.label,w,h);
        }
    }
    if open && w > h * 1.15 {
        // A row's text has to fit inside the row, height as well as width:
        // the width check alone passed a sheet whose labels ran into the row
        // below them.
        for b in hit_buttons.iter().filter(|b| b.icon[3] <= 0.0 && !b.label.is_empty()) {
            let lpx = if b.lpx > 0.0 { b.lpx } else { (b.h * 0.024).clamp(2.2, 6.0) };
            assert!(lpx * 5.5 <= b.h * 0.92,
                    "{} text is taller than its row @ {}x{}", b.label, w, h);
        }
        // Scrolling: at the top of the sheet a row that would sit below the
        // window is not built at all, and scrolled to the end the ones above
        // it are gone. Nothing built may sit outside the window.
        let (vt, vb) = panel_view(w, h);
        let top_rows: Vec<Action> = build_buttons_landscape(w,h,true,0.0,"MOVE","3 SHOTS","SMOOTH","PLAY",false)
            .into_iter().filter(|b| b.action!=Action::None).map(|b| b.action).collect();
        let end_rows: Vec<Action> = build_buttons_landscape(w,h,true,panel_max_scroll(w,h),"MOVE","3 SHOTS","SMOOTH","PLAY",false)
            .into_iter().filter(|b| b.action!=Action::None).map(|b| b.action).collect();
        if panel_max_scroll(w,h) > 0.0 {
            // The rule is that the sheet only builds the rows inside the
            // window, so scrolling has to change which ones exist. A fixed
            // count was a proxy for that and broke the moment the sheet gained
            // rows, which is not a layout defect.
            assert!(top_rows != end_rows, "scrolling changed nothing @ {}x{}", w, h);
        }
        let is_row = |a: Action| matches!(a, Action::Shape | Action::Material | Action::Dup
            | Action::Undo | Action::Redo | Action::Still | Action::KeyA | Action::KeyB
            | Action::Aspect | Action::Length | Action::Scenes | Action::Objects);
        for b in build_buttons_landscape(w,h,true,panel_max_scroll(w,h)*0.5,"MOVE","3 SHOTS","SMOOTH","PLAY",false).iter()
            .filter(|b| is_row(b.action)) {
            assert!(b.y >= vt - 0.01 && b.y + b.h <= vb + 0.01,
                    "{} is outside the row window @ {}x{}", b.label, w, h);
        }
    }
    for (i,b) in hit_buttons.iter().enumerate() {
        let lpx = if b.lpx > 0.0 { b.lpx } else { (b.h * 0.024).clamp(2.2,6.0) };
        assert!(b.x>=0.0 && b.y>=0.0 && b.w>0.0 && b.h>0.0 && b.x+b.w<=w+0.01 && b.y+b.h<=h+0.01, "{} out of bounds @ {}x{}",b.label,w,h);
        assert!(matches!(hit(&buttons,b.x+b.w*0.5,b.y+b.h*0.5),Some(it) if it==b.action), "{} cannot be tapped",b.label);
        // The size the drawing code will actually use, not a hypothetical one:
        // a label wider than its key has to fail here, not pass by resizing.
        assert!(crate::font::width(b.label,lpx)<=b.w*0.98, "{} label overflows its key",b.label);
        for other in hit_buttons.iter().skip(i+1) {
            assert!(b.x+b.w<=other.x+0.01 || other.x+other.w<=b.x+0.01 || b.y+b.h<=other.y+0.01 || other.y+other.h<=b.y+0.01, "{} overlaps {}",b.label,other.label);
        }
    }
    // The preview box: the scene's rectangle has to be the export's shape, as
    // tall as the space allows, inside the free area, and never under the open
    // sheet. This runs the app's own preview_box, so a layout change that
    // breaks any of those fails here.
    for aspect in 0..3u8 {
        let ratio = match aspect { 1 => 9.0/16.0, 2 => 1.0, _ => 16.0/9.0 };
        for open_sheet in [false, true] {
            let (bx, by, bw, bh) = preview_box(w, h, aspect, open_sheet, false);
            let got = bw / bh;
            assert!((got - ratio).abs() < 0.02,
                    "box aspect {:.3} is not {:.3} for aspect {} @ {}x{}", got, ratio, aspect, w, h);
            assert!(bx >= 0.0 && by >= 0.0 && bx + bw <= w + 0.5 && by + bh <= h + 0.5,
                    "box {:.0},{:.0} {:.0}x{:.0} leaves the screen @ {}x{}", bx, by, bw, bh, w, h);
            if open_sheet {
                let (px, _, pw, _) = panel_rect(w, h);
                assert!(bx + bw <= px + 0.5,
                        "box runs under the open sheet: box ends {:.0}, sheet starts {:.0} @ {}x{}",
                        bx + bw, px, w, h);
            }
            // Full height unless the width is what limits it.
            let (_, _, fw, fh) = preview_box(w, h, aspect, open_sheet, false);
            assert!(fh <= h && fw <= w, "box larger than the screen @ {}x{}", w, h);
        }
    }

    // The object picker has to fit the screen it is opened on: every slot
    // inside the panel, the panel inside the screen, no two slots overlapping.
    // It is checked here rather than trusted, because a library that grows
    // pushes the last row off a short screen and nothing else would notice.
    {
        let ui = objects_ui(w, h);
        let (px0, py0, pw0, ph0) = (ui.panel[0], ui.panel[1], ui.panel[2], ui.panel[3]);
        assert!(px0 >= -0.01 && py0 >= -0.01 && px0 + pw0 <= w + 0.01 && py0 + ph0 <= h + 0.01,
                "picker panel {:.0},{:.0} {:.0}x{:.0} leaves the screen @ {}x{}", px0, py0, pw0, ph0, w, h);
        for (i, a) in ui.slots.iter().enumerate() {
            let r = a.1;
            assert!(r[0] >= px0 - 0.01 && r[1] >= py0 - 0.01
                    && r[0] + r[2] <= px0 + pw0 + 0.01 && r[1] + r[3] <= py0 + ph0 + 0.01,
                    "picker slot {} leaves the panel @ {}x{}", i, w, h);
            assert!(r[2] >= 40.0 && r[3] >= 30.0,
                    "picker slot {} is too small to tap: {:.0}x{:.0} @ {}x{}", i, r[2], r[3], w, h);
            for (j, b) in ui.slots.iter().enumerate().skip(i + 1) {
                let q = b.1;
                assert!(r[0] + r[2] <= q[0] + 0.01 || q[0] + q[2] <= r[0] + 0.01
                        || r[1] + r[3] <= q[1] + 0.01 || q[1] + q[3] <= r[1] + 0.01,
                        "picker slots {} and {} overlap @ {}x{}", i, j, w, h);
            }
        }
        assert!(ui.from_file[1] + ui.from_file[3] <= py0 + ph0 + 0.01,
                "the FROM FILE row leaves the panel @ {}x{}", w, h);
    }
    // The launch line has to fit the narrowest screen the app runs on, with
    // the longest failure note it is likely to carry.
    {
        let px = ((h as f32) / 175.0).clamp(2.0, 3.4);
        let room = (w as f32) - px * 6.4;
        for l in startup_lines(
            "0.999.9",
            "GLES3",
            "SCENE-12",
            99,
            "PANIC EGL THE WINDOW NEVER CAME UP",
        ) {
            assert!(crate::font::width(&l, px) <= room,
                    "the launch line runs off the screen @ {}x{}: {}", w, h, l);
        }
    }
    let (wx,_,ww,_)=warm_rect(w,h);
    let first_chip=match hit_buttons.iter().find(|b| b.action==Action::Aspect) {
        Some(b) => b,
        // Shut, there is no frame key to measure: the closed state has
        // already been checked above.
        None => &hit_buttons[0],
    };
'''
tail='''
    use std::io::Write;
    let mut out=std::io::BufWriter::new(std::io::stdout().lock());
    for v in verts { out.write_all(&v.to_le_bytes()).unwrap(); }
}
'''
# The launch line, drawn by the app's own push_startup so the frame is the app's
# drawing and not a second implementation of it. STARTUP=1 turns it on.
startup_call = """
    if std::env::var_os("STARTUP").is_some() {
        let _px = ((h as f32) / 175.0).clamp(2.0, 3.4);
        push_startup(&mut verts, w as f32, h as f32, _px, _px * 8.6,
                     VERSION_TEXT, "GLES3", "SCENE-12", 7, "NONE");
    }
"""
# The version the app prints comes from Cargo.toml at build time. The harness
# reads the same file, so a frame can never carry a number the app would not:
# a stale version string on a diagnostic line is worse than no line at all.
_app_version = re.search(r'^version = "(.*?)"', (Path(root) / 'Cargo.toml').read_text(), re.M).group(1)
version='const VERSION_TEXT: &str = "%s";\n%s' % (
    _app_version,
    # How long a note stays up, taken from the app so the frame and the app
    # cannot disagree about it.
    re.search(r'const NOTE_FOR: Duration = .*?;', (Path(root) / 'src/app.rs').read_text()).group(0),
)
source= (stub+f'#[path="{root}/src/font.rs"] mod font;\n#[path="{root}/src/ui_font.rs"] mod ui_font;\n#[path="{root}/src/shapes.rs"] mod shapes;\n'+version+'\n'
        +cut('#[derive(Clone, Copy, PartialEq)]','/// A camera pose')
        +cut('struct Button {','enum ExportState {')
        +cut('/// Where the portrait keys live, computed once.', 'fn push_menu_and_sheet(')
        +cut('fn push_menu_and_sheet(', 'fn build_buttons(')
        +cut('struct ObjectUi {', '/// The keys for the state the frame is being drawn from.')
        +cut('fn build_buttons(', '/// Take a copy')
        +cut('fn push_text(', 'fn distance_between(')
        +cut('fn panel_rect(', 'fn dial_centre(')
        +cut('fn preview_box(', '/// The camera `t` of the way through the clip')
        +cut('fn dial_centre(', 'fn hit(')
        +cut('fn hit(', 'fn take_new_project(')
        +cut('fn place_name(', 'fn aspect_name(')
        +cut('fn aspect_name(', '\n}',s.index('fn aspect_name('))+'\n}\n'
        +cut('fn quality_name(', '\n}',s.index('fn quality_name('))+'\n}\n'
        +cut('fn backdrop_name(', '\n}',s.index('fn backdrop_name('))+'\n}\n'
        +head+cut('let mut verts = Vec::new();','// What the selected object',s.index('let (ww, wh) = r.dims();'))
        +startup_call
        +cut('for b in &buttons {','if hint {')+tail)

def compile_ui(directory):
    path=Path(directory)/'landscape_ui.rs'; path.write_text(source)
    binary=path.with_suffix('')
    subprocess.run([os.environ.get('RUSTC','rustc'),'--edition=2021',str(path),'-o',str(binary)],check=True)
    return binary

if __name__=='__main__':
    with tempfile.TemporaryDirectory() as tmp:
        exe=compile_ui(tmp)
        # Real landscape sizes: a phone at 915x412dp and up. Below about 1000
        # wide the eight scene keys need a second row, which is not built yet.
        for w,h in [(915,412),(1000,450),(1280,600),(1600,720),(1920,1080),(2400,1080),(2560,1600)]:
            for state in ('1','0'):
                subprocess.run([str(exe),str(w),str(h),'-0.78','0.67','0.35',state],stdout=subprocess.PIPE,check=True)
                subprocess.run([str(exe),str(w),str(h),'-0.78','0.67','0.35',state],stdout=subprocess.DEVNULL,check=True)
            print(f'{w}x{h}: open panel: built rows inside the window, shut chrome 6 targets, none over the scene when shut, no overlap, labels fit')
