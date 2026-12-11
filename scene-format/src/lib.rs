//! The scene file format, with no renderer and no Android in it.
//!
//! The app owns one thing of his that exists nowhere else: the scene file. This
//! module is the whole of reading and writing it, small enough to test on a
//! host, so a format bug can be caught before it reaches a phone.
//!
//! Two rules the parser keeps:
//!   - one bad line costs that line and nothing else;
//!   - a scene saved before a field existed loads with that field's default.

use glam::Vec3;

/// Where an object ends up, for the object that moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anim {
    pub to: Vec3,
    pub yaw: f32,
}

/// One object: where it stands, its colour, packed shape+material, turn, size,
/// and where it moves to. This is the type the renderer draws and the type the
/// file holds, so there is no conversion between the two to get wrong.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prim {
    pub pos: Vec3,
    pub color: Vec3,
    pub packed: u8,
    pub yaw: f32,
    pub scale: f32,
    pub anim: Option<Anim>,
}

impl Prim {
    pub fn new(pos: Vec3, color: Vec3, packed: u8, yaw: f32, scale: f32) -> Prim {
        Prim { pos, color, packed, yaw, scale, anim: None }
    }

    /// The primitive as it stands `t` of the way through the clip, t in 0..=1.
    /// t of 0 is the pose it was placed at, so a still frame is unchanged by
    /// this existing.
    pub fn pose_at(&self, t: f32) -> Prim {
        match self.anim {
            None => *self,
            Some(a) => {
                let t = t.clamp(0.0, 1.0);
                Prim {
                    pos: self.pos.lerp(a.to, t),
                    yaw: self.yaw + (a.yaw - self.yaw) * t,
                    ..*self
                }
            }
        }
    }
}

/// A camera shot: where the camera looks from and at, and how the move into
/// it eases. The ease belongs to the shot it arrives at, so adding a shot does
/// not change how the shots before it move.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: [f32; 3],
    /// 0 smooth in and out, 1 linear, 2 ease in, 3 ease out.
    pub ease: u8,
}

impl Shot {
    /// How far along this shot's segment the camera is at `t`, with the shot's
    /// own ease applied. `t` is 0..=1 within the segment.
    pub fn eased(&self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self.ease {
            1 => t,
            2 => t * t,
            3 => 1.0 - (1.0 - t) * (1.0 - t),
            _ => t * t * (3.0 - 2.0 * t),
        }
    }
}

/// Text burned into the film: what it says and where it sits. A small set of
/// places rather than free dragging, so it cannot end up half off the frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Title {
    pub text: String,
    /// 0 bottom, 1 middle, 2 top. Always centred across the frame.
    pub place: u8,
}

/// A light in the scene, beyond the sun: a direction, how warm it is and how
/// strong. Its own line, so a build from before it existed skips it and a
/// scene saved with lights still opens there, just lit by the sun alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// Around, in radians.
    pub az: f32,
    /// Up from the floor, in radians. Negative is a light below the horizon,
    /// which is how a low fill reads.
    pub el: f32,
    /// 0 cold, 1 warm.
    pub warm: f32,
    /// 0 to 4, where 1 is as strong as the sun.
    pub power: f32,
}

/// The whole saved scene.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneFile {
    pub prims: Vec<Prim>,
    pub export_aspect: u8,
    pub export_seconds: i32,
    pub export_quality: u8,
    pub backdrop: u8,
    pub floor_grid: bool,
    pub sun_az: f32,
    pub sun_el: f32,
    pub sun_warm: f32,
    /// Extra lights beyond the sun, each one a direction, a warmth and a
    /// power. A scene saved before they existed has none, which is exactly
    /// the look it was saved with.
    pub lights: Vec<Light>,
    /// The shots the clip flies through, in order. Two or more make a move;
    /// one or none leaves the camera doing its slow turn.
    pub shots: Vec<Shot>,
    /// The title, when the clip has one.
    pub title: Option<Title>,
    /// The track he chose for the clip, as the URI the picker gave back.
    /// None means the clip carries no track, which is what every scene saved
    /// before music existed says.
    pub music: Option<String>,
    /// How loud the track plays, 0 to 1, and whether it is muted. Kept apart
    /// from the track itself so muting does not lose the level he set. The
    /// default is full: a bed at four fifths by default is a decision made for
    /// him, and turning something down is easier than noticing it is quiet.
    pub music_volume: f32,
    pub music_muted: bool,
    /// True when the file says `scenestudio 1`, whose shape byte was packed
    /// differently. The caller converts; this module only reports it.
    pub old_packing: bool,
}

impl Default for SceneFile {
    /// The defaults a scene saved before a field existed gets for it. They are
    /// the app's opening look, so an old scene opens looking like a new one
    /// rather than like nothing.
    fn default() -> SceneFile {
        SceneFile {
            prims: Vec::new(),
            export_aspect: 0,
            export_seconds: 10,
            export_quality: 0,
            backdrop: 0,
            floor_grid: true,
            sun_az: -0.78,
            sun_el: 0.67,
            sun_warm: 0.35,
            lights: Vec::new(),
            shots: Vec::new(),
            title: None,
            music: None,
            music_volume: 1.0,
            music_muted: false,
            old_packing: false,
        }
    }
}

pub const HEADER: &str = "scenestudio 2";

/// The scene as the text that goes in a file. One writer, so the working scene
/// and a named copy can never disagree about the format.
pub fn write(s: &SceneFile) -> String {
    let mut text = String::from(HEADER);
    text.push('\n');
    for p in &s.prims {
        text.push_str(&format!(
            "{:.4} {:.4} {:.4} {:.4} {:.4} {:.4} {} {:.4} {:.4}",
            p.pos.x, p.pos.y, p.pos.z, p.color.x, p.color.y, p.color.z,
            p.packed, p.yaw, p.scale
        ));
        // Where the object ends up rides on its own line, as four more
        // numbers. An older build reads the first nine and ignores the rest,
        // so it draws the object where it starts and loses only the move. It
        // rides here rather than on a separate line because a separate line
        // names the object by index, and one lost line would then slide the
        // animation onto its neighbour.
        if let Some(an) = p.anim {
            text.push_str(&format!(
                " {:.4} {:.4} {:.4} {:.4}",
                an.to.x, an.to.y, an.to.z, an.yaw
            ));
        }
        text.push('\n');
    }
    text.push_str(&format!(
        "export {} {} {}\n",
        s.export_aspect, s.export_seconds, s.export_quality
    ));
    text.push_str(&format!(
        "look {} {}\n",
        s.backdrop,
        if s.floor_grid { 1 } else { 0 }
    ));
    text.push_str(&format!(
        "sun {:.4} {:.4} {:.4}\n",
        s.sun_az, s.sun_el, s.sun_warm
    ));
    for l in &s.lights {
        text.push_str(&format!(
            "light {:.4} {:.4} {:.4} {:.4}\n",
            l.az, l.el, l.warm, l.power
        ));
    }
    if let Some(t) = &s.title {
        // The text is the rest of the line, spaces and all.
        let clean: String = t.text.chars().filter(|c| *c != '\n' && *c != '\r').collect();
        text.push_str(&format!("title {} {}\n", t.place, clean));
    }
    if let Some(m) = &s.music {
        // A URI, on its own line, so a build from before music existed skips
        // it and a scene saved with a track still opens there without one.
        let clean: String = m.chars().filter(|c| *c != '\n' && *c != '\r').collect();
        text.push_str(&format!("music {}\n", clean));
        text.push_str(&format!(
            "volume {:.3} {}\n",
            s.music_volume,
            if s.music_muted { 1 } else { 0 }
        ));
    }
    for (i, k) in s.shots.iter().enumerate() {
        text.push_str(&format!(
            "shot {} {:.4} {:.4} {:.4} {:.4} {:.4} {:.4} {}\n",
            i, k.yaw, k.pitch, k.distance, k.target[0], k.target[1], k.target[2], k.ease
        ));
    }
    // The first two shots are also written the way older builds read them, so
    // a two-shot move saved here still flies in a build from before this line
    // existed. A newer build reads the shot lines and ignores these.
    for (i, name) in ["a", "b"].iter().enumerate() {
        if let Some(k) = s.shots.get(i) {
            text.push_str(&format!(
                "key {} {:.4} {:.4} {:.4} {:.4} {:.4} {:.4}\n",
                name, k.yaw, k.pitch, k.distance, k.target[0], k.target[1], k.target[2]
            ));
        }
    }
    text
}

/// Every token of a line as a number, or None if any token is not one. Strict
/// on purpose: dropping a bad token would shift every field after it and turn
/// one bad character into a wrong scene.
fn numbers(words: &[&str]) -> Option<Vec<f32>> {
    let mut out = Vec::with_capacity(words.len());
    for w in words {
        match w.parse::<f32>() {
            Ok(v) if v.is_finite() => out.push(v),
            _ => return None,
        }
    }
    Some(out)
}

fn shot(nums: &[f32]) -> Option<Shot> {
    if nums.len() != 6 {
        return None;
    }
    Some(Shot {
        yaw: nums[0],
        pitch: nums[1],
        distance: nums[2],
        target: [nums[3], nums[4], nums[5]],
        ease: 0,
    })
}

/// Reads a scene. `None` only when the file is not a scene at all: an unknown
/// header. Every line inside is judged on its own, so a damaged line costs that
/// line and the rest of the scene still opens.
pub fn parse(text: &str) -> Option<SceneFile> {
    let mut lines = text.lines();
    let header = lines.next()?.trim();
    let mut scene = SceneFile::default();
    match header {
        "scenestudio 2" => {}
        "scenestudio 1" => scene.old_packing = true,
        _ => return None,
    }
    // Animation lines name an object by index, and the object may be written
    // before or after them in a hand-edited file, so they are applied at the
    // end.
    let mut anims: Vec<(usize, Anim)> = Vec::new();
    // Shot lines win; the older `key a` / `key b` lines are what a scene saved
    // before them has, and they fill the same list.
    let mut shots: Vec<Option<Shot>> = Vec::new();
    let mut legacy_keys: Vec<Option<Shot>> = Vec::new();
    for line in lines {
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.is_empty() {
            continue;
        }
        match words[0] {
            "anim" => {
                if words.len() != 6 {
                    continue;
                }
                let idx = match words[1].parse::<usize>() {
                    Ok(i) => i,
                    Err(_) => continue,
                };
                if let Some(nums) = numbers(&words[2..]) {
                    anims.push((
                        idx,
                        Anim { to: Vec3::new(nums[0], nums[1], nums[2]), yaw: nums[3] },
                    ));
                }
                continue;
            }
            "export" => {
                if let Some(nums) = numbers(&words[1..]) {
                    if nums.len() >= 2 {
                        scene.export_aspect = nums[0].max(0.0).min(2.0) as u8;
                        scene.export_seconds = (nums[1] as i32).clamp(3, 30);
                        if nums.len() >= 3 {
                            scene.export_quality = (nums[2].max(0.0) as u8).min(2);
                        }
                    }
                }
                continue;
            }
            "look" => {
                if let Some(nums) = numbers(&words[1..]) {
                    if nums.len() >= 2 {
                        scene.backdrop = (nums[0].max(0.0) as u8).min(3);
                        scene.floor_grid = nums[1] > 0.5;
                    }
                }
                continue;
            }
            "light" => {
                if let Some(nums) = numbers(&words[1..]) {
                    if nums.len() >= 4 {
                        scene.lights.push(Light {
                            az: nums[0],
                            el: nums[1].clamp(-1.45, 1.45),
                            warm: nums[2].clamp(0.0, 1.0),
                            power: nums[3].clamp(0.0, 4.0),
                        });
                    }
                }
                continue;
            }
            "sun" => {
                if let Some(nums) = numbers(&words[1..]) {
                    if nums.len() >= 3 {
                        scene.sun_az = nums[0];
                        scene.sun_el = nums[1].clamp(0.08, 1.45);
                        scene.sun_warm = nums[2].clamp(0.0, 1.0);
                    }
                }
                continue;
            }
            "key" => {
                if words.len() >= 2 {
                    if let Some(nums) = numbers(&words[2..]) {
                        if let Some(s) = shot(&nums) {
                            let i = if words[1] == "a" { 0 } else { 1 };
                            while legacy_keys.len() <= i {
                                legacy_keys.push(None);
                            }
                            legacy_keys[i] = Some(s);
                        }
                    }
                }
                continue;
            }
            "volume" => {
                if let Some(nums) = numbers(&words[1..]) {
                    if nums.len() >= 2 {
                        scene.music_volume = nums[0].clamp(0.0, 1.0);
                        scene.music_muted = nums[1] > 0.5;
                    }
                }
                continue;
            }
            "music" => {
                // The rest of the line, spaces and all: a URI can contain
                // them, and a mangled URI is a track that will not open.
                let rest: Vec<&str> = words[1..].to_vec();
                let uri = rest.join(" ");
                let uri = uri.trim();
                if !uri.is_empty() {
                    scene.music = Some(uri.to_string());
                }
                continue;
            }
            "title" => {
                if words.len() >= 2 {
                    if let Ok(place) = words[1].parse::<u8>() {
                        let text = words[2..].join(" ");
                        if !text.trim().is_empty() {
                            scene.title = Some(Title {
                                text: text.trim().to_string(),
                                place: place.min(2),
                            });
                        }
                    }
                }
                continue;
            }
            "shot" => {
                if words.len() >= 2 {
                    if let Ok(i) = words[1].parse::<usize>() {
                        if let Some(nums) = numbers(&words[2..]) {
                            // Six numbers is a shot; a seventh is its ease.
                            if nums.len() == 6 || nums.len() == 7 {
                                let s = Shot {
                                    yaw: nums[0],
                                    pitch: nums[1],
                                    distance: nums[2],
                                    target: [nums[3], nums[4], nums[5]],
                                    ease: if nums.len() == 7 {
                                        (nums[6].max(0.0) as u8).min(3)
                                    } else {
                                        0
                                    },
                                };
                                while shots.len() <= i {
                                    shots.push(None);
                                }
                                shots[i] = Some(s);
                            }
                        }
                    }
                }
                continue;
            }
            _ => {}
        }
        // An object line: six to nine numbers. Older files stop at the shape,
        // and a version 1 file packs its shape byte differently.
        if let Some(nums) = numbers(&words) {
            // Six numbers or more is an object; thirteen or more is an object
            // that moves. Extra numbers beyond that are ignored rather than
            // costing the object: a half-written suffix must leave the object
            // standing where it was.
            if nums.len() >= 6 {
                let packed = if nums.len() >= 7 {
                    nums[6].max(0.0).min(255.0) as u8
                } else {
                    0 // a cube in the default material, as before this field
                };
                let yaw = if nums.len() >= 8 { nums[7] } else { 0.0 };
                let scale = if nums.len() >= 9 { nums[8].clamp(0.2, 5.0) } else { 1.0 };
                let anim = if nums.len() >= 13 {
                    Some(Anim {
                        to: Vec3::new(nums[9], nums[10], nums[11]),
                        yaw: nums[12],
                    })
                } else {
                    None
                };
                scene.prims.push(Prim {
                    pos: Vec3::new(nums[0], nums[1], nums[2]),
                    color: Vec3::new(nums[3], nums[4], nums[5]),
                    packed,
                    yaw,
                    scale,
                    anim,
                });
            }
        }
    }
    for (i, an) in anims {
        if let Some(p) = scene.prims.get_mut(i) {
            p.anim = Some(an);
        }
    }
    if shots.iter().any(|s| s.is_some()) {
        scene.shots = shots.into_iter().flatten().collect();
    } else {
        scene.shots = legacy_keys.into_iter().flatten().collect();
    }
    Some(scene)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obj(x: f32, anim: Option<Anim>) -> Prim {
        Prim {
            pos: Vec3::new(x, 0.5, -1.25),
            color: Vec3::new(0.25, 0.5, 0.75),
            packed: 7,
            yaw: 0.5,
            scale: 1.25,
            anim,
        }
    }

    fn full() -> SceneFile {
        SceneFile {
            prims: vec![
                obj(0.0, None),
                obj(1.5, Some(Anim { to: Vec3::new(3.0, 0.5, 2.0), yaw: 1.75 })),
                obj(-2.0, None),
            ],
            export_aspect: 1,
            export_seconds: 12,
            export_quality: 2,
            backdrop: 2,
            floor_grid: false,
            sun_az: -0.4,
            sun_el: 0.9,
            lights: Vec::new(),
            sun_warm: 0.6,
            title: Some(Title { text: "THE ONLY WAY OUT IS THROUGH".to_string(), place: 0 }),
            music: Some("content://com.android.providers.media.documents/document/audio%3A42".to_string()),
            music_volume: 0.45,
            music_muted: true,
            shots: vec![
                Shot { yaw: 0.1, pitch: 0.2, distance: 6.5, target: [0.0, 0.5, 0.0], ease: 0 },
                Shot { yaw: 0.9, pitch: 0.3, distance: 7.5, target: [1.0, 0.5, -1.0], ease: 2 },
                Shot { yaw: 1.7, pitch: 0.25, distance: 8.5, target: [2.0, 0.5, -2.0], ease: 3 },
            ],
            old_packing: false,
        }
    }

    // 1. a scene written by the newest build loads back identical, field by
    //    field, including the anim line.
    #[test]
    fn newest_scene_round_trips_field_by_field() {
        let s = full();
        let back = parse(&write(&s)).expect("a written scene must parse");
        assert_eq!(back, s);
        assert_eq!(back.prims[1].anim, Some(Anim { to: Vec3::new(3.0, 0.5, 2.0), yaw: 1.75 }));
        assert!(write(&back).contains("1.5000 0.5000 -1.2500 0.2500 0.5000 0.7500 7 0.5000 1.2500 3.0000 0.5000 2.0000 1.7500"));
    }

    // 2. a scene from before the look line, and one from before the anim line,
    //    load with the defaults they were saved with.
    #[test]
    fn older_scenes_load_with_their_defaults() {
        // Before the look line: no look, no anim, no keys.
        let old = "scenestudio 2\n\
                   0.0000 0.5000 -1.2500 0.2500 0.5000 0.7500 7 0.5000 1.2500\n";
        let s = parse(old).expect("an old scene must still open");
        assert_eq!(s.prims.len(), 1);
        assert_eq!(s.prims[0].anim, None);
        assert!(s.shots.is_empty(), "a scene with no camera keys has no shots");
        let d = SceneFile::default();
        assert_eq!(s.backdrop, d.backdrop);
        assert_eq!(s.floor_grid, d.floor_grid);
        assert_eq!(s.export_seconds, d.export_seconds);
        assert_eq!(s.sun_el, d.sun_el);

        // Before the anim line but with the look line: the look survives, the
        // objects stay put.
        let with_look = "scenestudio 2\n\
                         0.0000 0.5000 -1.2500 0.2500 0.5000 0.7500 7 0.5000 1.2500\n\
                         look 2 0\n";
        let s = parse(with_look).expect("a scene with a look line must open");
        assert_eq!(s.backdrop, 2);
        assert!(!s.floor_grid);
        assert_eq!(s.prims[0].anim, None);

        // A version 1 file still opens and reports its packing.
        let v1 = "scenestudio 1\n\
                  0.0000 0.5000 -1.2500 0.2500 0.5000 0.7500 3\n";
        let s = parse(v1).expect("a version 1 scene must open");
        assert!(s.old_packing);
        assert_eq!(s.prims.len(), 1);
        assert_eq!(s.prims[0].scale, 1.0);

        // The oldest form: six numbers, no shape, no turn, no size.
        let six = "scenestudio 2\n0.0000 0.5000 -1.2500 0.2500 0.5000 0.7500\n";
        let s = parse(six).expect("a six-number scene must open");
        assert_eq!(s.prims.len(), 1);
        assert_eq!(s.prims[0].yaw, 0.0);
        assert_eq!(s.prims[0].scale, 1.0);
    }

    // More than two shots, each with its own ease, survive the file.
    #[test]
    fn many_shots_with_their_own_ease_round_trip() {
        let s = full();
        let back = parse(&write(&s)).expect("parse");
        assert_eq!(back.shots, s.shots);
        assert_eq!(back.shots.len(), 3);
        assert_eq!(back.shots[1].ease, 2);
        assert_eq!(back.shots[2].ease, 3);
        // The ease curve itself: smoothstep, linear, in, out.
        let (smooth, linear, ein, eout) = (
            Shot { ease: 0, ..s.shots[0] },
            Shot { ease: 1, ..s.shots[0] },
            Shot { ease: 2, ..s.shots[0] },
            Shot { ease: 3, ..s.shots[0] },
        );
        assert!((smooth.eased(0.5) - 0.5).abs() < 1.0e-6);
        assert!((linear.eased(0.25) - 0.25).abs() < 1.0e-6);
        assert!((ein.eased(0.5) - 0.25).abs() < 1.0e-6);
        assert!((eout.eased(0.5) - 0.75).abs() < 1.0e-6);
        // Every ease starts at 0 and ends at 1, so a move never jumps.
        for e in 0..4u8 {
            let sh = Shot { ease: e, ..s.shots[0] };
            assert!(sh.eased(0.0).abs() < 1.0e-6, "ease {} start", e);
            assert!((sh.eased(1.0) - 1.0).abs() < 1.0e-6, "ease {} end", e);
        }
    }

    // A scene from before the shot list still flies its two keys, and a newer
    // scene still flies in an older build because the first two shots are
    // written the old way as well.
    #[test]
    fn old_two_key_scenes_still_fly() {
        let old = "scenestudio 2\n\
                   0.0000 0.5000 -1.2500 0.2500 0.5000 0.7500 7 0.5000 1.2500\n\
                   key a 0.1000 0.2000 6.5000 0.0000 0.5000 0.0000\n\
                   key b 0.9000 0.3000 7.5000 1.0000 0.5000 -1.0000\n";
        let s = parse(old).expect("old scene");
        assert_eq!(s.shots.len(), 2);
        assert_eq!(s.shots[0].yaw, 0.1);
        assert_eq!(s.shots[1].distance, 7.5);
        assert_eq!(s.shots[0].ease, 0);
        // Saving it writes both forms, and re-reading gives the same two shots.
        let text = write(&s);
        assert!(text.contains("shot 0 "));
        assert!(text.contains("key a "));
        let back = parse(&text).expect("re-read");
        assert_eq!(back.shots, s.shots);
    }

    // A title keeps its words, its spaces and its place.
    #[test]
    fn a_chosen_track_round_trips_and_old_scenes_have_none() {
        let s = full();
        let back = parse(&write(&s)).expect("parse");
        assert_eq!(back.music, s.music);
        // A URI keeps its escapes and its case: a mangled one opens nothing.
        assert_eq!(
            back.music.as_deref(),
            Some("content://com.android.providers.media.documents/document/audio%3A42")
        );
        // A scene saved before music existed opens with no track rather than
        // with an empty one.
        let none = parse("scenestudio 2\n0.0 0.5 0.0 1.0 0.0 0.0 7 0.0 1.0\n").expect("parse");
        assert_eq!(none.music, None);
    }

    #[test]
    fn the_level_and_the_mute_are_kept_apart_from_the_track() {
        let s = full();
        let back = parse(&write(&s)).expect("parse");
        assert_eq!(back.music_volume, s.music_volume);
        assert!(back.music_muted);
        // An old scene with no volume line opens at full, which is the default
        // now: a missing line must never mute anything, and it must not quietly
        // pick a level for him either. A scene that did save a level keeps it,
        // which the round trip above checks.
        let old = parse("scenestudio 2\n0.0 0.5 0.0 1.0 0.0 0.0 7 0.0 1.0\n").expect("parse");
        assert_eq!(old.music_volume, 1.0);
        assert!(!old.music_muted);
    }

    #[test]
    fn lights_round_trip_on_their_own_line() {
        let mut scene = SceneFile::default();
        scene.lights.push(Light { az: 1.25, el: 0.30, warm: 0.8, power: 1.5 });
        scene.lights.push(Light { az: -2.0, el: -0.10, warm: 0.1, power: 0.6 });
        let back = parse(&write(&scene)).expect("parse");
        assert_eq!(back.lights, scene.lights);
        assert_eq!(back.lights.len(), 2);
    }

    #[test]
    fn a_scene_without_lights_opens_with_none() {
        // What a file saved before lights existed looks like: no light lines.
        let back = parse(&write(&SceneFile::default())).expect("parse");
        assert!(back.lights.is_empty());
        assert_eq!(back, SceneFile::default());
    }

    #[test]
    fn a_half_written_light_line_is_skipped() {
        let mut text = write(&SceneFile::default());
        text.push_str("light 1.0 0.2\n");
        text.push_str("light 0.5 0.1 0.3 2.0\n");
        let back = parse(&text).expect("parse");
        assert_eq!(back.lights.len(), 1, "the short line is not a light");
        assert_eq!(back.lights[0].power, 2.0);
    }

    #[test]
    fn a_title_round_trips_with_its_words() {
        let s = full();
        let back = parse(&write(&s)).expect("parse");
        assert_eq!(back.title, s.title);
        assert_eq!(back.title.as_ref().unwrap().text, "THE ONLY WAY OUT IS THROUGH");
        // A title with no words is not a title.
        let none = parse("scenestudio 2\n0.0 0.5 0.0 1.0 0.0 0.0 7 0.0 1.0\ntitle 1 \n").expect("parse");
        assert_eq!(none.title, None);
        // A place out of range is clamped rather than dropped.
        let far = parse("scenestudio 2\n0.0 0.5 0.0 1.0 0.0 0.0 7 0.0 1.0\ntitle 9 HELLO\n").expect("parse");
        assert_eq!(far.title.unwrap().place, 2);
    }

    // 3. one corrupted or truncated line costs that line and nothing else.
    #[test]
    fn a_bad_line_costs_one_line_only() {
        let s = full();
        let text = write(&s);
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines.len() >= 6);
        // Damage every kind of line in turn and check the objects survive.
        for bad in [
            "0.0000 0.5000 -1.2500 not_a_number 0.5000 0.7500 7 0.5000 1.2500",
            "0.0000 0.5000",
            "anim x 1.0000 2.0000 3.0000 4.0000",
            "anim 1 1.0000 2.0000",
            "look",
            "sun 1.0 x 0.5",
            "key a 1.0 2.0",
            "export",
            "",
            "garbage that is not a scene line at all",
        ] {
            // Replace one object line with the damaged one.
            let mut damaged: Vec<&str> = lines.clone();
            damaged[1] = bad;
            let out = damaged.join("\n");
            let back = parse(&out).expect("a damaged line must not cost the file");
            // The damaged line was object 0, so two objects remain, and they
            // are the two that were there, animation and all: losing a line
            // must not slide one object's move onto its neighbour.
            assert_eq!(back.prims.len(), 2, "damaged line: {:?}", bad);
            assert_eq!(back.prims[0], s.prims[1], "damaged line: {:?}", bad);
            assert_eq!(back.prims[1], s.prims[2], "damaged line: {:?}", bad);
        }
        // A truncated file (cut mid-line, no trailing newline) keeps what it has.
        let cut = &text[..text.len() / 2];
        let back = parse(cut).expect("a truncated scene must open with what it has");
        assert!(!back.prims.is_empty());
    }

    // 4. saving an unmodified loaded scene does not change its meaning.
    #[test]
    fn resaving_changes_nothing() {
        let s = full();
        let once = write(&s);
        let back = parse(&once).expect("parse");
        let twice = write(&back);
        assert_eq!(once, twice, "a scene saved twice must be the same file");
        assert_eq!(parse(&twice).expect("parse again"), s);
        // And an old scene saved by the newest build keeps its meaning: the
        // objects, the look and the sun come back the same.
        let old = "scenestudio 2\n\
                   0.0000 0.5000 -1.2500 0.2500 0.5000 0.7500 7 0.5000 1.2500\n\
                   look 1 1\n";
        let a = parse(old).expect("old");
        let b = parse(&write(&a)).expect("re-read");
        assert_eq!(a, b);
    }

    // A half-written animation suffix leaves the object standing, unanimated.
    #[test]
    fn half_written_anim_suffix_keeps_the_object() {
        let line = "1.5000 0.5000 -1.2500 0.2500 0.5000 0.7500 7 0.5000 1.2500 3.0000 0.5000";
        let s = parse(&format!("scenestudio 2\n{}\n", line)).expect("parse");
        assert_eq!(s.prims.len(), 1);
        assert_eq!(s.prims[0].anim, None);
        assert_eq!(s.prims[0].pos, Vec3::new(1.5, 0.5, -1.25));
    }

    // An anim line pointing at an object that is not there is dropped, not
    // applied to the wrong object.
    #[test]
    fn anim_for_a_missing_object_is_ignored() {
        // A file from the build that wrote the index form still opens.
        let text = format!("{}\nanim 9 1.0000 2.0000 3.0000 0.5000\n", write(&full()).trim_end());
        let s = parse(&text).expect("parse");
        assert_eq!(s.prims.len(), 3);
        assert!(s.prims.iter().all(|p| p.anim.is_none() || p.pos[0] == 1.5));
        // An anim line naming an object that exists still applies.
        let text = format!("{}\nanim 2 9.0000 0.5000 9.0000 0.0000\n", write(&full()).trim_end());
        let s = parse(&text).expect("parse");
        assert_eq!(s.prims[2].anim, Some(Anim { to: Vec3::new(9.0, 0.5, 9.0), yaw: 0.0 }));
    }
}
