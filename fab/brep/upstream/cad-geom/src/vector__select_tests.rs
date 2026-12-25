
    use super::{Reach, arc_reach_along, direction_between, reach_along};

    const X: [f64; 3] = [1.0, 0.0, 0.0];
    const Z: [f64; 3] = [0.0, 0.0, 1.0];

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-12
    }

    #[test]
    fn direction_between_is_the_unit_from_one_point_to_the_other() {
        assert_eq!(
            direction_between([1.0, 2.0, 3.0], [1.0, 2.0, 7.0]),
            Some([0.0, 0.0, 1.0])
        );
        let d = direction_between([0.0, 0.0, 0.0], [-3.0, 4.0, 0.0]).unwrap_or_default();
        assert!((d[0] + 0.6).abs() < 1e-15 && (d[1] - 0.8).abs() < 1e-15 && d[2] == 0.0);
        assert_eq!(direction_between([5.0, 5.0, 5.0], [5.0, 5.0, 5.0]), None);
        assert_eq!(
            direction_between([0.0, 0.0, 0.0], [f64::NAN, 0.0, 1.0]),
            None
        );
    }

    #[test]
    fn reach_along_is_the_least_and_greatest_projection() {
        let pts = [[0.0, 0.0, 8.0], [100.0, 60.0, 8.0], [10.0, -5.0, 2.0]];
        let r = reach_along(&pts, Z).unwrap();
        assert_eq!((r.near, r.far, r.at_far), (2.0, 8.0, [0.0, 0.0, 8.0]));
        let r = reach_along(&pts, [0.0, 0.0, -1.0]).unwrap();
        assert_eq!((r.near, r.far), (-8.0, -2.0));
        assert_eq!(reach_along(&pts, X).unwrap().at_far, [100.0, 60.0, 8.0]);
        assert_eq!(reach_along(&[], X), None);
        assert_eq!(reach_along(&[[f64::INFINITY, 0.0, 0.0]], X), None);
    }

    /// A whole circle of radius 10 about +Z at the origin reaches 10 along X wherever its seam
    /// is, at (10, 0, 0); tilted 60° off its axis it reaches 10 sin 60°.
    #[test]
    fn a_whole_circle_reaches_its_radius_wherever_its_seam_lies() {
        let tau = 2.0 * core::f64::consts::PI;
        for seam in [[10.0, 0.0, 0.0], [0.0, -10.0, 0.0], [-6.0, 8.0, 0.0]] {
            let r = arc_reach_along([0.0; 3], Z, 10.0, tau, [seam, seam], seam, X, 1e-9).unwrap();
            assert!(near(r.far, 10.0) && near(r.near, -10.0), "{seam:?}: {r:?}");
            assert!(near(r.at_far[0], 10.0) && r.at_far[1].abs() < 1e-12);
        }
        let d = [3f64.sqrt() / 2.0, 0.0, 0.5];
        let r = arc_reach_along(
            [0.0, 0.0, 4.0],
            Z,
            10.0,
            tau,
            [[0.0, 10.0, 4.0]; 2],
            [0.0, -10.0, 4.0],
            d,
            1e-9,
        )
        .unwrap();
        assert!(near(r.far, 2.0 + 10.0 * 3f64.sqrt() / 2.0), "{r:?}");
        // Along the axis every point is level: centre's height.
        let r = arc_reach_along(
            [0.0, 0.0, 4.0],
            Z,
            10.0,
            tau,
            [[0.0, 10.0, 4.0]; 2],
            [0.0, -10.0, 4.0],
            Z,
            1e-9,
        )
        .unwrap();
        assert!(near(r.far, 4.0) && near(r.near, 4.0));
    }

    /// A quarter arc from (10, 0) to (0, 10) about +Z holds its extreme along (1, 1) at 45°, but
    /// not the one along -X, which is its end at x = 0; given its ends either way round, the same.
    #[test]
    fn an_arc_keeps_only_the_extremes_on_it() {
        let quarter = core::f64::consts::FRAC_PI_2;
        let ends = [[10.0, 0.0, 0.0], [0.0, 10.0, 0.0]];
        let half = 10.0 * 0.5f64.sqrt();
        let mid = [half, half, 0.0];
        let d = [0.5f64.sqrt(), 0.5f64.sqrt(), 0.0];
        for e in [ends, [ends[1], ends[0]]] {
            let r = arc_reach_along([0.0; 3], Z, 10.0, quarter, e, mid, d, 1e-9).unwrap();
            assert!(near(r.far, 10.0) && near(r.near, half), "{r:?}");
            let r = arc_reach_along([0.0; 3], Z, 10.0, quarter, e, mid, [-1.0, 0.0, 0.0], 1e-9)
                .unwrap();
            assert!(near(r.far, 0.0) && near(r.near, -10.0), "{r:?}");
        }
        // A half circle from (10, 0) to (-10, 0): its middle says which half. Through (0, 10) it
        // reaches 10 along +Y; through (0, -10) (the arc from (-10, 0) round to (10, 0)) only 0.
        let ends = [[10.0, 0.0, 0.0], [-10.0, 0.0, 0.0]];
        let pi = core::f64::consts::PI;
        let y = [0.0, 1.0, 0.0];
        let upper =
            arc_reach_along([0.0; 3], Z, 10.0, pi, ends, [0.0, 10.0, 0.0], y, 1e-9).unwrap();
        assert!(near(upper.far, 10.0) && near(upper.near, 0.0), "{upper:?}");
        let lower =
            arc_reach_along([0.0; 3], Z, 10.0, pi, ends, [0.0, -10.0, 0.0], y, 1e-9).unwrap();
        assert!(near(lower.far, 0.0) && near(lower.near, -10.0), "{lower:?}");
        // Ends that no turn of `span` joins: refused.
        assert_eq!(
            arc_reach_along(
                [0.0; 3],
                Z,
                10.0,
                quarter,
                [[10.0, 0.0, 0.0], [-10.0, 0.0, 0.0]],
                mid,
                X,
                1e-9
            ),
            None::<Reach>
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
