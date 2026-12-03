
    use std::f64::consts::{FRAC_PI_6, PI};

    use super::{embed, metric, tangent};
    use crate::develop::plane::{X, Y};
    use crate::develop::Surface;
    use crate::eval::vec::VecExt;
    use crate::math::Vec2;

    /// A surface's first fundamental form is its closed form, and its own points bear it out: a
    /// parameter line along `u` runs √E per unit, the two ways are square (F = 0), and a line
    /// round the axis is a circle of radius √G, whose points half a turn apart lie 2√G apart. A
    /// plane's parameters are lengths: [1, 0, 1] at (3, −7). A cylinder of radius 40 runs 1 along
    /// its axis and 40 round it per radian: [1, 0, 1600] at (5, 1.2); (5, 0) and (12, 0) lie 7
    /// apart, and (5, 0) and (5, π) 2 · 40 = 80. On a cone at 30° (sine ½), a point 80 from the
    /// apex along a ruling lies 80 · ½ = 40 from the axis: [1, 0, 1600] at (80, 1.2); (80, 0) and
    /// (100, 0) lie 20 apart, and (80, 0) and (80, π) 80. One 10 from the apex lies 5 from the
    /// axis: [1, 0, 25] at (10, 1.2).
    #[test]
    fn a_surfaces_metric_is_its_closed_form() {
        let cylinder = Surface::Cylinder {
            radius: 40.0,
            material_inward: true,
        };
        let cone = Surface::Cone {
            half_angle: FRAC_PI_6,
            material_inward: false,
        };
        let cases = [
            (Surface::Plane, Vec2::new(3.0, -7.0), [1.0, 0.0, 1.0]),
            (cylinder.clone(), Vec2::new(5.0, 1.2), [1.0, 0.0, 1600.0]),
            (cone.clone(), Vec2::new(80.0, 1.2), [1.0, 0.0, 1600.0]),
            (cone.clone(), Vec2::new(10.0, 1.2), [1.0, 0.0, 25.0]),
        ];
        for (surface, q, want) in &cases {
            let got = metric(surface, *q);
            assert!(
                got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-9),
                "{surface:?} at {q:?}: {got:?} vs {want:?}"
            );
            let (Some(su), Some(sv)) = (tangent(surface, *q, X), tangent(surface, *q, Y)) else {
                panic!("{surface:?}")
            };
            assert!(
                su.dot(sv).abs() < 1e-12,
                "{surface:?} at {q:?}: {}",
                su.dot(sv)
            );
        }
        let apart = |s: &Surface, a: Vec2, b: Vec2| match (embed(s, a, 0.0), embed(s, b, 0.0)) {
            (Some((p, _)), Some((q, _))) => p.dist(q),
            _ => panic!("{s:?}"),
        };
        for (s, a, b, want) in [
            (&cylinder, Vec2::new(5.0, 0.0), Vec2::new(12.0, 0.0), 7.0),
            (&cylinder, Vec2::new(5.0, 0.0), Vec2::new(5.0, PI), 80.0),
            (&cone, Vec2::new(80.0, 0.0), Vec2::new(100.0, 0.0), 20.0),
            (&cone, Vec2::new(80.0, 0.0), Vec2::new(80.0, PI), 80.0),
        ] {
            let d = apart(s, a, b);
            assert!((d - want).abs() < 1e-9, "{s:?} from {a:?} to {b:?}: {d}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
