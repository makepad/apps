
    use super::*;
    use crate::math::det;

    fn box_10(k: &mut Kernel) -> Brep {
        crate::primitive::api_primitives::create_box(k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap()
    }

    #[test]
    fn plane_from_bbox_misses_a_far_box() {
        let k = Kernel::default();
        let bbox = Extent3d::from_points(Point3::ZERO, Point3::new(1.0, 1.0, 1.0));
        let far = create_plane_from_bbox(&k, &bbox, Point3::new(0.0, 0.0, 5.0), Vec3::Z, 0.0);
        assert!(far.unwrap().is_none());
        let through = create_plane_from_bbox(&k, &bbox, Point3::new(0.0, 0.0, 0.5), Vec3::Z, 0.0);
        assert!(through.unwrap().is_some());
        assert!(create_plane_from_bbox(&k, &bbox, Point3::ZERO, Vec3::ZERO, 0.0).is_err());
    }

    #[test]
    fn selected_sections_keep_only_requested_faces_in_body_order() {
        let mut k = Kernel::default();
        let mut b = box_10(&mut k);
        let mut opts = PlanarSectionOptions {
            shared_for_each_face: true,
            outputs: SectionOutputs {
                curves_3d: true,
                faces: true,
                ..SectionOutputs::default()
            },
            ..PlanarSectionOptions::default()
        };
        let at = Point3::new(5.0, 5.0, 5.0);
        let all = create_planar_section_curves(&k, &mut b, at, Vec3::X, &opts).unwrap();
        let faces = all.faces.unwrap();
        assert_eq!(faces.len(), 4);
        let face = faces[2];
        opts.subset_faces = Some(vec![face, face]);
        let selected = create_planar_section_curves(&k, &mut b, at, Vec3::X, &opts).unwrap();
        assert_eq!(selected.faces.unwrap(), vec![face]);
        let curve = selected.curves_3d.unwrap().pop().unwrap();
        let expected = &all.curves_3d.as_ref().unwrap()[2];
        for t in [
            curve.natural_interval().min(),
            curve.natural_interval().max(),
        ] {
            assert_eq!(
                curve.evaluate_point(&k, t).unwrap(),
                expected.evaluate_point(&k, t).unwrap()
            );
        }
        opts.subset_faces = Some(Vec::new());
        let empty = create_planar_section_curves(&k, &mut b, at, Vec3::X, &opts).unwrap();
        assert!(empty.curves_3d.unwrap().is_empty());
    }

    #[test]
    fn box_section_is_four_lines_ten_long() {
        let mut k = Kernel::default();
        let mut b = box_10(&mut k);
        let opts = PlanarSectionOptions {
            outputs: SectionOutputs {
                curves_3d: true,
                faces: true,
                ..SectionOutputs::default()
            },
            ..PlanarSectionOptions::default()
        };
        let r =
            create_planar_section_curves(&k, &mut b, Point3::new(5.0, 5.0, 5.0), Vec3::X, &opts)
                .unwrap();
        let curves = r.curves_3d.unwrap();
        assert_eq!(curves.len(), 4);
        assert_eq!(r.faces.unwrap().len(), 4);
        for c in &curves {
            let ivl = c.natural_interval();
            let a = c.evaluate_point(&k, ivl.min()).unwrap();
            let z = c.evaluate_point(&k, ivl.max()).unwrap();
            assert!((a.x - 5.0).abs() < 1e-9 && (z.x - 5.0).abs() < 1e-9);
            assert!((a.distance(z) - 10.0).abs() < 1e-9);
        }
        assert!(r.uv_curves.is_none());
    }

    /// A plane at a torus' bounding box touches it at one point of its outer equator:
    /// the section is that point (a degenerate curve), neither empty nor a curve through
    /// it. The goldens' `upstream_torus_*_plane*` cases check the same on upstream's
    /// `torus.smb`.
    #[test]
    fn a_plane_touching_a_torus_at_one_point_gives_that_point() {
        for (normal, at) in [
            (Vec3::Y, Point3::new(0.0, -15.0, 0.0)),
            (Vec3::Y, Point3::new(0.0, 15.0, 0.0)),
            (Vec3::X, Point3::new(-15.0, 0.0, 0.0)),
        ] {
            let mut k = Kernel::default();
            let mut b =
                crate::primitive::api_primitives::create_torus(&mut k, Point3::ZERO, 10.0, 5.0)
                    .unwrap();
            let opts = PlanarSectionOptions {
                approx_tol_3d: Some(0.01),
                outputs: SectionOutputs {
                    curves_3d: true,
                    ..SectionOutputs::default()
                },
                ..PlanarSectionOptions::default()
            };
            let r = create_planar_section_curves(&k, &mut b, at, normal, &opts).unwrap();
            let curves = r.curves_3d.unwrap();
            assert_eq!(curves.len(), 1, "{at:?}: {} curves", curves.len());
            let c = &curves[0];
            let ivl = c.natural_interval();
            for t in [ivl.min(), 0.5 * (ivl.min() + ivl.max()), ivl.max()] {
                let p = c.evaluate_point(&k, t).unwrap();
                assert!(
                    p.distance(at) < 1e-6,
                    "{at:?}: the section runs through {p:?}"
                );
            }
        }
    }

    /// A cylinder of radius `r` and height `h` whose rational NURBS winds round its circle
    /// `spans / 4` times (`spans` quarter arcs, one per knot span, u in [0, spans]; v in
    /// [0, 1] is the height), as a coil's or a thread's NURBS can.
    fn wound_cylinder(r: f64, h: f64, spans: usize) -> Surface {
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_4};
        let net = (0..=2 * spans)
            .map(|i| {
                // corners of the arcs (w = 1) and the corners of their squares (w = 1/sqrt 2)
                let (radius, w) = if i % 2 == 0 {
                    (r, 1.0)
                } else {
                    (r * 2.0_f64.sqrt(), FRAC_1_SQRT_2)
                };
                let (sin, cos) = det::sin_cos(i as f64 * FRAC_PI_4);
                [0.0, h]
                    .map(|z| CPoint::new(w * radius * cos, w * radius * sin, w * z, w))
                    .to_vec()
            })
            .collect();
        let mut u = vec![0.0; 3];
        for knot in 1..spans {
            u.extend([knot as f64; 2]);
        }
        u.extend([spans as f64; 3]);
        let nurb = NurbSurface::new(net, 2, 1, u, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        Surface::from(BSplineSurface::from_nurb(nurb, false))
    }

    /// One face on [`wound_cylinder`] of radius `r`, height `h` and nine quarter arcs (2 1/4
    /// turns, u in [0, 9]), bounded in UV by the quadrilateral through `corners`
    /// (counter-clockwise), over the surface's whole UV domain, so that a section of the face
    /// is traced over all of the surface's turns.
    fn wound_face(k: &mut Kernel, r: f64, h: f64, corners: [(f64, f64); 4]) -> (Brep, FaceId) {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
        use crate::topology::brep::p2::ArenaNotifyState;
        use crate::topology::brep::p7::{make_face_with_curves, FaceCurvesInput};
        let surface = wound_cylinder(r, h, 9);
        let domain = surface.natural_uv_domain_with_nurb(k).unwrap();
        let uv_curves: Vec<Curve> = (0..4)
            .map(|i| {
                let (a, b) = (corners[i], corners[(i + 1) % 4]);
                let line = BSplineCurve::create_line_segment(
                    2,
                    Point3::new(a.0, a.1, 0.0),
                    Point3::new(b.0, b.1, 0.0),
                )
                .unwrap();
                Curve::from(line)
            })
            .collect();
        let mut b = crate::topology::brep::p3::new_brep(
            k,
            crate::geom::tol::USE_DEFAULT,
            crate::geom::tol::USE_DEFAULT,
        )
        .unwrap();
        let mut state = ArenaNotifyState::new(&b);
        let mut env = state.env(None);
        let key_of = env.key_of;
        let this_face = |f: FaceId| key_of(crate::EntityRef::Face(f));
        let region = b.infinite_region();
        let input = FaceCurvesInput {
            loops: vec![4],
            curves_3d: None,
            uv_curves: Some(uv_curves),
            orientations: vec![OrientType::Same; 4],
            loop_points: Vec::new(),
        };
        let made = make_face_with_curves(
            k,
            &mut b,
            region,
            input,
            surface,
            &domain,
            OrientType::Same,
            None,
            &this_face,
            &mut env,
        )
        .unwrap();
        b.refresh_cached_topology();
        let f = made.face.unwrap();
        assert!(face2::uv_domain(&b, f).unwrap().are_equal(&domain, 1e-12));
        (b, f)
    }

    /// The section of `b` by the plane z = `z`: its curves' total length, and every curve
    /// end's distance to the nearest of `ends`, after checking that every curve stays on the
    /// circle of radius `r` about the z axis in that plane within the face's tolerance `tol`.
    fn section_on_circle(
        k: &Kernel,
        b: &mut Brep,
        r: f64,
        z: f64,
        tol: f64,
        ends: &[Point3],
    ) -> (usize, f64, Vec<f64>) {
        let opts = PlanarSectionOptions {
            outputs: SectionOutputs {
                curves_3d: true,
                ..SectionOutputs::default()
            },
            ..PlanarSectionOptions::default()
        };
        let curves = create_planar_section_curves(k, b, Point3::new(0.0, 0.0, z), Vec3::Z, &opts)
            .unwrap()
            .curves_3d
            .unwrap();
        let mut length = 0.0;
        let mut off_ends = Vec::new();
        for c in &curves {
            let ivl = c.natural_interval();
            length += c.length(k, &ivl, 1e-9).unwrap();
            for i in 0..=64 {
                let p = c
                    .evaluate_point(k, ivl.evaluate(f64::from(i) / 64.0))
                    .unwrap();
                let off = ((p.x * p.x + p.y * p.y).sqrt() - r)
                    .abs()
                    .max((p.z - z).abs());
                assert!(off <= tol, "a section point {off} off the circle");
            }
            for t in [ivl.min(), ivl.max()] {
                let p = c.evaluate_point(k, t).unwrap();
                off_ends.push(
                    ends.iter()
                        .map(|e| e.distance(p))
                        .fold(f64::INFINITY, f64::min),
                );
            }
        }
        (curves.len(), length, off_ends)
    }

    /// A face on a spline that winds round its circle (as a coil's or a thread's NURBS can)
    /// is cut in its own section once. The surface's section runs round the circle 2 1/4
    /// times; trimmed in 3D each turn kept its own copy of the face's piece, and the last,
    /// partial turn a copy from where the surface ends (at 0 degrees, inside the face) to
    /// the face's side, a loose end.
    ///
    /// - A band one quarter turn wide that climbs two turns, the parallelogram (0, 0),
    ///   (1, 0), (9, 1), (8, 1) in UV (u in [8 v, 8 v + 1] at height v), cut at v = 7/16:
    ///   one quarter arc, u in [3.5, 4.5], from -45 to 45 degrees about the axis, length
    ///   r pi / 2, both ends on the band's sides.
    /// - A ring one turn round, the rectangle u in [4, 8], v in [0, 1] (its sides at u = 4
    ///   and u = 8 meet in 3D along the line at 0 degrees), cut at mid-height: one full
    ///   circle, length 2 pi r, its ends on that line.
    ///
    /// The curves are traced to the face's tolerance, so they are checked to it: every
    /// sample on the circle, the ends at the sides, and the length within 2 a times it for
    /// an arc of angle a (a curve within `tol` of a radius-r arc measures at most (r + tol) a;
    /// twice that).
    #[test]
    fn a_face_on_a_spline_that_winds_round_its_circle_is_cut_once() {
        use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, PI};
        let mut k = Kernel::default();
        let (r, h) = (2.0, 4.0);
        let band = [(0.0, 0.0), (1.0, 0.0), (9.0, 1.0), (8.0, 1.0)];
        let ring = [(4.0, 0.0), (8.0, 0.0), (8.0, 1.0), (4.0, 1.0)];
        for (corners, v, angle, ends) in [
            (
                band,
                7.0 / 16.0,
                FRAC_PI_2,
                vec![
                    Point3::new(r * FRAC_1_SQRT_2, -r * FRAC_1_SQRT_2, h * 7.0 / 16.0),
                    Point3::new(r * FRAC_1_SQRT_2, r * FRAC_1_SQRT_2, h * 7.0 / 16.0),
                ],
            ),
            (ring, 0.5, 2.0 * PI, vec![Point3::new(r, 0.0, h * 0.5)]),
        ] {
            let (mut b, f) = wound_face(&mut k, r, h, corners);
            let tol = face2::tolerance(&b, f).unwrap();
            let (count, length, off_ends) = section_on_circle(&k, &mut b, r, h * v, tol, &ends);
            assert!(
                (length - r * angle).abs() <= 2.0 * angle * tol,
                "{corners:?}: {count} curves, length {length} for {}, tolerance {tol}",
                r * angle
            );
            assert!(
                off_ends.iter().all(|d| *d <= tol),
                "{corners:?}: ends off the face's sides: {off_ends:?}"
            );
            assert_eq!(count, 1, "{corners:?}: one curve");
        }
    }

    /// The arc of radius `r` about the z axis in z = 0 from angle 0 to `angle` (under pi),
    /// as one rational quadratic span on [0, 1].
    fn arc(r: f64, angle: f64) -> Curve {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::CPoint;
        let half = angle / 2.0;
        let w = det::cos(half);
        let points = vec![
            CPoint::new(r, 0.0, 0.0, 1.0),
            CPoint::new(w * r, w * r * det::tan(half), 0.0, w),
            CPoint::new(r * det::cos(angle), r * det::sin(angle), 0.0, 1.0),
        ];
        let nurb = NurbCurve::new(points, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap();
        Curve::from(BSplineCurve::from_nurb(nurb, 3, false))
    }

    fn lengths(k: &Kernel, curves: &[Curve]) -> Vec<f64> {
        curves
            .iter()
            .map(|c| c.length(k, &c.natural_interval(), 1e-12).unwrap())
            .collect()
    }

    /// A piece that stops short of another's end by more than the tolerance does not cover
    /// it, however small a part of its interval that is: of an arc of radius 10 and angle 1
    /// and the same arc 0.5% shorter (0.05 short, against a tolerance of 1e-5), the shorter
    /// lies on the longer, the longer not on the shorter, and with the shorter first, the
    /// longer is the piece kept.
    #[test]
    fn a_piece_a_little_longer_than_another_is_kept() {
        let k = Kernel::default();
        let tol = 1e-5;
        let (long, short) = (arc(10.0, 1.0), arc(10.0, 0.995));
        assert!(lies_on(&k, &short, &long, tol).unwrap());
        assert!(!lies_on(&k, &long, &short, tol).unwrap());
        let kept = distinct_pieces(&k, vec![short, long], tol).unwrap();
        let kept = lengths(&k, &kept);
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert!((kept[0] - 10.0).abs() < 1e-9, "{kept:?}");
    }

    /// A piece is dropped only for lying on a piece that is kept. Of three arcs of angle 1 at
    /// radii 10, 10 + 0.6 tol and 10 + 1.2 tol, each lies on its neighbour but the outer
    /// not on the inner: the outer, longest, is kept; the middle lies on it and is dropped;
    /// the inner does not and is kept. Tested against every piece, the outer was dropped
    /// for lying on the middle one, dropped itself, and nothing kept was within `tol` of it.
    #[test]
    fn a_piece_is_dropped_only_for_lying_on_a_kept_one() {
        let k = Kernel::default();
        let tol = 1e-5;
        let (inner, middle, outer) = (
            arc(10.0, 1.0),
            arc(10.0 + 0.6 * tol, 1.0),
            arc(10.0 + 1.2 * tol, 1.0),
        );
        assert!(lies_on(&k, &middle, &inner, tol).unwrap());
        assert!(lies_on(&k, &outer, &middle, tol).unwrap());
        assert!(!lies_on(&k, &outer, &inner, tol).unwrap());
        let pieces = vec![inner.clone(), middle, outer.clone()];
        let kept = distinct_pieces(&k, pieces, tol).unwrap();
        assert_eq!(
            lengths(&k, &kept),
            lengths(&k, &[inner, outer]),
            "the inner and the outer arc, in their order"
        );
    }

    /// Exact copies keep the first, in its place among the others: of two copies each of an
    /// arc of radius 20 and angle 1/4 (length 5) and one of radius 10 and angle 1 (length
    /// 10), in turn, the first of each is kept, in that order.
    #[test]
    fn of_exact_copies_the_first_is_kept() {
        let k = Kernel::default();
        let tol = 1e-5;
        let (a, b) = (arc(10.0, 1.0), arc(20.0, 0.25));
        let kept = distinct_pieces(&k, vec![b.clone(), a.clone(), b, a], tol).unwrap();
        let got = lengths(&k, &kept);
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(
            (got[0] - 5.0).abs() < 1e-9 && (got[1] - 10.0).abs() < 1e-9,
            "{got:?}"
        );
    }

    /// The range of values of a coincidence check from `t0` to `t1` on the checked curve.
    fn range(t0: f64, t1: f64) -> Solution<NoObject> {
        let mut s = Solution::new();
        s.solution_type = SolutionType::RangeOfValues;
        s.num_variables = 1;
        s.start.parameters[0] = t0;
        s.end.parameters[0] = t1;
        s
    }

    /// How a coincidence check's result is read, on an arc of radius 10 and angle 1 (on
    /// [0, 1]): a range over all of it covers it, also when the check then failed (the check
    /// keeps what it found before an error); with no such range a failed check passes its
    /// error on instead of reading as "not covered"; and an unported or cancelled check
    /// passes its error on whatever it found.
    #[test]
    fn a_failed_coincidence_check_is_not_read_as_not_covered() {
        let k = Kernel::default();
        let tol = 1e-5;
        let piece = arc(10.0, 1.0);
        let failed = || Err(SolidError::invalid_input("test", "the check failed"));
        let unported = || Err(SolidError::unported("test", "test"));
        let whole = [range(0.0, 1.0)];
        assert!(covers(&k, &piece, &whole, Ok(()), tol).unwrap());
        assert!(!covers(&k, &piece, &[], Ok(()), tol).unwrap());
        assert!(covers(&k, &piece, &whole, failed(), tol).unwrap());
        assert!(covers(&k, &piece, &[], failed(), tol).is_err());
        assert!(covers(&k, &piece, &[range(0.0, 0.5)], failed(), tol).is_err());
        assert!(covers(&k, &piece, &whole, unported(), tol).is_err());
        assert!(covers(&k, &piece, &[], unported(), tol).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
