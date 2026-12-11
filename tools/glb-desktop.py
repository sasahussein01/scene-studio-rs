"""Run the app's .glb reader on the desktop and print what it read."""
import os, subprocess, sys, tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MAIN = '''
#[path = "/tmp/v047/src/obj.rs"] mod obj;
#[path = "/tmp/v047/src/glb.rs"] mod glb;
fn bytemuck_ish(v: &[f32]) -> Vec<u8> { v.iter().flat_map(|f| f.to_le_bytes()).collect() }
fn bytemuck_ish_u16(v: &[u16]) -> Vec<u8> { v.iter().flat_map(|f| f.to_le_bytes()).collect() }
fn main() {
    let path = std::env::args().nth(1).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    match glb::parse(&bytes) {
        Ok(g) => {
            let mut uv = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
            for v in g.verts.chunks(8) {
                uv.0 = uv.0.min(v[6]); uv.1 = uv.1.max(v[6]);
                uv.2 = uv.2.min(v[7]); uv.3 = uv.3.max(v[7]);
            }
            let mut widened: Vec<f32> = Vec::new();
            for v in g.verts.chunks(8) {
                widened.extend_from_slice(&v[0..6]);
                widened.extend_from_slice(&[1.0, 1.0, 1.0]);
                widened.extend_from_slice(&v[6..8]);
            }
            std::fs::write("/tmp/glb_verts.bin", bytemuck_ish(&widened)).unwrap();
            std::fs::write("/tmp/glb_idx.bin", bytemuck_ish_u16(&g.idx)).unwrap();
            match &g.occlusion {
                Some((bytes, mime)) => println!("occlusion {} {} bytes", mime, bytes.len()),
                None => println!("occlusion none"),
            }
            match &g.emissive {
                Some((bytes, mime)) => println!("emissive {} {} bytes", mime, bytes.len()),
                None => println!("emissive none"),
            }
            match &g.mr {
                Some((bytes, mime)) => {
                    std::fs::write("/tmp/glb_mr.png", bytes).unwrap();
                    println!("mr {} {} bytes", mime, bytes.len());
                }
                None => {
                    let _ = std::fs::remove_file("/tmp/glb_mr.png");
                    println!("mr none");
                }
            }
            match &g.normal {
                Some((bytes, mime)) => {
                    std::fs::write("/tmp/glb_normal.png", bytes).unwrap();
                    println!("normal {} {} bytes, scale {:.3}", mime, bytes.len(), g.material.normal_scale);
                }
                None => {
                    let _ = std::fs::remove_file("/tmp/glb_normal.png");
                    println!("normal none");
                }
            }
            println!("material base {:?} metallic {:.3} roughness {:.3} alphaMode {} cutoff {:.3} doubleSided {}",
                g.material.base_color, g.material.metallic, g.material.roughness,
                g.material.alpha_mode, g.material.alpha_cutoff, g.material.double_sided);
            std::fs::write("/tmp/glb_mat.txt", format!("{} {} {} {} {} {} {} {} {} {}",
                g.material.base_color[0], g.material.base_color[1], g.material.base_color[2],
                g.material.base_color[3], g.material.metallic, g.material.roughness, g.material.normal_scale,
                g.material.alpha_mode, g.material.alpha_cutoff,
                if g.material.double_sided { 1 } else { 0 })).unwrap();
            println!("parts {}", g.parts.len());
            for (k, part) in g.parts.iter().enumerate() {
                match part.image.as_ref().and_then(|(b, _m)| glb::decode_image(b, true)) {
                    Some((w0, h0, px)) => println!("  part {} base {}x{} {} bytes decoded", k, w0, h0, px.len()),
                    None => println!("  part {} base not decodable", k),
                }
                let mut w: Vec<f32> = Vec::new();
                for v in part.verts.chunks(8) {
                    w.extend_from_slice(&v[0..6]);
                    w.extend_from_slice(&[1.0, 1.0, 1.0]);
                    w.extend_from_slice(&v[6..8]);
                }
                std::fs::write(format!("/tmp/glb_p{}_verts.bin", k), bytemuck_ish(&w)).unwrap();
                std::fs::write(format!("/tmp/glb_p{}_idx.bin", k), bytemuck_ish_u16(&part.idx)).unwrap();
                std::fs::write(format!("/tmp/glb_p{}_mat.txt", k), format!("{} {} {} {} {} {} {} {} {} {} {} {} {}",
                    part.material.base_color[0], part.material.base_color[1],
                    part.material.base_color[2], part.material.base_color[3],
                    part.material.metallic, part.material.roughness, part.material.normal_scale,
                    part.material.alpha_mode, part.material.alpha_cutoff,
                    if part.material.double_sided { 1 } else { 0 },
                    part.material.emissive[0], part.material.emissive[1],
                    part.material.emissive[2])).unwrap();
                for (suffix, data) in [("image", &part.image), ("normal", &part.normal),
                                       ("mr", &part.mr), ("occl", &part.occlusion),
                                       ("emis", &part.emissive)] {
                    let path = format!("/tmp/glb_p{}_{}.png", k, suffix);
                    match data {
                        Some((bytes, _mime)) => { std::fs::write(&path, bytes).unwrap(); }
                        None => { let _ = std::fs::remove_file(&path); }
                    }
                }
            }
            for (k, part) in g.parts.iter().enumerate() {
                println!("  part {} verts {} tris {} metallic {:.2} roughness {:.2} alpha {} colour {:?}",
                    k, part.verts.len() / 8, part.idx.len() / 3,
                    part.material.metallic, part.material.roughness,
                    part.material.alpha_mode, part.material.base_color);
            }
            println!("verts {} tris {} uv u[{:.3},{:.3}] v[{:.3},{:.3}]",
                g.verts_count(), g.tris(), uv.0, uv.1, uv.2, uv.3);
            match &g.image {
                Some((bytes, mime)) => {
                    let mut wh = (0u32, 0u32);
                    for i in 0..bytes.len().saturating_sub(8) {
                        if &bytes[i..i + 4] == b"IHDR" {
                            wh = (u32::from_be_bytes([bytes[i+4],bytes[i+5],bytes[i+6],bytes[i+7]]),
                                  u32::from_be_bytes([bytes[i+8],bytes[i+9],bytes[i+10],bytes[i+11]]));
                            break;
                        }
                    }
                    std::fs::write("/tmp/glb_image.bin", bytes).unwrap();
                    println!("image {} {}x{} {} bytes", mime, wh.0, wh.1, bytes.len());
                }
                None => println!("image none"),
            }
        }
        Err(e) => { println!("ERROR {}", e); std::process::exit(1); }
    }
}
'''

def build(directory):
    """Build a tiny cargo project that pulls in the app's reader and the same
    png crate the app depends on, so the desktop path runs the app's code."""
    d = Path(directory)
    (d / 'src').mkdir(parents=True, exist_ok=True)
    (d / 'Cargo.toml').write_text(
        '[package]\nname = "glbdesk"\nversion = "0.0.0"\nedition = "2021"\n\n'
        '[dependencies]\npng_crate = { package = "png", version = "0.17" }\nglam = "0.30"\njpeg-decoder = "0.3"\n')
    (d / 'src/main.rs').write_text(MAIN)
    subprocess.run([os.environ.get('CARGO', os.path.expanduser('~/.cargo/bin/cargo')), 'build', '--release', '--quiet', '--manifest-path', str(d / 'Cargo.toml')],
                   check=True, env={**os.environ, 'CARGO_TARGET_DIR': str(d / 'target')})
    return d / 'target/release/glbdesk'

if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as d:
        exe = build(d)
        subprocess.run([str(exe)] + sys.argv[1:], check=False)
