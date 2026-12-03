
    use super::{spiral_pieces, Flatten, PanelRefusal};
    use crate::develop::plane::Planar;
    use crate::math::Vec2;
    use crate::prism::profile::{Loop2, Region2, Seg2};

    /// A line across both of a cone's parameters flattens to the spiral it is, followed by cubic
    /// pieces. On a cone of scale 1/2 and no shift, the line from (100, 0) to (200, 1) runs from
    /// radius 100 at 0 rad to radius 200 at 0.5 rad: Δr = 100, Δθ = 0.5. The spiral's fourth
    /// derivative is at most 0.5³ √(0.5² · 200² + 16 · 100²) = 0.125 √170000 = 51.539, so a piece
    /// over 1/n of the line is within 51.539 / (384 n⁴) of it: 1.036e-4 for n = 6, and 5.59e-5 for
    /// n = 7, the first within 1e-4. Each piece is checked at nine points against the spiral at
    /// the same place along the line. The single chord it was, from (100, 0) to
    /// 200 (cos 0.5, sin 0.5), lay 12.66 mm from it at its middle.
    #[test]
    fn a_line_across_a_cones_parameters_flattens_to_its_spiral() {
        let cone = Flatten::Cone {
            shift: 0.0,
            scale: 0.5,
        };
        let (a, b) = (Vec2::new(100.0, 0.0), Vec2::new(200.0, 1.0));
        let mut out = Vec::new();
        cone.seg(&Seg2::Line { a, b }, &mut out);
        assert_eq!(out.len(), 7, "{out:?}");
        for (k, s) in out.iter().enumerate() {
            assert!(matches!(s, Seg2::Cubic { .. }), "{s:?}");
            for i in 0..=8 {
                let x = f64::from(i) / 8.0;
                let off = s
                    .point_at(x)
                    .dist(cone.point(a.lerp(b, (k as f64 + x) / 7.0)));
                assert!(off <= 5.6e-5, "piece {k} at {x}: {off}");
            }
        }
        assert_eq!(out.first().map(Seg2::start), Some(cone.point(a)));
        assert_eq!(out.last().map(Seg2::end), Some(cone.point(b)));
    }

    /// A spiral past the piece budget is refused, not followed less closely. On a cone laid flat
    /// at scale 1, the line from (10¹⁰, 0) to (2·10¹⁰, 6) has Δr = 10¹⁰, Δθ = 6 and its furthest
    /// point 2·10¹⁰ from the apex: its fourth derivative is bounded by
    /// 6³ √(6² · 4·10²⁰ + 16 · 10²⁰) = 216 · √(1.6·10²²) = 2.732·10¹³, so it needs
    /// ⌈(2.732·10¹³ / (384 · 10⁻⁴))^¼⌉ = 5165 pieces, past 4096. The same triangle 100 times
    /// smaller has a bound 100 times less, 2.732·10¹¹, and needs
    /// ⌈(2.732·10¹¹ / (384 · 10⁻⁴))^¼⌉ = 1634: it is laid flat, its other two sides a line (one
    /// angle) and an arc (one distance).
    #[test]
    fn a_spiral_past_the_piece_budget_is_refused() {
        let cone = Flatten::Cone {
            shift: 0.0,
            scale: 1.0,
        };
        let triangle = |s: f64| Region2 {
            outer: Loop2 {
                segs: vec![
                    Seg2::Line {
                        a: Vec2::new(1e10 * s, 0.0),
                        b: Vec2::new(2e10 * s, 0.0),
                    },
                    Seg2::Line {
                        a: Vec2::new(2e10 * s, 0.0),
                        b: Vec2::new(2e10 * s, 6.0),
                    },
                    Seg2::Line {
                        a: Vec2::new(2e10 * s, 6.0),
                        b: Vec2::new(1e10 * s, 0.0),
                    },
                ],
            },
            holes: Vec::new(),
        };
        let pieces = spiral_pieces(Vec2::new(2e10, 6.0), Vec2::new(1e10, 0.0), 0.0, 1.0);
        assert_eq!(pieces, 5165.0);
        assert_eq!(cone.region(&triangle(1.0)), Err(PanelRefusal::ConeSpiral));
        let small = spiral_pieces(Vec2::new(2e8, 6.0), Vec2::new(1e8, 0.0), 0.0, 1.0);
        assert_eq!(small, 1634.0);
        let (flat, from) = cone.region(&triangle(0.01)).unwrap();
        assert_eq!(flat.outer.segs.len(), 1 + 1 + 1634);
        assert_eq!(from, vec![[vec![0, 1], vec![2; 1634]].concat()]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
