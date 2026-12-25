
    use super::*;
    use crate::geom::vector3d::Vec3;
    use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData, KnotType};
    use crate::nurbs::b_spline_surface::BSplineSurface;

    /// tangency-labs/solidcraft#255: a trim whose image misses the bound at the middle of
    /// a piece that does not clear is refused there, not after [`MAX_PIECES`] pieces. On a
    /// plane spanning 600 x 3 over the unit square, the quadratic trim whose image has the
    /// control points `(-1, 1) (0, -1) (1, 1)` about the square's centre is the parabola
    /// `y = x^2` with `x = 2t - 1`: at its apex, `t = 0.5`, the middle of `[0, 1]`, its
    /// radius is `1 / 2` and its speed `|(2, 4x)| = 2`. Neither clears a tolerance above
    /// them, and the first piece, `[0, 1]`, is the only one enclosed.
    #[test]
    fn a_trim_whose_image_misses_the_bound_at_a_middle_is_refused_there() {
        let k = Kernel::default();
        let plane = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(600.0, 0.0, 0.0),
                Vec3::new(0.0, 3.0, 0.0),
                Vec3::new(600.0, 3.0, 0.0),
            )
            .unwrap(),
        );
        let at = |x: f64, y: f64| Vec3::new(0.5 + x / 600.0, 0.5 + y / 3.0, 0.0);
        let control = [at(-1.0, 1.0), at(0.0, -1.0), at(1.0, 1.0)];
        let trim = BSplineCurve::create_canonical(&CanonicalData {
            dim: 2,
            degree: 2,
            control_points: &control,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[3, 3],
            knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
        .unwrap();
        for bound in [ImageBound::Radius(1.0), ImageBound::Speed(3.0)] {
            let mut enclosed = 0;
            let clears = image_clears(&k, &trim, &plane, 0.0, 1.0, bound, &mut enclosed).unwrap();
            assert!(!clears, "{bound:?}");
            assert_eq!(enclosed, 1, "{bound:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
