//! Primitive geometry shared by both renderers. Every shape is a plain
//! triangle list with position and normal, six floats a vertex, so the GLES3
//! and the GLES2 paths can upload the same bytes.

pub const SHAPE_CUBE: u8 = 0;
pub const SHAPE_SPHERE: u8 = 1;
pub const SHAPE_PYRAMID: u8 = 2;
pub const SHAPE_CYLINDER: u8 = 3;
pub const SHAPE_CONE: u8 = 4;
pub const SHAPE_TORUS: u8 = 5;
/// Not a primitive at all: one of the objects in the built-in library. The
/// slot bits say which one, so eight objects share one shape code.
pub const SHAPE_LIBRARY: u8 = 7;
/// Not a built-in shape: a model read from a file. Which file is in the slot
/// bits, so several imported objects can live in one scene.
pub const SHAPE_IMPORTED: u8 = 6;
pub const SHAPE_COUNT: usize = 6;

/// Half extent of every primitive, used for picking as well as geometry.
pub const HALF: f32 = 0.6;

/// Shape in the low two bits, material in the next two, packed into the one
/// byte the scene keeps per primitive.
pub fn pack(shape: u8, material: u8) -> u8 {
    (shape & 0b111) | ((material & 0b11) << 3)
}

pub fn shape_of(packed: u8) -> u8 {
    packed & 0b111
}

pub fn material_of(packed: u8) -> u8 {
    (packed >> 3) & 0b11
}

/// Which imported model this primitive draws. Only meaningful when the shape
/// is SHAPE_IMPORTED; built-in shapes leave the top bits at zero.
pub fn slot_of(packed: u8) -> usize {
    ((packed >> 5) & 0b111) as usize
}

/// Pack an imported model: shape IMPORTED, a material, and the slot it draws.
pub fn pack_slot(shape: u8, material: u8, slot: u8) -> u8 {
    pack(shape, material) | ((slot & 0b111) << 5)
}

/// The old packing, for scene files written before the sixth shape.
pub fn repack_old(packed: u8) -> u8 {
    pack(packed & 0b11, (packed >> 2) & 0b11)
}

/// Roughness and metalness for each material preset.
/// Roughness and metalness for each of the four material slots.
///
/// Roughness is the number that makes a surface read as what it is: a painted
/// chair and a steel stem under the same light differ almost entirely in how
/// tight their highlight is. These are spread across the range rather than
/// bunched at the smooth end, which is what made everything look like the same
/// plastic.
pub fn material(m: u8) -> (f32, f32) {
    match m {
        1 => (0.46, 0.00), // satin: painted wood, cloth, leaves
        2 => (0.28, 0.92), // metal: brass, steel
        3 => (0.10, 0.16), // polished: ceramic, glazed, glassy
        _ => (0.68, 0.00), // wood: unfinished timber, stone
    }
}

pub fn geometry(shape: u8) -> (Vec<f32>, Vec<u16>) {
    let (v, i) = bare_geometry(shape);
    (widen(&v), i)
}

fn bare_geometry(shape: u8) -> (Vec<f32>, Vec<u16>) {
    match shape {
        SHAPE_SPHERE => sphere(0.5, 24, 16),
        SHAPE_PYRAMID => pyramid(0.5),
        SHAPE_CYLINDER => cylinder(0.5, 0.5, 20),
        SHAPE_CONE => cone(0.5, 0.5, 24),
        SHAPE_TORUS => torus(0.5, 0.2, 28, 14),
        _ => cube(0.5),
    }
}

fn cube(h: f32) -> (Vec<f32>, Vec<u16>) {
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
            verts.extend_from_slice(&[c[0] * h, c[1] * h, c[2] * h]);
            verts.extend_from_slice(normal);
        }
        let b = (f * 4) as u16;
        idx.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    }
    (verts, idx)
}

fn sphere(r: f32, rings: usize, segments: usize) -> (Vec<f32>, Vec<u16>) {
    let mut verts = Vec::new();
    let mut idx: Vec<u16> = Vec::new();
    for ring in 0..=rings {
        let v = ring as f32 / rings as f32;
        let phi = v * std::f32::consts::PI;
        let y = phi.cos();
        let s = phi.sin();
        for seg in 0..=segments {
            let u = seg as f32 / segments as f32;
            let theta = u * std::f32::consts::TAU;
            let n = [s * theta.cos(), y, s * theta.sin()];
            verts.extend_from_slice(&[n[0] * r, n[1] * r, n[2] * r]);
            verts.extend_from_slice(&n);
        }
    }
    let row = segments + 1;
    for ring in 0..rings {
        for seg in 0..segments {
            let a = (ring * row + seg) as u16;
            let b = a + 1;
            let c = a + row as u16;
            let d = c + 1;
            idx.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    (verts, idx)
}

fn pyramid(h: f32) -> (Vec<f32>, Vec<u16>) {
    // Square base, apex on top. Flat normals per face so it reads sharp.
    let base = [
        [-h, -h, -h],
        [h, -h, -h],
        [h, -h, h],
        [-h, -h, h],
    ];
    let apex = [0.0, h * 1.6, 0.0];
    let mut verts = Vec::new();
    let mut idx: Vec<u16> = Vec::new();
    let mut push = |a: [f32; 3], b: [f32; 3], c: [f32; 3]| {
        let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        // ac x ab, not ab x ac: with the base wound this way the other order
        // points the normal into the solid, and the pyramid then reads as a
        // flat blue-grey shape lit from inside.
        let mut n = [
            ac[1] * ab[2] - ac[2] * ab[1],
            ac[2] * ab[0] - ac[0] * ab[2],
            ac[0] * ab[1] - ac[1] * ab[0],
        ];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-6);
        n = [n[0] / len, n[1] / len, n[2] / len];
        let base_index = (verts.len() / 6) as u16;
        for p in [a, b, c] {
            verts.extend_from_slice(&p);
            verts.extend_from_slice(&n);
        }
        idx.extend_from_slice(&[base_index, base_index + 1, base_index + 2]);
    };
    for i in 0..4 {
        push(base[i], base[(i + 1) % 4], apex);
    }
    // Base, facing down.
    push(base[0], base[2], base[1]);
    push(base[0], base[3], base[2]);
    (verts, idx)
}

fn cylinder(r: f32, h: f32, sides: usize) -> (Vec<f32>, Vec<u16>) {
    let mut verts = Vec::new();
    let mut idx: Vec<u16> = Vec::new();
    // Side wall.
    for i in 0..sides {
        let a0 = i as f32 / sides as f32 * std::f32::consts::TAU;
        let a1 = (i + 1) as f32 / sides as f32 * std::f32::consts::TAU;
        let p0 = [a0.cos() * r, -h, a0.sin() * r];
        let p1 = [a1.cos() * r, -h, a1.sin() * r];
        let p2 = [a1.cos() * r, h, a1.sin() * r];
        let p3 = [a0.cos() * r, h, a0.sin() * r];
        let n0 = [a0.cos(), 0.0, a0.sin()];
        let n1 = [a1.cos(), 0.0, a1.sin()];
        let b = (verts.len() / 6) as u16;
        for (p, n) in [(p0, n0), (p1, n1), (p2, n1), (p3, n0)] {
            verts.extend_from_slice(&p);
            verts.extend_from_slice(&n);
        }
        idx.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    }
    // Caps.
    for (y, ny) in [(h, 1.0f32), (-h, -1.0f32)] {
        let centre = (verts.len() / 6) as u16;
        verts.extend_from_slice(&[0.0, y, 0.0]);
        verts.extend_from_slice(&[0.0, ny, 0.0]);
        for i in 0..=sides {
            let a = i as f32 / sides as f32 * std::f32::consts::TAU;
            verts.extend_from_slice(&[a.cos() * r, y, a.sin() * r]);
            verts.extend_from_slice(&[0.0, ny, 0.0]);
        }
        for i in 0..sides as u16 {
            let i0 = centre + 1 + i;
            let i1 = i0 + 1;
            if ny > 0.0 {
                idx.extend_from_slice(&[centre, i0, i1]);
            } else {
                idx.extend_from_slice(&[centre, i1, i0]);
            }
        }
    }
    (verts, idx)
}

fn cone(r: f32, h: f32, sides: usize) -> (Vec<f32>, Vec<u16>) {
    let mut verts = Vec::new();
    let mut idx: Vec<u16> = Vec::new();
    for i in 0..sides {
        let a0 = i as f32 / sides as f32 * std::f32::consts::TAU;
        let a1 = (i + 1) as f32 / sides as f32 * std::f32::consts::TAU;
        let base = verts.len() as u16 / 6;
        for a in [a0, a1] {
            let (s, c) = a.sin_cos();
            verts.extend_from_slice(&[c * r, -h, s * r]);
            let n = [c * 2.0 * h, r, s * 2.0 * h];
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            verts.extend_from_slice(&[n[0] / len, n[1] / len, n[2] / len]);
        }
        verts.extend_from_slice(&[0.0, h, 0.0]);
        verts.extend_from_slice(&[0.0, 1.0, 0.0]);
        idx.extend_from_slice(&[base, base + 1, base + 2]);
    }
    for i in 0..sides {
        let a0 = i as f32 / sides as f32 * std::f32::consts::TAU;
        let a1 = (i + 1) as f32 / sides as f32 * std::f32::consts::TAU;
        let base = verts.len() as u16 / 6;
        verts.extend_from_slice(&[0.0, -h, 0.0]);
        verts.extend_from_slice(&[0.0, -1.0, 0.0]);
        for a in [a0, a1] {
            let (s, c) = a.sin_cos();
            verts.extend_from_slice(&[c * r, -h, s * r]);
            verts.extend_from_slice(&[0.0, -1.0, 0.0]);
        }
        idx.extend_from_slice(&[base, base + 2, base + 1]);
    }
    (verts, idx)
}

/// A cone with the top cut off: a lampshade is this, not a cone.
fn frustum(rb: f32, rt: f32, h: f32, sides: usize) -> (Vec<f32>, Vec<u16>) {
    let mut verts = Vec::new();
    let mut idx: Vec<u16> = Vec::new();
    let slope = (rb - rt) / (2.0 * h);
    for i in 0..sides {
        let a0 = i as f32 / sides as f32 * std::f32::consts::TAU;
        let a1 = (i + 1) as f32 / sides as f32 * std::f32::consts::TAU;
        let (s0, c0) = a0.sin_cos();
        let (s1, c1) = a1.sin_cos();
        let b = (verts.len() / 6) as u16;
        let n0 = {
            let l = (1.0 + slope * slope).sqrt();
            [c0 / l, slope / l, s0 / l]
        };
        let n1 = {
            let l = (1.0 + slope * slope).sqrt();
            [c1 / l, slope / l, s1 / l]
        };
        for (p, n) in [
            ([c0 * rb, -h, s0 * rb], n0),
            ([c1 * rb, -h, s1 * rb], n1),
            ([c1 * rt, h, s1 * rt], n1),
            ([c0 * rt, h, s0 * rt], n0),
        ] {
            verts.extend_from_slice(&p);
            verts.extend_from_slice(&n);
        }
        idx.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    }
    // The open ends are filled so the shade is solid from below and above.
    for (y, r, ny) in [(h, rt, 1.0f32), (-h, rb, -1.0f32)] {
        let centre = (verts.len() / 6) as u16;
        verts.extend_from_slice(&[0.0, y, 0.0]);
        verts.extend_from_slice(&[0.0, ny, 0.0]);
        for i in 0..=sides {
            let a = i as f32 / sides as f32 * std::f32::consts::TAU;
            let (s, c) = a.sin_cos();
            verts.extend_from_slice(&[c * r, y, s * r]);
            verts.extend_from_slice(&[0.0, ny, 0.0]);
        }
        for i in 0..sides as u16 {
            let i0 = centre + 1 + i;
            let i1 = i0 + 1;
            if ny > 0.0 {
                idx.extend_from_slice(&[centre, i0, i1]);
            } else {
                idx.extend_from_slice(&[centre, i1, i0]);
            }
        }
    }
    (verts, idx)
}

fn torus(big: f32, small: f32, around: usize, through: usize) -> (Vec<f32>, Vec<u16>) {
    let mut verts = Vec::new();
    let mut idx: Vec<u16> = Vec::new();
    for i in 0..=around {
        let u = i as f32 / around as f32 * std::f32::consts::TAU;
        for j in 0..=through {
            let v = j as f32 / through as f32 * std::f32::consts::TAU;
            let (su, cu) = u.sin_cos();
            let (sv, cv) = v.sin_cos();
            let ring = big + small * cv;
            verts.extend_from_slice(&[ring * cu, small * sv, ring * su]);
            verts.extend_from_slice(&[cv * cu, sv, cv * su]);
        }
    }
    let stride = through as u16 + 1;
    for i in 0..around as u16 {
        for j in 0..through as u16 {
            let a = i * stride + j;
            idx.extend_from_slice(&[a, a + 1, a + stride]);
            idx.extend_from_slice(&[a + 1, a + stride + 1, a + stride]);
        }
    }
    (verts, idx)
}

// ---------------------------------------------------------------- the library
//
// Objects, not primitives. Each one is a handful of the generators above,
// placed and merged into a single mesh, so from the moment it lands it picks,
// drags, turns, sizes, undoes, casts a shadow and exports exactly like a cube.
// The test they are built for is a scene that looks like a place: a table with
// chairs round it, a lamp, a plant, a tree by a house.

/// How many objects the library holds.
pub const LIBRARY_COUNT: usize = 10;

pub fn library_name(slot: usize) -> &'static str {
    match slot {
        0 => "TABLE",
        1 => "CHAIR",
        2 => "LAMP",
        3 => "TREE",
        4 => "HOUSE",
        5 => "CAR",
        6 => "BENCH",
        7 => "PLANT",
        8 => "STOOL",
        9 => "RUG",
        _ => "RUG",
    }
}

/// Which material slot each built-in object is made of.
///
/// 0 wood, 1 satin, 2 metal, 3 polished. A table and a bench are timber, a
/// chair is painted, a lamp is a shade over a metal stem, a plant is leaves in
/// a terracotta pot, a house is painted walls with a tiled roof, a car is metal.
pub fn library_material(slot: usize) -> u8 {
    match slot {
        0 => 0, // table: timber
        1 => 1, // chair: painted
        2 => 1, // lamp: satin, so the shade is cloth and not a mirror
        3 => 1, // tree: leaves and bark
        4 => 1, // house: painted walls
        5 => 2, // car: metal
        6 => 0, // bench: timber
        7 => 1, // plant: satin leaves and terracotta
        8 => 0, // stool: timber
        9 => 1, // rug: cloth, not a mirror
        _ => 1,
    }
}

struct Part {
    geo: (Vec<f32>, Vec<u16>),
    at: [f32; 3],
    /// Turn about Y, then about X, applied to the part before it is placed.
    ry: f32,
    rx: f32,
    /// The colour this part multiplies the object colour by. White leaves the
    /// part at the object colour; other values give distinct part colours.
    col: [f32; 3],
}

fn part(geo: (Vec<f32>, Vec<u16>), at: [f32; 3]) -> Part {
    Part { geo, at, ry: 0.0, rx: 0.0, col: [1.0, 1.0, 1.0] }
}

fn turned(geo: (Vec<f32>, Vec<u16>), at: [f32; 3], rx: f32) -> Part {
    Part { geo, at, ry: 0.0, rx, col: [1.0, 1.0, 1.0] }
}

/// A part with its own colour, given as a factor of the object colour.
fn tinted(geo: (Vec<f32>, Vec<u16>), at: [f32; 3], col: [f32; 3]) -> Part {
    Part { geo, at, ry: 0.0, rx: 0.0, col }
}

/// Widens a bare position+normal mesh to the vertex layout the renderer
/// uploads: position, normal, colour. Primitive shapes and imported models
/// have no parts of their own, so they take white and show the object colour.
pub fn widen(verts: &[f32]) -> Vec<f32> {
    let mut out = Vec::with_capacity(verts.len() / 6 * 9);
    for v in verts.chunks(6) {
        out.extend_from_slice(v);
        out.extend_from_slice(&[1.0, 1.0, 1.0]);
    }
    out
}

/// Merges the parts into one mesh, centres it on its own height, and reports
/// the half height (for standing it on the floor) and the half extent (for
/// picking, which wants a box that contains the whole object).
fn merge(parts: &[Part]) -> (Vec<f32>, Vec<u16>, f32, f32) {
    let mut verts: Vec<f32> = Vec::new();
    let mut idx: Vec<u16> = Vec::new();
    let mut top = 0.0f32;
    let mut wide = 0.0f32;
    for p in parts {
        let (v, i) = &p.geo;
        let base = (verts.len() / 9) as u16;
        let (sx, cx) = p.rx.sin_cos();
        let (sy, cy) = p.ry.sin_cos();
        for vv in v.chunks(6) {
            let (mut x, mut y, mut z) = (vv[0], vv[1], vv[2]);
            let (mut nx, mut ny, mut nz) = (vv[3], vv[4], vv[5]);
            if p.rx != 0.0 {
                let (y2, z2) = (y * cx - z * sx, y * sx + z * cx);
                y = y2;
                z = z2;
                let (ny2, nz2) = (ny * cx - nz * sx, ny * sx + nz * cx);
                ny = ny2;
                nz = nz2;
            }
            if p.ry != 0.0 {
                let (x2, z2) = (x * cy + z * sy, -x * sy + z * cy);
                x = x2;
                z = z2;
                let (nx2, nz2) = (nx * cy + nz * sy, -nx * sy + nz * cy);
                nx = nx2;
                nz = nz2;
            }
            x += p.at[0];
            y += p.at[1];
            z += p.at[2];
            verts.extend_from_slice(&[x, y, z, nx, ny, nz, p.col[0], p.col[1], p.col[2]]);
            top = top.max(y);
            wide = wide.max(x.abs()).max(z.abs());
        }
        for k in i {
            idx.push(base + k);
        }
    }
    let half = top * 0.5;
    for v in verts.chunks_mut(9) {
        v[1] -= half;
    }
    (verts, idx, half, wide.max(half))
}

/// A box with its own half extents on each axis. Furniture is boxes: a table
/// top is wide and thin, a chair leg is a stick.
fn box3(hx: f32, hy: f32, hz: f32) -> (Vec<f32>, Vec<u16>) {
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
            verts.extend_from_slice(&[c[0] * hx, c[1] * hy, c[2] * hz]);
            verts.extend_from_slice(normal);
        }
        let b = (f * 4) as u16;
        idx.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    }
    (verts, idx)
}

/// A gable roof: ridge along X at the top, eaves at the bottom, two slopes,
/// two triangular ends. Its normals are pushed away from the centre of the
/// part, so the winding cannot put the light inside the roof.
fn roof(hx: f32, hy: f32, hz: f32) -> (Vec<f32>, Vec<u16>) {
    let a = [-hx, -hy, -hz];
    let b = [hx, -hy, -hz];
    let c = [hx, -hy, hz];
    let d = [-hx, -hy, hz];
    let r1 = [-hx, hy, 0.0];
    let r2 = [hx, hy, 0.0];
    let mut verts = Vec::new();
    let mut idx: Vec<u16> = Vec::new();
    let mut tri = |p0: [f32; 3], p1: [f32; 3], p2: [f32; 3]| {
        let ab = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
        let ac = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
        let mut n = [
            ac[1] * ab[2] - ac[2] * ab[1],
            ac[2] * ab[0] - ac[0] * ab[2],
            ac[0] * ab[1] - ac[1] * ab[0],
        ];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1.0e-6);
        n = [n[0] / len, n[1] / len, n[2] / len];
        // Outward means away from the middle of the roof, whatever the winding.
        let mid = [
            (p0[0] + p1[0] + p2[0]) / 3.0,
            (p0[1] + p1[1] + p2[1]) / 3.0,
            (p0[2] + p1[2] + p2[2]) / 3.0,
        ];
        if n[0] * mid[0] + n[1] * mid[1] + n[2] * mid[2] < 0.0 {
            n = [-n[0], -n[1], -n[2]];
        }
        let base = (verts.len() / 6) as u16;
        for p in [p0, p1, p2] {
            verts.extend_from_slice(&p);
            verts.extend_from_slice(&n);
        }
        idx.extend_from_slice(&[base, base + 1, base + 2]);
    };
    // The two slopes.
    tri(d, c, r2);
    tri(d, r2, r1);
    tri(b, a, r1);
    tri(b, r1, r2);
    // The two ends.
    tri(a, d, r1);
    tri(c, b, r2);
    // The underside.
    tri(a, b, c);
    tri(a, c, d);
    (verts, idx)
}

/// A broad pointed leaf. Its midrib rises in an arc and the blade curves
/// down from the rib. The curved surface carries smooth normals.
fn leaf(length: f32, width: f32, rise: f32) -> (Vec<f32>, Vec<u16>) {
    const ALONG: usize = 12;
    const ACROSS: usize = 6;
    let mut verts = Vec::new();
    let mut idx = Vec::new();
    for j in 0..=ALONG {
        let t = j as f32 / ALONG as f32;
        let theta = std::f32::consts::PI * t;
        let (env, denv) = (theta.sin().max(0.0), std::f32::consts::PI * theta.cos());
        let bow = 0.13 * length;
        let curl = 0.36 * width;
        for i in 0..=ACROSS {
            let u = 2.0 * i as f32 / ACROSS as f32 - 1.0;
            let z = length * t;
            let x = width * env * u;
            let y = rise * t + (bow - curl * u * u) * env;
            let dy_dx = -2.0 * curl * u / width;
            let dy_dz = (rise + (bow + curl * u * u) * denv) / length;
            let norm = (1.0 + dy_dx * dy_dx + dy_dz * dy_dz).sqrt();
            verts.extend_from_slice(&[x, y, z, -dy_dx / norm, 1.0 / norm, -dy_dz / norm]);
        }
    }
    for j in 0..ALONG as u16 {
        for i in 0..ACROSS as u16 {
            let a = j * (ACROSS as u16 + 1) + i;
            let b = a + 1;
            let c = a + ACROSS as u16 + 1;
            let d = c + 1;
            idx.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    (verts, idx)
}

/// The parts of one object, in its own frame with the floor at y = 0.
fn library_parts(slot: usize) -> Vec<Part> {
    match slot {
        0 => vec![
            // TABLE: a top and four legs.
            part(box3(0.55, 0.035, 0.36), [0.0, 0.75, 0.0]),
            part(box3(0.035, 0.36, 0.035), [-0.48, 0.36, -0.30]),
            part(box3(0.035, 0.36, 0.035), [0.48, 0.36, -0.30]),
            part(box3(0.035, 0.36, 0.035), [-0.48, 0.36, 0.30]),
            part(box3(0.035, 0.36, 0.035), [0.48, 0.36, 0.30]),
        ],
        1 => vec![
            // CHAIR: seat, back, four legs.
            part(box3(0.22, 0.030, 0.22), [0.0, 0.44, 0.0]),
            part(box3(0.22, 0.24, 0.030), [0.0, 0.68, -0.19]),
            part(box3(0.025, 0.22, 0.025), [-0.19, 0.22, -0.19]),
            part(box3(0.025, 0.22, 0.025), [0.19, 0.22, -0.19]),
            part(box3(0.025, 0.22, 0.025), [-0.19, 0.22, 0.19]),
            part(box3(0.025, 0.22, 0.025), [0.19, 0.22, 0.19]),
        ],
        2 => vec![
            // LAMP: a weighted base, a thin stem, a shade.
            tinted(cylinder(0.15, 0.02, 20), [0.0, 0.02, 0.0], [0.145, 0.155, 0.175]),
            tinted(cylinder(0.026, 0.60, 12), [0.0, 0.62, 0.0], [0.145, 0.155, 0.175]),
            tinted(frustum(0.20, 0.12, 0.13, 20), [0.0, 1.28, 0.0], [0.77, 0.93, 0.87]),
        ],
        3 => vec![
            // TREE: a trunk and a canopy in three clumps.
            part(cylinder(0.07, 0.55, 12), [0.0, 0.55, 0.0]),
            part(sphere(0.42, 16, 12), [0.0, 1.34, 0.0]),
            part(sphere(0.28, 12, 10), [0.16, 1.72, 0.06]),
            part(sphere(0.24, 12, 10), [-0.18, 1.12, 0.14]),
        ],
        4 => vec![
            // HOUSE: walls and a gable roof.
            part(box3(0.45, 0.35, 0.35), [0.0, 0.35, 0.0]),
            part(roof(0.50, 0.22, 0.40), [0.0, 0.92, 0.0]),
        ],
        5 => vec![
            // CAR: body, cabin, four wheels lying on their sides.
            part(box3(0.58, 0.11, 0.27), [0.0, 0.32, 0.0]),
            part(box3(0.30, 0.13, 0.23), [-0.04, 0.56, 0.0]),
            turned(cylinder(0.15, 0.055, 16), [-0.36, 0.15, -0.24], std::f32::consts::FRAC_PI_2),
            turned(cylinder(0.15, 0.055, 16), [0.36, 0.15, -0.24], std::f32::consts::FRAC_PI_2),
            turned(cylinder(0.15, 0.055, 16), [-0.36, 0.15, 0.24], std::f32::consts::FRAC_PI_2),
            turned(cylinder(0.15, 0.055, 16), [0.36, 0.15, 0.24], std::f32::consts::FRAC_PI_2),
        ],
        6 => vec![
            // BENCH: a seat, a back, two solid ends.
            part(box3(0.60, 0.030, 0.19), [0.0, 0.42, 0.0]),
            part(box3(0.60, 0.17, 0.030), [0.0, 0.62, -0.17]),
            part(box3(0.035, 0.21, 0.16), [-0.52, 0.21, 0.0]),
            part(box3(0.035, 0.21, 0.16), [0.52, 0.21, 0.0]),
        ],
        8 => vec![
            // STOOL: a round seat on three legs. Every part starts at the
            // floor, because merge centres an object on its own height.
            part(cylinder(0.19, 0.0175, 20), [0.0, 0.4625, 0.0]),
            part(box3(0.014, 0.2225, 0.014), [-0.13, 0.2225, -0.09]),
            part(box3(0.014, 0.2225, 0.014), [0.13, 0.2225, -0.09]),
            part(box3(0.014, 0.2225, 0.014), [0.0, 0.2225, 0.15]),
        ],
        9 => vec![
            // RUG: a flat rectangle with a border, so a floor has a place to
            // stand on. Low enough to walk the camera over, flat on the floor.
            part(box3(0.55, 0.004, 0.35), [0.0, 0.004, 0.0]),
            tinted(box3(0.58, 0.002, 0.38), [0.0, 0.002, 0.0], [0.42, 0.30, 0.26]),
        ],
        _ => {
            // Terracotta from the floor to y=.31; soil and stem support the
            // leaf roots. All leaf blades start above the rim.
            let clay = [0.61, 0.32, 0.22];
            let mut parts = vec![
                tinted(frustum(0.115, 0.178, 0.142, 24), [0.0, 0.142, 0.0], clay),
                tinted(frustum(0.183, 0.190, 0.016, 24), [0.0, 0.291, 0.0], clay),
                tinted(cylinder(0.160, 0.006, 24), [0.0, 0.305, 0.0], [0.19, 0.12, 0.06]),
                tinted(cylinder(0.012, 0.193, 10), [0.0, 0.501, 0.0], [0.10, 0.20, 0.08]),
            ];
            for (angle, y, length, width, rise, green) in [
                (0.10, 0.46, 0.32, 0.065, 0.13, 0.76),
                (1.24, 0.49, 0.37, 0.080, 0.21, 0.83),
                (2.38, 0.53, 0.36, 0.078, 0.19, 0.68),
                (3.55, 0.58, 0.31, 0.071, 0.25, 0.86),
                (4.71, 0.61, 0.31, 0.075, 0.20, 0.71),
                (5.66, 0.68, 0.21, 0.055, 0.26, 0.91),
            ] {
                let mut blade = tinted(leaf(length, width, rise), [0.0, y, 0.0], [0.14, green * 0.40, 0.10]);
                blade.ry = angle;
                parts.push(blade);
            }
            parts
        }
    }
}

/// One object, merged and ready to upload.
pub fn library_geometry(slot: usize) -> (Vec<f32>, Vec<u16>) {
    let (verts, idx, _, _) = merge(&library_parts(slot.min(LIBRARY_COUNT - 1)));
    (verts, idx)
}

/// Half height and half extent of each object. Built once: the app asks for
/// these on every pick, and rebuilding the meshes there would be silly.
pub fn library_metrics(slot: usize) -> (f32, f32) {
    use std::sync::OnceLock;
    static CACHE: OnceLock<Vec<(f32, f32)>> = OnceLock::new();
    let table = CACHE.get_or_init(|| {
        (0..LIBRARY_COUNT)
            .map(|i| {
                let (_, _, half, wide) = merge(&library_parts(i));
                (half, wide)
            })
            .collect()
    });
    table[slot.min(LIBRARY_COUNT - 1)]
}

/// The half extent used for picking and for standing an object on the floor.
/// Primitives are all the same box; a library object is as big as it looks.
pub fn half_of(packed: u8) -> f32 {
    if shape_of(packed) == SHAPE_LIBRARY {
        library_metrics(slot_of(packed)).1
    } else {
        HALF
    }
}
