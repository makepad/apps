
    use super::*;
    use crate::geom::extent2d::Extent2d;
    use crate::math::Vec2;
    use crate::surface::plane::Plane;

    /// #32976: the spans left unproved round by round, as measured on variable rounds. A proof
    /// that does not close in is given up after three rounds of halving that did not help, or
    /// two that nearly doubled them; one that closes is not, however many it starts from.
    #[test]
    fn a_proof_that_does_not_close_in_is_given_up() {
        let stops_after = |rounds: &[usize]| {
            let mut seen = UnprovedRounds::default();
            rounds.iter().position(|&now| seen.stuck_after(now))
        };
        for (stuck, at) in [
            // knife edges between two bars
            (&[38, 67, 133, 265, 529][..], 2),
            (&[36, 65, 116, 230, 460], 2),
            (&[33, 46, 87, 172, 344], 3),
            (&[34, 62, 89, 138, 261], 3),
            (&[5, 6, 7, 13, 25, 48], 3),
            (&[15, 2, 3, 4, 6, 9, 17, 30], 5),
            (&[23, 35, 24, 19, 12, 12, 12, 14, 19], 7),
        ] {
            assert_eq!(stops_after(stuck), Some(at), "{stuck:?}");
        }
        for closes in [
            // rims cut by notches
            &[64, 0][..],
            &[48, 0],
            // half bores and knife edges
            &[10, 0, 0, 0,],
            &[22, 28, 30, 0, 0],
            &[15, 22, 14, 5, 4, 2],
            &[14, 22, 14, 10, 8, 5],
            &[17, 14, 14, 6, 4, 2, 0],
            &[22, 18, 13, 5, 2, 1, 1, 1, 1, 1],
            &[21, 16, 13, 9, 5, 4, 1, 0],
        ] {
            assert_eq!(stops_after(closes), None, "{closes:?}");
        }
    }

    /// A curved patch: one bicubic span over [0, 1] x [0, 1].
    fn dome() -> Surface {
        use crate::nurbs::math::{CPoint, NOW};
        let net: Vec<Vec<CPoint>> = (0..4_u32)
            .map(|i| {
                (0..4_u32)
                    .map(|j| {
                        let (x, y) = (f64::from(i) / 3.0, f64::from(j) / 3.0);
                        let z = 0.5 * (det::powi(x - 0.5, 2) + det::powi(y - 0.5, 2)) + 0.3 * x * y;
                        CPoint::new(x, y, z, NOW)
                    })
                    .collect()
            })
            .collect();
        let knots = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        Surface::from(BSplineSurface::from_data(3, 3, 3, 3, 7, 7, &net, &knots, &knots).unwrap())
    }

    /// Past its face's domain a section's station is solved on the surface the trace rolled
    /// the ball on: the offset's extension of its base. There the face's point with the
    /// offset distance along its normal is the ball's centre the offset gives; the base's
    /// own end span carried on is another surface, whose foot misses that centre (a
    /// curvature-continuous round run on past the open ends of two lofted sheets was refused
    /// for it).
    #[test]
    fn past_its_face_a_section_rolls_on_the_offset_s_extension() {
        let k = Kernel::default();
        let d = 0.25;
        let mut offset =
            OffsetSurface::new(&k, d, dome(), true, crate::geom::extent2d::SS_NONE).unwrap();
        offset.set_allow_extension(true);
        let past = Point2::new(1.6, 0.4);
        // the trace's ball centre there, on the offset, which extends its base to reach it
        let centre = offset.evaluate_point(&k, past).unwrap();
        let miss = |s: &Surface| -> f64 {
            let p = surface_partials(&k, s, past, 1).unwrap();
            let foot = vec3(p.at(0, 0));
            let n = vec3(p.at(1, 0)).cross(vec3(p.at(0, 1))).unitize().unwrap();
            (foot + n * d)
                .distance(centre)
                .min((foot - n * d).distance(centre))
        };
        let faced = Surface::from(offset.clone());
        let face = face_of(&faced);
        assert!(miss(&face) < 1e-9, "the extension's foot: {}", miss(&face));
        assert!(
            miss(&dome()) > 1e-2,
            "the base carried on: {}",
            miss(&dome())
        );
    }

    fn plane(x_axis: Vec3, y_axis: Vec3) -> Surface {
        Surface::from(Plane::new(
            Vec3::ZERO,
            x_axis,
            y_axis,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-10.0, -10.0, 10.0, 10.0),
        ))
    }

    /// `EqualAreaThumbweight` for orders 2 to 4 over wedges from 0.3 to 3 radians: the
    /// values fork d01d7b0 gives (built locally, `-ffp-contract=off`), bit for bit; the
    /// wedges too shut for any thumbweight are refused, as there. At a square corner the
    /// section takes off what the circle does, `(1 - pi/4) r^2` (closed form).
    /// The fork's `EqualAreaThumbweight` at 7102bc5 (b9d6a72's bracket below -1, the
    /// closed-form integrand and the `sin`/`cos` target; built locally, `SMLib` and `SM_API`
    /// only, and run on these inputs): every value bit for bit. Before b9d6a72 the sharp
    /// wedges (0.05, 0.3, 1.0) had none.
    #[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
    #[test]
    fn equal_area_thumbweights_are_the_fork_s() {
        let al = [
            0.05,
            0.3,
            1.0,
            core::f64::consts::FRAC_PI_2,
            2.0,
            2.5,
            3.0,
            3.1,
        ];
        let fork: [[f64; 8]; 3] = [
            [
                -40.158432198687606,
                -5.9593132523273784,
                -1.2200674332497643,
                -0.52521240458755813,
                -0.29072725674815347,
                -0.1505880430432826,
                -0.097163726970223796,
                -0.094769962349426001,
            ],
            [
                -41.536688806991449,
                -6.1966199386802323,
                -1.299175030152564,
                -0.58094928730219575,
                -0.3385247245324452,
                -0.19361792885821072,
                -0.13837023281846145,
                -0.13589468192029808,
            ],
            [
                -42.664956195284432,
                -6.3873279899518245,
                -1.3609708400917411,
                -0.62397886337619157,
                -0.37522338561877655,
                -0.22652960634299257,
                -0.16983693311526854,
                -0.16729661577416338,
            ],
        ];
        for (n, row) in (2..=4).zip(fork) {
            for (&alpha, want) in al.iter().zip(row) {
                let got = GnSectionFsg::equal_area_thumbweight(n, alpha).unwrap();
                assert_eq!(got.to_bits(), want.to_bits(), "n {n} alpha {alpha}: {got}");
            }
        }
        for alpha in al {
            assert!(GnSectionFsg::equal_area_thumbweight(1, alpha).is_err());
            assert!(GnSectionFsg::equal_area_thumbweight(5, alpha).is_err());
        }
        assert!(GnSectionFsg::equal_area_thumbweight(2, 0.0).is_err());
        assert!(GnSectionFsg::equal_area_thumbweight(2, PI).is_err());

        // a square corner: half the integral is the area over r^2, 1 - pi/4 (closed form)
        for n in 2..=GN_MAX_ORDER {
            let w = GnSectionFsg::equal_area_thumbweight(n, core::f64::consts::FRAC_PI_2).unwrap();
            let area = 0.5 * gn_area_sum(n, w);
            assert!((area - (1.0 - PI / 4.0)).abs() < 1e-12, "n {n}: {area}");
        }

        // at a station: the radii at a right angle (cos 0) give the square corner's w; a
        // thumbweight given is kept
        let k = Kernel::default();
        let g = GnSectionFsg::new(2, GN_DEFAULT_THUMBWEIGHT);
        assert_eq!(
            g.thumbweight_at(&k, 0.0).unwrap().to_bits(),
            (-0.52521240458755813_f64).to_bits()
        );
        assert_eq!(g.thumbweight, GN_THUMBWEIGHT_EQUAL_AREA);
        assert_eq!(
            GnSectionFsg::new(2, 0.3).thumbweight_at(&k, 0.7).unwrap(),
            0.3
        );
        // radii that coincide or oppose: no wedge
        assert!(g.thumbweight_at(&k, 1.0).is_err());
        assert!(g.thumbweight_at(&k, -1.0).is_err());
    }

    /// The marker, passed by name, selects the equal area section: its thumbweight is
    /// resolved from each station's wedge. A caller still passing the marker's value from
    /// before b9d6a72 (-2) gets an ordinary section of that fixed thumbweight instead.
    #[test]
    fn the_equal_area_marker_selects_the_equal_area_section() {
        let k = Kernel::default();
        let marked = GnSectionFsg::new(2, GN_THUMBWEIGHT_EQUAL_AREA);
        let square = GnSectionFsg::equal_area_thumbweight(2, core::f64::consts::FRAC_PI_2).unwrap();
        let sixty = GnSectionFsg::equal_area_thumbweight(2, PI / 3.0).unwrap();
        // radii at a right angle (cos 0): the square corner's; at 120 degrees: the 60 degree wedge's
        assert_eq!(
            marked.thumbweight_at(&k, 0.0).unwrap().to_bits(),
            square.to_bits()
        );
        assert!((marked.thumbweight_at(&k, -0.5).unwrap() - sixty).abs() < 1e-12);
        assert!((square - sixty).abs() > 0.1);
        assert_eq!(
            GN_DEFAULT_THUMBWEIGHT.to_bits(),
            GN_THUMBWEIGHT_EQUAL_AREA.to_bits()
        );
        // the stale value is an ordinary thumbweight, kept at every station
        let stale_marker = -2.0;
        let stale = GnSectionFsg::new(2, stale_marker);
        assert!(GnSectionFsg::is_valid(2, stale_marker));
        assert_eq!(stale.thumbweight_at(&k, 0.0).unwrap(), stale_marker);
        assert_eq!(stale.thumbweight_at(&k, -0.5).unwrap(), stale_marker);
    }

    /// b8ec238 (smlib#109): each order and u is solved once, and a kept thumbweight is
    /// the solve's, bit for bit. A solve that fails is not kept.
    #[test]
    fn equal_area_thumbweights_are_solved_once_each() {
        let k = Kernel::default();
        let us = [0.3, core::f64::consts::FRAC_PI_4, 1.2];
        for _ in 0..3 {
            for n in 2..=GN_MAX_ORDER {
                for u in us {
                    let w = gn_equal_area_w(&k, n, u).unwrap();
                    assert_eq!(w.to_bits(), gn_equal_area_w_solve(n, u).unwrap().to_bits());
                }
            }
        }
        assert_eq!(k.blend_counts.get().area_roots, 9);
        assert_eq!(k.blend_w_memo.borrow().len(), 9);
        // the next u up is another root
        let next = f64::from_bits(0.3_f64.to_bits() + 1);
        let _ = gn_equal_area_w(&k, 2, next).unwrap();
        assert_eq!(k.blend_counts.get().area_roots, 10);
        // no wedge: an error each time, solved each time
        assert!(gn_equal_area_w(&k, 2, 0.0).is_err());
        assert!(gn_equal_area_w(&k, 2, 0.0).is_err());
        assert_eq!(k.blend_counts.get().area_roots, 12);
        assert_eq!(k.blend_w_memo.borrow().len(), 10);
    }

    /// b8ec238: the outermost operation scope empties the memo as it opens; a nested one
    /// keeps it, and so does the end of a scope.
    #[test]
    fn an_operation_scope_starts_the_memo_afresh() {
        let k = Kernel::default();
        let _ = gn_equal_area_w(&k, 2, 0.5).unwrap();
        {
            let _outer = OperationScope::new(&k);
            assert!(k.blend_w_memo.borrow().is_empty());
            let _ = gn_equal_area_w(&k, 2, 0.5).unwrap();
            {
                let _inner = OperationScope::new(&k);
                assert_eq!(k.blend_w_memo.borrow().len(), 1);
                let _ = gn_equal_area_w(&k, 2, 0.5).unwrap();
            }
            assert_eq!(k.blend_w_memo.borrow().len(), 1);
        }
        assert_eq!(k.blend_w_memo.borrow().len(), 1);
        assert_eq!(k.blend_counts.get().area_roots, 2);
        let _again = OperationScope::new(&k);
        assert!(k.blend_w_memo.borrow().is_empty());
    }

    #[test]
    fn valid_orders_and_thumbweights() {
        assert!(GnSectionFsg::is_valid(2, 0.0));
        assert!(GnSectionFsg::is_valid(4, 0.999));
        assert!(!GnSectionFsg::is_valid(1, 0.0));
        assert!(!GnSectionFsg::is_valid(5, 0.0));
        assert!(!GnSectionFsg::is_valid(2, 1.0));
        // the fork's b9d6a72 (its IsValid at 7102bc5, run): any finite w below 1, and the
        // equal area default 2
        assert!(GnSectionFsg::is_valid(2, -0.1));
        assert!(GnSectionFsg::is_valid(2, -1.0));
        assert!(GnSectionFsg::is_valid(2, -5.0));
        assert!(GnSectionFsg::is_valid(2, -1e300));
        assert!(GnSectionFsg::is_valid(2, -2.0));
        assert!(GnSectionFsg::is_valid(2, GN_THUMBWEIGHT_EQUAL_AREA));
        assert!(!GnSectionFsg::is_valid(2, f64::NEG_INFINITY));
        assert!(!GnSectionFsg::is_valid(2, f64::NAN));
        let g = GnSectionFsg::new(3, 0.25);
        assert_eq!(g.certified_bound, -1.0);
        assert_eq!(g.certified_spans, 0);
    }

    /// Two planes: the feet are linear in tau, so `c_i,n+1 = 0` and `T_o(0)` is the edge's
    /// point, on face i: the `t^(n+1)` coefficient vanishes and the contact is of order
    /// n + 2 on both faces (the fork's `ContactOrderAt` note), at a square corner and at
    /// 60 degrees, for every order and a thumbweight.
    #[test]
    fn two_planes_meet_the_section_at_order_n_plus_2() {
        let k = Kernel::default();
        let r = 1.5;
        let (c, s60) = (0.5_f64, 3.0_f64.sqrt() / 2.0);
        // face 1: z = 0 (normal +z); face 2: the plane through the y axis at angle a to it
        for (dir2, center) in [
            (Vec3::Z, Vec3::new(r, 0.0, r)),
            // the second face along (c, 0, s60): the ball's centre on the bisector at
            // distance r from both
            (
                Vec3::new(c, 0.0, s60),
                Vec3::new(r / det::tan(30.0_f64.to_radians()), 0.0, r),
            ),
        ] {
            let f1 = plane(Vec3::X, Vec3::Y);
            let f2 = plane(Vec3::Y, dir2);
            let leader =
                BSplineCurve::create_line_segment(3, center, center + Vec3::new(0.0, 4.0, 0.0))
                    .unwrap();
            let s = 0.5;
            let m = center + Vec3::new(0.0, 2.0, 0.0);
            let rho1 = Vec3::new(m.x, m.y, 0.0);
            // the foot on face 2 along its direction, at the centre's projection
            let t2 = m.x * dir2.x + m.z * dir2.z;
            let rho2 = Vec3::new(t2 * dir2.x, m.y, t2 * dir2.z);
            assert!(((m - rho1).length() - r).abs() < 1e-12);
            assert!(((m - rho2).length() - r).abs() < 1e-12);
            let seed = [rho1.x, rho1.y, m.y, t2];
            for n in 2..=GN_MAX_ORDER {
                for w in [0.0, 0.3] {
                    let g = GnSectionFsg::new(n, w);
                    for rail in 0..2 {
                        let order = g
                            .contact_order_at(&k, [&f1, &f2], &leader, s, seed, [rho1, rho2], rail)
                            .unwrap();
                        assert_eq!(order, n + 2, "n {n} w {w} rail {rail}");
                    }
                }
            }
        }
    }

    #[test]
    fn spans_that_are_not_the_stations_are_a_typed_failure() {
        let error = net_of_spans(&[0.0], &[(Vec::new(), Vec::new())], 3).unwrap_err();
        assert!(
            matches!(error.blend_failure(), Some(BlendFailure::Defect { .. })),
            "{error:?}"
        );
        assert_eq!(error.upstream_status(), Some(crate::error::SM_ERR));
    }

    /// The certificate's work budget ([`GN_HALVING_BUDGET`], [`GN_HALVINGS_PER_SPAN`]): the
    /// ball of radius 2 at the root of a cylinder of radius 8 standing on a plane (as in
    /// `tests/issue_2690_uv_bound_stretched_face.rs`), certified at 1e-4 after halving `h` = 29
    /// spans of its one first span (measured). With a budget of exactly `h` (`h - 15` beyond the
    /// per-span allowance) it builds the same certificate; with one less the round that would
    /// pass it is refused as not certified ([`BlendFailure::NotCertified`], status `SM_ERR`),
    /// and no fallback may swallow the refusal. On its own thread with a larger stack: the
    /// build's frames are deep for the 2 MiB of a plain `cargo test` thread.
    #[test]
    fn a_certificate_past_its_work_budget_is_refused_not_certified() {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| work_budget_case(1, 1e-4))
            .unwrap()
            .join()
            .unwrap();
    }

    /// #32976: a short proof builds the round to the same target, and is refused as not certified
    /// once it has enclosed more pieces than it may.
    #[test]
    fn a_short_proof_builds_the_round_or_stops_at_its_pieces() {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                let k = Kernel::default();
                let round = |short: Option<usize>| {
                    let budget = GN_HALVING_BUDGET;
                    round_at_cylinder_root_proved(&k, 1, 1e-4, 1.0, budget, &[0.0, 1.0], short)
                };
                let shortly =
                    GnSectionFsg::circle(ArcSection::default()).proving_shortly(GN_SHORT_PIECES);
                assert_eq!(shortly.short, Some(GN_SHORT_PIECES));
                let (built, g) = round(shortly.short);
                built.unwrap();
                assert!(g.certified_bound <= 0.1 * 1e-4);
                let needed = g.pieces;
                assert!(needed > 4 && needed <= GN_SHORT_PIECES, "{needed}");
                assert!(round(Some(needed)).0.is_ok());
                let (refused, g) = round(Some(needed - 1));
                assert!(g.pieces >= needed);
                let error = refused.unwrap_err();
                assert!(
                    matches!(
                        error.blend_failure(),
                        Some(BlendFailure::NotCertified { .. })
                    ),
                    "{error:?}"
                );
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// A round that halves every first span through two full levels builds on the per-span
    /// part of the budget alone ([`GN_HALVINGS_PER_SPAN`], fifteen halvings per first span): the
    /// same ball with 15 knots inserted in its centre line (16 first spans, the same geometry)
    /// at 1e-6 halves each first span and then both its halves, 48 halvings, and builds with
    /// the fixed part [`GN_HALVING_BUDGET`] set to 0. That is the budget a round on many first
    /// spans gets past its fixed 128, so a long round needing two levels everywhere is not
    /// refused however many first spans it has (two halvings per first span would refuse it
    /// once it has more than 128).
    #[test]
    fn a_round_halving_every_first_span_twice_builds_on_the_per_span_part_alone() {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                let (built, g) = budget_round(16, 1e-6, 1.0, 0);
                built.unwrap();
                let first = g.certified_spans - g.halvings;
                assert_eq!((first, g.halvings), (16, 3 * 16));
                assert_eq!(GN_HALVINGS_PER_SPAN, 15);
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// The same round with the model and its tolerance scaled by 8 (exact in binary): the
    /// same first spans and halvings, so the budget, which counts them, does not depend on
    /// the model's size.
    #[test]
    fn a_certificate_s_work_is_the_same_for_a_model_scaled_with_its_tolerance() {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                let (a, ga) = budget_round(1, 1e-3, 1.0, GN_HALVING_BUDGET);
                let (b, gb) = budget_round(1, 1e-3, 8.0, GN_HALVING_BUDGET);
                a.unwrap();
                b.unwrap();
                assert!(ga.halvings > 0);
                assert_eq!(
                    (ga.halvings, ga.certifications, ga.certified_spans),
                    (gb.halvings, gb.certifications, gb.certified_spans)
                );
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// The fillet foot stays at z = 2 on the cylinder. Its knot at z = 5 is never crossed.
    #[test]
    fn a_fillet_foot_skips_the_turn_test_for_a_knot_line_it_never_crosses() {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                let k = Kernel::default();
                let tol = 1e-3;
                let (built, section) =
                    round_at_cylinder_root(&k, 4, tol, 1.0, GN_HALVING_BUDGET, &[0.0, 0.5, 1.0]);
                assert!(built.unwrap().procedural_blend().is_some());
                assert!(section.certified_bound <= 0.1 * tol);
                assert_eq!(k.work_counters.blend_knot_line_checks(), 0);
            })
            .unwrap()
            .join()
            .unwrap();
    }

    fn budget_round(
        knots: usize,
        tol: f64,
        scale: f64,
        budget: usize,
    ) -> (Result<Surface>, GnSectionFsg) {
        round_at_cylinder_root(&Kernel::default(), knots, tol, scale, budget, &[0.0, 1.0])
    }

    /// The ball of radius 2 on the plane z = 0 and outside a cylinder of radius 8 about the z
    /// axis, over a quarter turn, its centre line with `knots - 1` knots inserted, the model
    /// and its tolerance scaled by `scale`, certified with a fixed part `budget`.
    fn round_at_cylinder_root(
        k: &Kernel,
        knots: usize,
        tol: f64,
        scale: f64,
        budget: usize,
        wall_knots: &[f64],
    ) -> (Result<Surface>, GnSectionFsg) {
        round_at_cylinder_root_proved(k, knots, tol, scale, budget, wall_knots, None)
    }

    /// [`round_at_cylinder_root`] with the short proof's pieces.
    fn round_at_cylinder_root_proved(
        k: &Kernel,
        knots: usize,
        tol: f64,
        scale: f64,
        budget: usize,
        wall_knots: &[f64],
        short: Option<usize>,
    ) -> (Result<Surface>, GnSectionFsg) {
        use crate::geom::vector3d::Point3;
        use crate::nurbs::b_spline_curve::{BSplineCurveForm, CanonicalData, KnotType};
        use crate::nurbs::b_spline_surface::{
            BSplineSurface, BSplineSurfaceForm, CanonicalSurfaceData,
        };
        let quarter = |dim: u64, r: f64, z: f64, [ax, bx]: [f64; 2], [ay, by]: [f64; 2]| {
            let p = |x: f64, y: f64| Point3::new(ax * x + bx, ay * y + by, z);
            let w = 0.5_f64.sqrt();
            BSplineCurve::create_canonical(&CanonicalData {
                dim,
                degree: 2,
                control_points: &[p(r, 0.0), p(r, r), p(0.0, r)],
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[3, 3],
                knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: Some(&[1.0, w, 1.0]),
                trim: None,
            })
            .unwrap()
        };
        let surface = |du: usize, v_knots: &[f64], cps: &[Point3], weights: Option<&[f64]>| {
            let mut v_multiplicities = vec![1; v_knots.len()];
            v_multiplicities[0] = 2;
            *v_multiplicities.last_mut().unwrap() = 2;
            Surface::from(
                BSplineSurface::create_canonical(&CanonicalSurfaceData {
                    u_degree: du,
                    v_degree: 1,
                    control_points: cps,
                    form: BSplineSurfaceForm::Unspecified,
                    u_multiplicities: &[du + 1, du + 1],
                    v_multiplicities: &v_multiplicities,
                    u_knots: &[0.0, 1.0],
                    v_knots,
                    knot_type: KnotType::Unspecified,
                    weights,
                    uv_domain: None,
                })
                .unwrap(),
            )
        };
        let c = scale;
        let (wall, rc) = (8.0, 10.0);
        let w = 20.0 * c;
        let plate = surface(
            1,
            &[0.0, 1.0],
            &[
                Point3::new(-w, -w, 0.0),
                Point3::new(-w, w, 0.0),
                Point3::new(w, -w, 0.0),
                Point3::new(w, w, 0.0),
            ],
            None,
        );
        let (mut cps, mut ws) = (Vec::new(), Vec::new());
        let h = 0.5_f64.sqrt();
        for (p, wi) in [(wall, 0.0), (wall, wall), (0.0, wall)]
            .into_iter()
            .zip([1.0, h, 1.0])
        {
            for &v in wall_knots {
                cps.push(Point3::new(c * p.0, c * p.1, c * (10.0 * v)));
                ws.push(wi);
            }
        }
        let cylinder = surface(2, wall_knots, &cps, Some(&ws));
        let id = [1.0, 0.0];
        let mut center = quarter(3, rc * c, 2.0 * c, id, id);
        let inner: Vec<f64> = (1..knots).map(|i| i as f64 / knots as f64).collect();
        center.insert_knots(&inner).unwrap();
        let mut rail1 = quarter(3, rc * c, 0.0, id, id);
        let mut rail2 = quarter(3, wall * c, 2.0 * c, id, id);
        let mut uv1 = quarter(2, rc * c, 0.0, [0.5 / w, 0.5], [0.5 / w, 0.5]);
        let mut uv2 = BSplineCurve::create_line_segment(
            2,
            Point3::new(0.0, 0.2, 0.0),
            Point3::new(1.0, 0.2, 0.0),
        )
        .unwrap();
        let mut g = GnSectionFsg::circle(ArcSection {
            approximate_arcs: false,
            ..ArcSection::default()
        });
        assert_eq!(g.halving_budget, GN_HALVING_BUDGET);
        g.halving_budget = budget;
        g.short = short;
        let built = g.build_with_radius(
            k,
            &center,
            [&mut rail1, &mut rail2],
            tol * c,
            [&plate, &cylinder],
            [&mut uv1, &mut uv2],
            false,
            2.0 * c,
        );
        (built, g)
    }

    /// The walk takes a span's certificate worked out ahead only from the start it gives
    /// the span, where the span reads its start, and from any start where it does not
    /// (it inherits a level that covers it); the span's other certificates are dropped.
    #[test]
    fn the_walk_takes_a_span_worked_out_ahead_only_from_its_own_start() {
        let made = |start: u32, bound: f64| {
            (
                SpanAhead {
                    start,
                    bound: Ok(bound),
                    first: Some(start + 1),
                    kept: None,
                    pieces: 0,
                    vary: None,
                    counts: BlendCounts::default(),
                },
                Counted::default(),
            )
        };
        let two = || BTreeMap::from([(3_usize, vec![made(0, 1.0), made(2, 2.0)])]);
        let bound = |m: Option<(SpanAhead, Counted)>| m.map(|(s, _)| s.bound.unwrap());
        let ahead = two();
        assert!(has_ahead(&ahead, 3, 2, true));
        assert!(!has_ahead(&ahead, 3, 1, true));
        assert!(has_ahead(&ahead, 3, 1, false));
        assert!(!has_ahead(&ahead, 4, 0, false));
        // its own start: that one, the others dropped
        let mut ahead = two();
        assert_eq!(bound(take_ahead(&mut ahead, 3, 2, true)), Some(2.0));
        assert!(ahead.is_empty());
        // another start: none (the walk certifies the span itself)
        let mut ahead = two();
        assert_eq!(bound(take_ahead(&mut ahead, 3, 1, true)), None);
        assert!(ahead.is_empty());
        // a span that does not read its start: the first worked out
        let mut ahead = two();
        assert_eq!(bound(take_ahead(&mut ahead, 3, 1, false)), Some(1.0));
        // another span's are not this one's
        let mut ahead = two();
        assert_eq!(bound(take_ahead(&mut ahead, 4, 0, false)), None);
        assert_eq!(ahead.len(), 1);
    }

    /// "Certify geometry" off: a round's sampled span errors worked out ahead, beside each
    /// other ([`sampled_errors_ahead`]), build what the walk builds sampling them one after
    /// another: the same stations (the surface), or the same refusal, the same largest error
    /// to the bit, the same spans, samplings and halvings, for rounds that build after
    /// halving their spans and for one the budget refuses (16 first spans at 1e-6). The walk
    /// alone is a kernel whose cancel token counts its polls, for which the helper works
    /// nothing out beside ([`crate::beside::declines`]).
    #[test]
    fn sampled_spans_worked_out_ahead_build_as_the_walk_does() {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                let mut alone = Kernel {
                    certify_geometry: false,
                    ..Kernel::default()
                };
                alone.set_cancel_token(crate::kernel::CancelToken::after_polls(u64::MAX));
                assert!(crate::beside::declines(&alone) && alone.uncertified());
                let beside = Kernel {
                    certify_geometry: false,
                    ..Kernel::default()
                };
                if solidcore_par::threads() >= 2 {
                    assert!(!crate::beside::declines(&beside));
                }
                let mut built_halved = 0;
                for (knots, tol) in [(16, 1e-6), (3, 1e-7), (16, 1e-5), (16, 1e-4)] {
                    let walk = round_at_cylinder_root(
                        &alone,
                        knots,
                        tol,
                        1.0,
                        GN_HALVING_BUDGET,
                        &[0.0, 1.0],
                    );
                    let ahead = round_at_cylinder_root(
                        &beside,
                        knots,
                        tol,
                        1.0,
                        GN_HALVING_BUDGET,
                        &[0.0, 1.0],
                    );
                    let (sw, gw) = walk;
                    let (sa, ga) = ahead;
                    if sw.is_ok() && gw.halvings > 0 {
                        built_halved += 1;
                    }
                    assert_eq!(
                        (
                            ga.halvings,
                            ga.certifications,
                            ga.certified_spans,
                            ga.certified_bound.to_bits()
                        ),
                        (
                            gw.halvings,
                            gw.certifications,
                            gw.certified_spans,
                            gw.certified_bound.to_bits()
                        ),
                        "{knots} {tol}"
                    );
                    assert_eq!(format!("{sa:?}"), format!("{sw:?}"), "{knots} {tol}");
                }
                assert!(built_halved > 0, "no round built after halving its spans");
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// A round's spans worked out ahead, beside each other ([`SpanAhead`]), build what the
    /// walk builds certifying them one after another: the same stations (the surface), the
    /// same bound to the bit, the same spans, certifications and halvings. The walk alone is
    /// a kernel whose cancel token counts its polls, for which the helper works nothing out
    /// beside ([`crate::beside::declines`]). The ball at the root of the cylinder with 16
    /// first spans at 1e-6 halves every first span through two levels (as
    /// `a_round_halving_every_first_span_twice_builds_on_the_per_span_part_alone`): its later
    /// rounds' spans inherit their parents' levels, its first round's take their start
    /// levels from the span before.
    #[test]
    fn spans_worked_out_ahead_certify_as_the_walk_does() {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                let mut alone = Kernel::default();
                alone.set_cancel_token(crate::kernel::CancelToken::after_polls(u64::MAX));
                assert!(crate::beside::declines(&alone));
                let beside = Kernel::default();
                if solidcore_par::threads() >= 2 {
                    assert!(!crate::beside::declines(&beside));
                }
                for (knots, tol) in [(16, 1e-6), (3, 1e-7)] {
                    let walk = round_at_cylinder_root(
                        &alone,
                        knots,
                        tol,
                        1.0,
                        GN_HALVING_BUDGET,
                        &[0.0, 1.0],
                    );
                    let ahead = round_at_cylinder_root(
                        &beside,
                        knots,
                        tol,
                        1.0,
                        GN_HALVING_BUDGET,
                        &[0.0, 1.0],
                    );
                    let (sw, gw) = (walk.0.unwrap(), walk.1);
                    let (sa, ga) = (ahead.0.unwrap(), ahead.1);
                    assert!(gw.halvings > 0, "{knots} {tol}");
                    assert_eq!(
                        (
                            ga.halvings,
                            ga.certifications,
                            ga.certified_spans,
                            ga.certified_bound.to_bits()
                        ),
                        (
                            gw.halvings,
                            gw.certifications,
                            gw.certified_spans,
                            gw.certified_bound.to_bits()
                        ),
                        "{knots} {tol}"
                    );
                    assert_eq!(format!("{sa:?}"), format!("{sw:?}"), "{knots} {tol}");
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }

    fn work_budget_case(knots: usize, tol: f64) {
        let (built, g) = budget_round(knots, tol, 1.0, GN_HALVING_BUDGET);
        built.unwrap();
        let h = g.halvings;
        // some spans were halved, every final span certified once at least
        assert!(
            h > 0 && g.certifications > g.certified_spans,
            "{h} {}",
            g.certifications
        );
        // its first spans (each halving made one span more), and the fixed part of a budget
        // of exactly `h`: more halvings than the per-span allowance, so it decides
        let first = g.certified_spans - h;
        assert!(first >= knots, "{first} first spans for {knots}");
        assert!(h > GN_HALVINGS_PER_SPAN * first, "{h} on {first}");
        let exact = h - GN_HALVINGS_PER_SPAN * first;
        // the budget met exactly: the same certificate
        let (again, g2) = budget_round(knots, tol, 1.0, exact);
        again.unwrap();
        assert_eq!(
            (
                g2.halvings,
                g2.certifications,
                g2.certified_spans,
                g2.certified_bound.to_bits()
            ),
            (
                h,
                g.certifications,
                g.certified_spans,
                g.certified_bound.to_bits()
            )
        );
        // one short: the last round is refused before it starts, not certified
        let (refused, _) = budget_round(knots, tol, 1.0, exact - 1);
        let e = refused.unwrap_err();
        match e.blend_failure() {
            Some(&BlendFailure::NotCertified { halvings, stations }) => {
                assert!(halvings < h && stations > 1, "{halvings} {stations}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        assert!(e.is_unported_or_cancelled());
    }

    #[test]
    fn a_nearly_closed_leader_is_closed_exactly() {
        use crate::nurbs::b_spline_curve::{BSplineCurveForm, CanonicalData, KnotType};
        // a loop whose last point misses its first by `gap`, square to the tangent there
        let ring = |gap: f64| {
            let cps = [
                (10.0, 0.0),
                (10.0, 6.0),
                (-10.0, 6.0),
                (-10.0, -6.0),
                (10.0 + gap, -6.0),
                (10.0 + gap, 0.0),
            ]
            .map(|(x, y)| Point3::new(x, y, 0.0));
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 3,
                control_points: &cps,
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[4, 1, 1, 4],
                knots: &[0.0, 1.0, 2.0, 3.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap()
        };
        let tol = 1.0e-3;
        let ends = |c: &BSplineCurve| {
            let (a, b) = interval(c);
            [a, b].map(|t| c.evaluate_point(t).unwrap())
        };
        let near = ring(1.0e-5);
        let closed = close_loop_leader(&near, &near, &near, tol)
            .unwrap()
            .expect("a gap under the tolerance is closed");
        let [start, end] = ends(&closed);
        assert_eq!(start, end);
        // closed already, open by more than the tolerance, or on rails that stay open: as it was
        let (exact, open) = (ring(0.0), ring(1.0));
        assert!(close_loop_leader(&exact, &exact, &exact, tol).unwrap().is_none());
        assert!(close_loop_leader(&open, &near, &near, tol).unwrap().is_none());
        assert!(close_loop_leader(&near, &near, &open, tol).unwrap().is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
