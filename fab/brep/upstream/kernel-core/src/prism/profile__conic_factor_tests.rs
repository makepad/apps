
    use super::conic_factor;
    use crate::math::det;

    /// A parabola (`w = 1`) takes 2/3 of its control triangle; a hyperbola (`w = cosh 1`) takes
    /// `cosh 1 (sinh 1 cosh 1 - 1) / sinh³ 1`; across `w = 1` the share is continuous; a weight
    /// that isn't positive has none.
    #[test]
    fn a_conics_share_of_its_control_triangle_is_its_closed_form() {
        let share = |w: f64| conic_factor(w).map(|(value, _)| value);
        assert!(share(1.).is_some_and(|v| (v - 2. / 3.).abs() < 1e-15));
        let (c, sh) = (det::cosh(1.), det::sinh(1.));
        assert!(share(c).is_some_and(|v| (v - c * (sh * c - 1.) / (sh * sh * sh)).abs() < 1e-12));
        for w in [1. - 1.1e-4, 1. - 0.9e-4, 1. + 0.9e-4, 1. + 1.1e-4] {
            assert!(
                share(w).is_some_and(|v| (v - (2. / 3. - 4. / 15. * (1. - w))).abs() < 1e-8),
                "{w}"
            );
        }
        for w in [0., -0.5, f64::NAN] {
            assert!(share(w).is_none(), "{w}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
