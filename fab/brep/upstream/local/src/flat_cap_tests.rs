
    use super::*;

    const Z: Vec3 = Vec3::new(0.0, 0.0, 1.0);

    fn inside(s: &Slab, p: Vec3) -> bool {
        s.sides.iter().all(|(n, d)| n.dot(p) <= d + 1e-12)
    }

    /// A pin of radius 5 whose wall ends at z 9 under a pointed tip to z 14, on a plate from
    /// z 0: the slab starts at z 9, holds the tip, and stops just outside the pin.
    #[test]
    fn a_pointed_tip_on_a_pin_is_cut_off_at_its_rim() {
        let rim = [LoopCurve::Circle {
            c: Vec3::new(0.0, 0.0, 9.0),
            x: Vec3::new(1.0, 0.0, 0.0),
            y: Vec3::new(0.0, 1.0, 0.0),
            r: 5.0,
        }];
        let tip = vec![
            Vec3::new(0.0, 0.0, 14.0),
            Vec3::new(5.0, 0.0, 9.0),
            Vec3::new(2.5, 0.0, 11.5),
        ];
        let extent = [Vec3::new(-20.0, -20.0, 0.0), Vec3::new(20.0, 20.0, 14.0)];
        let s = slab(&rim, &[tip], &[], &extent, 1e-9).unwrap();
        assert_eq!(s.sides.len(), 6);
        assert!(inside(&s, Vec3::new(0.0, 0.0, 13.9)));
        assert!(inside(&s, Vec3::new(5.0, 0.0, 9.5)));
        assert!(!inside(&s, Vec3::new(0.0, 0.0, 8.9)));
        assert!(!inside(&s, Vec3::new(6.0, 0.0, 10.0)));
        // the cap's side is the plane of the rim, facing down out of what is left
        let (n, d) = s.sides[0];
        assert!(
            (n + Z).len() < 1e-12 && (d + 9.0).abs() < 1e-12,
            "{n:?} {d}"
        );
    }

    /// A deleted face on the loop's plane (a plain pin's top), faces on both sides of it, a face
    /// past the loop, or curves on no one plane give no slab.
    #[test]
    fn other_shapes_give_no_slab() {
        let rim = [LoopCurve::Circle {
            c: Vec3::new(0.0, 0.0, 9.0),
            x: Vec3::new(1.0, 0.0, 0.0),
            y: Vec3::new(0.0, 1.0, 0.0),
            r: 5.0,
        }];
        let extent = [Vec3::new(-20.0, -20.0, 0.0), Vec3::new(20.0, 20.0, 14.0)];
        let flat = vec![Vec3::new(0.0, 0.0, 9.0), Vec3::new(5.0, 0.0, 9.0)];
        assert_eq!(slab(&rim, &[flat], &[], &extent, 1e-9), None);
        let both = vec![Vec3::new(0.0, 0.0, 10.0), Vec3::new(1.0, 0.0, 8.0)];
        assert_eq!(slab(&rim, &[both], &[], &extent, 1e-9), None);
        let overhang = vec![Vec3::new(0.0, 0.0, 10.0), Vec3::new(8.0, 0.0, 10.0)];
        assert_eq!(slab(&rim, &[overhang], &[], &extent, 1e-9), None);
        let tip = vec![Vec3::new(0.0, 0.0, 14.0)];
        let tilted = [
            rim[0],
            LoopCurve::Line {
                a: Vec3::new(5.0, 0.0, 9.0),
                b: Vec3::new(6.0, 0.0, 10.0),
            },
        ];
        assert_eq!(
            slab(&tilted, std::slice::from_ref(&tip), &[], &extent, 1e-9),
            None
        );
        assert_eq!(slab(&rim, &[tip], &[], &extent, f64::NAN), None);
    }

    /// A face kept beside the loop and lying on its plane gives no slab.
    #[test]
    fn a_face_beside_the_loop_on_its_plane_gives_no_slab() {
        let rim = [LoopCurve::Circle {
            c: Vec3::new(0.0, 0.0, 9.0),
            x: Vec3::new(1.0, 0.0, 0.0),
            y: Vec3::new(0.0, 1.0, 0.0),
            r: 5.0,
        }];
        let extent = [Vec3::new(-20.0, -20.0, 0.0), Vec3::new(20.0, 20.0, 14.0)];
        let tip = vec![Vec3::new(0.0, 0.0, 14.0)];
        let wall = vec![Vec3::new(5.0, 0.0, 9.0), Vec3::new(5.0, 0.0, 5.0)];
        let level = vec![Vec3::new(5.0, 0.0, 9.0), Vec3::new(8.0, 0.0, 9.0)];
        let ok = slab(
            &rim,
            std::slice::from_ref(&tip),
            std::slice::from_ref(&wall),
            &extent,
            1e-9,
        );
        assert!(ok.is_some());
        assert_eq!(slab(&rim, &[tip], &[wall, level], &extent, 1e-9), None);
    }

    /// A square loop of lines (a pyramid's base on a block) gives the plane through its ends.
    #[test]
    fn a_loop_of_lines_gives_its_plane() {
        let p = |x: f64, y: f64| Vec3::new(x, y, 10.0);
        let sq = [p(0.0, 0.0), p(4.0, 0.0), p(4.0, 4.0), p(0.0, 4.0)];
        let lines: Vec<LoopCurve> = (0..4)
            .map(|i| LoopCurve::Line {
                a: sq[i],
                b: sq[(i + 1) % 4],
            })
            .collect();
        let apex = vec![Vec3::new(2.0, 2.0, 12.0)];
        let extent = [Vec3::new(0.0, 0.0, 0.0), Vec3::new(4.0, 4.0, 12.0)];
        let s = slab(&lines, &[apex], &[], &extent, 1e-9).unwrap();
        assert!(inside(&s, Vec3::new(2.0, 2.0, 11.0)));
        assert!(!inside(&s, Vec3::new(2.0, 2.0, 9.0)));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
