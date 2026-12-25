
    use super::*;

    use cad_values::Vec2;

    /// A path leaving a right-angle corner along x, the mitre plane halving the corner (normal
    /// (1, 1, 0)/√2): a point `s` along it is `s/√2` beyond the plane, so it is first 1 beyond
    /// at `s = √2`. Turning back before it gets there, the whole length (0.5 out and 0.5 back)
    /// counts, and a later span is measured on from the ones before it. A line leaving the plane
    /// at 0.0006 of its length is 1 beyond it at 1/0.0006, however long it runs on. A half circle
    /// of radius 2 from the corner, leaving along x and turning to y, is `2 sin t` along x, so 1
    /// beyond a plane square to x at `t = π/6`, 2t along it, found no more than a sixteenth over.
    #[test]
    fn a_path_is_followed_until_it_is_clear_of_a_plane() {
        let n = Vec3::new(
            std::f64::consts::FRAC_1_SQRT_2,
            std::f64::consts::FRAC_1_SQRT_2,
            0.0,
        );
        let line = |a: f64, b: f64| PathSpan::Line {
            a: Vec3::new(a, 0.0, 0.0),
            b: Vec3::new(b, 0.0, 0.0),
        };
        let want = std::f64::consts::SQRT_2;
        for spans in [vec![line(0.0, 10.0)], vec![line(0.0, 0.5), line(0.5, 10.0)]] {
            let s = PathSpan::length_until_beyond(spans, Vec3::new(0.0, 0.0, 0.0), n, 1.0).unwrap();
            assert!((s - want).abs() < 1e-12, "{s}");
        }
        let back = [line(0.0, 0.5), line(0.5, 0.0)];
        let s = PathSpan::length_until_beyond(back, Vec3::new(0.0, 0.0, 0.0), n, 1.0).unwrap();
        assert!((s - 1.0).abs() < 1e-12, "{s}");
        let shallow = Vec3::new(0.0006, 0.999_999_82, 0.0);
        let s =
            PathSpan::length_until_beyond([line(0.0, 4000.0)], Vec3::ZERO, shallow, 1.0).unwrap();
        assert!((s - 1.0 / 0.0006).abs() < 1e-9, "{s}");
        let round = PathSpan::Arc {
            a: Vec3::ZERO,
            center: Vec3::new(0.0, 2.0, 0.0),
            axis: Vec3::new(0.0, 0.0, 1.0),
            angle: std::f64::consts::PI,
        };
        let s = PathSpan::length_until_beyond([round], Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), 1.0);
        let (s, want) = (s.unwrap(), std::f64::consts::FRAC_PI_3);
        assert!(s >= want - 1e-12 && s <= want + 1.0 / 16.0, "{s}");
    }

    /// A mitre at the origin whose normal is x, reaching 2: a point on its plane or beyond it is
    /// cut away up to 2 from the corner, one before the plane or further off is not.
    #[test]
    fn a_mitre_cuts_away_only_what_is_beyond_it_and_near_its_corner() {
        let corner = Vec3::new(0.0, 0.0, 0.0);
        let normal = Vec3::new(1.0, 0.0, 0.0);
        let cut =
            |x: f64, y: f64| PathSpan::beyond_corner(Vec3::new(x, y, 0.0), corner, normal, 2.0);
        assert!(cut(1.0, 1.0) && cut(0.0, 2.0));
        assert!(!cut(-0.1, 0.0) && !cut(3.0, 0.0));
    }

    /// A span moved to a start 0.0006 (0.0004, 0.0004, 0.0002) away starts there, ends where it did
    /// and moves by no more than that anywhere, at the same parameter; an arc stays an arc of its
    /// angle. Half a turn is the longest arc whose points all keep to it; one of 350 degrees (a
    /// chord of 2 sin 5 degrees = 0.174 radii, so its far side would move 2 / 0.174 = 11 times the
    /// gap) is moved only where that much is allowed. A start past the limit moves nothing.
    #[test]
    fn a_span_starts_at_a_point_near_its_start() {
        let off = Vec3::new(4e-4, 4e-4, 2e-4);
        let arc = |angle: f64| PathSpan::Arc {
            a: Vec3::new(35.0, 2.0, 1.0),
            center: Vec3::new(30.0, 2.0, 1.0),
            axis: Vec3::new(0.0, 0.6, 0.8),
            angle,
        };
        let curve = SpaceBezier::new(&[
            HPoint::weighted(Vec3::new(1.0, 0.0, 0.0), 1.0),
            HPoint::weighted(Vec3::new(4.0, 5.0, 1.0), 0.5),
            HPoint::weighted(Vec3::new(9.0, 0.0, 3.0), 1.0),
        ])
        .unwrap();
        let line = PathSpan::Line {
            a: Vec3::new(1.0, 2.0, 3.0),
            b: Vec3::new(-4.0, 0.0, 5.0),
        };
        for span in [
            line,
            PathSpan::Bezier(curve),
            arc(1.2),
            arc(std::f64::consts::PI),
        ] {
            let moved = span.starting_at(span.start() + off, 1e-3).unwrap();
            assert!(len3(moved.start() - span.start() - off) < 1e-12);
            assert!(len3(moved.end() - span.end()) < 1e-12, "{moved:?}");
            for i in 0..=20 {
                let f = f64::from(i) / 20.0;
                let (p, q) = (span.along(f).unwrap().0, moved.along(f).unwrap().0);
                assert!(len3(q - p) < 1.2 * len3(off), "{span:?} at {f}");
            }
            if let PathSpan::Arc { a, center, .. } = moved {
                assert!(len3(center - moved.end()) - len3(a - center) < 1e-12);
            }
            assert!(span.starting_at(span.start() + off, 5e-4).is_none());
            assert!(
                span.starting_at(Vec3::new(f64::NAN, 0.0, 0.0), 1e-3)
                    .is_none()
            );
        }
        let long = arc(350f64.to_radians());
        assert!(long.starting_at(long.start() + off, 1e-3).is_none());
        assert!(long.starting_at(long.start() + off, 1e-2).is_some());
    }

    /// #30862 review. The quadratic (0, 0), (5, 0), (5, 5) starts along +x and turns towards +y;
    /// its tightest bend is at its middle, (3.75, 1.25), curvature sqrt 2 / 5, radius
    /// 5 / sqrt 2. A rectangle of half-width 4 along (-1, 1, 0) / sqrt 2 stands on a plane with
    /// normal (1, 1, 0) / sqrt 2, at 45 degrees to the path. Its corner reaches 4 / sqrt 2 =
    /// 2 sqrt 2 square to the path, within the radius, but its offset along d = (-1, 1, 0) is
    /// 4 sqrt 2, past it: it folds, and at half that size (offset 2 sqrt 2) it would not, so it
    /// may reach sqrt 2 square to the path at half-width 2, and at most 2 sqrt 2 * radius /
    /// (4 sqrt 2) = radius / 2 at the tightest point. Square to the path (the plane of y and z)
    /// it reaches 4 and may reach the radius.
    #[test]
    #[allow(clippy::disallowed_methods)] // the test's own expected values
    fn a_tilted_section_is_told_its_reach_and_limit_square_to_the_path() {
        let seg = Seg2::Conic {
            a: Vec2::new(0.0, 0.0),
            apex: Vec2::new(5.0, 0.0),
            b: Vec2::new(5.0, 5.0),
            w: 1.0,
        };
        let path = [PathSpan::Curve {
            plane: Plane::XY,
            seg,
        }];
        let rect = |x: Vec3| {
            let plane = Plane {
                origin: Vec3::new(0.0, 0.0, 0.0),
                x,
                y: Vec3::new(0.0, 0.0, 1.0),
            };
            let c =
                [(-4.0, -1.0), (4.0, -1.0), (4.0, 1.0), (-4.0, 1.0)].map(|(x, y)| Vec2::new(x, y));
            let sides: Vec<Seg2> = (0..4)
                .map(|i| Seg2::Line {
                    a: c[i],
                    b: c[(i + 1) % 4],
                })
                .collect();
            folding_bend(&path, &plane, &sides).unwrap()
        };
        let radius = 5.0 / 2f64.sqrt();
        let half = std::f64::consts::FRAC_1_SQRT_2;
        let tilted = rect(Vec3::new(-half, half, 0.0));
        assert!(
            len3(tilted.at - Vec3::new(3.75, 1.25, 0.0)) < 1e-9,
            "{tilted:?}"
        );
        assert!((tilted.radius - radius).abs() < 1e-9, "{tilted:?}");
        assert!(
            (tilted.reach - 2.0 * 2f64.sqrt()).abs() < 1e-9,
            "{tilted:?}"
        );
        assert!((tilted.allowed - radius / 2.0).abs() < 1e-9, "{tilted:?}");
        let square = rect(Vec3::new(0.0, 1.0, 0.0));
        assert!((square.reach - 4.0).abs() < 1e-9, "{square:?}");
        assert!((square.allowed - radius).abs() < 1e-9, "{square:?}");
    }

    /// #29057: a circle and a line on XY run square to Z; a line that rises does not; nothing
    /// runs square to a zero normal, and an empty path runs nowhere.
    #[test]
    fn a_path_in_a_plane_runs_square_to_its_normal() {
        let circle = PathSpan::Arc {
            a: Vec3::new(30.0, 0.0, 0.0),
            center: Vec3::new(0.0, 0.0, 0.0),
            axis: Vec3::new(0.0, 0.0, 1.0),
            angle: std::f64::consts::TAU,
        };
        let flat = PathSpan::Line {
            a: Vec3::new(0.0, 0.0, 0.0),
            b: Vec3::new(10.0, 5.0, 0.0),
        };
        let rising = PathSpan::Line {
            a: Vec3::new(0.0, 0.0, 0.0),
            b: Vec3::new(10.0, 0.0, 1.0),
        };
        let z = Vec3::new(0.0, 0.0, 2.0);
        assert!(runs_square_to(&[circle, flat], z, 16, 1e-6));
        assert!(!runs_square_to(&[circle, rising], z, 16, 1e-6));
        assert!(!runs_square_to(
            &[circle],
            Vec3::new(1.0, 0.0, 0.0),
            16,
            1e-6
        ));
        assert!(!runs_square_to(
            &[circle],
            Vec3::new(0.0, 0.0, 0.0),
            16,
            1e-6
        ));
        assert!(!runs_square_to(&[], z, 16, 1e-6));
    }

    /// An arc of negative angle runs the other way round its axis, and its tangents say so:
    /// a quarter turn clockwise from (0, 3.5) about Z starts along +x and ends along -y, as the
    /// same arc reversed (axis flipped, angle kept) does backwards; so it meets a line on along
    /// -y smoothly, not turning back.
    #[test]
    fn an_arc_of_negative_angle_has_its_tangents_the_way_it_runs() {
        let arc = PathSpan::Arc {
            a: Vec3::new(0.0, 3.5, 0.0),
            center: Vec3::new(0.0, 0.0, 0.0),
            axis: Vec3::new(0.0, 0.0, 1.0),
            angle: -std::f64::consts::FRAC_PI_2,
        };
        let near = |p: Vec3, q: [f64; 3]| {
            (p.x - q[0]).abs() + (p.y - q[1]).abs() + (p.z - q[2]).abs() < 1e-12
        };
        let (t0, t1) = arc.tangents().unwrap();
        assert!(
            near(t0, [1.0, 0.0, 0.0]) && near(t1, [0.0, -1.0, 0.0]),
            "{t0:?} {t1:?}"
        );
        let (r0, r1) = arc.reversed().tangents().unwrap();
        assert!(
            near(r0, [0.0, 1.0, 0.0]) && near(r1, [-1.0, 0.0, 0.0]),
            "{r0:?} {r1:?}"
        );
    }

    fn bits(v: Vec3) -> [u64; 3] {
        [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()]
    }

    fn segs() -> Vec<PathSpan> {
        let h = |x: f64, y: f64, z: f64, w: f64| HPoint::weighted(Vec3::new(x, y, z), w);
        let quintic = SpaceBezier::new(&[
            h(0.0, 0.0, 0.0, 1.0),
            h(1.0, 3.0, 0.0, 2.5),
            h(2.0, -1.0, 4.0, 0.4),
            h(3.5, 2.0, 1.0, 1.3),
            h(5.0, 0.5, -1.0, 0.9),
            h(7.0, 1.0, 0.0, 1.0),
        ])
        .unwrap();
        let plane = Plane {
            origin: Vec3::new(1.0, 2.0, 3.0),
            x: Vec3::new(0.6, 0.8, 0.0),
            y: Vec3::new(0.0, 0.0, 1.0),
        };
        vec![
            PathSpan::Line {
                a: Vec3::new(0.5, -1.0, 2.0),
                b: Vec3::new(3.0, 4.0, -1.5),
            },
            PathSpan::Arc {
                a: Vec3::new(5.0, 0.0, 1.0),
                center: Vec3::new(0.0, 0.0, 1.0),
                axis: Vec3::new(0.0, 0.3, 1.0),
                angle: 2.1,
            },
            PathSpan::Curve {
                plane,
                seg: Seg2::Cubic {
                    p0: Vec2::new(0.0, 0.0),
                    p1: Vec2::new(1.0, 3.0),
                    p2: Vec2::new(4.0, -1.0),
                    p3: Vec2::new(6.0, 2.0),
                },
            },
            PathSpan::Curve {
                plane,
                seg: Seg2::Conic {
                    a: Vec2::new(0.0, 0.0),
                    apex: Vec2::new(2.0, 3.0),
                    b: Vec2::new(5.0, 0.5),
                    w: 0.6,
                },
            },
            PathSpan::Curve {
                plane,
                seg: Seg2::Arc {
                    center: Vec2::new(1.0, 1.0),
                    radius: 3.0,
                    start: 0.4,
                    sweep: -1.9,
                },
            },
            PathSpan::Curve {
                plane,
                seg: Seg2::Line {
                    a: Vec2::new(1.0, 1.0),
                    b: Vec2::new(-2.0, 5.0),
                },
            },
            PathSpan::Bezier(quintic),
        ]
    }

    /// The results the adapter's `PathSeg` gave before it moved here, to the bit: a line, an
    /// arc, a sketch cubic, conic, arc and line on a tilted plane, and a rational quintic span
    /// (ends, end directions, length, the point and direction 0.37 of the way along, the points
    /// after the start within 0.01, the reversed segment's start, and the placed segment's end
    /// and direction 0.81 along).
    #[test]
    fn results_are_the_adapters_to_the_bit() {
        struct Pin {
            start: [u64; 3],
            end: [u64; 3],
            tangents: ([u64; 3], [u64; 3]),
            length: u64,
            along: ([u64; 3], [u64; 3]),
            points: (usize, [u64; 3]),
            reversed_start: [u64; 3],
            mapped_end: [u64; 3],
            mapped_along: [u64; 3],
        }
        let pins = [
            Pin {
                start: [0x3fe0000000000000, 0xbff0000000000000, 0x4000000000000000],
                end: [0x4008000000000000, 0x4010000000000000, 0xbff8000000000000],
                tangents: (
                    [0x3fd84256d40aa7b7, 0x3fe84256d40aa7b7, 0xbfe0fb3cc7a10f00],
                    [0x3fd84256d40aa7b7, 0x3fe84256d40aa7b7, 0xbfe0fb3cc7a10f00],
                ),
                length: 0x401a61be6cfec997,
                along: (
                    [0x3ff6cccccccccccd, 0x3feb333333333334, 0x3fe68f5c28f5c290],
                    [0x3fd84256d40aa7b7, 0x3fe84256d40aa7b7, 0xbfe0fb3cc7a10f00],
                ),
                points: (
                    1,
                    [0x4008000000000000, 0x4010000000000000, 0xbff8000000000000],
                ),
                reversed_start: [0x4008000000000000, 0x4010000000000000, 0xbff8000000000000],
                mapped_end: [0xc008000000000000, 0x4008000000000000, 0x3fe0000000000000],
                mapped_along: [0xbfe84256d40aa7b7, 0x3fd84256d40aa7b7, 0xbfe0fb3cc7a10f00],
            },
            Pin {
                start: [0x4014000000000000, 0x0000000000000000, 0x3ff0000000000000],
                end: [0xc004319fc5bec67c, 0x4010893d5a55b6fc, 0xbfcebf19c99d4308],
                tangents: (
                    [0x0000000000000000, 0x3feea6834f48c4b8, 0xbfd263e862c542d5],
                    [0xbfeb9f693feb72fb, 0xbfdef2901f050bf8, 0x3fc29189ac363a62],
                ),
                length: 0x4025000000000000,
                along: (
                    [0x400c85539adc252d, 0x400adcea227fdb56, 0xbf7e2614b31d3400],
                    [0xbfe66fc4876e5860, 0x3fe5dab8d5e196d3, 0xbfca39aa9a41e830],
                ),
                points: (
                    17,
                    [0x403f2203c97dcac0, 0x404e2ace57cd42da, 0xbff19af017b281ba],
                ),
                reversed_start: [0xc004319fc5bec67c, 0x4010893d5a55b6fc, 0xbfcebf19c99d4308],
                mapped_end: [0xc009127ab4ab6df8, 0xc004319fc5bec67c, 0x3ffc281cc6cc579f],
                mapped_along: [0x3fbfd615b26d5d8d, 0xbfefbaa8982368fd, 0x3fa31a0d04a804ee],
            },
            Pin {
                start: [0x3ff0000000000000, 0x4000000000000000, 0x4008000000000000],
                end: [0x4012666666666666, 0x401b333333333334, 0x4014000000000000],
                tangents: (
                    [0x3fc8494a75f057ac, 0x3fd030dc4ea03a74, 0x3fee5b9d136c6d97],
                    [0x3fd54cecc047e3e7, 0x3fdc6691005fda8a, 0x3feaa027f059dce1],
                ),
                length: 0x401c3455c80a55dc,
                along: (
                    [0x4001af54ab03d9c6, 0x400ce9c6395a77b2, 0x401082653a560a00],
                    [0x3fe2e694d0c35b5d, 0x3fe933711659cf29, 0xbfc6832f8505b6fc],
                ),
                points: (
                    24,
                    [0x40505a0000000000, 0x4059cd5555555555, 0x4058400000000000],
                ),
                reversed_start: [0x4012666666666666, 0x401b333333333334, 0x4014000000000000],
                mapped_end: [0xc017333333333334, 0x4012666666666666, 0x401c000000000000],
                mapped_along: [0xbfe675890cf39c9c, 0x3fe0d826c9b6b573, 0x3fdeb717b831f7d4],
            },
            Pin {
                start: [0x3ff0000000000000, 0x4000000000000000, 0x4008000000000000],
                end: [0x4010000000000000, 0x4018000000000000, 0x400c000000000000],
                tangents: (
                    [0x3fd54cecc047e3e7, 0x3fdc6691005fda8a, 0x3feaa027f059dce1],
                    [0x3fdd7fec26cb5742, 0x3fe3aa9d6f323a2c, 0xbfe47c63fe7efc99],
                ),
                length: 0x4016682ec6a02860,
                along: (
                    [0x4000011f24ffa909, 0x400aac2986aa36b9, 0x4010a23052a739ba],
                    [0x3fe2758955556644, 0x3fe89cb71c71ddb1, 0x3fd19b658bb391ff],
                ),
                points: (
                    12,
                    [0x403ea55091529569, 0x40486e35b6370e46, 0x40478a4ebb457de0],
                ),
                reversed_start: [0x4010000000000000, 0x4018000000000000, 0x400c000000000000],
                mapped_end: [0xc014000000000000, 0x4010000000000000, 0x4016000000000000],
                mapped_along: [0xbfe7cdbe9c8afdf6, 0x3fe1da4ef5683e79, 0xbfd78d11f8c63528],
            },
            Pin {
                start: [0x400a103301efa2ef, 0x40140accabf5174a, 0x4014ac4b0bb82364],
                end: [0x3ffba32198f978e2, 0x4007c21665fba5ec, 0x3ff01ec8173d5bb0],
                tangents: (
                    [0x3fcde846b16748e6, 0x3fd3f02f20ef85f0, 0xbfed7954e7dba2f8],
                    [0xbfe326e329e774ed, 0xbfe9892ee289f13c, 0xbfb21bd54fc5f9a7],
                ),
                length: 0x4016cccccccccccc,
                along: (
                    [0x400a8b44b41fb2b4, 0x40145cd8781521ce, 0x4008d6b92935983e],
                    [0xbfc6ea7c48ee18d3, 0xbfce8dfb0be8211b, 0xbfee8ad1904670af],
                ),
                points: (
                    12,
                    [0x4041159a43faf5b9, 0x404ac7785aa3f24e, 0x403dd7870e9edd11],
                ),
                reversed_start: [0x3ffba32198f978e2, 0x4007c21665fba5ec, 0x3ff01ec8173d5bb0],
                mapped_end: [0xbfff842ccbf74bd9, 0x3ffba32198f978e2, 0x40080f640b9eadd8],
                mapped_along: [0x3fe74014ac6a56e5, 0xbfe1700f814fc12c, 0xbfdac8c081cd9be3],
            },
            Pin {
                start: [0x3ff999999999999a, 0x4006666666666666, 0x4010000000000000],
                end: [0xbfc9999999999998, 0x3fd9999999999998, 0x4020000000000000],
                tangents: (
                    [0xbfd70a3d70a3d70a, 0xbfdeb851eb851eb8, 0x3fe999999999999a],
                    [0xbfd70a3d70a3d70a, 0xbfdeb851eb851eb8, 0x3fe999999999999a],
                ),
                length: 0x4014000000000000,
                along: (
                    [0x3fede353f7ced917, 0x3ffe978d4fdf3b64, 0x4015eb851eb851ec],
                    [0xbfd70a3d70a3d70a, 0xbfdeb851eb851eb8, 0x3fe999999999999a],
                ),
                points: (
                    1,
                    [0xbfc9999999999998, 0x3fd9999999999998, 0x4020000000000000],
                ),
                reversed_start: [0xbfc9999999999998, 0x3fd9999999999998, 0x4020000000000000],
                mapped_end: [0x3fe3333333333334, 0xbfc9999999999998, 0x4024000000000000],
                mapped_along: [0x3fdeb851eb851eba, 0xbfd70a3d70a3d70a, 0x3fe999999999999a],
            },
            Pin {
                start: [0x0000000000000000, 0x0000000000000000, 0x0000000000000000],
                end: [0x401c000000000000, 0x3ff0000000000000, 0x0000000000000000],
                tangents: (
                    [0x3fd43d136248490e, 0x3fee5b9d136c6d96, 0x0000000000000000],
                    [0x3febee9056fb9c38, 0x3fcbee9056fb9c38, 0x3fdbee9056fb9c38],
                ),
                length: 0x402193487af59ec3,
                along: (
                    [0x3ffc507a1535aad0, 0x4000201ddc5ed18f, 0x3fe31777490034bd],
                    [0x3fedf2dae44d6c98, 0xbfd0ec2083d2e2c2, 0x3fcdcbb42d123f8d],
                ),
                points: (
                    101,
                    [0x4073257a94e9b557, 0x40632a1d05e37a7b, 0x403b56b9feae3faf],
                ),
                reversed_start: [0x401c000000000000, 0x3ff0000000000000, 0x0000000000000000],
                mapped_end: [0x0000000000000000, 0x401c000000000000, 0x4000000000000000],
                mapped_along: [0x3fc54428458676f3, 0x3fee97bf591936fe, 0xbfceefc3f30977eb],
            },
        ];
        let segs = segs();
        assert_eq!(segs.len(), pins.len());
        for (s, pin) in segs.iter().zip(pins) {
            let (t0, t1) = s.tangents().unwrap();
            let (ap, ad) = s.along(0.37).unwrap();
            let pts = s.points_after_start(0.01);
            let sum = pts.iter().fold(Vec3::new(0.0, 0.0, 0.0), |a, p| a + *p);
            let m = s
                .mapped(
                    |p| Vec3::new(-p.y + 1.0, p.x, p.z + 2.0),
                    |v| Vec3::new(-v.y, v.x, v.z),
                )
                .unwrap();
            assert_eq!(bits(s.start()), pin.start);
            assert_eq!(bits(s.end()), pin.end);
            assert_eq!((bits(t0), bits(t1)), pin.tangents);
            assert_eq!(s.length().unwrap().to_bits(), pin.length);
            assert_eq!((bits(ap), bits(ad)), pin.along);
            assert_eq!((pts.len(), bits(sum)), pin.points);
            assert_eq!(bits(s.reversed().start()), pin.reversed_start);
            assert_eq!(bits(m.end()), pin.mapped_end);
            assert_eq!(bits(m.along(0.81).unwrap().1), pin.mapped_along);
        }
    }

    #[test]
    fn dash_phase_tracks_lengths_and_resets_independent_runs() {
        let mut phase = DashPhase::default();
        let pattern = [3.0, 0.75];
        let a = Vec2::new(0.0, 0.0);
        let b = Vec2::new(4.0, 0.0);
        let c = Vec2::new(5.0, 0.0);
        assert_eq!(
            phase.advance([a, b], false, [1.0, 3.0], &pattern, 1e-9, false),
            Some(0.0)
        );
        assert_eq!(
            phase.advance([b, c], false, [1.0], &pattern, 1e-9, false),
            Some(0.25)
        );
        assert_eq!(
            phase.advance([b, c], false, [1.0], &pattern, 1e-9, false),
            Some(0.0),
            "a physical gap starts again"
        );
        phase.reset();
        assert_eq!(
            phase.advance([c, a], false, [5.0], &pattern, 1e-9, false),
            Some(0.0)
        );
        assert_eq!(
            phase.advance([a, a], true, [2.0], &pattern, 1e-9, false),
            Some(0.0)
        );
        assert_eq!(phase.end(), None, "a closed piece finishes its run");
    }

    #[test]
    fn dash_phase_accepts_tolerant_and_canonical_joins_without_moving_points() {
        let pattern = [3.0, 0.75];
        for (next, same_cell, expected) in [
            (1.0 + 5e-10, false, 1.0),
            (1.0 + 5e-7, true, 1.0),
            (1.0 + 5e-7, false, 0.0),
        ] {
            let mut phase = DashPhase::default();
            phase
                .advance(
                    [Vec2::ZERO, Vec2::new(1.0, 0.0)],
                    false,
                    [1.0],
                    &pattern,
                    1e-9,
                    false,
                )
                .unwrap();
            let end = Vec2::new(2.0, 0.0);
            assert_eq!(
                phase.advance(
                    [Vec2::new(next, 0.0), end],
                    false,
                    [1.0],
                    &pattern,
                    1e-9,
                    same_cell
                ),
                Some(expected)
            );
            assert_eq!(phase.end(), Some(end));
        }
        let mut phase = DashPhase::default();
        for lengths in [[f64::NAN], [f64::INFINITY], [-1.0]] {
            assert_eq!(
                phase.advance(
                    [Vec2::ZERO, Vec2::new(1.0, 0.0)],
                    false,
                    lengths,
                    &pattern,
                    1e-9,
                    false
                ),
                None
            );
            assert_eq!(phase.end(), None);
        }
        assert_eq!(
            phase.advance([Vec2::ZERO; 2], false, [1.0], &[0.0], 1e-9, false),
            None
        );
        assert_eq!(
            phase.advance(
                [Vec2::new(f64::NAN, 0.0); 2],
                false,
                [1.0],
                &pattern,
                1e-9,
                false
            ),
            None
        );
    }

    /// A cubic, a conic (its weights scaled, which keeps the curve) and a quintic drawn on a tilted
    /// plane and carried into space come back as a sketch curve that is the same curve there; a
    /// cubic that leaves its plane by a thousandth, a straight one and a line do not.
    #[test]
    fn a_span_in_one_plane_is_its_sketch_curve() {
        let tilted = plane_new(
            Vec3::new(3.0, -4.0, 5.0),
            Vec3::new(1.0, 2.0, 2.0),
            Vec3::new(-2.0, 1.0, 0.5),
        )
        .unwrap();
        let q = Vec2::new;
        let mut p = [q(0.0, 0.0); MAX_BEZIER_CTRL];
        for (slot, at) in p.iter_mut().zip([
            q(0.0, 0.0),
            q(5.0, 9.0),
            q(14.0, -8.0),
            q(20.0, 3.0),
            q(33.0, 1.0),
            q(40.0, 12.0),
        ]) {
            *slot = at;
        }
        let cubic = Seg2::Cubic {
            p0: q(0.0, 0.0),
            p1: q(10.0, 10.0),
            p2: q(20.0, -10.0),
            p3: q(30.0, 0.0),
        };
        let conic = Seg2::Conic {
            a: q(50.0, 0.0),
            apex: q(50.0, 50.0),
            b: q(0.0, 50.0),
            w: 0.6,
        };
        for seg in [cubic, conic, Seg2::Bezier { n: 5, p }] {
            let span = PathSpan::Curve { plane: tilted, seg }
                .space_bezier()
                .unwrap();
            let scaled: Vec<HPoint> = span.ctrl().iter().map(|h| *h * 3.0).collect();
            let span = PathSpan::Bezier(SpaceBezier::new(&scaled).unwrap());
            let flat = span.flat().unwrap();
            assert!(matches!(flat, PathSpan::Curve { .. }), "{flat:?}");
            for f in [0.0, 0.2, 0.5, 0.9, 1.0] {
                let ((a, _), (b, _)) = (span.along(f).unwrap(), flat.along(f).unwrap());
                assert!(len3(a - b) < 1e-9, "{f}: {a:?} {b:?}");
            }
        }
        let v = Vec3::new;
        let lifted = [
            v(0.0, 0.0, 0.0),
            v(10.0, 10.0, 0.0),
            v(20.0, -10.0, 1e-3),
            v(30.0, 0.0, 0.0),
        ];
        let straight = [0.0, 4.0, 7.0, 9.0].map(|s| v(s, 2.0 * s, -s));
        for ctrl in [lifted, straight] {
            assert_eq!(
                PathSpan::Bezier(SpaceBezier::cubic(ctrl).unwrap()).flat(),
                None
            );
        }
        assert_eq!(
            PathSpan::Line {
                a: v(0.0, 0.0, 0.0),
                b: v(1.0, 0.0, 0.0)
            }
            .flat(),
            None
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
