//! A glTF binary (.glb) reader: enough of the format to bring a model in with
//! its texture coordinates and its base-colour image.
//!
//! The container is a twelve byte header and a run of chunks; the first chunk
//! is the JSON scene description and the second is the binary blob every
//! bufferView points into. Inside the JSON this reads only what a still life
//! needs: the first mesh's first primitive, its POSITION, NORMAL and
//! TEXCOORD_0 accessors, its indices, and the base-colour image of its
//! material. Everything else in the file is skipped, not rejected.

use crate::obj::{MAX_POSITIONS, MAX_TRIS};
use glam::{Mat4, Quat, Vec3};

/// A model read from a .glb, ready for the renderer: eight floats a vertex
/// (position, normal, texture coordinate) and 16-bit indices.
pub struct Glb {
    pub verts: Vec<f32>,
    pub idx: Vec<u16>,
    /// The base-colour image bytes exactly as stored, with its mime type.
    pub image: Option<(Vec<u8>, String)>,
    /// The tangent-space normal map, exactly as stored, with its mime type.
    pub normal: Option<(Vec<u8>, String)>,
    /// The metallic-roughness map: green is roughness, blue is metalness.
    pub mr: Option<(Vec<u8>, String)>,
    /// Ambient occlusion, read from the red channel.
    pub occlusion: Option<(Vec<u8>, String)>,
    /// What the surface emits, when the material says it glows.
    pub emissive: Option<(Vec<u8>, String)>,
    /// What the material says about how the surface behaves.
    pub material: Material,
    /// Every primitive of every mesh in the file, each with its own material.
    pub parts: Vec<Part>,
}

/// One drawable piece of a file, with the material and maps it names.
#[derive(Clone)]
pub struct Part {
    pub verts: Vec<f32>,
    pub idx: Vec<u16>,
    pub image: Option<(Vec<u8>, String)>,
    pub normal: Option<(Vec<u8>, String)>,
    pub mr: Option<(Vec<u8>, String)>,
    pub occlusion: Option<(Vec<u8>, String)>,
    pub emissive: Option<(Vec<u8>, String)>,
    pub material: Material,
}

/// The metallic-roughness values a glTF material carries. The defaults are the
/// ones the specification gives a material that leaves them out: white, fully
/// metallic, fully rough.
#[derive(Clone, Copy)]
pub struct Material {
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    /// How strongly the normal map bends the surface. 1.0 when the file says
    /// nothing, which is the specification's default.
    pub normal_scale: f32,
    /// 0 opaque, 1 mask, 2 blend.
    pub alpha_mode: u8,
    pub alpha_cutoff: f32,
    pub double_sided: bool,
    /// Emissive colour, multiplied by the emissive image when there is one.
    pub emissive: [f32; 3],
}

impl Default for Material {
    fn default() -> Self {
        Material {
            base_color: [1.0, 1.0, 1.0, 1.0],
            metallic: 1.0,
            roughness: 1.0,
            normal_scale: 1.0,
            alpha_mode: 0,
            alpha_cutoff: 0.5,
            double_sided: false,
            emissive: [0.0, 0.0, 0.0],
        }
    }
}

impl Glb {
    pub fn tris(&self) -> usize {
        self.idx.len() / 3
    }
    pub fn verts_count(&self) -> usize {
        self.verts.len() / 8
    }
}

struct View<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> View<'a> {
    fn ws(&mut self) {
        while self.at < self.data.len() {
            match self.data[self.at] {
                b' ' | b'\n' | b'\r' | b'\t' => self.at += 1,
                _ => break,
            }
        }
    }
    fn eat(&mut self, c: u8) -> Result<(), String> {
        self.ws();
        if self.data.get(self.at) == Some(&c) {
            self.at += 1;
            Ok(())
        } else {
            Err(format!("expected '{}' at {}", c as char, self.at))
        }
    }
    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.data.get(self.at).copied()
    }
    fn string(&mut self) -> Result<String, String> {
        self.eat(b'"')?;
        let mut out = String::new();
        while self.at < self.data.len() {
            let c = self.data[self.at];
            self.at += 1;
            match c {
                b'"' => return Ok(out),
                b'\\' => {
                    let e = *self.data.get(self.at).ok_or("escape cut short")?;
                    self.at += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'n' => out.push('\n'),
                        b't' => out.push('\t'),
                        b'r' => out.push('\r'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'u' => {
                            let hex = self
                                .data
                                .get(self.at..self.at + 4)
                                .ok_or("escape cut short")?;
                            self.at += 4;
                            let s = std::str::from_utf8(hex).map_err(|_| "bad escape")?;
                            let v = u32::from_str_radix(s, 16).map_err(|_| "bad escape")?;
                            out.push(char::from_u32(v).unwrap_or('?'));
                        }
                        other => return Err(format!("escape '\\{}'", other as char)),
                    }
                }
                _ => out.push(c as char),
            }
        }
        Err("string cut short".into())
    }
    fn number(&mut self) -> Result<f64, String> {
        self.ws();
        let start = self.at;
        while self.at < self.data.len() {
            match self.data[self.at] {
                b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9' => self.at += 1,
                _ => break,
            }
        }
        let s = std::str::from_utf8(&self.data[start..self.at]).map_err(|_| "bad number")?;
        s.parse::<f64>().map_err(|_| format!("bad number '{}'", s))
    }
}

/// The few shapes a glTF field takes that this reader cares about. Objects keep
/// their keys so a lookup is a scan of a handful of entries.
#[derive(Clone, Debug)]
enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(kv) => kv.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    fn at(&self, i: usize) -> Option<&Json> {
        match self {
            Json::Arr(v) => v.get(i),
            _ => None,
        }
    }
    fn num(&self) -> Option<f64> {
        match self {
            Json::Num(v) => Some(*v),
            _ => None,
        }
    }
    fn int(&self) -> Option<usize> {
        self.num().map(|v| v as usize)
    }
    fn text(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
}

fn parse_json(data: &[u8]) -> Result<Json, String> {
    let mut v = View { data, at: 0 };
    let out = value(&mut v)?;
    Ok(out)
}

fn value(v: &mut View) -> Result<Json, String> {
    match v.peek().ok_or("json ended early")? {
        b'{' => {
            v.eat(b'{')?;
            let mut kv = Vec::new();
            if v.peek() == Some(b'}') {
                v.eat(b'}')?;
                return Ok(Json::Obj(kv));
            }
            loop {
                let k = v.string()?;
                v.eat(b':')?;
                let val = value(v)?;
                kv.push((k, val));
                match v.peek() {
                    Some(b',') => {
                        v.eat(b',')?;
                    }
                    Some(b'}') => {
                        v.eat(b'}')?;
                        return Ok(Json::Obj(kv));
                    }
                    _ => return Err("object cut short".into()),
                }
            }
        }
        b'[' => {
            v.eat(b'[')?;
            let mut items = Vec::new();
            if v.peek() == Some(b']') {
                v.eat(b']')?;
                return Ok(Json::Arr(items));
            }
            loop {
                items.push(value(v)?);
                match v.peek() {
                    Some(b',') => {
                        v.eat(b',')?;
                    }
                    Some(b']') => {
                        v.eat(b']')?;
                        return Ok(Json::Arr(items));
                    }
                    _ => return Err("array cut short".into()),
                }
            }
        }
        b'"' => Ok(Json::Str(v.string()?)),
        b't' => {
            v.at += 4;
            Ok(Json::Bool(true))
        }
        b'f' => {
            v.at += 5;
            Ok(Json::Bool(false))
        }
        b'n' => {
            v.at += 4;
            Ok(Json::Null)
        }
        _ => Ok(Json::Num(v.number()?)),
    }
}

fn u32_at(b: &[u8], at: usize) -> Result<u32, String> {
    b.get(at..at + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| "chunk header cut short".to_string())
}

/// Read one accessor into floats, honouring its view, its own offset, its
/// component type and how many components a element has.
fn floats(
    json: &Json,
    bin: &[u8],
    accessor: usize,
    want: usize,
) -> Result<(Vec<f32>, usize), String> {
    let acc = json
        .get("accessors")
        .and_then(|a| a.at(accessor))
        .ok_or_else(|| format!("no accessor {}", accessor))?;
    let view_i = acc
        .get("bufferView")
        .and_then(|v| v.int())
        .ok_or("accessor without a view")?;
    let view = json
        .get("bufferViews")
        .and_then(|v| v.at(view_i))
        .ok_or("no bufferView")?;
    let offset = view.get("byteOffset").and_then(|v| v.int()).unwrap_or(0)
        + acc.get("byteOffset").and_then(|v| v.int()).unwrap_or(0);
    let count = acc.get("count").and_then(|v| v.int()).ok_or("no count")?;
    let comps = match acc.get("type").and_then(|t| t.text()) {
        Some("SCALAR") => 1,
        Some("VEC2") => 2,
        Some("VEC3") => 3,
        Some("VEC4") => 4,
        other => return Err(format!("accessor type {:?}", other)),
    };
    if comps != want {
        return Err(format!("wanted {} components, got {}", want, comps));
    }
    let component = acc.get("componentType").and_then(|v| v.int()).unwrap_or(5126);
    let stride = view
        .get("byteStride")
        .and_then(|v| v.int())
        .unwrap_or(comps * if component == 5126 { 4 } else { 2 });
    let mut out = Vec::with_capacity(count * comps);
    for i in 0..count {
        for c in 0..comps {
            let at = offset + i * stride + c * 4;
            match component {
                5126 => {
                    let s = bin
                        .get(at..at + 4)
                        .ok_or("accessor ran past the buffer")?;
                    out.push(f32::from_le_bytes([s[0], s[1], s[2], s[3]]));
                }
                5123 => {
                    let s = bin.get(at..at + 2).ok_or("accessor ran past the buffer")?;
                    out.push(u16::from_le_bytes([s[0], s[1]]) as f32);
                }
                other => return Err(format!("component type {}", other)),
            }
        }
    }
    Ok((out, count))
}

/// Read a .glb into a mesh and its base-colour image.
pub fn parse(bytes: &[u8]) -> Result<Glb, String> {
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        return Err("not a glb".into());
    }
    let version = u32_at(bytes, 4)?;
    if version != 2 {
        return Err(format!("glb version {}", version));
    }
    let total = u32_at(bytes, 8)? as usize;
    if total != bytes.len() {
        return Err(format!("header says {} bytes, file is {}", total, bytes.len()));
    }
    let json_len = u32_at(bytes, 12)? as usize;
    let json_kind = &bytes[16..20];
    if json_kind != b"JSON" {
        return Err("first chunk is not JSON".into());
    }
    let json = parse_json(
        bytes
            .get(20..20 + json_len)
            .ok_or("json chunk cut short")?,
    )?;
    // The binary chunk follows the JSON chunk, padded to four bytes.
    let mut at = 20 + json_len;
    let mut bin: &[u8] = &[];
    while at + 8 <= bytes.len() {
        let len = u32_at(bytes, at)? as usize;
        let kind = &bytes[at + 4..at + 8];
        let body = bytes.get(at + 8..at + 8 + len).ok_or("chunk cut short")?;
        if kind == b"BIN\0" {
            bin = body;
            break;
        }
        at += 8 + len;
    }
    if bin.is_empty() {
        return Err("no binary chunk".into());
    }

    let mut parts: Vec<Part> = Vec::new();
    let mut total_tris = 0usize;
    // A file places its meshes on nodes, and the node tree carries the
    // translation, rotation and scale. Read the tree and walk it, so a model
    // comes in where the file put it instead of piled at the origin.
    let nodes = json.get("nodes");
    let mut roots: Vec<usize> = Vec::new();
    if let Some(scene) = json
        .get("scene")
        .and_then(|s| s.int())
        .and_then(|i| json.get("scenes").and_then(|s| s.at(i)))
    {
        if let Some(list) = scene.get("nodes") {
            let mut i = 0;
            while let Some(n) = list.at(i) {
                if let Some(n) = n.int() {
                    roots.push(n);
                }
                i += 1;
            }
        }
    }
    if roots.is_empty() {
        let mut is_child: Vec<usize> = Vec::new();
        if let Some(list) = nodes {
            let mut i = 0;
            while let Some(n) = list.at(i) {
                if let Some(kids) = n.get("children") {
                    let mut k = 0;
                    while let Some(c) = kids.at(k) {
                        if let Some(c) = c.int() {
                            is_child.push(c);
                        }
                        k += 1;
                    }
                }
                i += 1;
            }
            let mut count = 0;
            while list.at(count).is_some() {
                count += 1;
            }
            for i in 0..count {
                if !is_child.contains(&i) {
                    roots.push(i);
                }
            }
        }
    }
    for root in roots {
        walk_node(&json, bin, root, Mat4::IDENTITY, 0, &mut parts, &mut total_tris)?;
    }
    if parts.is_empty() {
        return Err("no mesh".into());
    }
    let first = parts[0].clone();
    Ok(Glb {
        verts: first.verts,
        idx: first.idx,
        image: first.image,
        normal: first.normal,
        mr: first.mr,
        occlusion: first.occlusion,
        emissive: first.emissive,
        material: first.material,
        parts,
    })
}

/// One node of the tree, its children, and the meshes hanging off it, with the
/// parent's transform carried down.
fn walk_node(
    json: &Json,
    bin: &[u8],
    index: usize,
    parent: Mat4,
    depth: usize,
    parts: &mut Vec<Part>,
    total_tris: &mut usize,
) -> Result<(), String> {
    if depth > 32 {
        return Err("node tree is deeper than 32".into());
    }
    let Some(node) = json.get("nodes").and_then(|n| n.at(index)) else {
        return Ok(());
    };
    let world = parent * node_matrix(node);
    if let Some(mesh_i) = node.get("mesh").and_then(|m| m.int()) {
        if let Some(prims) = json
            .get("meshes")
            .and_then(|m| m.at(mesh_i))
            .and_then(|m| m.get("primitives"))
        {
            let mut pi = 0;
            while let Some(prim) = prims.at(pi) {
                let mut part = read_prim(json, bin, prim)?;
                place(&mut part, world);
                *total_tris += part.idx.len() / 3;
                if *total_tris > MAX_TRIS {
                    return Err(format!("{} triangles is over the limit", total_tris));
                }
                parts.push(part);
                pi += 1;
            }
        }
    }
    if let Some(kids) = node.get("children") {
        let mut k = 0;
        while let Some(child) = kids.at(k) {
            if let Some(child) = child.int() {
                walk_node(json, bin, child, world, depth + 1, parts, total_tris)?;
            }
            k += 1;
        }
    }
    Ok(())
}

/// A node's own transform: either a matrix, or translation, rotation and scale.
fn node_matrix(node: &Json) -> Mat4 {
    if let Some(m) = node.get("matrix").and_then(|v| v.nums()) {
        if m.len() == 16 {
            let mut a = [0.0f32; 16];
            for (i, v) in m.iter().enumerate() {
                a[i] = *v as f32;
            }
            return Mat4::from_cols_array(&a);
        }
    }
    let t = node
        .get("translation")
        .and_then(|v| v.nums())
        .filter(|v| v.len() == 3)
        .map(|v| Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32))
        .unwrap_or(Vec3::ZERO);
    let r = node
        .get("rotation")
        .and_then(|v| v.nums())
        .filter(|v| v.len() == 4)
        .map(|v| Quat::from_xyzw(v[0] as f32, v[1] as f32, v[2] as f32, v[3] as f32).normalize())
        .unwrap_or(Quat::IDENTITY);
    let s = node
        .get("scale")
        .and_then(|v| v.nums())
        .filter(|v| v.len() == 3)
        .map(|v| Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32))
        .unwrap_or(Vec3::ONE);
    Mat4::from_scale_rotation_translation(s, r, t)
}

/// Put a part's vertices where the node tree says they go. Normals take the
/// inverse transpose, which keeps them square to the surface when the scale is
/// not the same on every axis.
fn place(part: &mut Part, world: Mat4) {
    let normal_m = Mat4::from_mat3(glam::Mat3::from_mat4(world).inverse().transpose());
    for v in part.verts.chunks_mut(8) {
        let p = world.transform_point3(Vec3::new(v[0], v[1], v[2]));
        v[0] = p.x;
        v[1] = p.y;
        v[2] = p.z;
        let n = normal_m.transform_vector3(Vec3::new(v[3], v[4], v[5])).normalize_or_zero();
        v[3] = n.x;
        v[4] = n.y;
        v[5] = n.z;
    }
}

/// One drawable piece of a file: a primitive with its own material and maps.
fn read_prim(json: &Json, bin: &[u8], prim: &Json) -> Result<Part, String> {
    let attr = prim.get("attributes").ok_or("primitive without attributes")?;
    let pos_i = attr.get("POSITION").and_then(|v| v.int()).ok_or("no POSITION")?;
    let (pos, count) = floats(json, bin, pos_i, 3)?;
    if count > MAX_POSITIONS {
        return Err(format!("{} positions is over the limit", count));
    }
    let nrm = match attr.get("NORMAL").and_then(|v| v.int()) {
        Some(i) => floats(json, bin, i, 3)?.0,
        None => vec![0.0; count * 3],
    };
    let uv = match attr.get("TEXCOORD_0").and_then(|v| v.int()) {
        Some(i) => floats(json, bin, i, 2)?.0,
        None => vec![0.0; count * 2],
    };
    let idx: Vec<u16> = match prim.get("indices").and_then(|v| v.int()) {
        Some(i) => {
            let (v, _) = floats(json, bin, i, 1)?;
            v.iter().map(|f| *f as u16).collect()
        }
        None => (0..count as u16).collect(),
    };
    if idx.len() / 3 > MAX_TRIS {
        return Err(format!("{} triangles is over the limit", idx.len() / 3));
    }
    if let Some(bad) = idx.iter().find(|i| **i as usize >= count) {
        return Err(format!("index {} is past the {} positions", bad, count));
    }

    // The base colour image: material -> texture -> image -> bufferView.
    let mut image = None;
    let mut normal = None;
    let mut mr = None;
    let mut occlusion = None;
    let mut emissive = None;
    let mut material = Material::default();
    if let Some(mat) = prim
        .get("material")
        .and_then(|m| m.int())
        .and_then(|i| json.get("materials").and_then(|m| m.at(i)))
    {
        if let Some(pbr) = mat.get("pbrMetallicRoughness") {
            if let Some(c) = pbr.get("baseColorFactor").and_then(|v| v.nums()) {
                if c.len() == 4 {
                    material.base_color = [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32];
                }
            }
            if let Some(m) = pbr.get("metallicFactor").and_then(|v| v.num()) {
                material.metallic = m as f32;
            }
            if let Some(r) = pbr.get("roughnessFactor").and_then(|v| v.num()) {
                material.roughness = r as f32;
            }
        }
        image = image_of(
            json,
            bin,
            mat.get("pbrMetallicRoughness")
                .and_then(|p| p.get("baseColorTexture")),
        )?;
        mr = image_of(
            json,
            bin,
            mat.get("pbrMetallicRoughness")
                .and_then(|p| p.get("metallicRoughnessTexture")),
        )?;
        occlusion = image_of(&json, bin, mat.get("occlusionTexture"))?;
        emissive = image_of(&json, bin, mat.get("emissiveTexture"))?;
        if let Some(e) = mat.get("emissiveFactor").and_then(|v| v.nums()) {
            if e.len() == 3 {
                material.emissive = [e[0] as f32, e[1] as f32, e[2] as f32];
            }
        }
        match mat.text_or("alphaMode").unwrap_or("OPAQUE") {
            "MASK" => material.alpha_mode = 1,
            "BLEND" => material.alpha_mode = 2,
            _ => material.alpha_mode = 0,
        }
        if let Some(c) = mat.get("alphaCutoff").and_then(|v| v.num()) {
            material.alpha_cutoff = c as f32;
        }
        material.double_sided = mat
            .get("doubleSided")
            .map(|v| matches!(v, Json::Bool(true)))
            .unwrap_or(false);
        if let Some(nt) = mat.get("normalTexture") {
            normal = image_of(json, bin, Some(nt))?;
            if let Some(sc) = nt.get("scale").and_then(|v| v.num()) {
                material.normal_scale = sc as f32;
            }
        }
    }

    let mut verts = Vec::with_capacity(count * 8);
    for i in 0..count {
        verts.extend_from_slice(&[pos[i * 3], pos[i * 3 + 1], pos[i * 3 + 2]]);
        verts.extend_from_slice(&[nrm[i * 3], nrm[i * 3 + 1], nrm[i * 3 + 2]]);
        verts.extend_from_slice(&[uv[i * 2], uv[i * 2 + 1]]);
    }
    Ok(Part {
        verts,
        idx,
        image,
        normal,
        mr,
        occlusion,
        emissive,
        material,
    })
}


impl Json {
    /// The numbers of an array, if this is one and every entry is a number.
    fn nums(&self) -> Option<Vec<f64>> {
        match self {
            Json::Arr(items) => items.iter().map(|v| v.num()).collect(),
            _ => None,
        }
    }

    fn text_or(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(|v| v.text())
    }
}

/// Walk a texture reference to the image bytes behind it: texture index ->
/// image -> bufferView slice. Returns None when the file names no texture.
fn image_of(
    json: &Json,
    bin: &[u8],
    tex_ref: Option<&Json>,
) -> Result<Option<(Vec<u8>, String)>, String> {
    let Some(tex) = tex_ref.and_then(|t| t.get("index")).and_then(|i| i.int()) else {
        return Ok(None);
    };
    let src = json
        .get("textures")
        .and_then(|t| t.at(tex))
        .and_then(|t| t.get("source"))
        .and_then(|s| s.int());
    let Some(img) = src.and_then(|i| json.get("images").and_then(|m| m.at(i))) else {
        return Ok(None);
    };
    let mime = img.text_or("mimeType").unwrap_or("image/png").to_string();
    let Some(view_i) = img.get("bufferView").and_then(|v| v.int()) else {
        return Ok(None);
    };
    let view = json
        .get("bufferViews")
        .and_then(|v| v.at(view_i))
        .ok_or("image bufferView missing")?;
    let off = view.get("byteOffset").and_then(|v| v.int()).unwrap_or(0);
    let len = view.get("byteLength").and_then(|v| v.int()).unwrap_or(0);
    Ok(bin.get(off..off + len).map(|s| (s.to_vec(), mime)))
}

/// Decode an image to tightly packed RGBA8, PNG or JPEG, which are the two
/// formats glTF allows. `srgb` is true for a colour image and false for data
/// such as a normal map, which must be left exactly as the file wrote it.
pub fn decode_image(bytes: &[u8], srgb: bool) -> Option<(u32, u32, Vec<u8>)> {
    if bytes.len() > 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        return decode_jpeg(bytes, srgb);
    }
    decode_png(bytes, srgb)
}

/// A JPEG, widened to RGBA. The decoder gives RGB, grey or CMYK; anything we
/// cannot widen is refused rather than guessed at.
fn decode_jpeg(bytes: &[u8], srgb: bool) -> Option<(u32, u32, Vec<u8>)> {
    let mut dec = jpeg_decoder::Decoder::new(bytes);
    let px = dec.decode().ok()?;
    let info = dec.info()?;
    let (w, h) = (info.width as u32, info.height as u32);
    if w == 0 || h == 0 || w > 4096 || h > 4096 {
        return None;
    }
    let mut rgba = match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => px
            .chunks(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect::<Vec<u8>>(),
        jpeg_decoder::PixelFormat::L8 => px.iter().flat_map(|g| [*g, *g, *g, 255]).collect(),
        jpeg_decoder::PixelFormat::L16 => px
            .chunks(2)
            .flat_map(|p| [p[0], p[0], p[0], 255])
            .collect(),
        _ => return None,
    };
    if rgba.len() != (w as usize) * (h as usize) * 4 {
        return None;
    }
    if srgb {
        for p in rgba.chunks_mut(4) {
            for c in 0..3 {
                let v = p[c] as f32 / 255.0;
                let lin = if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                };
                p[c] = (lin * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            }
        }
    }
    Some((w, h, rgba))
}

/// Decode a PNG to tightly packed RGBA8.
pub fn decode_png(bytes: &[u8], srgb: bool) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = png_crate::Decoder::new(bytes);
    decoder.set_transformations(png_crate::Transformations::EXPAND);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    let (w, h) = (info.width, info.height);
    if w == 0 || h == 0 || w > 4096 || h > 4096 {
        return None;
    }
    let mut rgba = match info.color_type {
        png_crate::ColorType::Rgba => buf,
        png_crate::ColorType::Rgb => buf
            .chunks(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png_crate::ColorType::Grayscale => buf.iter().flat_map(|g| [*g, *g, *g, 255]).collect(),
        png_crate::ColorType::GrayscaleAlpha => buf
            .chunks(2)
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png_crate::ColorType::Indexed => return None,
    };
    if rgba.len() != (w as usize) * (h as usize) * 4 {
        return None;
    }
    // A base-colour image is stored in sRGB and the shader works in linear
    // light, so it is decoded here once. A normal map is data, not colour, and
    // must be left exactly as the file wrote it.
    for px in rgba.chunks_mut(4).take(if srgb { usize::MAX } else { 0 }) {
        for c in 0..3 {
            let v = px[c] as f32 / 255.0;
            let lin = if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            };
            px[c] = (lin * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        }
    }
    Some((w, h, rgba))
}
