
    use super::*;
    use crate::curve::curve::Curve;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::geom::extent2d::Extent2d;
    use crate::geom::tol::USE_DEFAULT;
    use crate::math::{Vec2, Vec3};
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
    use crate::nurbs::math::CPoint;
    use crate::primitive::api_curves::{create_arc, create_line_segment};
    use crate::surface::cone::Cone;
    use crate::surface::plane::Plane;
    use crate::surface::surface::Surface;
    use crate::topology::brep::p3::new_brep;
    use crate::topology::brep::p4::stitch_faces;
    use crate::topology::brep::side_extend::on_edge;
    use crate::topology::brep::trim_extend::{build_into, Grown, NewCurve};
    use crate::topology::brep::validation::{check_brep_with_keys, CheckLevel};
    use crate::topology::loopuse::notify_ref;

    const TOL: f64 = 1e-6;
    const PI: f64 = std::f64::consts::PI;
    const ALL: [Continuity; 3] = [
        Continuity::Natural,
        Continuity::Tangent,
        Continuity::Curvature,
    ];

    fn p(x: f64, y: f64, z: f64) -> Point3 {
        Point3::new(x, y, z)
    }

    fn line(a: Point3, b: Point3) -> Curve {
        Curve::from(create_line_segment(a, b).unwrap())
    }

    /// The plane face through `points` (in order round it, counter-clockwise seen from
    /// `x` × `y`) on the plane through the origin with axes `x`, `y`, built into `nb`.
    fn plane_face(k: &mut Kernel, nb: &mut Brep, x: Vec3, y: Vec3, points: &[Point3]) {
        let domain = Extent2d::from_bounds(-100.0, -100.0, 100.0, 100.0);
        let surface = Surface::from(Plane::new(
            p(0.0, 0.0, 0.0),
            x,
            y,
            Vec2::new(1.0, 1.0),
            &domain,
        ));
        let domain = surface.natural_uv_domain_with_nurb(k).unwrap();
        let n = points.len();
        let curves = (0..n)
            .map(|i| NewCurve {
                from: None,
                curve: line(points[i], points[(i + 1) % n]),
                orientation: OrientType::Same,
            })
            .collect();
        let g = Grown {
            surface,
            domain,
            counts: vec![n],
            curves,
            tol: TOL,
        };
        build_into(k, nb, g).unwrap();
    }

    fn sheet(k: &mut Kernel) -> Brep {
        let mut nb = new_brep(k, USE_DEFAULT, USE_DEFAULT).unwrap();
        nb.set_tolerance(TOL);
        nb
    }

    /// The faces built into one body and stitched, checked valid.
    fn stitched(k: &mut Kernel, mut nb: Brep) -> Brep {
        stitch_faces(k, &mut nb, TOL, None, false).unwrap();
        nb.refresh_cached_topology();
        assert!(
            check_brep_with_keys(k, &mut nb, CheckLevel::Level2, &notify_ref)
                .unwrap()
                .is_valid()
        );
        nb
    }

    /// The issue's corner (#31079) with both walls flat, trimmed by the plane
    /// z = 8 - 0.2 x - 0.3 y: the floor z = 0 (the 20 square less the corner past the plane's
    /// trace 0.2 x + 0.3 y = 8, from (20, 40/3) to (10, 20)), wall A on x = 0 (its top from
    /// (0, 0, 8) down to (0, 20, 2)) and wall B on y = 0 (its top from (0, 0, 8) down to
    /// (20, 0, 4)), sharing the edge from the origin to (0, 0, 8). Each loop runs its shared
    /// edges against its neighbour's.
    fn flat_corner(k: &mut Kernel) -> Brep {
        let mut nb = sheet(k);
        flat_corner_faces(k, &mut nb);
        stitched(k, nb)
    }

    /// [`flat_corner`]'s three faces, built into `nb`.
    fn flat_corner_faces(k: &mut Kernel, nb: &mut Brep) {
        let third = 40.0 / 3.0;
        plane_face(
            k,
            nb,
            Vec3::X,
            Vec3::Y,
            &[
                p(0.0, 0.0, 0.0),
                p(20.0, 0.0, 0.0),
                p(20.0, third, 0.0),
                p(10.0, 20.0, 0.0),
                p(0.0, 20.0, 0.0),
            ],
        );
        wall_faces(k, nb);
    }

    /// [`flat_corner`]'s walls alone, built into `nb`: their bottoms free.
    fn wall_faces(k: &mut Kernel, nb: &mut Brep) {
        plane_face(
            k,
            nb,
            Vec3::Y,
            Vec3::Z,
            &[
                p(0.0, 0.0, 0.0),
                p(0.0, 20.0, 0.0),
                p(0.0, 20.0, 2.0),
                p(0.0, 0.0, 8.0),
            ],
        );
        plane_face(
            k,
            nb,
            Vec3::Z,
            Vec3::X,
            &[
                p(0.0, 0.0, 0.0),
                p(0.0, 0.0, 8.0),
                p(20.0, 0.0, 4.0),
                p(20.0, 0.0, 0.0),
            ],
        );
    }

    /// The edge of `b` through `at`.
    fn edge_at(k: &Kernel, b: &Brep, at: Point3) -> EdgeId {
        *b.edge_list()
            .iter()
            .find(|&&e| on_edge(k, b, e, at, 1e-6))
            .expect("an edge through the point")
    }

    /// The face (of one) the edge through `at` bounds, and the edge.
    fn face_at(k: &Kernel, b: &Brep, at: Point3) -> (FaceId, EdgeId) {
        let e = edge_at(k, b, at);
        (faces_of(b, e).unwrap()[0], e)
    }

    fn area(k: &Kernel, out: &mut TrimExtension) -> f64 {
        crate::mass::integrator::properties::face_area(k, &mut out.brep, out.face, 1e-10).unwrap()
    }

    fn has_vertex(b: &Brep, at: Point3) -> bool {
        b.vertex_list()
            .iter()
            .any(|&v| (b.vertex(v).unwrap().point - at).length() < 1e-6)
    }

    /// Both trimmed wall tops of the flat corner. Alone, wall A (its top falling 0.3 a unit of y)
    /// would carry the shared edge up to z = 8 + 5 sqrt 1.09 and wall B (falling 0.2) to
    /// 8 + 5 sqrt 1.04; the corner is the higher, so A moves 5 and B moves on, parallel, to rise
    /// 5 sqrt 1.09 too: 5 sqrt(1.09 / 1.04) across it, exactly (a straight edge of a plane). Each
    /// grown by its distance alone, the two meet at (0, 0, 8 + 5 sqrt 1.09), and each wall grows by
    /// its width times that rise: A from 160 - 60 = 100 to 100 + 100 sqrt 1.09, B from 160 - 40 =
    /// 120 to 120 + 100 sqrt 1.09. Every continuity the same (planes). Not trimmed (the flags),
    /// the corner is left: both 5, as the box route grows untrimmed faces.
    #[test]
    fn an_all_flat_trimmed_corner_meets_at_one_point() {
        let rise = 5.0 * 1.09f64.sqrt();
        for how in ALL {
            let mut k = Kernel::default();
            let b = flat_corner(&mut k);
            let a = face_at(&k, &b, p(0.0, 10.0, 5.0));
            let bb = face_at(&k, &b, p(10.0, 0.0, 6.0));
            let d = corner_distances(&mut k, &b, &[a, bb], &[true, true], 5.0, how)
                .unwrap_or_else(|e| panic!("{how:?}: {e:?}"));
            assert!((d[0] - 5.0).abs() < 1e-12, "{how:?}: {d:?}");
            assert!(
                (d[1] - 5.0 * (1.09f64 / 1.04).sqrt()).abs() < 1e-12,
                "{how:?}: {d:?}"
            );
            let corner = p(0.0, 0.0, 8.0 + rise);
            for ((f, e), d, far, want) in [
                (a, d[0], p(0.0, 20.0, 2.0 + rise), 100.0),
                (bb, d[1], p(20.0, 0.0, 4.0 + rise), 120.0),
            ] {
                let mut out = extend_trim(&mut k, &b, f, e, d).unwrap();
                assert!(has_vertex(&out.brep, corner), "{how:?}: {d}");
                assert!(has_vertex(&out.brep, far), "{how:?}: {d}");
                let got = area(&k, &mut out);
                let want = want + 100.0 * 1.09f64.sqrt();
                assert!((got - want).abs() < 1e-9 * want, "{how:?}: {got} vs {want}");
            }
            let left = corner_distances(&mut k, &b, &[a, bb], &[false, false], 5.0, how).unwrap();
            assert_eq!(left, vec![5.0, 5.0], "{how:?}");
        }
    }

    /// What the corner cannot solve, refused with the reason: both tops with wall B's far end
    /// from (20, 0, 0) to (20, 0, 4), B being the face that must move on to meet A's corner (it
    /// grows once past both its edges, so its far end would move on too); the shared edge
    /// itself; a distance not finite or not positive; no picks. Moved 5e-6, the walls' corners
    /// are 5e-6 (sqrt 1.09 - sqrt 1.04) = 1.2e-7 apart, within half the tolerance: left as they
    /// are.
    #[test]
    fn a_corner_refuses_what_it_cannot_solve() {
        let mut k = Kernel::default();
        let b = flat_corner(&mut k);
        let a = face_at(&k, &b, p(0.0, 10.0, 5.0));
        let bb = face_at(&k, &b, p(10.0, 0.0, 6.0));
        let natural = Continuity::Natural;
        let far = face_at(&k, &b, p(20.0, 0.0, 2.0));
        for picks in [[a, bb, far], [far, a, bb]] {
            let e = corner_distances(&mut k, &b, &picks, &[true; 3], 5.0, natural).unwrap_err();
            assert!(
                format!("{e:?}").contains("another picked edge would have to move on"),
                "{e:?}"
            );
        }
        let shared = edge_at(&k, &b, p(0.0, 0.0, 4.0));
        let e = corner_distances(&mut k, &b, &[(a.0, shared)], &[true], 5.0, natural).unwrap_err();
        assert!(format!("{e:?}").contains("not its face's alone"), "{e:?}");
        for d in [f64::NAN, f64::INFINITY, 0.0, -1.0] {
            assert!(
                corner_distances(&mut k, &b, &[a, bb], &[true; 2], d, natural).is_err(),
                "{d}"
            );
        }
        assert!(corner_distances(&mut k, &b, &[], &[], 5.0, natural).is_err());
        assert!(corner_distances(&mut k, &b, &[a, bb], &[true], 5.0, natural).is_err());
        assert_eq!(
            corner_distances(&mut k, &b, &[a, bb], &[true; 2], 5e-6, natural).unwrap(),
            vec![5e-6, 5e-6]
        );
    }

    /// An untrimmed pick's sides are no corners: wall A's top flagged untrimmed beside wall B's
    /// (not picked), with the floor's slanted edge from (20, 40/3) to (10, 20) flagged trimmed
    /// (both its sides free), is no corner to solve, refused or not: both keep the distance.
    #[test]
    fn an_untrimmed_pick_beside_an_unpicked_face_is_no_corner() {
        let mut k = Kernel::default();
        let b = flat_corner(&mut k);
        let a = face_at(&k, &b, p(0.0, 10.0, 5.0));
        let slant = face_at(&k, &b, p(15.0, 50.0 / 3.0, 0.0));
        let d = corner_distances(
            &mut k,
            &b,
            &[a, slant],
            &[false, true],
            5.0,
            Continuity::Natural,
        )
        .unwrap();
        assert_eq!(d, vec![5.0, 5.0]);
    }

    /// What is no corner keeps the distance, as its faces grow without one (main's face-by-face
    /// extension, the caller's sewing judging whether they still meet): wall A's top alone, its
    /// neighbour B not picked; A's top picked twice beside B's, and A's top with its far end from
    /// (0, 20, 0) to (0, 20, 2) beside B's top (the face with another pick is the one whose corner
    /// is the farther, so it keeps 5 and B alone moves on, 5 sqrt(1.09 / 1.04)); with no floor,
    /// A's top and B's bottom, which end at the two ends of the side they share.
    #[test]
    fn what_is_no_corner_keeps_the_distance() {
        let natural = Continuity::Natural;
        let on = 5.0 * (1.09f64 / 1.04).sqrt();
        let close = |d: &[f64], want: &[f64]| {
            d.len() == want.len() && d.iter().zip(want).all(|(x, y)| (x - y).abs() < 1e-12)
        };
        let mut k = Kernel::default();
        let b = flat_corner(&mut k);
        let a = face_at(&k, &b, p(0.0, 10.0, 5.0));
        let bb = face_at(&k, &b, p(10.0, 0.0, 6.0));
        let a_far = face_at(&k, &b, p(0.0, 20.0, 1.0));
        let d = corner_distances(&mut k, &b, &[a], &[true], 5.0, natural).unwrap();
        assert_eq!(d, vec![5.0]);
        let d = corner_distances(&mut k, &b, &[a, bb, a], &[true; 3], 5.0, natural).unwrap();
        assert!(close(&d, &[5.0, on, 5.0]), "{d:?}");
        let d = corner_distances(&mut k, &b, &[a, a_far, bb], &[true; 3], 5.0, natural).unwrap();
        assert!(close(&d, &[5.0, 5.0, on]), "{d:?}");

        let mut nb = sheet(&mut k);
        wall_faces(&mut k, &mut nb);
        let walls = stitched(&mut k, nb);
        let a = face_at(&k, &walls, p(0.0, 10.0, 5.0));
        let bottom = face_at(&k, &walls, p(10.0, 0.0, 0.0));
        let d = corner_distances(&mut k, &walls, &[a, bottom], &[true; 2], 5.0, natural).unwrap();
        assert_eq!(d, vec![5.0, 5.0]);
    }

    /// The flat corner's walls with a disc of radius 3 about (50, 50, 0) in the same sheet, its
    /// rim two half circles: a loop of fewer than three edges has no side at a corner, so the
    /// rim keeps the distance while the walls meet as they do alone (5 and 5 sqrt(1.09 / 1.04)).
    #[test]
    fn a_rim_of_fewer_than_three_edges_keeps_its_distance() {
        let mut k = Kernel::default();
        let mut nb = sheet(&mut k);
        flat_corner_faces(&mut k, &mut nb);
        let surface = Surface::from(Plane::new(
            p(0.0, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-100.0, -100.0, 100.0, 100.0),
        ));
        let domain = surface.natural_uv_domain_with_nurb(&k).unwrap();
        let half = |a: f64, z: f64| NewCurve {
            from: None,
            curve: Curve::from(create_arc(p(50.0, 50.0, 0.0), 3.0, a, z).unwrap()),
            orientation: OrientType::Same,
        };
        let g = Grown {
            surface,
            domain,
            counts: vec![2],
            curves: vec![half(0.0, 180.0), half(180.0, 360.0)],
            tol: TOL,
        };
        build_into(&mut k, &mut nb, g).unwrap();
        let b = stitched(&mut k, nb);
        let a = face_at(&k, &b, p(0.0, 10.0, 5.0));
        let bb = face_at(&k, &b, p(10.0, 0.0, 6.0));
        let rim = face_at(&k, &b, p(50.0, 53.0, 0.0));
        let d = corner_distances(
            &mut k,
            &b,
            &[a, bb, rim],
            &[true; 3],
            5.0,
            Continuity::Natural,
        )
        .unwrap();
        assert!((d[0] - 5.0).abs() < 1e-12, "{d:?}");
        assert!(
            (d[1] - 5.0 * (1.09f64 / 1.04).sqrt()).abs() < 1e-12,
            "{d:?}"
        );
        assert_eq!(d[2], 5.0);
    }

    /// Two flat walls at a corner, wall A on x = 0 four wide with its top falling 1 a unit of y
    /// (from (0, 0, 8) to (0, 4, 4)), wall B on y = 0 twenty wide with a level top at z = 8. Moved
    /// d, A alone carries the shared edge up to 8 + d sqrt 2, B to 8 + d: B moves on d sqrt 2,
    /// exactly. At d = 5, A grows from 32 - 8 = 24 to 24 + 20 sqrt 2 and B from 160 to
    /// 160 + 100 sqrt 2, meeting at (0, 0, 8 + 5 sqrt 2). At d = 5e-6, five tolerances, the corners
    /// would be 5e-6 (sqrt 2 - 1) = 2.1e-6 apart, four times half the tolerance: solved the same.
    #[test]
    fn a_steep_corner_is_solved_at_every_distance() {
        let mut k = Kernel::default();
        let mut nb = sheet(&mut k);
        plane_face(
            &mut k,
            &mut nb,
            Vec3::Y,
            Vec3::Z,
            &[
                p(0.0, 0.0, 0.0),
                p(0.0, 4.0, 0.0),
                p(0.0, 4.0, 4.0),
                p(0.0, 0.0, 8.0),
            ],
        );
        plane_face(
            &mut k,
            &mut nb,
            Vec3::Z,
            Vec3::X,
            &[
                p(0.0, 0.0, 0.0),
                p(0.0, 0.0, 8.0),
                p(20.0, 0.0, 8.0),
                p(20.0, 0.0, 0.0),
            ],
        );
        let b = stitched(&mut k, nb);
        let a = face_at(&k, &b, p(0.0, 2.0, 6.0));
        let bb = face_at(&k, &b, p(10.0, 0.0, 8.0));
        let root2 = 2.0f64.sqrt();
        for d in [5.0, 5e-6] {
            for how in ALL {
                let got = corner_distances(&mut k, &b, &[a, bb], &[true; 2], d, how)
                    .unwrap_or_else(|e| panic!("{d} {how:?}: {e:?}"));
                assert!((got[0] - d).abs() < 1e-12, "{d} {how:?}: {got:?}");
                assert!((got[1] - d * root2).abs() < 1e-11, "{d} {how:?}: {got:?}");
            }
        }
        let corner = p(0.0, 0.0, 8.0 + 5.0 * root2);
        for ((f, e), d, want) in [
            (a, 5.0, 24.0 + 20.0 * root2),
            (bb, 5.0 * root2, 160.0 + 100.0 * root2),
        ] {
            let mut out = extend_trim(&mut k, &b, f, e, d).unwrap();
            assert!(has_vertex(&out.brep, corner), "{d}");
            let got = area(&k, &mut out);
            assert!((got - want).abs() < 1e-9 * want, "{got} vs {want}");
        }
    }

    /// A square 20 x 20 with a square hole from (8, 8) to (12, 12): an edge of the hole is no edge
    /// the trim grows past, refused before anything is solved, flagged trimmed or not, at any
    /// distance.
    #[test]
    fn an_edge_of_a_hole_is_refused_at_every_distance() {
        let mut k = Kernel::default();
        let mut nb = sheet(&mut k);
        let surface = Surface::from(Plane::new(
            p(0.0, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-100.0, -100.0, 100.0, 100.0),
        ));
        let domain = surface.natural_uv_domain_with_nurb(&k).unwrap();
        // the outline counter-clockwise, the hole clockwise
        let outline = [
            p(0.0, 0.0, 0.0),
            p(20.0, 0.0, 0.0),
            p(20.0, 20.0, 0.0),
            p(0.0, 20.0, 0.0),
        ];
        let hole = [
            p(8.0, 8.0, 0.0),
            p(8.0, 12.0, 0.0),
            p(12.0, 12.0, 0.0),
            p(12.0, 8.0, 0.0),
        ];
        let mut curves = Vec::new();
        for ring in [&outline, &hole] {
            for i in 0..4 {
                curves.push(NewCurve {
                    from: None,
                    curve: line(ring[i], ring[(i + 1) % 4]),
                    orientation: OrientType::Same,
                });
            }
        }
        let g = Grown {
            surface,
            domain,
            counts: vec![4, 4],
            curves,
            tol: TOL,
        };
        build_into(&mut k, &mut nb, g).unwrap();
        let b = stitched(&mut k, nb);
        let inner = face_at(&k, &b, p(10.0, 8.0, 0.0));
        for d in [5.0, 5e-6] {
            for flag in [false, true] {
                let e = corner_distances(&mut k, &b, &[inner], &[flag], d, Continuity::Natural)
                    .unwrap_err();
                assert!(format!("{e:?}").contains("outer loop"), "{d} {flag}: {e:?}");
            }
        }
    }

    /// Two flat walls at a corner, wall A on x = 0 one unit wide with its top falling 5 a unit
    /// (from (0, 0, 8) to (0, 1, 3)), wall B on y = 0 with a level top at z = 8. Extended 5, A
    /// alone would carry the corner up 5 sqrt 26 = 25.5, and B would have to move 25.5, past four
    /// times the distance: refused as too shallow rather than built far past what was asked.
    #[test]
    fn a_corner_too_shallow_to_meet_is_refused() {
        let mut k = Kernel::default();
        let mut nb = sheet(&mut k);
        plane_face(
            &mut k,
            &mut nb,
            Vec3::Y,
            Vec3::Z,
            &[
                p(0.0, 0.0, 0.0),
                p(0.0, 1.0, 0.0),
                p(0.0, 1.0, 3.0),
                p(0.0, 0.0, 8.0),
            ],
        );
        plane_face(
            &mut k,
            &mut nb,
            Vec3::Z,
            Vec3::X,
            &[
                p(0.0, 0.0, 0.0),
                p(0.0, 0.0, 8.0),
                p(20.0, 0.0, 8.0),
                p(20.0, 0.0, 0.0),
            ],
        );
        let b = stitched(&mut k, nb);
        let a = face_at(&k, &b, p(0.0, 0.5, 5.5));
        let bb = face_at(&k, &b, p(10.0, 0.0, 8.0));
        let e = corner_distances(&mut k, &b, &[a, bb], &[true; 2], 5.0, Continuity::Natural)
            .unwrap_err();
        assert!(
            format!("{e:?}").contains("four times the distance"),
            "{e:?}"
        );
    }

    /// The half cylinder of radius 10 about z (from (10, 0) over (0, 10) to (-10, 0), its surface
    /// 20 high) below `top` (from (10, 0, 15) to (-10, 0, 15)), and a flat wall on y = 0 from
    /// x = 10 to 30 whose top runs from (10, 0, 15) to (30, 0, `far`), sharing the cylinder's
    /// ruling at (10, 0) up to 15, built into one sheet. The wall's loop runs the ruling up, the
    /// cylinder's down.
    fn cylinder_corner(k: &mut Kernel, top: Curve, far: f64) -> Brep {
        let mut nb = sheet(k);
        let pl = Axis2Placement::new(Vec3::ZERO, Vec3::X, Vec3::Y);
        let mut c = Cone::create_canonical(k, &pl, 10.0, 10.0, 20.0, false, false).unwrap();
        c.adjust_step_uv_domain(k, &Extent2d::from_bounds(0.0, 0.0, 180.0, 20.0))
            .unwrap();
        let surface = Surface::from(c);
        let domain = surface.natural_uv_domain_with_nurb(k).unwrap();
        let curve = |c: Curve, o: OrientType| NewCurve {
            from: None,
            curve: c,
            orientation: o,
        };
        let g = Grown {
            surface,
            domain,
            counts: vec![4],
            curves: vec![
                curve(
                    Curve::from(create_arc(p(0.0, 0.0, 0.0), 10.0, 0.0, 180.0).unwrap()),
                    OrientType::Same,
                ),
                curve(
                    line(p(-10.0, 0.0, 0.0), p(-10.0, 0.0, 15.0)),
                    OrientType::Same,
                ),
                curve(top, OrientType::Opposite),
                curve(
                    line(p(10.0, 0.0, 15.0), p(10.0, 0.0, 0.0)),
                    OrientType::Same,
                ),
            ],
            tol: TOL,
        };
        build_into(k, &mut nb, g).unwrap();
        plane_face(
            k,
            &mut nb,
            Vec3::Z,
            Vec3::X,
            &[
                p(10.0, 0.0, 0.0),
                p(10.0, 0.0, 15.0),
                p(30.0, 0.0, far),
                p(30.0, 0.0, 0.0),
            ],
        );
        stitched(k, nb)
    }

    /// The top of the cut by the plane z = 15 - y / 2: the half ellipse from (10, 0, 15) over
    /// (0, 10, 10) to (-10, 0, 15), exactly (the half circle's rational quadratic net mapped by
    /// that affine height, as `curved`'s tests build it).
    fn slanted_top() -> Curve {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let q = |x: f64, y: f64, wt: f64| CPoint {
            x: x * wt,
            y: y * wt,
            z: (15.0 - 0.5 * y) * wt,
            w: wt,
        };
        let net = [
            q(10.0, 0.0, 1.0),
            q(10.0, 10.0, w),
            q(0.0, 10.0, 1.0),
            q(-10.0, 10.0, w),
            q(-10.0, 0.0, 1.0),
        ];
        Curve::from(
            BSplineCurve::from_data(3, 4, 7, 2, &net, &[0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0])
                .unwrap(),
        )
    }

    /// The level top of the cut at z = 15: the half circle there.
    fn level_top() -> Curve {
        Curve::from(create_arc(p(0.0, 0.0, 15.0), 10.0, 0.0, 180.0).unwrap())
    }

    /// The secant on a curved face: the half cylinder cut level at z = 15 beside a flat wall
    /// whose top falls 0.5 a unit away from the corner (to (30, 0, 5)). Alone the wall carries the
    /// ruling up 5 sqrt 1.25 = 2.5 sqrt 5 and the cylinder (its top level, moved straight up its
    /// rulings) 5: the wall sets the corner, and the cylinder moves 2.5 sqrt 5 (its corner rising
    /// exactly as far as it moves, so the first step is exact up to the offset's fit). Grown by
    /// it, the cylinder is pi 10 (15 + 2.5 sqrt 5) (half of 2 pi r h) and has its corner at
    /// (10, 0, 15 + 2.5 sqrt 5); the wall, moved 5, grows from 200 by 20 2.5 sqrt 5.
    #[test]
    fn a_trimmed_cylinder_moves_on_to_meet_a_slanted_wall() {
        let rise = 2.5 * 5f64.sqrt();
        for how in ALL {
            let mut k = Kernel::default();
            let b = cylinder_corner(&mut k, level_top(), 5.0);
            let wall = face_at(&k, &b, p(20.0, 0.0, 10.0));
            let curved = face_at(&k, &b, p(0.0, 10.0, 15.0));
            let d = corner_distances(&mut k, &b, &[wall, curved], &[true, true], 5.0, how)
                .unwrap_or_else(|e| panic!("{how:?}: {e:?}"));
            assert!((d[0] - 5.0).abs() < 1e-12, "{how:?}: {d:?}");
            assert!((d[1] - rise).abs() < 1e-6, "{how:?}: {d:?}");
            let mut out =
                extend_trim_on_surface(&mut k, &b, curved.0, curved.1, d[1], how).unwrap();
            assert!(has_vertex(&out.brep, p(10.0, 0.0, 15.0 + rise)), "{how:?}");
            let want = 10.0 * PI * (15.0 + rise);
            let got = area(&k, &mut out);
            assert!((got - want).abs() < 1e-6 * want, "{how:?}: {got} vs {want}");
            let mut out = extend_trim(&mut k, &b, wall.0, wall.1, d[0]).unwrap();
            assert!(has_vertex(&out.brep, p(10.0, 0.0, 15.0 + rise)), "{how:?}");
            let want = 200.0 + 20.0 * rise;
            let got = area(&k, &mut out);
            assert!((got - want).abs() < 1e-9 * want, "{how:?}: {got} vs {want}");
        }
    }

    /// The other way round: the cylinder cut by the plane z = 15 - y / 2 beside a level wall
    /// (top at 15). Alone the cylinder's top meets its ruling at (10, 0) at 15 + 2.5 sqrt 5
    /// (`curved`'s `a_slanted_cut_grows_its_ellipse_up_the_cylinder`), higher than the wall's 20:
    /// the cylinder sets the corner and moves 5; the wall moves exactly 2.5 sqrt 5 (a straight
    /// edge of a plane), to 20 (15 + 2.5 sqrt 5) = 300 + 50 sqrt 5.
    #[test]
    fn a_level_wall_moves_on_to_meet_a_slanted_cylinder() {
        let rise = 2.5 * 5f64.sqrt();
        for how in ALL {
            let mut k = Kernel::default();
            let b = cylinder_corner(&mut k, slanted_top(), 15.0);
            let wall = face_at(&k, &b, p(20.0, 0.0, 15.0));
            let curved = face_at(&k, &b, p(0.0, 10.0, 10.0));
            let d = corner_distances(&mut k, &b, &[wall, curved], &[false, true], 5.0, how)
                .unwrap_or_else(|e| panic!("{how:?}: {e:?}"));
            assert!((d[0] - rise).abs() < 1e-9, "{how:?}: {d:?}");
            assert!((d[1] - 5.0).abs() < 1e-12, "{how:?}: {d:?}");
            let mut out = extend_trim(&mut k, &b, wall.0, wall.1, d[0]).unwrap();
            assert!(has_vertex(&out.brep, p(10.0, 0.0, 15.0 + rise)), "{how:?}");
            let want = 300.0 + 50.0 * 5f64.sqrt();
            let got = area(&k, &mut out);
            assert!((got - want).abs() < 1e-6 * want, "{how:?}: {got} vs {want}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
