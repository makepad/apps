//! A body's like features ([`solidcore::query::like_features`]) read from its record: its whole
//! round holes and bosses grouped by size, in the record's face numbers. Ops reads the record;
//! the rules are the kernel's.

use solidcore::query::like_features::{self as k, Rim, Wall};
use solidcore::Vec3;
use solidcore_record::brep::{Brep, Curve, Loop, Shell, Surface};

use crate::error::Result;

/// A whole round hole or boss of a record ([`k::RoundFeature`] in records' numbers).
#[derive(Clone, Debug, PartialEq)]
pub struct RoundFeature {
    /// Its faces (record face indices), ascending.
    pub faces: Vec<usize>,
    /// Its rims (record edge indices), ascending: the circles at its two levels, as many pieces
    /// as they are split into ([`k::RoundFeature::rims`]).
    pub rims: Vec<usize>,
    /// The axis point at its lower level along `axis`.
    pub origin: [f64; 3],
    /// The unit axis.
    pub axis: [f64; 3],
    /// The radius, mm.
    pub radius: f64,
    /// Its length along the axis, mm.
    pub length: f64,
    /// A hole rather than a boss.
    pub inward: bool,
}

/// The round features of `record`, grouped into like features by the kernel's rules at the
/// record's own tolerance ([`Brep::tolerance`]). The walls are the faces whose surface is a
/// cylinder, in face order; a face no shell uses, or whose NURBS form does not evaluate, is no
/// wall. A cylinder held only as a spline is not recognised here.
///
/// # Errors
///
/// The kernel's refusals ([`k::like_features`]): a record tolerance or number that is not
/// finite, an axis or circle normal of zero length.
pub fn like_features(record: &Brep) -> Result<Vec<Vec<RoundFeature>>> {
    let mut forward = vec![None; record.faces.len()];
    for shell in &record.shells {
        if let Shell::Faces { faces, .. } = shell {
            for f in faces {
                if let Some(slot @ None) = forward.get_mut(f.face as usize) {
                    *slot = Some(f.forward);
                }
            }
        }
    }
    let mut walls = Vec::new();
    for (i, face) in record.faces.iter().enumerate() {
        let Surface::Cylinder { frame, radius } = &face.surface else {
            continue;
        };
        let (Some(Some(forward)), Some(turns)) =
            (forward.get(i).copied(), crate::label::form_turns(face))
        else {
            continue;
        };
        let edges = face
            .loops
            .iter()
            .flat_map(|l| match l {
                Loop::Edges { edges } => edges.iter().map(|u| u.edge as usize).collect(),
                Loop::Vertex { .. } => Vec::new(),
            })
            .collect();
        // A cylinder's natural normal points away from its axis; the face is used on the side
        // `forward != turns`, so its outward normal points to the axis when they agree.
        walls.push(Wall {
            face: i,
            origin: vec(frame.origin),
            x: vec(frame.x_axis),
            y: vec(frame.y_axis),
            radius: *radius,
            inward: forward == turns,
            edges,
        });
    }
    let rims: Vec<Rim> = record
        .edges
        .iter()
        .map(|e| match &e.curve {
            Curve::Circle { frame, radius } => Rim::Circle {
                centre: vec(frame.origin),
                x: vec(frame.x_axis),
                y: vec(frame.y_axis),
                radius: *radius,
            },
            _ => Rim::Other,
        })
        .collect();
    let groups = k::like_features(&walls, &rims, record.tolerance).map_err(crate::error::status)?;
    Ok(groups
        .into_iter()
        .map(|g| {
            g.into_iter()
                .map(|f| RoundFeature {
                    faces: f.faces,
                    rims: f.rims,
                    origin: f.origin.to_array(),
                    axis: f.axis.to_array(),
                    radius: f.radius,
                    length: f.length,
                    inward: f.inward,
                })
                .collect()
        })
        .collect())
}

fn vec(p: [f64; 3]) -> Vec3 {
    Vec3::new(p[0], p[1], p[2])
}

#[cfg(test)]
#[path = "like_features_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
