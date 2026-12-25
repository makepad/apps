
    use super::{walls_as_cylinders, wrap, RoundWall};
    use crate::curve::curve::Curve;
    use crate::kernel::Kernel;
    use crate::mass::integrator::properties::brep_volume_default;
    use crate::math::det;
    use crate::math::{Point3, Vec3};
    use crate::primitive::api_curves::{create_arc, create_line_segment};
    use crate::surface::surface::p2::SurfaceKind;
    use crate::sweep::api_surfaces::{create_skin_primitive_with_sources, SkinSources};
    use crate::topology::brep::validation::{check_brep, CheckLevel};

    #[test]
    fn wrap_brings_angles_into_a_half_turn_each_way() {
        for (a, want) in [
            (0.0, 0.0),
            (3.0, 3.0),
            (-3.0, -3.0),
            (4.0, 4.0 - std::f64::consts::TAU),
        ] {
            assert!((wrap(a) - want).abs() < 1e-12, "{a}");
        }
    }

    /// A D at height `z` turned `turn` degrees about Z: the arc of radius 8 about the axis from
    /// -60 to 240 degrees, then its chord back.
    fn d_section(z: f64, turn: f64) -> Vec<Curve> {
        let at = |a: f64| {
            let (sin, cos) = det::sin_cos((a + turn).to_radians());
            Point3::new(8.0 * cos, 8.0 * sin, z)
        };
        vec![
            Curve::from(
                create_arc(Point3::new(0.0, 0.0, z), 8.0, -60.0 + turn, 240.0 + turn).expect("arc"),
            ),
            Curve::from(create_line_segment(at(240.0), at(-60.0)).expect("chord")),
        ]
    }

    /// The D's skin up 20 turning 45 degrees, a station a degree, with its arc's wall handed to
    /// `walls_as_cylinders` on a cylinder of `radius` about Z: the faces made cylinders, the side
    /// walls on cylinders, its volume after the B-rep check passes.
    fn twisted_d(radius: f64) -> (usize, usize, f64) {
        let mut k = Kernel::default();
        let n: u32 = 46;
        let sections: Vec<Vec<Curve>> = (0..n)
            .map(|i| f64::from(i) / f64::from(n - 1))
            .map(|t| d_section(20.0 * t, 45.0 * t))
            .collect();
        let counts: Vec<usize> = sections.iter().map(Vec::len).collect();
        let refs: Vec<Option<&Curve>> = sections.iter().flatten().map(Some).collect();
        let (skin, sources) =
            create_skin_primitive_with_sources(&mut k, &counts, &refs, 3, true).expect("skin");
        let SkinSources::Traced(faces) = sources else {
            panic!("the skin's sources are traced")
        };
        let wall = RoundWall {
            origin: Point3::new(0.0, 0.0, 0.0),
            axis: Vec3::new(0.0, 0.0, 1.0),
            radius,
        };
        // the arc is each section's first curve
        let walls: Vec<_> = faces
            .iter()
            .filter(|(_, c)| c.iter().all(|i| i % 2 == 0))
            .map(|(f, _)| (*f, wall))
            .collect();
        assert_eq!(walls.len(), 1, "one wall on the arc");
        let mut brep = skin.brep;
        let made = walls_as_cylinders(&k, &mut brep, &walls).expect("replace");
        let on_cylinders = skin
            .side_faces
            .iter()
            .filter(|&&f| {
                matches!(
                    brep.face(f)
                        .expect("face")
                        .surface
                        .as_ref()
                        .expect("surface")
                        .kind(),
                    SurfaceKind::Cone(_)
                )
            })
            .count();
        let check = check_brep(&mut k, &mut brep, CheckLevel::Level2).expect("check");
        let failures: Vec<_> = check.failures().collect();
        assert!(
            failures.is_empty(),
            "the skin fails the check: {failures:?}"
        );
        (
            made.len(),
            on_cylinders,
            brep_volume_default(&k, &mut brep, 1e-9).expect("volume"),
        )
    }

    /// The twisted D's arc wall lies within 1e-7 of its cylinder: it is made that cylinder, the
    /// check passes and the volume is the section's area times the height (a turn keeps the
    /// area). On a cylinder half a millimetre wider it stays the B-spline.
    #[test]
    fn a_twisted_arc_about_the_axis_has_a_cylinder_wall() {
        let (a0, a1) = ((-60f64).to_radians(), 240f64.to_radians());
        let area = 32.0 * (a1 - a0) + 32.0 * det::sin(std::f64::consts::TAU - (a1 - a0));
        let (made, on_cylinders, volume) = twisted_d(8.0);
        assert_eq!((made, on_cylinders), (1, 1));
        assert!(
            ((volume - 20.0 * area) / (20.0 * area)).abs() < 1e-7,
            "{volume} vs {}",
            20.0 * area
        );
        let (made, on_cylinders, _) = twisted_d(8.5);
        assert_eq!(
            (made, on_cylinders),
            (0, 0),
            "a cylinder the wall is off stays unused"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
