//! A small Wavefront OBJ reader.
//!
//! Enough for a static mesh: positions, optional normals, faces with any of
//! the index forms, triangles or polygons. Everything here refuses rather than
//! guesses, because a bad file must show a message and leave the scene alone,
//! not half-load and take the frame down with it.

/// Refused above this size before a single line is parsed.
pub const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
/// Triangles, not corners: the vertex buffer is three vertices a triangle and
/// the indices are 16 bit, so this is the ceiling that keeps both honest.
pub const MAX_TRIS: usize = 80_000;
/// Positions a file may declare. More than this is not a still life.
pub const MAX_POSITIONS: usize = 200_000;

pub struct Mesh {
    /// Position xyz then normal xyz, six floats a vertex.
    pub verts: Vec<f32>,
    pub idx: Vec<u16>,
}

impl Mesh {
    pub fn tris(&self) -> usize {
        self.idx.len() / 3
    }
}

fn num(token: Option<&str>) -> Option<f32> {
    let v: f32 = token?.parse().ok()?;
    if v.is_finite() {
        Some(v)
    } else {
        None
    }
}

/// One face corner: position index, texture index, normal index. OBJ indices
/// are 1 based, and negative means "counted back from the end".
fn corner(token: &str, positions: usize, normals: usize) -> Option<[i64; 3]> {
    let mut parts = token.split('/');
    let p: i64 = parts.next()?.parse().ok()?;
    let _t = parts.next().unwrap_or("");
    let n: i64 = match parts.next() {
        Some(s) if !s.is_empty() => s.parse().ok()?,
        _ => 0,
    };
    let resolve = |i: i64, count: usize| -> Option<i64> {
        if i > 0 {
            if (i as usize) <= count {
                Some(i - 1)
            } else {
                None
            }
        } else if i < 0 {
            let back = (-i) as usize;
            if back <= count {
                Some(count as i64 - back as i64)
            } else {
                None
            }
        } else {
            None
        }
    };
    let pi = resolve(p, positions)?;
    let ni = if n == 0 {
        -1
    } else {
        resolve(n, normals)?
    };
    Some([pi, ni, 0])
}

pub fn parse(text: &str) -> Result<Mesh, String> {
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut verts: Vec<f32> = Vec::new();
    let mut idx: Vec<u16> = Vec::new();
    let mut tris = 0usize;
    let mut faces_seen = 0usize;

    for (line_no, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut words = line.split_whitespace();
        match words.next() {
            Some("v") => {
                let p = match (num(words.next()), num(words.next()), num(words.next())) {
                    (Some(x), Some(y), Some(z)) => [x, y, z],
                    _ => {
                        return Err(format!("line {}: a vertex is not three numbers", line_no + 1))
                    }
                };
                if positions.len() >= MAX_POSITIONS {
                    return Err("the file declares too many vertices".to_string());
                }
                positions.push(p);
            }
            Some("vn") => {
                if let (Some(x), Some(y), Some(z)) =
                    (num(words.next()), num(words.next()), num(words.next()))
                {
                    normals.push([x, y, z]);
                }
            }
            Some("f") => {
                faces_seen += 1;
                let mut corners: Vec<[i64; 3]> = Vec::new();
                for token in words {
                    match corner(token, positions.len(), normals.len()) {
                        Some(c) => corners.push(c),
                        None => {
                            return Err(format!(
                                "line {}: a face corner points at a vertex that is not there",
                                line_no + 1
                            ))
                        }
                    }
                }
                if corners.len() < 3 {
                    return Err(format!("line {}: a face with fewer than three corners", line_no + 1));
                }
                // A polygon is a fan around its first corner.
                for k in 1..corners.len() - 1 {
                    if tris >= MAX_TRIS {
                        return Err(format!(
                            "the mesh is bigger than this app will draw ({} triangles)",
                            MAX_TRIS
                        ));
                    }
                    let tri = [corners[0], corners[k], corners[k + 1]];
                    // Flat normal, used when the file carries none: a face
                    // with no normal still has to be shaded by something.
                    let a = positions[tri[0][0] as usize];
                    let b = positions[tri[1][0] as usize];
                    let c = positions[tri[2][0] as usize];
                    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
                    let mut flat = [
                        u[1] * v[2] - u[2] * v[1],
                        u[2] * v[0] - u[0] * v[2],
                        u[0] * v[1] - u[1] * v[0],
                    ];
                    let len = (flat[0] * flat[0] + flat[1] * flat[1] + flat[2] * flat[2]).sqrt();
                    if len > 1.0e-9 {
                        flat = [flat[0] / len, flat[1] / len, flat[2] / len];
                    } else {
                        flat = [0.0, 1.0, 0.0];
                    }
                    for corner in tri {
                        let p = positions[corner[0] as usize];
                        let n = if corner[1] >= 0 {
                            normals[corner[1] as usize]
                        } else {
                            flat
                        };
                        let at = verts.len() / 6;
                        if at > u16::MAX as usize {
                            return Err("the mesh has too many corners for 16 bit indices".to_string());
                        }
                        verts.extend_from_slice(&[p[0], p[1], p[2], n[0], n[1], n[2]]);
                        idx.push(at as u16);
                    }
                    tris += 1;
                }
            }
            _ => {}
        }
    }

    if faces_seen == 0 || idx.is_empty() {
        return Err("the file has no faces to draw".to_string());
    }

    // Centre it and make its largest side one unit, so it lands in the scene at
    // the same size as a built-in shape whatever units the file used.
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for p in verts.chunks_exact(6) {
        for a in 0..3 {
            lo[a] = lo[a].min(p[a]);
            hi[a] = hi[a].max(p[a]);
        }
    }
    let centre = [
        (lo[0] + hi[0]) * 0.5,
        (lo[1] + hi[1]) * 0.5,
        (lo[2] + hi[2]) * 0.5,
    ];
    let extent = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(hi[2] - lo[2]);
    if !extent.is_finite() || extent <= 1.0e-6 {
        return Err("the mesh has no size".to_string());
    }
    let k = 1.0 / extent;
    // Stand it on the floor the way a built-in shape stands: after scaling,
    // its lowest point sits at -0.5, so a primitive's height places it exactly
    // like a cube of the same size and it never floats or sinks.
    let lift = (hi[1] - lo[1]) * k * 0.5 - 0.5;
    for p in verts.chunks_exact_mut(6) {
        for a in 0..3 {
            p[a] = (p[a] - centre[a]) * k;
        }
        p[1] += lift;
    }

    Ok(Mesh { verts, idx })
}
