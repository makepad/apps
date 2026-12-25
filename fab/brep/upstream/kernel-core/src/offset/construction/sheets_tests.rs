
    use super::*;

    /// The arc of the circle of radius 10 above a chord of 10, turned about the chord
    /// (solidcraft#37281): one rational quadratic span, a sharp pole at each end. Its tangents
    /// at the ends make 30 degrees with the chord, so they meet at (0, 5 tan 30) under the
    /// weight cos 30. The offset grown outward is regular: the profile's offset is the arc of
    /// radius 10 + d and the circles about the axis only widen.
    #[test]
    fn a_surface_with_a_sharp_pole_at_each_end_of_one_span_is_certified() {
        use core::f64::consts::PI;
        let k = Kernel::default();
        let c = det::cos(PI / 6.0);
        let mid = 5.0 / 3.0_f64.sqrt();
        let profile = [(-5.0, 0.0, 1.0), (0.0, mid, c), (5.0, 0.0, 1.0)];
        let quarter = core::f64::consts::FRAC_1_SQRT_2;
        let circle = [
            (1.0, 0.0, 1.0),
            (1.0, 1.0, quarter),
            (0.0, 1.0, 1.0),
            (-1.0, 1.0, quarter),
            (-1.0, 0.0, 1.0),
            (-1.0, -1.0, quarter),
            (0.0, -1.0, 1.0),
            (1.0, -1.0, quarter),
            (1.0, 0.0, 1.0),
        ];
        let net = circle
            .iter()
            .map(|&(a, b, wc)| {
                profile
                    .iter()
                    .map(|&(x, r, wp)| {
                        let w = wc * wp;
                        CPoint::new(x * w, r * a * w, r * b * w, w)
                    })
                    .collect()
            })
            .collect();
        let uk = vec![
            0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
        ];
        let vk = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let s = Nurb::new(net, 2, 2, uk, vk).unwrap();
        assert_eq!(poles_apart(&s).unwrap().v_knots().len(), 7);
        for d in [0.1, 1.0, 3.0] {
            assert_eq!(
                certify_regular(&k, &s, d, None).unwrap(),
                Regularity::Regular,
                "d {d}"
            );
            let made = certified_offset(&k, &s, d, 1e-6).unwrap();
            assert!(made.bound <= 1e-6, "d {d}: {}", made.bound);
        }
    }

    /// The patches made straight from a polynomial net's points are [`decompose_srf`]'s bit for bit,
    /// with the knots inside repeated up to the degree in either direction.
    #[test]
    fn a_polynomial_nets_patches_are_its_decompositions() {
        let mut seed = 7_u64;
        let mut next = || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            f64::from(u32::try_from(seed >> 40).unwrap()) / 1.7e7
        };
        // the knots' multiplicities inside, in each direction
        for (p, q, us, vs) in [
            (3, 3, vec![1, 1, 1, 1], vec![1, 2, 1]),
            (3, 3, vec![3, 1, 2], vec![2, 2, 3, 1]),
            (1, 2, vec![1, 1], vec![2, 1, 1]),
            (5, 4, vec![1, 4, 2], vec![3, 1]),
            (2, 3, vec![], vec![1]),
        ] {
            let mut knots = |deg: usize, times: &[usize]| {
                let (mut at, mut k) = (0.3, vec![0.3; deg + 1]);
                for &m in times {
                    at += 0.1 + next();
                    k.extend(core::iter::repeat_n(at, m));
                }
                k.extend(core::iter::repeat_n(at + 0.4, deg + 1));
                k
            };
            let (ku, kv) = (knots(p, &us), knots(q, &vs));
            let net = (0..ku.len() - p - 1)
                .map(|_| {
                    (0..kv.len() - q - 1)
                        .map(|_| CPoint::new(next() * 90.0, next() - 0.5, next() * 1e-3, NOW))
                        .collect()
                })
                .collect();
            let s = Nurb::new(net, p, q, ku, kv).unwrap();
            let (ub, vb, got) = patches(&s).unwrap();
            let want = decompose_srf(&s).unwrap();
            assert!(PatchRows::of(&s, &ub, &vb).unwrap().is_some());
            assert_eq!((got.len(), want.len()), (us.len() + 1, us.len() + 1));
            for (row, wrow) in got.iter().zip(&want) {
                assert_eq!((row.len(), wrow.len()), (vs.len() + 1, vs.len() + 1));
                for (patch, bez) in row.iter().zip(wrow) {
                    let [x, y, z] = &patch.p;
                    let mut at = 0;
                    for i in 0..=p {
                        for j in 0..=q {
                            let c = bez.cpt(i, j).unwrap();
                            let g = [x, y, z].map(|b| b.coefficients()[at]);
                            assert_eq!(g, [c.x, c.y, c.z], "{p} {q}: {i} {j}");
                            at += 1;
                        }
                    }
                }
            }
        }
    }

    /// The grid evaluation of a base patch is the point-by-point one to a stated rounding
    /// bound: on the rational quarter cylinder (r 10, 20 high) and the parabola, every point
    /// of a 7 x 7 grid on every patch is within 1e-12 of `point_and_normal`'s (about 50 ULPs of
    /// the coordinates) and every unit normal within 1e-12.
    #[test]
    fn a_base_patch_on_its_sample_grid_is_its_points_one_by_one() {
        for s in [quarter_cylinder(), parabola(true)] {
            let (_, _, ps) = patches(&s).unwrap();
            for patch in ps.iter().flatten() {
                let pe = PatchEval::of(patch);
                let [u0, u1, v0, v1] = pe.range;
                let us: [f64; 7] =
                    core::array::from_fn(|i| u0 + (u1 - u0) * (i as f64 + 0.5) / 7.0);
                let vs: [f64; 7] =
                    core::array::from_fn(|j| v0 + (v1 - v0) * (j as f64 + 0.5) / 7.0);
                let grid = pe.points_and_normals_on(&us, &vs).unwrap().unwrap();
                for (i, row) in grid.iter().enumerate() {
                    for (j, &(p, n)) in row.iter().enumerate() {
                        let (q, m) = pe.point_and_normal(us[i], vs[j]).unwrap();
                        assert!((p - q).length() <= 1e-12, "{p:?} {q:?}");
                        assert!((n - m).length() <= 1e-12, "{n:?} {m:?}");
                    }
                }
            }
        }
    }

    /// The quadratic Bezier `(-10, 0), (0, 10), (10, 0)` in xy extruded 20 along z
    /// (`two_spans`: a knot inserted at 1/2), u along the curve, v along z.
    pub(crate) fn parabola(two_spans: bool) -> Nurb {
        let (pts, uk): (Vec<(f64, f64)>, Vec<f64>) = if two_spans {
            (
                vec![(-10.0, 0.0), (-5.0, 5.0), (5.0, 5.0), (10.0, 0.0)],
                vec![0., 0., 0., 0.5, 1., 1., 1.],
            )
        } else {
            (
                vec![(-10.0, 0.0), (0.0, 10.0), (10.0, 0.0)],
                vec![0., 0., 0., 1., 1., 1.],
            )
        };
        let net = pts
            .iter()
            .map(|&(x, y)| vec![CPoint::new(x, y, 0.0, NOW), CPoint::new(x, y, 20.0, NOW)])
            .collect();
        Nurb::new(net, 2, 1, uk, vec![0., 0., 1., 1.]).unwrap()
    }

    /// The rational quarter cylinder r10 about z, 20 high, normal outward (u around,
    /// v up: `S_u x S_v` points away from the axis).
    fn quarter_cylinder() -> Nurb {
        quarter_cylinder_at(0.0, 0.0)
    }

    /// [`quarter_cylinder`] about the vertical line through `(ox, oy)`.
    fn quarter_cylinder_at(ox: f64, oy: f64) -> Nurb {
        let c = core::f64::consts::FRAC_1_SQRT_2;
        let net = [(10.0, 0.0, 1.0), (10.0, 10.0, c), (0.0, 10.0, 1.0)]
            .iter()
            .map(|&(x, y, w)| {
                let (x, y) = (x + ox, y + oy);
                vec![
                    CPoint::new(x * w, y * w, 0.0, w),
                    CPoint::new(x * w, y * w, 20.0 * w, w),
                ]
            })
            .collect();
        Nurb::new(
            net,
            2,
            1,
            vec![0., 0., 0., 1., 1., 1.],
            vec![0., 0., 1., 1.],
        )
        .unwrap()
    }

    /// `|G - (S + d n)|` at a fresh grid of parameters, its largest value.
    fn sampled_error(s: &Nurb, g: &Nurb, d: f64) -> f64 {
        let (ub, vb, ps) = patches(s).unwrap();
        let (gub, gvb, gp) = patches(g).unwrap();
        let mut worst: f64 = 0.0;
        for i in 0..=100 {
            for j in 0..=100 {
                // irrational-ish steps, away from the interpolation nodes
                let u = (f64::from(i) * 0.618_034 / 100.0 + 0.001).fract();
                let v = (f64::from(j) * 0.414_214 / 100.0 + 0.002).fract();
                let (p, n) = point_and_normal(&ub, &vb, &ps, u, v).unwrap();
                let patch = &gp[span_of(&gub, u)][span_of(&gvb, v)];
                let (a, b) = local(patch.range, u, v);
                let gpt = net_point(patch, a, b);
                worst = worst.max((gpt - (p + n * d)).length());
            }
        }
        worst
    }

    /// `s` (a B-spline net) extended `how` past its u max by `e`: its net, the old end now an
    /// interior knot of multiplicity `p` (the joint).
    fn extended_net(s: &Nurb, how: crate::surface::extend::Continuity, e: f64) -> Nurb {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::surface::side::BoxSide;
        use crate::surface::surface::{Surface, SurfaceKind};
        let k = Kernel::default();
        let src = Surface::from(BSplineSurface::from_gw_nurb(s));
        let dom = src.natural_uv_domain_with_nurb(&k).unwrap();
        let out = src
            .extended_by_distance(&k, &dom, BoxSide::UMax, how, e)
            .unwrap()
            .expect("extended")
            .surface;
        let SurfaceKind::BSpline(net) = out.kind() else {
            panic!("not a B-spline: {out:?}");
        };
        net.gw_nurb().unwrap().clone()
    }

    #[test]
    fn a_tangent_continuous_extension_joint_at_multiplicity_p_is_no_crease() {
        use crate::surface::extend::Continuity;
        let s = parabola(false);
        for how in [Continuity::Natural, Continuity::Tangent, Continuity::Ruled] {
            let g = extended_net(&s, how, 6.0);
            let (p, _) = g.degrees();
            // the joint: the old end, u = 1, now inside at multiplicity p
            let at = g.u_knots().iter().filter(|&&x| x == 1.0).count();
            assert_eq!(at, p, "{how:?}: {:?}", g.u_knots());
            for d in [2.0, -2.0] {
                let tol = 1e-7;
                let made = certified_offset(&Kernel::default(), &g, d, tol).unwrap();
                assert!(made.bound <= tol, "{how:?} d {d}: bound {}", made.bound);
                let err = sampled_error(&g, &made.surface, d);
                assert!(
                    err <= made.bound * 1.000_001 + 1e-12,
                    "{how:?} d {d}: {err}"
                );
            }
        }
    }

    #[test]
    fn a_kink_at_multiplicity_p_is_a_crease() {
        // two quadratic spans meeting at (0, 10) at multiplicity 2, their tangents there
        // (10, 5) and (10, -5): a real crease
        let pts = [
            (-10.0, 0.0),
            (-5.0, 7.5),
            (0.0, 10.0),
            (5.0, 7.5),
            (10.0, 0.0),
        ];
        let net = pts
            .iter()
            .map(|&(x, y)| vec![CPoint::new(x, y, 0.0, NOW), CPoint::new(x, y, 20.0, NOW)])
            .collect();
        let s = Nurb::new(
            net,
            2,
            1,
            vec![0., 0., 0., 0.5, 0.5, 1., 1., 1.],
            vec![0., 0., 1., 1.],
        )
        .unwrap();
        let err = certified_offset(&Kernel::default(), &s, 2.0, 1e-7).unwrap_err();
        assert!(
            matches!(err, SolidError::InvalidInput { reason, .. } if reason.starts_with("a crease")),
            "{err:?}"
        );
        // the same joint made smooth (its neighbours on the tangent through it) is none
        let pts = [
            (-10.0, 0.0),
            (-5.0, 10.0),
            (0.0, 10.0),
            (5.0, 10.0),
            (10.0, 0.0),
        ];
        let net = pts
            .iter()
            .map(|&(x, y)| vec![CPoint::new(x, y, 0.0, NOW), CPoint::new(x, y, 20.0, NOW)])
            .collect();
        let s = Nurb::new(
            net,
            2,
            1,
            vec![0., 0., 0., 0.5, 0.5, 1., 1., 1.],
            vec![0., 0., 1., 1.],
        )
        .unwrap();
        let made = certified_offset(&Kernel::default(), &s, 2.0, 1e-7).unwrap();
        assert!(made.bound <= 1e-7);
    }

    #[test]
    fn radius_classes() {
        assert_eq!(classify_radius(1.0, 1e-6), SheetClass::Regular);
        assert_eq!(classify_radius(-1.0, 1e-6), SheetClass::Inverted);
        assert_eq!(classify_radius(1e-9, 1e-6), SheetClass::Spine);
        assert_eq!(classify_radius(-1e-9, 1e-6), SheetClass::Spine);
    }

    #[test]
    fn parabola_offsets_are_certified_and_agree_at_fresh_points() {
        for two in [false, true] {
            let s = parabola(two);
            for d in [2.0, -2.0, 5.0, -11.0] {
                let tol = 1e-7;
                let made = certified_offset(&Kernel::default(), &s, d, tol).unwrap();
                assert!(made.bound <= tol, "bound {}", made.bound);
                let err = sampled_error(&s, &made.surface, d);
                assert!(
                    err <= made.bound * 1.000_001 + 1e-12,
                    "d {d}: {err} > {}",
                    made.bound
                );
            }
        }
    }

    /// "Certify geometry" off: the sampled net states twice the distance its samples measure,
    /// within the tolerance, and the sheet's certificate proves it within the ceiling a blend
    /// built off is proved within; a net sampling cannot settle is the certified one.
    #[test]
    fn sampled_offsets_state_twice_what_they_measure_and_prove_close_to_it() {
        let k = Kernel::default();
        let cases: Vec<(Nurb, f64)> = [false, true]
            .into_iter()
            .flat_map(|two| [2.0, -2.0, 5.0, -11.0].map(|d| (parabola(two), d)))
            .chain([1.0, -3.0].map(|d| (quarter_cylinder(), d)))
            .collect();
        for (s, d) in cases {
            for tol in [1e-7, 1e-5, 1e-3] {
                let (made, sampled) = sampled_offset(&k, &s, d, tol).unwrap();
                assert!(made.bound <= tol, "d {d} tol {tol}: stated {}", made.bound);
                if !sampled {
                    assert_eq!(made.bound, certified_offset(&k, &s, d, tol).unwrap().bound);
                    continue;
                }
                let measured = sampled_error(&s, &made.surface, d);
                let proved = offset_bound(&k, &s, &made.surface, d).unwrap();
                assert!(
                    measured <= proved * 1.000_001 + 1e-12,
                    "{measured} > {proved}"
                );
                assert!(
                    proved
                        <= crate::surface::procedural_blend::UNCERTIFIED_CEILING * made.bound
                            + 1e-12,
                    "d {d} tol {tol}: proved {proved} past the ceiling of {}",
                    made.bound
                );
            }
        }
    }

    #[test]
    fn rational_cylinder_offset_is_certified() {
        let s = quarter_cylinder();
        for d in [1.0, -3.0] {
            let made = certified_offset(&Kernel::default(), &s, d, 1e-7).unwrap();
            assert!(made.bound <= 1e-7);
            let err = sampled_error(&s, &made.surface, d);
            assert!(err <= made.bound * 1.000_001 + 1e-12);
            // the exact offset is the cylinder of radius 10 + d
            let (ub, vb, gp) = patches(&made.surface).unwrap();
            for &(u, v) in &[(0.1, 0.3), (0.77, 0.5), (0.5, 0.9)] {
                let patch = &gp[span_of(&ub, u)][span_of(&vb, v)];
                let (a, b) = local(patch.range, u, v);
                let p = net_point(patch, a, b);
                let r = (p.x * p.x + p.y * p.y).sqrt();
                assert!((r - (10.0 + d)).abs() <= 1e-7, "{r}");
            }
        }
    }

    #[test]
    fn parabola_folds_past_its_apex_radius() {
        // 1 / k at the apex (x = 0) is 10: the normal S_u x S_v points to -y, at the
        // centre of curvature (0, -5), so a positive distance moves towards it
        for two in [false, true] {
            let s = parabola(two);
            assert_eq!(
                certify_regular(&Kernel::default(), &s, 2.0, None).unwrap(),
                Regularity::Regular
            );
            assert_eq!(
                certify_regular(&Kernel::default(), &s, 5.0, None).unwrap(),
                Regularity::Regular
            );
            assert_eq!(
                certify_regular(&Kernel::default(), &s, 9.5, None).unwrap(),
                Regularity::Regular
            );
            assert_eq!(
                certify_regular(&Kernel::default(), &s, -11.0, None).unwrap(),
                Regularity::Regular
            );
            let Regularity::Folds { largest, .. } =
                certify_regular(&Kernel::default(), &s, 11.0, None).unwrap()
            else {
                panic!("t11 towards the centre folds");
            };
            assert!((largest - 10.0).abs() < 1e-9, "{largest}");
        }
    }

    /// The wall search's radii taken on a patch's whole grid at once are those taken point by
    /// point, on a plain and on a rational patch: 10 on the cylinder's inner side, and
    /// `10 (1 + x^2 / 100)^(3/2)` on the parabola's.
    #[test]
    fn walls_on_a_grid_are_the_walls_point_by_point() {
        for (s, side) in [
            (parabola(false), 1.0),
            (parabola(true), 1.0),
            (quarter_cylinder(), -1.0),
        ] {
            let ps = patches_in(&s, None).unwrap();
            let tables = wall_tables(ps.iter());
            for patch in &ps {
                let nets = Derivatives::of(patch);
                let grid = nets.bends_on(&tables).unwrap();
                for (row, &u) in grid.iter().zip(&wall_samples()) {
                    for (&got, &v) in row.iter().zip(&wall_samples()) {
                        let got = wall_of(got, side);
                        let x = patch.range[0] + u * (patch.range[1] - patch.range[0]);
                        let x = 20.0 * x - 10.0;
                        let want = if side < 0.0 {
                            10.0
                        } else {
                            10.0 * det::powf(1.0 + x * x / 100.0, 1.5)
                        };
                        assert!((got - want).abs() < 1e-9 * want, "{got} {want}");
                        assert!((got - nets.wall(side, u, v)).abs() < 1e-11 * want);
                    }
                }
                // the other side bends away
                assert!(wall_of(grid[4][4], -side).is_infinite());
            }
        }
    }

    /// The least radius' own point answers a fold only on the face, only where the distance passes
    /// the radius, and names what the whole search names.
    #[test]
    fn a_fold_at_the_least_radius_is_the_searchs() {
        let k = Kernel::default();
        for two in [false, true] {
            let s = parabola(two);
            let at = |d: f64| least_wall_at(&k, &s, d, None).unwrap().unwrap();
            let Some(Regularity::Folds { largest, at: named }) =
                fold_at_least_wall(&s, 11.0, None, at(11.0))
            else {
                panic!("an 11 offset folds at the apex, of radius 10");
            };
            assert!((largest - 10.0).abs() < 1e-9, "{largest}");
            let [x, y, _] = named.unwrap();
            assert!(x.abs() < 1e-3 && (y - 5.0).abs() < 1e-3, "{x} {y}");
            assert_eq!(
                Some(certify_regular(&k, &s, 11.0, None).unwrap()),
                fold_at_least_wall(&s, 11.0, None, at(11.0))
            );
            // the apex is off this part of the surface: nothing is said of it
            assert_eq!(
                fold_at_least_wall(&s, 11.0, Some(&FirstQuarter), at(11.0)),
                None
            );
            // under the radius, and away from the centre
            assert_eq!(fold_at_least_wall(&s, 9.5, None, at(9.5)), None);
            assert_eq!(fold_at_least_wall(&s, -11.0, None, at(-11.0)), None);
        }
    }

    /// A distance past both radii at the least radius' point turns the offset about there, which
    /// folds it as one past the lesser radius alone does. The bowl
    /// `z = x^2 / 4 + y^2 / 6` over `|x|, |y| <= 5` has the radii 2 and 3 at its middle, and offset
    /// by 4 towards their centres it is past both there.
    #[test]
    fn a_tip_past_both_radii_folds() {
        let k = Kernel::default();
        // (t - 1/2) 10 squared, by its Bernstein coefficients: 25, -25, 25
        let line = [(-5.0, 25.0), (0.0, -25.0), (5.0, 25.0)];
        let net = line
            .map(|(x, xx)| {
                line.map(|(y, yy)| CPoint::new(x, y, xx / 4.0 + yy / 6.0, NOW))
                    .to_vec()
            })
            .to_vec();
        let ends = || vec![0., 0., 0., 1., 1., 1.];
        let s = Nurb::new(net, 2, 2, ends(), ends()).unwrap();
        // S_u x S_v points up, to the centres
        let least = least_wall_at(&k, &s, 4.0, None).unwrap().unwrap();
        assert!((least.radius - 2.0).abs() < 1e-9, "{least:?}");
        let folds = fold_at_least_wall(&s, 4.0, None, least);
        assert_eq!(folds, Some(certify_regular(&k, &s, 4.0, None).unwrap()));
        assert!(matches!(folds, Some(Regularity::Folds { largest, .. }) if largest < 2.0 + 1e-9));
        // under both radii nothing folds, and between them the middle does
        let at = |d: f64| least_wall_at(&k, &s, d, None).unwrap().unwrap();
        assert_eq!(fold_at_least_wall(&s, 1.9, None, at(1.9)), None);
        assert!(fold_at_least_wall(&s, 2.5, None, at(2.5)).is_some());
    }

    /// The part `u <= 1/4` of a parameter box (x <= -5 on the parabola).
    struct FirstQuarter;

    impl FaceRegion for FirstQuarter {
        fn place(&self, range: [f64; 4], _: &Reach) -> Place {
            if range[1] <= 0.25 {
                Place::Inside
            } else if range[0] > 0.25 {
                Place::Outside
            } else {
                Place::Unknown
            }
        }
        fn contains(&self, u: f64, _: f64) -> bool {
            u <= 0.25
        }
    }

    /// #20961: a fold off the face says nothing of the face's offset. On the parabola
    /// `y = (100 - x^2) / 20` (x = 20u - 10) the radius of curvature is
    /// `10 (1 + x^2 / 100)^(3/2)`, 10 at the apex and `10 * 1.25^(3/2) = 13.975...` at
    /// x = -5, the least over `u <= 1/4`: there an 11 offset, which folds at the apex, is
    /// regular, and a 15 one folds, naming that radius.
    #[test]
    fn a_fold_off_the_face_is_not_the_faces() {
        let at_quarter = 10.0 * det::powf(1.25f64, 1.5);
        for two in [false, true] {
            let s = parabola(two);
            let k = Kernel::default();
            assert!(matches!(
                certify_regular(&k, &s, 11.0, None).unwrap(),
                Regularity::Folds { .. }
            ));
            assert_eq!(
                certify_regular_on(&k, &s, 11.0, None, &FirstQuarter, None).unwrap(),
                Regularity::Regular
            );
            let Regularity::Folds { largest, .. } =
                certify_regular_on(&k, &s, 15.0, None, &FirstQuarter, None).unwrap()
            else {
                panic!("a 15 offset folds on u <= 1/4");
            };
            assert!(
                (largest - at_quarter).abs() < 1e-9,
                "{largest} vs {at_quarter}"
            );
        }
    }

    /// The part `0.30 <= u <= 0.31` of a parameter box: no sample of the 9 x 9 grid of a
    /// patch over `[0, 1]` or `[0, 1/2]` falls on it.
    struct Sliver;

    impl FaceRegion for Sliver {
        fn place(&self, range: [f64; 4], _: &Reach) -> Place {
            if range[0] >= 0.30 && range[1] <= 0.31 {
                Place::Inside
            } else if range[1] < 0.30 || range[0] > 0.31 {
                Place::Outside
            } else {
                Place::Unknown
            }
        }
        fn contains(&self, u: f64, _: f64) -> bool {
            (0.30..=0.31).contains(&u)
        }
    }

    /// A face between the sizing's samples is still sized from the point where its fold was
    /// proved: on the parabola over `0.30 <= u <= 0.31` (x from -4 to -3.8) the radius of
    /// curvature `10 (1 + x^2 / 100)^(3/2)` is least at x = -3.8, `10 * 1.1444^(3/2)`, and a
    /// 15 offset folds there.
    #[test]
    fn a_sliver_between_the_samples_is_sized() {
        let least = 10.0 * det::powf(1.1444f64, 1.5);
        for two in [false, true] {
            let s = parabola(two);
            let Regularity::Folds { largest, .. } =
                certify_regular_on(&Kernel::default(), &s, 15.0, None, &Sliver, None).unwrap()
            else {
                panic!("a 15 offset folds on the sliver");
            };
            assert!((largest - least).abs() < 1e-9, "{largest} vs {least}");
        }
    }

    /// The quadratic profile `(0, 0), (400, 0), (800 - c, 0), (800, c), (800, 400), (800, 800),
    /// (760, 840), (700, 840)` in xy (uniform knots, six spans), ruled from `c = 300` at z = 0 to
    /// `c = 0` at z = 100: at z = 100 two control points coincide and the profile comes to a
    /// corner, so the bend at `u = 1/3` tightens to no radius at all towards that end (a hull's
    /// chine whose rows of control points meet at its end). Its NURB normal points out of the
    /// bend, so an offset by -5 folds near the corner. Sampled 9 x 9 per patch, no sample sees
    /// the bend tighter than 10 (the one at the corner has no normal), and the radius named was
    /// once the least sample, 10.26 at `u = 1/6`, more than the 5 asked: a size that cannot be
    /// the largest wall. The size named is now less than 5, found from the fold, and the fold's
    /// point lies on the bend, near (800 - c / 2, c / 2) for some `c` between 0 and 300.
    #[test]
    fn a_bend_that_tightens_between_the_samples_names_a_wall_less_than_the_distance() {
        let profile = |c: f64| {
            [
                (0.0, 0.0),
                (400.0, 0.0),
                (800.0 - c, 0.0),
                (800.0, c),
                (800.0, 400.0),
                (800.0, 800.0),
                (760.0, 840.0),
                (700.0, 840.0),
            ]
        };
        let net = profile(300.0)
            .iter()
            .zip(profile(0.0).iter())
            .map(|(&(x0, y0), &(x1, y1))| {
                vec![
                    CPoint::new(x0, y0, 0.0, NOW),
                    CPoint::new(x1, y1, 100.0, NOW),
                ]
            })
            .collect();
        let u = vec![
            0.,
            0.,
            0.,
            1. / 6.,
            2. / 6.,
            3. / 6.,
            4. / 6.,
            5. / 6.,
            1.,
            1.,
            1.,
        ];
        let s = Nurb::new(net, 2, 1, u, vec![0., 0., 1., 1.]).unwrap();
        let k = Kernel::default();
        let Regularity::Folds { largest, at } = certify_regular(&k, &s, -5.0, None).unwrap() else {
            panic!("a -5 offset folds where the bend tightens");
        };
        assert!(largest < 5.0, "{largest}");
        let Some([x, y, z]) = at else {
            panic!("the fold's point is named");
        };
        // near the bend, far from (450, 0, 0), where the least sample was
        assert!(
            x > 600.0 && x <= 800.0 + 1e-6 && y > -1e-6 && y < 200.0 && (0.0..=100.0).contains(&z),
            "{x} {y} {z}"
        );
        // on whichever side, a fold never names a wall as thick as the distance
        for d in [-5.0, 5.0, -0.5, 0.5] {
            if let Regularity::Folds { largest, .. } = certify_regular(&k, &s, d, None).unwrap() {
                assert!(largest < d.abs(), "{d}: {largest}");
            }
        }
    }

    /// A flat patch (z = 0) whose top row leaves its corner along its side, so the normal
    /// vanishes there: no curvature to size a wall by, whichever side, and no proof.
    #[test]
    fn a_flat_patch_tangent_at_a_corner_names_no_wall() {
        let pts = [
            [(0.0, 0.0), (0.0, 10.0)],
            [(5.0, 0.0), (0.0, 15.0)],
            [(10.0, 0.0), (5.0, 15.0)],
        ];
        let net = pts
            .iter()
            .map(|row| {
                row.iter()
                    .map(|&(x, y)| CPoint::new(x, y, 0.0, NOW))
                    .collect()
            })
            .collect();
        let s = Nurb::new(
            net,
            2,
            1,
            vec![0., 0., 0., 1., 1., 1.],
            vec![0., 0., 1., 1.],
        )
        .unwrap();
        for d in [1.0, -1.0] {
            assert_eq!(
                certify_regular(&Kernel::default(), &s, d, None).unwrap(),
                Regularity::NotCertified
            );
        }
    }

    #[test]
    fn rational_cylinder_folds_inside_its_radius() {
        let s = quarter_cylinder();
        assert_eq!(
            certify_regular(&Kernel::default(), &s, -9.0, None).unwrap(),
            Regularity::Regular
        );
        let Regularity::Folds { largest, .. } =
            certify_regular(&Kernel::default(), &s, -10.5, None).unwrap()
        else {
            panic!("an inset past the radius folds");
        };
        assert!((largest - 10.0).abs() < 1e-9, "{largest}");
    }

    /// #13685: inset by exactly its radius the cylinder's offset collapses onto its axis,
    /// `Q = 0` everywhere, and its patches' middles evaluate `Q` a few ulps either side of 0.
    /// A middle below 0 by rounding is no fold: no fold is proved, the budget runs out, and
    /// the answer is not certified, never a fold naming a size (goldens
    /// `member_cylinder_extend_inset_at_radius` measured `Q = -1.1e-13` there).
    #[test]
    fn a_cylinder_inset_by_its_radius_is_not_certified_never_a_fold() {
        let s = quarter_cylinder();
        assert_eq!(
            certify_regular(&Kernel::default(), &s, -10.0, None).unwrap(),
            Regularity::NotCertified
        );
    }

    /// The fold witness: on the quarter cylinder (radius 10, its NURB normal outward), an
    /// inset past the radius is proved to fold at any point, one by exactly the radius
    /// (`det(I - d W) = 0`) is not, nor is one short of it.
    #[test]
    fn a_fold_is_proved_only_past_the_radius() {
        let net = witness_net(&quarter_cylinder()).unwrap();
        for (u, v) in [(0.5, 0.5), (0.1, 0.9), (0.9, 0.2)] {
            assert!(proved_fold(&net, -10.5, u, v), "{u} {v}");
            assert!(!proved_fold(&net, -10.0, u, v), "{u} {v}");
            assert!(!proved_fold(&net, -9.5, u, v), "{u} {v}");
            assert!(!proved_fold(&net, 10.5, u, v), "{u} {v}");
        }
    }

    /// The quarter cylinder's homogeneous net degree-elevated to (`p`, `q`) (each step
    /// `Q_i = i/(n+1) P_(i-1) + (1 - i/(n+1)) P_i` on the weighted points): the same
    /// surface, of a G2 round's degrees.
    fn elevated_quarter_cylinder(p: usize, q: usize) -> Nurb {
        let lerp = |a: CPoint, b: CPoint, t: f64| {
            CPoint::new(
                a.x * t + b.x * (1.0 - t),
                a.y * t + b.y * (1.0 - t),
                a.z * t + b.z * (1.0 - t),
                a.w * t + b.w * (1.0 - t),
            )
        };
        let elevate = |row: &[CPoint]| -> Vec<CPoint> {
            let n = row.len() - 1;
            let mut out = vec![row[0]];
            for i in 1..=n {
                let t = i as f64 / (n + 1) as f64;
                out.push(lerp(row[i - 1], row[i], t));
            }
            out.push(row[n]);
            out
        };
        let base = quarter_cylinder();
        let mut net: Vec<Vec<CPoint>> = base.cpts();
        while net.len() < p + 1 {
            let columns: Vec<Vec<CPoint>> = (0..net[0].len())
                .map(|j| elevate(&net.iter().map(|r| r[j]).collect::<Vec<_>>()))
                .collect();
            net = (0..columns[0].len())
                .map(|i| columns.iter().map(|c| c[i]).collect())
                .collect();
        }
        while net[0].len() < q + 1 {
            net = net.iter().map(|r| elevate(r)).collect();
        }
        let knots = |d: usize| {
            let mut k = vec![0.0; d + 1];
            k.extend(vec![1.0; d + 1]);
            k
        };
        Nurb::new(net, p, q, knots(p), knots(q)).unwrap()
    }

    /// #2487: a rational patch of a G2 round's degrees (septic across, cubic along: the
    /// quarter cylinder elevated) is certified regular outside its radius and folds inside
    /// it at that radius. Its regularity form `Q` is of degree 112 across, past the
    /// Bernstein forms' cap, which refused it (and with it the offset of every body with a
    /// G2 round, status 1001); with `w` divided out it is of degree 80.
    #[test]
    fn a_septic_rational_patch_is_certified_as_its_cylinder() {
        let s = elevated_quarter_cylinder(7, 3);
        let k = Kernel::default();
        assert_eq!(
            certify_regular(&k, &s, 2.0, None).unwrap(),
            Regularity::Regular
        );
        assert_eq!(
            certify_regular(&k, &s, -9.0, None).unwrap(),
            Regularity::Regular
        );
        let Regularity::Folds { largest, .. } = certify_regular(&k, &s, -10.5, None).unwrap()
        else {
            panic!("an inset past the radius folds");
        };
        assert!((largest - 10.0).abs() < 1e-9, "{largest}");
    }

    /// A patch whose margin lies inside its forms' counted rounding is not certified, and
    /// one whose margin is past it is: `q0` and `q1` constant 1 and `X` just below 1, so
    /// `Q = 1 - X` is positive as computed in both. A form with a NaN coefficient (an
    /// overflow, which the coefficients' extremes pass over) or an infinite bound
    /// certifies nothing.
    #[test]
    fn a_margin_inside_the_counted_rounding_is_not_certified() {
        let b = Binomials::new();
        let form = |x: f64, err: f64| Bounded {
            f: Bernstein2::constant(x),
            err,
        };
        let forms = |margin: f64, err: f64| RegularityForms {
            q0: form(1.0, err),
            q1: form(1.0, 0.0),
            x2: form((1.0 - margin) * (1.0 - margin), 0.0),
            pole_factored: false,
            trace: None,
        };
        assert!(!forms(1e-12, 1e-10).certified(&b).unwrap());
        assert!(forms(1e-8, 1e-10).certified(&b).unwrap());
        assert!(!forms(1e-8, f64::INFINITY).certified(&b).unwrap());
        let mut overflowed = forms(1e-8, 0.0);
        overflowed.q0 = Bounded {
            f: Bernstein2::new(1, 0, vec![1.0, f64::NAN]).unwrap(),
            err: 0.0,
        };
        assert!(!overflowed.certified(&b).unwrap());
    }

    /// The regularity forms are built in the patch's own frame, so their counted rounding
    /// follows the patch's size, not its distance from the origin: the quarter cylinder
    /// (radius 10) moved 10^12 from the origin certifies as it does at the origin, regular
    /// inset to 9.5 and outset, not certified inset by its radius (`Q = 0` everywhere), a
    /// fold past it.
    #[test]
    fn a_cylinder_far_from_the_origin_is_certified_as_at_the_origin() {
        let k = Kernel::default();
        for (s, far) in [
            (quarter_cylinder(), false),
            (quarter_cylinder_at(1e12, -1e12), true),
        ] {
            for d in [-5.0, -9.0, -9.5, 5.0] {
                assert_eq!(
                    certify_regular(&k, &s, d, None).unwrap(),
                    Regularity::Regular,
                    "{d} {far}"
                );
            }
            assert_eq!(
                certify_regular(&k, &s, -10.0, None).unwrap(),
                Regularity::NotCertified,
                "{far}"
            );
            let Regularity::Folds { largest, .. } = certify_regular(&k, &s, -10.5, None).unwrap()
            else {
                panic!("an inset past the radius folds ({far})");
            };
            assert!((largest - 10.0).abs() < 1e-3, "{largest} {far}");
        }
    }

    /// The ellipse with semi-axes 0.2 and 0.12 about `(ox, oy)`, rational quadratic in four
    /// quarter spans (`u` in `[0, 4]`, knots at 1, 2, 3, counter-clockwise from `(0.2, 0)`),
    /// extruded 20 along z (`v` in `[0, 1]`); normal outward. Its least radius of curvature is
    /// `0.12^2 / 0.2 = 0.072`, at the ends of the long axis (`u` = 0, 2, 4).
    fn extruded_ellipse_at(ox: f64, oy: f64) -> Nurb {
        extruded_halves_at(ox, oy, 0.2)
    }

    /// [`extruded_ellipse_at`] with the half on the positive x side (the first and last
    /// quarters) a quarter ellipse of semi-axes `right` and 0.12: its radius at `u` = 0 and 4
    /// is `0.12^2 / right`, and the left half's quarters keep theirs.
    fn extruded_halves_at(ox: f64, oy: f64, right: f64) -> Nurb {
        let c = core::f64::consts::FRAC_1_SQRT_2;
        let (a, b) = (0.2, 0.12);
        let net = [
            (right, 0.0, 1.0),
            (right, b, c),
            (0.0, b, 1.0),
            (-a, b, c),
            (-a, 0.0, 1.0),
            (-a, -b, c),
            (0.0, -b, 1.0),
            (right, -b, c),
            (right, 0.0, 1.0),
        ]
        .iter()
        .map(|&(x, y, w)| {
            let (x, y) = (x + ox, y + oy);
            vec![
                CPoint::new(x * w, y * w, 0.0, w),
                CPoint::new(x * w, y * w, 20.0 * w, w),
            ]
        })
        .collect();
        let u = vec![0., 0., 0., 1., 1., 2., 2., 3., 3., 4., 4., 4.];
        Nurb::new(net, 2, 1, u, vec![0., 0., 1., 1.]).unwrap()
    }

    /// #34654: a face on the second quarter of [`extruded_ellipse_at`] has its parameter box
    /// padded past both knots, as the STEP reader pads a face's box (`1e-6 (1 + width)`), so
    /// the box holds a sliver 2e-6 wide of each neighbouring span. The wall search and the
    /// regularity proof read the slivers from their whole spans, so the face's least radius
    /// is the ellipse's 0.072 and an inset short of it is proved regular, far from the origin
    /// as at it; past it, the inset folds and names that radius. A neighbouring span's part
    /// outside the box does not count: with the first quarter's radius down to 0.048, the
    /// box's least stays 0.072. (A sliver's net restricted to it is as wide as the rounding
    /// of its coordinates: it read 0.0719983 at the origin and 0.0584 at 10,000 from it, where
    /// the insets by 0.06 and 0.0719 were not proved.)
    #[test]
    fn an_ellipse_boxed_past_its_knots_keeps_its_least_radius_far_from_the_origin() {
        let k = Kernel::default();
        let pad = 1e-6 * (1.0 + 1.0) + 1e-9 * 2.0;
        let uv_box = Some([1.0 - pad, 2.0 + pad, 0.0, 1.0]);
        let small_box = Some([1.9 - 0.5e-5, 1.9 + 0.5e-5, 0.25, 0.75]);
        let origin_small_least = least_wall(&k, &extruded_ellipse_at(0.0, 0.0), -0.04, small_box)
            .unwrap()
            .unwrap();
        for (ox, oy) in [(0.0, 0.0), (3000.0, -3000.0), (1e4, -1e4)] {
            let s = extruded_ellipse_at(ox, oy);
            for d in [-0.02, -0.04, -0.06, -0.0719] {
                let least = least_wall(&k, &s, d, uv_box).unwrap().unwrap();
                assert!((least - 0.072).abs() < 1e-9, "{least} {d} at {ox}");
                assert_eq!(
                    certify_regular(&k, &s, d, uv_box).unwrap(),
                    Regularity::Regular,
                    "{d} at {ox}"
                );
            }
            for d in [-0.0721, -0.0725] {
                let Regularity::Folds { largest, .. } = certify_regular(&k, &s, d, uv_box).unwrap()
                else {
                    panic!("an inset past the least radius folds ({d} at {ox})");
                };
                assert!((largest - 0.072).abs() < 1e-9, "{largest} {d} at {ox}");
            }
            // a box 1e-5 of the span wide, well inside it, reads the same least radius here as
            // at the origin, and the same verdicts; built from a net restricted to the box first
            // it read 0.0776 here for 0.0761
            let small_least = least_wall(&k, &s, -0.04, small_box).unwrap().unwrap();
            assert!(
                (small_least - origin_small_least).abs() < 1e-9,
                "{small_least} at {ox}"
            );
            for d in [-0.02, -0.04, -0.06, -0.0719] {
                assert_eq!(
                    certify_regular(&k, &s, d, small_box).unwrap(),
                    Regularity::Regular,
                    "{d} in the small box at {ox}"
                );
            }
            // the box's own part of a neighbouring span counts, not the whole span: with the
            // first quarter's radius at u = 0 down to 0.048, the box still holds 0.072 at its
            // least, and an inset of 0.06 is proved regular
            let s = extruded_halves_at(ox, oy, 0.3);
            assert!((least_wall(&k, &s, -0.06, None).unwrap().unwrap() - 0.048).abs() < 1e-9);
            let least = least_wall_at(&k, &s, -0.06, uv_box).unwrap().unwrap();
            assert!((least.radius - 0.072).abs() < 1e-9, "{least:?} at {ox}");
            assert!((least.at[0] - 2.0).abs() <= pad, "{least:?} at {ox}");
            assert_eq!(
                certify_regular(&k, &s, -0.06, uv_box).unwrap(),
                Regularity::Regular,
                "at {ox}"
            );
        }
    }

    /// The wall search reads the box, not the few ulps past it that the proof's forms reach. On
    /// `S(u, v) = (u / h, u^2 / (2 h^2), v)` with `h = 2^-52` the radius of curvature is
    /// `(1 + (u / h)^2)^(3/2)`: 1 at u = 0 and `2^(3/2)` at u = h, the least over the box
    /// `[h, 2h]`. The proof's forms reach 16 ulps of the span past the box, down to u = 0,
    /// where a search over them read the radius 1 and named it at u = h.
    #[test]
    fn a_narrow_box_reads_its_least_radius_on_itself_not_past_it() {
        let h = f64::EPSILON;
        let net = [(0.0, 0.0), (0.5 / h, 0.0), (1.0 / h, 0.5 / (h * h))]
            .iter()
            .map(|&(x, y)| vec![CPoint::new(x, y, 0.0, NOW), CPoint::new(x, y, 1.0, NOW)])
            .collect();
        let s = Nurb::new(
            net,
            2,
            1,
            vec![0., 0., 0., 1., 1., 1.],
            vec![0., 0., 1., 1.],
        )
        .unwrap();
        let k = Kernel::default();
        let want = det::powf(2.0f64, 1.5);
        let least = least_wall_at(&k, &s, -0.5, Some([h, 2.0 * h, 0.0, 1.0]))
            .unwrap()
            .unwrap();
        assert!((least.radius - want).abs() < 1e-9, "{least:?}");
        assert!(least.at[0] >= h && least.at[0] <= 2.0 * h, "{least:?}");
    }

    /// The proof's forms are restricted a few ulps past the box, and each split halves the
    /// forms' domain and the box apart: every part's box, placed with [`Piece::slack`], holds
    /// its forms' whole domain, so a part dropped off the face drops no forms that hold a point
    /// of it. Boxes inside the span and at its end (where `within` is clipped to it), every
    /// part down to eight splits.
    #[test]
    fn every_part_of_a_boxed_span_is_placed_with_its_forms_domain() {
        let s = parabola(false);
        for uv_box in [
            [0.25, 0.75, 0.0, 1.0],
            [0.0, 0.3, 0.0, 1.0],
            [0.1, 0.1 + 1e-6, 0.0, 1.0],
        ] {
            let pieces = patches_in(&s, Some(uv_box)).unwrap();
            let [piece] = pieces.as_slice() else {
                panic!("one span");
            };
            let within = piece.within.unwrap();
            let slack = piece.slack();
            // (the part's box, its forms' domain), the span being [0, 1] in both
            let mut parts = vec![([piece.range[0], piece.range[1]], [within[0], within[1]])];
            for _ in 0..8 {
                let mut next = Vec::new();
                for ([u0, u1], [s0, s1]) in parts {
                    let p = placed([u0, u1, 0.0, 1.0], slack);
                    assert!(p[0] <= s0 && s1 <= p[1], "{u0} {u1} {s0} {s1} {p:?}");
                    let (um, sm) = (0.5 * (u0 + u1), 0.5 * (s0 + s1));
                    next.push(([u0, um], [s0, sm]));
                    next.push(([um, u1], [sm, s1]));
                }
                parts = next;
            }
        }
    }

    

    

    

    

    

    

    

    

    

    

    /// solidcore#3551: a sheet's net read back with a weight of exactly one on every point is
    /// the polynomial net it was built as, so its proof is found, not run again; a net with
    /// another weight is not that net: a rational net (#28775), proved as itself and kept under
    /// its own key.
    #[test]
    fn a_net_read_back_with_unit_weights_finds_its_proof() {
        use crate::geom::certificates::lock;
        let k = Kernel::default();
        let identity = [(0.0, 1.0), (0.0, 1.0)];
        let s = parabola(false);
        let d = 2.0;
        let g = certified_offset(&k, &s, d, 1e-7).unwrap().surface;
        let weighted = |w: &dyn Fn(usize) -> f64| {
            let rows = g
                .cpts()
                .iter()
                .enumerate()
                .map(|(i, row)| {
                    row.iter()
                        .map(|c| CPoint::new(c.x, c.y, c.z, w(i)))
                        .collect()
                })
                .collect();
            Nurb::new(
                rows,
                g.p(),
                g.q(),
                g.u_knots().to_vec(),
                g.v_knots().to_vec(),
            )
            .unwrap()
        };
        let built = offset_net_bound(&k, &s, &g, identity, d).unwrap();
        let (hits, proofs) = lock(&k).counts();
        let read_back = offset_net_bound(&k, &s, &weighted(&|_| 1.0), identity, d).unwrap();
        assert_eq!(read_back.to_bits(), built.to_bits());
        assert_eq!(lock(&k).counts(), (hits + 1, proofs));
        let other = weighted(&|i| if i == 0 { 0.5 } else { 1.0 });
        let other_bound = offset_net_bound(&k, &s, &other, identity, d).unwrap();
        assert_ne!(other_bound.to_bits(), built.to_bits());
        assert_eq!(lock(&k).counts(), (hits + 1, proofs + 1));
    }

    /// #28775 (review): a rational net whose weights are so small that their squares underflow
    /// (`2^-600`, `2^-599`) or so large that they overflow (`2^512`, `2^513`) is never read as
    /// a zero bound. Underflow left its error forms dividing `0 / 0`; overflow left `inf - inf`,
    /// a NaN coefficient that the coefficients' extremes pass over. Either read as a zero bound
    /// accepted a net a whole unit off the offset. (#28777 review) The patches' weights are
    /// scaled by a power of two into `[1, 2)`, exactly, so these nets are measured bit for bit
    /// as the same nets with weights `1/2` and `1` are (weights that move the plane's points
    /// along it, a shift the bound holds; a unit at least for the net a unit off). A net `0.001` below the
    /// offset with weights `2^-537 (1 + 2^-50 i / 3)`, whose gap's square underflowed to zero
    /// and read as a zero bound before (the weights were not one, so they were not divided
    /// out), is measured at its gap's `2 * 0.001 - 0.001^2`.
    #[test]
    fn a_net_whose_weights_underflow_or_overflow_is_measured_at_its_gap() {
        let k = Kernel::default();
        let identity = [(0.0, 1.0), (0.0, 1.0)];
        // the unit square as a bicubic net, its points a third apart, at height `z`
        let square = |z: f64, w: &dyn Fn(usize) -> f64| {
            let rows = (0..4)
                .map(|i| {
                    (0..4)
                        .map(|j| {
                            let (x, y, wi) = (i as f64 / 3.0, f64::from(j) / 3.0, w(i));
                            if wi == NOW {
                                CPoint::new(x, y, z, NOW)
                            } else {
                                CPoint::new(x * wi, y * wi, z * wi, wi)
                            }
                        })
                        .collect()
                })
                .collect();
            let knots = vec![0., 0., 0., 0., 1., 1., 1., 1.];
            Nurb::new(rows, 3, 3, knots.clone(), knots).unwrap()
        };
        let s = square(0.0, &|_| NOW);
        let halves = |i: usize| if i % 2 == 1 { 1.0 } else { 0.5 };
        for z in [1.0, 2.0] {
            let reference = offset_net_bound(&k, &s, &square(z, &halves), identity, 1.0).unwrap();
            assert!(reference.is_finite(), "z = {z}: bound {reference}");
            if z == 2.0 {
                assert!(reference >= 1.0, "z = 2: bound {reference}");
            }
            for e in [-600, 512] {
                let weight = |i: usize| det::powi(2f64, e + i32::from(i % 2 == 1));
                let bound = offset_net_bound(&k, &s, &square(z, &weight), identity, 1.0).unwrap();
                assert_eq!(
                    bound.to_bits(),
                    reference.to_bits(),
                    "2^{e}, z = {z}: {bound}"
                );
            }
        }
        let tiny = |i: usize| det::powi(2f64, -537) * (1.0 + det::powi(2f64, -50) * i as f64 / 3.0);
        let below = offset_net_bound(&k, &s, &square(0.999, &tiny), identity, 1.0).unwrap();
        let gap = 2.0 * 0.001 - 0.001 * 0.001;
        assert!((below - gap).abs() < 1e-9, "bound {below}, gap {gap}");
    }

    /// #28775 (review): a form with a NaN coefficient bounds nothing. `f64::max` drops the NaN,
    /// so `e = (NaN, 0, 0, 0)` read as zero left the bound to `T` alone: `0.25 + 0.0625 / 1`
    /// with these forms. An infinite coefficient is refused the same way.
    #[test]
    fn error_forms_with_a_coefficient_not_finite_bound_nothing() {
        let bilinear = |c: [f64; 4]| Bounded::exact(Bernstein2::new(1, 1, c.to_vec()).unwrap());
        let forms = |e: f64, w: f64| ErrorForms {
            e: bilinear([e, 0.0, 0.0, 0.0]),
            t: bilinear([0.0625; 4]),
            x2: bilinear([1.0; 4]),
            side: bilinear([1.0; 4]),
            w: Some(bilinear([1.0, 1.0, 1.0, w])),
        };
        // `0.3125`, raised by the bound's own rounding (#28777 review)
        let exact = forms(0.0, 1.0).bound(1.0);
        assert!(
            (0.3125..=0.3125 * (1.0 + 1e-14)).contains(&exact),
            "{exact}"
        );
        for (e, w) in [
            (f64::NAN, 1.0),
            (f64::INFINITY, 1.0),
            (0.0, f64::NAN),
            (0.0, f64::INFINITY),
        ] {
            assert_eq!(forms(e, w).bound(1.0), f64::INFINITY, "e = {e}, w = {w}");
        }
        // finite forms whose weights square past the range: `w² = inf` would read e and T as 0
        for w in [det::powi(2.0, 600), det::powi(2.0, -600)] {
            let wide = ErrorForms {
                w: Some(bilinear([w; 4])),
                ..forms(0.25, 1.0)
            };
            assert_eq!(wide.bound(1.0), f64::INFINITY, "w = {w}");
        }
    }

    /// A certificate is a maximum of per-patch minima. Once a patch establishes
    /// 4, the following whole-patch bounds of 3 cannot affect it, whatever their
    /// quarter bounds. Count subdivisions rather than measuring wall-clock time.
    #[test]
    fn offset_certificate_skips_quarters_below_the_running_maximum() {
        let mut worst = 0.0;
        let mut reference: f64 = 0.0;
        let mut subdivisions = 0;
        for (whole, quarter) in [(8.0_f64, 4.0), (3.0, 2.0), (3.0, 1.0), (9.0, 5.0)] {
            reference = reference.max(whole.min(quarter));
            worst = include_patch_bound(worst, whole, || {
                subdivisions += 1;
                quarter
            });
            assert_eq!(worst.to_bits(), reference.to_bits());
        }
        assert_eq!(subdivisions, 2); // Four before pruning.
                                     // Non-finite bounds must retain f64::min/max's original behaviour.
        for whole in [f64::NAN, f64::INFINITY, 0.0] {
            for quarter in [f64::NAN, f64::INFINITY, 0.0, 2.0] {
                let reference = 1.0_f64.max(whole.min(quarter));
                assert_eq!(
                    include_patch_bound(1.0, whole, || quarter).to_bits(),
                    reference.to_bits()
                );
            }
        }
    }

    /// The quarter cylinder (radius 10) inset close to its radius, `det(I - d W) =
    /// 1 - |d| / 10`, is certified regular: the tangent bound closes on the thin margin where
    /// the coefficients' ranges ran out of the budget. Moved 10^4 from the origin the forms
    /// are built in the patch's own frame, so the same insets certify and the inset by the
    /// radius (`Q = 0` everywhere) still does not; past the radius it folds.
    #[test]
    fn a_cylinder_inset_close_to_its_radius_is_certified() {
        let k = Kernel::default();
        for (s, far) in [
            (quarter_cylinder(), false),
            (quarter_cylinder_at(1e4, -1e4), true),
        ] {
            for d in [-9.9, -9.99] {
                assert_eq!(
                    certify_regular(&k, &s, d, None).unwrap(),
                    Regularity::Regular,
                    "{d} {far}"
                );
            }
            assert_eq!(
                certify_regular(&k, &s, -10.0, None).unwrap(),
                Regularity::NotCertified,
                "{far}"
            );
            let Regularity::Folds { largest, .. } = certify_regular(&k, &s, -10.5, None).unwrap()
            else {
                panic!("an inset past the radius folds ({far})");
            };
            assert!((largest - 10.0).abs() < 1e-9, "{largest} {far}");
        }
    }

    /// #2487's G2 round patch (the quarter cylinder raised to septic across, cubic along)
    /// inset close to its radius: the tangent bound's product `q1 (x2 + c^2)` is of degree
    /// 100 across, within the Bernstein forms' cap, and certifies it.
    #[test]
    fn a_septic_rational_patch_inset_close_to_its_radius_is_certified() {
        let s = elevated_quarter_cylinder(7, 3);
        let k = Kernel::default();
        assert_eq!(
            certify_regular(&k, &s, -9.9, None).unwrap(),
            Regularity::Regular
        );
    }

    /// The tangent bound on patches written out as forms. Figure 2's patch (`q0` from 1 to
    /// 1.3, `X q1` from 0.86 to 1.12, `q1 = 1`): the ranges overlap, the tangent certifies
    /// it; with `q1` written at the forms' cap the product would pass [`MAX_DEGREE`], so it
    /// is not formed and the patch is left to subdivision, not an error. Where `q1 < 0` the
    /// tangent is an upper bound of `Q` and is not used: here `Q = -0.5 + X` is -0.4 at
    /// `u = 0`, where the tangent line would give `R > 0` on the whole patch.
    #[test]
    fn the_tangent_bound_certifies_only_where_it_bounds_from_below() {
        let b = Binomials::new();
        let along_u =
            |c0: f64, c1: f64| Bounded::exact(Bernstein2::new(1, 0, vec![c0, c1]).unwrap());
        let one = |du: usize| Bounded::exact(Bernstein2::new(du, 0, vec![1.0; du + 1]).unwrap());
        let figure = |q1: Bounded| RegularityForms {
            q0: along_u(1.0, 1.3),
            q1,
            x2: along_u(0.86 * 0.86, 1.12 * 1.12),
            pole_factored: false,
            trace: None,
        };
        assert!(figure(one(0)).tangent_certified(&b).unwrap());
        assert!(figure(one(0)).certified(&b).unwrap());
        assert!(!figure(one(MAX_DEGREE)).certified(&b).unwrap());
        let saddle = RegularityForms {
            q0: along_u(-0.5, -0.5),
            q1: along_u(-1.0, -1.0),
            x2: along_u(0.01, 4.0),
            pole_factored: false,
            trace: None,
        };
        assert!(!saddle.certified(&b).unwrap());
    }

    /// The shell searches a face's least radius on the displaced side once
    /// ([`least_wall`]) and both of its checks use it: given that radius,
    /// [`certify_regular_knowing`] answers what [`certify_regular`] answers by searching, and
    /// [`singular_at`] what [`proved_singular`] does, bit for bit.
    #[test]
    fn the_least_radius_found_once_serves_both_checks() {
        let s = elevated_quarter_cylinder(7, 3);
        let k = Kernel::default();
        let res = 1e-6;
        // the distances `a_septic_rational_patch_is_certified_as_its_cylinder` certifies
        for d in [-10.5, -9.0, 2.0] {
            let least = least_wall_at(&Kernel::default(), &s, d, None).unwrap();
            assert_eq!(
                least.map(|w| w.radius),
                least_wall(&Kernel::default(), &s, d, None).unwrap()
            );
            let searched = certify_regular(&k, &s, d, None).unwrap();
            assert_eq!(
                certify_regular_knowing(&k, &s, d, None, least).unwrap(),
                searched,
                "{d}"
            );
            if let Regularity::Folds { largest, .. } = searched {
                assert_eq!(
                    least.map(|w| w.radius.to_bits()),
                    Some(largest.to_bits()),
                    "{d}"
                );
            }
        }
        // the collapse test at, short of and past the radius, and outwards
        for d in [-10.5, -10.0, -9.0, 2.0] {
            let least = least_wall(&Kernel::default(), &s, d, None).unwrap();
            assert_eq!(
                least.and_then(|r| singular_at(r, d, res)),
                proved_singular(&Kernel::default(), &s, d, None, res).unwrap(),
                "{d}"
            );
        }
        assert_eq!(least_wall(&Kernel::default(), &s, 0.0, None).unwrap(), None);
        assert!(least_wall(&Kernel::default(), &s, f64::NAN, None).is_err());
    }

    /// A cylinder of radius 10 offset towards its axis: by 10 the offset collapses onto
    /// the axis (refused, the radius named), short of 10 by more than the resolution it
    /// does not, past 10 by more it folds; offset away from the axis, never. A distance
    /// that is not finite is refused as input.
    #[test]
    fn a_round_offset_by_its_radius_is_proved_to_collapse() {
        let s = quarter_cylinder();
        let res = 1e-6;
        let at = proved_singular(&Kernel::default(), &s, -10.0, None, res)
            .unwrap()
            .unwrap();
        assert!(at.collapses, "{at:?}");
        assert!((at.radius - 10.0).abs() < 1e-12, "{at:?}");
        // within the resolution either side of the radius: still a collapse
        for d in [-10.0 + 0.5e-6, -10.0 - 0.5e-6] {
            assert!(
                proved_singular(&Kernel::default(), &s, d, None, res)
                    .unwrap()
                    .unwrap()
                    .collapses
            );
        }
        assert_eq!(
            proved_singular(&Kernel::default(), &s, -9.99, None, res).unwrap(),
            None
        );
        let folds = proved_singular(&Kernel::default(), &s, -10.5, None, res)
            .unwrap()
            .unwrap();
        assert!(
            !folds.collapses && (folds.radius - 10.0).abs() < 1e-12,
            "{folds:?}"
        );
        for d in [10.0, 25.0, 0.0] {
            assert_eq!(
                proved_singular(&Kernel::default(), &s, d, None, res).unwrap(),
                None,
                "{d}"
            );
        }
        assert!(proved_singular(&Kernel::default(), &s, f64::NAN, None, res).is_err());
        assert!(proved_singular(&Kernel::default(), &s, -10.0, None, -1.0).is_err());
    }

    /// A smooth order-1 polar cap (rational biquadratic with `v = 0` collapsed to an apex `P`
    /// whose leaving tangents lie in one base plane) is certified regular for offsets within the
    /// corner radius (`|d| < r`), folds past `-r`, and yields
    /// a certified bicubic offset both on its own and after a `Ruled` extension across the
    /// pole side (which creates a multiplicity-2 C1 joint touching the pole).
    #[test]
    fn smooth_order1_pole_patch_is_certified_and_offset() {
        use crate::surface::extend::Continuity;

        let c = core::f64::consts::FRAC_1_SQRT_2;
        let pt = |x: f64, y: f64, z: f64, w: f64| CPoint::new(x * w, y * w, z * w, w);
        let net = vec![
            vec![
                pt(5.0, 5.0, 0.0, 1.0),
                pt(0.0, 2.0, 0.0, c),
                pt(0.0, 2.0, 5.0, 1.0),
            ],
            vec![
                pt(5.0, 5.0, 0.0, c),
                pt(0.0, 0.0, 0.0, c * c),
                pt(0.0, 0.0, 5.0, c),
            ],
            vec![
                pt(5.0, 5.0, 0.0, 1.0),
                pt(2.0, 0.0, 0.0, c),
                pt(2.0, 0.0, 5.0, 1.0),
            ],
        ];
        let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let s = Nurb::new(net.clone(), 2, 2, knots.clone(), knots.clone()).unwrap();
        let k = Kernel::default();

        // Certified regular on both sides within the patch's minimum curvature radius
        // (~1.3406 on the r = 2, R = 5 corner), and folds past it.
        for d in [-1.3, -1.0, -0.5, 0.5, 1.0, 5.0] {
            assert_eq!(
                certify_regular(&k, &s, d, None).unwrap(),
                Regularity::Regular,
                "d={d}"
            );
        }
        let Regularity::Folds { largest, .. } = certify_regular(&k, &s, -1.5, None).unwrap() else {
            panic!("offset past minimum curvature radius must fold");
        };
        assert!(largest > 1.3 && largest < 1.4, "largest={largest}");

        // Certified offset converges to tight tolerance on both sides and keeps the pole
        // boundary collapsed bit-identically to `P + d * n_apex`.
        for d in [-0.5, 0.5] {
            let off = certified_offset(&k, &s, d, 1e-4).unwrap();
            assert!(off.bound <= 1e-4, "d={d} bound={}", off.bound);
            // `offset_bound` checks the un-quartered patch hulls, which are slightly looser
            // than the quartered bound `certified_offset` certifies.
            let check = offset_bound(&k, &s, &off.surface, d).unwrap();
            assert!(check.is_finite() && check < 1e-3, "d={d} check={check}");
            let p0 = off.surface.cpt(0, 0).unwrap();
            for i in 1..=off.surface.n() {
                let pi = off.surface.cpt(i, 0).unwrap();
                assert_eq!((pi.x, pi.y, pi.z), (p0.x, p0.y, p0.z), "d={d} i={i}");
            }
        }

        // Rigid 3D rotation + translation far from the origin keeps certification intact.
        let a = Vec3::new(1.0, 2.0, 3.0);
        let a_len = a.length();
        let ax = a * (1.0 / a_len);
        let (ct, st) = (det::cos(0.9), det::sin(0.9));
        let shift = Vec3::new(120.0, -85.0, 40.0);
        let rot_pt = |p: CPoint| {
            let v = Vec3::new(p.x / p.w, p.y / p.w, p.z / p.w);
            let r = v * ct + ax.cross(v) * st + ax * (ax.dot(v) * (1.0 - ct)) + shift;
            CPoint::new(r.x * p.w, r.y * p.w, r.z * p.w, p.w)
        };
        let rot_net: Vec<Vec<CPoint>> = net
            .iter()
            .map(|row| row.iter().map(|&p| rot_pt(p)).collect())
            .collect();
        let s_rot = Nurb::new(rot_net, 2, 2, knots.clone(), knots.clone()).unwrap();
        assert_eq!(
            certify_regular(&k, &s_rot, -1.0, None).unwrap(),
            Regularity::Regular
        );
        assert_eq!(
            certify_regular(&k, &s_rot, 1.0, None).unwrap(),
            Regularity::Regular
        );

        // Ruled extensions across u = 1 (including a very narrow 1e-4 span, like a shell
        // trim-overshoot extension) create a multiplicity-2 C1 joint touching the pole:
        // `joint_meets` certifies tangent continuity and the offset keeps a bit-exact pole.
        for ext_len in [1.0, 1e-4] {
            let ext_nurb = extended_net(&s, Continuity::Ruled, ext_len);
            let off_ext = certified_offset(&k, &ext_nurb, -0.5, 1e-3).unwrap();
            assert!(
                off_ext.bound <= 1e-3,
                "ext={ext_len} bound={}",
                off_ext.bound
            );
            let p0 = off_ext.surface.cpt(0, 0).unwrap();
            for i in 1..=off_ext.surface.n() {
                let pi = off_ext.surface.cpt(i, 0).unwrap();
                assert_eq!(
                    (pi.x, pi.y, pi.z),
                    (p0.x, p0.y, p0.z),
                    "ext={ext_len} i={i}"
                );
            }
        }
    }

    /// The bilinear net with rows `[a, p]` and `[b, q]` (u from the first row to the second,
    /// v from `a` to `p` and from `b` to `q`): its side `v = 1` runs from `p` to `q`.
    fn bilinear(a: [f64; 3], p: [f64; 3], b: [f64; 3], q: [f64; 3]) -> Nurb {
        let c = |x: [f64; 3]| CPoint::new(x[0], x[1], x[2], NOW);
        let knots = vec![0.0, 0.0, 1.0, 1.0];
        Nurb::new(
            vec![vec![c(a), c(p)], vec![c(b), c(q)]],
            1,
            1,
            knots.clone(),
            knots,
        )
        .unwrap()
    }

    /// A side that is short is still a side: the stored surface turns through a right angle
    /// over it, and its offset is not the offset of the net with the side made one point.
    ///
    /// Two nets, each a triangle in the plane `z = 0` but for one corner stored twice, `h`
    /// apart in `z`, where `z` is 0: at `x = 2^40` with `h = 2^-10` (four units in the last
    /// place of `x`), and at the origin with a side of 100 and `h = 2^-45`. On the stored net,
    /// at the first row's end of the side, `S_u = (0, 0, h)` and `S_v` runs along `-y`, so the
    /// normal `S_u x S_v` is exactly `+x`, square to the plane's `z`: the offset by `d` there
    /// is `d` along `x`, where the plane's is `d` along `z`, `sqrt(2) d` away. The stored
    /// surface also folds there at `d = 1` (below). So the side is no pole and the offset is
    /// not certified regular, however far inside the rounding of the net's largest coordinate
    /// `h` is (`gamma(32)` of twice it is 7.8e-3 for the first net and 7.1e-13 for the
    /// second): read as a pole (solidcraft#24714, a wider allowance tried and withdrawn), the
    /// certified offset of both came out at `(.., .., -1)` there with bounds of 6.1e-4 and
    /// 3.9e-14.
    #[test]
    fn a_side_inside_the_rounding_of_the_nets_size_is_still_a_side() {
        let x = 1_099_511_627_776.0_f64; // 2^40
        let far = (
            bilinear(
                [x, 1.0, 0.0],
                [x, 0.0, 0.0],
                [x + 1.0, 1.0, 0.0],
                [x, 0.0, 1.0 / 1024.0],
            ),
            1.0 / 1024.0,
            1.0,
        );
        let h = 1.0 / 35_184_372_088_832.0_f64; // 2^-45
        let near = (
            bilinear(
                [0.0, 100.0, 0.0],
                [0.0; 3],
                [100.0, 100.0, 0.0],
                [0.0, 0.0, h],
            ),
            h,
            100.0,
        );
        let k = Kernel::default();
        for (s, h, side) in [far, near] {
            // the stored net at (u, v) = (0, 1): S_u = q - p, S_v = p - a
            let at = |i: usize, j: usize| {
                let c = s.cpt(i, j).unwrap();
                Vec3::new(c.x, c.y, c.z)
            };
            let (su, sv) = (at(1, 1) - at(0, 1), at(0, 1) - at(0, 0));
            assert_eq!((su.x, su.y, su.z), (0.0, 0.0, h));
            assert_eq!((sv.x, sv.y, sv.z), (0.0, -side, 0.0));
            let n = su.cross(sv);
            assert_eq!((n.x, n.y, n.z), (h * side, 0.0, 0.0));
            // a bilinear net has `S_uu = S_vv = 0`, so there `K = -(S_uv . n)^2 / |S_u x S_v|^2`
            // with `n` the unit normal, and `H = 0` as `S_u . S_v = 0`: the principal
            // curvatures are `+-sqrt(-K)`, and `det(I - d W) = 1 + d^2 K` is negative for
            // `d = 1`: the stored surface's offset by 1 folds at the side
            let suv = at(0, 0) - at(0, 1) - at(1, 0) + at(1, 1);
            assert_eq!(su.dot(sv), 0.0);
            let gauss = -(suv.x * suv.x) / (n.x * n.x);
            assert!(1.0 + gauss < -1.0e6, "h={h}: 1 + K = {}", 1.0 + gauss);

            let (_, _, ps) = patches(&s).unwrap();
            for patch in ps.iter().flatten() {
                assert_eq!(detect_pole(patch), None, "h={h}");
            }
            for d in [-1.0, 1.0] {
                assert_ne!(
                    certify_regular(&k, &s, d, None).unwrap(),
                    Regularity::Regular,
                    "h={h} d={d}"
                );
            }
        }
    }

    /// The same for a net the pole proof applies to (quadratic towards the collapsed side): a
    /// flat triangle with corners `(-90, -80, 140)`, `(90, -80, 140)` and `(0, -30, 0)`, the
    /// last stored twice, `e = 2.8e-14` (one unit in the last place of 140) apart in each
    /// coordinate, as two rows computed apart leave it. The stored side runs along
    /// `(1, -1, 1)`, which has a part along the triangle's normal `(0, 25200, 9000)`
    /// (`cos = (-25200 + 9000) / (sqrt(3) * 26758.9..) = -0.3495`), and the stored normal is
    /// square to the side, so it is at least `asin 0.3495 = 20.4` degrees from the triangle's:
    /// the stored surface's `S + d n` is at least `2 d sin 10.2 deg = 0.35 d` from the
    /// plane's offset there. The side is no pole, and the offset is not certified regular
    /// (it was `Regular` with the wider allowance, at d = -12, 12, -1, 1).
    #[test]
    fn a_flat_triangle_whose_corner_is_stored_twice_is_not_certified_as_its_plane() {
        let big = 140.0_f64;
        let e = big.next_up() - big;
        assert!(e > 2.8e-14 && e < 2.9e-14, "{e}");
        let net = vec![
            vec![
                CPoint::new(-90.0, -80.0, 140.0, NOW),
                CPoint::new(90.0, -80.0, 140.0, NOW),
            ],
            vec![
                CPoint::new(-45.0, -55.0, 70.0, NOW),
                CPoint::new(45.0, -55.0, 70.0, NOW),
            ],
            vec![
                CPoint::new(0.0, -30.0, 0.0, NOW),
                CPoint::new(e, -30.0 - e, e, NOW),
            ],
        ];
        let s = Nurb::new(
            net,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let at = |i: usize, j: usize| {
            let c = s.cpt(i, j).unwrap();
            Vec3::new(c.x, c.y, c.z)
        };
        // the stored net at (u, v) = (1, 0): S_u = 2 (P20 - P10), S_v = P21 - P20
        let (su, sv) = ((at(2, 0) - at(1, 0)) * 2.0, at(2, 1) - at(2, 0));
        let stored = su.cross(sv);
        let plane = (at(0, 1) - at(0, 0)).cross(at(2, 0) - at(0, 0));
        let cos = stored.dot(plane).abs() / (stored.length() * plane.length());
        assert!(
            cos < 0.94,
            "the stored normal is {cos} (cosine) from the plane's"
        );
        let (_, _, ps) = patches(&s).unwrap();
        for patch in ps.iter().flatten() {
            assert_eq!(detect_pole(patch), None);
        }
        let k = Kernel::default();
        for d in [-12.0, 12.0, -1.0, 1.0] {
            assert_ne!(
                certify_regular(&k, &s, d, None).unwrap(),
                Regularity::Regular,
                "d={d}"
            );
        }
    }

    /// A line ruled to a point has a bilinear net with a collapsed side. The face is a
    /// triangle, so its principal curvatures are both zero and either offset is regular.
    #[test]
    fn a_bilinear_triangle_has_a_regular_offset_at_its_apex() {
        let net = vec![
            vec![
                CPoint::new(-1.0, 0.0, 2.0, NOW),
                CPoint::new(1.0, 0.0, 2.0, NOW),
            ],
            vec![CPoint::new(0.0, 1.0, 0.0, NOW); 2],
        ];
        let s = Nurb::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let k = Kernel::default();
        for d in [-2.0, 0.0, 2.0] {
            assert_eq!(
                certify_regular(&k, &s, d, None).unwrap(),
                Regularity::Regular
            );
        }
    }

    /// The triangle `(0, 0, 0)`, `(10, 15, 0)`, `(20, 0, 1)` drawn to a point on each side of its
    /// net in turn, its weights all 1: the same polynomial net as with none, so either offset is
    /// regular. Weights that differ are no polynomial net.
    #[test]
    fn a_bilinear_triangle_whose_weights_are_all_one_is_polynomial() {
        let (p, q, r) = ([0.0, 0.0, 0.0], [10.0, 15.0, 0.0], [20.0, 0.0, 1.0]);
        let net = |rows: [[[f64; 3]; 2]; 2], w: [f64; 2]| {
            let row =
                |i: usize| rows[i].map(|[x, y, z]| CPoint::new(w[i] * x, w[i] * y, w[i] * z, w[i]));
            let knots = vec![0.0, 0.0, 1.0, 1.0];
            Nurb::new(
                vec![row(0).to_vec(), row(1).to_vec()],
                1,
                1,
                knots.clone(),
                knots,
            )
            .unwrap()
        };
        for rows in [
            [[p, p], [q, r]],
            [[q, r], [p, p]],
            [[p, q], [p, r]],
            [[q, p], [r, p]],
        ] {
            let s = net(rows, [1.0, 1.0]);
            assert!(s.is_rational());
            assert!(is_exact_bilinear_triangle(&s).unwrap());
            for d in [-2.0, 2.0] {
                assert_eq!(
                    certify_regular(&Kernel::default(), &s, d, None).unwrap(),
                    Regularity::Regular
                );
            }
            assert!(!is_exact_bilinear_triangle(&net(rows, [1.0, 2.0])).unwrap());
        }
    }

    #[test]
    fn a_bilinear_side_one_ulp_wide_is_not_an_exact_apex() {
        let l: f64 = 1024.0;
        let next = l.next_up();
        let s = Nurb::new(
            vec![
                vec![CPoint::new(l, l, l, NOW), CPoint::new(l + 1.0, l, l, NOW)],
                vec![
                    CPoint::new(l, l + 1.0, l, NOW),
                    CPoint::new(l, l + 1.0, next, NOW),
                ],
            ],
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let (_, _, patches) = patches(&s).unwrap();
        assert!(detect_pole(&patches[0][0]).is_some());
        for d in [-2.0, 2.0] {
            assert_ne!(
                certify_regular(&Kernel::default(), &s, d, None).unwrap(),
                Regularity::Regular
            );
        }
    }

    /// #28777 (review): a pole stored a unit in the last place apart is one on a patch however
    /// narrow along it. A quarter turn of the meridian `(0, 0), (2, 4), (3, 9)` about the axis
    /// through `(35, 15, 20)`, its pole row as 20 and `20 + 2^-48` in z, restricted to a `2^-17`
    /// of the turn: the pole's limit normal shrinks with the turn and the stored row's does not.
    #[test]
    fn a_pole_stored_to_rounding_is_one_on_a_patch_narrow_along_it() {
        let up = 20.0_f64.next_up();
        assert_eq!(up - 20.0, det::powi(2.0, -48));
        for width in [1.0, det::powi(2.0, -10), det::powi(2.0, -17)] {
            // a parabola's arc from angle 0 over `width`, polynomial: (1, width t)
            let row = |r: f64, z: f64| {
                [0.0, 0.5, 1.0].map(|t| CPoint::new(35.0 - r, 15.0 - r * width * t, z, NOW))
            };
            let mut pole = row(0.0, 20.0);
            pole[1].z = up;
            pole[2].z = up;
            let s = Nurb::new(
                vec![
                    pole.to_vec(),
                    row(4.0, 18.0).to_vec(),
                    row(9.0, 17.0).to_vec(),
                ],
                2,
                2,
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap();
            let (_, _, ps) = patches(&s).unwrap();
            let found = detect_pole(&ps[0][0]);
            assert!(
                matches!(found, Some((PoleSide::U0, _))),
                "width {width}: {found:?}"
            );
        }
    }

    /// #28777 (review): a side that is merely very short is not factored out as a pole, though its
    /// control points coincide to rounding. On `S(u, v) = (1 + u f(v), v, 0)`, `f(v) = 2^-48 -
    /// 2^-23 v + 4 v^2 > 0`, the normal is `+Z` everywhere and the side `v = 0` is `2^-48` long,
    /// its pole's limit `-Z`: the offset by `+1` is the plane `z = 1`, and a net for it that is
    /// made at all lies there, at the side too.
    #[test]
    fn a_very_short_side_is_not_factored_out_as_a_pole() {
        let (a, b, c) = (det::powi(2.0, -48), -det::powi(2.0, -23), 4.0);
        let f = [a, a + 0.5 * b, a + b + c];
        let row = |u: f64| {
            (0..3)
                .map(|j| CPoint::new(1.0 + u * f[j], [0.0, 0.5, 1.0][j], 0.0, NOW))
                .collect::<Vec<_>>()
        };
        let s = Nurb::new(
            vec![row(0.0), row(1.0)],
            1,
            2,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let k = Kernel::default();
        let (_, _, ps) = patches(&s).unwrap();
        assert_eq!(detect_pole(&ps[0][0]), None);
        let uv_box = [0.0, 1.0, 0.0, 1.0];
        assert_eq!(
            collapsed_on_side(&k, &s, uv_box, PoleSide::V0).unwrap(),
            None
        );
        match certified_offset(&k, &s, 1.0, 1e-6) {
            Ok(made) => {
                for i in 0..=made.surface.n() {
                    let at = made.surface.cpt(i, 0).unwrap();
                    assert!((at.z - 1.0).abs() <= 1e-6, "{i}: {at:?}");
                }
            }
            Err(e) => assert!(!e.is_cancelled(), "{e:?}"),
        }
    }

    /// A sharp conical apex (whose leaving tangents span a 45-degree cone rather than a single
    /// tangent plane) is factored as a cone (`RegularityForms::new_cone`): outward, away from
    /// the axis, its offset is regular to the apex at any distance (a straight cone's offset is
    /// a cone again), and inward it folds (unbounded curvature at the apex), never certified.
    #[test]
    fn sharp_cone_pole_is_certified_outward_and_folds_inward() {
        let c = core::f64::consts::FRAC_1_SQRT_2;
        let pt = |x: f64, y: f64, z: f64, w: f64| CPoint::new(x * w, y * w, z * w, w);
        let net = vec![
            vec![pt(0.0, 0.0, 0.0, 1.0), pt(2.0, 0.0, 2.0, 1.0)],
            vec![pt(0.0, 0.0, 0.0, c), pt(2.0, 2.0, 2.0, c)],
            vec![pt(0.0, 0.0, 0.0, 1.0), pt(0.0, 2.0, 2.0, 1.0)],
        ];
        let ku = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let kv = vec![0.0, 0.0, 1.0, 1.0];
        let cone = Nurb::new(net, 2, 1, ku, kv).unwrap();
        let k = Kernel::default();
        for d in [0.5, 5.0, 50.0] {
            assert_eq!(
                certify_regular(&k, &cone, d, None).unwrap(),
                Regularity::Regular,
                "d={d}"
            );
        }
        for d in [-0.5, -5.0] {
            assert!(
                matches!(
                    certify_regular(&k, &cone, d, None).unwrap(),
                    Regularity::Folds { largest, .. } if largest < 1e-6
                ),
                "d={d}"
            );
        }
    }

    /// #3447: where a net's normal vanishes at one point (here the corner of the plane patch
    /// x = u² - v², y = 2uv in its local parameters, whose normal is 4(u² + v²) long; a round's
    /// run-out in the issue), the boxes about it shrink until the parameters cannot split them,
    /// and such a box was put back to search as a copy of itself, again and again (on the
    /// issue's round, 59,868 copies of one patch, 12 s a proof). Here the patch is one step of
    /// the parameters wide in both directions, so its first box is already one the parameters
    /// cannot split: its forms are quartered under the narrow patch's cap, the quarter holding
    /// the corner never certifies, and the face is not proved regular after at most the root and
    /// four quarters a split. The old search, which quartered every box with no cap, put back
    /// copies of it until its 20,000-patch budget was spent, so the bound fails there.
    #[test]
    fn a_box_the_parameters_cannot_split_is_not_searched_again() {
        // u² and v² in the quadratic Bernstein basis are [0, 0, 1]; u and v are [0, 1/2, 1]
        let square = [0.0, 0.0, 1.0];
        let linear = [0.0, 0.5, 1.0];
        let net = (0..3)
            .map(|i| {
                (0..3)
                    .map(|j| {
                        CPoint::new(square[i] - square[j], 2.0 * linear[i] * linear[j], 0.0, 1.0)
                    })
                    .collect()
            })
            .collect();
        let h = 1.0_f64.next_up();
        let knots = vec![1.0, 1.0, 1.0, h, h, h];
        let patch = Nurb::new(net, 2, 2, knots.clone(), knots).unwrap();
        let k = Kernel::default();
        let mut examined = 0;
        assert_eq!(
            certify_regular_counted(&k, &patch, 0.5, None, &WholeBox, None, &mut examined).unwrap(),
            Regularity::NotCertified
        );
        assert!(
            examined <= 1 + 4 * MAX_COLLAPSED_SPLITS,
            "{examined} boxes examined"
        );
    }

    /// #3447 review: a patch one parameter step wide in u, with the vanishing normal of the plane
    /// patch above at its corner. Its middle in u rounds to an end, so its range stays whole in u,
    /// and the quarter holding the corner never certifies: after [`MAX_COLLAPSED_SPLITS`] splits of
    /// that one patch it is left, and the face is not proved regular, after at most the root and
    /// four quarters a split. `main` gives the same answer (`NotCertified`) only once its
    /// 20,000-patch budget is spent, in about 8.6 s in a debug test build.
    #[test]
    fn a_patch_with_a_vanishing_normal_corner_stays_not_certified_after_a_bounded_search() {
        let square = [0.0, 0.0, 1.0];
        let linear = [0.0, 0.5, 1.0];
        let net = (0..3)
            .map(|i| {
                (0..3)
                    .map(|j| {
                        CPoint::new(square[i] - square[j], 2.0 * linear[i] * linear[j], 0.0, 1.0)
                    })
                    .collect()
            })
            .collect();
        let h = 1.0_f64.next_up();
        let u = vec![1.0, 1.0, 1.0, h, h, h];
        let v = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let patch = Nurb::new(net, 2, 2, u, v).unwrap();
        let k = Kernel::default();
        let mut examined = 0;
        assert_eq!(
            certify_regular_counted(&k, &patch, 0.5, None, &WholeBox, None, &mut examined).unwrap(),
            Regularity::NotCertified
        );
        assert!(
            examined <= 1 + 4 * MAX_COLLAPSED_SPLITS,
            "{examined} boxes examined"
        );
    }

    /// #3767: the plane patch above whose normal vanishes at its corner, over the whole unit
    /// square of parameters from 1 (a round's corner blend in the issue: the normal vanishes
    /// where the net repeats its end tangents). Every box within some steps of the parameters of
    /// the corner is too small for its forms to part the normal's length from zero, so the
    /// search split them all down to single steps and spent its 20,000-box budget before giving
    /// the answer, `NotCertified`. It now gives that answer once a narrow patch's worth of boxes
    /// a few steps across has been searched with nothing found.
    #[test]
    fn a_vanishing_normal_inside_the_domain_is_not_searched_down_to_single_steps() {
        let square = [0.0, 0.0, 1.0];
        let linear = [0.0, 0.5, 1.0];
        let net = (0..3)
            .map(|i| {
                (0..3)
                    .map(|j| {
                        CPoint::new(square[i] - square[j], 2.0 * linear[i] * linear[j], 0.0, 1.0)
                    })
                    .collect()
            })
            .collect();
        let knots = vec![1.0, 1.0, 1.0, 2.0, 2.0, 2.0];
        let patch = Nurb::new(net, 2, 2, knots.clone(), knots).unwrap();
        let k = Kernel::default();
        for d in [0.5, -0.5] {
            let mut examined = 0;
            let started = std::time::Instant::now();
            let got = certify_regular_counted(&k, &patch, d, None, &WholeBox, None, &mut examined)
                .unwrap();
            println!("d {d}: {got:?}, {examined} boxes, {:?}", started.elapsed());
            assert_eq!(got, Regularity::NotCertified, "d {d}");
            assert!(
                examined < MAX_REGULARITY_PATCHES / 4,
                "d {d}: {examined} boxes examined"
            );
        }
    }

    /// solidcraft#36479: the plane patch above with a strip bent up along its far side, whose
    /// offset past its bend folds. The patch is searched first, and the short search gives up at
    /// its corner, where the normal vanishes; the search in full goes on and names the strip's
    /// fold, where the parameters are coarse enough beside the corner for its budget. It never
    /// answers less than the short one.
    #[test]
    fn a_fold_past_a_vanishing_normal_is_named_by_the_search_in_full() {
        let square = [0.0, 0.0, 1.0];
        let linear = [0.0, 0.5, 1.0];
        let at = |i: usize, j: usize| [square[i] - square[j], 2.0 * linear[i] * linear[j]];
        let k = Kernel::default();
        let folds = |r: &Regularity| matches!(r, Regularity::Folds { .. });
        let mut only_in_full = Vec::new();
        // of 0 to 44 halvings the two differ at the last only, towards the bend
        for halvings in [0, 44] {
            let w = det::powi(0.5, halvings);
            // the strip's two rows, then the patch's from its far side to the corner's
            let net: Vec<Vec<CPoint>> = (0..5)
                .map(|row| {
                    (0..3)
                        .map(|j| {
                            let [x, y] = at(4_usize.saturating_sub(row).min(2), j);
                            let (out, up) = match row {
                                0 => (0.3, 0.5),
                                1 => (0.3, 0.0),
                                _ => (0.0, 0.0),
                            };
                            CPoint::new(x + out, y + 0.5 * out, up, 1.0)
                        })
                        .collect()
                })
                .collect();
            let (m, e) = (1.0 + w, 1.0 + 2.0 * w);
            let us = vec![1.0, 1.0, 1.0, m, m, e, e, e];
            let vs = vec![1.0, 1.0, 1.0, m, m, m];
            let surface = Nurb::new(net, 2, 2, us, vs).unwrap();
            for d in [3.0, -3.0] {
                let started = std::time::Instant::now();
                let short = certify_regular(&k, &surface, d, None).unwrap();
                let full = certify_regular_in_full(&k, &surface, d, None, None).unwrap();
                println!(
                    "2^-{halvings} d {d}: {short:?}, in full {full:?}, {:?}",
                    started.elapsed()
                );
                match short {
                    Regularity::NotCertified if folds(&full) => only_in_full.push((halvings, d)),
                    Regularity::NotCertified => {}
                    Regularity::Folds { .. } => {
                        assert!(folds(&full), "2^-{halvings} d {d}: {full:?}");
                    }
                    Regularity::Regular => assert_eq!(full, Regularity::Regular),
                }
            }
        }
        assert_eq!(only_in_full, [(44, -3.0)]);
    }

    /// #3447 review (bherbruck): a patch one parameter step wide in v whose offset is regular
    /// still proves `Regular`, as on `main`. Its forms prove positive only once split in u,
    /// while its middle in v rounds to an end; its quarters keep its range in v, and their
    /// forms are true quarters of the patch. The parabola's apex radius is 10, so the offsets
    /// at 5 and 9.5 towards the centre are regular. A version that left out a collapsed
    /// quarter and gave up on the box answers `NotCertified` here.
    #[test]
    fn a_patch_narrow_in_one_direction_still_proves_regular() {
        let h = 1.0_f64.next_up();
        let pts = [(-10.0, 0.0), (0.0, 10.0), (10.0, 0.0)];
        let net = pts
            .iter()
            .map(|&(x, y)| vec![CPoint::new(x, y, 0.0, NOW), CPoint::new(x, y, 20.0, NOW)])
            .collect();
        let narrow =
            Nurb::new(net, 2, 1, vec![0., 0., 0., 1., 1., 1.], vec![1., 1., h, h]).unwrap();
        let k = Kernel::default();
        for d in [5.0, 9.5] {
            assert_eq!(
                certify_regular(&k, &narrow, d, None).unwrap(),
                Regularity::Regular,
                "d {d}"
            );
        }
        assert!(matches!(
            certify_regular(&k, &narrow, 11.0, None).unwrap(),
            Regularity::Folds { .. }
        ));
    }

    /// #3447 review (bherbruck): a face of many narrow patches whose offset is regular proves
    /// `Regular`, each patch given its own [`MAX_COLLAPSED_SPLITS`] splits. The parabola strip of
    /// the test above, made of 40 spans one parameter step wide in v: each span is a narrow patch
    /// whose forms prove positive only once split in u. A cap shared by the whole proof runs out
    /// over the 40 patches and answers `NotCertified`.
    #[test]
    fn a_face_of_many_narrow_patches_still_proves_regular() {
        let spans = 40;
        let mut v = vec![1.0];
        let mut at = 1.0_f64;
        for _ in 0..=spans {
            v.push(at);
            at = at.next_up();
        }
        v.push(v.last().copied().unwrap_or(1.0));
        let pts = [(-10.0, 0.0), (0.0, 10.0), (10.0, 0.0)];
        let net = pts
            .iter()
            .map(|&(x, y)| {
                (0..=spans)
                    .map(|j| CPoint::new(x, y, 20.0 * f64::from(j), NOW))
                    .collect()
            })
            .collect();
        let strip = Nurb::new(net, 2, 1, vec![0., 0., 0., 1., 1., 1.], v).unwrap();
        let k = Kernel::default();
        assert_eq!(
            certify_regular(&k, &strip, 9.5, None).unwrap(),
            Regularity::Regular
        );
    }

    /// #3447 review (CodeRabbit): the patch of `a_patch_narrow_in_one_direction_still_proves_regular`
    /// turned over, one parameter step wide in u with its parabola along u. Its forms vary only
    /// along the narrow direction, so splits in v alone never certify them; quartered in their
    /// own parameters they prove positive, and the offset at 9.5 (inside the apex radius 10)
    /// proves `Regular`. A search that split such a box in its wide direction only answers
    /// `NotCertified` here, once the patch's splits run out.
    #[test]
    fn a_patch_narrow_along_its_curved_direction_still_proves_regular() {
        let h = 1.0_f64.next_up();
        let pts = [(-10.0, 0.0), (0.0, 10.0), (10.0, 0.0)];
        let net = pts
            .iter()
            .map(|&(x, y)| vec![CPoint::new(x, y, 0.0, NOW), CPoint::new(x, y, 20.0, NOW)])
            .collect();
        let narrow = Nurb::new(net, 2, 1, vec![1., 1., 1., h, h, h], vec![0., 0., 1., 1.]).unwrap();
        let k = Kernel::default();
        assert_eq!(
            certify_regular(&k, &narrow, 9.5, None).unwrap(),
            Regularity::Regular
        );
    }

    /// #3447 review (bherbruck): the patch above made one parameter step wide in v as well. Its
    /// root box cannot be split by the parameters in either direction, yet its forms vary along u
    /// and prove positive once quartered in their own parameters, as on `main`: the offset at 9.5
    /// proves `Regular`. A search that left such a box at once answers `NotCertified` here.
    #[test]
    fn a_patch_narrow_in_both_directions_still_proves_regular() {
        let h = 1.0_f64.next_up();
        let pts = [(-10.0, 0.0), (0.0, 10.0), (10.0, 0.0)];
        let net = pts
            .iter()
            .map(|&(x, y)| vec![CPoint::new(x, y, 0.0, NOW), CPoint::new(x, y, 20.0, NOW)])
            .collect();
        let narrow = Nurb::new(net, 2, 1, vec![1., 1., 1., h, h, h], vec![1., 1., h, h]).unwrap();
        let k = Kernel::default();
        assert_eq!(
            certify_regular(&k, &narrow, 9.5, None).unwrap(),
            Regularity::Regular
        );
    }

    /// A closed full-turn cylinder net (`u` periodic, degree 2 rational) has continuous
    /// normals across its seam, while a square tube has a 90° crease at its seam:
    /// `seam_normals_within` certifies the cylinder and refuses the creased tube.
    #[test]
    fn seam_normals_within_accepts_smooth_cylinder_and_refuses_creased_tube() {
        let c = core::f64::consts::FRAC_1_SQRT_2;
        let circle = [
            (1.0, 0.0, 1.0),
            (1.0, 1.0, c),
            (0.0, 1.0, 1.0),
            (-1.0, 1.0, c),
            (-1.0, 0.0, 1.0),
            (-1.0, -1.0, c),
            (0.0, -1.0, 1.0),
            (1.0, -1.0, c),
            (1.0, 0.0, 1.0),
        ];
        let pt = |x: f64, y: f64, z: f64, w: f64| CPoint::new(x * w, y * w, z * w, w);
        let cyl_net: Vec<Vec<CPoint>> = circle
            .iter()
            .map(|&(x, y, w)| vec![pt(x, y, 0.0, w), pt(x, y, 2.0, w)])
            .collect();
        let ku = vec![
            0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
        ];
        let kv = vec![0.0, 0.0, 1.0, 1.0];
        let cyl = Nurb::new(cyl_net, 2, 1, ku, kv).unwrap();
        assert!(seam_normals_within(&cyl, true, 3.0, 1e-5).unwrap());
        assert!(seam_normals_within(&cyl, true, -0.5, 1e-5).unwrap());

        let sq = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0), (1.0, 0.0)];
        let sq_net: Vec<Vec<CPoint>> = sq
            .iter()
            .map(|&(x, y)| vec![CPoint::new(x, y, 0.0, NOW), CPoint::new(x, y, 2.0, NOW)])
            .collect();
        let sq_nurb = Nurb::new(
            sq_net,
            1,
            1,
            vec![0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        assert!(!seam_normals_within(&sq_nurb, true, 0.25, 1e-4).unwrap());
        assert!(seam_normals_within(&sq_nurb, true, 0.0, 1e-4).unwrap());
    }

    /// Regression for solidcraft#29345: a smooth closed surface whose seam endpoints differ by
    /// floating-point rounding (within `tol / 2`) still triggers `close_seam` during
    /// `certified_offset`, closing the offset seam bit-for-bit so `AssertValid` Test #5 does not
    /// read a tiny overshoot across the seam as a 180-degree reversal. A genuinely open seam
    /// (gap > `tol / 2`) is not closed.
    #[test]
    fn seam_meets_closes_offset_when_base_seam_differs_by_rounding() {
        let c = core::f64::consts::FRAC_1_SQRT_2;
        let circle = [
            (1.0, 0.0, 1.0),
            (1.0, 1.0, c),
            (0.0, 1.0, 1.0),
            (-1.0, 1.0, c),
            (-1.0, 0.0, 1.0),
            (-1.0, -1.0, c),
            (0.0, -1.0, 1.0),
            (1.0, -1.0, c),
            (1.0, 0.0, 1.0),
        ];
        let pt = |x: f64, y: f64, z: f64, w: f64| CPoint::new(x * w, y * w, z * w, w);
        let mut net: Vec<Vec<CPoint>> = circle
            .iter()
            .map(|&(x, y, w)| vec![pt(x, y, 0.0, w), pt(x, y, 2.0, w)])
            .collect();
        // Perturb the last seam row by 1e-11 (well within tol / 2 = 5e-5, past bit equality).
        net[8][1] = pt(1.0, 1.0e-11, 2.0, 1.0);
        let ku = vec![
            0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
        ];
        let kv = vec![0.0, 0.0, 1.0, 1.0];
        let cyl = Nurb::new(net.clone(), 2, 1, ku.clone(), kv.clone()).unwrap();
        assert!(seam_meets(&cyl, true, -0.5, 1e-4).unwrap());

        let k = Kernel::default();
        let co = certified_offset(&k, &cyl, -0.5, 1e-4).unwrap();
        assert_eq!(
            co.surface.rows().next(),
            co.surface.rows().last(),
            "offset seam should be closed bit-for-bit"
        );
        let bs = crate::nurbs::b_spline_surface::p1::BSplineSurface::from_nurb(co.surface, false);
        let cnet = bs.control_point_net().unwrap();
        assert!(
            !crate::surface::surface::assert_valid::grid_has_non_monotonic_points_to_rounding(
                &cnet.points,
                cnet.v_count,
                true,
                false,
            )
            .unwrap()
        );

        // A genuinely open gap past tol / 2 must not be treated as closed.
        net[8][1] = pt(1.0, 1.0e-3, 2.0, 1.0);
        let open = Nurb::new(net, 2, 1, ku, kv).unwrap();
        assert!(!seam_meets(&open, true, -0.5, 1e-4).unwrap());
    }

    /// `boundary_lies_on_quadric` certifies a revolved boundary curve on its coaxial cylinder
    /// both bare (`d = 0`) and offset along its tangent normal (`d = +3`), and refuses a
    /// cylinder of another radius or a tilted cone whose normal does not match the offset.
    #[test]
    fn boundary_lies_on_quadric_certifies_tangent_offset_and_refuses_mismatched() {
        use crate::surface::implicit::Implicit;
        use crate::surface::side::BoxSide;
        let c = core::f64::consts::FRAC_1_SQRT_2;
        let circle = [
            (1.0, 0.0, 1.0),
            (1.0, 1.0, c),
            (0.0, 1.0, 1.0),
            (-1.0, 1.0, c),
            (-1.0, 0.0, 1.0),
            (-1.0, -1.0, c),
            (0.0, -1.0, 1.0),
            (1.0, -1.0, c),
            (1.0, 0.0, 1.0),
        ];
        // Cubic Bezier profile tangent to r = 25 at z = 20 and r = 15 at z = 60.
        let gen = [(25.0, 20.0), (25.0, 31.0), (15.0, 45.0), (15.0, 60.0)];
        let net: Vec<Vec<CPoint>> = circle
            .iter()
            .map(|&(cx, cy, w)| {
                gen.iter()
                    .map(|&(r, z)| CPoint::new(cx * r * w, cy * r * w, z * w, w))
                    .collect()
            })
            .collect();
        let ku = vec![
            0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
        ];
        let kv = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let s = Nurb::new(net, 2, 3, ku.clone(), kv).unwrap();
        let cyl = |radius: f64| Implicit::Cone {
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            radius,
            tan_angle: 0.0,
        };
        assert!(boundary_lies_on_quadric(&s, BoxSide::VMin, 0.0, &cyl(25.0), 1e-5).unwrap());
        assert!(boundary_lies_on_quadric(&s, BoxSide::VMax, 0.0, &cyl(15.0), 1e-5).unwrap());
        assert!(!boundary_lies_on_quadric(&s, BoxSide::VMin, 0.0, &cyl(28.0), 1e-5).unwrap());

        assert!(boundary_lies_on_quadric(&s, BoxSide::VMin, 3.0, &cyl(28.0), 1e-5).unwrap());
        assert!(boundary_lies_on_quadric(&s, BoxSide::VMax, 3.0, &cyl(18.0), 1e-5).unwrap());
        assert!(boundary_lies_on_quadric(&s, BoxSide::VMin, -3.0, &cyl(22.0), 1e-5).unwrap());
        assert!(!boundary_lies_on_quadric(&s, BoxSide::VMin, 3.0, &cyl(25.0), 1e-5).unwrap());

        // A tilted cone (tan_angle != 0) is refused for nonzero offset because its normal
        // varies with distance off the base cone.
        let tilted_cone = Implicit::Cone {
            origin: Vec3::new(0.0, 0.0, 20.0),
            axis: Vec3::Z,
            radius: 25.0 + 3.0 * core::f64::consts::SQRT_2,
            tan_angle: 1.0,
        };
        assert!(!boundary_lies_on_quadric(&s, BoxSide::VMin, 3.0, &tilted_cone, 1e-5).unwrap());

        // A straight frustum meeting cyl(25) non-tangently at z = 20: bare curve lies on
        // cyl(25), but d = +3 against cyl(28) is refused because the normals do not align.
        let frustum_gen = [(25.0, 20.0), (15.0, 60.0)];
        let frustum_net: Vec<Vec<CPoint>> = circle
            .iter()
            .map(|&(cx, cy, w)| {
                frustum_gen
                    .iter()
                    .map(|&(r, z)| CPoint::new(cx * r * w, cy * r * w, z * w, w))
                    .collect()
            })
            .collect();
        let frustum = Nurb::new(frustum_net, 2, 1, ku, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        assert!(boundary_lies_on_quadric(&frustum, BoxSide::VMin, 0.0, &cyl(25.0), 1e-5).unwrap());
        assert!(!boundary_lies_on_quadric(&frustum, BoxSide::VMin, 3.0, &cyl(28.0), 1e-5).unwrap());
    }

    /// #33140: an offset inset past both principal radii has `(1 - d k1) < 0` and
    /// `(1 - d k2) < 0`, so their product `Q = (1 - d k1)(1 - d k2)` turns positive again
    /// while the offset sheet is inverted inside out. Both general and pole-factored
    /// regularity proofs must refuse it as folding (naming the smallest principal radius)
    /// rather than certifying it regular, while outward and sub-radius offsets stay regular.
    #[test]
    fn issue_33140_inset_past_both_principal_radii_is_not_certified_regular() {
        let k = Kernel::default();
        let b = Binomials::new();
        let pt = |x: f64, y: f64, z: f64, w: f64| CPoint::new(x * w, y * w, z * w, w);
        let c = core::f64::consts::FRAC_1_SQRT_2;

        // Synthetic doubly-inverted form: d k1 = d k2 = 2, X = 1 ->
        // q0 = 1 + 4 = 5, q1 = 4, Q = 5 - 4 = +1 > 0, but 2 X^3 - q1 = -2 < 0.
        let inverted = RegularityForms {
            q0: Bounded::exact(Bernstein2::constant(5.0)),
            q1: Bounded::exact(Bernstein2::constant(4.0)),
            x2: Bounded::exact(Bernstein2::constant(1.0)),
            pole_factored: false,
            trace: None,
        };
        assert!(
            !inverted.certified(&b).unwrap(),
            "doubly-inverted regularity form must not certify as regular"
        );
        // At a sharp pole the trace keeps a factor `L = 1 - v`: with X = 1, q1 = 1.5 and
        // q0 = 2, Q = +0.5 everywhere, but 2 L X^3 - q1 = -0.5 at the middle (2 X^3 - q1 would
        // be +0.5). With q1 = 0.5 the trace is +0.5 there and the patch is regular.
        let sharp = |q1: f64| RegularityForms {
            q0: Bounded::exact(Bernstein2::constant(2.0)),
            q1: Bounded::exact(Bernstein2::constant(q1)),
            x2: Bounded::exact(Bernstein2::constant(1.0)),
            pole_factored: true,
            trace: Some(Bounded::exact(Bernstein2::one_minus_v())),
        };
        assert!(
            !sharp(1.5).certified(&b).unwrap() && sharp(1.5).middle() < 0.0,
            "a doubly-inverted form at a sharp pole must not certify as regular"
        );
        assert!(sharp(0.5).certified(&b).unwrap() && sharp(0.5).middle() > 0.0);
        // Its quarters away from the pole and at it carry the factor with them.
        assert!(sharp(1.5)
            .quarters()
            .iter()
            .filter(|q| q.trace.as_ref().unwrap().f.eval(0.5, 0.5) < 0.5)
            .all(|q| !q.certified(&b).unwrap()));

        // Regular form with varying X where coarse range `2 x_min^3 - q1_max` is negative
        // (0.25 - 0.5 = -0.25) while Q > 0 everywhere and `2 X^3 - q1 > 0` at the midpoint:
        // must still certify regular on the connected patch without subdividing.
        let varying_regular = RegularityForms {
            q0: Bounded::exact(Bernstein2::constant(1.0)),
            q1: Bounded::exact(Bernstein2::constant(0.5)),
            x2: Bounded::exact(Bernstein2::new(1, 0, vec![0.25, 2.25]).unwrap()),
            pole_factored: false,
            trace: None,
        };
        assert!(
            varying_regular.certified(&b).unwrap(),
            "regular form with positive Q and positive midpoint trace must certify"
        );

        // 1. Exact rational biquadratic octant of a sphere of radius R = 5 (outward normal
        //    S_u x S_v points away from origin, so inset is d < 0, outward is d > 0).
        //    Pole at v = 1 exercises RegularityForms::new_pole.
        let r = 5.0_f64;
        let horiz = [(1.0, 0.0, 1.0), (1.0, 1.0, c), (0.0, 1.0, 1.0)];
        let merid = [(1.0, 0.0, 1.0), (1.0, 1.0, c), (0.0, 1.0, 1.0)];
        let sphere_net: Vec<Vec<CPoint>> = horiz
            .iter()
            .map(|&(hx, hy, hw)| {
                merid
                    .iter()
                    .map(|&(mr, mz, mw)| pt(r * hx * mr, r * hy * mr, r * mz, hw * mw))
                    .collect()
            })
            .collect();
        let quad_knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let polar_octant =
            Nurb::new(sphere_net, 2, 2, quad_knots.clone(), quad_knots.clone()).unwrap();

        // Check orientation: outward offset (+10) and sub-radius inset (-2) are regular;
        // inset past both principal radii (-10 = -2R) must fold with largest ~ R = 5.
        assert_eq!(
            certify_regular(&k, &polar_octant, 10.0, None).unwrap(),
            Regularity::Regular
        );
        assert_eq!(
            certify_regular(&k, &polar_octant, -2.0, None).unwrap(),
            Regularity::Regular
        );
        match certify_regular(&k, &polar_octant, -10.0, None).unwrap() {
            Regularity::Folds { largest, .. } => {
                assert!((largest - r).abs() < 1e-6, "polar octant largest={largest}");
            }
            other => panic!("polar octant inset -10 (2R) expected Folds, got {other:?}"),
        }
        // Exact collapse at d = -R (1 - d k1 = 1 - d k2 = 0) must not certify regular or fold.
        assert_eq!(
            certify_regular(&k, &polar_octant, -5.0, None).unwrap(),
            Regularity::NotCertified
        );
        // Direct fold witness on the sphere: doubly inverted (-10) folds; collapse (-5),
        // valid inset (-2), and outward (+10) do not.
        let sphere_witness = witness_net(&polar_octant).unwrap();
        assert!(proved_fold(&sphere_witness, -10.0, 0.5, 0.25));
        assert!(!proved_fold(&sphere_witness, -5.0, 0.5, 0.25));
        assert!(!proved_fold(&sphere_witness, -2.0, 0.5, 0.25));
        assert!(!proved_fold(&sphere_witness, 10.0, 0.5, 0.25));

        // 2. Non-polar sub-patch of the same sphere (v in [0, 0.5], no pole): exercises the
        //    general RegularityForms::new path.
        let sub_box = Some([0.0, 1.0, 0.0, 0.5]);
        assert_eq!(
            certify_regular(&k, &polar_octant, 10.0, sub_box).unwrap(),
            Regularity::Regular
        );
        assert_eq!(
            certify_regular(&k, &polar_octant, -2.0, sub_box).unwrap(),
            Regularity::Regular
        );
        match certify_regular(&k, &polar_octant, -10.0, sub_box).unwrap() {
            Regularity::Folds { largest, .. } => {
                assert!(
                    (largest - r).abs() < 1e-6,
                    "non-polar sphere largest={largest}"
                );
            }
            other => panic!("non-polar sphere inset -10 (2R) expected Folds, got {other:?}"),
        }

        // 3. Polynomial dome z = -(x^2 / 4 + y^2 / 10) over [-0.5, 0.5]^2: principal radii
        //    at the apex are R1 = 2 and R2 = 5 (outward normal +Z, so inset is d < 0).
        //    Singly inverted (-3: R1 < |d| < R2) and doubly inverted (-10: |d| > R2) must
        //    both report Folds with largest ~ R1 = 2; outward (+10) and inset (-1) stay Regular.
        let xs = [-0.5_f64, 0.0, 0.5];
        let ys = [-0.5_f64, 0.0, 0.5];
        // For quadratic f(x) = -a x^2 on [-h, h], Bezier control values are [-a h^2, +a h^2, -a h^2].
        let bz = |h: f64, a: f64| [-a * h * h, a * h * h, -a * h * h];
        let zx = bz(0.5, 0.25);
        let zy = bz(0.5, 0.10);
        let dome_net: Vec<Vec<CPoint>> = xs
            .iter()
            .zip(zx.iter())
            .map(|(&x, &zxi)| {
                ys.iter()
                    .zip(zy.iter())
                    .map(|(&y, &zyj)| pt(x, y, zxi + zyj, 1.0))
                    .collect()
            })
            .collect();
        let dome = Nurb::new(dome_net, 2, 2, quad_knots.clone(), quad_knots).unwrap();
        assert_eq!(
            certify_regular(&k, &dome, 10.0, None).unwrap(),
            Regularity::Regular
        );
        assert_eq!(
            certify_regular(&k, &dome, -1.0, None).unwrap(),
            Regularity::Regular
        );
        // Singly inverted (-3: R1 < |d| < R2), mixed fold/collapse (-5: |d| = R2 > R1),
        // and doubly inverted (-10: |d| > R2) must all report Folds with largest ~ R1 = 2.
        for d in [-3.0, -5.0, -10.0] {
            match certify_regular(&k, &dome, d, None).unwrap() {
                Regularity::Folds { largest, .. } => {
                    assert!(
                        (largest - 2.0).abs() < 1e-4,
                        "dome d={d} expected largest ~ 2.0, got {largest}"
                    );
                }
                other => panic!("dome d={d} expected Folds, got {other:?}"),
            }
        }
    }

    /// The Bezier profile `(x, r)` turned by `angle` about the x axis in `arcs` equal rational
    /// quadratic arcs, from the xy plane towards +z: the circles along u, the profile along v
    /// (`S_u x S_v` points away from the axis where the profile runs towards +x).
    fn turned(profile: &[(f64, f64)], angle: f64, arcs: usize) -> Nurb {
        let q = profile.len() - 1;
        let mut vk = vec![0.0; q + 1];
        vk.extend(vec![1.0; q + 1]);
        turned_on(profile, &vk, angle, arcs)
    }

    /// [`turned`] with the profile a B-spline of degree `vk.len() - profile.len() - 1` on the
    /// knots `vk`.
    fn turned_on(profile: &[(f64, f64)], vk: &[f64], angle: f64, arcs: usize) -> Nurb {
        #[allow(clippy::cast_precision_loss)] // a handful of arcs
        let half = angle / (2.0 * arcs as f64);
        let c = det::cos(half);
        let net = (0..=2 * arcs)
            .map(|i| {
                #[allow(clippy::cast_precision_loss)]
                let a = half * i as f64;
                let (scale, w) = if i % 2 == 0 { (1.0, 1.0) } else { (1.0 / c, c) };
                profile
                    .iter()
                    .map(|&(x, r)| {
                        let (y, z) = (r * det::cos(a) * scale, r * det::sin(a) * scale);
                        CPoint::new(x * w, y * w, z * w, w)
                    })
                    .collect()
            })
            .collect();
        let mut uk = vec![0.0; 3];
        for i in 1..arcs {
            #[allow(clippy::cast_precision_loss)]
            let t = i as f64 / arcs as f64;
            uk.extend([t, t]);
        }
        uk.extend([1.0; 3]);
        let q = vk.len() - profile.len() - 1;
        Nurb::new(net, 2, q, uk, vk.to_vec()).unwrap()
    }

    /// #28775: the offset of a Bezier turned about an axis it does not reach is built as the
    /// turn of its profile's offset on the base's own circles: a rational net, certified within
    /// the tolerance, its record's bound the one its reader proves bit for bit. Along every
    /// circle it is the offset exactly (each control circle a circle about the axis), and at
    /// the circles' joints (knots of full multiplicity) its normal does not turn: the joint
    /// test holds it to a twelfth-order gap where a general net's normal could turn within the
    /// bound (#22180).
    #[test]
    fn an_offset_of_a_surface_of_revolution_turns_its_profiles_offset() {
        use core::f64::consts::PI;
        let k = Kernel::default();
        let b = Binomials::new();
        let identity = [(0.0, 1.0), (0.0, 1.0)];
        let profile = [
            (-10.0, 2.0),
            (-10.0, 4.0),
            (-5.0, 6.0),
            (5.0, 6.0),
            (10.0, 4.0),
            (10.0, 2.0),
        ];
        let tol = 1e-6;
        for (angle, arcs) in [(2.0 * PI / 3.0, 2), (PI, 2), (2.0 * PI, 4)] {
            let s = turned(&profile, angle, arcs);
            for d in [0.5, -0.5] {
                let name = format!("turned {angle}, offset {d}");
                let made = certified_offset(&k, &s, d, tol).unwrap();
                let g = &made.surface;
                assert!(made.circle_joints && g.is_rational(), "{name}");
                assert!(made.bound <= tol, "{name}: {}", made.bound);
                let proved = offset_net_bound(&k, &s, g, identity, d).unwrap();
                let taken = made
                    .record_bound
                    .unwrap_or_else(|| panic!("{name}: no record bound"));
                assert_eq!(
                    taken.to_bits(),
                    proved.to_bits(),
                    "{name}: {taken} vs {proved}"
                );
                // every control circle a circle about the x axis: one x and one radius over
                // its homogeneous points (the weights the circle's)
                for j in 0..g.cpts()[0].len() {
                    let col: Vec<(f64, f64)> = g
                        .cpts()
                        .iter()
                        .map(|row| {
                            let c = row[j];
                            (c.x / c.w, (c.y * c.y + c.z * c.z).sqrt() / c.w)
                        })
                        .collect();
                    let (x0, _) = col[0];
                    assert!(
                        col.iter().all(|(x, _)| (x - x0).abs() <= 1e-12),
                        "{name}: column {j} x"
                    );
                }
                // no turn of the normal at the circles' joints
                let (_, mults) = breakpoints(g.u_knots(), DEGREE).unwrap();
                let (_, _, ps) = patches(g).unwrap();
                for (at, &m) in (1..).zip(&mults) {
                    if m == DEGREE {
                        assert!(
                            joint_meets(&ps, true, at, 1.0, 1e-12, &b).unwrap(),
                            "{name}: joint {at}"
                        );
                    }
                }
            }
        }
    }

    /// #28776: the offset of a Bezier turned from a smooth pole on the axis (its first leg
    /// square to it) has its pole row on the axis: every control point of the net's pole row is
    /// the one point `(-10 - d, 0, 0)` on the axis (to rounding), for every turn.
    #[test]
    fn an_offset_of_a_turned_smooth_pole_keeps_its_pole_on_the_axis() {
        use core::f64::consts::PI;
        let k = Kernel::default();
        let profile = [
            (-10.0, 0.0),
            (-10.0, 4.0),
            (-5.0, 6.0),
            (5.0, 6.0),
            (10.0, 4.0),
            (10.0, 2.0),
        ];
        for (angle, arcs) in [(PI / 2.0, 1), (PI, 2), (2.0 * PI, 4)] {
            let s = turned(&profile, angle, arcs);
            for d in [0.5, -0.5] {
                let name = format!("turned {angle}, offset {d}");
                let made = certified_offset(&k, &s, d, 1e-6).unwrap();
                assert!(
                    made.circle_joints && made.bound <= 1e-6,
                    "{name}: {}",
                    made.bound
                );
                let on_axis = Vec3::new(-10.0 - d, 0.0, 0.0);
                for row in made.surface.cpts() {
                    let c = row[0];
                    let p = Vec3::new(c.x / c.w, c.y / c.w, c.z / c.w);
                    assert!(
                        (p - on_axis).length() <= 1e-12,
                        "{name}: {c:?} off the pole"
                    );
                }
            }
        }
    }

    /// A profile meeting the axis at an angle, turned (#28775): its offset away from the axis
    /// is certified regular to the apex (`RegularityForms::new_cone`), the one towards it folds
    /// there, where the profile's offset runs past the axis.
    #[test]
    fn a_turned_sharp_pole_is_regular_outward_and_folds_inward() {
        use core::f64::consts::PI;
        let k = Kernel::default();
        let profile = [
            (-10.0, 0.0),
            (-8.0, 4.0),
            (-5.0, 6.0),
            (5.0, 6.0),
            (10.0, 4.0),
            (10.0, 2.0),
        ];
        for (angle, arcs) in [(PI / 2.0, 1), (PI, 2), (2.0 * PI, 4)] {
            let s = turned(&profile, angle, arcs);
            assert_eq!(
                certify_regular(&k, &s, 0.5, None).unwrap(),
                Regularity::Regular,
                "turned {angle}"
            );
            let folds = certify_regular(&k, &s, -0.5, None).unwrap();
            let Regularity::Folds { at: Some(at), .. } = folds else {
                panic!("turned {angle}: {folds:?}");
            };
            // at the apex, where the inward offset crosses the axis: within d / sin a of it
            let apex = Vec3::new(-10.0, 0.0, 0.0);
            assert!(
                (Vec3::new(at[0], at[1], at[2]) - apex).length()
                    < 0.5 * 5.0_f64.sqrt() / 2.0 + 1e-9,
                "turned {angle}: {at:?}"
            );
        }
    }

    /// #28775 (review): at a joint of the profile where it is tangent continuous but no more (a
    /// cubic's knot three times, its control points beside it on one line at unequal spans), the
    /// exact offset is tangent continuous too. The turned net holds its three control points
    /// there from the exact offset's one-sided derivatives along one tangent, so its two
    /// one-sided derivatives are the exact offset's and parallel to the rounding, at the
    /// generator and on every turn of it; interpolated at its Greville abscissae alone, the
    /// net turned there within its bound.
    #[test]
    fn a_turned_net_is_tangent_continuous_where_its_profile_is() {
        use crate::nurbs::knots::Side;
        use crate::nurbs::srf_adv::p2::eval_pt_normal_deriv;
        use core::f64::consts::PI;
        let k = Kernel::default();
        let profile = [
            (-10.0, 2.0),
            (-8.0, 3.0),
            (-2.0, 5.0),
            (0.0, 6.0),
            (4.0, 8.0),
            (8.0, 6.0),
            (10.0, 2.0),
        ];
        let vk = [0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 0.5, 1.0, 1.0, 1.0, 1.0];
        for (angle, arcs) in [(PI / 2.0, 1), (PI, 2)] {
            let s = turned_on(&profile, &vk, angle, arcs);
            for d in [0.5, -0.5] {
                let name = format!("turned {angle}, offset {d}");
                let made = revolution::revolution_offset(&k, &s, d, 1e-6)
                    .unwrap()
                    .unwrap_or_else(|| panic!("{name}: not built as a turn"));
                assert!(made.bound <= 1e-6, "{name}: {}", made.bound);
                for u in [0.0, 0.3, 1.0] {
                    // (the circles' side: the span starting at u, their last one at their end;
                    // `Side::Left` reads a knot in the span starting at it, `Side::Right` in the
                    // one ending at it)
                    let ufl = if u < 1.0 { Side::Left } else { Side::Right };
                    let side = |vfl: Side| {
                        let g = made.surface.derivs(u, 0.5, ufl, vfl, false, 1, 1).unwrap()[0][1];
                        let sv = s.derivs(u, 0.5, ufl, vfl, false, 1, 1).unwrap()[0][1];
                        let nd = eval_pt_normal_deriv(&s, u, 0.5, ufl, vfl).unwrap();
                        (g, sv + nd.nv * d)
                    };
                    let (before, exact_before) = side(Side::Right);
                    let (after, exact_after) = side(Side::Left);
                    let turn = before.cross(after).length() / (before.length() * after.length());
                    assert!(
                        turn <= 1e-12 && before.dot(after) > 0.0,
                        "{name}, u {u}: the net turns by {turn}"
                    );
                    for (g, exact) in [(before, exact_before), (after, exact_after)] {
                        assert!(
                            (g - exact).length() <= 1e-9 * exact.length(),
                            "{name}, u {u}: {g:?} against {exact:?}"
                        );
                    }
                }
            }
        }
    }

    /// The one-sided jet of the net `g` along its v at `(u, v)` in the meridian plane through its
    /// point (the x axis and the point's direction from it): its unit tangent, its curvature and
    /// the curvature's derivative in arc length, on the span ending at `v` (`Side::Right`) or
    /// starting there (`Side::Left`).
    fn meridian_jet(g: &Nurb, u: f64, v: f64, side: Side) -> (Vec3, f64, f64) {
        use crate::nurbs::knots::Side;
        let ufl = if u < 1.0 { Side::Left } else { Side::Right };
        let sd = g.derivs(u, v, ufl, side, false, 0, 3).unwrap();
        let p = sd[0][0];
        let er = Vec3::new(0.0, p.y, p.z) * (1.0 / det::hypot(p.y, p.z));
        let plane = |x: Vec3| (x.x, x.dot(er));
        let [(a1, b1), (a2, b2), (a3, b3)] = [plane(sd[0][1]), plane(sd[0][2]), plane(sd[0][3])];
        let v2 = a1 * a1 + b1 * b1;
        let speed = v2.sqrt();
        let kappa = (a1 * b2 - b1 * a2) / (v2 * speed);
        let dkappa = (a1 * b3 - b1 * a3) / (v2 * speed) - 3.0 * kappa * (a1 * a2 + b1 * b2) / v2;
        (
            Vec3::new(a1, b1, 0.0) * (1.0 / speed),
            kappa,
            dkappa / speed,
        )
    }

    /// #28777: at a simple knot of a cubic profile the profile is `C2`, so `G2`, and its offset
    /// is `G2` too (the offset's curvature `k / (1 - d k)` is continuous where `k` is), though
    /// only `C1` in the parameter. The turned net holds the offset's derivatives there up to the
    /// second on each side, rebuilt on one jet: tangent and curvature agree across the knot, at
    /// the generator and on a turn of it, and the net stays cubic along the profile.
    #[test]
    fn a_turned_net_is_curvature_continuous_where_its_cubic_profile_is() {
        use crate::nurbs::knots::Side;
        use core::f64::consts::PI;
        let k = Kernel::default();
        let profile = [
            (-10.0, 2.0),
            (-7.0, 4.0),
            (-3.0, 6.0),
            (2.0, 6.5),
            (6.0, 5.0),
            (10.0, 2.0),
        ];
        let vk = [0.0, 0.0, 0.0, 0.0, 0.35, 0.6, 1.0, 1.0, 1.0, 1.0];
        for (angle, arcs) in [(PI / 2.0, 1), (PI, 2)] {
            let s = turned_on(&profile, &vk, angle, arcs);
            for d in [0.5, -0.5] {
                let name = format!("turned {angle}, offset {d}");
                let made = revolution::revolution_offset(&k, &s, d, 1e-6)
                    .unwrap()
                    .unwrap_or_else(|| panic!("{name}: not built as a turn"));
                assert!(made.bound <= 1e-6, "{name}: {}", made.bound);
                assert_eq!(made.surface.degrees(), (3, 3), "{name}");
                assert!(
                    sampled_error(&s, &made.surface, d) <= made.bound * 1.000_001 + 1e-12,
                    "{name}"
                );
                for knot in [0.35, 0.6] {
                    for u in [0.0, 0.3] {
                        let (tb, kb, _) = meridian_jet(&made.surface, u, knot, Side::Right);
                        let (ta, ka, _) = meridian_jet(&made.surface, u, knot, Side::Left);
                        assert!(
                            (tb - ta).length() <= 1e-12,
                            "{name}, knot {knot}, u {u}: {tb:?} against {ta:?}"
                        );
                        assert!(
                            (kb - ka).abs() <= 1e-9 * kb.abs().max(1e-3),
                            "{name}, knot {knot}, u {u}: {kb} against {ka}"
                        );
                    }
                }
            }
        }
    }

    /// #28777: a quartic profile is `C3` at a simple knot, so `G3`, and so is its offset. The
    /// net is quartic along the profile (cubic would carry only `C2` at its own knots) and holds
    /// the offset's derivatives there up to the third, on one jet: tangent, curvature and its
    /// derivative in arc length agree across the knot. A quintic profile, `G4` at a simple knot,
    /// gets the same quartic net: `G4` is not built (its hold would take the base's fifth
    /// derivatives, past the evaluation's), and the net is `G3` there.
    #[test]
    fn a_turned_net_keeps_third_order_continuity_where_its_profile_has_it() {
        use crate::nurbs::knots::Side;
        use core::f64::consts::PI;
        let k = Kernel::default();
        let quartic = [
            (-10.0, 2.0),
            (-7.0, 4.0),
            (-3.0, 6.0),
            (2.0, 6.5),
            (6.0, 5.0),
            (10.0, 2.0),
        ];
        let quartic_knots = [0.0, 0.0, 0.0, 0.0, 0.0, 0.45, 1.0, 1.0, 1.0, 1.0, 1.0];
        let quintic = [
            (-10.0, 2.0),
            (-8.0, 3.5),
            (-4.0, 5.5),
            (0.0, 6.5),
            (4.0, 6.0),
            (7.0, 4.5),
            (10.0, 2.0),
        ];
        let quintic_knots = [
            0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.45, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0,
        ];
        for (profile, vk) in [
            (&quartic[..], &quartic_knots[..]),
            (&quintic[..], &quintic_knots[..]),
        ] {
            let s = turned_on(profile, vk, PI, 2);
            for d in [0.5, -0.5] {
                let name = format!("degree {}, offset {d}", vk.len() - profile.len() - 1);
                let made = revolution::revolution_offset(&k, &s, d, 1e-6)
                    .unwrap()
                    .unwrap_or_else(|| panic!("{name}: not built as a turn"));
                assert!(made.bound <= 1e-6, "{name}: {}", made.bound);
                assert_eq!(made.surface.degrees(), (3, 4), "{name}");
                assert!(
                    sampled_error(&s, &made.surface, d) <= made.bound * 1.000_001 + 1e-12,
                    "{name}"
                );
                for u in [0.0, 0.3] {
                    let (tb, kb, sb) = meridian_jet(&made.surface, u, 0.45, Side::Right);
                    let (ta, ka, sa) = meridian_jet(&made.surface, u, 0.45, Side::Left);
                    assert!(
                        (tb - ta).length() <= 1e-12,
                        "{name}, u {u}: {tb:?} against {ta:?}"
                    );
                    assert!(
                        (kb - ka).abs() <= 1e-9 * kb.abs().max(1e-3),
                        "{name}, u {u}: {kb} against {ka}"
                    );
                    assert!(
                        (sb - sa).abs() <= 1e-8 * sb.abs().max(1e-3),
                        "{name}, u {u}: {sb} against {sa}"
                    );
                }
            }
        }
    }

    /// #28777 (review): a surface of revolution whose turned net cannot be certified within the
    /// tolerance in the budget is refused by the turned construction with that reason, and the
    /// general net is built in its place ([`certified_offset`] gets `None`), as main built it for
    /// every surface: a tolerance of 1e-30 mm is below what any net of these numbers can be proved
    /// within, and one round of sampling and one of proofs spend the budget on the path the full
    /// one takes (the full budget, 14 rounds of each, takes half an hour in a debug build). A base
    /// over the budget is left to the general net too
    /// (`a_base_past_the_budget_is_refused_before_its_patches_are_decomposed`).
    #[test]
    fn a_turn_not_certified_in_the_budget_leaves_the_base_to_the_general_net() {
        use core::f64::consts::PI;
        let k = Kernel::default();
        let profile = [
            (-10.0, 2.0),
            (-10.0, 4.0),
            (-5.0, 6.0),
            (5.0, 6.0),
            (10.0, 4.0),
            (10.0, 2.0),
        ];
        let s = turned(&profile, PI, 2);
        let budget = revolution::Budget {
            rounds: 1,
            spans: MAX_SPANS,
        };
        let refused = revolution::revolution_offset_within(&k, &s, 0.5, 1e-30, budget);
        assert!(
            matches!(refused, Err(SolidError::NotConverged { iterations: 1, .. })),
            "{:?}",
            refused.map(|m| m.map(|m| m.bound))
        );
        let general = revolution::revolution_offset_or_general(&k, &s, 0.5, 1e-30, budget);
        assert!(
            matches!(general, Ok(None)),
            "{:?}",
            general.map(|m| m.map(|m| m.bound))
        );
        // a cancel is no failure of the construction: it is returned, not handed on
        let mut k = Kernel::default();
        k.set_cancel_token(crate::kernel::CancelToken::after_polls(1));
        let cancelled = revolution::revolution_offset_or_general(&k, &s, 0.5, 1e-30, budget);
        assert!(
            cancelled.as_ref().is_err_and(SolidError::is_cancelled),
            "{:?}",
            cancelled.map(|m| m.map(|m| m.bound))
        );
    }

    /// #28776 (review): at an interior knot the proved normal is the requested side's. The two
    /// bilinear spans `S = (u - 1 + v, a v, 2 a max(u - 1, 0))`, `a = 2^-40`, meet at `u = 1`
    /// with both numerators short: `(0, 0, a)` on the span ending there, `(-2a^2, 2a, a)` on the
    /// one starting there. A hull over both spans proved the numerator nonzero by its `z` and
    /// gave the middle `(-a^2, a, a)`, neither side's normal.
    #[test]
    fn a_proved_normal_at_a_knot_is_the_requested_sides() {
        let a = det::powi(2.0, -40);
        let point =
            |u: f64, v: f64| CPoint::new(u - 1.0 + v, a * v, 2.0 * a * (u - 1.0).max(0.0), 1.0);
        let net = [0.0, 1.0, 2.0]
            .iter()
            .map(|&u| [0.0, 1.0].iter().map(|&v| point(u, v)).collect())
            .collect();
        let s = Nurb::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 2.0, 2.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let about = Vec3::new(0.5, 0.5 * a, 0.0);
        let unit = |side| {
            // the numerator is about `2^-40` long, below `unitize`'s threshold
            proved_normal(&s, 1.0, 0.5, [side, Side::Left], about, 1.0, 1e-9, 1).map_or_else(
                || panic!("{side:?}: not proved"),
                |(n, _)| n * (1.0 / n.length()),
            )
        };
        let ending = unit(Side::Right);
        assert!(
            (ending - Vec3::new(0.0, 0.0, 1.0)).length() <= 1e-9,
            "{ending:?}"
        );
        let starting = unit(Side::Left);
        let expected = Vec3::new(0.0, 2.0, 1.0) * (1.0 / 5.0_f64.sqrt());
        assert!((starting - expected).length() <= 1e-9, "{starting:?}");
    }

    /// #28776 (review): the proved normal's direction is bounded, not just its middle's sign. A
    /// bilinear patch `S = u A + v B` with `A = (1, 1, 1)` and `B = A + a (0, 1, -1)`, `a = 2^-52`,
    /// has the exact numerator `a (2, -1, -1)`: no component of its enclosure holds zero, but the
    /// enclosure is as wide as the numerator, so its middle's direction is unproved and the
    /// offset point displaced along it by a long `d` would be off by far more than `tol`. A
    /// patch with well-separated tangents is proved at the same `d`.
    #[test]
    fn a_proved_normal_bounds_its_direction() {
        let a = det::powi(2.0, -52);
        let patch = |a: f64| {
            let bilinear = |bx: f64, by: f64, bz: f64| {
                let corner = |x: f64, y: f64, z: f64| CPoint::new(x, y, z, 1.0);
                let (ax, ay, az) = (1.0, 1.0, 1.0);
                Nurb::new(
                    vec![
                        vec![corner(0.0, 0.0, 0.0), corner(bx, by, bz)],
                        vec![corner(ax, ay, az), corner(ax + bx, ay + by, az + bz)],
                    ],
                    1,
                    1,
                    vec![0.0, 0.0, 1.0, 1.0],
                    vec![0.0, 0.0, 1.0, 1.0],
                )
                .unwrap()
            };
            bilinear(1.0, 1.0 + a, 1.0 - a)
        };
        let about = Vec3::new(0.0, 0.0, 0.0);
        let sides = [Side::Left, Side::Left];
        let s = patch(a);
        assert!(proved_normal(&s, 0.0, 0.0, sides, about, 1e3, 1e-9, 1).is_none());
        let straight = patch(1.0);
        assert!(proved_normal(&straight, 0.0, 0.0, sides, about, 1e3, 1e-9, 1).is_some());
    }

    /// #28775 (review): a turn is taken for a surface of revolution only where its circles are
    /// circles. A rational quarter ellipse `(2, 0), (2, 1), (0, 1)`, weights `1, sqrt 1/2, 1`,
    /// extruded along its axis, has every column the shape of the widest turned: its offset's
    /// radii at the ends, `2.1` and `1.1`, are not in the ratio `2 : 1` a turned net keeps, so
    /// a turned net could never be certified, and its refusal would stop the general net. It is
    /// not recognised, and the general net certifies it; the circle's quarter, the same net with
    /// `(1, 0), (1, 1), (0, 1)`, is recognised and certified as a turn.
    #[test]
    fn an_extruded_ellipse_is_left_to_the_general_net() {
        let k = Kernel::default();
        let c = core::f64::consts::FRAC_1_SQRT_2;
        let extruded = |ends: [(f64, f64); 3]| {
            let net = ends
                .iter()
                .zip([1.0, c, 1.0])
                .map(|(&(x, y), w)| {
                    [0.0, 1.0]
                        .iter()
                        .map(|&z| CPoint::new(x * w, y * w, z * w, w))
                        .collect()
                })
                .collect();
            Nurb::new(
                net,
                2,
                1,
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap()
        };
        let budget = revolution::Budget {
            rounds: MAX_ROUNDS,
            spans: MAX_SPANS,
        };
        let ellipse = extruded([(2.0, 0.0), (2.0, 1.0), (0.0, 1.0)]);
        let taken = revolution::revolution_offset_within(&k, &ellipse, 0.1, 1e-6, budget);
        assert!(
            matches!(taken, Ok(None)),
            "{:?}",
            taken.map(|m| m.map(|m| m.bound))
        );
        let made = certified_offset(&k, &ellipse, 0.1, 1e-6).unwrap();
        assert!(!made.circle_joints && made.bound <= 1e-6, "{}", made.bound);
        let circle = extruded([(1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]);
        let turned = revolution::revolution_offset_within(&k, &circle, 0.1, 1e-6, budget)
            .unwrap()
            .expect("the circle's quarter is a turn");
        assert!(
            turned.circle_joints && turned.bound <= 1e-6,
            "{}",
            turned.bound
        );
    }

    /// #28777 (review): a pole is smooth only where its limit normal is one direction to within
    /// `tol / |d|`, asked of the normal itself. `S(u, v) = v C(u)`, `C = (1, a u, a u^2)` with
    /// `a = 2^-50`, collapses at `v = 0`; its leaving tangents `C(u)` lie within `a` of a plane,
    /// far inside their rounding, yet its limit normal `C' x C / |..| = (-a u^2, 2 u, -1) / |..|`
    /// turns by `atan 2` along the boundary: no smooth pole for an offset by 1. The fan `C = (1,
    /// u, 0)`, whose normal is `-Z` all along, is one. Both collapse to one point
    /// ([`collapsed_on_side`]), where the evaluator takes the normal's limits.
    #[test]
    fn a_pole_whose_normal_turns_is_not_smooth() {
        let fan = |c: [(f64, f64, f64); 3]| {
            let net = c
                .iter()
                .map(|&(x, y, z)| vec![CPoint::new(0.0, 0.0, 0.0, 1.0), CPoint::new(x, y, z, 1.0)])
                .collect();
            Nurb::new(
                net,
                2,
                1,
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap()
        };
        let a = det::powi(2.0, -50);
        let turning = fan([(1.0, 0.0, 0.0), (1.0, 0.5 * a, 0.0), (1.0, a, a)]);
        let flat = fan([(1.0, 0.0, 0.0), (1.0, 0.5, 0.0), (1.0, 1.0, 0.0)]);
        let side = |s: &Nurb| {
            let strip = strip_of(&Kernel::default(), s, [0.0, 1.0, 0.0, 1.0], PoleSide::V0)
                .unwrap()
                .expect("a strip");
            smooth_pole_boundary(&Kernel::default(), &strip, PoleSide::V0, 1.0, 1e-9)
        };
        assert!(side(&turning).unwrap().is_none());
        // both collapse to one point: the turning one is a pole of the base, not of the offset
        for s in [&turning, &flat] {
            let collapsed =
                collapsed_on_side(&Kernel::default(), s, [0.0, 1.0, 0.0, 1.0], PoleSide::V0)
                    .unwrap();
            assert_eq!(collapsed, Some(Vec3::new(0.0, 0.0, 0.0)));
        }
        let (pole, n) = side(&flat).unwrap().expect("a flat fan's pole is smooth");
        assert_eq!(pole, Vec3::new(0.0, 0.0, 0.0));
        assert!((n.z.abs() - 1.0).abs() < 1e-15, "{n:?}");
    }

    /// #28777 (review): the evaluator's collapse test reads the strip along the side from the
    /// span's own control rows ([`srf_band_bezier`]), not from the whole net's decomposition: a
    /// fan of 200 spans along `u` and three across collapses at `v = 0` to its pole, and does not
    /// at `v = 1`; a cancelled kernel stops the test.
    #[test]
    fn a_side_collapses_from_its_strip_alone_and_stops_on_a_cancel() {
        use crate::kernel::CancelToken;
        let spans = 200;
        let pole = Vec3::new(1.0, 2.0, 3.0);
        let rows = spans + 2;
        let net: Vec<Vec<CPoint>> = (0..rows)
            .map(|i| {
                let t = f64::from(u32::try_from(i).unwrap()) / 7.0;
                (0..5)
                    .map(|j| {
                        if j == 0 {
                            CPoint::new(pole.x, pole.y, pole.z, NOW)
                        } else {
                            let r = f64::from(j);
                            CPoint::new(
                                pole.x + r * det::cos(t),
                                pole.y + r * det::sin(t),
                                pole.z + r,
                                NOW,
                            )
                        }
                    })
                    .collect()
            })
            .collect();
        let mut u = vec![0.0; 3];
        u.extend((1..spans).map(|i| f64::from(u32::try_from(i).unwrap())));
        u.extend([f64::from(u32::try_from(spans).unwrap()); 3]);
        let v = vec![0.0, 0.0, 0.0, 0.25, 0.5, 1.0, 1.0, 1.0];
        let s = Nurb::new(net, 2, 2, u, v).unwrap();
        let k = Kernel::default();
        let uv_box = [0.0, f64::from(u32::try_from(spans).unwrap()), 0.0, 1.0];
        let strip = strip_of(&k, &s, uv_box, PoleSide::V0)
            .unwrap()
            .expect("a strip");
        assert_eq!(strip.len(), spans);
        assert!(strip.iter().all(|r| r.len() == 1));
        let found = collapsed_on_side(&k, &s, uv_box, PoleSide::V0)
            .unwrap()
            .expect("a pole");
        assert!(
            (found - pole).length() <= 1e-15 * pole.length(),
            "{found:?}"
        );
        assert_eq!(
            collapsed_on_side(&k, &s, uv_box, PoleSide::V1).unwrap(),
            None
        );
        // a box inside the domain, its side at no knot: the strip of its own span, no pole there
        let inner = [10.5, 20.25, 0.1, 0.9];
        assert_eq!(
            collapsed_on_side(&k, &s, inner, PoleSide::V0).unwrap(),
            None
        );
        let mut cancelled = Kernel::default();
        let token = CancelToken::new();
        token.cancel();
        cancelled.set_cancel_token(token);
        assert!(collapsed_on_side(&cancelled, &s, uv_box, PoleSide::V0).is_err());
    }

    /// #28777 (review): the normal-turn test polls the cancel token, and reports a cancel as an
    /// error, never as a turn that is not within the angle. A turn that stays on `n_hat` is within
    /// it on a live kernel; on a cancelled one the same call fails.
    #[test]
    fn the_normal_turn_test_stops_on_a_cancel_and_does_not_answer_false() {
        use crate::kernel::CancelToken;
        let turn =
            |x: f64, y: f64, z: f64| [x, y, z].map(|c| Bernstein2::new(1, 0, vec![c, c]).unwrap());
        let turns = vec![(turn(0.0, 0.0, 1.0), 0.0)];
        let n_hat = Vec3::new(0.0, 0.0, 1.0);
        assert!(normal_turn_within(&Kernel::default(), &turns, n_hat, 1.0, 1e-9).unwrap());
        let mut cancelled = Kernel::default();
        let token = CancelToken::new();
        token.cancel();
        cancelled.set_cancel_token(token);
        let err = normal_turn_within(&cancelled, &turns, n_hat, 1.0, 1e-9).unwrap_err();
        assert!(err.is_cancelled(), "{err:?}");
    }

    /// #28777 (review): a cancel that comes while [`record_bound`] walks the row it gives up at is
    /// met as a cancel, not answered `None`: without "Certify geometry" the caller reads no record
    /// bound, and would keep the net. The row has no breakpoints, so the walk gives up there; the
    /// token turns cancelled at the second poll, the first after the row's own.
    #[test]
    fn a_record_bound_given_up_meets_a_cancel_that_came_in_its_row() {
        use crate::kernel::CancelToken;
        let b = Binomials::new();
        let bound = |polls: u64| {
            let mut k = Kernel::default();
            k.set_cancel_token(CancelToken::after_polls(polls));
            record_bound(&k, &[], &[], &[], &[], &[], &[Vec::new()], &[], 1.0, &b)
        };
        assert_eq!(bound(u64::MAX).unwrap(), None);
        let err = bound(2).unwrap_err();
        assert!(err.is_cancelled(), "{err:?}");
    }

    /// #28775 (review): the recognition's tolerance is the shape's own, not its distance from
    /// the world origin's. A quarter ellipse with the axes `10` and `10.01`, extruded along its
    /// axis at `z = 1e8`, was within `1e-9 (1 + 1e8)` of a circle, and its turned net could not
    /// converge (the offset refused, the general net never tried). It is left to the general net;
    /// the circle's quarter, the axes `10` and `10`, is still recognised there and turned.
    /// #28777 (review): nor is its length along the axis part of its shape: the same ellipse
    /// extruded from `z = 0` to `1e8` is left to the general net too, the circle still turned.
    #[test]
    fn a_far_ellipse_is_not_taken_for_a_circle() {
        let k = Kernel::default();
        let c = core::f64::consts::FRAC_1_SQRT_2;
        let far = 1e8;
        let extruded = |[a, b]: [f64; 2], [z0, z1]: [f64; 2]| {
            let net = [(a, 0.0), (a, b), (0.0, b)]
                .iter()
                .zip([1.0, c, 1.0])
                .map(|(&(x, y), w)| {
                    [z0, z1]
                        .iter()
                        .map(|&z| CPoint::new(x * w, y * w, z * w, w))
                        .collect()
                })
                .collect();
            Nurb::new(
                net,
                2,
                1,
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap()
        };
        let budget = revolution::Budget {
            rounds: MAX_ROUNDS,
            spans: MAX_SPANS,
        };
        for zs in [[far, far + 1.0], [0.0, far]] {
            let ellipse = extruded([10.0, 10.01], zs);
            let taken = revolution::revolution_offset_within(&k, &ellipse, 0.1, 1e-6, budget);
            assert!(
                matches!(taken, Ok(None)),
                "{zs:?}: {:?}",
                taken.map(|m| m.map(|m| m.bound))
            );
            let made = certified_offset(&k, &ellipse, 0.1, 1e-6).unwrap();
            assert!(
                !made.circle_joints && made.bound <= 1e-6,
                "{zs:?}: {}",
                made.bound
            );
            let circle = extruded([10.0, 10.0], zs);
            let turned = revolution::revolution_offset_within(&k, &circle, 0.1, 1e-6, budget)
                .unwrap()
                .expect("the circle's quarter is a turn");
            assert!(
                turned.circle_joints && turned.bound <= 1e-6,
                "{zs:?}: {}",
                turned.bound
            );
        }
    }

    /// #28775 (review): the span budget counts every span of the turned net, the base's own and
    /// the ones its joints hold, before a patch of it is built. A half turn in two arcs that the
    /// first proof certifies has two spans along its circles: a budget of one refuses it before
    /// any proof (`iterations: 0`), where counting only the knots refinement adds let it pass.
    #[test]
    fn a_turned_net_past_the_span_budget_is_refused_before_it_is_proved() {
        use core::f64::consts::PI;
        let k = Kernel::default();
        let profile = [
            (-10.0, 2.0),
            (-10.0, 4.0),
            (-5.0, 6.0),
            (5.0, 6.0),
            (10.0, 4.0),
            (10.0, 2.0),
        ];
        let s = turned(&profile, PI, 2);
        let within = |spans| revolution::Budget {
            rounds: MAX_ROUNDS,
            spans,
        };
        let made = revolution::revolution_offset_within(&k, &s, 0.5, 1e-6, within(MAX_SPANS));
        assert!(
            matches!(made, Ok(Some(_))),
            "{:?}",
            made.map(|m| m.map(|m| m.bound))
        );
        let refused = revolution::revolution_offset_within(&k, &s, 0.5, 1e-6, within(1));
        assert!(
            matches!(refused, Err(SolidError::NotConverged { iterations: 0, .. })),
            "{:?}",
            refused.map(|m| m.map(|m| m.bound))
        );
    }

    /// #28777 (review): the base's own spans and patches are counted from its knots before any
    /// patch is decomposed. A four-arc cylinder whose straight meridian is split into 6,000
    /// degree-one spans has 24,000 patches, past [`MAX_SPANS`] spans along the meridian and past
    /// [`MAX_REGULARITY_PATCHES`] in all: the turned construction refuses it with `iterations: 0`,
    /// as the check on the net refuses it, and the offset is left to the general net; the same
    /// cylinder in 4 spans is certified.
    #[test]
    fn a_base_past_the_budget_is_refused_before_its_patches_are_decomposed() {
        use core::f64::consts::PI;
        let k = Kernel::default();
        let cylinder = |spans: usize| {
            #[allow(clippy::cast_precision_loss)]
            let at = |i: usize| i as f64 / spans as f64;
            let profile: Vec<(f64, f64)> = (0..=spans).map(|i| (20.0 * at(i), 10.0)).collect();
            let mut vk = vec![0.0; 2];
            vk.extend((1..spans).map(at));
            vk.extend([1.0; 2]);
            turned_on(&profile, &vk, 2.0 * PI, 4)
        };
        let refused = revolution::revolution_offset_within(
            &k,
            &cylinder(6000),
            0.5,
            1e-6,
            revolution::Budget::FULL,
        );
        assert!(
            matches!(refused, Err(SolidError::NotConverged { iterations: 0, .. })),
            "{:?}",
            refused.map(|m| m.map(|m| m.bound))
        );
        // (#28777 review) the turned construction's refusal is no refusal of the offset: the
        // general net, main's path, is built in its place ([`MAX_SPANS`] does not count the
        // spans the base brings there)
        let general = revolution::revolution_offset(&k, &cylinder(6000), 0.5, 1e-6);
        assert!(
            matches!(general, Ok(None)),
            "{:?}",
            general.map(|m| m.map(|m| m.bound))
        );
        // the same cylinder in 4 spans is far under every count: certified
        let made = revolution::revolution_offset(&k, &cylinder(4), 0.5, 1e-6);
        assert!(
            matches!(made, Ok(Some(_))),
            "{:?}",
            made.map(|m| m.map(|m| m.bound))
        );
    }

    /// #28777 (review): a base with a pole is counted as early. The cone `r = x / 2` over a
    /// meridian of 6,000 spans is offset here (its meridian is regular at the apex), which the
    /// strip beside the apex shows, so the turned construction refuses it as the cylinder above,
    /// and it is left to the general net; a cancel stops it there.
    #[test]
    fn a_base_past_the_budget_with_a_pole_is_refused_from_the_strip_beside_it() {
        use core::f64::consts::PI;
        let k = Kernel::default();
        let cone = |spans: usize| {
            #[allow(clippy::cast_precision_loss)]
            let at = |i: usize| i as f64 / spans as f64;
            let profile: Vec<(f64, f64)> =
                (0..=spans).map(|i| (20.0 * at(i), 10.0 * at(i))).collect();
            let mut vk = vec![0.0; 2];
            vk.extend((1..spans).map(at));
            vk.extend([1.0; 2]);
            turned_on(&profile, &vk, 2.0 * PI, 4)
        };
        let refused = revolution::revolution_offset_within(
            &k,
            &cone(6000),
            0.5,
            1e-6,
            revolution::Budget::FULL,
        );
        assert!(
            matches!(refused, Err(SolidError::NotConverged { iterations: 0, .. })),
            "{:?}",
            refused.map(|m| m.map(|m| m.bound))
        );
        // (#28777 review) the turned construction's refusal is no refusal of the offset: the
        // general net, main's path, is built in its place ([`MAX_SPANS`] does not count the
        // spans the base brings there)
        let general = revolution::revolution_offset(&k, &cone(6000), 0.5, 1e-6);
        assert!(
            matches!(general, Ok(None)),
            "{:?}",
            general.map(|m| m.map(|m| m.bound))
        );
        let made = revolution::revolution_offset(&k, &cone(4), 0.5, 1e-6);
        assert!(
            matches!(made, Ok(Some(_))),
            "{:?}",
            made.map(|m| m.map(|m| m.bound))
        );
    }

    /// #28777 (review): a base over the budget that has a pole this construction cannot offset (a
    /// cone whose meridian stands still at its apex: no common tangent plane, no regular meridian)
    /// is still left to the general net, not refused by the count of its own spans.
    #[test]
    fn a_base_past_the_budget_with_a_pole_for_the_general_net_is_left_to_it() {
        use core::f64::consts::PI;
        let k = Kernel::default();
        let cone = turned(&[(0.0, 0.0), (0.0, 0.0), (5.0, 10.0)], 2.0 * PI, 4);
        for spans in [1, MAX_SPANS] {
            let budget = revolution::Budget {
                rounds: MAX_ROUNDS,
                spans,
            };
            let taken = revolution::revolution_offset_within(&k, &cone, 0.5, 1e-6, budget);
            assert!(
                matches!(taken, Ok(None)),
                "{spans}: {:?}",
                taken.map(|m| m.map(|m| m.bound))
            );
        }
    }

    /// The offset of a Bezier turned from a sharp pole (its first leg `(2, 4)` meets the axis at
    /// an angle) is built as the turn of its profile's offset too: the profile is regular at the
    /// pole, only its turn degenerates, so the offset's pole row is the circle the profile's
    /// offset turns on there, `d / sqrt 5` from the axis and `2 d / sqrt 5` behind the pole
    /// (`S_u x S_v` leaves the axis: outward a hole's rim, inward a circle past the axis). The
    /// net is certified at the pole patch by its once-divided form, and its error, measured
    /// against `S + d N` off the pole, is the profile's: the same at every turn of a profile
    /// point, the circles exact.
    #[test]
    fn an_offset_of_a_turned_sharp_pole_turns_the_profiles_offset_off_the_axis() {
        use core::f64::consts::PI;
        let k = Kernel::default();
        let profile = [
            (-10.0, 0.0),
            (-8.0, 4.0),
            (-5.0, 6.0),
            (5.0, 6.0),
            (10.0, 4.0),
            (10.0, 2.0),
        ];
        let root5 = 5.0_f64.sqrt();
        for (angle, arcs) in [(PI / 2.0, 1), (PI, 2), (2.0 * PI, 4)] {
            let s = turned(&profile, angle, arcs);
            let (ub, vb, ps) = patches(&s).unwrap();
            for d in [0.5, -0.5] {
                let name = format!("turned {angle}, offset {d}");
                let made = revolution::revolution_offset(&k, &s, d, 1e-6)
                    .unwrap()
                    .unwrap_or_else(|| panic!("{name}: not built as a turn"));
                assert!(
                    made.circle_joints && made.bound <= 1e-6,
                    "{name}: {}",
                    made.bound
                );
                assert!(
                    sampled_error(&s, &made.surface, d) <= made.bound * 1.000_001 + 1e-12,
                    "{name}"
                );
                let (gub, gvb, gp) = patches(&made.surface).unwrap();
                // the pole row: the circle of the profile's offset at the pole
                for i in 0..=16 {
                    let u = f64::from(i) / 16.0;
                    let patch = &gp[span_of(&gub, u)][span_of(&gvb, 0.0)];
                    let (a, bb) = local(patch.range, u, 0.0);
                    let p = net_point(patch, a, bb);
                    let r = det::hypot(p.y, p.z);
                    assert!(
                        (p.x - (-10.0 - 2.0 * d / root5)).abs() <= 1e-12,
                        "{name}: {p:?}"
                    );
                    assert!((r - d.abs() / root5).abs() <= 1e-12, "{name}: {p:?}");
                }
                // off the pole, the error the profile's: one value round every circle
                for j in 1..=9 {
                    let v = f64::from(j) * 0.0997;
                    let gap = |u: f64| {
                        let (p, n) = point_and_normal(&ub, &vb, &ps, u, v).unwrap();
                        let patch = &gp[span_of(&gub, u)][span_of(&gvb, v)];
                        let (a, bb) = local(patch.range, u, v);
                        (net_point(patch, a, bb) - (p + n * d)).length()
                    };
                    let first = gap(0.0);
                    for i in 1..=12 {
                        let at = gap(f64::from(i) * 0.0831);
                        assert!(
                            (at - first).abs() <= 1e-12,
                            "{name}: v {v}: {at} vs {first}"
                        );
                    }
                }
            }
        }
    }

    /// #33140 at a sharp pole: an ogive, the profile `(2t, 1 - t^2)` turned a quarter about x,
    /// pointed at `t = 1`. The profile's radius of curvature is `2 (1 + t^2)^1.5`, 2 to
    /// 5.66, and the circles' is less, so inset by 10 both principal factors are negative all
    /// over and their product positive. Outward it stays regular.
    #[test]
    fn issue_33140_a_pointed_net_inset_past_both_radii_is_not_certified_regular() {
        let k = Kernel::default();
        let ogive = turned(
            &[(0.0, 1.0), (1.0, 1.0), (2.0, 0.0)],
            core::f64::consts::FRAC_PI_2,
            1,
        );
        assert_eq!(
            certify_regular(&k, &ogive, 1.0, None).unwrap(),
            Regularity::Regular
        );
        for uv_box in [None, Some([0.0, 1.0, 0.0, 0.5]), Some([0.0, 1.0, 0.5, 1.0])] {
            assert_ne!(
                certify_regular(&k, &ogive, -10.0, uv_box).unwrap(),
                Regularity::Regular,
                "{uv_box:?}"
            );
        }
    }

    /// #32854: a rational cone frustum tapering to a tiny tip circle (radius 2e-5) far from
    /// the origin has `x2` spanning ~11 orders of magnitude across `v`; rebuilding
    /// [`RegularityForms`] on the recentered sub-patch net while bisecting along `v` certifies
    /// outward offsets rapidly at both scale 1 and scale 1000, while still proving inward
    /// folds and refusing a true singular apex (`r1 = 0`, where `detect_pole` is bypassed by
    /// shifting a non-exact pole or keeping `r1 = 0`).
    #[test]
    fn certify_regular_rebuilds_forms_near_tiny_tip_far_from_origin() {
        let k = Kernel::default();
        let c = core::f64::consts::FRAC_1_SQRT_2;
        let circle = [
            (1.0, 0.0, 1.0),
            (1.0, 1.0, c),
            (0.0, 1.0, 1.0),
            (-1.0, 1.0, c),
            (-1.0, 0.0, 1.0),
            (-1.0, -1.0, c),
            (0.0, -1.0, 1.0),
            (1.0, -1.0, c),
            (1.0, 0.0, 1.0),
        ];
        let ku = vec![
            0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
        ];
        let kv = vec![0.0, 0.0, 1.0, 1.0];
        let cone_at = |o: [f64; 3], r0: f64, r1: f64, h: f64| -> Nurb {
            let net: Vec<Vec<CPoint>> = circle
                .iter()
                .map(|&(cx, cy, w)| {
                    vec![
                        CPoint::new((o[0] + cx * r0) * w, (o[1] + cy * r0) * w, o[2] * w, w),
                        CPoint::new(
                            (o[0] + cx * r1) * w,
                            (o[1] + cy * r1) * w,
                            (o[2] + h) * w,
                            w,
                        ),
                    ]
                })
                .collect();
            Nurb::new(net, 2, 1, ku.clone(), kv.clone()).unwrap()
        };

        // `S_u` runs CCW and `S_v` runs up-and-inward, so `S_u x S_v` points outward:
        // `d > 0` offsets outward (never folds), `d < 0` offsets inward (folds at the tip).
        for (label, o, r0, r1, h, d) in [
            (
                "s1 far",
                [100_000.0, -200_000.0, 50_000.0],
                15.00002,
                2e-5,
                20.0,
                2.0,
            ),
            (
                "s1000 far",
                [100_000.0, -200_000.0, 50_000.0],
                15_000.000_02,
                2e-5,
                20_000.0,
                2000.0,
            ),
        ] {
            let s = cone_at(o, r0, r1, h);
            let mut examined = 0usize;
            let got =
                certify_regular_counted(&k, &s, d, None, &WholeBox, None, &mut examined).unwrap();
            assert_eq!(
                got,
                Regularity::Regular,
                "{label}: expected Regular, got {got:?}"
            );
            assert!(
                examined < 500,
                "{label}: expected fast certification, examined {examined} patches"
            );

            // Inward offset must still be proved to fold near the tiny tip.
            let inward = certify_regular(&k, &s, -d, None).unwrap();
            assert!(
                matches!(inward, Regularity::Folds { .. }),
                "{label}: expected inward Folds, got {inward:?}"
            );
        }
    }

    #[test]
    fn offset_net_polls_cancel_per_v_patch_and_grid_row() {
        use crate::kernel::CancelToken;
        // 1 u-span x 6 v-spans cubic-linear curved surface: only 1 outer u row (`gp.len() == 1`),
        // so polling only once per u row would miss all 6 inner v patches and the Greville grid.
        let ku = vec![0.0, 0.0, 1.0, 1.0];
        let kv = vec![
            0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 6.0, 6.0, 6.0,
        ];
        let v_pts: [(f64, f64); 9] = [
            (0.0, 0.0),
            (1.0, 0.6),
            (2.0, 1.4),
            (3.0, 1.8),
            (4.0, 1.5),
            (5.0, 0.9),
            (6.0, 0.3),
            (7.0, 0.1),
            (8.0, 0.0),
        ];
        let row = |x: f64| -> Vec<CPoint> {
            v_pts
                .iter()
                .map(|&(y, z)| CPoint::new(x, y, z, 1.0))
                .collect()
        };
        let s = Nurb::new(vec![row(0.0), row(10.0)], 1, 3, ku, kv).unwrap();

        let probe = CancelToken::after_polls(u64::MAX);
        let mut k = Kernel::default();
        k.set_cancel_token(probe.clone());
        let built = certified_offset(&k, &s, 0.25, 1e-3).unwrap();
        assert!(built.bound <= 1e-3);
        let total_polls = probe.polls().unwrap();
        // Round 0 alone has 1 round poll + >=4 Greville u-rows + >=6 v-patches = >=11 polls.
        assert!(
            total_polls >= 11,
            "expected per-row and per-v-patch cancel polling, saw only {total_polls} polls"
        );

        let cut = CancelToken::after_polls(4);
        k.set_cancel_token(cut);
        let err = certified_offset(&k, &s, 0.25, 1e-3).unwrap_err();
        assert!(err.is_cancelled(), "expected Cancelled, got {err:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
