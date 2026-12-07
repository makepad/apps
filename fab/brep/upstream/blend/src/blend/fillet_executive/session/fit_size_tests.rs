
    #![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
    use super::knife_chamfer_distance_through;

    /// The contacts of the ball of radius `d` touching the plane `y = 0` from below and the
    /// circle of radius `r` about `(0, -r)` from outside: its centre `(-b, -d)` with
    /// `b² + (r - d)² = (r + d)²`, the plane contact above it, the circle contact on the
    /// line between the two centres. Built from the ball, not from the chord's closed form.
    fn contacts(r: f64, d: f64) -> ([f64; 2], [f64; 2]) {
        let b = ((r + d) * (r + d) - (r - d) * (r - d)).sqrt();
        let centre = [-b, -d];
        let to = [centre[0], centre[1] + r];
        let n = (to[0] * to[0] + to[1] * to[1]).sqrt();
        ([-b, 0.0], [r * to[0] / n, -r + r * to[1] / n])
    }

    /// Every chord passes through `A = (0, -2r)`, the circle's point opposite the tip, and
    /// the distance through any point of it, `r (x / (2r + y))²`, is the chord's own.
    #[test]
    fn the_chord_pivots_about_the_point_opposite_the_tip() {
        for r in [0.5, 21.0, 1000.0] {
            for d in [1e-3 * r, 0.3 * r, r, 4.0 * r, 9.0 * r] {
                let (flat, wall) = contacts(r, d);
                let a = [0.0, -2.0 * r];
                let u = [flat[0] - a[0], flat[1] - a[1]];
                let v = [wall[0] - a[0], wall[1] - a[1]];
                let cross = u[0] * v[1] - u[1] * v[0];
                let scale = (u[0] * u[0] + u[1] * u[1]).sqrt() * (v[0] * v[0] + v[1] * v[1]).sqrt();
                assert!(cross.abs() <= 1e-12 * scale, "r {r} d {d}: {cross}");
                // the closed form of the contacts, s = sqrt(r d)
                let s = (r * d).sqrt();
                assert!((flat[0] + 2.0 * s).abs() <= 1e-12 * s);
                let q = r * r + s * s;
                assert!((wall[0] + 2.0 * r * r * s / q).abs() <= 1e-12 * r);
                assert!((wall[1] + 2.0 * r * s * s / q).abs() <= 1e-12 * r);
                for t in [0.0, 0.25, 0.5, 1.0] {
                    let p = [
                        flat[0] + t * (wall[0] - flat[0]),
                        flat[1] + t * (wall[1] - flat[1]),
                    ];
                    let got = knife_chamfer_distance_through(r, p[0], p[1]);
                    assert!((got - d).abs() <= 1e-12 * d, "r {r} d {d} t {t}: {got}");
                }
            }
        }
    }

    /// The issue's part (#15250): R 21, tip 62 1/6 from the far side. Its far bottom corner
    /// is reached at TIP² / R, its far top corner at TIP² / 4R, the arc's foot at R.
    #[test]
    fn the_issue_parts_corners_are_reached_in_closed_form() {
        const R: f64 = 21.0;
        const TIP: f64 = 62.0 + 1.0 / 6.0;
        let at = |x: f64, y: f64| knife_chamfer_distance_through(R, x, y);
        assert!((at(-TIP, -R) - TIP * TIP / R).abs() <= 1e-12 * TIP * TIP / R);
        assert!((at(-TIP, 0.0) - TIP * TIP / (4.0 * R)).abs() <= 1e-12 * TIP * TIP);
        assert!((at(-R, -R) - R).abs() <= 1e-12 * R);
        assert!((at(-TIP, -R) - 184.033_068_783_068_8).abs() < 1e-9);
    }

    /// A face index past the solver's two is the caller's input, refused before it is read:
    /// `1 - lk` would underflow (a debug panic, a release wrap to a missing surface's
    /// `SM_ERR_NULL_POINTER`). Review of #20927.
    #[test]
    fn a_face_index_past_the_solvers_two_is_invalid_input() {
        use crate::blend::fillet_executive::session::SolverObject;
        use crate::blend::fillet_solver::p1::FilletSolver;
        use crate::blend::fillet_standard_solver::p1::ConstantDistanceFs;
        let k = crate::Kernel::default();
        let target = crate::Brep::new();
        let mut solver = SolverObject::ConstantDistance(Box::new(ConstantDistanceFs {
            solver: FilletSolver::new(1e-6, 0.5, 0.03),
            distance: 1.0,
        }));
        for lk in [2, 7, usize::MAX] {
            let e = super::ball_through(
                &k,
                &target,
                &mut solver,
                lk,
                crate::math::Point3::new(0.0, 0.0, 0.0),
                1.0,
                None,
            )
            .unwrap_err();
            assert_eq!(
                e.blend_failure(),
                Some(&crate::error::blend::BlendFailure::SolverFaceIndexInvalid { index: lk }),
                "{e:?}"
            );
            assert_eq!(
                e.kind(),
                crate::error::ErrorKind::InvalidInput,
                "lk {lk}: {e:?}"
            );
            assert_eq!(
                e.upstream_status(),
                Some(crate::error::SM_ERR_INVALID_INPUT),
                "lk {lk}: {e:?}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
