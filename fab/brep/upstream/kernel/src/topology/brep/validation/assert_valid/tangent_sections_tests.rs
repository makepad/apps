
    use super::*;

    const L: f64 = 1e-5;

    /// The #18639 sections at the edge point `(1, 0)`: the plane `x = 1 - d` leaving
    /// towards `+y` (`Line`) and the cylinder of radius 1 about the origin leaving
    /// towards `+y` (`Circle`), in the frame `e1 = x`, `e2 = y`.
    fn issue(d: f64) -> [Section; 2] {
        [
            Section::Line {
                n: Vec2::new(1.0, 0.0),
                c: -d,
                foot: Vec2::new(-d, 0.0),
                dir: Vec2::new(0.0, 1.0),
            },
            Section::Circle {
                centre: Vec2::new(-1.0, 0.0),
                r: 1.0,
                foot_angle: 0.0,
                sense: 1.0,
            },
        ]
    }

    fn step(d: f64) -> Option<f64> {
        let pairs = [Pair {
            a: 0,
            b: 1,
            tangent: true,
        }];
        choose_step(&issue(d), &pairs, 20.0 * L, 0.4, L, 1.4)
    }

    /// Within the contact tolerance the step is the closed-form one where both gaps
    /// first pass the tolerance plus twice the rounding allowance: the plane's points
    /// reach `|X| - 1 = v` at `s = sqrt((1 + v)^2 - (1 - d)^2)` and the cylinder's points
    /// reach `cos(theta) - (1 - d) = -v` at the chord `sqrt(2 (d + v))`.
    #[test]
    fn a_plane_within_the_contact_tolerance_of_a_cylinder_is_read_past_its_band() {
        let v = L + 2.0 * gamma(32) * 1.4;
        // `L` itself is a touch by the contact rule (#21104).
        for d in [0.0, 1e-6, 5e-6, 9e-6, L] {
            let want = ((1.0 + v) * (1.0 + v) - (1.0 - d) * (1.0 - d))
                .sqrt()
                .max((2.0 * (d + v)).sqrt());
            let got = step(d).unwrap();
            assert!(
                (got - want).abs() <= 1e-9 * want,
                "d {d:e}: {got} against {want}"
            );
        }
    }

    /// Past the contact tolerance the faces lie apart on one side at the first step and
    /// on the other side farther out: they cross, so the reading stays at the first step,
    /// where the plane reads inside the cylinder. `L + 1e-12` is past the tolerance by
    /// more than the contact rule's rounding allowance (`gamma(32) 1.4`, about 5e-15).
    #[test]
    fn a_plane_dipping_past_the_contact_tolerance_keeps_the_first_step() {
        for d in [L + 1e-12, 1.1e-5, 2e-5, 3.5e-5, 4e-5] {
            assert_eq!(step(d), None, "d {d:e}");
        }
    }

    /// Faces that never part within the reach keep the first step: one plane twice, and
    /// a reach too short for the band.
    #[test]
    fn faces_that_never_part_keep_the_first_step() {
        let [plane, cylinder] = issue(0.0);
        let pairs = [Pair {
            a: 0,
            b: 1,
            tangent: true,
        }];
        assert_eq!(
            choose_step(&[plane, plane], &pairs, 20.0 * L, 0.4, L, 1.4),
            None
        );
        assert_eq!(
            choose_step(&[plane, cylinder], &pairs, 20.0 * L, 1e-3, L, 1.4),
            None
        );
    }

    /// The plane `x = -dp` leaving towards `+y` and the cylinder of radius `r` whose wall
    /// lies `h` out from the edge point, `(h, 0)`, leaving towards `+y`: the faces overlap
    /// by `dp + h` at the edge, the plane `dp` and the cylinder `h` from the edge point.
    fn split(r: f64, dp: f64, h: f64) -> [Section; 2] {
        [
            Section::Line {
                n: Vec2::new(1.0, 0.0),
                c: -dp,
                foot: Vec2::new(-dp, 0.0),
                dir: Vec2::new(0.0, 1.0),
            },
            Section::Circle {
                centre: Vec2::new(h - r, 0.0),
                r,
                foot_angle: 0.0,
                sense: 1.0,
            },
        ]
    }

    fn split_step(r: f64, dp: f64, h: f64) -> Option<f64> {
        let pairs = [Pair {
            a: 0,
            b: 1,
            tangent: true,
        }];
        choose_step(&split(r, dp, h), &pairs, 20.0 * L, 0.4 * r, L, 1.4)
    }

    /// Small cylinders, and overlaps split between the plane and the cylinder, within the
    /// contact tolerance are still read past their band, at the closed-form step: with
    /// `o = dp + h`, the plane's points reach the cylinder's gap `v` at
    /// `s = sqrt((r + v)^2 - (r - o)^2)` and the cylinder's points (`1 - cos(theta) =
    /// (o + v) / r`) reach the plane's gap `-v` at the chord `sqrt(2 r (o + v))`.
    #[test]
    fn small_cylinders_and_split_overlaps_within_the_contact_tolerance_are_read_past_their_band() {
        let v = L + 2.0 * gamma(32) * 1.4;
        for r in [1.0, 0.01, 0.002] {
            for o in [0.0, 1e-6, 5e-6, 9e-6] {
                for (dp, h) in [(o, 0.0), (0.5 * o, 0.5 * o), (0.0, o)] {
                    let want = ((r + v) * (r + v) - (r - o) * (r - o))
                        .sqrt()
                        .max((2.0 * r * (o + v)).sqrt());
                    let got = split_step(r, dp, h).unwrap();
                    assert!(
                        (got - want).abs() <= 1e-9 * want,
                        "r {r}, plane {dp:e}, cylinder {h:e}: {got} against {want}"
                    );
                }
            }
        }
    }

    /// Real defects at small radii and split between the faces: the faces overlap past
    /// the contact tolerance at the edge (each face may still lie within the tolerance of
    /// the edge point) and lie more than the tolerance apart the other way round within
    /// the reach. They cross, so no step is certified and the reading stays at the first
    /// step, whatever the radius. At `r = 0.002` such a dip comes back within the
    /// tolerance before the first step, `20 L` out (the dip less `s0^2 / 2r` is under `L`
    /// for dips up to `L + 1e-5`), so only the stretch from the edge shows the crossing.
    #[test]
    fn small_cylinders_and_split_overlaps_past_the_contact_tolerance_keep_the_first_step() {
        for r in [1.0, 0.01, 0.002] {
            for o in [1.001e-5, 1.1e-5, 1.5e-5, 1.9e-5, 2e-5, 3.5e-5] {
                for (dp, h) in [(o, 0.0), (0.5 * o, 0.5 * o), (0.0, o)] {
                    let case = format!("r {r}, plane {dp:e}, cylinder {h:e}");
                    let [plane, cylinder] = split(r, dp, h);
                    // The premises: past the tolerance one way at the edge, the other way
                    // within the reach.
                    assert!(cylinder.gap(plane.point(0.0)) < -L, "{case}");
                    assert!(cylinder.gap(plane.point(0.4 * r)) > L, "{case}");
                    assert_eq!(split_step(r, dp, h), None, "{case}");
                }
            }
        }
    }

    /// The #18639 plane and cylinder (`d = 5e-6`, within the contact tolerance) with a
    /// third face, a plane leaving the edge `1.15` degrees counterclockwise of them whose
    /// foot lies `f` out from the edge point along its normal; the sectors are plane to
    /// cylinder (tangent), cylinder to third plane and third plane to plane.
    fn with_neighbour(f: f64) -> ([Section; 3], [Pair; 3]) {
        let [plane, cylinder] = issue(5e-6);
        let a = 1.15_f64.to_radians();
        let n = Vec2::new(det::cos(a), det::sin(a));
        let third = Section::Line {
            n,
            c: f,
            foot: n * f,
            dir: Vec2::new(-det::sin(a), det::cos(a)),
        };
        let pairs = [
            Pair {
                a: 0,
                b: 1,
                tangent: true,
            },
            Pair {
                a: 1,
                b: 2,
                tangent: false,
            },
            Pair {
                a: 2,
                b: 0,
                tangent: false,
            },
        ];
        ([plane, cylinder, third], pairs)
    }

    /// A face that is not tangent to its neighbour but crosses it past the contact
    /// tolerance on both sides between the edge and the step (its foot `1.9e-5` out, the
    /// plane's points `2.4e-5` behind it at the edge and more than the tolerance in front
    /// of it at the step) reads one way round at the first step and the other way round
    /// at the step, while its drift bound holds at the step. The order would depend on
    /// the step, so the reading stays at the first step. The same face through the edge
    /// point (the gap at the edge `5e-6 cos(1.15 deg)`, within the tolerance) does not
    /// cross, and the step is the one of the tangent pair alone.
    #[test]
    fn a_face_crossing_a_non_tangent_neighbour_keeps_the_first_step() {
        let s0 = 20.0 * L;
        let ([plane, cylinder, third], pairs) = with_neighbour(1.9e-5);
        let sigma = step(5e-6).unwrap();
        // The premises: the third plane lies past the tolerance behind the plane at the
        // edge and in front of it at the step, and the order read flips in between.
        assert!(third.gap(plane.point(0.0)) < -L);
        assert!(third.gap(plane.point(sigma)) > L);
        assert!(cross(plane.point(s0), third.point(s0)) < 0.0);
        assert!(cross(plane.point(sigma), third.point(sigma)) > 0.0);
        assert_eq!(
            choose_step(&[plane, cylinder, third], &pairs, s0, 0.4, L, 1.4),
            None
        );

        let (sections, pairs) = with_neighbour(0.0);
        assert_eq!(choose_step(&sections, &pairs, s0, 0.4, L, 1.4), Some(sigma));
    }

    /// The tangent pair's order at the chosen step is the side the gaps give: the plane
    /// lies outside the cylinder, so the cylinder's direction is counterclockwise of the
    /// plane's, towards the inside (a positive turn from the plane to the cylinder about
    /// `e1 x e2`).
    #[test]
    fn the_order_read_is_the_side_past_the_band() {
        let [plane, cylinder] = issue(5e-6);
        let sigma = step(5e-6).unwrap();
        assert!(cylinder.gap(plane.point(sigma)) > L);
        assert!(plane.gap(cylinder.point(sigma)) < -L);
        assert!(cross(plane.point(sigma), cylinder.point(sigma)) > 0.0);
    }

    /// The sectors `radial_order` walks round `e` at `t`, with its tie test.
    fn walk(k: &Kernel, b: &mut Brep, e: EdgeId, t: f64) -> Vec<(EdgeuseId, EdgeuseId, bool)> {
        let tie_dot = det::cos(crate::geom::tol::ANG_TOL_DEG * PI / 180.0);
        let options = BinormalOptions::default();
        let target = eu1::primary_edgeuse(b, e).unwrap().unwrap();
        let uses = b.edge(e).unwrap().edgeuses.len();
        let mut out = Vec::new();
        let mut eu = target;
        while let Some(rad) = eu1::radial(b, eu).unwrap() {
            let b0 = evaluate_binormal(k, b, eu, t, true, &options).unwrap();
            let b1 = evaluate_binormal(k, b, rad, t, true, &options).unwrap();
            let (u0, u1) = (
                b0.binormal.unitize().unwrap(),
                b1.binormal.unitize().unwrap(),
            );
            out.push((eu, rad, u0.dot(u1) > tie_dot));
            match eu1::mate(b, rad).unwrap() {
                Some(next) if next != target && out.len() < uses => eu = next,
                _ => break,
            }
        }
        out
    }

    /// #20695 follow-up: the step reads the boxes of the faces' other edges, which the
    /// edge check never read before it. A box that cannot be computed (a neighbouring
    /// edge's B-spline curve without NURB data, whose bounding box fails) is
    /// inconclusive: the directions are `None`, so test 9 keeps WR-540's reading at 20
    /// edge tolerances, instead of the edge check failing with the box's error. The body
    /// is the #18639 union (a box face 5e-6 inside a cylinder of radius 1), whose step
    /// is certified while the neighbour is intact.
    #[test]
    fn a_neighbouring_edge_whose_box_fails_keeps_the_first_step() {
        use crate::boolean::api_brep::boolean_union;
        use crate::curve::curve::Curve;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::primitive::api_primitives::{create_box, create_cylinder};

        let mut k = Kernel::default();
        let cylinder = create_cylinder(&mut k, Point3::new(0.0, 0.0, 0.0), 1.0, 1.0).unwrap();
        let block = create_box(&mut k, Point3::new(1.0 - 5e-6, -0.5, 0.0), 1.0, 1.0, 1.0).unwrap();
        let mut u = boolean_union(&mut k, cylinder, block).unwrap();
        let line = u
            .edges()
            .ids()
            .find(|&e| u.edge(e).unwrap().edgeuses.len() == 8)
            .unwrap();
        let t = u.edge(line).unwrap().interval.evaluate(0.456);
        let tol = tedge::tolerance(&u, line).unwrap();
        let sectors = walk(&k, &mut u, line, t);
        assert!(sectors.iter().any(|s| s.2), "{sectors:?}");
        let intact = tangent_directions(&k, &mut u, line, t, tol, &sectors).unwrap();
        assert_eq!(intact.map(|d| d.len()), Some(8));

        let face = eu1::face(&u, sectors[0].0).unwrap().unwrap();
        let other = tface::p4::edges(&u, face, None, false, None)
            .unwrap()
            .into_iter()
            .find(|&x| x != line)
            .unwrap();
        u.edge_mut(other).unwrap().curve = Some(Curve::from(BSplineCurve::default()));
        let rec = u.edge(other).unwrap();
        let curve = rec.curve.as_ref().unwrap();
        assert!(curve.certified_bounding_box(&k, &rec.interval).is_err());
        assert!(tangent_directions(&k, &mut u, line, t, tol, &sectors)
            .unwrap()
            .is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
