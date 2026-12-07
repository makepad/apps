
    use crate::curve::curve::Curve;
    use crate::kernel::Kernel;
    use crate::math::{Point3, Vec3};
    use crate::primitive::api_curves;

    fn segment(a: [f64; 3], b: [f64; 3]) -> Curve {
        let [ax, ay, az] = a;
        let [bx, by, bz] = b;
        Curve::from(
            api_curves::create_line_segment(Point3::new(ax, ay, az), Point3::new(bx, by, bz))
                .expect("segment"),
        )
    }

    /// The on-axis tolerance of a surface of revolution is a finite, non-negative
    /// distance: NaN, infinity and a negative one are refused, not read as the default
    /// or as putting every point on the axis (#17204).
    #[test]
    fn issue_17204_on_axis_tolerance_must_be_finite() {
        use crate::surface::surf_of_revolution::p1::SurfOfRevolution;

        for tol in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0] {
            let k = Kernel::default();
            let line = segment([5.0, 0.0, 0.0], [5.0, 0.0, 5.0]);
            let r = SurfOfRevolution::create_canonical_off_axis(
                &k,
                line,
                Point3::new(0.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
                false,
                tol,
            );
            assert!(r.is_err(), "tolerance {tol} accepted");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
