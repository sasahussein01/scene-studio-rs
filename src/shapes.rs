//! Primitive geometry shared by both renderers. Every shape is a plain
//! triangle list with position and normal, six floats a vertex, so the GLES3
//! and the GLES2 paths can upload the same bytes.

pub const SHAPE_CUBE: u8 = 0;
pub const SHAPE_SPHERE: u8 = 1;
pub const SHAPE_PYRAMID: u8 = 2;
pub const SHAPE_CYLINDER: u8 = 3;
pub const SHAPE_CONE: u8 = 4;
pub const SHAPE_TORUS: u8 = 5;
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
pub fn material(m: u8) -> (f32, f32) {
    match m {
        1 => (0.30, 0.10), // plastic
        2 => (0.24, 0.90), // metal
        3 => (0.06, 0.45), // polished
        _ => (0.82, 0.00), // matte
    }
}

pub fn geometry(shape: u8) -> (Vec<f32>, Vec<u16>) {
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
