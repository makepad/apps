
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;

    /// A circle retraced is no circle, and a square run twice is no separated material.
    #[test]
    fn winding_retracing_and_uncertain_material_do_not_get_certificates() {
        let arc = Seg2::Arc {
            center: Vec2::ZERO,
            radius: 6.0,
            start: 0.0,
            sweep: TAU,
        };
        assert!(circle(&[arc, arc.reversed(), arc], 1e-6).is_none());
        assert!(circle(&[arc], 1e-6).is_some());
        let p = |x: f64, y: f64| Vec2::new(x, y);
        let corners = [p(0.0, 0.0), p(20.0, 0.0), p(20.0, 20.0), p(0.0, 20.0)];
        let square: Vec<Seg2> = corners
            .iter()
            .zip(corners.iter().cycle().skip(1))
            .map(|(a, b)| Seg2::Line { a: *a, b: *b })
            .collect();
        let once = CapLoop {
            segments: square.clone(),
            area: Interval::enclosing(400.0, 1e-8).unwrap(),
        };
        assert!(separated_material(std::slice::from_ref(&once), 1e-6, &mut 16_000_000).is_some());
        let doubled = CapLoop {
            segments: square.iter().chain(&square).copied().collect(),
            area: Interval::enclosing(800.0, 1e-8).unwrap(),
        };
        assert!(separated_material(&[doubled], 1e-6, &mut 16_000_000).is_none());
    }

    /// An extrusion's wall (here a free-form curve swept along z) is bounded by its direction
    /// against the prism's, whatever its generator: straight along z, and a degree off is not.
    #[test]
    fn an_extrusion_wall_is_bounded_by_its_direction() {
        let mut k = Kernel::default();
        let p = |x: f64, y: f64| Vec2::new(x, y);
        let region = Region2 {
            outer: Loop2 {
                segs: vec![
                    Seg2::Cubic {
                        p0: p(0.0, 0.0),
                        p1: p(4.0, -2.0),
                        p2: p(8.0, 2.0),
                        p3: p(12.0, 0.0),
                    },
                    Seg2::Line {
                        a: p(12.0, 0.0),
                        b: p(12.0, 6.0),
                    },
                    Seg2::Line {
                        a: p(12.0, 6.0),
                        b: p(0.0, 6.0),
                    },
                    Seg2::Line {
                        a: p(0.0, 6.0),
                        b: p(0.0, 0.0),
                    },
                ],
            },
            holes: Vec::new(),
        };
        let frame = Frame {
            origin: [0.0, 0.0, 0.0],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        };
        let b = crate::prism::extrude::extrude_region(&mut k, &frame, &region, 0.0, 120.0).unwrap();
        let extrusions: Vec<&Surface> = b
            .face_list()
            .iter()
            .filter_map(|&f| b.face(f).ok()?.surface.as_ref())
            .filter(|s| matches!(s.kind(), SurfaceKind::SurfOfExtrusion(_)))
            .collect();
        assert_eq!(extrusions.len(), 1);
        let mut work = usize::MAX;
        let along = wall_error(
            extrusions[0],
            Vec3::new(0.0, 0.0, 1.0),
            120.0,
            &mut work,
            true,
        )
        .unwrap();
        assert!(along < 1e-9, "{along}");
        let off = Vec3::new(
            0.0,
            det::sin(1.0_f64.to_radians()),
            det::cos(1.0_f64.to_radians()),
        );
        let skew = wall_error(extrusions[0], off, 120.0, &mut work, true).unwrap();
        // 4 x 120 x sin(1 degree), and the 1024 eps
        assert!(
            (skew - 480.0 * det::sin(1.0_f64.to_radians())).abs() < 1e-9,
            "{skew}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
