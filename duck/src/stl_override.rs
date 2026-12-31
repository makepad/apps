//! Someone's own meshes in place of the sculpted ones: `<name>.stl` in the duck's `meshes` folder, in mm
//! in the link's frame, for any mesh of [`crate::duck_model`] by its name (`torso`, `head`,
//! `beak_lower`, `left_foot`, `right_foot` ...). Text and binary files are read. They are looked for
//! when the app starts and never copied.
use crate::duck_model::{Mesh, NamedMesh};
use crate::mesh_upload::smoothed;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Nothing on this robot is further from its link than this, mm.
const REACH_MM: f32 = 400.;
/// More than this is a scan, not a part.
const MOST_TRIANGLES: usize = 2_000_000;
const MOST_BYTES: u64 = 64 << 20;

pub fn folder() -> PathBuf {
    makepad_widgets::makepad_platform::home::app_state_home().join("duck").join("meshes")
}

/// Puts the folder's meshes in place of the ones of the same name. Returns what to tell about each
/// file: that it is used, or why not.
pub fn apply(folder: &Path, meshes: &mut [NamedMesh]) -> Vec<String> {
    let Ok(files) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut told = Vec::new();
    for path in files.flatten().map(|file| file.path()).filter(|path| path.extension().is_some_and(|end| end.eq_ignore_ascii_case("stl"))) {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let done = match meshes.iter_mut().find(|part| part.name == name) {
            None => Err(String::from("no part has this name")),
            Some(part) => load(&path).and_then(|bytes| read(&bytes)).map(|mesh| part.mesh = mesh),
        };
        told.push(match done {
            Ok(()) => format!("The mesh {name}.stl is used"),
            Err(why) => format!("The mesh {name}.stl is not used: {why}"),
        });
    }
    told
}

/// A plain file's bytes, if they are not too many. Links, pipes and folders are not followed or opened.
fn load(path: &Path) -> Result<Vec<u8>, String> {
    let about = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !about.file_type().is_file() {
        return Err("it is no plain file".into());
    }
    let mut bytes = Vec::new();
    if about.len() <= MOST_BYTES {
        // It may grow while it is read.
        std::fs::File::open(path).and_then(|file| file.take(MOST_BYTES + 1).read_to_end(&mut bytes)).map_err(|e| e.to_string())?;
    }
    if about.len().max(bytes.len() as u64) > MOST_BYTES {
        return Err(format!("it is larger than {} MB", MOST_BYTES >> 20));
    }
    Ok(bytes)
}

/// Reads a binary or text STL.
pub fn read(bytes: &[u8]) -> Result<Mesh, String> {
    let count = bytes.get(80..84).map(|n| u32::from_le_bytes([n[0], n[1], n[2], n[3]]) as usize);
    // Binary files may begin with "solid" as well; only their length tells.
    let corners = match count.filter(|n| n.checked_mul(50).and_then(|size| size.checked_add(84)) == Some(bytes.len())) {
        Some(count) if count > MOST_TRIANGLES => return Err(format!("{count} triangles are too many")),
        Some(_) => bytes[84..].as_chunks::<50>().0.iter().flat_map(|t| {
            [12, 24, 36].map(|at| [0, 4, 8].map(|i| f32::from_le_bytes([t[at + i], t[at + i + 1], t[at + i + 2], t[at + i + 3]])))
        }).collect(),
        None => read_text(bytes)?,
    };
    if corners.is_empty() || corners.len() % 3 != 0 || corners.len() / 3 > MOST_TRIANGLES {
        return Err(format!("{} corners make no mesh", corners.len()));
    }
    if let Some(p) = corners.iter().flatten().find(|p| !p.is_finite() || p.abs() > REACH_MM) {
        return Err(format!("a corner is at {p} mm"));
    }
    // Corners at one place are one point, so that round faces are shaded round.
    let (mut points, mut known) = (Vec::new(), HashMap::with_capacity(corners.len() / 5));
    let indices: Vec<u32> = corners.iter().map(|&p| {
        // 0 and -0 are the same place.
        *known.entry(p.map(|v| (v + 0.).to_bits())).or_insert_with(|| { points.push(p); points.len() as u32 - 1 })
    }).collect();
    let mesh = smoothed(&points, indices.as_chunks::<3>().0);
    if mesh.indices.is_empty() { Err("its triangles have no area".into()) } else { Ok(mesh) }
}

fn read_text(bytes: &[u8]) -> Result<Vec<[f32; 3]>, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "it is cut off or not an STL file")?;
    if !text.trim_start().starts_with("solid") || text.contains('\0') {
        return Err("it is cut off or not an STL file".into());
    }
    let mut corners = Vec::new();
    // Where the open facet's corners begin.
    let mut facet = None;
    // By lines, as a solid's name may be any words.
    for line in text.lines() {
        let mut words = line.split_ascii_whitespace();
        match (words.next(), facet) {
            (Some("facet"), None) if corners.len() / 3 >= MOST_TRIANGLES => return Err(format!("more than {MOST_TRIANGLES} triangles are too many")),
            (Some("facet"), None) => facet = Some(corners.len()),
            (Some("vertex"), Some(first)) if corners.len() < first + 3 => {
                let mut next = || words.next().and_then(|word| word.parse().ok()).ok_or("a vertex has no three numbers");
                corners.push([next()?, next()?, next()?]);
            }
            (Some("endfacet"), Some(first)) if corners.len() == first + 3 => facet = None,
            (Some("facet" | "vertex" | "endfacet" | "endsolid"), Some(_)) | (Some("vertex" | "endfacet"), None) => return Err("a facet has not three corners".into()),
            _ => {}
        }
    }
    if facet.is_some() { Err("it is cut off in a facet".into()) } else { Ok(corners) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::duck_model::Role;

    /// A tetrahedron's four triangles, 10 mm a side.
    const CORNERS: [[[f32; 3]; 3]; 4] = {
        let (o, x, y, z) = ([0., 0., 0.], [10., 0., 0.], [0., 10., 0.], [0., 0., 10.]);
        [[o, y, x], [o, x, z], [o, z, y], [x, y, z]]
    };

    fn binary(triangles: &[[[f32; 3]; 3]]) -> Vec<u8> {
        let mut out = b"solid but binary".to_vec();
        out.resize(80, 0);
        out.extend((triangles.len() as u32).to_le_bytes());
        for t in triangles {
            out.extend([0; 12]);
            out.extend(t.as_flattened().iter().flat_map(|v| v.to_le_bytes()));
            out.extend([0; 2]);
        }
        out
    }

    fn text(triangles: &[[[f32; 3]; 3]]) -> String {
        let corners = |t: &[[f32; 3]; 3]| t.iter().map(|[x, y, z]| format!("vertex {x} {y} {z:e}\n")).collect::<String>();
        format!("solid part\n{}endsolid part\n", triangles.iter().map(|t| format!("facet normal 0 0 0\nouter loop\n{}endloop\nendfacet\n", corners(t))).collect::<String>())
    }

    #[test]
    fn binary_and_text_files_give_the_same_mesh_in_metres() {
        let mesh = read(&binary(&CORNERS)).unwrap();
        assert_eq!(mesh, read(text(&CORNERS).as_bytes()).unwrap());
        let (low, high) = mesh.bounds();
        assert!(mesh.indices.len() == 12 && low == [0.; 3] && high.iter().all(|v| (v - 0.01).abs() < 1e-7), "{low:?} {high:?}");
        assert!(mesh.normals.iter().all(|n| (n.iter().map(|v| v * v).sum::<f32>() - 1.).abs() < 1e-5));
    }

    #[test]
    fn a_bad_file_is_refused_with_a_reason() {
        let whole = binary(&CORNERS);
        let mut far = CORNERS;
        far[2][1][0] = 1e6;
        let mut none = CORNERS;
        none[0][0][2] = f32::NAN;
        for (bytes, why) in [
            (whole[..whole.len() - 7].to_vec(), "cut off"), (Vec::new(), "not an STL"), (b"solid x\nfacet\nvertex 1 2\nendsolid".to_vec(), "three numbers"),
            (b"solid x\nvertex 1 2 3\nendsolid".to_vec(), "not three corners"), (b"solid x\nfacet\nvertex 1 2 3".to_vec(), "cut off in a facet"),
            (binary(&far), "1000000 mm"), (binary(&none), "NaN"), (binary(&[]), "0 corners"), (binary(&[[[1.; 3]; 3]]), "no area"),
            (text(&CORNERS).replacen("vertex 0 0 0e0\n", "", 1).into_bytes(), "not three corners"),
            (text(&CORNERS).replacen("vertex 0 0 0e0\n", "vertex 0 0 0\nvertex 0 0 0\n", 1).into_bytes(), "not three corners"),
            // One corner too few in one facet and one too many in the next still make whole triangles.
            (text(&CORNERS).replacen("endloop\nendfacet\nfacet normal 0 0 0\nouter loop\nvertex 0 0 0e0\n", "vertex 0 0 0\nendloop\nendfacet\nfacet normal 0 0 0\nouter loop\n", 1).into_bytes(), "not three corners"),
        ] {
            let error = read(&bytes).unwrap_err();
            assert!(error.contains(why), "{error} does not say {why}");
        }
    }

    #[test]
    fn only_plain_files_of_a_sensible_size_are_opened() {
        let folder = std::env::temp_dir().join(format!("duck-stl-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("folder.stl")).unwrap();
        let (plain, large) = (folder.join("plain.stl"), folder.join("large.stl"));
        std::fs::write(&plain, b"solid").unwrap();
        // Sparse: it takes no room.
        std::fs::File::create(&large).unwrap().set_len(MOST_BYTES + 1).unwrap();
        let mut refused = vec![(folder.join("folder.stl"), "no plain file"), (large, "larger than 64 MB")];
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&plain, folder.join("link.stl")).unwrap();
            refused.push((folder.join("link.stl"), "no plain file"));
        }
        let (found, refused): (_, Vec<_>) = (load(&plain), refused.into_iter().map(|(path, why)| (load(&path).unwrap_err(), why)).collect());
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(found.unwrap(), b"solid");
        assert!(refused.iter().all(|(error, why)| error.contains(why)), "{refused:?}");
    }

    #[test]
    fn a_file_takes_the_place_of_the_part_with_its_name() {
        let folder = std::env::temp_dir().join(format!("duck-meshes-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for (name, bytes) in [("head.stl", binary(&CORNERS)), ("torso.STL", vec![1, 2]), ("wing.stl", binary(&CORNERS)), ("notes.txt", Vec::new())] {
            std::fs::write(folder.join(name), bytes).unwrap();
        }
        let part = |name: &str| NamedMesh { name: name.into(), role: Role::Shell, mesh: Mesh::default() };
        let mut meshes = [part("torso"), part("head")];
        let mut told = apply(&folder, &mut meshes);
        std::fs::remove_dir_all(&folder).unwrap();
        told.sort();
        assert_eq!(told.len(), 3);
        assert!(told[0] == "The mesh head.stl is used" && told[1].contains("torso.stl is not used") && told[2].contains("no part has this name"), "{told:?}");
        assert_eq!((meshes[0].mesh.indices.len(), meshes[1].mesh.indices.len()), (0, 12));
        assert!(apply(&folder, &mut meshes).is_empty());
    }
}
