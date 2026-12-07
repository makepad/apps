
    use super::*;
    use crate::geom::vector2d::Vec2;
    use crate::math::det;
    use crate::surface::plane::Plane;
    use crate::surface::sphere::{Sphere, SphereOptions};
    use crate::surface::torus::{Torus, TorusOptions};
    use std::f64::consts::{FRAC_PI_2, PI};

    fn k() -> Kernel {
        Kernel::default()
    }

    fn sphere(lon: [f64; 2], lat: [f64; 2]) -> Surface {
        let opts = SphereOptions {
            swap_uv: false,
            inside_out: false,
            circle_nurb: None,
        };
        let anal = Extent2d::from_bounds(lon[0], lat[0], lon[1], lat[1]);
        Surface::from(
            Sphere::new(
                &k(),
                Vec3::new(0.0, 0.0, 1.0),
                Vec3::X,
                Vec3::Y,
                anal,
                2.0,
                opts,
            )
            .unwrap(),
        )
    }

    fn sphere_as(lon: [f64; 2], lat: [f64; 2], swap_uv: bool, inside_out: bool) -> Surface {
        let opts = SphereOptions {
            swap_uv,
            inside_out,
            circle_nurb: None,
        };
        let anal = Extent2d::from_bounds(lon[0], lat[0], lon[1], lat[1]);
        Surface::from(
            Sphere::new(
                &k(),
                Vec3::new(0.0, 0.0, 1.0),
                Vec3::X,
                Vec3::Y,
                anal,
                2.0,
                opts,
            )
            .unwrap(),
        )
    }

    fn torus_as(a: [f64; 2], b: [f64; 2], swap_uv: bool, inside_out: bool) -> Surface {
        let anal = Extent2d::from_bounds(a[0], b[0], a[1], b[1]);
        let opts = TorusOptions {
            swap_uv,
            inside_out,
            ..TorusOptions::default()
        };
        Surface::from(Torus::new(&k(), Vec3::ZERO, Vec3::X, Vec3::Y, anal, 5.0, 1.0, opts).unwrap())
    }

    /// Swapped and inside-out spheres and tori continue as the plain ones do: the same STEP
    /// growth, the kind kept (REVIEW2's missing tests).
    #[test]
    fn swapped_and_inside_out_spheres_and_tori_grow_alike() {
        for (swap, inside) in [(false, true), (true, false), (true, true)] {
            let s = sphere_as([0.0, 90.0], [0.0, 30.0], swap, inside);
            let (dom, side) = side_at(&s, true, 30.0);
            let g = s.continued(&k(), &dom, side, 2.0 * PI / 3.0).unwrap();
            assert!(
                close(steps(&g).max().y, 90.0),
                "{swap} {inside}: {:?}",
                steps(&g)
            );
            assert!(matches!(g.kind(), SurfaceKind::Sphere(_)));
            let (dom, side) = side_at(&s, false, 90.0);
            let g = s.continued(&k(), &dom, side, 1.0).unwrap();
            let want = 90.0 + (1.0 / (2.0 * det::cos(15f64.to_radians()))).to_degrees();
            assert!(
                close(steps(&g).max().x, want),
                "{swap} {inside}: {:?}",
                steps(&g)
            );
            let t = torus_as([0.0, 90.0], [0.0, 90.0], swap, inside);
            let (dom, side) = side_at(&t, true, 90.0);
            let g = t.continued(&k(), &dom, side, FRAC_PI_2).unwrap();
            assert!(
                close(steps(&g).max().y, 180.0),
                "{swap} {inside}: {:?}",
                steps(&g)
            );
            assert!(matches!(g.kind(), SurfaceKind::Torus(_)));
        }
    }

    fn torus(a: [f64; 2], b: [f64; 2]) -> Surface {
        let anal = Extent2d::from_bounds(a[0], b[0], a[1], b[1]);
        Surface::from(
            Torus::new(
                &k(),
                Vec3::ZERO,
                Vec3::X,
                Vec3::Y,
                anal,
                5.0,
                1.0,
                TorusOptions::default(),
            )
            .unwrap(),
        )
    }

    fn steps(s: &Surface) -> Extent2d {
        s.step_uv_domain_with_nurb(&k()).unwrap()
    }

    /// The side whose STEP coordinate (`in_v`: the generator's) is `value` along it.
    fn side_at(s: &Surface, in_v: bool, value: f64) -> (Extent2d, BoxSide) {
        let k = k();
        let dom = s.natural_uv_domain_with_nurb(&k).unwrap();
        let step = |uv| match s.kind() {
            SurfaceKind::Sphere(sp) => sp.convert_uv_from_nurbs_to_step(&k, uv).unwrap(),
            SurfaceKind::Torus(t) => t.convert_uv_from_nurbs_to_step(&k, uv).unwrap(),
            _ => uv,
        };
        let side = BoxSide::ALL
            .into_iter()
            .find(|sd| {
                [0.0, 1.0].iter().all(|&t| {
                    let p = step(sd.point(&dom, t));
                    ((if in_v { p.y } else { p.x }) - value).abs() < 1e-9
                })
            })
            .unwrap();
        (dom, side)
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-11
    }

    #[test]
    fn a_plane_grows_by_the_distance_over_its_scale() {
        let p = Surface::from(Plane::new(
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec2::new(2.0, 0.5),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 4.0),
        ));
        let dom = p.natural_uv_domain_with_nurb(&k()).unwrap();
        let g = p.continued(&k(), &dom, BoxSide::UMax, 3.0).unwrap();
        let d = g.step_uv_domain();
        assert!(close(d.max().x, 2.5) && close(d.min().x, 0.0) && close(d.max().y, 4.0));
        let g = p.continued(&k(), &dom, BoxSide::VMin, 1.0).unwrap();
        assert!(close(g.step_uv_domain().min().y, -2.0));
        assert!(matches!(g.kind(), SurfaceKind::Plane(_)));
    }

    #[test]
    fn a_plane_grows_its_face_box_at_the_side_not_its_domain() {
        // a face box inside a larger plane: the box grows, at its own side
        let p = Surface::from(Plane::new(
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-5.0, -5.0, 8.0, 9.0),
        ));
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 4.0);
        let g = p.continued(&k(), &dom, BoxSide::UMax, 2.0).unwrap();
        let d = g.step_uv_domain();
        assert_eq!(
            (d.min().x, d.min().y, d.max().x, d.max().y),
            (0.0, 0.0, 3.0, 4.0)
        );
        let g = p.continued(&k(), &dom, BoxSide::VMin, 1.5).unwrap();
        let d = g.step_uv_domain();
        assert_eq!(
            (d.min().x, d.min().y, d.max().x, d.max().y),
            (0.0, -1.5, 1.0, 4.0)
        );
    }

    #[test]
    fn a_sphere_grows_round_and_toward_its_pole() {
        let s = sphere([0.0, 90.0], [0.0, 30.0]);
        // round, at the side's middle latitude 15: rho = 2 cos 15
        let (dom, side) = side_at(&s, false, 90.0);
        let g = s.continued(&k(), &dom, side, 1.0).unwrap();
        let want = 90.0 + (1.0 / (2.0 * det::cos(15f64.to_radians()))).to_degrees();
        assert!(close(steps(&g).max().x, want), "{:?}", steps(&g));
        assert!(matches!(g.kind(), SurfaceKind::Sphere(_)));
        // toward the pole by an arc of pi/3 (60 degrees of radius 2): to the pole exactly
        let (dom, side) = side_at(&s, true, 30.0);
        let g = s.continued(&k(), &dom, side, 2.0 * PI / 3.0).unwrap();
        assert_eq!(steps(&g).max().y, 90.0);
        // past it: refused naming the arc to the pole, which works (REVIEW2 finding 6)
        let err = s
            .continued(&k(), &dom, side, 2.0 * PI / 3.0 + 1e-6)
            .unwrap_err();
        let SolidError::ExtendRefused {
            refusal: ExtendRefusal::PastPole,
            distance: Some(named),
            ..
        } = err
        else {
            panic!("{err:?}");
        };
        assert!(close(named, 2.0 * PI / 3.0), "{named}");
        assert_eq!(
            steps(&s.continued(&k(), &dom, side, named).unwrap())
                .max()
                .y,
            90.0
        );
    }

    #[test]
    fn a_torus_grows_round_its_axis_and_its_tube() {
        let t = torus([0.0, 90.0], [0.0, 90.0]);
        // round the tube: r = 1, a quarter more is pi/2
        let (dom, side) = side_at(&t, true, 90.0);
        let g = t.continued(&k(), &dom, side, FRAC_PI_2).unwrap();
        assert!(close(steps(&g).max().y, 180.0), "{:?}", steps(&g));
        // round the axis at the side's middle (tube angle 45): rho = 5 + cos 45
        let (dom, side) = side_at(&t, false, 90.0);
        let g = t.continued(&k(), &dom, side, 1.0).unwrap();
        let want = 90.0 + (1.0 / (5.0 + det::cos(45f64.to_radians()))).to_degrees();
        assert!(close(steps(&g).max().x, want), "{:?}", steps(&g));
        assert!(matches!(g.kind(), SurfaceKind::Torus(_)));
        // over a turn: refused naming the arc to a full turn at rho, which works
        let err = t.continued(&k(), &dom, side, 100.0).unwrap_err();
        let SolidError::ExtendRefused {
            refusal: ExtendRefusal::OverATurn,
            distance: Some(named),
            ..
        } = err
        else {
            panic!("{err:?}");
        };
        let rho = 5.0 + det::cos(45f64.to_radians());
        assert!(close(named, 1.5 * PI * rho), "{named}");
        let g = t.continued(&k(), &dom, side, named).unwrap();
        assert!(close(steps(&g).max().x - steps(&g).min().x, 360.0));
    }

    #[test]
    fn no_analytic_continuation_for_a_spline_and_a_moved_form_is_refused() {
        let s = sphere([0.0, 90.0], [0.0, 30.0]);
        let (dom, side) = side_at(&s, false, 90.0);
        let form = crate::blend::fillet_section::station::as_b_spline(&k(), &s)
            .unwrap()
            .unwrap()
            .into_owned();
        assert!(Surface::from(form)
            .continued(&k(), &dom, side, 1.0)
            .is_err());
        let SurfaceKind::Sphere(sp) = s.kind() else {
            unreachable!()
        };
        let mut moved = sp.as_ref().clone();
        let shift = crate::geom::axis2_placement::Axis2Placement::new(
            Vec3::new(0.0, 0.0, 1e-6),
            Vec3::X,
            Vec3::Y,
        );
        moved.base.base.transform(&shift, None).unwrap();
        assert!(Surface::from(moved)
            .continued(&k(), &dom, side, 1.0)
            .is_err());
        assert!(s.continued(&k(), &dom, side, -1.0).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
