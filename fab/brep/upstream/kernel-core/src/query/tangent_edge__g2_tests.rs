
    use super::*;

    #[test]
    fn g2_degrees_follow_the_module_docs() {
        // a bicubic polynomial net, a cubic pcurve: d = 5, F 2 d r = 30, P^ 6 d r + 4 r - 4 = 98
        assert_eq!(g2_degrees(3, 3, 3, false, false), (30, 98));
        // a rational net of degrees (2, 1), a line pcurve: d = 5, F 10, P^ 30
        assert_eq!(g2_degrees(2, 1, 1, true, false), (10, 30));
        // a plane bends no way
        assert_eq!(g2_degrees(1, 1, 3, false, true), (0, 0));
    }

    /// A cylinder `S = (R cos u, R sin u, v)` with the edge along v: across it (along u) its
    /// curvature against the natural (outward) normal is `-1 / R`.
    #[test]
    fn a_cylinder_bends_one_over_its_radius_across_a_ruling() {
        let (r, u) = (3.0_f64, 0.7_f64);
        let i3 = |v: [f64; 3]| v.map(Ivl::from);
        let st = Starred {
            s: [
                i3([-r * det::sin(u), r * det::cos(u), 0.0]),
                i3([0.0, 0.0, 1.0]),
                i3([-r * det::cos(u), -r * det::sin(u), 0.0]),
                i3([0.0; 3]),
                i3([0.0; 3]),
            ],
            w: Ivl::from(1.0),
        };
        let (n, wv, q) = across(&st, Ivl::from(0.0), Ivl::from(1.0));
        let kappa = dot(n, wv) / (norm(n) * q);
        assert!(kappa.lo <= -1.0 / r && -1.0 / r <= kappa.hi, "{kappa:?}");
    }

    /// The box and cylinder of the test below, and the edge along their tangent line.
    #[allow(clippy::unwrap_used, clippy::expect_used)]
    fn wall_into_cylinder() -> (Kernel, Brep, EdgeId) {
        use crate::boolean::api_brep::boolean_union;
        use crate::math::Point3;
        use crate::primitive::api_primitives::{create_box, create_cylinder};
        use crate::query::api_queries::{edge_closest_point, get_edges};
        let mut k = Kernel::default();
        let block = create_box(&mut k, Point3::new(0.0, -5.0, 0.0), 20.0, 10.0, 4.0).unwrap();
        let drum = create_cylinder(&mut k, Point3::new(0.0, 0.0, 0.0), 5.0, 4.0).unwrap();
        let b = boolean_union(&mut k, block, drum).unwrap();
        let q = Point3::new(0.0, -5.0, 2.0);
        let e = get_edges(&b)
            .unwrap()
            .into_iter()
            .filter_map(|e| {
                edge_closest_point(&k, &b, e, q)
                    .ok()
                    .map(|c| (e, c.closest.distance))
            })
            .filter(|&(_, d)| d <= 1e-6)
            .min_by(|a, c| a.1.total_cmp(&c.1))
            .expect("the tangent line's edge")
            .0;
        (k, b, e)
    }

    /// "Certify geometry" off ([`sampled_tangency`]): at the smooth-edge test's angle (0.5
    /// degrees) every edge of a cylinder, a frustum and a wall running tangentially into a
    /// cylinder gets the verdict it gets proved: the seams and the wall's tangent line
    /// [`Tangency::Tangent`], the rims [`Tangency::NotTangent`].
    #[test]
    #[allow(clippy::unwrap_used, clippy::field_reassign_with_default)]
    fn sampled_tangency_agrees_with_the_proof_on_smooth_and_sharp_edges() {
        use crate::math::Point3;
        use crate::primitive::api_primitives::{create_cone, create_cylinder};
        use crate::query::api_queries::get_edges;
        let half = 0.5_f64.to_radians();
        let mut k = Kernel::default();
        let o = Point3::new(0.0, 0.0, 0.0);
        let cylinder = create_cylinder(&mut k, o, 3.0, 7.0).unwrap();
        let frustum = create_cone(&mut k, o, 5.0, 2.0, 4.0).unwrap();
        let (_, wall, _) = wall_into_cylinder();
        let (mut tangent, mut sharp) = (0, 0);
        for mut b in [cylinder, frustum, wall] {
            for e in get_edges(&b).unwrap() {
                let mut fast = Kernel::default();
                fast.certify_geometry = false;
                // (an edge use with no pcurve is refused either way)
                let (Ok(proved), sampled) = (
                    tangent_all_along(&k, &mut b, e, half),
                    tangent_all_along(&fast, &mut b, e, half),
                ) else {
                    continue;
                };
                assert_eq!(sampled.unwrap(), proved, "{e:?}");
                match proved {
                    Some(Tangency::Tangent) => tangent += 1,
                    Some(Tangency::NotTangent) => sharp += 1,
                    _ => {}
                }
            }
        }
        assert!(
            tangent >= 3 && sharp >= 3,
            "{tangent} tangent, {sharp} sharp"
        );
    }

    /// A 20 x 10 x 4 box from (0, -5, 0) united with a cylinder of radius 5, 4 high, about the
    /// z axis: the box's side y = -5 runs tangentially into the cylinder along the vertical
    /// line at (0, -5). The cylinder face is asserted exact (the cone class, a cylinder: its net
    /// the circle's exact rational form), so the jump is the closed form `1 / r`, `r` its
    /// radius, and the nets' certified enclosure at the witness holds it (`1 / r` itself
    /// rounded once: `u / r` more).
    #[test]
    #[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    fn a_wall_jumps_one_over_the_radius_into_its_tangent_cylinder() {
        use crate::query::edge::edge_faces;
        use crate::topology::face;
        let (k, mut b, e) = wall_into_cylinder();
        let mut planes = 0;
        let mut radius = None;
        for f in edge_faces(&b, e).unwrap() {
            match face::p2::surface(&b, f).unwrap().map(Surface::kind) {
                Some(SurfaceKind::Plane(_)) => planes += 1,
                Some(SurfaceKind::Cone(c)) => {
                    assert!(c.is_cylinder(), "the cone class face is a cylinder");
                    radius = Some(c.radius(0.0));
                }
                other => panic!("an unexpected face: {}", other.is_some()),
            }
        }
        let r = radius.expect("the cylinder");
        assert_eq!(planes, 1);
        let want = 1.0 / r;
        match g2_all_along(&k, &mut b, e, 0.5_f64.to_radians(), 0.5_f64.to_radians()).unwrap() {
            Some(G2::Jumps { jump, within, .. }) => {
                let off = (jump.abs() - want).abs();
                assert!(
                    off <= within + UNIT * want,
                    "{jump} +- {within} against {want}"
                );
            }
            other => panic!("{other:?}"),
        }
        // the scale is max(1 / r, 1 / L) = 1 / 4 (the edge 4 long): the jump 1 / 5 is within
        // twice it, so continuous where 2 is asked (as the jump's bound proves)
        assert_eq!(
            g2_all_along(&k, &mut b, e, 0.5_f64.to_radians(), 2.0).unwrap(),
            Some(G2::Continuous)
        );
    }

    /// The search keeps to its budget: none spent at a budget of 0 (each point is checked
    /// against it before it is evaluated), so undecided; at the budget the whole search took,
    /// per piece no more than that, the same verdict at the same count.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn the_search_keeps_to_its_point_budget() {
        let (k, mut b, e) = wall_into_cylinder();
        let half = 0.5_f64.to_radians();
        let (full, n) = g2_within(&k, &mut b, e, half, 2.0, MAX_POINTS).unwrap();
        assert_eq!(full, Some(G2::Continuous));
        assert!(n > 0);
        let (none, zero) = g2_within(&k, &mut b, e, half, 2.0, 0).unwrap();
        assert_eq!(zero, 0);
        assert!(
            matches!(none, Some(G2::Undecided { bound, .. }) if bound.is_infinite()),
            "{none:?}"
        );
        assert_eq!(
            g2_within(&k, &mut b, e, half, 2.0, n).unwrap(),
            (Some(G2::Continuous), n)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
