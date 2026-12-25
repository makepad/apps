
    use super::*;
    use crate::geom::extent2d::Extent2d;
    use crate::geom::vector2d::Vec2;
    use crate::geom::vector3d::{Point3, Vec3};
    use crate::surface::cone::Cone;
    use crate::surface::plane::Plane;

    /// A face is enclosed where the kernel evaluates its net (review on #18674): a
    /// cylinder takes its point from its STEP form, so it is not enclosed; a plane clamps
    /// its parameters to its domain, its net's knots, so a box inside them is enclosed and
    /// one past them is not.
    #[test]
    fn a_face_is_enclosed_only_where_the_kernel_evaluates_its_net() {
        let k = Kernel::default();
        let cylinder = Surface::from(Cone::new_cylinder_bounded(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            2.0,
            0.0,
            360.0,
            3.0,
            false,
            false,
            false,
        ));
        assert!(Face::of(&k, &cylinder).unwrap().is_none());
        let plane = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 1.0),
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ));
        let face = Face::of(&k, &plane).unwrap().unwrap();
        let inside = Ivl::new(0.25, 0.5);
        assert!(partials_over(&face, inside, inside, 1).is_some());
        assert!(partials_over(&face, Ivl::new(0.75, 1.0 + 1e-9), inside, 1).is_none());
        assert!(partials_over(&face, inside, Ivl::new(-1e-9, 0.25), 1).is_none());
    }

    /// A piece end's errors count only where its box lies inside the path there, `c(t) +
    /// Y` for the exact `c(t)`, `Y` the box the path's test ran on (review on #18674):
    /// the path `c(t) = 1 + 2 (t − 1/2)` per unknown with `Y` within 1e-9 is about 0.5 at
    /// `t = 1/4`.
    #[test]
    fn an_end_box_counts_only_inside_the_path() {
        let path = Path {
            tm: 0.5,
            coef: [(1.0, 2.0, 0.0); 3],
            region: [Ivl::new(-1e-9, 1e-9); 3],
            hull: [Ivl::new(0.0, 3.0); 3],
        };
        let around = |c: f64, r: f64| [Ivl::new(c - r, c + r); 3];
        assert!(path.holds(0.25, around(0.5, 1e-12)));
        assert!(!path.holds(0.25, around(0.5 + 2e-9, 1e-12)));
        assert!(!path.holds(0.25, around(0.5, 2e-9)));
    }

    /// A system whose unknowns differ in scale by 275 (#28037: a unit of the fillet's
    /// `alpha` against one of a plane's `u`) is solved where the plain maximum norm's `q`
    /// is 2, and its enclosure holds every solution. `J` has columns `(275, s, 0)`,
    /// `(0, 1, 0)`, `(0, 0, 1)` with `s` in `[−2, 2]` and `b = (275, 1, 1)`, so `x = (1, 1 −
    /// s, 1)`: `I − C J` has the entry `s` (plain `q` 2), scaled by the columns `s / 275`.
    #[test]
    fn a_system_on_unlike_scales_is_solved_and_enclosed() {
        let at = Ivl::from;
        let col = |x: Ivl, y: Ivl, z: Ivl| V3 { x, y, z };
        let cols = [
            col(at(275.0), Ivl::new(-2.0, 2.0), at(0.0)),
            col(at(0.0), at(1.0), at(0.0)),
            col(at(0.0), at(0.0), at(1.0)),
        ];
        let mid = cols.map(|c| [c.x.mid(), c.y.mid(), c.z.mid()]);
        let c = inverse_of_columns3(&mid).unwrap();
        let rows: [[Ivl; 3]; 3] = core::array::from_fn(|r| cols.map(|k| arr(k)[r]));
        assert!(contraction(&c, &rows).1 >= 1.0);
        let x = solve_over(cols, col(at(275.0), at(1.0), at(1.0))).unwrap();
        for s in [-2.0, -1.0, 0.0, 1.5, 2.0] {
            let exact = [1.0, 1.0 - s, 1.0];
            for (xi, e) in x.iter().zip(exact) {
                assert!(xi.lo <= e && e <= xi.hi, "{x:?} misses {exact:?}");
            }
        }
        // `alpha` and `v` stay tight; `u` spans the solutions, within twice their width
        assert!(
            x[0].hi - x[0].lo < 1e-9 && x[2].hi - x[2].lo < 1e-9,
            "{x:?}"
        );
        assert!(x[1].hi - x[1].lo < 8.0, "{x:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
