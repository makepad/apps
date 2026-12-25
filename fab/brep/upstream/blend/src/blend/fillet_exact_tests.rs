
    use super::*;

    /// A cylinder R 10, 20 high, its top rim rounded 2 (a round of the circle class): the
    /// round's net, without its definition, and the definition.
    fn kept_round() -> (Kernel, Surface, ExactRound) {
        use crate::blend::fillet_executive::session::FilletSession;
        use crate::kernel::UpstreamFixes;
        use crate::surface::procedural_blend::BlendRef;
        use crate::topology::face::p2 as face;
        let mut k = Kernel {
            fixes: UpstreamFixes::all(),
            ..Kernel::default()
        };
        let mut b = crate::primitive::api_primitives::create_cylinder(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            10.0,
            20.0,
        )
        .unwrap();
        // the top rim: the edge through (10, 0, 20)
        let rim = *b
            .edge_list()
            .iter()
            .min_by(|&&x, &&y| {
                let d = |e| {
                    crate::query::api_queries::edge_closest_point(
                        &k,
                        &b,
                        e,
                        Point3::new(10.0, 0.0, 20.0),
                    )
                    .unwrap()
                    .closest
                    .distance
                        + crate::query::api_queries::edge_closest_point(
                            &k,
                            &b,
                            e,
                            Point3::new(-10.0, 0.0, 20.0),
                        )
                        .unwrap()
                        .closest
                        .distance
                };
                d(x).total_cmp(&d(y))
            })
            .unwrap();
        {
            let mut s = FilletSession::new(&mut k, &mut b).unwrap();
            s.prepare_constant_radius_edges(&mut k, &[rim], 2.0, 1, 1, 1.0)
                .unwrap();
            s.do_fillet(&mut k).unwrap();
        }
        for &f in b.face_list() {
            let s = face::surface(&b, f).unwrap().unwrap();
            if let Some(BlendRef::Exact { round, .. }) = s.procedural_blend() {
                assert_eq!(round.class, ExactClass::Circle);
                let round = round.clone();
                let mut net = s.clone();
                net.set_exact_round(None);
                return (k, net, round);
            }
        }
        panic!("no face keeps an exact definition");
    }

    /// `net` moved `by` along every axis: its own axis is along one, the others take it off
    /// the class.
    fn moved(k: &Kernel, net: &Surface, by: f64) -> Surface {
        let mut net = net.clone();
        let shift = crate::geom::axis2_placement::Axis2Placement::new(
            Point3::new(by, by, by),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        net.transform(k, &shift, None).unwrap();
        net
    }

    /// #17875: a cylinder r 10 x 10 chamfered by its radius keeps the chord of the circle
    /// class on its cone to the apex: the net as built and a cone of its own made to the
    /// same apex and rim certify; the net moved by (1, 1, 1) 1e-3, and the chord given a
    /// sagitta, are refused.
    #[test]
    fn a_chamfer_round_a_circle_is_certified_on_its_cone_only() {
        use crate::surface::procedural_blend::BlendRef;
        let mut k = Kernel {
            fixes: crate::kernel::UpstreamFixes::all(),
            ..Kernel::default()
        };
        let mut b = crate::primitive::api_primitives::create_cylinder(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            10.0,
            10.0,
        )
        .unwrap();
        let rim = *b
            .edge_list()
            .iter()
            .min_by(|&&x, &&y| {
                let d = |e| {
                    crate::query::api_queries::edge_closest_point(
                        &k,
                        &b,
                        e,
                        Point3::new(0.0, 10.0, 10.0),
                    )
                    .unwrap()
                    .closest
                    .distance
                };
                d(x).total_cmp(&d(y))
            })
            .unwrap();
        crate::blend::fillet_executive::api::fillet_edges(&mut k, &mut b, &[rim], 10.0, 0, 1, 1.0)
            .unwrap();
        let (net, round) = b
            .face_list()
            .iter()
            .find_map(|&f| {
                let s = b.face(f).ok()?.surface.as_ref()?;
                match s.procedural_blend() {
                    Some(BlendRef::Exact { round, .. }) if round.class() == ExactClass::Chord => {
                        Some((s.clone(), round.clone()))
                    }
                    _ => None,
                }
            })
            .expect("the chamfer keeps the chord");
        round.recertify(&k, &net).unwrap();
        let own = Surface::from(
            crate::primitive::api_primitives::create_cone_surface(
                &k,
                Point3::new(0.0, 0.0, 0.0),
                10.0,
                0.0,
                10.0,
            )
            .unwrap(),
        );
        round.recertify(&k, &own).unwrap();
        assert!(round.recertify(&k, &moved(&k, &net, 1e-3)).is_err());
        let bulged = round.clone().with_sagitta(0.5).unwrap();
        assert!(bulged.recertify(&k, &net).is_err());
    }

    /// A circle-class round's definition is the torus its net is on, a stated distance from
    /// the supports' class torus within the tolerance the class was read at (2e-5 here): the
    /// net as built is at 0, the net moved by (1, 1, 1) 1e-7 is at sqrt 3 1e-7, and the net
    /// moved by (1, 1, 1) 1e-3 is refused.
    #[test]
    fn a_circle_rounds_net_is_certified_on_its_own_torus_near_the_class() {
        let (k, net, round) = kept_round();
        assert_eq!(round.recertify(&k, &net).unwrap(), 0.0);
        assert!(round.supports_distance(&k, &net).unwrap() < 1e-12);
        let near = moved(&k, &net, 1e-7);
        assert_eq!(round.recertify(&k, &near).unwrap(), 0.0);
        let d = round.supports_distance(&k, &near).unwrap();
        assert!((d - 3.0_f64.sqrt() * 1e-7).abs() < 1e-12, "{d}");
        let far = moved(&k, &net, 1e-3);
        let refused = round.recertify(&k, &far);
        assert!(
            matches!(refused, Err(SolidError::InvalidInput { .. })),
            "{refused:?}"
        );
    }

    /// #29930: a near-full rim fillet on an R = 10 cylinder (r = 9.99999, leaving a 1e-5
    /// flat on top, and r = 9.999995 within `inputs.tol = 1e-5`) keeps the exact positive
    /// remaining cylinder offset radius in its circle-class torus instead of collapsing
    /// `major` to 0, so `supports_distance` stays at rounding level before and after any
    /// rigid rotation (quarter turn about Z, quarter turn about X, and general rotation),
    /// while a full r = 10.0 round still certifies at `major = 0`.
    #[test]
    fn near_full_rim_round_certifies_before_and_after_rotation() {
        use crate::blend::fillet_executive::session::FilletSession;
        use crate::surface::procedural_blend::BlendRef;
        use crate::topology::face;

        let rot_z = crate::geom::axis2_placement::Axis2Placement::new(
            Point3::ZERO,
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(-1.0, 0.0, 0.0),
        );
        let rot_x = crate::geom::axis2_placement::Axis2Placement::new(
            Point3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        let gen_x = Vec3::new(0.36, 0.48, -0.8).unitize().unwrap();
        let gen_y = Vec3::new(-0.8, 0.6, 0.0).unitize().unwrap();
        let rot_gen = crate::geom::axis2_placement::Axis2Placement::new(
            Point3::new(5.0, -7.0, 3.0),
            gen_x,
            gen_y,
        );

        for (r, expected_faces) in [
            (9.9999_f64, 4_usize),
            (9.99999_f64, 3_usize),
            (9.999995_f64, 3_usize),
            (10.0_f64, 3_usize),
        ] {
            let mut k = Kernel {
                fixes: crate::kernel::UpstreamFixes::all(),
                ..Kernel::default()
            };
            let mut b = crate::primitive::api_primitives::create_cylinder(
                &mut k,
                Point3::new(0.0, 0.0, 0.0),
                10.0,
                30.0,
            )
            .unwrap();
            let rim = *b
                .edge_list()
                .iter()
                .min_by(|&&x, &&y| {
                    let d = |e| {
                        crate::query::api_queries::edge_closest_point(
                            &k,
                            &b,
                            e,
                            Point3::new(6.0, 8.0, 30.0),
                        )
                        .unwrap()
                        .closest
                        .distance
                    };
                    d(x).total_cmp(&d(y))
                })
                .unwrap();
            {
                let mut s = FilletSession::new(&mut k, &mut b).unwrap();
                s.prepare_constant_radius_edges(&mut k, &[rim], r, 1, 1, 1.0)
                    .unwrap();
                s.do_fillet(&mut k).unwrap();
            }
            assert_eq!(
                b.face_list().len(),
                expected_faces,
                "r={r}: unexpected face count"
            );
            let surf = b
                .face_list()
                .iter()
                .find_map(|&f| {
                    let s = face::surface(&b, f).ok()??;
                    matches!(
                        s.procedural_blend(),
                        Some(BlendRef::Exact { round, .. }) if round.class == ExactClass::Circle
                    )
                    .then(|| s.clone())
                })
                .expect("circle-class round face");
            let Some(BlendRef::Exact { round, .. }) = surf.procedural_blend() else {
                unreachable!()
            };
            let d0 = round.supports_distance(&k, &surf).unwrap();
            assert!(d0 < 1e-11, "r={r}: unrotated supports_distance {d0:e}");
            assert_eq!(round.recertify(&k, &surf).unwrap(), 0.0);

            for (label, place) in [("rot_z", &rot_z), ("rot_x", &rot_x), ("rot_gen", &rot_gen)] {
                let mut moved = surf.clone();
                moved.transform(&k, place, None).unwrap();
                let Some(BlendRef::Exact { round: mr, .. }) = moved.procedural_blend() else {
                    panic!("r={r} {label}: lost exact round after transform");
                };
                let dm = mr.supports_distance(&k, &moved).unwrap();
                assert!(dm < 1e-11, "r={r} {label}: supports_distance {dm:e}");
                assert_eq!(mr.recertify(&k, &moved).unwrap(), 0.0);
            }
        }
    }

    fn plane(point: Point3, normal: Vec3) -> BlendQuadric {
        BlendQuadric {
            kind: QuadricKind::Plane,
            point,
            dir: normal,
            ..BlendQuadric::default()
        }
    }

    fn cylinder(point: Point3, axis: Vec3, radius: f64, side: f64) -> BlendQuadric {
        BlendQuadric {
            kind: QuadricKind::Cylinder,
            point,
            dir: axis,
            radius,
            side,
            ..BlendQuadric::default()
        }
    }

    fn classify(a: BlendQuadric, b: BlendQuadric, r: f64, centre: Point3) -> ExactBlend {
        let mut e = ExactBlend {
            offsets: [a, b],
            radius: r,
            ..ExactBlend::default()
        };
        classify_blend_spine(centre, 1e-7, &mut e);
        e
    }

    #[test]
    fn two_planes_meet_in_a_line() {
        let x = Vec3::new(1.0, 0.0, 0.0);
        let z = Vec3::new(0.0, 0.0, 1.0);
        let e = classify(
            plane(Point3::ZERO, x),
            plane(Point3::ZERO, z),
            1.0,
            Point3::ZERO,
        );
        assert_eq!(e.spine, BlendSpine::Line);
        // parallel planes: no spine
        let e = classify(plane(Point3::ZERO, z), plane(z, z), 1.0, Point3::ZERO);
        assert_eq!(e.spine, BlendSpine::Traced);
    }

    #[test]
    fn plane_and_cylinder_by_angle() {
        let z = Vec3::new(0.0, 0.0, 1.0);
        let x = Vec3::new(1.0, 0.0, 0.0);
        let c = cylinder(Point3::ZERO, z, 3.0, 1.0);
        // square to the axis: circle about it
        let e = classify(
            plane(Point3::new(0.0, 0.0, 1.0), z),
            c,
            1.0,
            Point3::new(3.0, 0.0, 1.0),
        );
        assert_eq!(e.spine, BlendSpine::Circle);
        assert_eq!(e.dir, z);
        // parallel to the axis: a line
        let e = classify(
            plane(Point3::new(4.0, 0.0, 0.0), x),
            c,
            1.0,
            Point3::new(4.0, 0.0, 0.0),
        );
        assert_eq!(e.spine, BlendSpine::Line);
        // oblique: a conic
        let n = Vec3::new(1.0, 0.0, 1.0).unitize().unwrap();
        let e = classify(plane(Point3::ZERO, n), c, 1.0, Point3::new(3.0, 0.0, -3.0));
        assert_eq!(e.spine, BlendSpine::Conic);
    }

    #[test]
    fn a_coaxial_torus_and_plane_have_circular_spines_and_exact_feet() {
        let z = Vec3::new(0.0, 0.0, 1.0);
        let support = torus(30.0, 8.0, 1.0);
        let radius = 0.8;
        let offset = support.offset(-radius, 1e-7);
        let flat = plane(Point3::new(0.0, 0.0, radius), z);
        let radial = (offset.tube * offset.tube - radius * radius).sqrt();
        for sign in [-1.0, 1.0] {
            let centre = Point3::new(30.0 + sign * radial, 0.0, radius);
            for (a, b) in [(offset, flat), (flat, offset)] {
                let blend = classify(a, b, radius, centre);
                assert_eq!(blend.spine, BlendSpine::Circle);
                let station = circle_spine_station(&blend, centre).unwrap();
                assert!(station.distance(centre) < 1e-12, "{station:?}");
                let foot = support.foot(station).unwrap();
                let expected = Point3::new(
                    30.0 + sign * 8.0 * radial / offset.tube,
                    0.0,
                    8.0 * radius / offset.tube,
                );
                assert!(foot.distance(expected) < 1e-12, "{foot:?}");
                assert!((foot.distance(station) - radius).abs() < 1e-12);
            }
        }
        // A plane through the axis does not give a circular spine.
        let tilted = plane(Point3::ZERO, Vec3::new(1.0, 0.0, 0.0));
        let blend = classify(offset, tilted, radius, Point3::new(radius, 30.0, 0.0));
        assert_eq!(blend.spine, BlendSpine::Traced);
        for kind in [QuadricKind::Point, QuadricKind::Line, QuadricKind::Circle] {
            let collapsed = BlendQuadric {
                kind,
                dir: z,
                ..BlendQuadric::default()
            };
            for (a, b) in [(offset, collapsed), (collapsed, offset)] {
                assert_eq!(
                    classify(a, b, radius, Point3::ZERO).spine,
                    BlendSpine::Traced
                );
            }
        }
        assert_eq!(
            classify(offset, offset, radius, Point3::new(37.2, 0.0, 0.0)).spine,
            BlendSpine::Traced
        );
        let separate = cylinder(Point3::ZERO, z, 100.0, 1.0);
        assert_eq!(
            classify(offset, separate, radius, Point3::new(37.2, 0.0, 0.0)).spine,
            BlendSpine::Traced
        );
        assert!(support.foot(Point3::ZERO).is_none());
        assert!(support.foot(Point3::new(30.0, 0.0, 0.0)).is_none());
    }

    #[test]
    fn two_lines_meeting_are_a_point_and_coaxial_cylinders_no_spine() {
        let z = Vec3::new(0.0, 0.0, 1.0);
        let x = Vec3::new(1.0, 0.0, 0.0);
        let a = BlendQuadric {
            kind: QuadricKind::Line,
            dir: z,
            ..BlendQuadric::default()
        };
        let b = BlendQuadric {
            kind: QuadricKind::Line,
            dir: x,
            ..BlendQuadric::default()
        };
        let e = classify(a, b, 2.0, Point3::ZERO);
        assert_eq!(e.spine, BlendSpine::Point);
        assert_eq!(e.point, Point3::ZERO);
        let e = classify(
            cylinder(Point3::ZERO, z, 1.0, 1.0),
            cylinder(Point3::ZERO, z, 2.0, 1.0),
            1.0,
            Point3::new(1.0, 0.0, 0.0),
        );
        assert_eq!(e.spine, BlendSpine::Traced);
    }

    #[test]
    fn offsets_collapse_cylinders_and_spheres() {
        let z = Vec3::new(0.0, 0.0, 1.0);
        let c = cylinder(Point3::ZERO, z, 2.0, -1.0).offset(2.0, 1e-9);
        assert_eq!(c.kind, QuadricKind::Line);
        let c = cylinder(Point3::ZERO, z, 2.0, -1.0).offset(3.0, 1e-9);
        assert_eq!(
            (c.kind, c.radius, c.side),
            (QuadricKind::Cylinder, 1.0, 1.0)
        );
        let cone = BlendQuadric {
            kind: QuadricKind::Cone,
            dir: z,
            angle: std::f64::consts::FRAC_PI_4,
            ..BlendQuadric::default()
        };
        let p = Point3::new(1.0, 0.0, 1.0);
        assert!(cone.distance(p) < 1e-15);
        let n = cone.normal(p);
        let s = std::f64::consts::FRAC_1_SQRT_2;
        assert!((n - Vec3::new(s, 0.0, -s)).length() < 1e-15);
        // the offset passes through p + n
        assert!(cone.offset(1.0, 1e-9).distance(p + n) < 1e-14);
        let (a, bb, c) = cone.implicit();
        let x = [p.x, p.y, p.z];
        let mut v = c;
        for i in 0..3 {
            v += 2.0 * bb[i] * x[i];
            for j in 0..3 {
                v += x[i] * a[i][j] * x[j];
            }
        }
        assert!(v.abs() < 1e-14);
    }

    /// #16768: a torus's offset by its tube radius collapses onto its tube's circle only with
    /// the ball inside the tube; a cylinder far wider than the ball (a knife edge's R21 wall
    /// against a 2 mm ball) does not collapse.
    #[test]
    fn a_torus_collapses_by_its_tube_and_a_wide_cylinder_not() {
        let z = Vec3::new(0.0, 0.0, 1.0);
        let torus = BlendQuadric {
            kind: QuadricKind::Torus,
            dir: z,
            radius: 10.0,
            tube: 1.0,
            side: -1.0,
            ..BlendQuadric::default()
        };
        assert_eq!(torus.offset(1.0, 1e-9).kind, QuadricKind::Circle);
        assert_eq!(torus.offset(-1.0, 1e-9).kind, QuadricKind::Torus);
        assert_eq!(torus.offset(0.99, 1e-9).kind, QuadricKind::Torus);
        let wall = cylinder(Point3::ZERO, z, 21.0, -1.0);
        assert_eq!(wall.offset(2.0, 1e-9).kind, QuadricKind::Cylinder);
        assert_eq!(wall.offset(-2.0, 1e-9).kind, QuadricKind::Cylinder);
    }

    /// A ball wider than the cylinder, sphere or torus tube it is inside of is told from the
    /// face's own radius: a round of radius 2 under a ball of 8 or of 3, not under one of 2
    /// (as wide: its offset collapses, the other refusal) or of 1.5, and not from its outer
    /// side; a plane and a cone are never narrower than a ball.
    #[test]
    fn a_ball_wider_than_the_face_it_is_inside_of_is_told_by_the_faces_radius() {
        let z = Vec3::new(0.0, 0.0, 1.0);
        let tol = 1e-9;
        // side -1: the normal points to the axis, so a positive offset is inside
        let round = cylinder(Point3::ZERO, z, 2.0, -1.0);
        assert_eq!(round.narrower_than_a_ball(8.0, tol), Some(2.0));
        assert_eq!(round.narrower_than_a_ball(3.0, tol), Some(2.0));
        assert_eq!(round.narrower_than_a_ball(2.0, tol), None);
        assert_eq!(round.offset(2.0, tol).kind, QuadricKind::Line);
        assert_eq!(round.narrower_than_a_ball(1.5, tol), None);
        assert_eq!(round.narrower_than_a_ball(-8.0, tol), None);
        // side +1: the normal points away from the axis, so inside is a negative offset
        let pin = cylinder(Point3::ZERO, z, 2.0, 1.0);
        assert_eq!(pin.narrower_than_a_ball(-8.0, tol), Some(2.0));
        assert_eq!(pin.narrower_than_a_ball(8.0, tol), None);
        let ball = BlendQuadric {
            kind: QuadricKind::Sphere,
            radius: 5.0,
            side: -1.0,
            ..BlendQuadric::default()
        };
        assert_eq!(ball.narrower_than_a_ball(5.5, tol), Some(5.0));
        assert_eq!(ball.narrower_than_a_ball(4.5, tol), None);
        let tube = BlendQuadric {
            kind: QuadricKind::Torus,
            dir: z,
            radius: 10.0,
            tube: 1.0,
            side: -1.0,
            ..BlendQuadric::default()
        };
        assert_eq!(tube.narrower_than_a_ball(3.0, tol), Some(1.0));
        assert_eq!(tube.narrower_than_a_ball(0.5, tol), None);
        assert_eq!(tube.narrower_than_a_ball(-3.0, tol), None);
        assert_eq!(plane(Point3::ZERO, z).narrower_than_a_ball(8.0, tol), None);
        let cone = BlendQuadric {
            kind: QuadricKind::Cone,
            dir: z,
            angle: std::f64::consts::FRAC_PI_4,
            ..BlendQuadric::default()
        };
        assert_eq!(cone.narrower_than_a_ball(8.0, tol), None);
    }

    /// #16768: only a round whose definition is one ball's (its circle as section, no law,
    /// no chamfer, equal offsets) of the ball's radius is read as collapsing under it.
    #[test]
    fn only_a_round_of_the_balls_radius_collapses_under_it() {
        let tol = 1e-6;
        assert!(round_of_one_radius(1, false, false, [1.0, 1.0], 1.0, tol));
        assert!(round_of_one_radius(1, false, false, [1.0, -1.0], -1.0, tol));
        assert!(!round_of_one_radius(1, false, false, [1.0, 1.0], 0.99, tol));
        assert!(!round_of_one_radius(2, false, false, [1.0, 1.0], 1.0, tol));
        assert!(!round_of_one_radius(1, true, false, [1.0, 1.0], 1.0, tol));
        assert!(!round_of_one_radius(0, false, true, [1.0, 1.0], 1.0, tol));
        assert!(!round_of_one_radius(1, false, false, [1.0, 2.0], 1.0, tol));
    }

    fn collapsed(a: BlendQuadric, b: BlendQuadric, r: f64, centre: Point3) -> ExactBlend {
        let mut e = classify(a, b, r, centre);
        assert_eq!(e.spine, BlendSpine::Traced, "no class of the fork's");
        classify_ball_on_collapsed_offset(centre, 1e-7, &mut e);
        e
    }

    fn torus(major: f64, tube: f64, side: f64) -> BlendQuadric {
        BlendQuadric {
            kind: QuadricKind::Torus,
            dir: Vec3::new(0.0, 0.0, 1.0),
            radius: major,
            tube,
            side,
            ..BlendQuadric::default()
        }
    }

    #[test]
    fn a_torus_moved_in_by_its_tube_is_its_circle() {
        let z = Vec3::new(0.0, 0.0, 1.0);
        let t = torus(5.0, 2.0, -1.0);
        let p = Point3::new(5.0, 0.0, 2.0);
        // its normal towards its circle (side -1), along which it moves in
        assert!(t.distance(p) < 1e-15);
        assert!((t.normal(p) + z).length() < 1e-15);
        let c = t.offset(2.0, 1e-9);
        assert_eq!((c.kind, c.radius, c.tube), (QuadricKind::Circle, 5.0, 0.0));
        assert!(c.distance(Point3::new(0.0, -5.0, 0.0)) < 1e-15);
        assert!((c.distance(Point3::ZERO) - 5.0).abs() < 1e-15);
        // moved on past its circle: the tube the other way round
        let o = t.offset(3.0, 1e-9);
        assert_eq!((o.kind, o.tube, o.side), (QuadricKind::Torus, 1.0, 1.0));
        // no implicit form, no class of the fork's
        assert_eq!(t.implicit(), ([[0.0; 3]; 3], [0.0; 3], 0.0));
        // a plane square to the torus's axis: by symmetry about the axis the rolling ball's
        // centre runs on a circle about it, so the spine is that circle (exact), not traced
        let e = classify(t, plane(Point3::ZERO, z), 1.0, p);
        assert_eq!(e.spine, BlendSpine::Circle);
    }

    fn circle(point: Point3, axis: Vec3, radius: f64) -> BlendQuadric {
        BlendQuadric {
            kind: QuadricKind::Circle,
            point,
            dir: axis,
            radius,
            ..BlendQuadric::default()
        }
    }

    fn classify_pair(faces: [BlendQuadric; 2], offsets: [f64; 2], centre: Point3) -> ExactBlend {
        let inputs = ClassInputs {
            uv: [Point2::new(0.0, 0.0); 2],
            offsets,
            centre,
            tol: 1e-7,
            ball_on_collapsed: false,
            radii_can_change: false,
        };
        classify_faces(faces, &inputs)
    }

    #[test]
    fn a_circle_and_a_line_offset_to_a_torus_and_a_cylinder() {
        let z = Vec3::new(0.0, 0.0, 1.0);
        let ring = circle(Point3::new(0.0, 0.0, 10.0), z, 7.0);
        let up = ring.offset(10.0, 1e-6);
        assert_eq!(
            (up.kind, up.radius, up.tube, up.side),
            (QuadricKind::Torus, 7.0, 10.0, 1.0)
        );
        let down = ring.offset(-10.0, 1e-6);
        assert_eq!(
            (down.kind, down.radius, down.tube, down.side),
            (QuadricKind::Torus, 7.0, 10.0, -1.0)
        );
        let axis = BlendQuadric {
            kind: QuadricKind::Line,
            point: Point3::new(1.5, 0.0, 0.0),
            dir: z,
            ..BlendQuadric::default()
        };
        let tube = axis.offset(10.0, 1e-6);
        assert_eq!(
            (tube.kind, tube.radius, tube.side),
            (QuadricKind::Cylinder, 10.0, 1.0)
        );
        assert_eq!(ring.offset(1e-9, 1e-6).kind, QuadricKind::Circle);
        let foot = ring.foot(Point3::new(15.5, 0.0, 15.2678)).unwrap();
        assert!(
            foot.distance(Point3::new(7.0, 0.0, 10.0)) < 1e-12,
            "{foot:?}"
        );
        assert!(ring.foot(Point3::new(0.0, 0.0, 30.0)).is_none());
    }

    #[test]
    fn a_round_on_a_step_s_outer_circle_is_the_circle_spine() {
        let z = Vec3::new(0.0, 0.0, 1.0);
        let step = cylinder(Point3::ZERO, z, 5.5, 1.0);
        let ring = circle(Point3::new(0.0, 0.0, 10.0), z, 7.0);
        let centre = Point3::new(15.5, 0.0, 10.0 + 27.75f64.sqrt());
        let e = classify_pair([step, ring], [10.0, 10.0], centre);
        assert_eq!(e.spine, BlendSpine::Circle);
        assert!(
            e.dir.distance(z) < 1e-12 || e.dir.distance(-z) < 1e-12,
            "{:?}",
            e.dir
        );
        assert!(
            Vec3::new(e.point.x, e.point.y, 0.0).length() < 1e-12,
            "{:?}",
            e.point
        );
    }

    #[test]
    fn a_wall_and_an_edge_line_offset_to_a_line_spine() {
        let x = Vec3::new(1.0, 0.0, 0.0);
        let z = Vec3::new(0.0, 0.0, 1.0);
        let wall = plane(Point3::ZERO, x);
        let edge = BlendQuadric {
            kind: QuadricKind::Line,
            point: Point3::new(1.5, 0.0, 0.0),
            dir: z,
            ..BlendQuadric::default()
        };
        let centre = Point3::new(3.0, 6.75f64.sqrt(), 0.0);
        let e = classify_pair([wall, edge], [3.0, 3.0], centre);
        assert_eq!(e.spine, BlendSpine::Line);
        assert!(
            e.dir.distance(z) < 1e-12 || e.dir.distance(-z) < 1e-12,
            "{:?}",
            e.dir
        );
    }

    #[test]
    fn a_collapsed_offset_crossed_by_the_other_is_the_ball() {
        let x = Vec3::new(1.0, 0.0, 0.0);
        let y = Vec3::new(0.0, 1.0, 0.0);
        let z = Vec3::new(0.0, 0.0, 1.0);
        let line = cylinder(Point3::ZERO, x, 2.0, -1.0).offset(2.0, 1e-9);
        assert_eq!(line.kind, QuadricKind::Line);
        // a plane across the line: the one ball about the crossing, either way round
        let at = Point3::new(3.0, 0.0, 0.0);
        let n = Vec3::new(1.0, 1.0, 0.0).unitize().unwrap();
        let e = collapsed(line, plane(at, n), 2.0, at + y * 1e-9);
        assert_eq!(e.spine, BlendSpine::Point);
        assert!(e.point.distance(at) < 1e-15, "{:?}", e.point);
        let e = collapsed(plane(at, n), line, 2.0, at);
        assert_eq!(e.spine, BlendSpine::Point);
        // a plane the line runs in, or one it runs alongside: traced
        let e = collapsed(line, plane(Point3::ZERO, z), 2.0, at);
        assert_eq!(e.spine, BlendSpine::Traced);
        let e = collapsed(line, plane(z, z), 2.0, at);
        assert_eq!(e.spine, BlendSpine::Traced);
        // a crossing away from the centre is not this ball
        let e = collapsed(line, plane(at, n), 2.0, Point3::new(4.0, 0.0, 0.0));
        assert_eq!(e.spine, BlendSpine::Traced);

        // a torus's circle crossed by a plane through its axis
        let circle = torus(5.0, 2.0, -1.0).offset(2.0, 1e-9);
        let at = Point3::new(5.0, 0.0, 0.0);
        let e = collapsed(circle, plane(Point3::ZERO, y), 2.0, at + y * 1e-9);
        assert_eq!(e.spine, BlendSpine::Point);
        assert!(e.point.distance(at) < 1e-14, "{:?}", e.point);
        // the circle's own plane, and a plane touching it: traced
        let e = collapsed(circle, plane(Point3::ZERO, z), 2.0, at);
        assert_eq!(e.spine, BlendSpine::Traced);
        let e = collapsed(circle, plane(at, x), 2.0, at);
        assert_eq!(e.spine, BlendSpine::Traced);
        // (solidcore #3650) two collapsed offsets crossing: the one ball about the crossing,
        // either way round, the line in the circle's plane or a second circle across it
        let e = collapsed(circle, line, 2.0, at);
        assert_eq!(e.spine, BlendSpine::Point);
        assert!(e.point.distance(at) < 1e-15, "{:?}", e.point);
        let e = collapsed(line, circle, 2.0, at + y * 1e-9);
        assert_eq!(e.spine, BlendSpine::Point);
        assert!(e.point.distance(at) < 1e-15, "{:?}", e.point);
        let upright = BlendQuadric {
            kind: QuadricKind::Circle,
            point: Point3::new(5.0, 0.0, 3.0),
            dir: y,
            radius: 3.0,
            ..BlendQuadric::default()
        };
        let e = collapsed(circle, upright, 2.0, at);
        assert_eq!(e.spine, BlendSpine::Point);
        assert!(e.point.distance(at) < 1e-14, "{:?}", e.point);
        // a line touching the circle, one crossing it away from the centre, the circle
        // itself: traced
        let touching = BlendQuadric {
            dir: y,
            point: at,
            ..line
        };
        let e = collapsed(circle, touching, 2.0, at);
        assert_eq!(e.spine, BlendSpine::Traced);
        let off = BlendQuadric { point: y, ..line };
        let e = collapsed(circle, off, 2.0, at);
        assert_eq!(e.spine, BlendSpine::Traced);
        let e = collapsed(circle, circle, 2.0, at);
        assert_eq!(e.spine, BlendSpine::Traced);
    }

    #[test]
    fn fixed_centre_handles_collapsed_torus_circle() {
        let x = Vec3::new(1.0, 0.0, 0.0);
        let y = Vec3::new(0.0, 1.0, 0.0);
        let z = Vec3::new(0.0, 0.0, 1.0);
        let tol = 1e-7;
        // #17379 geometry: torus about (-16.08, 0, 0), axis +X, major radius sqrt(19^2 - 16.08^2),
        // tube radius 1.0, collapsed to its centre circle by an inward offset of 1.0.
        let r_major = (19.0f64 * 19.0 - 16.08 * 16.08).sqrt();
        let ring = BlendQuadric {
            kind: QuadricKind::Torus,
            point: Point3::new(-16.08, 0.0, 0.0),
            dir: x,
            radius: r_major,
            tube: 1.0,
            side: -1.0,
            ..BlendQuadric::default()
        }
        .offset(1.0, 1e-9);
        assert_eq!(ring.kind, QuadricKind::Circle);
        // Offset plane z = 9 crosses the circle at (-16.08, ±sqrt(19^2 - 16.08^2 - 9^2), 9).
        let z9 = plane(Point3::new(0.0, 0.0, 9.0), z);
        let y_c = (19.0f64 * 19.0 - 16.08 * 16.08 - 9.0 * 9.0).sqrt();
        let c_neg = fixed_centre(&ring, &z9, Point3::new(-17.07, -2.94, 10.0), tol).unwrap();
        let c_pos = fixed_centre(&ring, &z9, Point3::new(-17.09, 2.79, 10.0), tol).unwrap();
        assert!(
            c_neg.distance(Point3::new(-16.08, -y_c, 9.0)) < 1e-13,
            "{c_neg:?}"
        );
        assert!(
            c_pos.distance(Point3::new(-16.08, y_c, 9.0)) < 1e-13,
            "{c_pos:?}"
        );
        // Parallel, tangent, and non-intersecting planes have no transversal single crossing.
        assert!(
            fixed_centre(&ring, &plane(Point3::new(-16.08, 0.0, 0.0), x), c_pos, tol).is_none()
        );
        assert!(
            fixed_centre(&ring, &plane(Point3::new(0.0, 0.0, r_major), z), c_pos, tol).is_none()
        );
        assert!(fixed_centre(
            &ring,
            &plane(Point3::new(0.0, 0.0, r_major + 1.0), z),
            c_pos,
            tol
        )
        .is_none());
        // Transversal crossing with a cylinder (delegated to curve_crosses_quadric).
        let cyl = cylinder(Point3::new(-16.08, 0.0, 0.0), y, 9.0, 1.0);
        let c_cyl = fixed_centre(&ring, &cyl, Point3::new(-16.08, 4.5, 9.0), tol).unwrap();
        assert!(
            c_cyl.distance(Point3::new(-16.08, y_c, 9.0)) < 1e-11,
            "{c_cyl:?}"
        );
    }

    #[test]
    fn curves_cross_in_closed_form() {
        let tol = 1e-7;
        let (x, y, z) = (
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        let line = |point: Point3, dir: Vec3| BlendQuadric {
            kind: QuadricKind::Line,
            point,
            dir,
            ..BlendQuadric::default()
        };
        let circle = |point: Point3, dir: Vec3, radius: f64| BlendQuadric {
            kind: QuadricKind::Circle,
            point,
            dir,
            radius,
            ..BlendQuadric::default()
        };
        let close = |p: Option<Point3>, q: Point3, within: f64| {
            let p = p.unwrap_or_else(|| panic!("no crossing, expected {q:?}"));
            assert!(p.distance(q) <= within, "{p:?} vs {q:?}");
        };

        // a line in the circle's plane: both ends of its chord, the one nearest `near`, either
        // way round; and far from the origin, the same points moved
        let ring = circle(Point3::new(0.0, 0.0, 2.0), z, 12.0);
        let axis = line(Point3::new(-5.0, 0.0, 2.0), y);
        let r119 = 119.0f64.sqrt();
        let hi = Point3::new(-5.0, r119, 2.0);
        let lo = Point3::new(-5.0, -r119, 2.0);
        close(
            curves_cross(&axis, &ring, Point3::new(-4.0, 11.0, 3.0), tol),
            hi,
            1e-14,
        );
        close(
            curves_cross(&ring, &axis, Point3::new(-4.0, -11.0, 3.0), tol),
            lo,
            1e-14,
        );
        let far = Vec3::new(1e6, -1e6, 1e6);
        let moved = |mut q: BlendQuadric| {
            q.point += far;
            q
        };
        close(
            curves_cross(&moved(axis), &moved(ring), hi + far, tol),
            hi + far,
            1e-8,
        );
        // a line across the circle's plane, through the circle and beside it
        let upright = line(Point3::new(12.0, 0.0, -7.0), z);
        close(
            curves_cross(&upright, &ring, Point3::ZERO, tol),
            Point3::new(12.0, 0.0, 2.0),
            1e-14,
        );
        assert!(curves_cross(
            &line(Point3::new(12.5, 0.0, 0.0), z),
            &ring,
            Point3::ZERO,
            tol
        )
        .is_none());

        // a line just inside the circle crosses it twice about 2 sqrt(24e-7) apart; one
        // touching it (its chord within tol) or missing it does not
        let xin = 12.0 - 1e-7;
        let inside = line(Point3::new(xin, 0.0, 2.0), y);
        let half = ((12.0 - xin) * (12.0 + xin)).sqrt();
        close(
            curves_cross(&inside, &ring, Point3::new(12.0, 1.0, 2.0), tol),
            Point3::new(xin, half, 2.0),
            1e-15,
        );
        for at in [12.0, 12.0 - 1e-16, 12.0 + 1e-9] {
            let touching = line(Point3::new(at, 0.0, 2.0), y);
            assert!(curves_cross(&touching, &ring, Point3::new(12.0, 0.0, 2.0), tol).is_none());
        }

        // two circles in planes square to each other, crossing once at (0, 1, 0) (the start
        // a Newton step from (1, 0, 0) on the plane x = 0 would stand still at)
        let unit = circle(Point3::ZERO, z, 1.0);
        let across_it = circle(Point3::new(0.0, 0.5, 0.0), x, 0.5);
        close(
            curves_cross(&unit, &across_it, x, tol),
            Point3::new(0.0, 1.0, 0.0),
            1e-15,
        );
        // two circles in one plane: the ends of their common chord; touching, the same
        // circle, or a circle of no radius: none
        let beside = circle(x, z, 1.0);
        let h = 0.75f64.sqrt();
        close(
            curves_cross(&unit, &beside, Point3::new(0.5, 1.0, 0.0), tol),
            Point3::new(0.5, h, 0.0),
            1e-15,
        );
        // two circles of radius 100 in planes 1e-8 apart in angle, both through (100, 0, 0):
        // the crossing, either way round
        let flat = circle(Point3::ZERO, z, 100.0);
        let tilted = circle(
            Point3::new(40.0, -80.0, 6e-7),
            Vec3::new(1e-8, 0.0, 1.0),
            100.0,
        );
        let at = Point3::new(100.0, 0.0, 0.0);
        close(curves_cross(&flat, &tilted, at, tol), at, 1e-12);
        close(curves_cross(&tilted, &flat, at, tol), at, 1e-12);
        assert!(curves_cross(&unit, &circle(x * 2.0, z, 1.0), x, tol).is_none());
        assert!(curves_cross(&unit, &unit, x, tol).is_none());
        assert!(curves_cross(&axis, &circle(hi, z, 0.0), hi, tol).is_none());
        // a NaN in either curve: none
        assert!(curves_cross(&axis, &circle(hi, z, f64::NAN), hi, tol).is_none());
        assert!(curves_cross(&line(Point3::new(f64::NAN, 0.0, 2.0), y), &ring, hi, tol).is_none());
    }

    #[test]
    fn fixed_centre_handles_two_intersecting_collapsed_lines() {
        let tol = 1e-7;
        let theta = 22.5_f64.to_radians();
        let (ct, st) = (det::cos(theta), det::sin(theta));
        let apex = Point3::new(2.0 / st, 0.0, 8.0);
        let d0 = Vec3::new(ct, -st, 0.0);
        let d1 = Vec3::new(ct, st, 0.0);
        let l0 = cylinder(apex + d0 * 5.0, d0, 2.0, -1.0).offset(2.0, 1e-9);
        let l1 = cylinder(apex + d1 * 7.0, d1, 2.0, -1.0).offset(2.0, 1e-9);
        assert_eq!(l0.kind, QuadricKind::Line);
        assert_eq!(l1.kind, QuadricKind::Line);

        // Two non-parallel intersecting cylinder axes meet at the fixed sphere centre.
        let c = fixed_centre(&l0, &l1, Point3::new(0.0, 0.0, 8.0), tol).unwrap();
        assert!(c.distance(apex) < 1e-12, "{c:?} vs {apex:?}");

        // Parallel and skew lines have no single transversal intersection.
        let parallel = cylinder(apex + Vec3::new(0.0, 1.0, 0.0), d0, 2.0, -1.0).offset(2.0, 1e-9);
        assert!(fixed_centre(&l0, &parallel, apex, tol).is_none());
        let skew = cylinder(apex + Vec3::new(0.0, 0.0, 1.0), d1, 2.0, -1.0).offset(2.0, 1e-9);
        assert!(fixed_centre(&l0, &skew, apex, tol).is_none());

        // (solidcore #3650) a line and a torus's centre circle in one plane: the rib foot's
        // axis x = -5 crossing the boss foot's circle rho = 12, both at z = 2, at
        // (-5, sqrt(119), 2), either way round; a line touching the circle there has none
        let foot = cylinder(
            Point3::new(-5.0, 0.0, 2.0),
            Vec3::new(0.0, 1.0, 0.0),
            2.0,
            -1.0,
        )
        .offset(2.0, 1e-9);
        let ring = BlendQuadric {
            kind: QuadricKind::Torus,
            point: Point3::new(0.0, 0.0, 2.0),
            dir: Vec3::new(0.0, 0.0, 1.0),
            radius: 12.0,
            tube: 2.0,
            side: -1.0,
            ..BlendQuadric::default()
        }
        .offset(2.0, 1e-9);
        assert_eq!(
            (foot.kind, ring.kind),
            (QuadricKind::Line, QuadricKind::Circle)
        );
        let ball = Point3::new(-5.0, 119.0f64.sqrt(), 2.0);
        let near = Point3::new(-4.0, 11.0, 2.5);
        for c in [
            fixed_centre(&foot, &ring, near, tol).unwrap(),
            fixed_centre(&ring, &foot, near, tol).unwrap(),
        ] {
            assert!(c.distance(ball) < 1e-13, "{c:?} vs {ball:?}");
        }
        let touching = BlendQuadric {
            point: Point3::new(-12.0, 0.0, 2.0),
            ..foot
        };
        assert!(fixed_centre(&touching, &ring, near, tol).is_none());
    }

    /// T-7758: a biquadratic patch whose boundary `u = 0` collapses to one point, as a chamfer
    /// between two cylinders pinches out where they meet tangentially, its net there off that
    /// point by rounding noise (1e-15). On that boundary `Sv` is that noise, `|Su x Sv|` is
    /// about `|Su| |Sv|`, and the second derivatives against so small a first fundamental form
    /// read curvatures of about 1e14: a face 1e-14 wide, which named a 1 mm round refused as
    /// limited to 0 mm. The boundary is a pole: no bending is read there. Inside the patch
    /// the bending reads as before, of the patch's own size (its net spans 10 with a bulge of
    /// 2 to 4, so its curvatures are well under 1).
    #[test]
    fn a_collapsed_boundary_reads_no_bending() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::b_spline_surface_n_lib::p2::EvaluateFlags;
        use crate::nurbs::math::{CPoint, NOW};
        let k = Kernel::default();
        let noise = 1e-15;
        let row = |i: usize| -> Vec<CPoint> {
            (0..3_i32)
                .map(|j| {
                    let jf = f64::from(j);
                    match i {
                        0 => CPoint::new(0.0, noise * jf, noise * jf * jf, NOW),
                        1 => CPoint::new(5.0, -5.0 + 5.0 * jf, if j == 1 { 3.0 } else { 1.0 }, NOW),
                        _ => CPoint::new(
                            10.0,
                            -10.0 + 10.0 * jf,
                            if j == 1 { 4.0 } else { 0.0 },
                            NOW,
                        ),
                    }
                })
                .collect()
        };
        let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let s = Surface::from(BSplineSurface::from_nurb(
            crate::nurbs::srf_basic::Surface::new(
                vec![row(0), row(1), row(2)],
                2,
                2,
                knots.clone(),
                knots,
            )
            .unwrap(),
            false,
        ));
        let at = Point2::new(0.0, 0.5);
        // the old pole test alone (against |Su| |Sv|) does not see the pole here
        let flags = EvaluateFlags {
            u_side: Side::Left,
            v_side: Side::Left,
            only_upper_half: true,
            non_zero_tangents: false,
        };
        let d = s.evaluate(&k, at, 1, 1, flags).unwrap();
        let (su, sv) = (d[1][0], d[0][1]);
        assert!(sv.length() < 1e-13 && su.length() > 1.0, "{su:?} {sv:?}");
        assert!(su.cross(sv).length() > EFF_ZERO * su.length() * sv.length());
        for off in [1.0, -1.0] {
            assert!(
                bending_toward_ball(&k, &s, at, off).unwrap().is_none(),
                "{off}"
            );
            let inside = bending_toward_ball(&k, &s, Point2::new(0.5, 0.5), off)
                .unwrap()
                .expect("the bending reads inside the patch");
            assert!(
                inside.k_max.abs() < 1.0 && inside.k_min.abs() < 1.0,
                "{} {}",
                inside.k_max,
                inside.k_min
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
