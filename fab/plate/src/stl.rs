//! Binary STL: one triangle soup of every part (STL has no objects or
//! colours; use 3MF for those).

use crate::{Part, Plate};
use std::io::{self, Write};

/// A binary STL's 80-byte header for `header`: its bytes, cut or zero-padded to 80. A binary
/// STL must not start with "solid" in any ASCII case or readers take it for ASCII, so such a
/// header is written after a `Makepad ` prefix.
pub fn binary_header(header: &str) -> [u8; 80] {
    let text = header.as_bytes();
    let solid = text.trim_ascii_start().get(..5).is_some_and(|head| head.eq_ignore_ascii_case(b"solid"));
    let prefix: &[u8] = if solid { b"Makepad " } else { b"" };
    let mut head = [0u8; 80];
    for (slot, byte) in head.iter_mut().zip(prefix.iter().chain(text)) {
        *slot = *byte;
    }
    head
}

/// Write `parts` as one binary STL.
pub fn write_binary(parts: &[&Part], header: &str, out: &mut impl Write) -> io::Result<()> {
    out.write_all(&binary_header(header))?;
    // A triangle with an index outside its part's vertices has no corners to write: left out.
    let valid = |m: &crate::PartMesh, t: &[u32; 3]| t.iter().all(|&v| (v as usize) < m.positions.len());
    let count: usize = parts.iter().map(|p| p.mesh.triangles.iter().filter(|t| valid(&p.mesh, t)).count()).sum();
    let count = u32::try_from(count).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "too many triangles for STL"))?;
    out.write_all(&count.to_le_bytes())?;
    let mut rec = [0u8; 50];
    for part in parts {
        let m = &part.mesh;
        for t in m.triangles.iter().filter(|t| valid(m, t)) {
            let a = m.positions[t[0] as usize];
            let b = m.positions[t[1] as usize];
            let c = m.positions[t[2] as usize];
            let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let mut n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            if len > 0.0 {
                n = [n[0] / len, n[1] / len, n[2] / len];
            }
            let mut at = 0;
            for p in [n, a, b, c] {
                for d in 0..3 {
                    rec[at..at + 4].copy_from_slice(&(p[d] as f32).to_le_bytes());
                    at += 4;
                }
            }
            rec[48] = 0;
            rec[49] = 0;
            out.write_all(&rec)?;
        }
    }
    Ok(())
}

/// The whole plate as binary STL bytes.
pub fn plate_to_stl(plate: &Plate) -> Vec<u8> {
    let parts: Vec<&Part> = plate.parts.iter().collect();
    let mut out = Vec::with_capacity(84 + 50 * plate.triangle_count());
    write_binary(&parts, "Makepad Fab", &mut out).expect("writing to memory cannot fail");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{test_cube, Part};

    #[test]
    fn cube_stl_size_and_count() {
        let plate = Plate {
            excluded: Vec::new(), settings: Vec::new(),
            parts: vec![Part { body_of: None, print: Vec::new(), print_mesh: None, paint: None, object: "c".into(), name: "c".into(), filament: 1, color: [1.0; 4], nozzle: None, mesh: test_cube([0.0; 3], 10.0), field_bounds: None, field_floor: None, ..Default::default() }],
        };
        let bytes = plate_to_stl(&plate);
        assert_eq!(bytes.len(), 84 + 12 * 50);
        assert_eq!(u32::from_le_bytes(bytes[80..84].try_into().unwrap()), 12);
        // First normal of the cube's bottom face points down.
        let nz = f32::from_le_bytes(bytes[92..96].try_into().unwrap());
        assert_eq!(nz, -1.0);
    }

    /// A header that starts with `solid` in any case is written after a prefix, so the file
    /// never reads as ASCII, and its triangles read back.
    #[test]
    fn binary_stl_never_starts_with_solid_magic() {
        let part = Part { object: "c".into(), name: "c".into(), filament: 1, color: [1.0; 4], mesh: test_cube([1.0, 2.0, 3.0], 10.0), ..Default::default() };
        let long = "solid".repeat(40);
        for header in ["solid bad", "SOLID bad", "  solid bad", "\tSOLID", "solidsolid", "sOlId", "Makepad Fab", "", long.as_str()] {
            let mut bytes = Vec::new();
            write_binary(&[&part], header, &mut bytes).unwrap();
            assert_eq!(bytes.len(), 84 + 12 * 50, "{header:?}: an 80-byte header, a count and 12 facets");
            assert!(!bytes[..80].trim_ascii_start()[..5].eq_ignore_ascii_case(b"solid"), "{header:?} still reads as ASCII: {:?}", &bytes[..12]);
            assert_eq!(u32::from_le_bytes(bytes[80..84].try_into().unwrap()), 12, "{header:?}: the count follows the header");
            // each facet: a normal, then three corners that are the cube's own
            let m = &part.mesh;
            for (k, t) in m.triangles.iter().enumerate() {
                let rec = &bytes[84 + 50 * k..84 + 50 * (k + 1)];
                for (c, v) in t.iter().enumerate() {
                    let read: Vec<f32> = (0..3).map(|d| f32::from_le_bytes(rec[12 + 12 * c + 4 * d..16 + 12 * c + 4 * d].try_into().unwrap())).collect();
                    assert_eq!(read, m.positions[*v as usize].map(|x| x as f32), "{header:?}: facet {k} corner {c}");
                }
            }
        }
        assert_eq!(&binary_header("SOLID bad")[..17], b"Makepad SOLID bad");
        assert_eq!(&binary_header("\tSOLID")[..14], b"Makepad \tSOLID", "a header that reads as ASCII after its leading whitespace is prefixed too");
        assert_eq!(&binary_header("Makepad Fab")[..12], b"Makepad Fab\0");

        // a triangle that names a vertex its part does not have is left out, and the count says so
        let mut broken = part.clone();
        broken.mesh.triangles.insert(3, [0, 1, 99]);
        let mut bytes = Vec::new();
        write_binary(&[&broken], "Makepad Fab", &mut bytes).unwrap();
        assert_eq!((bytes.len(), u32::from_le_bytes(bytes[80..84].try_into().unwrap())), (84 + 12 * 50, 12), "the 12 whole facets alone");
    }
}
