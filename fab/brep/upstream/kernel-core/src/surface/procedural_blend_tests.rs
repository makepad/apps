
    use super::*;

    /// The control-point bound of a rail on its row's knots holds only for two polynomial curves
    /// of one degree on one knot vector: a rational row, other knots or a 2D curve get none (the
    /// caller then takes the certified Hausdorff distance).
    #[test]
    fn a_rail_is_bounded_by_its_points_only_on_its_rows_knots_and_weights() {
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::{CPoint, NOW, NOZ};
        let cubic = |pts: &[[f64; 4]], knots: &[f64]| {
            NlCurve::new(
                pts.iter()
                    .map(|p| CPoint::new(p[0], p[1], p[2], p[3]))
                    .collect(),
                3,
                knots.to_vec(),
            )
            .unwrap()
        };
        let knots = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let rail = cubic(
            &[
                [0.0, 0.0, 0.0, NOW],
                [1.0, 1.0, 0.0, NOW],
                [2.0, 1.0, 0.0, NOW],
                [3.0, 0.0, 0.0, NOW],
            ],
            &knots,
        );
        let near = cubic(
            &[
                [0.0, 0.0, 0.0, NOW],
                [1.0, 1.0, 1e-9, NOW],
                [2.0, 1.0, 0.0, NOW],
                [3.0, 0.0, 0.0, NOW],
            ],
            &knots,
        );
        let h = shared_knot_distance(&rail, &near).unwrap();
        assert!((1e-9..1.1e-9).contains(&h), "{h}");
        assert_eq!(shared_knot_distance(&rail, &rail), Some(0.0));
        // a rational row of the same points: weights other than none, no such bound
        let rational = cubic(
            &[
                [0.0, 0.0, 0.0, 1.0],
                [2.0, 2.0, 0.0, 2.0],
                [2.0, 1.0, 0.0, 1.0],
                [3.0, 0.0, 0.0, 1.0],
            ],
            &knots,
        );
        assert_eq!(shared_knot_distance(&rail, &rational), None);
        assert_eq!(shared_knot_distance(&rational, &rail), None);
        // other knots, and a 2D curve
        let split = NlCurve::new(
            rail.cpts().to_vec(),
            3,
            vec![0.0, 0.0, 0.0, 0.0, 2.0, 2.0, 2.0, 2.0],
        )
        .unwrap();
        assert_eq!(shared_knot_distance(&rail, &split), None);
        let flat: Vec<CPoint> = rail
            .cpts()
            .iter()
            .map(|p| CPoint::new(p.x, p.y, NOZ, NOW))
            .collect();
        let flat = NlCurve::new(flat, 3, knots.to_vec()).unwrap();
        assert_eq!(shared_knot_distance(&flat, &flat), None);
    }

    fn square(z: f64) -> BSplineSurface {
        BSplineSurface::create_bilinear_surface(
            Point3::new(0.0, 0.0, z),
            Point3::new(10.0, 0.0, z),
            Point3::new(0.0, 10.0, z),
            Point3::new(10.0, 10.0, z),
        )
        .unwrap()
    }

    fn line() -> BSplineCurve {
        BSplineCurve::create_line_segment(3, Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0))
            .unwrap()
    }

    fn blend(
        k: &Kernel,
        order: u32,
        sides: [f64; 2],
        offsets: [f64; 2],
        bound: f64,
    ) -> Result<ProceduralBlend> {
        let s0 = Surface::from(square(0.0));
        let s1 = Surface::from(square(1.0));
        let (leader, seed0, seed1) = (line(), line(), line());
        let input = BlendDefinitionInput {
            supports: [&s0, &s1],
            sides,
            offsets,
            law: None,
            order,
            thumbweight: 0.0,
            leader: &leader,
            seeds: [&seed0, &seed1],
            bound,
            chamfer: None,
        };
        ProceduralBlend::create(k, &square(0.5), &input, |_, w| w < 1.0)
    }

    #[test]
    fn create_refuses_hostile_definitions() {
        let k = Kernel::default();
        assert!(blend(&k, 1, [1.0, -1.0], [2.0, 2.0], 1e-6).is_ok());
        assert!(blend(&k, 0, [1.0, 1.0], [2.0, 2.0], 1e-6).is_err());
        assert!(blend(&k, 5, [1.0, 1.0], [2.0, 2.0], 1e-6).is_err());
        assert!(blend(&k, 1, [1.0, 0.5], [2.0, 2.0], 1e-6).is_err());
        assert!(blend(&k, 1, [1.0, 1.0], [2.0, 3.0], 1e-6).is_err());
        assert!(blend(&k, 2, [1.0, 1.0], [2.0, 3.0], 1e-6).is_ok());
        assert!(blend(&k, 1, [1.0, 1.0], [f64::NAN, f64::NAN], 1e-6).is_err());
        assert!(blend(&k, 1, [1.0, 1.0], [2.0, 2.0], 0.0).is_err());
        assert!(blend(&k, 1, [1.0, 1.0], [2.0, 2.0], f64::INFINITY).is_err());
    }

    fn chord(
        k: &Kernel,
        order: u32,
        offsets: [f64; 2],
        chamfer: Option<ChamferDefinition>,
    ) -> Result<ProceduralBlend> {
        let s0 = Surface::from(square(0.0));
        let s1 = Surface::from(square(1.0));
        let (leader, seed0, seed1) = (line(), line(), line());
        let input = BlendDefinitionInput {
            supports: [&s0, &s1],
            sides: [1.0, 1.0],
            offsets,
            law: None,
            order,
            thumbweight: 0.0,
            leader: &leader,
            seeds: [&seed0, &seed1],
            bound: 1e-6,
            chamfer,
        };
        ProceduralBlend::create(k, &square(0.5), &input, |_, w| w < 1.0)
    }

    /// The chord (#2486) is a chamfer, its sizes those of its offsets; nothing else is.
    #[test]
    fn a_chord_is_a_chamfer_of_its_offsets() {
        let k = Kernel::default();
        let right = 0.5 * crate::math::PI;
        let c = ChamferDefinition::new(ChamferSize::Distances([1.0, 2.0]), right).ok();
        let pb = chord(&k, 0, [2.0, 1.0], c).unwrap();
        assert_eq!(pb.order(), 0);
        assert_eq!(pb.chamfer(), c.as_ref());
        // its sizes kept through a scale
        let mut scaled = pb.clone();
        scaled
            .transform_at_depth(
                &k,
                &Axis2Placement::default(),
                Some(Vec3::new(2.0, 2.0, 2.0)),
                0,
            )
            .unwrap();
        let sc = scaled.chamfer().copied();
        assert_eq!(sc.map(|c| c.size), Some(ChamferSize::Distances([2.0, 4.0])));
        assert!(sc.is_some_and(|c| c.holds(scaled.def.offsets)));
        // a chord without sizes, sizes off its offsets, a chamfer of another order
        assert!(chord(&k, 0, [2.0, 1.0], None).is_err());
        assert!(chord(&k, 0, [1.0, 2.0], c).is_err());
        assert!(chord(&k, 1, [2.0, 1.0], c).is_err());
        assert!(chord(&k, 2, [2.0, 1.0], c).is_err());
    }

    #[test]
    fn a_chamfer_with_a_zero_normal_offset_round_trips() {
        let k = Kernel::default();
        let wedge = 35_f64.to_radians();
        let (sin, cos) = det::sin_cos(wedge);
        // The second foot is the projection of the first onto the second support's
        // setback ray, so the centre is the first foot and its first offset is zero.
        let chamfer =
            ChamferDefinition::new(ChamferSize::Distances([0.5, 0.5 * cos]), wedge).unwrap();
        let offsets = chamfer.offsets().unwrap();
        assert_eq!(offsets[0], 0.0);
        assert!((offsets[1] - 0.5 * sin).abs() <= 1e-14);

        let blend = chord(&k, 0, offsets, Some(chamfer)).unwrap();
        let record = convert::to_record(&k, &blend).unwrap();
        assert_eq!(
            record.definition.radius,
            record::RadiusRecord::Constant { offsets }
        );
        let read = convert::from_record(&Kernel::default(), &record).unwrap();
        assert_eq!(read.chamfer(), Some(&chamfer));
        assert_eq!(read.definition().offsets, offsets);
    }

    #[test]
    fn a_stored_chamfer_distinguishes_centres_on_opposite_sides_of_a_support() {
        let k = Kernel::default();
        let wedge = 35_f64.to_radians();
        let exterior = ChamferDefinition::new(ChamferSize::Distances([0.5, 0.2]), wedge).unwrap();
        let signed = exterior.offsets().unwrap();
        let lengths = signed.map(f64::abs);
        let interior = ChamferDefinition::of_offsets(lengths, wedge).unwrap();
        assert!(signed[0] < 0.0 && signed[1] > 0.0);
        for (original, offsets, substitute) in
            [(exterior, signed, interior), (interior, lengths, exterior)]
        {
            let blend = chord(&k, 0, offsets, Some(original)).unwrap();
            let mut record = convert::to_record(&k, &blend).unwrap();
            assert_eq!(
                record.definition.radius,
                record::RadiusRecord::Constant { offsets }
            );
            let cold = Kernel::default();
            let read = convert::from_record(&cold, &record).unwrap();
            assert_eq!(read.chamfer(), Some(&original));
            assert_eq!(read.definition().offsets, offsets.map(f64::abs));
            record.definition.chamfer.as_mut().unwrap().size =
                ChamferSizeRecord::Distances(substitute.setbacks());
            assert!(convert::from_record(&Kernel::default(), &record).is_err());
        }
    }

    /// The database's chamfer codes: 0 to 3 read as before; a chamfer of setbacks (4, 6) is
    /// refused by name as not built yet (the ASCII and binary readers both decode through
    /// `chamfer_of_db`); the reserved 5 and an unknown code are refused.
    #[test]
    fn the_database_refuses_a_chamfer_of_setbacks() {
        let right = 0.5 * crate::math::PI;
        let c = chamfer_of_db(0, [1.0, 2.0, right]).unwrap();
        assert_eq!(c.size, ChamferSize::Distances([1.0, 2.0]));
        assert_eq!(chamfer_to_db(&c), (0, [1.0, 2.0, right]));
        for (code, sizes) in [(4, [1.0, 2.0, 0.0]), (6, [1.5, 0.0, 0.0])] {
            let r = chamfer_of_db(code, sizes);
            assert!(
                matches!(r, Err(SolidError::Unsupported { .. })),
                "{code}: {r:?}"
            );
        }
        for code in [5, 7, -1] {
            let r = chamfer_of_db(code, [1.0, 0.5, 0.0]);
            assert!(
                matches!(r, Err(SolidError::InvalidInput { .. })),
                "{code}: {r:?}"
            );
        }
    }

    #[test]
    fn the_database_preserves_which_chamfer_dimension_is_constant() {
        let wedge = 0.4 * crate::math::PI;
        let size = ChamferDefinition::new(ChamferSize::Distances([0.2; 2]), wedge).unwrap();
        let local = size.at_every_station().unwrap();
        for (c, tag) in [(size, 0), (local, 3)] {
            let (kind, sizes) = chamfer_to_db(&c);
            assert_eq!(kind, tag);
            assert_eq!(chamfer_of_db(kind, sizes).unwrap(), c);
        }
        assert_eq!(local.scaled(3.0).constant_setback(), Some(3.0 * 0.2));
        // two setbacks that differ are held at every station too (T-7073): code 7, kept
        let two = ChamferDefinition::new(ChamferSize::Distances([0.2, 0.3]), wedge)
            .unwrap()
            .at_every_station()
            .unwrap();
        assert_eq!(two.constant_setback(), None);
        assert_eq!(two.station_setbacks(), Some([0.2, 0.3]));
        let (kind, sizes) = chamfer_to_db(&two);
        assert_eq!((kind, sizes), (7, [0.2, 0.3, wedge]));
        assert_eq!(chamfer_of_db(kind, sizes).unwrap(), two);
        // a chord or a distance and an angle is not held station by station
        for size in [
            ChamferSize::Chord(0.2),
            ChamferSize::DistanceAngle {
                distance: 0.2,
                angle: 0.25 * crate::math::PI,
            },
        ] {
            assert!(ChamferDefinition::new(size, wedge)
                .unwrap()
                .at_every_station()
                .is_err());
        }
    }

    #[test]
    fn create_rechecks_the_size_of_a_stationwise_chamfer() {
        let k = Kernel::default();
        let wedge = 0.5 * crate::math::PI;
        let local = ChamferDefinition::new(ChamferSize::Distances([0.2; 2]), wedge)
            .unwrap()
            .at_every_station()
            .unwrap();
        let blend = chord(&k, 0, local.offsets().unwrap(), Some(local)).unwrap();
        // two setbacks that differ are a station-by-station chamfer too (T-7073): changed to
        // them, it is still one, and taken with their offsets (refused with the old ones)
        let mut two = *blend.chamfer().unwrap();
        two.size = ChamferSize::Distances([0.2, 0.3]);
        assert!(chord(&k, 0, two.offsets().unwrap(), Some(two)).is_ok());
        assert!(matches!(
            chord(&k, 0, local.offsets().unwrap(), Some(two)),
            Err(SolidError::InvalidInput { .. })
        ));
        for size in [
            ChamferSize::Chord(0.2),
            ChamferSize::DistanceAngle {
                distance: 0.2,
                angle: 0.25 * crate::math::PI,
            },
        ] {
            let ordinary = ChamferDefinition::new(size, wedge).unwrap();
            let offsets = ordinary.offsets().unwrap();
            assert!(chord(&k, 0, offsets, Some(ordinary)).is_ok());
            let mut changed = *blend.chamfer().unwrap();
            changed.size = size;
            assert!(matches!(
                chord(&k, 0, offsets, Some(changed)),
                Err(SolidError::InvalidInput { .. })
            ));
        }
    }

    #[test]
    fn supports_nest_at_most_three_deep() {
        let k = Kernel::default();
        let mut support = Surface::from(blend(&k, 1, [1.0, 1.0], [2.0, 2.0], 1e-6).unwrap());
        for depth in 2..=4 {
            let other = Surface::from(square(2.0));
            let (leader, seed0, seed1) = (line(), line(), line());
            let input = BlendDefinitionInput {
                supports: [&support, &other],
                sides: [1.0, 1.0],
                offsets: [1.0, 1.0],
                law: None,
                order: 1,
                thumbweight: 0.0,
                leader: &leader,
                seeds: [&seed0, &seed1],
                bound: 1e-6,
                chamfer: None,
            };
            let made = ProceduralBlend::create(&k, &square(0.5), &input, |_, w| w < 1.0);
            if depth <= 3 {
                let made = made.unwrap();
                assert_eq!(made.depth(), depth);
                support = Surface::from(made);
            } else {
                assert!(made.is_err());
            }
        }
    }

    #[test]
    fn the_map_follows_reverse_reparameterize_and_swap() {
        let k = Kernel::default();
        let mut b = blend(&k, 1, [1.0, 1.0], [2.0, 2.0], 1e-6).unwrap();
        // the net's domain is [0, 1]^2; (s, t) = (u, v)
        let at = Point2::new(0.25, 0.75);
        assert_eq!(b.definition_parameters(at), at);
        b.reverse(SurfParamType::U).unwrap();
        assert_eq!(b.definition_parameters(Point2::new(0.75, 0.75)), at);
        b.reparameterize(&Extent2d::from_points(
            Point2::new(0.0, 0.0),
            Point2::new(2.0, 4.0),
        ))
        .unwrap();
        assert_eq!(b.definition_parameters(Point2::new(1.5, 3.0)), at);
        b.toggle_swap_uv_bit();
        assert_eq!(b.definition_parameters(Point2::new(3.0, 1.5)), at);
    }

    #[test]
    fn net_scopes_nest() {
        let k = Kernel::default();
        assert!(!NetScope::is_active(&k));
        {
            let _outer = NetScope::new(&k);
            {
                let _inner = NetScope::new(&k);
                assert!(NetScope::is_active(&k));
            }
            assert!(NetScope::is_active(&k));
        }
        assert!(!NetScope::is_active(&k));
    }

    #[test]
    fn a_copy_takes_a_new_serial_and_a_split_keeps_the_map() {
        let k = Kernel::default();
        let b = blend(&k, 1, [1.0, 1.0], [2.0, 2.0], 1e-6).unwrap();
        let c = b.copy(&k);
        assert!(!Arc::ptr_eq(&b.def.identity, &c.def.identity));
        assert!(b.same_definition(&k, &c).unwrap());
        let (l, r) = b.split_at(&k, 0.5, SurfParamType::U).unwrap();
        assert_eq!(
            l.definition_parameters(Point2::new(0.25, 0.5)),
            Point2::new(0.25, 0.5)
        );
        assert_eq!(
            r.definition_parameters(Point2::new(0.75, 0.5)),
            Point2::new(0.75, 0.5)
        );
    }

    #[test]
    fn ssi_derivative_order_bitwise_equality() {
        let k = Kernel::default();
        let s0 = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Point3::ZERO,
                Point3::new(0.0, 10.0, 0.0),
                Point3::new(0.0, 0.0, 10.0),
                Point3::new(0.0, 10.0, 10.0),
            )
            .unwrap(),
        );
        let s1 = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Point3::ZERO,
                Point3::new(0.0, 0.0, 10.0),
                Point3::new(10.0, 0.0, 0.0),
                Point3::new(10.0, 0.0, 10.0),
            )
            .unwrap(),
        );
        let leader = BSplineCurve::create_line_segment(
            3,
            Point3::new(2.0, 2.0, 0.0),
            Point3::new(2.0, 2.0, 10.0),
        )
        .unwrap();
        let seed0 = BSplineCurve::create_line_segment(
            3,
            Point3::new(0.2, 0.0, 0.0),
            Point3::new(0.2, 1.0, 0.0),
        )
        .unwrap();
        let seed1 = BSplineCurve::create_line_segment(
            3,
            Point3::new(0.0, 0.2, 0.0),
            Point3::new(1.0, 0.2, 0.0),
        )
        .unwrap();
        let input = BlendDefinitionInput {
            supports: [&s0, &s1],
            sides: [1.0, 1.0],
            offsets: [2.0, 2.0],
            law: None,
            order: 1,
            thumbweight: 0.0,
            leader: &leader,
            seeds: [&seed0, &seed1],
            bound: 1e-6,
            chamfer: None,
        };
        let blend = ProceduralBlend::create(&k, &square(0.5), &input, |_, w| w < 1.0).unwrap();
        for u in [0.0, 0.25, 0.37, 0.75, 1.0] {
            for v in [0.0, 0.25, 0.61, 0.75, 1.0] {
                let uv = Point2::new(u, v);
                let flags = EvaluateFlags {
                    only_upper_half: true,
                    ..EvaluateFlags::default()
                };
                let a = blend.evaluate(&k, uv, 1, 1, flags).unwrap();
                let b = blend.evaluate(&k, uv, 2, 2, flags).unwrap();
                for (i, j) in [(0, 0), (1, 0), (0, 1)] {
                    let a = a[i][j];
                    let b = b[i][j];
                    assert_eq!(
                        [a.x.to_bits(), a.y.to_bits(), a.z.to_bits()],
                        [b.x.to_bits(), b.y.to_bits(), b.z.to_bits()],
                        "blend uv={uv:?}, entry=({i},{j})"
                    );
                }
            }
        }
    }

    #[test]
    fn inside_a_net_scope_it_evaluates_as_its_net() {
        let k = Kernel::default();
        let b = Surface::from(blend(&k, 1, [1.0, 1.0], [2.0, 2.0], 1e-6).unwrap());
        let uv = Point2::new(0.5, 0.5);
        // outside a scope the definition is solved: two parallel planes 1 apart hold no
        // ball of radius 2, so its station does not solve
        assert!(b.evaluate_point(&k, uv).is_err());
        let _scope = NetScope::new(&k);
        let p = b.evaluate_point(&k, uv).unwrap();
        assert!((p.z - 0.5).abs() < 1e-12);
    }

    /// #2510: a scope's tolerance decides. Two parallel planes 1 apart hold no ball of
    /// radius 2, so the definition's station does not solve: an evaluation that goes to S
    /// fails, one the net answers is the net's point. A request at or above the bound is
    /// the net's, one below it S's; the innermost scope decides and its end restores the
    /// one around it; an exact scope takes S inside any.
    #[test]
    fn the_scope_s_tolerance_against_the_bound_picks_the_net_or_s() {
        let k = Kernel::default();
        let bound = 1e-6;
        let b = Surface::from(blend(&k, 1, [1.0, 1.0], [2.0, 2.0], bound).unwrap());
        let uv = Point2::new(0.5, 0.5);
        let on_net = |k: &Kernel| b.evaluate_point(k, uv).is_ok();
        assert!(!on_net(&k), "outside every scope: S");
        k.blend_counts.set(BlendCounts::default());
        {
            let _at = NetScope::within(&k, bound);
            assert!(on_net(&k), "a request at the bound: the net");
            {
                let _below = NetScope::within(&k, 0.5 * bound);
                assert!(!on_net(&k), "a request below the bound: S");
                let _above = NetScope::within(&k, 2.0 * bound);
                assert!(on_net(&k), "the innermost decides");
            }
            assert!(on_net(&k), "an inner scope's end restores the outer");
            let _exact = NetScope::exact(&k);
            assert!(!on_net(&k), "exact: S");
        }
        assert!(!on_net(&k), "every scope ended: S");
        let c = k.blend_counts.get();
        assert_eq!((c.net_evaluations, c.evaluations), (3, 3));
        // a tolerance that is no positive number asks for S
        for t in [0.0, -1.0, f64::NAN] {
            let _s = NetScope::within(&k, t);
            assert!(!on_net(&k), "{t}");
        }
        // the kernel-changing form restores the scope around it
        let mut k = k;
        let inside = NetScope::within_mut(&mut k, bound, |k| {
            (NetScope::tolerance(k), b.evaluate_point(k, uv).is_ok())
        });
        assert_eq!(inside, (bound, true));
        assert_eq!(NetScope::tolerance(&k), 0.0);
        assert!(NetScope::with_net(&k, || on_net(&k)));
        assert!(!NetScope::with_tolerance(&k, 0.5 * bound, || on_net(&k)));
    }

    /// `TurnToNURBS`'s `new SmBSplineSurface(*pBSS)` slices a blend to its net (fork
    /// 0136260: type 15002, the net's point), and the offset surface's NURB of a blend
    /// base is the net's; before, a blend face was kept and an offset of one refused.
    #[test]
    fn turn_to_nurbs_takes_the_net() {
        let k = Kernel::default();
        let pb = blend(&k, 1, [1.0, -1.0], [2.0, 2.0], 1e-6).unwrap();
        let net = pb.net().clone();
        let s = Surface::from(pb);
        let got = crate::topology::brep::p3::with_nurb(&k, &s)
            .unwrap()
            .unwrap();
        assert!(matches!(got, std::borrow::Cow::Borrowed(_)));
        let uv = Point2::new(0.3, 0.4);
        assert_eq!(
            got.evaluate_point(uv).unwrap(),
            net.evaluate_point(uv).unwrap()
        );
    }

    #[test]
    fn certified_net_bound_rejects_uncertified_blend_and_covering_scope() {
        let k = Kernel::default();
        let mut pb = blend(&k, 1, [1.0, -1.0], [2.0, 2.0], 1e-6).unwrap();
        let bound = pb.bound();
        let certified_surf = Surface::from(pb.clone());
        assert_eq!(
            crate::heal::gap::certified_net_bound(&k, &certified_surf),
            Some(bound)
        );
        // When the active NetScope already answers from the net, return None so callers
        // do not re-enter NetScope redundantly.
        assert_eq!(
            NetScope::with_net(&k, || crate::heal::gap::certified_net_bound(
                &k,
                &certified_surf
            )),
            None
        );
        // An uncertified blend holds only an estimated bound and must fall through to exact S.
        pb.mark_uncertified();
        let uncertified_surf = Surface::from(pb);
        assert_eq!(
            crate::heal::gap::certified_net_bound(&k, &uncertified_surf),
            None
        );
    }

    #[test]
    fn the_crease_threshold_is_a_lower_bound_on_the_g1_sine() {
        let library = det::sin(crate::geom::tol::ANG_TOL_DEG * (std::f64::consts::PI / 180.0));
        let lower = sin_turn_lower();
        assert!(lower < library, "{lower} {library}");
        assert!(lower > library * (1.0 - 1e-10), "{lower} {library}");
    }

    /// The bound of the chord's normal turn before the rounding was counted, for two
    /// constant normals (`p == q`, so each distance was the normal's length).
    fn uncounted_sine(a: Vec3, b: Vec3) -> f64 {
        a.cross(b).length() / (a.length() * b.length())
    }

    #[test]
    fn a_knot_at_the_crease_threshold_is_listed() {
        // normals (0, 0, 1) before and (x, 0, 1) after: the largest x whose uncounted
        // bound was at most the library sine of the G1 angle skipped the split; the counted
        // bound must list it
        let library = det::sin(crate::geom::tol::ANG_TOL_DEG * (std::f64::consts::PI / 180.0));
        let a = Vec3::new(0.0, 0.0, 1.0);
        let mut x = det::tan(crate::geom::tol::ANG_TOL_DEG * (std::f64::consts::PI / 180.0));
        for _ in 0..200 {
            x = down(x);
        }
        let mut last = None;
        for _ in 0..400 {
            if uncounted_sine(a, Vec3::new(x, 0.0, 1.0)) <= library {
                last = Some(x);
            }
            x = up(x);
        }
        let x = last.unwrap();
        let b = Vec3::new(x, 0.0, 1.0);
        assert!(uncounted_sine(a, b) <= library);
        let counted = normal_turn_sine([a, a], 0.0, [b, b], 0.0).unwrap();
        assert!(counted > sin_turn_lower(), "{counted}");
        // and a clearly smooth knot (a quarter of the angle) is still skipped
        let smooth = Vec3::new(x * 0.25, 0.0, 1.0);
        let counted = normal_turn_sine([a, a], 0.0, [smooth, smooth], 0.0).unwrap();
        assert!(counted < sin_turn_lower(), "{counted}");
    }

    #[test]
    fn the_normals_rounding_radius_widens_the_bound() {
        let chord = Vec3::new(2.0, 0.0, 0.0);
        let (normals, e) = rounded_normals(chord, [Vec3::new(0.0, 3.0, 0.0); 2]);
        assert_eq!(normals, [Vec3::new(0.0, 0.0, 6.0); 2]);
        // 1.5 γ_4 L(C) L(V), rounded outward
        let want = 1.5 * crate::nurbs::math::gamma(4) * 6.0;
        assert!(e >= want && e < want * (1.0 + 1e-14), "{e} {want}");
        // a step shorter than TINY gives no radius
        let (_, e) = rounded_normals(chord, [Vec3::new(0.0, 1e-61, 0.0); 2]);
        assert_eq!(e, f64::INFINITY);
        // a smooth knot is skipped with a radius of rounding size, listed with one that
        // could turn the normals past the angle
        let a = Vec3::new(0.0, 0.0, 1.0);
        let b = Vec3::new(1e-3, 0.0, 1.0);
        let tight = normal_turn_sine([a, a], 1e-15, [b, b], 1e-15).unwrap();
        assert!(tight < sin_turn_lower(), "{tight}");
        let wide = normal_turn_sine([a, a], 1e-2, [b, b], 0.0).unwrap();
        assert!(wide > sin_turn_lower(), "{wide}");
    }

    #[test]
    fn the_segment_distance_bound_is_below_and_near_the_distance() {
        let sqrt2 = 2.0_f64.sqrt();
        for (p, q, d) in [
            // the foot inside, before p, past q; one point
            (Vec3::new(-1.0, 1.0, 0.0), Vec3::new(1.0, 1.0, 0.0), 1.0),
            (Vec3::new(1.0, 1.0, 0.0), Vec3::new(3.0, 1.0, 0.0), sqrt2),
            (Vec3::new(-3.0, 1.0, 0.0), Vec3::new(-1.0, 1.0, 0.0), sqrt2),
            (Vec3::new(0.0, 0.0, 2.0), Vec3::new(0.0, 0.0, 2.0), 2.0),
            // normals of one direction, lengths 1 and 2: the line passes the origin
            (Vec3::new(1.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0), 1.0),
            // nearly equal: the triangle inequality holds it up
            (Vec3::new(0.0, 0.0, 1.0), Vec3::new(1e-17, 0.0, 1.0), 1.0),
        ] {
            let low = segment_distance_lower(p, q);
            assert!(low <= d && low > d * (1.0 - 1e-14), "{p:?} {q:?} {low} {d}");
        }
    }

    /// A round's net bent at a station, its rails turning there: degree 1 along the rails,
    /// so each interior knot is a C0 station. The knot is listed where the rails turn by
    /// more than the check's [`crate::geom::tol::ANG_TOL_DEG`] (the 1.6 degrees of the arch
    /// running into its leaning sides), and not where they run straight on or turn by less.
    #[test]
    fn a_round_is_split_where_its_rails_turn_past_the_checks_angle() {
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::{CPoint, NOW};
        let k = Kernel::default();
        let net = |degrees: f64| {
            let (s, c) = det::sin_cos(degrees.to_radians());
            let rail = NlCurve::new(
                vec![
                    CPoint::new(0.0, 0.0, 0.0, NOW),
                    CPoint::new(5.0, 0.0, 0.0, NOW),
                    CPoint::new(5.0 + 5.0 * c, 5.0 * s, 0.0, NOW),
                ],
                1,
                vec![0.0, 0.0, 0.5, 1.0, 1.0],
            )
            .unwrap();
            let mut rail = BSplineCurve::from_gw_nurb(3, &rail);
            BSplineSurface::create_linear_sweep(&mut rail, Vec3::new(0.0, 0.0, 1.0)).unwrap()
        };
        let creases = |degrees: f64| {
            let s0 = Surface::from(square(0.0));
            let s1 = Surface::from(square(1.0));
            let (leader, seed0, seed1) = (line(), line(), line());
            let input = BlendDefinitionInput {
                supports: [&s0, &s1],
                sides: [1.0, 1.0],
                offsets: [2.0, 2.0],
                law: None,
                order: 1,
                thumbweight: 0.0,
                leader: &leader,
                seeds: [&seed0, &seed1],
                bound: 1e-6,
                chamfer: None,
            };
            let pb = ProceduralBlend::create(&k, &net(degrees), &input, |_, w| w < 1.0).unwrap();
            let (u, v) = pb.rail_creases().unwrap();
            u.into_iter().chain(v).collect::<Vec<f64>>()
        };
        assert_eq!(creases(1.6), [0.5]);
        assert_eq!(creases(-1.6), [0.5]);
        assert_eq!(creases(20.0), [0.5]);
        assert_eq!(creases(0.0), Vec::<f64>::new());
        assert_eq!(creases(0.1), Vec::<f64>::new());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
