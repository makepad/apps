
    use super::{whole_revolution, Revolved};

    /// The corners of the box 40 x 40 x 20 round a cylinder of radius 20 about Z.
    fn corners() -> Vec<[f64; 3]> {
        let mut out = Vec::new();
        for x in [-20.0, 20.0] {
            for y in [-20.0, 20.0] {
                for z in [0.0, 20.0] {
                    out.push([x, y, z]);
                }
            }
        }
        out
    }

    fn plane(point: [f64; 3], normal: [f64; 3]) -> Revolved {
        Revolved::Plane { point, normal }
    }

    /// A whole cylinder is whole about its axis; a half one (its cut a plane through the axis),
    /// an open tube, one with a spline face and planes alone are not.
    #[test]
    fn only_a_closed_body_turned_all_round_is_whole() {
        let ends = vec![
            (Some(plane([0.0, 0.0, 0.0], [0.0, 0.0, -1.0])), corners()),
            (Some(plane([0.0, 0.0, 20.0], [0.0, 0.0, 1.0])), corners()),
        ];
        let side = Revolved::Cylinder {
            origin: [0.0, 0.0, 0.0],
            axis: [0.0, 0.0, 1.0],
            radius: 20.0,
        };
        let mut whole = vec![(Some(side), corners())];
        whole.extend(ends.iter().cloned());
        let found = whole_revolution(&whole, true, 1e-6);
        assert!(
            found.is_some_and(|(on, axis)| on[0].abs() < 1e-12
                && on[1].abs() < 1e-12
                && (axis[2].abs() - 1.0).abs() < 1e-12),
            "{found:?}"
        );
        assert_eq!(whole_revolution(&whole, false, 1e-6), None, "an open tube");

        let mut half = whole.clone();
        half.push((Some(plane([0.0, 0.0, 0.0], [1.0, 0.0, 0.0])), corners()));
        assert_eq!(whole_revolution(&half, true, 1e-6), None, "a half cylinder");

        let mut spline = whole.clone();
        spline.push((None, corners()));
        assert_eq!(whole_revolution(&spline, true, 1e-6), None, "a spline face");
        assert_eq!(whole_revolution(&ends, true, 1e-6), None, "planes only");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
