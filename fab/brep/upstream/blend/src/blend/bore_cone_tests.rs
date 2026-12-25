
    use super::*;

    /// solidcraft#38239's ball of radius 25 with a bore of radius 15, its axis 8 or 9 from the centre:
    /// the bore's rims are `2 sqrt(625 - 23^2) = 2 sqrt 96` and `2 sqrt(625 - 24^2) = 14` apart where
    /// they are nearest, so the estimates are `sqrt 96 / 2` and 3.5. A bore that reaches the outline
    /// has none.
    #[test]
    fn the_rim_chamfer_s_estimate_is_a_quarter_of_the_wall_between_the_rims() {
        let at = |off: f64| rim_chamfer_estimate(25.0, 15.0, off);
        assert!((at(8.0).unwrap() - 0.5 * det::sqrt(96.0)).abs() < 1e-12);
        assert!((at(9.0).unwrap() - 3.5).abs() < 1e-12);
        assert_eq!(at(10.0), None);
        assert_eq!(at(12.0), None);
        assert_eq!(at(f64::NAN), None);
    }

    /// brep-bench `chamfer/bored-ball-rim-chamfered-through-its-bore`: a ball of radius 5 bored
    /// 2 through, its upper rim chamfered `2 sqrt 21` down the bore and 1 on the ball. The
    /// chamfer's region is what the bored ball between `z = -sqrt 21` and the foot's height `z₁`
    /// loses to the cone from the lower rim to the foot `(ρ₁, z₁)`:
    /// `ρ₁ = 49/25 + 3 sqrt 231 / 50`, `z₁ = 49 sqrt 21 / 50 - 3 sqrt 11 / 25`. The solid left is
    /// `345.34065321131214` (the case's closed form): the bored ball less this region.
    #[test]
    fn the_bored_ball_s_chamfer_through_its_bore_takes_the_case_s_volume() {
        let (r, bore) = (5.0_f64, 2.0_f64);
        let h = det::sqrt(21.0);
        let rho1 = 49.0 / 25.0 + 3.0 * det::sqrt(231.0) / 50.0;
        let z1 = 49.0 * h / 50.0 - 3.0 * det::sqrt(11.0) / 25.0;
        // the foot of a chord of 1 from the rim
        let rim = det::atan2(h, bore);
        let (s, c) = det::sin_cos(rim - 2.0 * det::asin(0.1));
        assert!((r * c - rho1).abs() < 1e-12 && (r * s - z1).abs() < 1e-12);
        // the bored ball: the ball less the bore's cylinder and the two caps inside it
        let cap = |a: f64| PI * a * a * (3.0 * r - a) / 3.0;
        let bored = 4.0 * PI * r * r * r / 3.0 - PI * bore * bore * 2.0 * h - 2.0 * cap(r - h);
        let taken = chamfer_volume(r, bore, h, -h, [rho1, z1]);
        let want = 345.340_653_211_312_14;
        assert!(
            (bored - taken - want).abs() < 1e-9 * want,
            "{} vs {want}",
            bored - taken
        );
    }

    /// The section's sides past the ball stay outside it.
    #[test]
    fn the_section_stays_off_the_ball() {
        let r = 5.0_f64;
        let h = det::sqrt(21.0);
        let s = section_of(r, 2.0, -h, [3.0, 4.0]).unwrap();
        for w in s[2..].windows(2) {
            let (a, b) = (w[0], w[1]);
            let mid = [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])];
            assert!(
                det::sqrt(mid[0] * mid[0] + mid[1] * mid[1]) > r * 1.1,
                "{a:?} {b:?}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
