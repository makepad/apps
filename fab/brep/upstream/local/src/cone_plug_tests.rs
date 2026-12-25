
    use super::*;

    const Z: Vec3 = Vec3::new(0.0, 0.0, 1.0);

    /// Whether two profiles have the same points, within rounding.
    fn near(p: &[[f64; 2]], q: &[[f64; 2]]) -> bool {
        p.len() == q.len()
            && p.iter()
                .zip(q)
                .all(|(a, b)| (a[0] - b[0]).abs() < 1e-12 && (a[1] - b[1]).abs() < 1e-12)
    }

    /// A hole of radius 3 through a plate from z 0 to 5, its rim chamfered by 1: the chamfer's
    /// cone has its apex on the axis at z 1 and a half-angle of 45 degrees.
    fn hole_chamfer() -> (Cone, Vec<Vec3>, Vec<Cylinder>) {
        let cone = Cone {
            v: Vec3::new(0.0, 0.0, 1.0),
            a: Z,
            half: std::f64::consts::FRAC_PI_4,
            convex: false,
        };
        let rims = vec![Vec3::new(3.0, 0.0, 4.0), Vec3::new(0.0, -3.0, 4.0)];
        let walls = vec![Cylinder {
            o: Vec3::new(0.0, 0.0, -2.0),
            a: -Z,
            r: 3.0,
        }];
        (cone, rims, walls)
    }

    fn underside(kept: bool) -> EndPlane {
        EndPlane {
            n: -Z,
            d: 0.0,
            kept,
        }
    }

    /// The apex inside the wall's run: the plug fills the hole outside the cone, down to the
    /// underside, and is air to be added.
    #[test]
    fn a_hole_wall_under_a_chamfer_is_a_plug_with_a_conical_dent() {
        let (cone, rims, walls) = hole_chamfer();
        let p = plug(&[cone], &rims, &walls, &[underside(true)], &[], 1e-9).unwrap();
        // just under the underside, from near the axis to near the wall: air below a through hole
        assert!(p.beyond_air);
        assert!(p
            .beyond
            .iter()
            .all(|q| q.z < 0.0 && q.x * q.x + q.y * q.y < 9.0));
        assert!(
            near(
                &p.profile,
                &[[0.0, -1.0], [3.0, -1.0], [3.0, 3.0], [0.0, 0.0]]
            ),
            "{:?}",
            p.profile
        );
        let world = |[rho, h]: [f64; 2]| p.origin + p.x * rho + p.axis * h;
        assert!(((world([3.0, 3.0]) - Vec3::new(0.0, 0.0, 4.0)).len() - 3.0).abs() < 1e-12);
        assert!((world([0.0, -1.0]) - Vec3::new(0.0, 0.0, 0.0)).len() < 1e-12);
        // inside the hole, outside the cone
        let q = p.inside;
        assert!(q.x * q.x + q.y * q.y < 9.0 && q.z > 0.0 && q.z < 4.0);
        assert!((q.x * q.x + q.y * q.y).sqrt() > q.z - 1.0);
        assert!(((p.middle.x * p.middle.x + p.middle.y * p.middle.y).sqrt() - 3.0).abs() < 1e-12);
    }

    /// The apex past the underside (a 3 mm chamfer on a hole of radius 3 in a 5 mm plate): a
    /// ring whose inside is the cone, so the hole goes through, 1 wide at the bottom.
    #[test]
    fn an_apex_past_the_underside_gives_a_ring() {
        let cone = Cone {
            v: Vec3::new(0.0, 0.0, -1.0),
            a: Z,
            half: std::f64::consts::FRAC_PI_4,
            convex: false,
        };
        let rims = [Vec3::new(3.0, 0.0, 2.0)];
        let walls = [Cylinder {
            o: Vec3::new(0.0, 0.0, 0.0),
            a: Z,
            r: 3.0,
        }];
        let p = plug(&[cone], &rims, &walls, &[underside(true)], &[], 1e-9).unwrap();
        assert!(
            near(&p.profile, &[[1.0, 1.0], [3.0, 1.0], [3.0, 3.0]]),
            "{:?}",
            p.profile
        );
        assert_eq!(p.cut, None);
        // a floor deleted under it lets the cone run on into the plate: the same ring, and the
        // cone from the floor (1 wide) to its apex to take away
        let p = plug(&[cone], &rims, &walls, &[underside(false)], &[], 1e-9).unwrap();
        assert!(near(&p.profile, &[[1.0, 1.0], [3.0, 1.0], [3.0, 3.0]]));
        assert!(!p.beyond_air);
        let cut = p.cut.unwrap();
        assert!(near(&cut, &[[0.0, 0.0], [1.0, 1.0], [0.0, 1.0]]), "{cut:?}");
    }

    /// A blind hole's floor deleted with its wall ends the plug the same way.
    #[test]
    fn a_deleted_floor_short_of_the_apex_ends_the_plug() {
        let (cone, rims, walls) = hole_chamfer();
        let p = plug(&[cone], &rims, &walls, &[underside(false)], &[], 1e-9).unwrap();
        assert_eq!(p.profile.len(), 4);
        assert_eq!(p.cut, None);
        // a floor and a kept face at the end together are not one end
        assert_eq!(
            plug(
                &[cone],
                &rims,
                &walls,
                &[underside(false), underside(true)],
                &[],
                1e-9
            ),
            None
        );
    }

    /// A pin of radius 5 whose top at z 10 is chamfered by 1: the cone from the rim (r 4 at
    /// z 10) to its apex at z 14 is the plug, air to be added over the deleted top.
    #[test]
    fn a_pins_top_under_a_chamfer_is_a_plug_to_the_apex() {
        let cone = Cone {
            v: Vec3::new(0.0, 0.0, 14.0),
            a: -Z,
            half: std::f64::consts::FRAC_PI_4,
            convex: true,
        };
        let rims = [Vec3::new(4.0, 0.0, 10.0), Vec3::new(0.0, 4.0, 10.0)];
        let top = EndPlane {
            n: Z,
            d: 10.0,
            kept: false,
        };
        let p = plug(&[cone], &rims, &[], &[top], &[], 1e-9).unwrap();
        assert!(p.beyond.is_empty());
        let world = |[rho, h]: [f64; 2]| p.origin + p.x * rho + p.axis * h;
        let [a, b, c] = p.profile[..] else {
            panic!("{:?}", p.profile)
        };
        assert!((world(a) - Vec3::new(0.0, 0.0, 14.0)).len() < 1e-12);
        assert!(((world(b) - Vec3::new(0.0, 0.0, 10.0)).len() - 4.0).abs() < 1e-12);
        assert!((world(c) - Vec3::new(0.0, 0.0, 10.0)).len() < 1e-12);
        assert!(p.inside.z > 10.0 && p.inside.z < 14.0);
        assert!((p.middle.z - 10.0).abs() < 1e-12);
        // a top kept, not at the rim, facing away from the apex, or under a hole's cone
        let kept = EndPlane { kept: true, ..top };
        assert_eq!(plug(&[cone], &rims, &[], &[kept], &[], 1e-9), None);
        let low = EndPlane { d: 9.0, ..top };
        assert_eq!(plug(&[cone], &rims, &[], &[low], &[], 1e-9), None);
        let down = EndPlane {
            n: -Z,
            d: -10.0,
            kept: false,
        };
        assert_eq!(plug(&[cone], &rims, &[], &[down], &[], 1e-9), None);
        let hole = Cone {
            convex: false,
            ..cone
        };
        assert_eq!(plug(&[hole], &rims, &[], &[top], &[], 1e-9), None);
    }

    /// An underside that reaches inside the wall (the step of a counterbore down to a narrower
    /// bore) is no end the plug can close against.
    #[test]
    fn an_end_reaching_inside_the_wall_gives_no_plug() {
        let (cone, rims, walls) = hole_chamfer();
        let end = [underside(true)];
        let bore = [Vec3::new(2.9, 0.0, 0.0)];
        assert_eq!(plug(&[cone], &rims, &walls, &end, &bore, 1e-9), None);
        let outside = [Vec3::new(20.0, 0.0, 0.0)];
        assert!(plug(&[cone], &rims, &walls, &end, &outside, 1e-9).is_some());
    }

    /// Shapes that are not a hole's wall under its chamfer give no plug.
    #[test]
    fn other_shapes_give_no_plug() {
        let (cone, rims, walls) = hole_chamfer();
        let end = [underside(true)];
        // a pin's chamfer (convex)
        assert_eq!(
            plug(
                &[Cone {
                    convex: true,
                    ..cone
                }],
                &rims,
                &walls,
                &end,
                &[],
                1e-9
            ),
            None
        );
        // a wall off the axis, or of another radius
        let off = [Cylinder {
            o: Vec3::new(0.5, 0.0, 0.0),
            ..walls[0]
        }];
        assert_eq!(plug(&[cone], &rims, &off, &end, &[], 1e-9), None);
        let wide = [Cylinder { r: 3.5, ..walls[0] }];
        assert_eq!(plug(&[cone], &rims, &wide, &end, &[], 1e-9), None);
        // a rim point off the circle
        assert_eq!(
            plug(
                &[cone],
                &[Vec3::new(3.2, 0.0, 4.0)],
                &walls,
                &end,
                &[],
                1e-9
            ),
            None
        );
        // an end plane leaning, or past the rim away from the apex
        let lean = EndPlane {
            n: Vec3::new(0.0, 0.6, -0.8),
            ..end[0]
        };
        assert_eq!(plug(&[cone], &rims, &walls, &[lean], &[], 1e-9), None);
        let above = EndPlane {
            n: Z,
            d: 6.0,
            kept: true,
        };
        assert_eq!(plug(&[cone], &rims, &walls, &[above], &[], 1e-9), None);
        // a second face beside the rim on another cone
        let other = Cone { half: 0.5, ..cone };
        assert_eq!(plug(&[cone, other], &rims, &walls, &end, &[], 1e-9), None);
        // no walls, no ends, or no tolerance
        assert_eq!(plug(&[cone], &rims, &[], &end, &[], 1e-9), None);
        assert_eq!(plug(&[cone], &rims, &walls, &[], &[], 1e-9), None);
        assert_eq!(plug(&[cone], &rims, &walls, &end, &[], f64::NAN), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
