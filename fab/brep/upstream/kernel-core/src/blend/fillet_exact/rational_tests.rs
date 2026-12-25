
    use super::*;
    use crate::blend::fillet_exact::class::{classify_supports, ClassInputs};
    use crate::curve::curve::CurveKind;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::surface::cone::Cone;
    use crate::surface::procedural_blend::convert::{exact_rebuild, exact_to_record};
    use crate::surface::procedural_blend::exact::{ExactClass, ExactRound};
    

    /// Balancing a round's segment weights (#23831) keeps the round: each row of each
    /// segment, reparametrised by the segment's factor, gives the same points, and the
    /// weight range shrinks from one past the limit to near 1.
    #[test]
    fn balanced_segment_weights_keep_the_round_and_shrink_the_range() {
        let (deg, nv, nseg) = (2usize, 2usize, 2usize);
        // two quadratic segments sharing their joint; weights swinging 1 -> 1e5
        let points = [0.0, 1.0, 3.0, 4.0, 7.0];
        let rows = [[1.0, 3e2, 1e5, 1e3, 1e1], [2.0, 6e2, 2e5, 2e3, 2e1]];
        let mut wts = vec![0.0; (nseg * deg + 1) * nv];
        for lu in 0..=nseg * deg {
            for (j, row) in rows.iter().enumerate() {
                wts[lu * nv + j] = row[lu];
            }
        }
        let original = wts.clone();
        let factors = balance_segment_weights(&mut wts, nseg, deg, nv);
        let value = |w: &[f64], kk: usize, j: usize, t: f64| {
            let b = [(1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t];
            let (mut num, mut den) = (0.0, 0.0);
            for (i, bi) in b.iter().enumerate() {
                let lu = kk * deg + i;
                num += points[lu] * w[lu * nv + j] * bi;
                den += w[lu * nv + j] * bi;
            }
            num / den
        };
        for (kk, &c) in factors.iter().enumerate() {
            for j in 0..nv {
                for a in 0..=8 {
                    let t = f64::from(a) / 8.0;
                    let s = c * t / ((1.0 - t) + c * t);
                    let (now, before) = (value(&wts, kk, j, t), value(&original, kk, j, s));
                    assert!(
                        (now - before).abs() < 1e-9,
                        "segment {kk} row {j} t {t}: {now} vs {before}"
                    );
                }
            }
        }
        let range = |w: &[f64]| {
            w.iter().fold(0.0_f64, |m, &x| m.max(x)) / w.iter().fold(f64::MAX, |m, &x| m.min(x))
        };
        assert!(range(&original) > 1e4);
        assert!(range(&wts) < 1e2, "{}", range(&wts));
    }

    /// A homogeneous quartic segment as the canonical curve the identity checker reads.
    fn segment_curve(segment: &Segment) -> BSplineCurve {
        let [mx, my, mz] = &segment.m.a;
        let points: Vec<_> = segment
            .w
            .iter()
            .enumerate()
            .map(|(j, &weight)| Point3::new(mx[j], my[j], mz[j]) / weight)
            .collect();
        let maximum = segment.w.iter().copied().fold(0.0_f64, f64::max);
        let weights: Vec<_> = segment.w.iter().map(|w| w / maximum).collect();
        BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: 4,
            control_points: &points,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[5, 5],
            knots: &[0.0, 1.0],
            knot_type: KnotType::PiecewiseBezierKnots,
            weights: Some(&weights),
            trim: None,
        })
        .unwrap()
    }

    #[test]
    fn bernstein_products_and_halves() {
        // (1 - t + 2t) = 1 + t ; squared = 1 + 2t + t^2 -> Bernstein [1, 2, 4]
        let p = vec![1.0, 2.0];
        let q = mul(&p, &p);
        assert_eq!(q, vec![1.0, 2.0, 4.0]);
        assert!((eval(&q, 0.5) - 2.25).abs() < 1e-15);
        let (l, r) = split(&q);
        assert!((eval(&l, 1.0) - 2.25).abs() < 1e-15);
        assert!((eval(&r, 0.0) - 2.25).abs() < 1e-15);
        assert!((eval(&l, 0.5) - eval(&q, 0.25)).abs() < 1e-15);
        let e = elevate(&q, 4);
        assert!((eval(&e, 0.3) - eval(&q, 0.3)).abs() < 1e-15);
        assert_eq!(add(&p, &konst(1.0), 1.0), vec![2.0, 3.0]);
    }

    #[test]
    fn a_tilted_cylinder_cut_by_a_plane_is_an_ellipse_its_segments_on_it() {
        for tau in [0.0_f64, f64::EPSILON, 0.5] {
            let q = BlendQuadric {
                kind: QuadricKind::Cylinder,
                point: Point3::ZERO,
                dir: Vec3::new(0.0, -det::sin(tau), det::cos(tau)),
                radius: 4.0,
                angle: 0.0,
                side: 1.0,
                tube: 0.0,
            };
            let kc =
                plane_section(Point3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 1.0), &q).unwrap();
            assert_eq!(kc.kind, ConicKind::Ellipse);
            for i in 0..8 {
                let t = f64::from(i);
                let s = conic_segment(&kc, t, t + 0.7);
                for j in 0..=10 {
                    let x =
                        v_eval(&s.m, f64::from(j) / 10.0) * (1.0 / eval(&s.w, f64::from(j) / 10.0));
                    assert!((x.z - 1.0).abs() < 1e-13);
                    assert!(q.distance(x).abs() < 1e-13, "{}", q.distance(x));
                }
                let p = conic_point(&kc, t);
                assert!((conic_param(&kc, p) - det::atan2(det::sin(t), det::cos(t))).abs() < 1e-12);
            }
        }
    }

    /// A shallow revolved cone cut by a plane has a hyperbolic round. Its exact
    /// certificate must survive rebuilding the supports from their rational forms.
    #[test]
    fn a_shallow_cone_round_keeps_its_certificate_through_its_record() {
        shallow_cone_round_at(&Axis2Placement::default(), false);
    }

    /// A quarter turn: the placement's axes are exact in floating point, so the plane
    /// parallel to the cone's axis stays exactly parallel to it.
    #[test]
    fn a_rotated_shallow_cone_round_keeps_its_certificate_through_its_record() {
        shallow_cone_round_at(
            &Axis2Placement::new(
                Point3::ZERO,
                Vec3::new(0.0, 0.0, -1.0),
                Vec3::new(0.0, 1.0, 0.0),
            ),
            false,
        );
    }

    /// The 3-4-5 rotation has axes that are not floats, and the cone's apex is 19200 from
    /// its section: the hyperbola's centre is then known to 4e-12 along the plane's normal,
    /// and the exact check of the spine against the plane's offset (about 2e-13 here) refuses
    /// it. The round is refused, never built off its faces.
    #[test]
    fn a_shallow_cone_round_in_a_rotation_of_inexact_axes_is_refused() {
        shallow_cone_round_at(
            &Axis2Placement::new(
                Point3::ZERO,
                Vec3::new(3.0 / 5.0, 0.0, -4.0 / 5.0),
                Vec3::new(0.0, 1.0, 0.0),
            ),
            true,
        );
    }

    #[test]
    fn a_shallow_cone_round_whose_placement_is_a_nanoradian_off_keeps_its_certificate() {
        shallow_cone_round_at(
            &Axis2Placement::new(
                Point3::new(60.0, 0.0, 0.0),
                Vec3::new(-1.0, 1e-9, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            ),
            false,
        );
    }

    fn shallow_cone_round_at(placement: &Axis2Placement, refused: bool) {
        use crate::surface::plane::Plane;

        let k = Kernel::default();
        let radius = 0.4;
        let slope = 1.0_f64 / 320.0;
        let cone = Surface::from(
            Cone::create_canonical_with_semi_angle(
                &k,
                placement,
                60.0,
                det::atan(slope).to_degrees(),
                Some(6.0),
                false,
                false,
            )
            .unwrap(),
        );
        let cone_uv = cone.natural_uv_domain_with_nurb(&k).unwrap().mid();
        let quadric = BlendQuadric::from_surface(&k, &cone, cone_uv, 1e-5).unwrap();
        let generator = BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: 1,
            control_points: &[
                placement.transform_point(Point3::new(60.0, 0.0, 0.0)),
                placement.transform_point(Point3::new(60.0 + 6.0 * slope, 0.0, 6.0)),
            ],
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[2, 2],
            knots: &[0.0, 1.0],
            knot_type: KnotType::PiecewiseBezierKnots,
            weights: None,
            trim: None,
        })
        .unwrap();
        assert!(
            crate::surface::implicit::curve_on_quadrics(&generator, &[quadric.implicit(); 2],)
                .unwrap(),
            "the exact generator lies on its cone's implicit equation"
        );
        let plane = Surface::from(
            Plane::create_canonical(&Axis2Placement::new(
                placement.transform_point(Point3::ZERO),
                placement.transform_vector(Vec3::new(0.0, 1.0, 0.0)),
                placement.transform_vector(Vec3::new(0.0, 0.0, 1.0)),
            ))
            .unwrap(),
        );
        let inputs = ClassInputs {
            uv: [
                plane.natural_uv_domain_with_nurb(&k).unwrap().mid(),
                cone.natural_uv_domain_with_nurb(&k).unwrap().mid(),
            ],
            offsets: [-radius, -radius],
            centre: placement.transform_point(Point3::new(-0.4, 59.6, 0.0)),
            tol: 1e-5,
            ball_on_collapsed: false,
            radii_can_change: false,
        };
        let blend = classify_supports(&k, [&plane, &cone], &inputs).unwrap();
        assert_eq!(blend.spine, BlendSpine::Conic);
        let mut conic = plane_section(blend.point, blend.dir, &blend.offsets[1]).unwrap();
        assert_eq!(conic.kind, ConicKind::Hyperbola);
        if (inputs.centre - conic.c).dot(conic.a1) < 0.0 {
            conic.branch = -1.0;
        }
        let t = conic_param(&conic, inputs.centre);
        let parts = rational_spine_parts(
            &k,
            &blend,
            vec![
                conic_segment(&conic, t - 0.0001, t),
                conic_segment(&conic, t, t + 0.0001),
            ],
            true,
            inputs.tol,
        )
        .unwrap();
        let CurveKind::BSpline(leader) = parts.center_line.as_ref().unwrap().kind() else {
            panic!("the conic leader is a rational quadratic");
        };
        let round = ExactRound::create(
            &k,
            ExactClass::Conic,
            [&plane, &cone],
            radius,
            Some(leader),
            inputs,
        )
        .unwrap();
        let mut net = parts.surface;
        let certified = round.recertify(&k, &net);
        if refused {
            let error = certified.unwrap_err();
            assert!(
                matches!(
                    error,
                    SolidError::InvalidInput { reason, .. }
                        if reason == "the spine is off the faces' offsets"
                ),
                "{error:?}"
            );
            return;
        }
        assert_eq!(certified.unwrap(), 0.0);
        net.set_exact_round(Some(round));
        let record = exact_to_record(&k, &net).unwrap();
        let rebuilt = exact_rebuild(&k, &record).unwrap();
        assert_eq!(
            rebuilt.procedural_blend().unwrap().recertify(&k).unwrap(),
            0.0
        );
        let mut off = record;
        let leader = off.leader.as_mut().unwrap();
        let normal = placement.x_axis();
        for (p, w) in leader
            .points
            .iter_mut()
            .zip(leader.weights.as_ref().unwrap())
        {
            p[0] += 0.001 * normal.x * w;
            p[1] += 0.001 * normal.y * w;
            p[2] += 0.001 * normal.z * w;
        }
        let error = exact_rebuild(&k, &off).unwrap_err();
        assert!(
            matches!(
                error,
                SolidError::InvalidInput { reason, .. }
                    if reason == "the spine is off the faces' offsets"
            ),
            "a spine off its plane is refused as off the offsets: {error:?}"
        );
    }

    /// A parabola stays a parabola when the plane's origin slides along the plane: a 45 degree
    /// cone about Z with its apex at the origin, cut by a plane parallel to a generator.
    #[test]
    fn a_parabola_is_found_wherever_the_planes_origin_lies_in_the_plane() {
        let cone = BlendQuadric {
            kind: QuadricKind::Cone,
            point: Point3::ZERO,
            dir: Vec3::new(0.0, 0.0, 1.0),
            radius: 0.0,
            angle: PI / 4.0,
            side: 1.0,
            tube: 0.0,
        };
        let normal = Vec3::new(1.0, 0.0, 1.0).unitize().unwrap();
        let near = det::powi(2.0_f64, -26);
        for slide in [0.0, 65536.0] {
            let conic = plane_section(Point3::new(near, slide, near), normal, &cone).unwrap();
            assert_eq!(conic.kind, ConicKind::Parabola, "origin slid by {slide}");
        }
    }

    /// #25714: a shallow cone (e.g. a 1.5° drafted cylinder whose apex lies ~2000 mm away) cut by
    /// a plane parallel to a generator (same 1.5° draft angle) produces a parabola whose NURBS
    /// segment near the part must pass `curve_on_quadrics` despite sub-ULP rounding in `l1`.
    #[test]
    fn a_shallow_cone_parabola_stays_on_the_cones_implicit_near_the_plane_origin() {
        use crate::surface::implicit::curve_on_quadrics;
        for deg in [1.5_f64, 0.5_f64] {
            let alpha = deg.to_radians();
            // Perturb the cone half-angle by 1 ULP, as `atan(tan(alpha))` round-trip does.
            let cone_angle = alpha + 1.5e-16;
            let apex_y = 55.0 / det::tan(cone_angle);
            let cone = BlendQuadric {
                kind: QuadricKind::Cone,
                point: Point3::new(0.0, apex_y, 0.0),
                dir: Vec3::new(0.0, -1.0, 0.0),
                radius: 0.0,
                angle: cone_angle,
                side: 1.0,
                tube: 0.0,
            };
            let plane_normal = Vec3::new(det::cos(alpha), det::sin(alpha), 0.0)
                .unitize()
                .unwrap();
            let plane_point = Point3::new(25.0, 0.0, 40.0);
            let plane_q = BlendQuadric {
                kind: QuadricKind::Plane,
                point: plane_point,
                dir: plane_normal,
                radius: 0.0,
                angle: 0.0,
                side: 1.0,
                tube: 0.0,
            };
            let conic = plane_section(plane_point, plane_normal, &cone).unwrap();
            assert_eq!(conic.kind, ConicKind::Parabola, "deg={deg}");
            let t0 = conic_param(&conic, plane_point);
            let seg = conic_segment(&conic, t0 - 2.0, t0 + 2.0);
            let [m0, m1, m2] = &seg.m.a;
            let cps: Vec<Point3> = (0..=2)
                .map(|i| {
                    let w = at(&seg.w, i);
                    Point3::new(at(m0, i) / w, at(m1, i) / w, at(m2, i) / w)
                })
                .collect();
            let spine = BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 2,
                control_points: &cps,
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[3, 3],
                knots: &[0.0, 1.0],
                knot_type: KnotType::PiecewiseBezierKnots,
                weights: Some(&seg.w),
                trim: None,
            })
            .unwrap();
            assert!(
                curve_on_quadrics(&spine, &[plane_q.implicit(), cone.implicit()]).unwrap(),
                "parabola spine off shallow {deg}° cone offset"
            );

            // Moving the plane's stored origin far from the traced section along either
            // in-plane axis must leave `plane_section_near` on both quadrics.
            let in_plane_v = Vec3::new(-det::sin(alpha), det::cos(alpha), 0.0)
                .unitize()
                .unwrap();
            let in_plane_u = plane_normal.cross(in_plane_v).unitize().unwrap();
            for &(su, sv) in &[
                (100_000.0_f64, 0.0),
                (0.0, 100_000.0),
                (-100_000.0, -100_000.0),
            ] {
                let far_point = plane_point + in_plane_u * su + in_plane_v * sv;
                let far_conic =
                    plane_section_near(far_point, plane_normal, &cone, plane_point).unwrap();
                assert_eq!(far_conic.kind, ConicKind::Parabola);
                let ft0 = conic_param(&far_conic, plane_point);
                let fseg = conic_segment(&far_conic, ft0 - 2.0, ft0 + 2.0);
                let [fm0, fm1, fm2] = &fseg.m.a;
                let fcps: Vec<Point3> = (0..=2)
                    .map(|i| {
                        let w = at(&fseg.w, i);
                        Point3::new(at(fm0, i) / w, at(fm1, i) / w, at(fm2, i) / w)
                    })
                    .collect();
                let far_spine = BSplineCurve::create_canonical(&CanonicalData {
                    dim: 3,
                    degree: 2,
                    control_points: &fcps,
                    form: BSplineCurveForm::Unspecified,
                    knot_multiplicities: &[3, 3],
                    knots: &[0.0, 1.0],
                    knot_type: KnotType::PiecewiseBezierKnots,
                    weights: Some(&fseg.w),
                    trim: None,
                })
                .unwrap();
                assert!(
                    curve_on_quadrics(&far_spine, &[plane_q.implicit(), cone.implicit()]).unwrap(),
                    "parabola spine off shallow {deg}° cone with plane origin shifted ({su}, {sv})"
                );
            }
        }
    }

    /// A plane square to the axis up to rounding cuts a circle, whichever way the rounding
    /// goes: the frame of the section is not read from the rounding of `n x axis` (the 3-4-5
    /// axis, a few ulps off the plane's normal in each coordinate, and 1e-14 off).
    #[test]
    fn a_plane_square_to_the_axis_up_to_rounding_cuts_a_circle() {
        let normal = Vec3::new(0.6, 0.0, 0.8);
        let u = f64::EPSILON;
        let steps = [
            (0.0, 0.0),
            (u, 0.0),
            (-u, 0.0),
            (0.0, u),
            (0.0, -u),
            (u, -u),
            (-u, u),
            (3.0 * u, 2.0 * u),
            (1e-14, -1e-14),
        ];
        for (dx, dz) in steps {
            let dir = Vec3::new(0.6 + dx, 0.0, 0.8 + dz);
            let plane_point = Point3::ZERO + normal * 5.0;
            let cylinder = BlendQuadric {
                kind: QuadricKind::Cylinder,
                point: Point3::ZERO,
                dir,
                radius: 4.0,
                angle: 0.0,
                side: 1.0,
                tube: 0.0,
            };
            let cone = BlendQuadric {
                kind: QuadricKind::Cone,
                point: Point3::ZERO,
                dir,
                radius: 0.0,
                angle: 0.3,
                side: 1.0,
                tube: 0.0,
            };
            for (q, radius) in [(cylinder, 4.0), (cone, 5.0 * det::tan(0.3_f64))] {
                let kc = plane_section(plane_point, normal, &q).unwrap();
                assert_eq!(kc.kind, ConicKind::Ellipse, "{dx:e} {dz:e}");
                assert!((kc.a1.length() - radius).abs() < 1e-9, "{dx:e} {dz:e}");
                assert!((kc.a2.length() - radius).abs() < 1e-9, "{dx:e} {dz:e}");
                assert!(kc.a1.dot(kc.a2).abs() < 1e-9, "{dx:e} {dz:e}");
                assert!((kc.c - plane_point).length() < 1e-9, "{dx:e} {dz:e}");
                for i in 0..8 {
                    let p = conic_point(&kc, f64::from(i));
                    assert!((p - plane_point).dot(normal).abs() < 1e-12, "{dx:e} {dz:e}");
                    assert!(
                        ((p - plane_point).length() - radius).abs() < 1e-9,
                        "{dx:e} {dz:e}"
                    );
                }
            }
        }
    }

    /// A point of a tilted convex cylinder, far along the axis from the plane of the spine
    /// ellipse, reads at the spine parameter of the ball's centre for that point: the same
    /// angle round the axis where the ball is smaller than the cylinder's radius, half a turn
    /// on where it is larger and the offset lies past the axis (#18824).
    #[test]
    fn a_point_of_the_face_reads_where_its_balls_centre_lies_on_the_spine_ellipse() {
        let tau = 0.7f64;
        let axis = Vec3::new(0.0, det::sin(tau), det::cos(tau));
        let e1 = Vec3::new(1.0, 0.0, 0.0);
        let e2 = axis.cross(e1);
        let face = BlendQuadric {
            kind: QuadricKind::Cylinder,
            point: Point3::ZERO,
            dir: axis,
            radius: 1.0,
            angle: 0.0,
            side: 1.0,
            tube: 0.0,
        };
        let normal = Vec3::new(0.0, 1.0, 0.0);
        for ball in [0.3, 0.966, 1.4] {
            let q = face.offset(-ball, 1e-12);
            assert_eq!(q.side < 0.0, ball > 1.0);
            let at = Point3::new(0.0, 0.5, 0.0);
            let kc = plane_section(at, normal, &q).unwrap();
            assert_eq!(kc.kind, ConicKind::Ellipse);
            for i in 0..12 {
                let phi = 0.3 + 0.5 * f64::from(i);
                let radial = e1 * det::cos(phi) + e2 * det::sin(phi);
                // a point of the face 3 along the axis from the plane, and its ball's centre
                // moved along the axis onto the plane
                let x = axis * 3.0 + radial;
                let centre = x - radial * ball;
                let on_plane = centre - axis * ((centre - at).dot(normal) / axis.dot(normal));
                let truth = conic_param(&kc, on_plane);
                let read = ellipse_param_about_axis(&kc, at, normal, &q, &face, x).unwrap();
                let off = det::sin(read - truth).abs() + (1.0 - det::cos(read - truth));
                assert!(
                    off < 1e-12,
                    "ball {ball} phi {phi}: read {read} truth {truth}"
                );
            }
        }
    }

    /// A point the axis reading cannot place is refused as the caller's input, with status
    /// `SM_ERR`, not read about the conic's centre: one on the axis (the half-line from the
    /// axis has no direction) and one read against a cylinder whose axis crosses the plane
    /// outside the conic (the half-line misses it, or crosses it behind the axis).
    #[test]
    fn a_point_the_axis_reading_cannot_place_is_refused() {
        let face = BlendQuadric {
            kind: QuadricKind::Cylinder,
            point: Point3::ZERO,
            dir: Vec3::new(0.0, 0.6, 0.8),
            radius: 1.0,
            angle: 0.0,
            side: 1.0,
            tube: 0.0,
        };
        let q = face.offset(-0.3, 1e-12);
        let (at, normal) = (Point3::new(0.0, 0.5, 0.0), Vec3::new(0.0, 1.0, 0.0));
        let kc = plane_section(at, normal, &q).unwrap();
        // the refusal's numbers: (length, discriminant, crossing)
        let refused = |r: Result<f64>| -> (f64, f64, Option<f64>) {
            let e = r.unwrap_err();
            assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput, "{e:?}");
            assert_eq!(e.sm_status(), Some(crate::error::SM_ERR), "{e:?}");
            match e.blend_failure() {
                Some(BlendFailure::ExactBlendAxisCannotPlaceEdge {
                    length,
                    discriminant,
                    crossing,
                }) => (*length, *discriminant, *crossing),
                other => panic!("{other:?}"),
            }
        };
        // on the axis, 3 along it from the origin: no direction, no crossing computed
        let (length, _, crossing) = refused(ellipse_param_about_axis(
            &kc,
            at,
            normal,
            &q,
            &face,
            face.dir * 3.0,
        ));
        assert!(length <= EFF_ZERO, "{length}");
        assert_eq!(crossing, None);
        // a cylinder 10 off to the side: its axis crosses the plane outside the conic; a
        // point further out reads along a half-line pointing away from the conic (its line
        // crosses the conic behind the axis), and one off sideways along a half-line that
        // passes the conic by
        let mut far = q;
        far.point = Point3::new(10.0, 0.0, 0.0);
        let read = |x: Point3| {
            refused(ellipse_param_about_axis(
                &kc,
                at,
                normal,
                &far,
                &face,
                x + face.dir * 3.0,
            ))
        };
        let (_, discriminant, crossing) = read(Point3::new(12.0, 0.0, 0.0));
        assert!(discriminant >= 0.0, "{discriminant}");
        assert!(crossing.is_some_and(|mu| mu <= 0.0), "{crossing:?}");
        let (_, discriminant, crossing) = read(Point3::new(10.0, 0.0, 5.0));
        assert!(discriminant < 0.0, "{discriminant}");
        assert_eq!(crossing, None);
    }

    /// A plane that meets the quadric in no conic says how it fails, with status `SM_ERR`.
    #[test]
    fn planes_missing_a_sphere_or_an_axial_cylinder_report_empty_sections() {
        let quadric = |kind: QuadricKind| BlendQuadric {
            kind,
            point: Point3::ZERO,
            dir: Vec3::new(0.0, 0.0, 1.0),
            radius: 4.0,
            angle: 0.0,
            side: 1.0,
            tube: 0.0,
        };
        let missed = plane_section(
            Point3::new(0.0, 0.0, 10.0),
            Vec3::new(0.0, 0.0, 1.0),
            &quadric(QuadricKind::Sphere),
        )
        .unwrap_err();
        assert_eq!(
            missed.blend_failure(),
            Some(&BlendFailure::SectionNotConic {
                reason: SectionShape::Empty,
                quadratic_scale: 1.0,
                discriminant: None,
                centered_value: Some(84.0),
            })
        );
        assert_eq!(missed.sm_status(), Some(crate::error::SM_ERR));
        // a plane along the cylinder's axis, outside it
        let missed_cylinder = plane_section(
            Point3::new(10.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            &quadric(QuadricKind::Cylinder),
        )
        .unwrap_err();
        // y^2 + 84 = 0 has discriminant -336: this is empty, not lines.
        assert_eq!(
            missed_cylinder.blend_failure(),
            Some(&BlendFailure::SectionNotConic {
                reason: SectionShape::Empty,
                quadratic_scale: 1.0,
                discriminant: Some(-336.0),
                centered_value: None,
            })
        );
        assert_eq!(missed_cylinder.sm_status(), Some(crate::error::SM_ERR));
    }

    /// Closed forms distinguish unsupported sections, real lines, and a tangent point.
    #[test]
    fn unusable_sections_distinguish_lines_a_point_and_no_quadratic_form() {
        let sphere = BlendQuadric {
            kind: QuadricKind::Sphere,
            point: Point3::ZERO,
            dir: Vec3::Z,
            radius: 4.0,
            ..BlendQuadric::default()
        };
        let cylinder = BlendQuadric {
            kind: QuadricKind::Cylinder,
            ..sphere
        };
        let cone = BlendQuadric {
            kind: QuadricKind::Cone,
            angle: PI / 4.0,
            ..sphere
        };
        let plane = BlendQuadric {
            kind: QuadricKind::Plane,
            ..sphere
        };
        for (q, point, normal, reason, discriminant, centered_value) in [
            // y^2 - 16 = 0 gives two axial lines, discriminant 64.
            (
                cylinder,
                Point3::ZERO,
                Vec3::X,
                SectionShape::Lines,
                Some(64.0),
                None,
            ),
            // y^2 = 0 gives the cylinder's one tangent line.
            (
                cylinder,
                Vec3::X * 4.0,
                Vec3::X,
                SectionShape::Lines,
                Some(0.0),
                None,
            ),
            // x^2 + y^2 = 0 at the sphere's north pole is a point.
            (
                sphere,
                Vec3::Z * 4.0,
                Vec3::Z,
                SectionShape::Point,
                None,
                Some(0.0),
            ),
            (
                plane,
                Point3::ZERO,
                Vec3::Z,
                SectionShape::NoQuadraticForm,
                None,
                None,
            ),
            // A cone through its apex cut by an axial plane is two lines, not a point.
            (
                cone,
                Point3::ZERO,
                Vec3::X,
                SectionShape::Lines,
                None,
                Some(0.0),
            ),
        ] {
            let result = plane_section(point, normal, &q);
            assert!(result.is_err());
            if let Err(e) = result {
                assert!(
                    matches!(
                        e.blend_failure(),
                        Some(BlendFailure::SectionNotConic {
                            reason: actual,
                            discriminant: actual_discriminant,
                            centered_value: actual_centered,
                            ..
                        }) if *actual == reason && *actual_discriminant == discriminant
                            && *actual_centered == centered_value
                    ),
                    "{e:?}"
                );
                assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));
            }
        }
    }

    /// The three tangent-cone stops stay failures, but no longer share an isolated-node phrase.
    #[test]
    fn nodal_tangent_cones_distinguish_isolated_higher_order_and_pure_cross_terms() {
        let sphere = BlendQuadric {
            kind: QuadricKind::Sphere,
            point: Point3::ZERO,
            radius: 1.0,
            ..BlendQuadric::default()
        };
        let other_sphere = BlendQuadric {
            point: Vec3::Z * 2.0,
            ..sphere
        };
        let diagonal = std::f64::consts::FRAC_1_SQRT_2;
        let cylinder = BlendQuadric {
            kind: QuadricKind::Cylinder,
            dir: Vec3::new(diagonal, diagonal, 0.0),
            ..sphere
        };
        let other_cylinder = BlendQuadric {
            dir: Vec3::new(diagonal, -diagonal, 0.0),
            ..cylinder
        };
        let cases = [
            // At z=1 the spheres' gradients oppose, C=2I and d=-4.
            (sphere, other_sphere, Vec3::Z, BlendFailure::NodalArcUnavailable {
                reason: NodalArcReason::IsolatedNode,
                discriminant: Some(-4.0),
                candidates: 0,
            }),
            // Identical quadrics have C=0 on the tangent plane.
            (sphere, sphere, Vec3::Z, BlendFailure::NodalArcUnavailable {
                reason: NodalArcReason::HigherOrderContact,
                discriminant: Some(0.0),
                candidates: 0,
            }),
            // Equal diagonal terms cancel exactly; the xy terms have opposite signs.
            (cylinder, other_cylinder, Vec3::Z, BlendFailure::Defect {
                why: "forming the nodal branch tangents rejected a pure cross-term form, whose \
                      positive discriminant gives two real branch tangents",
            }),
            (sphere, sphere, Point3::ZERO, BlendFailure::Defect {
                why: "forming the nodal quartic's tangent cone found a zero gradient on its first \
                      offset, though the nodal classification excludes collapsed sphere and \
                      cylinder offsets and a cone's apex",
            }),
        ];
        for (a, b, node, cause) in cases {
            let result = nodal_quartic(&a, &b, node, Vec3::X, Vec3::Y, false);
            assert!(result.is_err());
            if let Err(e) = result {
                assert_eq!(e.blend_failure(), Some(&cause));
                assert_eq!(e.kind(), cause.class());
                assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));
            }
        }
    }

    /// The original nodal pair satisfies both offset equations, including its last end.
    #[test]
    fn two_touching_cylinders_meet_in_a_nodal_quartic_its_segments_on_both() {
        // r3.5 about z and r1.5 about x through (0, 2, 0): touching at (0, 3.5, 0)
        let cyl = |point: Point3, dir: Vec3, radius: f64| BlendQuadric {
            kind: QuadricKind::Cylinder,
            point,
            dir,
            radius,
            angle: 0.0,
            side: 1.0,
            tube: 0.0,
        };
        let a = cyl(Point3::ZERO, Vec3::new(0.0, 0.0, 1.0), 3.5);
        let b = cyl(Point3::new(0.0, 2.0, 0.0), Vec3::new(1.0, 0.0, 0.0), 1.5);
        let node = Point3::new(0.0, 3.5, 0.0);
        let on = |phi: f64| {
            let y = 2.0 + 1.5 * det::cos(phi);
            Point3::new((3.5f64 * 3.5 - y * y).sqrt(), y, 1.5 * det::sin(phi))
        };
        let arc = nodal_quartic(
            &a,
            &b,
            node,
            on(0.3) - node,
            on(2.0 * PI - 0.3) - node,
            false,
        )
        .unwrap();
        // the ends where they were asked for, every point on both
        let end = |s: f64| {
            let point = arc.segment(s, s);
            v_eval(&point.m, 0.0) / eval(&point.w, 0.0)
        };
        let mut worst = 0.0f64;
        for i in 0..=64 {
            let x = end(f64::from(i) / 64.0);
            worst = worst.max(a.distance(x).abs()).max(b.distance(x).abs());
        }
        let seg = arc.segment(0.25, 0.5);
        assert!((v_eval(&seg.m, 0.5) / eval(&seg.w, 0.5)).distance(end(0.375)) < 1e-13);
        // A rational exact-class spine must satisfy the offsets to rounding, including
        // the last end, where the old power-basis construction lost about 1e-10.
        let rounding = crate::nurbs::math::gamma(64) * a.radius;
        assert!(worst < rounding, "{worst:e} exceeds {rounding:e}");
        assert!(end(0.0).distance(on(0.3)) < 1e-14);
        // The supplied end direction is itself rounded and its projection near the
        // cone's base ray is ill-conditioned. Keep the original endpoint-match bar;
        // exactness is proved on both offsets, coefficient by coefficient below.
        assert!(end(1.0).distance(on(2.0 * PI - 0.3)) < 1e-9);
        for i in 0..16 {
            let lo = f64::from(i) / 16.0;
            let hi = f64::from(i + 1) / 16.0;
            let curve = segment_curve(&arc.segment(lo, hi));
            assert!(
                crate::surface::implicit::curve_on_quadrics(&curve, &[a.implicit(), b.implicit()])
                    .unwrap(),
                "segment {i} is not identically on both offsets"
            );
        }
    }

    /// The identities survive changes of scale, frame, ordering and projective chart.
    #[test]
    fn nodal_quartic_identities_hold_at_other_scales_frames_and_directions() {
        for size in [1e-3, 1.0, 1e3] {
            for angle in [0.0_f64, 0.7] {
                let origin = Point3::new(7.0, -4.0, 2.0) * size;
                let rotate = |v: Vec3| {
                    Vec3::new(
                        det::cos(angle) * v.x - det::sin(angle) * v.y,
                        det::sin(angle) * v.x + det::cos(angle) * v.y,
                        v.z,
                    )
                };
                let cylinder = |point: Point3, dir: Vec3, radius: f64| BlendQuadric {
                    kind: QuadricKind::Cylinder,
                    point,
                    dir,
                    radius,
                    angle: 0.0,
                    side: 1.0,
                    tube: 0.0,
                };
                for (r, rho) in [(3.5, 1.5), (7.0, 1.0)] {
                    let a = cylinder(origin, Vec3::new(0.0, 0.0, 1.0), r * size);
                    let b = cylinder(
                        origin + rotate(Vec3::new(0.0, r - rho, 0.0)) * size,
                        rotate(Vec3::new(1.0, 0.0, 0.0)),
                        rho * size,
                    );
                    let node = origin + rotate(Vec3::new(0.0, r, 0.0)) * size;
                    let from_node = |phi: f64| {
                        let y = r - rho + rho * det::cos(phi);
                        rotate(Vec3::new(
                            (r * r - y * y).sqrt(),
                            y - r,
                            rho * det::sin(phi),
                        )) * size
                    };
                    for (first, second) in [(a, b), (b, a)] {
                        for reversed in [false, true] {
                            let (from, to) = if reversed {
                                (from_node(2.0 * PI - 0.3), from_node(0.3))
                            } else {
                                (from_node(0.3), from_node(2.0 * PI - 0.3))
                            };
                            for base in [false, true] {
                                let arc =
                                    nodal_quartic(&first, &second, node, from, to, base).unwrap();
                                for i in 0..16 {
                                    let lo = f64::from(i) / 16.0;
                                    let hi = f64::from(i + 1) / 16.0;
                                    let curve = segment_curve(&arc.segment(lo, hi));
                                    assert!(
                                        crate::surface::implicit::curve_on_quadrics(&curve, &[first.implicit(), second.implicit()]).unwrap(),
                                        "size {size}, angle {angle}, radii {r}/{rho}, reversed {reversed}, base {base}, segment {i}"
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Non-cylinder pairs with independent closed-form intersection points.
    ///
    /// The cylinder/sphere has x²+y²=4 and z²=8-4x. For the cone/sphere,
    /// x²+y²=z² and x=-z²/2+3z-2. The cylinder/cone uses the circle
    /// (x-1)²+(z-3)²=2 and y²=z²-x². For the two cones, l=z+x, h=z-x
    /// give lh=y² and l(l-4)²=2√2 y²(y+4); t=(l-4)/y parametrizes them.
    /// Their normals agree at the stated nodes; the two cone axes are skew.
    fn other_nodal_pairs() -> [([BlendQuadric; 2], Point3, [Point3; 2]); 4] {
        let cylinder = |point, dir, radius| BlendQuadric {
            kind: QuadricKind::Cylinder,
            point,
            dir,
            radius,
            ..BlendQuadric::default()
        };
        let sphere = |point, radius| BlendQuadric {
            kind: QuadricKind::Sphere,
            point,
            radius,
            ..BlendQuadric::default()
        };
        let cone = BlendQuadric {
            kind: QuadricKind::Cone,
            dir: Vec3::new(0.0, 0.0, 1.0),
            angle: PI / 4.0,
            ..BlendQuadric::default()
        };
        let cylinder_sphere = |phi: f64| {
            let x = 2.0 * det::cos(phi);
            Point3::new(x, 2.0 * det::sin(phi), (8.0 - 4.0 * x).sqrt())
        };
        let cone_sphere = |z: f64| {
            let x = -0.5 * z * z + 3.0 * z - 2.0;
            Point3::new(x, (z * z - x * x).sqrt(), z)
        };
        let cylinder_cone = |phi: f64| {
            let x = 1.0 + 2.0_f64.sqrt() * det::cos(phi);
            let z = 3.0 + 2.0_f64.sqrt() * det::sin(phi);
            Point3::new(x, (z * z - x * x).sqrt(), z)
        };
        let cone_cone = |t: f64| {
            let c = 2.0 * 2.0_f64.sqrt();
            let y = 4.0 * (c - t * t) / (t * t * t - c);
            let l = 4.0 + t * y;
            let h = y * y / l;
            Point3::new(0.5 * (l - h), y, 0.5 * (l + h))
        };
        [
            (
                [
                    sphere(Point3::new(-2.0, 0.0, 0.0), 4.0),
                    cylinder(Point3::ZERO, Vec3::new(0.0, 0.0, 1.0), 2.0),
                ],
                Point3::new(2.0, 0.0, 0.0),
                [cylinder_sphere(0.4), cylinder_sphere(1.2)],
            ),
            (
                [sphere(Point3::new(-2.0, 0.0, 6.0), 32.0_f64.sqrt()), cone],
                Point3::new(2.0, 0.0, 2.0),
                [cone_sphere(2.6), cone_sphere(3.4)],
            ),
            (
                [
                    cylinder(
                        Point3::new(1.0, 0.0, 3.0),
                        Vec3::new(0.0, 1.0, 0.0),
                        2.0_f64.sqrt(),
                    ),
                    cone,
                ],
                Point3::new(2.0, 0.0, 2.0),
                [
                    cylinder_cone(-PI / 4.0 + 0.3),
                    cylinder_cone(-PI / 4.0 + 0.9),
                ],
            ),
            (
                [
                    cone,
                    BlendQuadric {
                        point: Point3::new(2.0, -4.0, 2.0),
                        dir: Vec3::new(-0.5, std::f64::consts::FRAC_1_SQRT_2, 0.5),
                        ..cone
                    },
                ],
                Point3::new(2.0, 0.0, 2.0),
                [cone_cone(1.6), cone_cone(1.64)],
            ),
        ]
    }

    /// Each accepted mixed pair's quartic is identically on both quadrics in either chart.
    #[test]
    fn nodal_sphere_and_cone_pairs_satisfy_both_offset_identities() {
        for (offsets, node, ends) in other_nodal_pairs() {
            for q in offsets {
                assert!(q.distance(node) < 1e-14);
                for end in ends {
                    assert!(q.distance(end) < 1e-14);
                }
            }
            for reversed in [false, true] {
                let [a, b] = if reversed {
                    [offsets[1], offsets[0]]
                } else {
                    offsets
                };
                let mut blend = ExactBlend {
                    offsets: [a, b],
                    radius: 0.125,
                    ..ExactBlend::default()
                };
                crate::blend::fillet_exact::class::classify_blend_spine(ends[0], 1e-7, &mut blend);
                assert_eq!(blend.spine, BlendSpine::NodalQuartic, "{a:?}, {b:?}");
                assert!(blend.point.distance(node) < 1e-14);
                for base in [false, true] {
                    for [from, to] in [ends, [ends[1], ends[0]]] {
                        let arc =
                            nodal_quartic(&a, &b, node, from - node, to - node, base).unwrap();
                        // The original nodal test's endpoint-correspondence bar: the
                        // supplied ray is rounded. These checks also exclude a constant
                        // node, which would satisfy both quadric equations vacuously.
                        for (t, expected) in [(0.0, from), (1.0, to)] {
                            let end = arc.segment(t, t);
                            let actual = v_eval(&end.m, 0.0) / eval(&end.w, 0.0);
                            assert!(
                                actual.distance(expected) < 1e-9,
                                "{a:?}, {b:?}, base {base}, end {t}"
                            );
                        }
                        for i in 0..16 {
                            let curve = segment_curve(
                                &arc.segment(f64::from(i) / 16.0, f64::from(i + 1) / 16.0),
                            );
                            assert!(
                                crate::surface::implicit::curve_on_quadrics(
                                    &curve,
                                    &[a.implicit(), b.implicit()]
                                )
                                .unwrap(),
                                "{a:?}, {b:?}, base {base}, segment {i}"
                            );
                        }
                    }
                }
            }
        }
    }

    

    

    /// #28718: the section of a cone with half-angle 30° about +z (apex at the origin) by a
    /// plane through (-1, 0, 0) turned `e` off a generator, and the trace's points on it at
    /// heights 17 and 19 (y > 0): the plane `cos(b) (x + 1) = sin(b) z`, b = 30° + e, meets
    /// the cone where `x = -1 + z tan b` and `y = sqrt(z^2 tan^2 30° - x^2)`.
    fn near_generator_section(e: f64) -> (BlendQuadric, BlendQuadric, [Point3; 2]) {
        let (sb, cb) = det::sin_cos(PI / 6.0 + e);
        let (s30, c30) = det::sin_cos(PI / 6.0);
        let cone = BlendQuadric {
            kind: QuadricKind::Cone,
            point: Point3::ZERO,
            dir: Vec3::new(0.0, 0.0, 1.0),
            radius: 0.0,
            angle: PI / 6.0,
            side: 1.0,
            tube: 0.0,
        };
        let plane = BlendQuadric {
            kind: QuadricKind::Plane,
            point: Point3::new(-1.0, 0.0, 0.0),
            dir: Vec3::new(cb, 0.0, -sb),
            radius: 0.0,
            angle: 0.0,
            side: 1.0,
            tube: 0.0,
        };
        let at = |z: f64| {
            let x = -1.0 + z * sb / cb;
            let r = z * s30 / c30;
            Point3::new(x, ((r - x) * (r + x)).sqrt(), z)
        };
        (cone, plane, [at(17.0), at(19.0)])
    }

    /// One quadratic segment as a curve, its weights as they are.
    fn quadratic_curve(segment: &Segment) -> BSplineCurve {
        let [mx, my, mz] = &segment.m.a;
        let points: Vec<_> = segment
            .w
            .iter()
            .enumerate()
            .map(|(j, &weight)| Point3::new(mx[j], my[j], mz[j]) / weight)
            .collect();
        BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: 2,
            control_points: &points,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[3, 3],
            knots: &[0.0, 1.0],
            knot_type: KnotType::PiecewiseBezierKnots,
            weights: Some(&segment.w),
            trim: None,
        })
        .unwrap()
    }

    /// The most of the exact check's rounding (on the plane and the cone) any segment uses, and
    /// whether all pass it.
    fn rounding_used(
        segments: &[Segment],
        plane: &BlendQuadric,
        cone: &BlendQuadric,
    ) -> (bool, f64) {
        let offsets = [plane.implicit(), cone.implicit()];
        segments
            .iter()
            .fold((true, 0.0_f64), |(all, most), segment| {
                let (within, used) = crate::surface::implicit::spine_offsets_rounding(
                    &quadratic_curve(segment),
                    &offsets,
                    [[0.0; 2]; 2],
                )
                .unwrap();
                (all && within, most.max(used))
            })
    }

    /// #28718: near a generator the section's centre runs off to `B pn / L`, and segments
    /// built about it fail the exact check of the spine on the faces' offsets once the
    /// centre is a few hundred times the spine's size; the anchored section's segments between
    /// the same points pass at every angle down to where the parabola takes over. Where both
    /// pass they are the same arcs: their points and weights agree to the check's rounding, so
    /// moving the switch moves nothing. Prints the share of the check's rounding each uses.
    #[test]
    fn a_plane_all_but_parallel_to_a_cones_generator_has_segments_the_exact_check_accepts() {
        let mut old_fails_below = None;
        for e in [
            3e-2, 1e-2, 3e-3, 1e-3, 3e-4, 1e-4, 1e-5, 1e-7, 1e-10, 2e-12, -2e-12, -1e-10, -1e-7,
            -1e-5, -1e-4, -3e-4, -1e-3, -3e-3, -1e-2, -3e-2,
        ] {
            let (cone, plane, [start, end]) = near_generator_section(e);
            let mid = (start + end) * 0.5;
            let kc = plane_section_near(plane.point, plane.dir, &cone, mid).unwrap();
            assert_ne!(kc.kind, ConicKind::Parabola, "e = {e:e}");
            let size = max2(
                (start - Point3::ZERO).length(),
                (end - Point3::ZERO).length(),
            );
            let ratio = kc.construction_ratio(size);
            let mut kc = kc;
            if kc.kind == ConicKind::Hyperbola && (start - kc.c).dot(kc.a1) < 0.0 {
                kc.branch = -1.0;
            }
            let (t0, t1) = (conic_param(&kc, start), conic_param(&kc, end));
            let ts = [t0, 0.5 * (t0 + t1), t1];
            let old = [
                conic_segment(&kc, ts[0], ts[1]),
                conic_segment(&kc, ts[1], ts[2]),
            ];
            let breaks = ts.map(|t| conic_point(&kc, t));
            let section = AnchoredSection::new(plane.point, plane.dir, &cone, mid).unwrap();
            let new = section.segments(&breaks).unwrap();
            let (old_ok, old_used) = rounding_used(&old, &plane, &cone);
            let (new_ok, new_used) = rounding_used(&new, &plane, &cone);
            eprintln!(
                "e {e:+.0e} {:?} ratio {ratio:.3e}: central {old_ok} {old_used:.3}, anchored {new_ok} {new_used:.3}",
                kc.kind
            );
            assert!(
                new_ok,
                "e = {e:e}: the anchored segments use {new_used} of the check"
            );
            if !old_ok && old_fails_below.is_none() {
                old_fails_below = Some(ratio);
            }
            if old_ok {
                // the same arcs: their control points, and their points along them, to the
                // check's rounding at the spine's size; the middle weights, a quotient of two
                // near-cancelling forms, to 1e-11
                let control = |s: &Segment, j: usize| {
                    Point3::new(s.m.a[0][j], s.m.a[1][j], s.m.a[2][j]) / s.w[j]
                };
                let along = |s: &Segment, x: f64| {
                    let basis = [(1.0 - x) * (1.0 - x), 2.0 * x * (1.0 - x), x * x];
                    let coord =
                        |row: &[f64]| row.iter().zip(basis).map(|(m, b)| m * b).sum::<f64>();
                    let weight = coord(&s.w);
                    Point3::new(coord(&s.m.a[0]), coord(&s.m.a[1]), coord(&s.m.a[2])) / weight
                };
                for (a, b) in old.iter().zip(&new) {
                    for j in 0..3 {
                        let gap = (control(a, j) - control(b, j)).length();
                        assert!(gap <= 1e-12 * size, "e = {e:e}, control point {j}: {gap:e}");
                    }
                    for x in [0.125, 0.25, 0.5, 0.75, 0.875] {
                        let gap = (along(a, x) - along(b, x)).length();
                        assert!(gap <= 1e-12 * size, "e = {e:e}, at {x}: {gap:e}");
                    }
                    let gap = (a.w[1] - b.w[1]).abs();
                    assert!(gap <= 1e-11, "e = {e:e}: weights {} and {}", a.w[1], b.w[1]);
                }
            }
        }
        eprintln!("the central segments first fail at ratio {old_fails_below:?}");
        assert!(
            old_fails_below.is_some(),
            "the band of #28718 is reproduced"
        );
    }

    /// #28718: on each side of [`EFF_ZERO`], where the parabola takes the section over, the
    /// round's spine passes the exact check. Here `L` = R t^2 + H s^2 runs at
    /// 2 (R - H) s t = sin 60° = 0.866 per radian off the generator, and the parabola takes over
    /// below `EFF_ZERO` times the section's scale `R` = cos^2 30° = 0.75, that is below 8.7e-13
    /// radians: the parabola about the trace at 5e-13 (`L` = 4.3e-13), the anchored section at
    /// 2e-12 (`L` = 1.7e-12).
    #[test]
    fn the_parabola_and_the_anchored_section_hand_over_where_l_reaches_eff_zero() {
        for (e, kind) in [(5e-13, ConicKind::Parabola), (2e-12, ConicKind::Hyperbola)] {
            for e in [e, -e] {
                let (cone, plane, [start, end]) = near_generator_section(e);
                let mid = (start + end) * 0.5;
                let kc = plane_section_near(plane.point, plane.dir, &cone, mid).unwrap();
                let segments = if kc.kind == ConicKind::Parabola {
                    let (t0, t1) = (conic_param(&kc, start), conic_param(&kc, end));
                    vec![
                        conic_segment(&kc, t0, 0.5 * (t0 + t1)),
                        conic_segment(&kc, 0.5 * (t0 + t1), t1),
                    ]
                } else {
                    AnchoredSection::new(plane.point, plane.dir, &cone, mid)
                        .unwrap()
                        .segments(&[start, mid, end])
                        .unwrap()
                };
                let (ok, used) = rounding_used(&segments, &plane, &cone);
                eprintln!("e {e:+.0e} {:?}: {ok} {used:.3}", kc.kind);
                assert_eq!(
                    kc.kind == ConicKind::Parabola,
                    kind == ConicKind::Parabola,
                    "e = {e:e}: {:?}",
                    kc.kind
                );
                assert!(ok, "e = {e:e}: {used}");
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
