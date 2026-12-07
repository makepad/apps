
    use super::*;

    const O: Point3 = Vec3::new(30.0, 20.0, 0.0);
    const Z: Vec3 = Vec3::new(0.0, 0.0, 2.0);
    const LO: Point3 = Vec3::new(-10.0, 22.0, 0.0);
    const HI: Point3 = Vec3::new(60.0, 28.0, 4.0);

    #[test]
    fn a_pick_facing_the_travel_runs_its_wings_back() {
        // The pick at 45° on the +x, +y quarter, the travel +x: the line leaves the cylinder
        // there, so the trough is the +x half, its wings back along -x.
        let near = O + Vec3::new(10.0, 10.0, 0.0) * (1.0 / 2.0_f64.sqrt());
        let t = facing_trough(O, Z, 10.0, near, Vec3::new(3.0, 0.0, 0.0), LO, HI).unwrap();
        assert_eq!(t.x, Vec3::X);
        assert_eq!(t.y, Vec3::Y);
        assert_eq!(t.sweep, -PI);
        assert!(t.wing_top[0] < 0.0 && t.wing_bottom[0] < 0.0);
        assert_eq!(t.top, [0.0, 10.0]);
        assert_eq!(t.bottom, [0.0, -10.0]);
        // The farthest box corner from the axis point, (-10, 28, 4), plus the radius and 1.
        let far = (Vec3::new(-10.0, 28.0, 4.0) - O).length();
        assert!((t.reach - (far + 11.0)).abs() < 1e-12);
        assert_eq!(t.wing_top, [-t.reach, 10.0]);
    }

    #[test]
    fn coming_from_the_far_side_the_wings_run_on_ahead() {
        // The same pick, the travel -x: the line goes in there, so the wings run on ahead along
        // the travel, the frame's +x.
        let near = O + Vec3::new(10.0, 10.0, 0.0) * (1.0 / 2.0_f64.sqrt());
        let t = facing_trough(O, Z, 10.0, near, Vec3::new(-1.0, 0.0, 0.0), LO, HI).unwrap();
        assert_eq!(t.x, -Vec3::X);
        assert_eq!(t.sweep, PI);
        assert!(t.wing_top[0] > 0.0 && t.wing_bottom[0] > 0.0);
        // The frame is right handed about the axis: x × y is the axis.
        assert!((t.x.cross(t.y) - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-15);
    }

    #[test]
    fn no_one_half_gives_none() {
        let near = O + Vec3::new(0.0, 10.0, 0.0);
        // Along the axis.
        assert!(facing_trough(O, Z, 10.0, near, Z, LO, HI).is_none());
        // On the edge as seen along the travel.
        assert!(facing_trough(O, Z, 10.0, near, Vec3::X, LO, HI).is_none());
        // On the axis.
        assert!(facing_trough(O, Z, 10.0, O, Vec3::X, LO, HI).is_none());
        // No radius, no axis, a value that is not finite.
        let pick = O + Vec3::new(10.0, 0.0, 0.0);
        assert!(facing_trough(O, Z, 0.0, pick, Vec3::X, LO, HI).is_none());
        assert!(facing_trough(O, Vec3::ZERO, 10.0, pick, Vec3::X, LO, HI).is_none());
        assert!(facing_trough(O, Z, f64::NAN, pick, Vec3::X, LO, HI).is_none());
        assert!(facing_trough(
            O,
            Z,
            10.0,
            pick,
            Vec3::X,
            LO,
            Vec3::new(f64::INFINITY, 0.0, 0.0)
        )
        .is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
