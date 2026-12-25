
    use super::*;
    use crate::geom::vector3d::Vec3;

    fn at(surface: Implicit, p: [f64; 3]) -> Ivl {
        let p = Dv::constant(Vec3::new(p[0], p[1], p[2]));
        height(&Exact::Quadric(surface), p).unwrap().v
    }

    /// The heights over a cylinder r 4 about z, a cone r 4 at z = 0 opening by 3 in 4, and a
    /// sphere r 5 about (0, 0, 10): by hand, on both sides, and on the axis and at the centre,
    /// where the radius is the whole distance.
    #[test]
    fn a_height_is_the_signed_distance_from_the_surface() {
        let cone = |tan_angle: f64| Implicit::Cone {
            origin: Vec3::new(0.0, 0.0, 0.0),
            axis: Vec3::new(0.0, 0.0, 1.0),
            radius: 4.0,
            tan_angle,
        };
        let sphere = Implicit::Sphere {
            centre: Vec3::new(0.0, 0.0, 10.0),
            radius: 5.0,
        };
        for (surface, p, want) in [
            (cone(0.0), [3.0, 4.0, 7.0], 1.0),
            (cone(0.0), [0.0, 3.0, -2.0], -1.0),
            (cone(0.0), [0.0, 0.0, 5.0], -4.0),
            // the radius at z = 4 is 7, and 5 / 4 of the distance across is measured along z
            (cone(0.75), [12.0, 0.0, 4.0], 4.0),
            (sphere, [0.0, 0.0, 18.0], 3.0),
            (sphere, [0.0, 0.0, 10.0], -5.0),
        ] {
            let h = at(surface, p);
            assert!(h.lo <= want && want <= h.hi, "{p:?}: {h:?} {want}");
            assert!(h.hi - h.lo < 1e-12, "{p:?}: {h:?}");
        }
    }

    /// Where a point lies by its heights over two insets, the first the end's own.
    #[test]
    fn a_place_is_out_only_past_the_ends_own_inset() {
        let h = |lo: f64, hi: f64| Some(Ivl::new(lo, hi));
        let seen = |heights: [Option<Ivl>; 2]| place(&heights, 0, 1e-5);
        assert!(matches!(seen([h(-2.0, -1.0), h(-3.0, -0.5)]), Place::In));
        assert!(matches!(
            seen([h(1.0, 2.0), h(-3.0, -0.5)]),
            Place::Out { clear: true }
        ));
        assert!(matches!(
            seen([h(1e-7, 1e-6), h(-3.0, -0.5)]),
            Place::Out { clear: false }
        ));
        assert!(matches!(
            seen([h(-1.0, 1.0), h(-3.0, -0.5)]),
            Place::Unsure { own: true }
        ));
        // the other inset passed first, or nothing known of it
        assert!(matches!(
            seen([h(-2.0, -1.0), h(0.5, 1.0)]),
            Place::Unsure { own: false }
        ));
        assert!(matches!(seen([None, None]), Place::Unsure { own: false }));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
