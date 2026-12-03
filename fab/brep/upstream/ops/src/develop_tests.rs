
    use super::*;

    #[test]
    fn a_tear_slit_on_record_values_is_the_kernels() {
        // A flange 30 along its anchor and 20 out, laid in the flat 5 up from the base's tangent
        // line; the zone's end at the anchor's length, from the base's tangent line to the
        // flange's, cut 2 deep into the base.
        let ends = Anchor {
            panel: 1,
            origin: Vec2::new(0.0, 0.0),
            dir: Vec2::new(1.0, 0.0),
        };
        let outline = Loop2::polygon(&[
            Vec2::new(0.0, 0.0),
            Vec2::new(30.0, 0.0),
            Vec2::new(30.0, 20.0),
            Vec2::new(0.0, 20.0),
        ]);
        let place = Rigid2 {
            cos: 1.0,
            sin: 0.0,
            shift: Vec2::new(0.0, 5.0),
        };
        let (from, to) = (Vec2::new(30.0, 0.0), Vec2::new(30.0, 5.0));
        assert_eq!(
            tear_slit(from, to, 2.0, &ends, 30.0, &outline, &place),
            Some([Vec2::new(30.0, -2.0), Vec2::new(30.0, 25.0)])
        );
        assert_eq!(
            tear_slit(from, from, 2.0, &ends, 30.0, &outline, &place),
            None
        );
    }

    /// A contour's surfaces come back as record segments: an L of two lines shifted 1 with the
    /// material on the right meets at (9, 1); lines that turn back are the kernel's refusal.
    #[test]
    fn a_contour_offset_comes_back_as_record_segments() {
        let at = |x: f64, y: f64| Vec2 { x, y };
        let ell = [
            Seg2::Line {
                a: Vec2::ZERO,
                b: at(10.0, 0.0),
            },
            Seg2::Line {
                a: at(10.0, 0.0),
                b: at(10.0, 10.0),
            },
        ];
        let out = offset_contour(&ell, 1.0, 2.0, false, 1e-6);
        assert_eq!(
            out,
            Ok(vec![
                Seg2::Line {
                    a: at(0.0, 1.0),
                    b: at(9.0, 1.0)
                },
                Seg2::Line {
                    a: at(9.0, 1.0),
                    b: at(9.0, 10.0)
                },
            ])
        );
        let back = [
            Seg2::Line {
                a: Vec2::ZERO,
                b: at(10.0, 0.0),
            },
            Seg2::Line {
                a: at(10.0, 0.0),
                b: Vec2::ZERO,
            },
        ];
        assert_eq!(
            offset_contour(&back, 1.0, 2.0, false, 1e-6),
            Err(ContourRefusal::TurnsBack)
        );
    }

    /// A closed profile comes back as record segments: the square from (0, 0) to (10, 10) run
    /// counter-clockwise, moved 1 to the left of the travel, is the square from (1, 1) to (9, 9),
    /// joined at (1, 1) where it closes too.
    #[test]
    fn a_closed_contour_offset_comes_back_as_record_segments() {
        let at = |x: f64, y: f64| Vec2 { x, y };
        let line = |a: Vec2, b: Vec2| Seg2::Line { a, b };
        let corners = [at(0.0, 0.0), at(10.0, 0.0), at(10.0, 10.0), at(0.0, 10.0)];
        let moved = [at(1.0, 1.0), at(9.0, 1.0), at(9.0, 9.0), at(1.0, 9.0)];
        let square: Vec<Seg2> = (0..4)
            .map(|i| line(corners[i], corners[(i + 1) % 4]))
            .collect();
        let inside: Vec<Seg2> = (0..4).map(|i| line(moved[i], moved[(i + 1) % 4])).collect();
        assert_eq!(
            offset_closed_contour(&square, 1.0, 0.0, false, 1e-6),
            Ok(inside)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
