
    use super::*;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::surface::cone::Cone;
    use crate::surface::sphere::{Sphere, SphereOptions};
    use std::f64::consts::{PI, SQRT_2};

    fn k() -> Kernel {
        Kernel::default()
    }

    /// [`cut`] as the textbook writes it, each level in a list of its own.
    fn cut_by_levels(piece: &[[f64; 4]], lo: f64, hi: f64) -> Piece {
        let split = |c: &[[f64; 4]], t: f64, left: bool| -> Piece {
            let mut level = c.to_vec();
            let (mut l, mut r) = (Vec::new(), Vec::new());
            while let (Some(&f), Some(&e)) = (level.first(), level.last()) {
                l.push(f);
                r.push(e);
                level = level
                    .iter()
                    .zip(level.iter().skip(1))
                    .map(|(x, y)| {
                        let mut c = [0.0; 4];
                        for (ci, (xi, yi)) in c.iter_mut().zip(x.iter().zip(y)) {
                            *ci = xi * (1.0 - t) + yi * t;
                        }
                        c
                    })
                    .collect();
            }
            r.reverse();
            if left {
                l
            } else {
                r
            }
        };
        let mut c = if hi < 1.0 {
            split(piece, hi, true)
        } else {
            piece.to_vec()
        };
        if lo > 0.0 {
            c = split(&c, lo / hi, false);
        }
        c
    }

    #[test]
    fn a_cut_written_over_itself_is_the_cut_level_by_level_to_the_bit() {
        // points of mixed size and sign, so that a sum taken in another order would show
        let point = |i: usize| {
            let x = i as f64;
            [
                (x * x * 0.37).fract() * 2e3 - 1e3,
                (x * 0.61).fract() / 7.0,
                x * x / 3.0 - 11.0,
                0.6 + (x * 0.29).fract(),
            ]
        };
        let bits = |c: &[[f64; 4]]| c.iter().flatten().map(|x| x.to_bits()).collect::<Vec<_>>();
        // one buffer for them all, longer and shorter pieces in turn
        let mut kept = Piece::new();
        for points in [4, 1, 9, 2, 6, 3, 0] {
            let piece: Piece = (0..points).map(point).collect();
            for (lo, hi) in [
                (0.0, 1.0),
                (0.0, 0.37),
                (0.61, 1.0),
                (0.1, 0.9),
                (0.5, 0.5 + 1.0 / 4096.0),
            ] {
                let apart = cut_by_levels(&piece, lo, hi);
                assert_eq!(bits(&cut(&piece, lo, hi)), bits(&apart));
                cut_into(&piece, lo, hi, &mut kept);
                assert_eq!(bits(&kept), bits(&apart), "{points} points, {lo} to {hi}");
            }
        }
    }

    fn sphere(r: f64, lon: [f64; 2], lat: [f64; 2]) -> Surface {
        let opts = SphereOptions {
            swap_uv: false,
            inside_out: false,
            circle_nurb: None,
        };
        let anal = Extent2d::from_bounds(lon[0], lat[0], lon[1], lat[1]);
        Surface::from(
            Sphere::new(
                &k(),
                Vec3::new(0.5, 1.0, -2.0),
                Vec3::X,
                Vec3::Y,
                anal,
                r,
                opts,
            )
            .unwrap(),
        )
    }

    /// A cylinder of radius `r` about z through (1, 2, 3), over the STEP box.
    fn cylinder(r: f64, a: [f64; 2], h: [f64; 2]) -> Cone {
        let k = k();
        let pl = Axis2Placement::new(Vec3::new(1.0, 2.0, 3.0), Vec3::X, Vec3::Y);
        let mut c = Cone::create_canonical(&k, &pl, r, r, 1.0, false, false).unwrap();
        c.adjust_step_uv_domain(&k, &Extent2d::from_bounds(a[0], h[0], a[1], h[1]))
            .unwrap();
        c
    }

    /// The NURBS box of the STEP box `[a0, a1] x [h0, h1]` on `c`.
    fn nurbs_box(c: &Cone, a: [f64; 2], h: [f64; 2]) -> Extent2d {
        let k = k();
        let p = c
            .convert_uv_from_step_to_nurbs(&k, Point2::new(a[0], h[0]))
            .unwrap();
        let q = c
            .convert_uv_from_step_to_nurbs(&k, Point2::new(a[1], h[1]))
            .unwrap();
        Extent2d::from_bounds(p.x.min(q.x), p.y.min(q.y), p.x.max(q.x), p.y.max(q.y))
    }

    /// The side of `dom` whose STEP angle (or height, `in_height`) is `value` along it.
    fn side_at(c: &Cone, dom: &Extent2d, in_height: bool, value: f64) -> BoxSide {
        let k = k();
        BoxSide::ALL
            .into_iter()
            .find(|s| {
                [0.0, 1.0].iter().all(|&t| {
                    let p = c
                        .convert_uv_from_nurbs_to_step(&k, s.point(dom, t))
                        .unwrap();
                    ((if in_height { p.y } else { p.x }) - value).abs() < 1e-9
                })
            })
            .unwrap()
    }

    fn holds(b: Bracket, x: f64) {
        assert!(b.lower <= x && x <= b.upper, "{b:?} does not hold {x}");
    }

    #[test]
    fn a_pole_is_a_point_and_the_equator_its_chord() {
        let s = sphere(2.0, [0.0, 90.0], [0.0, 90.0]);
        let dom = s.natural_uv_domain_with_nurb(&k()).unwrap();
        let d: Vec<Bracket> = BoxSide::ALL
            .iter()
            .map(|&side| s.side_diameter(&k(), &dom, side).unwrap())
            .collect();
        // one side is the pole: proved a point at rounding level
        assert_eq!(d.iter().filter(|b| b.upper < 1e-10).count(), 1);
        // the equator's quarter: its chord r sqrt2, which is its hull's diameter too
        let eq = d
            .iter()
            .filter(|b| (b.mid() - 2.0 * SQRT_2).abs() < 1e-9)
            .count();
        assert!(eq >= 1, "{d:?}");
        for b in &d {
            assert!(b.upper - b.lower < 1e-10, "{b:?}");
        }
    }

    #[test]
    fn a_half_circle_is_enclosed_between_its_chord_and_its_hull() {
        // the equator over a half turn: diameter 2r; the hull of its two quarter arcs is
        // sqrt5 r across
        let s = sphere(1.5, [0.0, 180.0], [0.0, 45.0]);
        let dom = s.natural_uv_domain_with_nurb(&k()).unwrap();
        let b = BoxSide::ALL
            .iter()
            .map(|&side| s.side_diameter(&k(), &dom, side).unwrap())
            .find(|b| (b.lower - 3.0).abs() < 1e-9)
            .unwrap();
        holds(b, 3.0);
        assert!((b.upper - 1.5 * 5f64.sqrt()).abs() < 1e-9, "{b:?}");
    }

    #[test]
    fn across_a_cylinder_round_and_along_its_axis() {
        let c = cylinder(2.0, [0.0, 180.0], [0.0, 5.0]);
        let dom = nurbs_box(&c, [0.0, 90.0], [0.0, 3.0]);
        let s = Surface::from(c.clone());
        // round: from angle 90 to 180, a quarter of radius 2
        let side = side_at(&c, &dom, false, 90.0);
        let b = s
            .length_across_side(&k(), &dom, side, 1e-8)
            .unwrap()
            .enclosure;
        holds(b, PI);
        // the leaves' share and the rounding's at part scale (coordinates about 3)
        assert!(b.upper - b.lower < 1e-6, "{b:?}");
        // along: from height 3 to 5
        let side = side_at(&c, &dom, true, 3.0);
        let b = s
            .length_across_side(&k(), &dom, side, 1e-10)
            .unwrap()
            .enclosure;
        holds(b, 2.0);
        assert!(b.upper - b.lower < 1e-10, "{b:?}");
        // the low height side is the domain's own end: nothing across
        let side = side_at(&c, &dom, true, 0.0);
        let b = s
            .length_across_side(&k(), &dom, side, 1e-10)
            .unwrap()
            .enclosure;
        assert_eq!((b.lower, b.upper), (0.0, 0.0));
    }

    #[test]
    fn a_coarser_ask_gives_a_wider_enclosure() {
        let c = cylinder(1.0, [0.0, 270.0], [0.0, 1.0]);
        let dom = nurbs_box(&c, [0.0, 90.0], [0.0, 1.0]);
        let s = Surface::from(c.clone());
        let side = side_at(&c, &dom, false, 90.0);
        let fine = s
            .length_across_side(&k(), &dom, side, 1e-8)
            .unwrap()
            .enclosure;
        let coarse = s
            .length_across_side(&k(), &dom, side, 1e-4)
            .unwrap()
            .enclosure;
        holds(fine, PI);
        holds(coarse, PI);
        assert!(coarse.upper - coarse.lower > fine.upper - fine.lower);
        assert!(s.length_across_side(&k(), &dom, side, 0.0).is_err());
    }

    #[test]
    fn a_box_past_the_knots_is_refused_not_clamped() {
        let c = cylinder(2.0, [0.0, 90.0], [0.0, 3.0]);
        let s = Surface::from(c.clone());
        let dom = s.natural_uv_domain_with_nurb(&k()).unwrap();
        let (lo, hi) = (dom.min(), dom.max());
        let past = Extent2d::from_bounds(lo.x, lo.y, hi.x + 1e-7, hi.y);
        assert!(s.side_diameter(&k(), &past, BoxSide::UMax).is_err());
        assert!(s.side_diameter(&k(), &past, BoxSide::VMin).is_err());
        assert!(s
            .length_across_side(&k(), &past, BoxSide::UMax, 1e-8)
            .is_err());
        assert!(s.side_diameter(&k(), &dom, BoxSide::UMax).is_ok());
    }

    #[test]
    fn a_form_moved_off_its_label_is_refused() {
        let mut c = cylinder(2.0, [0.0, 90.0], [0.0, 3.0]);
        let dom = nurbs_box(&c, [0.0, 90.0], [0.0, 3.0]);
        let shift = Axis2Placement::new(Vec3::new(1e-6, 0.0, 0.0), Vec3::X, Vec3::Y);
        c.rev.base.transform(&shift, None).unwrap();
        let s = Surface::from(c);
        assert!(s.side_diameter(&k(), &dom, BoxSide::UMin).is_err());
        assert!(s
            .length_across_side(&k(), &dom, BoxSide::UMin, 1e-9)
            .is_err());
    }

    /// A rational quadratic `(0, 0)`, `(1, 1)`, `(2, 0)` with the middle weight `w`, swept
    /// 1 along z, all scaled by `scale`.
    fn conic(w: f64, scale: f64) -> Surface {
        use crate::geom::vector3d::Point3;
        use crate::nurbs::b_spline_curve::KnotType;
        use crate::nurbs::b_spline_surface::{BSplineSurfaceForm, CanonicalSurfaceData};
        let mut pts = Vec::new();
        for p in [[0.0, 0.0], [1.0, 1.0], [2.0, 0.0]] {
            for z in [0.0, 1.0] {
                pts.push(Point3::new(p[0] * scale, p[1] * scale, z * scale));
            }
        }
        let weights = [1.0, 1.0, w, w, 1.0, 1.0];
        Surface::from(
            BSplineSurface::create_canonical(&CanonicalSurfaceData {
                u_degree: 2,
                v_degree: 1,
                control_points: &pts,
                form: BSplineSurfaceForm::Unspecified,
                u_multiplicities: &[3, 3],
                v_multiplicities: &[2, 2],
                u_knots: &[0.0, 1.0],
                v_knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: Some(&weights),
                uv_domain: None,
            })
            .unwrap(),
        )
    }

    /// The length's rounding grows with the part's size, not its square (the weights'
    /// rounding is sized by the weights, not by the coordinates), and not with the square
    /// of the weight ratio (the derivative's move is integrated as the piece's own length):
    /// the same conic at 1000 times the size rounds 1000 times as much, and its enclosure
    /// is the small one's scaled.
    #[test]
    fn the_rounding_scales_with_the_part_not_its_square() {
        let dom = Extent2d::from_bounds(0.0, 0.0, 0.25, 1.0);
        for w in [1.0, 10.0, 100.0] {
            let small = conic(w, 1.0)
                .length_across_side(&k(), &dom, BoxSide::UMax, 1e-9)
                .unwrap();
            let large = conic(w, 1000.0)
                .length_across_side(&k(), &dom, BoxSide::UMax, 1e-9)
                .unwrap();
            assert!(
                large.rounding <= 1001.0 * small.rounding,
                "w {w}: {} at 1000 against {} at 1",
                large.rounding,
                small.rounding
            );
            // relative to the length, at part scale
            assert!(
                small.rounding <= 1e-7 * small.enclosure.lower,
                "w {w}: {small:?}"
            );
            let (a, b) = (small.enclosure, large.enclosure);
            assert!(
                b.lower <= 1000.0 * a.upper && 1000.0 * a.lower <= b.upper,
                "w {w}: {a:?} {b:?}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
