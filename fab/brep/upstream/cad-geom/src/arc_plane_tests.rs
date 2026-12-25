
    use super::*;

    const TOL: f64 = 1e-5;
    /// 1e-9 rad in degrees.
    const ANG: f64 = 5.729_577_951_308_232e-8;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3 { x, y, z }
    }

    #[test]
    fn samples_span_arc_needs_both_ends() {
        let (s, e) = (v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0));
        assert!(samples_span_arc(s, e, s, e, TOL));
        assert!(samples_span_arc(v(1.0, 5e-6, 0.0), e, s, e, TOL));
        assert!(!samples_span_arc(v(1.0, 2e-5, 0.0), e, s, e, TOL));
        assert!(!samples_span_arc(s, v(0.0, 1.0, 1e-3), s, e, TOL));
        // Reversed samples do not span it.
        assert!(!samples_span_arc(e, s, s, e, TOL));
    }

    #[test]
    fn arc_in_plane_with_its_sense() {
        let n = v(0.0, 0.0, 1.0);
        let c = v(3.0, 4.0, 2.0);
        assert_eq!(arc_sense_in_plane(c, n, 1.0, n, 2.0, TOL, ANG), Some(false));
        assert_eq!(arc_sense_in_plane(c, -n, 1.0, n, 2.0, TOL, ANG), Some(true));
        // A tilted plane.
        let t = v(0.0, 0.6, 0.8);
        let on = v(1.0, 0.0, 5.0);
        let off = t.dot(on);
        assert_eq!(
            arc_sense_in_plane(on, t, 2.0, t, off, TOL, ANG),
            Some(false)
        );
        assert_eq!(
            arc_sense_in_plane(on, -t, 2.0, t, off, TOL, ANG),
            Some(true)
        );
    }

    #[test]
    fn arc_off_the_plane_is_none() {
        let n = v(0.0, 0.0, 1.0);
        let c = v(0.0, 0.0, 0.0);
        // Centre off the plane.
        assert_eq!(arc_sense_in_plane(c, n, 1.0, n, 1e-3, TOL, ANG), None);
        // Normal tilted past the tolerance.
        assert_eq!(
            arc_sense_in_plane(c, v(0.0, 1e-6, 1.0), 1.0, n, 0.0, TOL, ANG),
            None
        );
        assert_eq!(
            arc_sense_in_plane(c, v(1.0, 0.0, 0.0), 1.0, n, 0.0, TOL, ANG),
            None
        );
        // Radius too small or not finite.
        assert_eq!(arc_sense_in_plane(c, n, 1e-6, n, 0.0, TOL, ANG), None);
        assert_eq!(arc_sense_in_plane(c, n, f64::NAN, n, 0.0, TOL, ANG), None);
        assert_eq!(
            arc_sense_in_plane(c, n, f64::INFINITY, n, 0.0, TOL, ANG),
            None
        );
        // No normal.
        assert_eq!(
            arc_sense_in_plane(c, v(0.0, 0.0, 0.0), 1.0, n, 0.0, TOL, ANG),
            None
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
