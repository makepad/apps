
    use super::*;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::geom::solution_array::{ObjectKind, SolutionObject};
    use crate::surface::surface::Surface;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct H(u8);
    impl SolutionObject for H {
        fn kind(&self) -> ObjectKind {
            ObjectKind::Surface
        }
    }

    /// Rays from points round a tilted bounded cylinder (most of them aimed near its axis),
    /// over its whole box and over a part of it: wherever the closed form decides, it gives the general solve's nearest
    /// crossing ahead of the ray (none where that has none) to rounding, and it decides
    /// most rays.
    #[test]
    fn a_ray_through_a_cylinder_gets_the_general_solves_nearest_crossing() {
        let k = Kernel::default();
        let frame = Axis2Placement::new(
            Point3::new(1.0, -2.0, 0.5),
            Vec3::new(0.6, 0.8, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        let cone =
            Cone::create_canonical_bounded_cylinder(&k, &frame, 2.0, 30.0, 300.0, 5.0).unwrap();
        let surface = Surface::from(cone.clone());
        let natural = surface.natural_uv_domain_with_nurb(&k).unwrap();
        let (lo, hi) = (natural.min(), natural.max());
        let part = Extent2d::from_points(
            Point2::new(lo.x + 0.3 * (hi.x - lo.x), lo.y + 0.2 * (hi.y - lo.y)),
            Point2::new(lo.x + 0.8 * (hi.x - lo.x), lo.y + 0.7 * (hi.y - lo.y)),
        );
        let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = move || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            ((seed >> 11) as f64) / ((1_u64 << 53) as f64) * 2.0 - 1.0
        };
        let tol = 1.0e-6;
        let (mut decided, mut hits) = (0, 0);
        for i in 0..400 {
            let domain = if i % 2 == 0 { natural } else { part };
            let p = Point3::new(1.0 + 6.0 * next(), -2.0 + 6.0 * next(), 3.0 + 6.0 * next());
            // three rays in four aimed near the cylinder's axis, the fourth anywhere
            let d = if i % 4 == 3 {
                Vec3::new(next(), next(), next())
            } else {
                let along = Vec3::new(0.8, -0.6, 0.0) * (2.5 + 3.5 * next());
                let off = Vec3::new(next(), next(), next()) * 2.5;
                Point3::new(1.0, -2.0, 0.5) + along + off - p
            };
            if d.length() < 0.1 {
                continue;
            }
            let CylinderRay::Crossings(found) = cone.ray_crossings(&k, &domain, p, d, tol) else {
                continue;
            };
            decided += 1;
            let general = surface
                .global_line_intersect::<H>(&k, H(0), &domain, p, d, None, true, tol)
                .unwrap();
            let general: Vec<_> = general
                .as_slice()
                .iter()
                .filter(|s| s.start.parameters[0] >= 0.0)
                .collect();
            match (found.first(), general.first()) {
                (None, None) => {}
                (Some(&(t, uv)), Some(g)) => {
                    hits += 1;
                    let scale = d.length();
                    assert!(
                        (t - g.start.parameters[0]).abs() * scale < 1.0e-8,
                        "{i}: {t} {g:?}"
                    );
                    let back = surface.evaluate_point(&k, uv).unwrap();
                    let gen = surface
                        .evaluate_point(
                            &k,
                            Point2::new(g.start.parameters[1], g.start.parameters[2]),
                        )
                        .unwrap();
                    assert!(back.distance(gen) < 1.0e-8, "{i}: {uv:?} {g:?}");
                }
                (f, g) => panic!("{i}: closed form {f:?}, general solve {g:?}"),
            }
        }
        assert!(decided > 300, "{decided}");
        assert!(hits > 100, "{hits}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
