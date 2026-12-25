//! What the facets of a mesh say about the surface that takes their place: which side of its rim
//! a face on a sphere is ([`rim_axis`]), and how much volume lies between a facet and a curved
//! surface through its corners ([`facet_gap`], [`facet_gap_on`]).

use cad_values::Vec3;

use crate::analytic::Analytic;
use crate::det;
use crate::vec_geom::Vec3Geom;

/// How many facets [`rim_axis`] tries a pole on, spread over the face.
const MAX_POLES: usize = 64;

/// A sphere's axis through its rim, for a face bounded by one loop.
///
/// One loop bounds two faces of a sphere, and a reader may have only the loop to tell them apart.
/// About an axis with one pole on the face and the other off it the loop runs once round, and the
/// way it runs says which pole the face has. About one with both poles on the face the loop
/// encloses a patch, which is as well the face the other way round.
///
/// `facets` are the face's facets, on the sphere of `radius` about `centre` within `tol`, and
/// `rim` the points along each edge of its loop. The axis returned points away from the face, out
/// through its rim; those in `prefer` are tried first (the axis of a circular rim). `None` where
/// the axis z already tells: it goes through the rim, or the facets are at most half the sphere
/// and do not hold both its poles, so the face is the smaller side, a patch. `None` too where no
/// axis tried keeps clear of the rim.
#[must_use]
pub fn rim_axis(
    centre: [f64; 3],
    radius: f64,
    facets: &[[[f64; 3]; 3]],
    rim: &[&[[f64; 3]]],
    prefer: &[[f64; 3]],
    tol: f64,
) -> Option<[f64; 3]> {
    let centre = Vec3::from(centre);
    let facets: Vec<[Vec3; 3]> = facets
        .iter()
        .map(|t| t.map(|p| Vec3::from(p) - centre))
        .collect();
    let rim: Vec<[Vec3; 2]> = rim
        .iter()
        .flat_map(|points| points.windows(2))
        .filter_map(|w| match w {
            [a, b] => Some([Vec3::from(*a) - centre, Vec3::from(*b) - centre]),
            _ => None,
        })
        .collect();
    // The facet the ray from the centre along `d` meets, if any: `d` is inside its three sides.
    let on = |d: Vec3| {
        facets.iter().any(|&[a, b, c]| {
            let turn = a.dot(b.cross(c));
            turn != 0.0
                && [(a, b), (b, c), (c, a)]
                    .iter()
                    .all(|(p, q)| d.dot(p.cross(*q)) * turn >= 0.0)
        })
    };
    // How far both ends of the axis `d` are from the rim's chords.
    let clear = |d: Vec3| {
        rim.iter()
            .flat_map(|&[a, b]| [d, -d].map(|p| (p * radius).dist_to_segment(a, b)))
            .fold(f64::INFINITY, f64::min)
    };
    // The rim strays from the chords the facets have for it by less than a quarter of one.
    let longest = facets
        .iter()
        .flat_map(|&[a, b, c]| [a.dist(b), b.dist(c), c.dist(a)])
        .fold(0.0, f64::max);
    let apart = tol + 0.25 * longest;

    let (up, down) = (on(Vec3::Z), on(-Vec3::Z));
    let (half, room) = (solid_angle(&facets), clear(Vec3::Z));
    // A rim moved by the tolerance turns half a sphere into no more than this.
    let half = half <= std::f64::consts::TAU * (1.0 + 2.0 * tol / radius);
    let told = if up && down {
        half && room <= tol
    } else {
        half || room > apart
    };
    if told {
        return None;
    }

    // `d` turned to point away from the face, where one of its poles is on the face.
    let away = |d: Vec3| match (on(d), on(-d)) {
        (true, false) => Some(-d),
        (false, true) => Some(d),
        _ => None,
    };
    let mean = rim.iter().fold(Vec3::ZERO, |s, [a, _]| s + *a);
    let named = prefer.iter().map(|&d| Vec3::from(d)).chain([mean]);
    let mut best: Option<(f64, Vec3)> = None;
    for d in named.filter_map(Vec3Geom::normalized) {
        let Some(d) = away(d) else { continue };
        let room = clear(d);
        if room > apart {
            return Some(d.into());
        }
        if best.is_none_or(|(most, _)| room > most) {
            best = Some((room, d));
        }
    }
    let step = facets.len().div_ceil(MAX_POLES).max(1);
    for &[a, b, c] in facets.iter().step_by(step) {
        let Some(d) = (a + b + c).normalized().and_then(away) else {
            continue;
        };
        let room = clear(d);
        if best.is_none_or(|(most, _)| room > most) {
            best = Some((room, d));
        }
    }
    best.filter(|(room, _)| *room > tol).map(|(_, d)| d.into())
}

/// The solid angle `facets` cover seen from the origin, all of them facing one way (Van Oosterom
/// and Strackee's formula for each).
fn solid_angle(facets: &[[Vec3; 3]]) -> f64 {
    facets
        .iter()
        .filter_map(|&[a, b, c]| Some([a.normalized()?, b.normalized()?, c.normalized()?]))
        .map(|[a, b, c]| 2.0 * det::atan2(a.dot(b.cross(c)), 1.0 + a.dot(b) + b.dot(c) + c.dot(a)))
        .sum::<f64>()
        .abs()
}

/// The most volume between the facet `corners` and a curved surface whose unit normals at (the
/// points nearest) them are `normals` and which passes them within `off`.
///
/// Over a side `l` long the surface leaves its ends at the slopes `s` and `t` its normals there
/// give it, and stands at most `4/27 * l * (|s| + |t|)` off the side between them: the cubic with
/// those end slopes, which is no less than a circular arc's `l / 2 * tan(angle / 4)`. A side along
/// a cylinder or a cone has no slope and adds nothing, however long. The middle of the facet is
/// off by at most two such steps, to a side and on to the opposite corner. The surface over the
/// facet is wider than it, by at most `1 / cos²` of the angle between their normals (a sphere's;
/// less on a cylinder or cone), which is taken as 45° at most.
#[must_use]
pub fn facet_gap(corners: [[f64; 3]; 3], normals: [[f64; 3]; 3], off: f64) -> f64 {
    let ([a, b, c], [m, n, o]) = (corners.map(Vec3::from), normals.map(Vec3::from));
    let across = (b - a).cross(c - a);
    let twice = across.len();
    // (not `normalized`, which takes a small facet's area for no length)
    if twice.is_nan() || twice <= f64::MIN_POSITIVE {
        return 0.0;
    }
    let (area, flat) = (0.5 * twice, across * (1.0 / twice));
    // How far the surface with the normal `n` at a side's end rises along the whole side.
    let rise = |side: Vec3, n: Vec3| side.dot(n).abs() / flat.dot(n).abs().max(0.1);
    let arc = [(b - a, m, n), (c - b, n, o), (a - c, o, m)]
        .iter()
        .map(|&(side, from, to)| 4.0 / 27.0 * (rise(side, from) + rise(side, to)))
        .fold(0.0, f64::max);
    let tilt = [m, n, o]
        .iter()
        .map(|n| flat.dot(*n) * flat.dot(*n))
        .fold(1.0, f64::min);
    area * (off + 2.0 * arc) / tilt.max(0.5)
}

/// [`facet_gap`] of the facet `corners` whose place a face on `surface` takes (`None`: on the facet's
/// own plane), with the solid's corners at `moved`. The surface is taken to pass the facet within
/// `tol` and the furthest any corner was moved or is off the surface.
#[must_use]
pub fn facet_gap_on(
    corners: [[f64; 3]; 3],
    moved: [[f64; 3]; 3],
    surface: Option<&Analytic>,
    tol: f64,
) -> f64 {
    let [a, b, c] = corners.map(Vec3::from);
    let [d, e, f] = moved.map(Vec3::from);
    let shifts = [d - a, e - b, f - c].map(|by| by.dot(by).sqrt());
    let (normals, off) = match surface {
        // a cone's apex has no normal of its own: there it is the one a little way into the facet
        Some(s @ Analytic::Cone { .. }) => {
            let middle = (a + b + c) * (1.0 / 3.0);
            (
                corners.map(|p| {
                    let p = Vec3::from(p);
                    s.unit_normal((p + (middle - p) * 1e-3).into())
                }),
                corners.map(|p| s.signed_distance(p).abs()),
            )
        }
        Some(s) => (
            corners.map(|p| s.unit_normal(p)),
            corners.map(|p| s.signed_distance(p).abs()),
        ),
        None => {
            let across = (b - a).cross(c - a);
            let long = across.dot(across).sqrt();
            let flat = if long > 1e-14 {
                <[f64; 3]>::from(across).map(|v| v / long)
            } else {
                [0.0, 0.0, 1.0]
            };
            ([flat; 3], [0.0; 3])
        }
    };
    facet_gap(
        corners,
        normals,
        tol + shifts.into_iter().chain(off).fold(0.0, f64::max),
    )
}

#[cfg(test)]
#[path = "facet_side_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
