
    use super::axes;
    use crate::blend::fillet_cliff_overflow::PlaneFrame;
    use crate::curve::curve::Curve;
    use crate::kernel::Kernel;
    use crate::mass::integrator::properties::brep_volume_default;
    use crate::math::det;
    use crate::math::Point3;
    use crate::math::Vec3;
    use crate::primitive::api_curves::{create_arc, create_line_segment};
    use crate::surface::surface::p2::SurfaceKind;
    use crate::sweep::api_surfaces::{create_skin_primitive, SkinPrimitive};
    use crate::topology::brep::validation::{check_brep, CheckLevel};

    fn line(a: [f64; 3], b: [f64; 3]) -> Curve {
        Curve::from(
            create_line_segment(Point3::new(a[0], a[1], a[2]), Point3::new(b[0], b[1], b[2]))
                .expect("line"),
        )
    }

    /// The square of half side `h` about the Z axis at height `z`, counter-clockwise.
    fn square(h: f64, z: f64) -> Vec<Curve> {
        square_by(h, z, false, |p| p)
    }

    /// The square of half side `h` at height `z`, clockwise when `cw`, each corner moved by `to`.
    fn square_by(h: f64, z: f64, cw: bool, to: impl Fn([f64; 3]) -> [f64; 3]) -> Vec<Curve> {
        let mut c = vec![[-h, -h, z], [h, -h, z], [h, h, z], [-h, h, z]];
        if cw {
            c.reverse();
        }
        let c: Vec<[f64; 3]> = c.into_iter().map(to).collect();
        c.iter()
            .zip(c.iter().cycle().skip(1))
            .map(|(&a, &b)| line(a, b))
            .collect()
    }

    /// A D of size `s` at height `z`: the left half of the square of half side `s` and the half
    /// circle of radius `s` on its right, counter-clockwise.
    fn d_shape(s: f64, z: f64) -> Vec<Curve> {
        vec![
            line([-s, -s, z], [0.0, -s, z]),
            Curve::from(create_arc(Point3::new(0.0, 0.0, z), s, -90.0, 90.0).expect("arc")),
            line([0.0, s, z], [-s, s, z]),
            line([-s, s, z], [-s, -s, z]),
        ]
    }

    /// The capped skin through `sections`, its side faces' count of
    /// planes and B-splines, its volume, after the B-rep check passes.
    fn skin(sections: &[Vec<Curve>], degree: usize) -> (usize, usize, f64) {
        let mut k = Kernel::default();
        let counts: Vec<usize> = sections.iter().map(Vec::len).collect();
        let refs: Vec<Option<&Curve>> = sections.iter().flatten().map(Some).collect();
        let SkinPrimitive {
            mut brep,
            side_faces,
            ..
        } = create_skin_primitive(&mut k, &counts, &refs, degree, true).expect("skin");
        let (mut planes, mut splines) = (0, 0);
        for f in side_faces {
            match brep
                .face(f)
                .expect("face")
                .surface
                .as_ref()
                .expect("surface")
                .kind()
            {
                SurfaceKind::Plane(_) => planes += 1,
                SurfaceKind::BSpline(_) => splines += 1,
                other => panic!("a skin wall on {other:?}"),
            }
        }
        let check = check_brep(&mut k, &mut brep, CheckLevel::Level2).expect("check");
        let failures: Vec<_> = check.failures().collect();
        assert!(
            failures.is_empty(),
            "the skin fails the check: {failures:?}"
        );
        let volume = brep_volume_default(&k, &mut brep, 1e-9).expect("volume");
        (planes, splines, volume)
    }

    /// A frustum's volume: height `h` between similar ends of areas `a` and `b`.
    fn frustum(h: f64, a: f64, b: f64) -> f64 {
        h / 3.0 * (a + b + (a * b).sqrt())
    }

    fn near(v: f64, want: f64) -> bool {
        ((v - want) / want).abs() < 1e-6
    }

    /// A ruled skin between two open zigzags of `n` lines (pitch 0.5, height 1, 30 apart, as
    /// the loft in #32999): every wall is flat, so every wall is a plane, and the pass making
    /// them planes takes one snapshot of the B-rep for all of them. One for each wall made a
    /// loft of 800 lines copy the whole B-rep 800 times (1.3 s of its 1.5 s).
    #[test]
    fn a_skin_of_many_flat_walls_makes_them_planes_on_one_snapshot() {
        let n = 40;
        let zigzag = |z: f64| -> Vec<Curve> {
            (0..n)
                .map(|i| {
                    let x = |j: usize| 0.5 * j as f64;
                    let y = |j: usize| (j % 2) as f64;
                    line([x(i), y(i), z], [x(i + 1), y(i + 1), z])
                })
                .collect()
        };
        let sections = [zigzag(0.0), zigzag(30.0)];
        let mut k = Kernel::default();
        let counts: Vec<usize> = sections.iter().map(Vec::len).collect();
        let refs: Vec<Option<&Curve>> = sections.iter().flatten().map(Some).collect();
        let before = k.work_counters.flat_wall_snapshots();
        let SkinPrimitive {
            mut brep,
            side_faces,
            ..
        } = create_skin_primitive(&mut k, &counts, &refs, 1, false).expect("skin");
        assert_eq!(
            k.work_counters.flat_wall_snapshots() - before,
            1,
            "snapshots"
        );
        assert_eq!(side_faces.len(), n, "walls");
        for f in side_faces {
            let surface = brep
                .face(f)
                .expect("face")
                .surface
                .as_ref()
                .expect("surface");
            assert!(
                matches!(surface.kind(), SurfaceKind::Plane(_)),
                "wall {f:?}"
            );
        }
        let check = check_brep(&mut k, &mut brep, CheckLevel::Level2).expect("check");
        let failures: Vec<_> = check.failures().collect();
        assert!(
            failures.is_empty(),
            "the skin fails the check: {failures:?}"
        );
    }

    /// Three squares whose corners line up (half sides 55, 77.5, 100 at z 0, 60, 120): the
    /// quadratic skin's four walls are flat, so they are planes; the solid is the frustum.
    #[test]
    fn a_skin_through_three_squares_in_line_has_planar_walls() {
        let sections = [square(55.0, 0.0), square(77.5, 60.0), square(100.0, 120.0)];
        let want = frustum(120.0, 4.0 * 55.0 * 55.0, 4.0 * 100.0 * 100.0);
        let (planes, splines, volume) = skin(&sections, 2);
        assert_eq!((planes, splines), (4, 0), "planes");
        assert!(near(volume, want), "{volume} vs {want}");
    }

    /// Three squares out of line (55, 80, 100): the walls bend, so they stay B-splines.
    #[test]
    fn a_skin_through_three_squares_out_of_line_keeps_curved_walls() {
        let sections = [square(55.0, 0.0), square(80.0, 60.0), square(100.0, 120.0)];
        let (planes, splines, _) = skin(&sections, 2);
        assert_eq!((planes, splines), (0, 4));
    }

    /// Two D shapes, the top 0.6 of the bottom: the walls on the lines are flat and become
    /// planes, the wall on the arc stays a B-spline; the solid is the frustum.
    #[test]
    fn a_skin_of_lines_and_an_arc_has_planar_walls_on_the_lines() {
        let sections = [d_shape(50.0, 0.0), d_shape(30.0, 50.0)];
        let area = |s: f64| 2.0 * s * s + std::f64::consts::PI * s * s / 2.0;
        let want = frustum(50.0, area(50.0), area(30.0));
        let (planes, splines, volume) = skin(&sections, 1);
        assert_eq!((planes, splines), (3, 1));
        assert!(near(volume, want), "{volume} vs {want}");
    }

    /// The squares in line run clockwise: the walls' B-splines face the other way, and each is
    /// still a plane facing out (the check passes and the volume is positive).
    #[test]
    fn walls_are_planes_whichever_way_the_sections_run() {
        let want = frustum(120.0, 4.0 * 55.0 * 55.0, 4.0 * 100.0 * 100.0);
        for cw in [false, true] {
            let sections = [55.0, 77.5, 100.0]
                .iter()
                .zip([0.0, 60.0, 120.0])
                .map(|(&h, z)| square_by(h, z, cw, |p| p))
                .collect::<Vec<_>>();
            let (planes, splines, volume) = skin(&sections, 2);
            assert_eq!((planes, splines), (4, 0), "cw {cw}");
            assert!(near(volume, want), "cw {cw}: {volume} vs {want}");
        }
    }

    /// The plane's normal follows the B-spline's whichever way `plane_of`'s points: kept along
    /// it, y reversed against it, none across it. (The skins above all meet the first: their
    /// `IsPlanar` normal already agrees.)
    #[test]
    fn the_plane_faces_the_way_the_spline_does() {
        let frame = PlaneFrame {
            origin: Point3::new(1.0, 2.0, 3.0),
            x: Vec3::new(1.0, 0.0, 0.0),
            y: Vec3::new(0.0, 1.0, 0.0),
            z: Vec3::new(0.0, 0.0, 1.0),
        };
        for normal in [
            frame.z,
            -frame.z,
            Vec3::new(0.6, 0.0, 0.8),
            Vec3::new(0.0, -0.6, -0.8),
        ] {
            let (x, y) = axes(&frame, normal).expect("a clear side");
            assert!(x.cross(y).dot(normal) > 0.5, "{normal:?}");
        }
        assert!(axes(&frame, Vec3::new(1.0, 0.0, 0.0)).is_none());
        assert!(axes(&frame, Vec3::new(0.0, 0.9, 0.3)).is_none());
    }

    /// A duct twenty times the size (half sides 1100 / 1550 / 2000, 2.4 m long) turned about an
    /// oblique axis: rounding in the skin's net grows with its size and the tilt, and the walls
    /// are still found flat.
    #[test]
    fn a_large_tilted_skin_still_has_planar_walls() {
        let (axis, angle): ([f64; 3], f64) = ([1.0, 2.0, 3.0], 37f64.to_radians());
        let n = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
        let a = [axis[0] / n, axis[1] / n, axis[2] / n];
        let (s, c) = det::sin_cos(angle);
        // Rodrigues: p cos + (a × p) sin + a (a · p)(1 − cos)
        let turn = move |p: [f64; 3]| {
            let d = a[0] * p[0] + a[1] * p[1] + a[2] * p[2];
            let x = [
                a[1] * p[2] - a[2] * p[1],
                a[2] * p[0] - a[0] * p[2],
                a[0] * p[1] - a[1] * p[0],
            ];
            [0, 1, 2].map(|i| p[i] * c + x[i] * s + a[i] * d * (1.0 - c))
        };
        let sections = [1100.0, 1550.0, 2000.0]
            .iter()
            .zip([0.0, 1200.0, 2400.0])
            .map(|(&h, z)| square_by(h, z, false, turn))
            .collect::<Vec<_>>();
        let want = frustum(2400.0, 4.0 * 1100.0 * 1100.0, 4.0 * 2000.0 * 2000.0);
        let (planes, splines, volume) = skin(&sections, 2);
        assert_eq!((planes, splines), (4, 0));
        assert!(near(volume, want), "{volume} vs {want}");
    }

    /// The squares in line turned 4.5° about their axis, each corner drawn to 8 decimals as a
    /// sketch command gives it (a pleat's sections: the corners 1e-9 to 5e-9 off the planes the
    /// walls are meant to lie in, over `IsPlanar`'s scaled zero of about 2e-10): the walls are
    /// still flat within a hundredth of the tolerance, so they are planes. Corners moved 1e-6 off
    /// their planes, a tenth of the tolerance, leave the walls B-splines.
    #[test]
    fn walls_drawn_to_a_few_decimals_are_planes() {
        let (s, c) = det::sin_cos(4.5f64.to_radians());
        let drawn = move |off: f64| {
            move |p: [f64; 3]| {
                let round = |x: f64| (x * 1e8).round() / 1e8;
                // (`off` along the corner's own diagonal, out of both its walls' planes)
                let (x, y) = (p[0] + off * p[0].signum(), p[1] + off * p[1].signum());
                [round(x * c - y * s), round(x * s + y * c), p[2]]
            }
        };
        let skin_of = |off: f64| {
            let sections = [55.0, 77.5, 100.0]
                .iter()
                .zip([0.0, 60.0, 120.0])
                .enumerate()
                .map(|(i, (&h, z))| square_by(h, z, false, drawn(if i == 1 { off } else { 0.0 })))
                .collect::<Vec<_>>();
            skin(&sections, 2)
        };
        let want = frustum(120.0, 4.0 * 55.0 * 55.0, 4.0 * 100.0 * 100.0);
        let (planes, splines, volume) = skin_of(0.0);
        assert_eq!((planes, splines), (4, 0), "drawn to 8 decimals");
        assert!(near(volume, want), "{volume} vs {want}");
        let (planes, splines, _) = skin_of(1e-6);
        assert_eq!((planes, splines), (0, 4), "1e-6 off");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
