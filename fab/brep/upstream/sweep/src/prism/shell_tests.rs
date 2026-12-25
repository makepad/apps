
    use super::*;
    use crate::mass::integrator::properties::brep_volume_default;
    use std::f64::consts::{FRAC_PI_2, PI};

    fn xy() -> Frame {
        Frame {
            origin: [0.0, 0.0, 0.0],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        }
    }

    fn line(a: (f64, f64), b: (f64, f64)) -> Seg2 {
        Seg2::Line {
            a: Point2::new(a.0, a.1),
            b: Point2::new(b.0, b.1),
        }
    }

    fn arc(c: (f64, f64), radius: f64, start: f64) -> Seg2 {
        Seg2::Arc {
            center: Point2::new(c.0, c.1),
            radius,
            start,
            sweep: FRAC_PI_2,
        }
    }

    /// The rectangle `[0, w] x [0, h]` with its corners rounded to `r` (square at 0).
    fn section(w: f64, h: f64, r: f64) -> Region2 {
        let segs = if r == 0.0 {
            vec![
                line((0.0, 0.0), (w, 0.0)),
                line((w, 0.0), (w, h)),
                line((w, h), (0.0, h)),
                line((0.0, h), (0.0, 0.0)),
            ]
        } else {
            vec![
                line((r, 0.0), (w - r, 0.0)),
                arc((w - r, r), r, -FRAC_PI_2),
                line((w, r), (w, h - r)),
                arc((w - r, h - r), r, 0.0),
                line((w - r, h), (r, h)),
                arc((r, h - r), r, FRAC_PI_2),
                line((0.0, h - r), (0.0, r)),
                arc((r, r), r, PI),
            ]
        };
        Region2 {
            outer: Loop2 { segs },
            holes: Vec::new(),
        }
    }

    /// A `w x d x h` block, its vertical edges rounded to `r`, shelled with its top open and a
    /// wall of `t`: the route takes it, with the outer faces, the inner walls and floor, and the
    /// volume `A(w, d, r) h - A(w - 2t, d - 2t, r - t)(h - t)`, `A` the rounded rectangle's area.
    fn shelled(w: f64, d: f64, h: f64, r: f64, t: f64) -> (usize, usize, f64) {
        let mut k = Kernel::default();
        // (as SolidCraft's kernel runs: an arc swept square to its plane is a cylinder)
        k.fixes.linear_sweep_arc_is_cylinder = true;
        let mut b = extrude_region(&mut k, &xy(), &section(w, d, r), 0.0, h).unwrap();
        let faces = b.face_list().len();
        let top = only_face(&k, &mut b, Vec3::new(w / 2.0, d / 2.0, h), 1e-6)
            .unwrap()
            .unwrap();
        let made = route(&mut k, &mut b, &[top], t).unwrap().unwrap();
        let mut made = made;
        let volume = brep_volume_default(&k, &mut made, 1e-9).unwrap();
        (faces, made.face_list().len(), volume)
    }

    fn area(w: f64, d: f64, r: f64) -> f64 {
        w * d - (4.0 - PI) * r * r
    }

    #[test]
    fn a_box_opened_at_the_top_is_shelled_by_the_route() {
        let (w, d, h, t) = (100.0, 100.0, 50.0, 2.0);
        let (faces, made, volume) = shelled(w, d, h, 0.0, t);
        assert_eq!((faces, made), (6, 11));
        let want = area(w, d, 0.0) * h - area(w - 2.0 * t, d - 2.0 * t, 0.0) * (h - t);
        assert!(
            (volume - want).abs() < 1e-6 * want,
            "{volume} against {want}"
        );
    }

    #[test]
    fn a_box_with_rounded_vertical_edges_is_shelled_by_the_route() {
        let (w, d, h, r, t) = (95.0, 66.0, 24.0, 6.0, 2.0);
        let (faces, made, volume) = shelled(w, d, h, r, t);
        assert_eq!((faces, made), (10, 19));
        let want = area(w, d, r) * h - area(w - 2.0 * t, d - 2.0 * t, r - t) * (h - t);
        assert!(
            (volume - want).abs() < 1e-6 * want,
            "{volume} against {want}"
        );
    }

    /// A wall that closes the rounding, or one as tall as the block, is not the route's.
    #[test]
    fn a_wall_the_route_does_not_cover_falls_through() {
        let mut k = Kernel::default();
        k.fixes.linear_sweep_arc_is_cylinder = true;
        let mut b = extrude_region(&mut k, &xy(), &section(20.0, 20.0, 3.0), 0.0, 10.0).unwrap();
        let top = only_face(&k, &mut b, Vec3::new(10.0, 10.0, 10.0), 1e-6)
            .unwrap()
            .unwrap();
        assert_eq!(
            route(&mut k, &mut b, &[top], 3.0).unwrap().err(),
            Some("the inset does not cover the section")
        );
        assert!(route(&mut k, &mut b, &[top], 10.0).unwrap().is_err());
        let side = only_face(&k, &mut b, Vec3::new(10.0, 0.0, 5.0), 1e-6)
            .unwrap()
            .unwrap();
        assert!(route(&mut k, &mut b, &[side], 1.0).unwrap().is_err());
    }
    /// A route that fails on the way (here forced, once the prism is proved) is no shell and no
    /// error: the caller's general shell then builds as before.
    #[test]
    fn a_route_that_fails_falls_through_to_the_general_shell() {
        let mut k = Kernel::default();
        k.fixes.linear_sweep_arc_is_cylinder = true;
        let mut b = extrude_region(&mut k, &xy(), &section(20.0, 20.0, 3.0), 0.0, 10.0).unwrap();
        let top = only_face(&k, &mut b, Vec3::new(10.0, 10.0, 10.0), 1e-6)
            .unwrap()
            .unwrap();
        assert!(
            prism_shell(&mut k, &mut b, &[top], 1.0).unwrap().is_some(),
            "the route takes it"
        );
        FAIL_AFTER_SECTION.with(|f| f.set(true));
        let forced = prism_shell(&mut k, &mut b, &[top], 1.0);
        FAIL_AFTER_SECTION.with(|f| f.set(false));
        assert!(matches!(forced, Ok(None)), "{forced:?}");
        assert!(
            matches!(route(&mut k, &mut b, &[top], 1.0), Ok(Ok(_))),
            "nothing was left changed"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
