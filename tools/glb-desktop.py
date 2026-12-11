"""Run the app's .glb reader on the desktop and print what it read."""
import os, subprocess, sys, tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MAIN = '''
#[path = "ROOT/src/obj.rs"] mod obj;
#[path = "ROOT/src/glb.rs"] mod glb;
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
            std::fs::write("/tmp/glb_verts.bin", bytemuck_ish(&g.verts)).unwrap();
            std::fs::write("/tmp/glb_idx.bin", bytemuck_ish_u16(&g.idx)).unwrap();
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
'''.replace('ROOT', str(ROOT))

def build(directory):
    p = Path(directory) / 'glb_desktop.rs'
    p.write_text(MAIN)
    exe = p.with_suffix('')
    subprocess.run([os.environ.get('RUSTC', 'rustc'), '--edition=2021', str(p), '-o', str(exe)], check=True)
    return exe

if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as d:
        exe = build(d)
        subprocess.run([str(exe)] + sys.argv[1:], check=False)
