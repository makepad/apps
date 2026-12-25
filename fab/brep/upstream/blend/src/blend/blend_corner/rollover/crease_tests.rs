
    use super::*;
    use crate::math::det;

    const UNIT: Radii = Radii { r1: 1.0, r2: 1.0 };

    /// The planar model's cliff, the plane u = 0, in coordinates about A1 (up, side):
    /// A1 is at u = 1, w = -1, so the plane is the line side = 1, from the tangent point
    /// (0, 1) (w = -1) up to where the rail leaves the end face, rho = 2: up = sqrt 3.
    fn planar() -> Piece {
        Piece::Tangent {
            a: [0.0, 1.0],
            b: [3f64.sqrt(), 1.0],
        }
    }

    #[test]
    fn the_planar_crease_is_its_closed_form() {
        // sin t (2 - cos p) = 1 on the torus's (t, p): up = rho cos t, side = rho sin t
        // = 1 with rho = 2 - cos p, h = sin p
        let p = planar();
        for i in 0..=20 {
            let s = f64::from(i) / 20.0;
            let h = p.height(UNIT, Tay2::var(Ivl::from(s))).v.mid();
            let up = s * 3f64.sqrt();
            let rho = (up * up + 1.0).sqrt();
            let cos_p = 2.0 - rho;
            let sin_t = 1.0 / rho;
            assert!((sin_t * (2.0 - cos_p) - 1.0).abs() < 1e-15);
            assert!(
                (h - (1.0 - cos_p * cos_p).max(0.0).sqrt()).abs() < 1e-13,
                "{s}: {h}"
            );
        }
    }

    #[test]
    fn a_fit_is_certified_and_the_bound_holds() {
        let k = Kernel::default();
        let (f, bound) = fit_certified(&k, &planar(), UNIT, 1e-10).unwrap();
        assert!(bound <= 1e-10);
        // the bound is an enclosure: no sample may pass it
        for i in 0..f.spans() {
            let (a, b) = f.span(i);
            for j in 0..=10 {
                let s = a + (b - a) * f64::from(j) / 10.0;
                let x = Tay2::var(Ivl::from(s));
                let e = f.eval(i, x).minus(planar().height(UNIT, x)).v.mag();
                assert!(e <= bound, "{e} > {bound}");
            }
        }
    }

    #[test]
    fn an_arc_from_the_tangent_point_is_smooth_there() {
        // the ledge's bore: centre (0, 33) and radius 12 in (x, z); A1 = (sqrt 156, 32.5)
        // r1 = r2 = 0.5, axes up = +z, side = -x
        let a1 = (156f64.sqrt(), 32.5);
        let to_local = |x: f64, z: f64| [z - a1.1, a1.0 - x];
        let cb = (0.0, 33.0);
        let rb = 12.0;
        let d = (det::powi(a1.0 - cb.0, 2) + det::powi(a1.1 - cb.1, 2)).sqrt();
        assert!((d - 12.5).abs() < 1e-12);
        let ua = ((a1.0 - cb.0) / d, (a1.1 - cb.1) / d);
        let qa = (cb.0 + rb * ua.0, cb.1 + rb * ua.1);
        // to D = (12, 33): the arc's angles about the bore's centre
        let (ta, tb) = (det::atan2(ua.1, ua.0), 0.0_f64);
        let half = 0.5 * (tb - ta);
        let w1 = det::cos(half);
        let mid = 0.5 * (ta + tb);
        let p1 = (
            cb.0 + rb / w1 * det::cos(mid),
            cb.1 + rb / w1 * det::sin(mid),
        );
        let piece = Piece::Arc {
            a: to_local(qa.0, qa.1),
            p1: to_local(p1.0, p1.1),
            b: to_local(12.0, 33.0),
            w1,
            kappa: d / rb,
        };
        let radii = Radii { r1: 0.5, r2: 0.5 };
        let k = Kernel::default();
        let (_, bound) = fit_certified(&k, &piece, radii, 1e-10).unwrap();
        assert!(bound <= 1e-10);
        // h = 0 at the tangent point; at D on the seam, rho^2 = (12.49 - 12)^2 + 0.5^2
        let h0 = piece.height(radii, Tay2::var(Ivl::from(0.0))).v.mid();
        assert!(h0.abs() < 1e-15);
        let h1 = piece.height(radii, Tay2::var(Ivl::from(1.0))).v.mid();
        let rho = (det::powi(a1.0 - 12.0, 2) + 0.25_f64).sqrt();
        let want = ((rho - 0.5) * (0.5 + 1.0 - rho)).sqrt();
        assert!((h1 - want).abs() < 1e-14, "{h1} {want}");
    }

    #[test]
    fn nan_refuses() {
        let k = Kernel::default();
        let bad = Piece::Segment {
            a: [f64::NAN, 1.0],
            b: [1.0, 1.0],
        };
        assert!(fit_certified(&k, &bad, UNIT, 1e-9).is_err());
        assert!(fit_certified(&k, &planar(), UNIT, f64::NAN).is_err());
        let r = Radii {
            r1: f64::NAN,
            r2: 1.0,
        };
        assert!(fit_certified(&k, &planar(), r, 1e-9).is_err());
        for (w1, kappa) in [
            (f64::INFINITY, 1.0),
            (f64::NAN, 1.0),
            (0.0, 1.0),
            (-1.0, 1.0),
            (1.0, f64::INFINITY),
        ] {
            let bad_arc = Piece::Arc {
                a: [0.0, 1.0],
                p1: [0.5, 1.0],
                b: [1.0, 1.0],
                w1,
                kappa,
            };
            assert!(!bad_arc.is_finite(), "w1={w1} kappa={kappa}");
            assert!(
                matches!(
                    fit_certified(&k, &bad_arc, UNIT, 1e-9),
                    Err(SolidError::InvalidInput { .. })
                ),
                "w1={w1} kappa={kappa}"
            );
        }
    }

    #[test]
    fn a_piece_past_the_end_face_is_not_certified() {
        // rho > R past the end face's contact: the height is undefined there
        let k = Kernel::default();
        let past = Piece::Tangent {
            a: [0.0, 1.0],
            b: [3.0, 1.0],
        };
        assert!(fit_certified(&k, &past, UNIT, 1e-9).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
