
    use super::*;
    use crate::nurbs::math::NOW;

    fn line(a: Vec3, b: Vec3) -> Curve {
        Curve::new(
            vec![CPoint::from_point(a), CPoint::from_point(b)],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap()
    }

    #[test]
    fn merge_knot_vectors_basic() {
        let r = [0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0];
        let s = [0.0, 0.0, 0.0, 0.25, 0.5, 0.5, 1.0, 1.0, 1.0];
        let kr = KnotVector::from_slice(&r).unwrap();
        let ks = KnotVector::from_slice(&s).unwrap();
        let (xr, xs) = merge_knot_vectors(&kr, &ks, 2).unwrap();
        assert_eq!(xr, vec![0.25, 0.5]);
        assert!(xs.is_empty());
        let bad = [0.0, 0.0, 0.0, 2.0, 2.0, 2.0];
        let kb = KnotVector::from_slice(&bad).unwrap();
        assert!(merge_knot_vectors(&kr, &kb, 2).is_err());
    }

    #[test]
    fn merge_knot_vectors_start_index_overflow() {
        let knots = [0.0, 0.0, 1.0, 1.0];
        let kr = KnotVector::from_slice(&knots).unwrap();
        let ks = KnotVector::from_slice(&knots).unwrap();
        assert_eq!(
            merge_knot_vectors(&kr, &ks, usize::MAX),
            Err(SolidError::InvalidInput {
                operation: "nurbs::srf_adv::p4::merge_knot_vectors",
                reason: BARE_FLAG_REASON,
            })
        );
    }

    #[test]
    fn merge_knot_vectors_endpoint_mismatch_precedes_start_index_overflow() {
        let r = [0.0, 0.0, 1.0, 1.0];
        let s = [0.0, 0.0, 2.0, 2.0];
        let kr = KnotVector::from_slice(&r).unwrap();
        let ks = KnotVector::from_slice(&s).unwrap();
        assert_eq!(
            merge_knot_vectors(&kr, &ks, usize::MAX),
            Err(SolidError::nurbs(
                "nurbs::srf_adv::p4::merge_knot_vectors",
                NurbsFailure::Input,
            ))
        );
    }

    #[test]
    fn coons_of_unit_square_is_bilinear() {
        let (a, b, c, d) = (
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 1.0, 1.0),
        );
        let mut cu = [line(a, b), line(c, d)];
        let mut cv = [line(a, c), line(b, d)];
        let s = create_coons_srf(&mut cu, &mut cv).unwrap();
        assert_eq!(s.cpt(1, 1).unwrap(), CPoint::new(1.0, 1.0, 1.0, NOW));
        assert_eq!(s.cpt(0, 0).unwrap(), CPoint::new(0.0, 0.0, 0.0, NOW));
    }

    #[test]
    fn adjust_weight_scale_equal_weights() {
        let pw = CPoint::new(0.0, 0.0, 0.0, 1.0);
        let qw = CPoint::new(1.0, 0.0, 0.0, 1.0);
        let rw = CPoint::new(3.0, 0.0, 0.0, 1.0);
        // Collinear lines: the second intersection is parallel.
        assert!(adjust_weight_scale(pw, qw, rw).is_err());
        let rw = CPoint::new(1.0, 2.0, 0.0, 1.0);
        let (wr, alf) = adjust_weight_scale(pw, qw, rw).unwrap();
        assert_eq!(wr, 1.0);
        assert!(alf.is_finite());
    }

    #[test]
    fn rotation_rate_requires_neighbours() {
        let t = line(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0));
        let z = ZSource::Samples {
            z: Vec3::new(0.0, 0.0, 1.0),
            prev: None,
            next: None,
        };
        assert!(rotation_rate_of_change(&t, 0.5, z).is_err());
        let z = ZSource::Samples {
            z: Vec3::new(0.0, 0.0, 1.0),
            prev: None,
            next: Some((Vec3::new(0.0, 0.0, 1.0), 0.6)),
        };
        let r = rotation_rate_of_change(&t, 0.5, z).unwrap();
        assert_eq!(r[2][2], 0.0);
    }

    #[test]
    fn b_vectors_on_a_line_stay_constant() {
        let t = line(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0));
        let b = create_b_vectors(&t, Vec3::new(0.0, 0.0, 2.0), &[0.0, 0.5, 1.0]).unwrap();
        assert_eq!(b.len(), 3);
        assert!(b.iter().all(|v| *v == Vec3::new(0.0, 0.0, 1.0)));
    }

    #[test]
    fn adjust_deriv_srf_same_boundary_copies() {
        let s = create_skin_srf_boundary_derivs(
            &mut line(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0)),
            Vec3::new(0.0, 1.0, 0.0),
            Boundary::Left,
        )
        .unwrap();
        let q = adjust_deriv_srf(&s, Direction::U, Boundary::Left, Boundary::Left).unwrap();
        assert_eq!(q, s);
        let q = adjust_deriv_srf(&s, Direction::U, Boundary::Left, Boundary::Bottom).unwrap();
        assert_eq!(q.degrees(), (s.degrees().1, s.degrees().0));
    }

    #[test]
    fn absurd_cross_section_degree_is_an_error() {
        // fuzz (nlib.srf_adv_p4 fuzz00189, fuzz00067): `p * segments + 1` overflowed or
        // sized the samples.
        let c = line(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0));
        let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        for p in [i64::MAX as usize, 1 << 40] {
            let bad = Curve::new(c.cpts().to_vec(), p, c.knots().to_vec()).unwrap();
            let r = sweep_cross_tangent_crv(
                Vec3::X,
                Vec3::new(1.0, 1.0, 1.0),
                Vec3::ZERO,
                &id,
                &id,
                &bad,
            );
            assert!(r.is_err());
        }
    }

    /// The upright frame `[x | y | z]` of `traj` at `u` with the unit up direction `up`: `x` the
    /// unit tangent, `z` the up direction made square to it and unit, `y = z x x`.
    fn upright_frame(traj: &Curve, u: f64, up: Vec3) -> [Vec3; 3] {
        let (_, x) = traj.eval_tangent(u, Side::Left).unwrap();
        let w = up - x * up.dot(x);
        let z = w * (1.0 / w.length());
        [x, z.cross(x), z]
    }

    /// The closed-form rate of the upright frame ([`ZSource::Up`]) against central differences
    /// of the frame itself, at five parameters round a closed saddle loop (sixteen points of
    /// `(10 cos t, 10 sin t, 3 cos 2t)` interpolated closed, chord-length parameters on
    /// `[a, b]`).
    ///
    /// Step and tolerance: the step is `h = 1e-5 (b - a)`. A central difference is off by
    /// `h^2 |M3| / 6` (`M3` the frame's third derivative) plus its rounding, about
    /// `eps |M| / h`. The loop's radius of curvature stays above about 5 mm and its
    /// parameter runs over about 70 mm of arc, so per unit of the parameter `|M'| <~ 14` and
    /// `|M3| <~ 14^3 ~ 3e3`: truncation below `(1e-5)^2 3e3 / 6 ~ 5e-8` and rounding below
    /// `2.2e-16 / 1e-5 ~ 2e-11`. The tolerance, `1e-5` of the rate's largest entry (at least
    /// 1), stands above both, and far below what a dropped or flipped term costs: the loop's
    /// slope `up . x` reaches about 0.5 and its turn `|x'|` about 14, so either term of
    /// `w' = -(up . x') x - (up . x) x'`, or the `w (w . w')` term of the unit's derivative,
    /// is of the rate's own order, and a sign flip changes the rate by twice the term.
    #[test]
    fn the_upright_rate_is_the_frames_derivative() {
        let points: Vec<Vec3> = (0..16)
            .map(|i| {
                let t = std::f64::consts::TAU * f64::from(i) / 16.0;
                Vec3::new(
                    10.0 * det::cos(t),
                    10.0 * det::sin(t),
                    3.0 * det::cos(2.0 * t),
                )
            })
            .collect();
        let traj = crate::nurbs::b_spline_curve::BSplineCurve::interpolate_points(
            &points,
            None,
            3,
            None,
            None,
            true,
            crate::nurbs::crv_fit::p1::ParamMethod::ChordLength,
        )
        .unwrap()
        .nurb
        .clone()
        .unwrap();
        let up = Vec3::Z;
        let (a, b) = traj.param_bounds();
        let h = 1e-5 * (b - a);
        for f in [0.1, 0.27, 0.45, 0.62, 0.81] {
            let u = a + f * (b - a);
            let rate = rotation_rate_of_change(&traj, u, ZSource::Up(up)).unwrap();
            let (lo, hi) = (
                upright_frame(&traj, u - h, up),
                upright_frame(&traj, u + h, up),
            );
            let mut size = 1.0_f64;
            for row in &rate {
                for v in row {
                    size = size.max(v.abs());
                }
            }
            for (j, (p, q)) in lo.iter().zip(&hi).enumerate() {
                let fd = (*q - *p) * (1.0 / (2.0 * h));
                let closed = Vec3::new(rate[0][j], rate[1][j], rate[2][j]);
                assert!(
                    (closed - fd).length() <= 1e-5 * size,
                    "at {f} of the loop, column {j}: closed form {closed:?}, differences {fd:?}"
                );
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
