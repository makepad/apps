
    use super::*;
    use crate::curve::line::Line;

    /// #30729 review: a face quadratic in U and linear in V with an interior V knot at 0.5, its
    /// 3 x 3 net flat at z = 0 but for the middle point at z = 2, reaches z = 1 at (0.5, 0.5)
    /// (the quadratic Bernstein weights 1/4, 1/2, 1/4 times the middle V column) while its
    /// four boundary curves stay at z = 0. The loose box, made of the edges and vertices of a
    /// face linear in one direction, misses that point; the ray box holds it through the
    /// surface's own box. On the old ray box (the loose one) a pick ray at z = 0.5 is culled.
    #[test]
    fn the_ray_box_holds_a_linear_face_that_bulges_between_interior_knots() {
        use crate::geom::object::Shape;
        use crate::geom::tol::USE_DEFAULT;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NlSurface;
        use crate::query::api_queries::{mirror_face_boxes, mirror_image_off_faces};
        use crate::query::brep::{BrepQuery, LiveBrepObjects};
        use crate::surface::surface::Surface;
        use crate::topology::brep::p2::ArenaNotifyState;
        use crate::topology::brep::p3::new_brep;
        use crate::topology::brep::p8::{create_face_from_surface, FaceBuildEnv};
        use crate::topology::brep_cache::{arena_identity, CacheObject};
        use crate::topology::topology_traverser::Marks;
        use crate::topology::BrepId;
        let point =
            |i: u32, j: u32, z: f64| CPoint::new(f64::from(i) / 2.0, f64::from(j) / 2.0, z, 1.0);
        let rows: Vec<Vec<CPoint>> = (0..3u32)
            .map(|i| {
                (0..3u32)
                    .map(|j| point(i, j, if i == 1 && j == 1 { 2.0 } else { 0.0 }))
                    .collect()
            })
            .collect();
        let net = NlSurface::new(
            rows,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.5, 1.0, 1.0],
        )
        .unwrap();
        let surface = Surface::from(BSplineSurface::from_nurb(net, false));
        let mut k = Kernel::default();
        let mut b = new_brep(&mut k, USE_DEFAULT, USE_DEFAULT).unwrap();
        let mut state = ArenaNotifyState::new(&b);
        let mut env = state.env(None);
        let mut marks = Marks::default();
        let keys = |f| arena_identity(CacheObject::Face(f));
        let mut fenv = FaceBuildEnv {
            env: &mut env,
            marks: &mut marks,
            this_face: &keys,
        };
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let face =
            create_face_from_surface(&mut k, &mut b, Some(surface), &domain, &mut fenv).unwrap();
        let loose = calculate_bounding_box(&k, &b, face, false).unwrap();
        assert!(
            loose.max_at(2) < 0.5,
            "the loose box stops at its edges: {loose:?}"
        );
        let ray = crate::query::api_queries::brep_ray_box(&k, &b).unwrap();
        assert!(
            ray.max_at(2) >= 1.0,
            "the ray box holds the bulge at z = 1: {ray:?}"
        );
        let bulge = [0.5, 0.5, 1.0];
        assert!(
            bulge
                .iter()
                .enumerate()
                .all(|(i, &c)| ray.min_at(i) <= c && c <= ray.max_at(i)),
            "{ray:?}"
        );
        // #34228 review: the same face in the mirror check, with a reach of 0.05. The top of the
        // bulge (0.5, 0.5, 1) is on the face, outside its loose box: not proved off. So is
        // (0.5, 0.5, 1.8), which the control net's box (z to 2) holds and the face does not
        // reach: the solve's far answer is not used outside the loose box. (0.5, 0.5, 5) is
        // outside both boxes: proved off.
        let id = BrepId::from_index(0);
        let boxes = [mirror_face_boxes(&k, &b, face).unwrap()];
        let shapes = [Some(
            Shape::new(&mut k, &(id, &b), &[], &[(id, face)], &[], &[]).unwrap(),
        )];
        let query = BrepQuery::of_brep(&b);
        let identity = query.effective_identity();
        let objects = LiveBrepObjects::new(&mut b, &identity, None).unwrap();
        for (z, off) in [(1.0, false), (1.8, false), (5.0, true)] {
            let point = Point3::new(0.5, 0.5, z);
            let proved =
                mirror_image_off_faces(&k, &[(id, face)], &boxes, &shapes, &objects, point, 0.05);
            assert_eq!(proved.unwrap(), off, "z = {z}");
        }
    }
    use crate::geom::extent2d::Extent2d;
    use crate::geom::vector2d::Vec2;
    use crate::math::det;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::{CPoint, NOW, NOZ};
    use crate::surface::plane::Plane;
    use crate::topology::Face;

    #[test]
    fn lift_to_face_preserves_borrowed_close_uv_knots_and_derivatives() {
        let k = Kernel::default();
        let mut b = Brep::default();
        let shell = b.add_shell().unwrap();
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let z = 2.0;
        let plane = Plane::new(
            Point3::new(0.0, 0.0, z),
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &domain,
        );
        let face = b
            .add_face_record(Face {
                surface: Some(Surface::from(plane)),
                uv_domain: domain,
                tolerance: 1e-6,
                ..Face::new(shell)
            })
            .unwrap();

        // SmBSplineCurve's constructor/Copy use SM_EFF_ZERO = 1e-12.
        // sm_FixupKnotVector collapses gaps below max(scaled_zero(0),
        // scaled_zero(1)) = 2e-12, not the surface's SM_EFF_ZERO_PARAM.
        let delta = 1e-12;
        let raw = NurbCurve::new(
            [(0.1, 0.2), (0.35, 0.2), (0.5, 0.4), (0.7, 0.6), (0.9, 0.8)]
                .into_iter()
                .map(|(x, y)| CPoint::new(x, y, NOZ, NOW))
                .collect(),
            2,
            vec![0.0, 0.0, 0.0, delta, 0.5, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let uv = Curve::from(BSplineCurve::from_nurb(raw, 2, true));
        let sample = 0.75 * delta;
        let direct = uv.evaluate(&k, sample, 1, false, false).unwrap();
        let repaired = uv.clone().evaluate(&k, sample, 1, false, false).unwrap();
        assert!((repaired[0] - direct[0]).length() > 0.01);
        assert!((repaired[1] - direct[1]).length() > 1e10);

        let lifted = lift_to_face(&k, &b, face, &uv).unwrap();
        for t in [0.0, sample, delta, 0.25] {
            let expected = uv.evaluate(&k, t, 1, false, false).unwrap();
            let actual = lifted.evaluate(&k, t, 1, false, false).unwrap();
            let point = Point3::new(expected[0].x, expected[0].y, z);
            let tangent = Vec3::new(expected[1].x, expected[1].y, 0.0);
            assert!((actual[0] - point).length() <= 1e-12);
            assert!((actual[1] - tangent).length() <= 1e-12 * tangent.length().max(1.0));
            let point_only = lifted.evaluate_point(&k, t).unwrap();
            assert!((point_only - point).length() <= 1e-12);
        }
    }

    #[test]
    fn evaluate_curve_rejects_null_nan_and_outside() {
        let k = &Kernel::default();
        assert!(evaluate_curve(k, None, 0.0).is_err());
        let c: Curve = Line::from_points(Vec3::new(0., 0., 0.), Vec3::new(1., 2., 3.), 3).into();
        assert!(evaluate_curve(k, Some(&c), f64::NAN).is_err());
        assert!(evaluate_curve(k, Some(&c), 2.0).is_err());
        let [p, d1, _] = evaluate_curve(k, Some(&c), 0.5).unwrap();
        assert_eq!(p, Vec3::new(0.5, 1.0, 1.5));
        assert_eq!(d1, Vec3::new(1.0, 2.0, 3.0));
    }

    #[test]
    fn region_without_shells_is_sm_err() {
        let mut k = Kernel::default();
        let mut b = Brep::default();
        let r = b
            .add_region_record(crate::topology::Region::default())
            .unwrap();
        let mut out = Extent3d::from_point(Vec3::new(1., 2., 3.));
        let e = calculate_region_bounding_box_into(&mut k, &b, r, false, &mut out).unwrap_err();
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR), "{e:?}");
        assert_eq!(e.query_failure(), Some(&QueryFailure::RegionWithoutShells));
        assert_eq!(out, Extent3d::new());
    }

    #[test]
    fn null_edge_is_null_pointer() {
        let k = Kernel::default();
        let mut b = Brep::default();
        let c: Curve = Line::from_points(Vec3::new(0., 0., 0.), Vec3::new(1., 0., 0.), 3).into();
        let opts = EdgeCurveOnOptions::new(
            0.0,
            Extent1d::from_min_max(0.0, 1.0),
            OrientType::Same,
            1e-6,
        );
        let e = edge_curve_on_classify(&k, &mut b, FaceId::from_index(0), None, &c, &opts);
        assert!(e.is_err());
    }

    /// The plane through the line along `chord` through `origin`, turned out of z = 0 by
    /// `theta` about it towards `side` (a unit vector in z = 0 across the chord): its normal is
    /// `chord x (side cos theta + Z sin theta)`, so a point `s` across the chord in z = 0 lies
    /// `s sin theta` from it.
    fn tilted_plane(origin: Point3, chord: Vec3, side: Vec3, theta: f64) -> Plane {
        let domain = Extent2d::from_bounds(-100.0, -100.0, 100.0, 100.0);
        Plane::new(
            origin,
            chord,
            side * det::cos(theta) + Vec3::Z * det::sin(theta),
            Vec2::new(1.0, 1.0),
            &domain,
        )
    }

    /// The plane z = 0, which the test curves lie in.
    fn flat() -> Plane {
        tilted_plane(Point3::new(0.0, 0.0, 0.0), Vec3::X, Vec3::Y, 0.0)
    }

    /// The largest distance from `plane` read at the ten points of the sampled check this
    /// replaced (the interval's ends and eight points between, evenly in the parameter).
    fn sampled_gap(k: &Kernel, c: &Curve, ivl: &Extent1d, plane: &Plane) -> f64 {
        let pos = plane.position();
        (0..=9)
            .map(|i| {
                let p = c
                    .evaluate_point(k, ivl.evaluate(f64::from(i) / 9.0))
                    .unwrap();
                (p - pos.origin()).dot(pos.z_axis()).abs()
            })
            .fold(0.0, f64::max)
    }

    /// A curved boundary whose gap to the other plane is past the band only near its middle,
    /// between the points a sampled check reads (the reviewer's case): the quadratic
    /// `y = 4 h t (1 - t)` over the chord from (0, 0) to (2, 0), against the plane turned
    /// about the chord by `theta`, `h sin theta = 1.005 band`. Its largest gap, at `t = 1/2`,
    /// is past the band; the ten samples read at most 80/81 of it, within the band. The
    /// enclosure proves the gap at the first halving, whose end is the middle. At
    /// `h sin theta = 0.99 band` the halves' hulls stay within the band: not proved.
    #[test]
    fn a_curved_edge_parts_from_a_plane_between_samples() {
        let k = Kernel::default();
        let band = 2e-5;
        let h = 10.0;
        let bump = |h: f64| {
            let raw = NurbCurve::new(
                vec![
                    CPoint::new(0.0, 0.0, 0.0, NOW),
                    CPoint::new(1.0, 2.0 * h, 0.0, NOW),
                    CPoint::new(2.0, 0.0, 0.0, NOW),
                ],
                2,
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap();
            Curve::from(BSplineCurve::from_nurb(raw, 3, false))
        };
        let c = bump(h);
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        for (ratio, parts) in [(1.005, true), (0.99, false)] {
            let theta = det::asin(ratio * band / h);
            let plane = tilted_plane(Point3::new(0.0, 0.0, 0.0), Vec3::X, Vec3::Y, theta);
            let mid = c.evaluate_point(&k, 0.5).unwrap();
            let mid_gap = (mid - plane.position().origin())
                .dot(plane.position().z_axis())
                .abs();
            assert!((mid_gap / band - ratio).abs() < 1e-9, "{ratio}: {mid_gap}");
            // the sampled check saw no gap past the band
            assert!(sampled_gap(&k, &c, &ivl, &plane) < band, "{ratio}");
            let level = PlaneLevel::new(&flat(), &plane).unwrap();
            assert_eq!(
                edge_parts(&c, &ivl, &level, band).unwrap(),
                parts,
                "{ratio}"
            );
        }
    }

    /// The same on a rational curve: the quarter circle of radius `r` from (r, 0) to (0, r)
    /// (weights 1, sqrt 2 / 2, 1) against the plane turned by `theta` about its chord; the
    /// arc's middle is `r (1 - 1 / sqrt 2)` across the chord. And an edge on part of a curve:
    /// cut to its first quarter, which ends 0.78 as far across the chord as the middle, the
    /// edge stays within the band however far the rest of the curve leaves it.
    #[test]
    fn a_circular_edge_parts_from_a_plane_by_its_enclosure() {
        let k = Kernel::default();
        let band = 2e-5;
        let r = 50.0;
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let raw = NurbCurve::new(
            vec![
                CPoint::new(r, 0.0, 0.0, 1.0),
                CPoint::new(r * w, r * w, 0.0, w),
                CPoint::new(0.0, r, 0.0, 1.0),
            ],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let c = Curve::from(BSplineCurve::from_nurb(raw, 3, false));
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let across = r * (1.0 - w);
        let side = Vec3::new(-w, -w, 0.0);
        let chord = Vec3::new(-w, w, 0.0);
        for (ratio, parts) in [(1.005, true), (0.99, false)] {
            let theta = det::asin(ratio * band / across);
            let plane = tilted_plane(Point3::new(r, 0.0, 0.0), chord, side, theta);
            let level = PlaneLevel::new(&flat(), &plane).unwrap();
            assert_eq!(
                edge_parts(&c, &ivl, &level, band).unwrap(),
                parts,
                "{ratio}"
            );
        }
        // the first quarter of the parameter: its far end is the farthest across the chord
        let quarter = Extent1d::from_min_max(0.0, 0.25);
        let end = c.evaluate_point(&k, 0.25).unwrap();
        let end_across = (end - Point3::new(r, 0.0, 0.0)).dot(side).abs();
        let theta = det::asin(1.005 * band / across);
        let plane = tilted_plane(Point3::new(r, 0.0, 0.0), chord, side, theta);
        let level = PlaneLevel::new(&flat(), &plane).unwrap();
        assert!(end_across * det::sin(theta) < band);
        assert!(!edge_parts(&c, &quarter, &level, band).unwrap());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
