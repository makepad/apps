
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

    #[test]
    fn stepped_line_and_arc_sections_have_paired_riser_material() {
        let p = |x: f64, y: f64| Point2::new(x, y);
        let corners = [
            p(0.0, 0.0),
            p(20.0, 0.0),
            p(20.0, 3.0),
            p(12.0, 3.0),
            p(12.0, 4.5),
            p(0.0, 4.5),
        ];
        let planar = CapLoop {
            segments: corners
                .iter()
                .zip(corners.iter().cycle().skip(1))
                .map(|(a, b)| Seg2::Line { a: *a, b: *b })
                .collect(),
            area: Interval::enclosing(78.0, 1e-8).unwrap(),
        };
        let radial = CapLoop {
            segments: vec![
                Seg2::Arc {
                    center: Vec2::ZERO,
                    radius: 11.0,
                    start: 0.0,
                    sweep: PI / 2.0,
                },
                Seg2::Line {
                    a: p(0.0, 11.0),
                    b: p(0.0, 12.5),
                },
                Seg2::Arc {
                    center: Vec2::ZERO,
                    radius: 12.5,
                    start: PI / 2.0,
                    sweep: PI / 2.0,
                },
                Seg2::Line {
                    a: p(-12.5, 0.0),
                    b: p(11.0, 0.0),
                },
            ],
            area: Interval::enclosing(277.25 * PI / 4.0, 1e-8).unwrap(),
        };
        for outer in [planar, radial] {
            // Each outline has a re-entrant step: it is outside the shared certificate.
            assert!(
                separated_material(std::slice::from_ref(&outer), 1e-6, &mut 16_000_000).is_none()
            );
            assert!(
                paired_riser_material(std::slice::from_ref(&outer), 1e-6, &mut 16_000_000)
                    .is_some()
            );
            for (center, radius, accepted) in [
                (p(5.0, 1.5), 1.0, true),
                (p(5.0, 1.5), 30.0, false),
                (p(5.0, 1.5), 1.5, false),
            ] {
                let hole = CapLoop {
                    segments: vec![Seg2::Arc {
                        center,
                        radius,
                        start: 0.0,
                        sweep: -TAU,
                    }],
                    area: Interval::enclosing(-PI * radius * radius, 1e-8).unwrap(),
                };
                assert_eq!(
                    paired_riser_material(&[outer.clone(), hole], 1e-6, &mut 16_000_000).is_some(),
                    accepted
                );
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
