
    use super::*;

    /// A hemisphere's chamfer to its centre is the spherical sector between the flat face and
    /// the cone: `2 π R³ sin θ / 3`, `θ` the foot's angle below the flat face.
    #[test]
    fn a_hemisphere_s_chamfer_volume_is_its_sector() {
        let r = 5.0;
        for theta in [0.2_f64, 1.0, 1.4] {
            let (s, c) = det::sin_cos(theta);
            let foot = [r * c, -r * s];
            let want = 2.0 * PI * r * r * r * s / 3.0;
            let got = chamfer_volume(r, 0.0, r, foot);
            assert!(
                (got - want).abs() <= 1e-12 * want,
                "{theta}: {got} vs {want}"
            );
        }
    }

    /// The section's sides past the ball stay outside it: every vertex but the apex and the
    /// two on the flat face's plane and above it lies 1.2 radii from the ball's centre, at most
    /// 45° apart.
    #[test]
    fn the_section_stays_off_the_ball() {
        let (r, lift): (f64, f64) = (5.0, -3.0);
        let rim = (r * r - lift * lift).sqrt();
        let foot = ray_out(r, lift, 0.3).unwrap();
        let s = section_of(r, lift, rim, foot).unwrap();
        assert_eq!(s.first(), Some(&[0.0, 0.0]));
        let ring = &s[1..s.len() - 2];
        for w in ring.windows(2) {
            let (a, b) = (w[0], w[1]);
            let mid = [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])];
            let up = mid[1] - lift;
            let gap = (mid[0] * mid[0] + up * up).sqrt();
            assert!(gap > r * 1.1, "{a:?} {b:?}: {gap}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
