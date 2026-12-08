
    use super::*;
    use solidcore_record::{Seg2, Vec3};
    use std::f64::consts::{FRAC_1_SQRT_2, PI};

    fn half(start: f64) -> Seg2 {
        Seg2::Arc {
            center: Vec2::new(-35.0, 0.0),
            radius: 6.0,
            start,
            sweep: PI,
        }
    }

    /// A plane tilted 45 degrees about X, so a circle on XY is seen as an ellipse.
    fn tilted() -> Plane {
        Plane {
            origin: Vec3::ZERO,
            x: Vec3::X,
            y: Vec3::new(0.0, FRAC_1_SQRT_2, FRAC_1_SQRT_2),
        }
    }

    #[test]
    fn two_identical_semicircles_are_not_a_full_circle() {
        let got = project_arcs(&Plane::XY, &tilted(), &[half(0.0), half(0.0)], 1e6).unwrap();
        assert!(got.is_none(), "{got:?}");
        let gap = project_arcs(&Plane::XY, &tilted(), &[half(0.0), half(PI + 0.1)], 1e6).unwrap();
        assert!(gap.is_none(), "{gap:?}");
    }

    #[test]
    fn two_halves_end_to_end_are_the_whole_circle() {
        let got = project_arcs(&Plane::XY, &tilted(), &[half(0.0), half(PI)], 1e6).unwrap();
        assert!(
            matches!(got.as_deref(), Some([Projection::Ellipse { .. }])),
            "{got:?}"
        );
    }

    #[test]
    fn a_circle_seen_edge_on_is_its_whole_diameter() {
        let got = project_arcs(&Plane::XY, &Plane::XZ, &[half(0.0), half(PI)], 1e6).unwrap();
        let Some([Projection::Line(a, b)]) = got.as_deref() else {
            panic!("{got:?}");
        };
        let (lo, hi) = (a.x.min(b.x), a.x.max(b.x));
        assert!(
            (lo + 41.0).abs() < 1e-9 && (hi + 29.0).abs() < 1e-9,
            "{a:?} {b:?}"
        );
        assert!(a.y.abs() < 1e-9 && b.y.abs() < 1e-9, "{a:?} {b:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
