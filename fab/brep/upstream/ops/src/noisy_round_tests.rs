//! #3066: a round on supports read from a record with rounding in their frames keeps its exact
//! definition. The class is decided within the body's tolerance; the round lies on a torus of
//! its own, its net certified there at bound 0, and that torus's distance from the class's
//! torus from the supports is held to the body's tolerance, so the round answers
//! `procedural_blend()`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)] // test

use std::f64::consts::PI;

use solidcore::surface::surface::SurfaceKind;
use solidcore::topology::face::p2 as face;


use crate::blend::{blend, Blend, Corners};
use crate::boolean::boolean;
use crate::{make_box, make_cylinder, session, Body, BooleanOp, CheckLevel};
use solidcore::math::det;

fn fixes() {
    session::set_thread_fixes(solidcore::kernel::UpstreamFixes::NAMES.iter().copied()).unwrap();
}

/// The faces of `b` that are no plane, as (with a definition, without one).
fn definitions(b: &Body) -> (usize, usize) {
    let brep = b.lock();
    let (mut with, mut without) = (0, 0);
    for &f in brep.face_list() {
        let s = face::surface(&brep, f).unwrap().unwrap();
        if matches!(s.kind(), SurfaceKind::Plane(_)) {
            continue;
        }
        if s.procedural_blend().is_some() {
            with += 1;
        } else {
            without += 1;
        }
    }
    (with, without)
}

/// The edge of `b` through `p`.
fn edge_through(b: &Body, p: [f64; 3]) -> usize {
    let k = solidcore::Kernel::default();
    let brep = b.lock();
    let q = solidcore::Vec3::new(p[0], p[1], p[2]);
    brep.edge_list()
        .iter()
        .position(|&e| {
            solidcore::query::api_queries::edge_closest_point(&k, &brep, e, q)
                .unwrap()
                .closest
                .distance
                < 1e-6
        })
        .unwrap()
}

/// A boss R 8 standing 10 out of a 40 x 40 x 10 block, its axis turned 1e-10 off square to the
/// block's top, its root rounded 2: a circle-class round on supports only that close to the
/// class (the error the 1e-10 turn makes over the part is far inside the body's tolerance, and
/// far outside the rounding the net is certified to). The round is concave: the corner between
/// the wall and the top, less the quarter disc, turned about the axis. By Pappus, it adds
/// 2 pi (R + x) r^2 (1 - pi / 4), x = r (10 - 3 pi) / (12 - 3 pi) the corner's centroid from the
/// wall.
#[test]
fn a_round_on_a_boss_tilted_off_the_class_keeps_its_definition() {
    fixes();
    let block = make_box([0.0; 3], [40.0, 40.0, 10.0]).unwrap();
    // the boss from z = 5 to 20, its axis turned 1e-10 about x off square to the block's top
    let boss = make_cylinder([0.0; 3], 8.0, 15.0).unwrap();
    let (c, s) = (det::cos(1e-10_f64), det::sin(1e-10_f64));
    boss.transform(&[
        [1.0, 0.0, 0.0, 0.0],
        [0.0, c, s, 0.0],
        [0.0, -s, c, 0.0],
        [20.0, 20.0, 5.0, 1.0],
    ])
    .unwrap();
    let b = boolean(block, boss, BooleanOp::Union).unwrap().unwrap();
    let e = edge_through(&b, [28.0, 20.0, 10.0]);
    let (r, big_r) = (2.0, 8.0);
    blend(&b, Blend::Round, &[e], &[r], &[], Corners::Filled).unwrap();
    let report = b.check(CheckLevel::All).unwrap();
    assert!(report.is_valid(), "{}", report.text);
    // the boss's wall and the round: the round keeps its definition
    assert_eq!(definitions(&b), (1, 1));
    let x = r * (10.0 - 3.0 * PI) / (12.0 - 3.0 * PI);
    let want =
        16000.0 + PI * big_r * big_r * 10.0 + 2.0 * PI * (big_r + x) * r * r * (1.0 - PI / 4.0);
    let got = b.volume(1e-10).unwrap();
    assert!((got - want).abs() <= 1e-9 * want, "{got} {want}");
}




// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): S1, O1.
