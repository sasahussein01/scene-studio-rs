//! Rebuild the desktop render harness mesh input from the actual Rust library.
//! Run: rustc tools/dump-library.rs -o /tmp/dump-library && /tmp/dump-library > library-meshes.txt
#[allow(dead_code)]
#[path = "../src/shapes.rs"]
mod shapes;

use std::io::{self, Write};

fn main() -> io::Result<()> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    for slot in 0..shapes::LIBRARY_COUNT {
        let (verts, indices) = shapes::library_geometry(slot);
        let (half, wide) = shapes::library_metrics(slot);
        assert_eq!(verts.len() % 9, 0);
        assert!(verts.iter().all(|v| v.is_finite()));
        assert!(indices.iter().all(|&i| (i as usize) < verts.len() / 9));
        assert_eq!(verts.chunks_exact(9).map(|v| v[1]).min_by(f32::total_cmp), Some(-half));
        writeln!(out, "{} {} {} {} {}", slot, verts.len() / 9, indices.len(), half, wide)?;
        for value in verts { write!(out, "{value} ")?; }
        writeln!(out)?;
        for index in indices { write!(out, "{index} ")?; }
        writeln!(out)?;
    }
    Ok(())
}
