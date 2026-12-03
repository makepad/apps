
    use super::*;
    use crate::geom::extent2d::Extent2d;
    use crate::geom::vector2d::{Point2, Vec2};
    use crate::math::det;
    use crate::nurbs::b_spline_surface_n_lib::p2::EvaluateFlags;
    use crate::surface::plane::p1::Plane;
    use crate::surface::sphere::Sphere;
    use crate::surface::srf_in_volume::SrfInVolume;
    use crate::surface::surface::p2::Surface;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-12
    }

    /// `p -> o + p.x X + p.y Y + p.z Z`.
    fn affine(o: Vec3, x: Vec3, y: Vec3, z: Vec3) -> Transform {
        Transform::new(o, x, y, Some(z))
    }

    fn sample() -> Transform {
        affine(
            v(1.0, -2.0, 0.5),
            v(2.0, 0.0, 0.0),
            v(0.0, 3.0, 1.0),
            v(0.5, 0.0, 1.0),
        )
    }

    fn rot_z() -> Transform {
        affine(
            v(0.0, 0.0, 1.0),
            v(0.0, 1.0, 0.0),
            v(-1.0, 0.0, 0.0),
            v(0.0, 0.0, 1.0),
        )
    }

    fn tv(t: Transform) -> Volume {
        Volume::new(VolumeKind::Transform(t))
    }

    #[test]
    fn types_and_kinds() {
        let b = Volume::new(VolumeKind::Base);
        assert_eq!(b.type_code(), VOLUME_TYPE);
        assert_eq!(b.type_string(), "SmVolume_TYPE");
        assert_eq!(b.class_string(), "SmVolume");
        assert!(b.is_kind_of(VOLUME_TYPE) && b.is_kind_of(a_object::TYPE));
        assert!(!b.is_kind_of(TRANSFORM_TYPE));
        let t = tv(Transform::IDENTITY);
        assert!(t.is_kind_of(TRANSFORM_TYPE) && t.is_kind_of(VOLUME_TYPE));
        assert_eq!(
            Volume::new(VolumeKind::Twist(TwistVolume::new())).class_string(),
            "SmTwistVolume"
        );
        assert!(is_kind_of(VOLUME_TYPE) && !is_kind_of(1));
    }

    #[test]
    fn identity_orient_and_simple_maps() {
        let b = Volume::new(VolumeKind::Base);
        let d = b
            .orient(v(1.0, 2.0, 3.0), 2, [true; 3], true, true)
            .unwrap();
        assert_eq!(d.len(), 27);
        assert_eq!(d[0], v(1.0, 2.0, 3.0));
        assert_eq!(d[9], v(1.0, 0.0, 0.0));
        assert_eq!(d[3], v(0.0, 1.0, 0.0));
        assert_eq!(d[1], v(0.0, 0.0, 1.0));
        assert_eq!(d[18], Vec3::ZERO);
        assert!(b
            .orient(v(0.0, 0.0, 0.0), 6, [true; 3], true, true)
            .is_err());
        assert!(b
            .evaluate_simple(v(0.0, 0.0, 0.0), 0, &EvalOptions::default())
            .is_err());
        assert!(b.copy(false).is_err());
        assert!(!b
            .is_curve_in_param_domain_simple(
                &Kernel::default(),
                &Curve::from(Line::from_points(v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), 3))
            )
            .unwrap());
        assert_eq!(b.orient_x_axis(), v(1.0, 0.0, 0.0));
        assert_eq!(b.orient_origin(), Vec3::ZERO);
    }

    #[test]
    fn evaluate_compounds_with_the_chain_rule() {
        // T2(R(T1(p))) for affine maps is affine: compare with direct composition
        let t1 = sample();
        let r = rot_z();
        let t2 = affine(
            v(0.0, 1.0, 0.0),
            v(1.0, 0.0, 0.0),
            v(0.0, 2.0, 0.0),
            v(0.0, 0.0, 1.0),
        );
        let vol = Volume::with_maps(VolumeKind::Transform(t1), Some(r), Some(tv(t2))).unwrap();
        let p = v(0.3, -0.7, 1.1);
        let d = vol.evaluate(p, 3, &EvalOptions::default()).unwrap();
        assert_eq!(d.len(), 64);
        let x = |q: Vec3| {
            let a = t1.evaluate_simple(q, 0).unwrap()[0];
            let b = r.evaluate_simple(a, 0).unwrap()[0];
            t2.evaluate_simple(b, 0).unwrap()[0]
        };
        assert!(close(d[0], x(p)));
        // first partials are differences of the affine map
        let o = x(v(0.0, 0.0, 0.0));
        assert!(close(d[16], x(v(1.0, 0.0, 0.0)) - o));
        assert!(close(d[4], x(v(0.0, 1.0, 0.0)) - o));
        assert!(close(d[1], x(v(0.0, 0.0, 1.0)) - o));
        // second and third partials vanish, unfilled cross slots are undefined
        assert_eq!(d[32], Vec3::ZERO);
        assert_eq!(d[48], Vec3::ZERO);
        assert_eq!(d[63], Vec3::UNDEF);
        // without compounding only the oriented first map counts
        let opts = EvalOptions {
            with_compounding: false,
            ..EvalOptions::default()
        };
        let d1 = vol.evaluate(p, 0, &opts).unwrap();
        let a = t1.evaluate_simple(p, 0).unwrap()[0];
        assert!(close(d1[0], r.evaluate_simple(a, 0).unwrap()[0]));
        assert!(vol.evaluate(p, 4, &opts).is_err());
    }

    #[test]
    fn map_inverts_the_orientation_first() {
        let r = rot_z();
        let vol =
            Volume::with_maps(VolumeKind::Transform(Transform::IDENTITY), Some(r), None).unwrap();
        // Orient(Identity(InvOrient(p))) = p
        let p = v(2.0, -1.0, 4.0);
        let d = vol.map(p, 1, &EvalOptions::default()).unwrap();
        assert!(close(d[0], p));
        assert!(close(d[4], v(1.0, 0.0, 0.0)));
        assert!(close(vol.map_point(p, true).unwrap(), p));
        let (is_in, q) = vol.is_point_in_in_space_domain(p, true).unwrap();
        assert!(is_in);
        assert!(close(r.evaluate_simple(q, 0).unwrap()[0], p));
        assert!(close(vol.orient_point(q).unwrap(), p));
    }

    #[test]
    fn transform_builds_into_the_last_map() {
        let ax = Axis2Placement::new(v(1.0, 2.0, 3.0), v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0));
        // a transform absorbs it
        let mut t = tv(Transform::IDENTITY);
        t.transform(&ax, None).unwrap();
        assert!(t.next_map().is_none());
        assert!(close(
            t.map_point(Vec3::ZERO, true).unwrap(),
            v(1.0, 2.0, 3.0)
        ));
        // a plain volume gets a transform appended
        let mut b = Volume::new(VolumeKind::Base);
        b.transform(&ax, None).unwrap();
        assert_eq!(b.last_map().map(Volume::type_code), Some(TRANSFORM_TYPE));
        // identity does nothing
        let mut c = Volume::new(VolumeKind::Base);
        let id = Axis2Placement::new(Vec3::ZERO, v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0));
        c.transform(&id, Some(v(1.0, 1.0, 1.0))).unwrap();
        assert!(c.next_map().is_none());
        // a B-spline volume cannot (no USE_VOLUMES upstream)
        let mut s = Volume::new(VolumeKind::BSpline(b_spline()));
        let before = s.kind().clone();
        assert_eq!(
            s.transform(&ax, None).unwrap_err().upstream_status(),
            Some(1001)
        );
        assert_eq!(s.kind(), &before);
    }

    #[test]
    fn copies_drop_maps_they_cannot_copy() {
        let chain = Volume::with_maps(
            VolumeKind::Transform(sample()),
            None,
            Some(Volume::with_maps(VolumeKind::Base, None, Some(tv(Transform::IDENTITY))).unwrap()),
        )
        .unwrap();
        let full = chain.copy(false).unwrap();
        assert!(full.next_map().is_none());
        let simple = chain.copy(true).unwrap();
        assert!(simple.next_map().is_none());
        let mut a = tv(sample());
        assert!(a.add_next_map(Volume::new(VolumeKind::Base), 1).is_err());
        assert!(a.next_map().is_none());
        a.add_next_map(Volume::new(VolumeKind::Base), 2).unwrap();
        a.add_next_map(tv(rot_z()), 0).unwrap();
        assert_eq!(a.last_map().map(Volume::type_code), Some(TRANSFORM_TYPE));
        // an owned plain map is lost by the copy, a shared one is kept
        assert!(a.copy(false).unwrap().next_map().is_none());
        let mut s = tv(sample());
        s.add_next_map(Volume::new(VolumeKind::Base), 0).unwrap();
        let kept = s.copy(false).unwrap();
        assert_eq!(kept.next_map().map(Volume::type_code), Some(VOLUME_TYPE));
    }

    #[test]
    fn equality() {
        let a = Volume::with_maps(VolumeKind::Transform(sample()), Some(rot_z()), None).unwrap();
        let b = Volume::with_maps(VolumeKind::Transform(sample()), Some(rot_z()), None).unwrap();
        let c = Volume::with_maps(VolumeKind::Transform(sample()), None, None).unwrap();
        assert!(a.approx_eq(&b).unwrap());
        assert!(!a.approx_eq(&c).unwrap());
        assert!(!a.approx_eq(&Volume::new(VolumeKind::Base)).unwrap());
        let bend = Volume::new(VolumeKind::Bend(BendVolume::new()));
        assert!(!bend.approx_eq(&a).unwrap());
        assert!(bend.approx_eq(&bend).unwrap());
    }

    #[test]
    fn domains_and_discontinuities() {
        let t = tv(sample());
        assert!(!t.is_bounded().unwrap());
        let line = Curve::from(Line::from_points(Vec3::ZERO, v(1.0, 0.0, 0.0), 3));
        let chain =
            Volume::with_maps(VolumeKind::Transform(sample()), Some(rot_z()), Some(t)).unwrap();
        let k = Kernel::default();
        assert!(chain.is_curve_in_param_domain(&k, &line, true).unwrap());
        assert!(chain.is_curve_in_in_space_domain(&k, &line, true).unwrap());
        assert!(chain
            .is_line_in_param_domain(&k, Vec3::ZERO, v(1.0, 0.0, 0.0), true)
            .unwrap());
        let with_base = Volume::with_maps(
            VolumeKind::Transform(sample()),
            None,
            Some(Volume::new(VolumeKind::Base)),
        )
        .unwrap();
        assert!(!with_base
            .is_line_in_param_domain(&k, Vec3::ZERO, v(1.0, 0.0, 0.0), true)
            .unwrap());
        let bx = Extent3d::from_points(v(-1.0, -1.0, -1.0), v(1.0, 1.0, 1.0));
        let mut trim = Extent3d::new();
        chain
            .trim_param_bounding_box_simple(&bx, &mut trim)
            .unwrap();
        assert_eq!(trim, bx);
        let mut d = Discontinuities3d::new();
        d.set_unaligned();
        assert!(d.u.unaligned && d.min_continuity == ContinuityType::C0);
        assert!(!chain
            .has_discontinuities_simple(&k, Some(&mut d), true)
            .unwrap());
        assert_eq!(d, Discontinuities3d::default());
    }

    #[test]
    fn refresh_and_make_simple() {
        let mut a =
            Volume::with_maps(VolumeKind::Transform(sample()), Some(sample()), None).unwrap();
        let inv = *a.inv_orient_map().unwrap();
        let p = v(0.5, 0.25, -1.0);
        let q = inv
            .evaluate_simple(sample().evaluate_simple(p, 0).unwrap()[0], 0)
            .unwrap()[0];
        assert!(close(p, q));
        a.make_map_simple();
        assert!(a.orient_map().is_none() && a.inv_orient_map().is_none());
        assert!(a.refresh_inv_orient_map().is_err());
        // a singular orient map keeps its copy as the inverse
        let s = affine(
            Vec3::ZERO,
            v(1.0, 0.0, 0.0),
            v(1.0, 0.0, 0.0),
            v(0.0, 0.0, 1.0),
        );
        let b = Volume::with_maps(VolumeKind::Base, Some(s), None).unwrap();
        assert_eq!(b.inv_orient_map(), Some(&s));
    }

    #[test]
    fn owner() {
        let mut a = Volume::new(VolumeKind::Base);
        assert_eq!(a.owner(), None);
        let r = ObjectRef {
            type_code: 1,
            key: crate::geom::attribute::ObjectKey(7),
        };
        assert_eq!(a.set_owner(Some(r)), None);
        assert_eq!(a.set_owner(None), Some(r));
    }

    #[test]
    fn lifts_match_the_chain_rule_of_linear_maps() {
        // a linear outer map: only the first partials matter
        let d1 = [v(1.0, 2.0, 0.0), v(0.0, 1.0, 3.0), v(4.0, 0.0, 1.0)];
        let z6 = [Vec3::ZERO; 6];
        let z10 = [Vec3::ZERO; 10];
        let cs = v(0.5, -1.0, 2.0);
        let css = v(1.0, 0.0, -1.0);
        let csss = v(0.0, 2.0, 1.0);
        let lin = |c: Vec3| c.x * d1[0] + c.y * d1[1] + c.z * d1[2];
        assert!(close(lift_first_derivative(cs, d1), lin(cs)));
        assert!(close(lift_second_derivative([cs, css], d1, z6), lin(css)));
        assert!(close(
            lift_third_derivative([cs, css, csss], d1, z6, z10),
            lin(csss)
        ));
        let [du, dv] = lift_first_derivative_srf([cs, css], d1);
        assert!(close(du, lin(cs)) && close(dv, lin(css)));
        let r = lift_first_derivative_vol([cs, css, csss], d1);
        assert!(close(r[2], lin(csss)));
        // identity inner map: the outer partials come through
        let f1 = [v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0), v(0.0, 0.0, 1.0)];
        let d2 = [
            v(1.0, 0.0, 0.0),
            v(2.0, 0.0, 0.0),
            v(3.0, 0.0, 0.0),
            v(4.0, 0.0, 0.0),
            v(5.0, 0.0, 0.0),
            v(6.0, 0.0, 0.0),
        ];
        assert_eq!(lift_second_derivative_vol(f1, z6, d1, d2), d2);
        let s2 = lift_second_derivative_srf([f1[0], f1[1]], [Vec3::ZERO; 3], d1, d2);
        assert_eq!(s2, [d2[0], d2[1], d2[3]]);
        let d3: [Vec3; 10] = core::array::from_fn(|i| v(i as f64, 1.0, 0.0));
        let t = lift_third_derivative_vol(f1, z6, z10, d1, d2, d3);
        assert_eq!(t[0], d3[0]);
        assert_eq!(t[4], d3[4]);
        let s3 =
            lift_third_derivative_srf([f1[0], f1[1]], [Vec3::ZERO; 3], [Vec3::ZERO; 4], d1, d2, d3);
        assert_eq!(s3[0], d3[0]);
        assert_eq!(s3[3], d3[6]);
    }

    #[test]
    fn concat_with_identity_and_short_arrays() {
        let o = tv(Transform::IDENTITY);
        let first = o
            .orient(v(1.0, 2.0, 3.0), 2, [true; 3], true, true)
            .unwrap();
        let second = sample().evaluate_simple(first[0], 2).unwrap();
        let c = concat_evals(2, &first, &second).unwrap();
        assert_eq!(c[0], second[0]);
        assert_eq!(c[9], second[9]);
        assert_eq!(c[26], Vec3::UNDEF);
        assert!(concat_evals(2, &first[..5], &second).is_err());
        assert_eq!(concat_evals(0, &first, &second).unwrap(), vec![second[0]]);
    }

    #[test]
    fn find_pv_intersect() {
        let vol = tv(sample());
        let target = sample().evaluate_simple(v(0.5, 0.5, 0.5), 0).unwrap()[0];
        let mut e = FindPvIntersect::new(target, &vol, 1e-20);
        let mut f = [0.0; 3];
        let mut j = Matrix::new(3, 3);
        assert!(e.evaluate(&[0.5, 0.5, 0.5], &mut f, Some(&mut j)).unwrap());
        assert_eq!(f, [0.0; 3]);
        assert_eq!(j.at(0, 0).unwrap(), 2.0);
        assert!(!e.evaluate(&[0.0, 0.0, 0.0], &mut f, None).unwrap());
        assert!(e.evaluate(&[0.0, 0.0], &mut f, None).is_err());
        let flat = tv(affine(
            Vec3::ZERO,
            Vec3::ZERO,
            v(0.0, 1.0, 0.0),
            v(0.0, 0.0, 1.0),
        ));
        let mut e = FindPvIntersect::new(target, &flat, 1e-20);
        assert!(e.evaluate(&[0.0, 0.0, 0.0], &mut f, None).is_err());
    }

    fn b_spline() -> BSplineVolume {
        let mut n = crate::nurbs::spiral::allocate_nurb_volume([1; 3], [1; 3], [3; 3]).unwrap();
        for d in 0..3 {
            n.knots_mut(d).copy_from_slice(&[0.0, 0.0, 1.0, 1.0]);
        }
        for (i, c) in n.cpts_mut().iter_mut().enumerate() {
            let f = i as f64;
            *c = crate::nurbs::math::CPoint::new(f, f * f, 1.0 - f, 1.0);
        }
        BSplineVolume::new(n)
    }

    #[test]
    fn b_spline_overrides_and_inherited_base() {
        let k = &Kernel::default();
        // the B-spline volume's NLib overrides
        let bs = Volume::new(VolumeKind::BSpline(b_spline()));
        assert!(!bs.has_discontinuities_simple(k, None, true).unwrap());
        let mut d = DirectionDiscontinuities::none();
        assert!(bs
            .calculate_continuities_simple(k, VolumeParam::U, &mut d, false)
            .is_ok());
        assert!(!d.params.is_empty());
        assert!(bs.natural_param_domain().is_ok());
        assert!(bs.is_bounded().unwrap());
        assert!(bs
            .evaluate_simple(Vec3::ZERO, 0, &EvalOptions::default())
            .is_err());
        let copy = bs.copy(false).unwrap();
        assert!(bs.approx_eq(&bs).unwrap());
        assert!(!bs.approx_eq(&copy).unwrap());
        // inherited base behaviour still runs
        let mut twist = Volume::new(VolumeKind::Twist(TwistVolume::new()));
        assert!(!twist.has_discontinuities_simple(k, None, true).unwrap());
        let ax = Axis2Placement::new(v(1.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0));
        twist.transform(&ax, None).unwrap();
        assert!(twist.next_map().is_some());
    }

    #[test]
    fn orient_directional_derivs() {
        let vol = Volume::with_maps(VolumeKind::Base, Some(sample()), None).unwrap();
        let d = vol
            .orient_directional_derivs(Vec3::ZERO, v(0.0, 0.0, 2.0), 3, [true; 3])
            .unwrap();
        assert_eq!(d.len(), 4);
        assert!(close(d[1], sample().to_z_axis()));
        assert!(close(
            vol.orient_vector(Vec3::ZERO, v(0.0, 0.0, 0.0), [true; 3])
                .unwrap(),
            sample().to_z_axis()
        ));
        assert!(vol
            .orient_directional_derivs(Vec3::ZERO, v(1.0, 0.0, 0.0), 4, [true; 3])
            .is_err());
    }

    fn deriv_1d(pow: u32, order: u32, val: f64) -> f64 {
        if order > pow {
            return 0.0;
        }
        let mut factor = 1.0;
        for k in 0..order {
            factor *= f64::from(pow - k);
        }
        factor * det::powi(val, (pow - order) as i32)
    }

    fn poly_partial(terms: &[(u32, u32, u32, Vec3)], p: Point3, ox: u32, oy: u32, oz: u32) -> Vec3 {
        let mut acc = Vec3::ZERO;
        for &(px, py, pz, coeff) in terms {
            let s = deriv_1d(px, ox, p.x) * deriv_1d(py, oy, p.y) * deriv_1d(pz, oz, p.z);
            acc += s * coeff;
        }
        acc
    }

    fn poly_eval_vol(
        terms: &[(u32, u32, u32, Vec3)],
        p: Point3,
    ) -> (Point3, [Vec3; 3], [Vec3; 6], [Vec3; 10]) {
        let pos = poly_partial(terms, p, 0, 0, 0);
        let d1 = [
            poly_partial(terms, p, 1, 0, 0),
            poly_partial(terms, p, 0, 1, 0),
            poly_partial(terms, p, 0, 0, 1),
        ];
        let d2 = [
            poly_partial(terms, p, 2, 0, 0),
            poly_partial(terms, p, 1, 1, 0),
            poly_partial(terms, p, 1, 0, 1),
            poly_partial(terms, p, 0, 2, 0),
            poly_partial(terms, p, 0, 1, 1),
            poly_partial(terms, p, 0, 0, 2),
        ];
        let d3 = [
            poly_partial(terms, p, 3, 0, 0),
            poly_partial(terms, p, 2, 1, 0),
            poly_partial(terms, p, 2, 0, 1),
            poly_partial(terms, p, 1, 2, 0),
            poly_partial(terms, p, 1, 1, 1),
            poly_partial(terms, p, 1, 0, 2),
            poly_partial(terms, p, 0, 3, 0),
            poly_partial(terms, p, 0, 2, 1),
            poly_partial(terms, p, 0, 1, 2),
            poly_partial(terms, p, 0, 0, 3),
        ];
        (pos, d1, d2, d3)
    }

    fn wr45_outer_terms() -> [(u32, u32, u32, Vec3); 21] {
        [
            (0, 0, 0, v(0.2, -0.1, 0.3)),
            (1, 0, 0, v(0.8, -0.3, 0.5)),
            (0, 1, 0, v(-0.4, 1.1, 0.2)),
            (0, 0, 1, v(0.6, 0.4, -0.9)),
            (2, 0, 0, v(0.3, 0.2, -0.1)),
            (1, 1, 0, v(-0.5, 0.4, 0.3)),
            (1, 0, 1, v(0.7, -0.6, 0.2)),
            (0, 2, 0, v(0.2, -0.3, 0.5)),
            (0, 1, 1, v(0.4, 0.5, -0.4)),
            (0, 0, 2, v(-0.3, 0.6, 0.3)),
            (3, 0, 0, v(0.2, -0.1, 0.15)),
            (2, 1, 0, v(0.5, 0.3, -0.2)),
            // Distinct large x^2 z vs x z^2 coefficients so Dxxz != Dxzz.
            (2, 0, 1, v(4.0, -2.5, 1.5)),
            (1, 2, 0, v(-0.4, 0.6, 0.25)),
            (1, 1, 1, v(0.8, -0.5, 0.7)),
            (1, 0, 2, v(-3.5, 2.0, -1.5)),
            (0, 3, 0, v(0.15, 0.25, -0.2)),
            (0, 2, 1, v(-0.3, 0.4, 0.5)),
            (0, 1, 2, v(0.45, -0.35, 0.6)),
            (0, 0, 3, v(-0.2, 0.3, 0.25)),
            // Quartic coupling so 3rd partials vary spatially as well.
            (2, 0, 2, v(0.6, -0.4, 0.3)),
        ]
    }

    fn wr45_pack_eval3(pos: Point3, d1: [Vec3; 3], d2: [Vec3; 6], d3: [Vec3; 10]) -> [Vec3; 64] {
        let mut a = [Vec3::UNDEF; 64];
        let sv = |u: usize, vv: usize, w: usize| (u * 4 + vv) * 4 + w;
        a[0] = pos;
        for (slot, val) in [(1, 0, 0), (0, 1, 0), (0, 0, 1)].into_iter().zip(d1) {
            a[sv(slot.0, slot.1, slot.2)] = val;
        }
        for (slot, val) in [
            (2, 0, 0),
            (1, 1, 0),
            (1, 0, 1),
            (0, 2, 0),
            (0, 1, 1),
            (0, 0, 2),
        ]
        .into_iter()
        .zip(d2)
        {
            a[sv(slot.0, slot.1, slot.2)] = val;
        }
        for (slot, val) in [
            (3, 0, 0),
            (2, 1, 0),
            (2, 0, 1),
            (1, 2, 0),
            (1, 1, 1),
            (1, 0, 2),
            (0, 3, 0),
            (0, 2, 1),
            (0, 1, 2),
            (0, 0, 3),
        ]
        .into_iter()
        .zip(d3)
        {
            a[sv(slot.0, slot.1, slot.2)] = val;
        }
        a
    }

    #[test]
    fn wr45_lift_third_derivative_srf_matches_finite_differences() {
        let s_terms = [
            (0, 0, 0, v(0.1, -0.2, 0.3)),
            (1, 0, 0, v(1.2, 0.5, 0.9)),
            (0, 1, 0, v(0.7, 1.3, 0.8)),
            (2, 0, 0, v(0.3, -0.2, 0.25)),
            (1, 1, 0, v(0.4, 0.3, -0.2)),
            (0, 2, 0, v(0.25, 0.15, -0.3)),
            (3, 0, 0, v(0.05, -0.04, 0.06)),
            (2, 1, 0, v(0.1, -0.15, 0.2)),
            (1, 2, 0, v(-0.12, 0.18, 0.14)),
            (0, 3, 0, v(-0.03, 0.07, 0.04)),
        ];
        let d_terms = wr45_outer_terms();
        let eval_srf = |u: f64, t: f64| {
            let (s_pos, f1, f2, f3) = poly_eval_vol(&s_terms, v(u, t, 0.0));
            let s1 = [f1[0], f1[1]];
            let s2 = [f2[0], f2[1], f2[3]];
            let s3 = [f3[0], f3[1], f3[3], f3[6]];
            let (_, d1, d2, d3) = poly_eval_vol(&d_terms, s_pos);
            (s1, s2, s3, d1, d2, d3)
        };
        let (u, t) = (0.25, 0.35);
        let (s1, s2, s3, d1, d2, d3) = eval_srf(u, t);
        let exact = lift_third_derivative_srf(s1, s2, s3, d1, d2, d3);

        let h = 1e-6;
        let second_at = |uu: f64, tt: f64| {
            let (s1q, s2q, _, d1q, d2q, _) = eval_srf(uu, tt);
            lift_second_derivative_srf(s1q, s2q, d1q, d2q)
        };
        let s2_up = second_at(u + h, t);
        let s2_um = second_at(u - h, t);
        let s2_vp = second_at(u, t + h);
        let s2_vm = second_at(u, t - h);
        let fd = [
            (s2_up[0] - s2_um[0]) / (2.0 * h),
            (s2_vp[0] - s2_vm[0]) / (2.0 * h),
            (s2_up[2] - s2_um[2]) / (2.0 * h),
            (s2_vp[2] - s2_vm[2]) / (2.0 * h),
        ];
        for (i, (got, want)) in exact.into_iter().zip(fd).enumerate() {
            assert!(
                (got - want).length() < 1e-7,
                "srf slot {i}: exact={got:?} fd={want:?}"
            );
        }
        assert!(((s2_up[1] - s2_um[1]) / (2.0 * h) - exact[1]).length() < 1e-7);
        assert!(((s2_vp[1] - s2_vm[1]) / (2.0 * h) - exact[2]).length() < 1e-7);
    }

    #[test]
    fn wr45_lift_third_derivative_vol_matches_finite_differences() {
        let f_terms = [
            (0, 0, 0, v(0.1, -0.2, 0.3)),
            (1, 0, 0, v(1.2, 0.5, 0.9)),
            (0, 1, 0, v(0.7, 1.3, 0.8)),
            (0, 0, 1, v(1.5, -0.6, 1.4)),
            (2, 0, 0, v(0.3, -0.2, 0.25)),
            (1, 1, 0, v(0.4, 0.3, -0.2)),
            (1, 0, 1, v(-0.35, 0.45, 0.3)),
            (0, 2, 0, v(0.25, 0.15, -0.3)),
            (0, 1, 1, v(-0.2, -0.4, 0.35)),
            (0, 0, 2, v(0.45, 0.25, 0.2)),
            (2, 1, 0, v(0.1, -0.15, 0.2)),
            (1, 0, 2, v(-0.12, 0.18, -0.1)),
            (0, 1, 2, v(0.14, -0.1, 0.16)),
            (1, 1, 1, v(0.08, 0.12, -0.09)),
            (3, 0, 0, v(0.05, -0.04, 0.06)),
            (0, 3, 0, v(-0.03, 0.07, 0.04)),
            (0, 0, 3, v(0.06, 0.05, -0.05)),
        ];
        let d_terms = wr45_outer_terms();
        let p = v(0.2, 0.3, 0.25);
        let (f_pos, f1, f2, f3) = poly_eval_vol(&f_terms, p);
        let (d_pos, d1, d2, d3) = poly_eval_vol(&d_terms, f_pos);

        let exact = lift_third_derivative_vol(f1, f2, f3, d1, d2, d3);

        let h = 1e-6;
        let second_at = |q: Point3| {
            let (fq, f1q, f2q, _) = poly_eval_vol(&f_terms, q);
            let (_, d1q, d2q, _) = poly_eval_vol(&d_terms, fq);
            lift_second_derivative_vol(f1q, f2q, d1q, d2q)
        };
        let s2_up = second_at(v(p.x + h, p.y, p.z));
        let s2_um = second_at(v(p.x - h, p.y, p.z));
        let s2_vp = second_at(v(p.x, p.y + h, p.z));
        let s2_vm = second_at(v(p.x, p.y - h, p.z));
        let s2_wp = second_at(v(p.x, p.y, p.z + h));
        let s2_wm = second_at(v(p.x, p.y, p.z - h));
        // [Duuu, Duuv, Duuw, Duvv, Duvw, Duww, Dvvv, Dvvw, Dvww, Dwww]
        // from [Duu(0), Duv(1), Duw(2), Dvv(3), Dvw(4), Dww(5)].
        let fd = [
            (s2_up[0] - s2_um[0]) / (2.0 * h),
            (s2_vp[0] - s2_vm[0]) / (2.0 * h),
            (s2_wp[0] - s2_wm[0]) / (2.0 * h),
            (s2_up[3] - s2_um[3]) / (2.0 * h),
            (s2_wp[1] - s2_wm[1]) / (2.0 * h),
            (s2_up[5] - s2_um[5]) / (2.0 * h),
            (s2_vp[3] - s2_vm[3]) / (2.0 * h),
            (s2_wp[3] - s2_wm[3]) / (2.0 * h),
            (s2_vp[5] - s2_vm[5]) / (2.0 * h),
            (s2_wp[5] - s2_wm[5]) / (2.0 * h),
        ];
        for (i, (got, want)) in exact.into_iter().zip(fd).enumerate() {
            assert!(
                (got - want).length() < 1e-7,
                "vol slot {i}: exact={got:?} fd={want:?}"
            );
        }
        // Verify concat_evals on full (n+1)^3 arrays.
        let first = wr45_pack_eval3(f_pos, f1, f2, f3);
        let second = wr45_pack_eval3(d_pos, d1, d2, d3);
        let c_opt = concat_evals(3, &first, &second).unwrap();
        let sv = |u: usize, vv: usize, w: usize| (u * 4 + vv) * 4 + w;
        let order3_slots = [
            (3, 0, 0),
            (2, 1, 0),
            (2, 0, 1),
            (1, 2, 0),
            (1, 1, 1),
            (1, 0, 2),
            (0, 3, 0),
            (0, 2, 1),
            (0, 1, 2),
            (0, 0, 3),
        ];
        for ((u, vv, w), want_opt) in order3_slots.into_iter().zip(exact) {
            assert_eq!(c_opt[sv(u, vv, w)], want_opt);
        }
        assert_eq!(c_opt[sv(3, 3, 3)], Vec3::UNDEF);
    }

    #[test]
    fn wr45_compound_volume_and_srf_in_volume_end_to_end() {
        let k_def = Kernel::default();
        let opts_opt = EvalOptions::default();

        let make_next_bend = || {
            BendVolume::create(
                v(-10.0, -10.0, -10.0),
                v(0.3, -0.7, 0.9),
                v(0.8, 0.5, 0.2),
                1.8,
                1e-3,
            )
        };
        let mut twist_compound = TwistVolume::create(
            v(0.2, -0.1, 0.3),
            v(0.5, 0.8, 0.6),
            v(0.7, -0.5, 0.2),
            4.0,
            1e-3,
        );
        twist_compound.add_next_map(make_next_bend(), 2).unwrap();

        let mut bend_compound = BendVolume::create(
            v(-2.0, -1.5, -1.0),
            v(0.6, 0.8, 0.3),
            v(0.8, -0.5, 0.2),
            1.5,
            1e-3,
        );
        bend_compound.add_next_map(make_next_bend(), 2).unwrap();

        let mut unbend_compound = UnbendVolume::create(
            v(-0.2, 0.3, 0.1),
            v(0.4, -0.6, 0.8),
            v(0.7, 0.6, 0.1),
            2.0,
            1e-3,
        );
        unbend_compound.add_next_map(make_next_bend(), 2).unwrap();

        let oriented_xform_compound = Volume::with_maps(
            VolumeKind::Transform(sample()),
            Some(rot_z()),
            Some(make_next_bend()),
        )
        .unwrap();

        let h = 1e-6;
        let sv2 = |u: usize, vv: usize, w: usize| (u * 3 + vv) * 3 + w;
        let sv3 = |u: usize, vv: usize, w: usize| (u * 4 + vv) * 4 + w;
        let order3_slots = [
            (3, 0, 0),
            (2, 1, 0),
            (2, 0, 1),
            (1, 2, 0),
            (1, 1, 1),
            (1, 0, 2),
            (0, 3, 0),
            (0, 2, 1),
            (0, 1, 2),
            (0, 0, 3),
        ];
        let check_vol = |vol: &Volume, p: Point3, use_map: bool, label: &str| {
            let eval_at = |q: Point3, n: usize, o: &EvalOptions| -> Vec<Vec3> {
                if use_map {
                    vol.map(q, n, o).unwrap()
                } else {
                    vol.evaluate(q, n, o).unwrap()
                }
            };
            let d3_opt = eval_at(p, 3, &opts_opt);
            let d2_up = eval_at(v(p.x + h, p.y, p.z), 2, &opts_opt);
            let d2_um = eval_at(v(p.x - h, p.y, p.z), 2, &opts_opt);
            let d2_vp = eval_at(v(p.x, p.y + h, p.z), 2, &opts_opt);
            let d2_vm = eval_at(v(p.x, p.y - h, p.z), 2, &opts_opt);
            let d2_wp = eval_at(v(p.x, p.y, p.z + h), 2, &opts_opt);
            let d2_wm = eval_at(v(p.x, p.y, p.z - h), 2, &opts_opt);
            let fd = [
                (d2_up[sv2(2, 0, 0)] - d2_um[sv2(2, 0, 0)]) / (2.0 * h),
                (d2_vp[sv2(2, 0, 0)] - d2_vm[sv2(2, 0, 0)]) / (2.0 * h),
                (d2_wp[sv2(2, 0, 0)] - d2_wm[sv2(2, 0, 0)]) / (2.0 * h),
                (d2_up[sv2(0, 2, 0)] - d2_um[sv2(0, 2, 0)]) / (2.0 * h),
                (d2_wp[sv2(1, 1, 0)] - d2_wm[sv2(1, 1, 0)]) / (2.0 * h),
                (d2_up[sv2(0, 0, 2)] - d2_um[sv2(0, 0, 2)]) / (2.0 * h),
                (d2_vp[sv2(0, 2, 0)] - d2_vm[sv2(0, 2, 0)]) / (2.0 * h),
                (d2_wp[sv2(0, 2, 0)] - d2_wm[sv2(0, 2, 0)]) / (2.0 * h),
                (d2_vp[sv2(0, 0, 2)] - d2_vm[sv2(0, 0, 2)]) / (2.0 * h),
                (d2_wp[sv2(0, 0, 2)] - d2_wm[sv2(0, 0, 2)]) / (2.0 * h),
            ];
            for (i, ((u, vv, w), fd_i)) in order3_slots.into_iter().zip(fd).enumerate() {
                let got_opt = d3_opt[sv3(u, vv, w)];
                assert!(
                    (got_opt - fd_i).length() < 1e-7,
                    "{label} slot {i}: opt={got_opt:?} fd={fd_i:?}"
                );
            }
        };

        check_vol(&twist_compound, v(1.3, -0.8, 0.5), false, "twist_eval");
        check_vol(&bend_compound, v(1.9, 0.7, 0.4), false, "bend_eval");
        check_vol(&bend_compound, v(1.9, 0.7, 0.4), true, "bend_map");
        check_vol(&unbend_compound, v(1.8, 1.1, 0.4), false, "unbend_eval");
        check_vol(
            &oriented_xform_compound,
            v(0.6, -0.4, 0.8),
            false,
            "oriented_xform_eval",
        );

        // SrfInVolume: tilted Plane in single TwistVolume (isolating surface lift)
        // and in compounded volumes (both param-space and in-space), plus curved Sphere.
        let tilted_plane = Surface::from(Plane::new(
            v(0.4, -0.2, 0.3),
            v(2.0, 2.0, 1.0),
            v(1.0, -2.0, 2.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-10.0, -10.0, 10.0, 10.0),
        ));
        let single_twist = TwistVolume::create(
            v(0.1, -0.2, 0.3),
            v(0.4, 0.5, 0.8),
            v(0.8, -0.5, 0.1),
            3.0,
            1e-3,
        );
        let flags = EvaluateFlags {
            only_upper_half: true,
            ..EvaluateFlags::default()
        };
        let check_siv = |siv: &SrfInVolume, uv: Point2, hu_step: f64, hv_step: f64, label: &str| {
            let d3_opt = siv.evaluate(&k_def, uv, 3, 3, flags).unwrap();
            let s2_up = siv
                .evaluate(&k_def, Point2::new(uv.x + hu_step, uv.y), 2, 2, flags)
                .unwrap();
            let s2_um = siv
                .evaluate(&k_def, Point2::new(uv.x - hu_step, uv.y), 2, 2, flags)
                .unwrap();
            let s2_vp = siv
                .evaluate(&k_def, Point2::new(uv.x, uv.y + hv_step), 2, 2, flags)
                .unwrap();
            let s2_vm = siv
                .evaluate(&k_def, Point2::new(uv.x, uv.y - hv_step), 2, 2, flags)
                .unwrap();
            let fd = [
                (s2_up[2][0] - s2_um[2][0]) / (2.0 * hu_step),
                (s2_vp[2][0] - s2_vm[2][0]) / (2.0 * hv_step),
                (s2_up[0][2] - s2_um[0][2]) / (2.0 * hu_step),
                (s2_vp[0][2] - s2_vm[0][2]) / (2.0 * hv_step),
            ];
            let got_opt = [d3_opt[3][0], d3_opt[2][1], d3_opt[1][2], d3_opt[0][3]];
            for (i, (opt_i, fd_i)) in got_opt.into_iter().zip(fd).enumerate() {
                let tol = 1e-6 * (1.0 + fd_i.length());
                assert!(
                    (opt_i - fd_i).length() <= tol,
                    "{label} srf3[{i}]: opt={opt_i:?} fd={fd_i:?}"
                );
            }
        };

        let siv_single =
            SrfInVolume::new(&k_def, tilted_plane.clone(), true, single_twist, 0, 0).unwrap();
        check_siv(
            &siv_single,
            Point2::new(0.3, 0.5),
            h,
            h,
            "plane_single_twist",
        );

        let siv_compound_param = SrfInVolume::new(
            &k_def,
            tilted_plane.clone(),
            true,
            twist_compound.clone(),
            0,
            0,
        )
        .unwrap();
        check_siv(
            &siv_compound_param,
            Point2::new(0.3, 0.5),
            h,
            h,
            "plane_twist_compound",
        );

        let siv_compound_inspace =
            SrfInVolume::new(&k_def, tilted_plane, false, bend_compound, 0, 0).unwrap();
        check_siv(
            &siv_compound_inspace,
            Point2::new(0.3, 0.5),
            h,
            h,
            "plane_bend_compound_inspace",
        );

        let sphere_frame =
            Axis2Placement::new(v(0.4, -0.2, 0.3), v(2.0, 2.0, 1.0), v(1.0, -2.0, 2.0));
        let sphere_srf =
            Surface::from(Sphere::create_canonical(&k_def, &sphere_frame, 1.5).unwrap());
        let dom = sphere_srf.natural_uv_domain_with_nurb(&k_def).unwrap();
        let (lo, hi) = (dom.min(), dom.max());
        let uv_s = Point2::new(lo.x + 0.37 * (hi.x - lo.x), lo.y + 0.41 * (hi.y - lo.y));
        let siv_sphere =
            SrfInVolume::new(&k_def, sphere_srf, true, twist_compound.clone(), 0, 0).unwrap();
        check_siv(
            &siv_sphere,
            uv_s,
            1e-6 * (hi.x - lo.x),
            1e-6 * (hi.y - lo.y),
            "sphere_twist_compound",
        );

        // CrvInVolume over the compounded volume also receives exact 3rd derivatives.
        let seg = Curve::from(
            Line::create_line_segment(3, v(0.4, -0.3, 0.2), v(1.5, 0.6, 1.1), None).unwrap(),
        );
        let civ = CrvInVolume::new(seg, true, twist_compound, 0, 0).unwrap();
        let t_param = 0.4;
        let c3_opt = civ.evaluate(&k_def, t_param, 3, true, false).unwrap();
        let c2_p = civ.evaluate(&k_def, t_param + h, 2, true, false).unwrap()[2];
        let c2_m = civ.evaluate(&k_def, t_param - h, 2, true, false).unwrap()[2];
        let c_fd3 = (c2_p - c2_m) / (2.0 * h);
        assert!((c3_opt[3] - c_fd3).length() < 1e-6 * (1.0 + c_fd3.length()));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
