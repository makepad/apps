

    /// A heavy rational end span (weights 1, 1, 0.01: a hyperbolic arc) whose end runs along the
    /// slide: carried on past its end, its weights turn round, so no such curve is given; any
    /// curve that is given has every weight positive.
    #[test]
    fn a_heavy_rational_wall_curve_is_not_carried_on_through_a_weight() {
        let curve = Curve::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![
                [0.0, 0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0, 1.0],
                [0.02, 0.0002, 0.0, 0.01],
            ],
        };
        let carried = slide_wall_curve([1.0, 0.0, 0.0], &curve, [0.0, 1.0]);
        match carried {
            None => {}
            Some(Curve::RationalSpline { homogeneous, .. }) => {
                assert!(homogeneous.iter().all(|h| h[3] > 0.0), "{homogeneous:?}");
            }
            Some(other) => panic!("not a rational spline: {other:?}"),
        }
    }

    use super::*;

    /// The rim of a cylinder of radius 3 lying along x, its end 10 from the z axis, turned about
    /// it: each point of the rim is √(100 + 9) from the origin. A quarter or a half of the rim from
    /// its top (where it runs along the turn) sweeps that sphere; one whose circle's axis misses
    /// the turn's does not get one.
    #[test]
    fn a_rim_turned_about_a_crossing_axis_sweeps_a_sphere() {
        let motion = Motion::Turn {
            point: [0.0; 3],
            axis: [0.0, 0.0, 1.0],
            angle: 2.0,
        };
        let rim = |y: f64| Curve::Circle {
            frame: Frame {
                origin: [10.0, y, 0.0],
                x_axis: [0.0, 1.0, 0.0],
                y_axis: [0.0, 0.0, 1.0],
            },
            radius: 3.0,
        };
        // the quarter from (10, y, 3) to (10, y + 3, 0), and the half from the bottom to the top
        let half = core::f64::consts::FRAC_1_SQRT_2;
        let quarter = |y: f64| Curve::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![
                [10.0, y, 3.0, 1.0],
                [10.0 * half, (y + 3.0) * half, 3.0 * half, half],
                [10.0, y + 3.0, 0.0, 1.0],
            ],
        };
        let over = Curve::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0],
            homogeneous: vec![
                [10.0, 0.0, -3.0, 1.0],
                [10.0 * half, -3.0 * half, -3.0 * half, half],
                [10.0, -3.0, 0.0, 1.0],
                [10.0 * half, -3.0 * half, 3.0 * half, half],
                [10.0, 0.0, 3.0, 1.0],
            ],
        };
        let at_wall = |surface: &Surface, uv: [f64; 2]| {
            let eval = crate::eval::SurfaceEval::new(surface).unwrap();
            let (p, su, sv) = eval.derivs(uv[0], uv[1]).unwrap();
            let n = cross([su.x, su.y, su.z], [sv.x, sv.y, sv.z]);
            ([p.x, p.y, p.z], n)
        };
        // the quarter, and the half that rises from the bottom to the top
        for (arc, to) in [(quarter(0.0), 1.0), (over, 2.0)] {
            let own = wall(&motion, &arc, [0.0, to], 0.0).unwrap();
            let made = sphere_wall(&motion, &rim(0.0), &arc, [0.0, to])
                .unwrap()
                .unwrap();
            // everywhere on the sphere, and never folded
            for uv in grid(made.domain) {
                let (p, n) = at_wall(&made.surface, uv);
                assert!((dot(p, p) - 109.0).abs() < 1e-9, "{p:?}");
                assert!(norm(n) > 1.0, "{uv:?} {n:?}");
            }
            // its normal beside the arc's own wall's: both along the radius
            let (p, n) = at_wall(&own, [0.3 * to, 0.5]);
            let (q, m) = at_wall(&made.surface, [0.5, 0.5]);
            assert_eq!((dot(p, n) > 0.0) == (dot(q, m) > 0.0), made.natural);
        }
        // a circle whose axis passes 1 beside the turn's lies on no sphere about it
        assert_eq!(
            sphere_wall(&motion, &rim(1.0), &quarter(1.0), [0.0, 1.0]).unwrap(),
            None
        );
        // wherever along it the turn's axis is given: a tenth beside is still beside, and one that
        // meets it still sweeps the sphere
        for z in [0.0, 1e3, -1e12] {
            let far = Motion::Turn {
                point: [0.0, 0.0, z],
                axis: [0.0, 0.0, 1.0],
                angle: 2.0,
            };
            assert_eq!(
                sphere_wall(&far, &rim(0.1), &quarter(0.1), [0.0, 1.0]).unwrap(),
                None,
                "{z}"
            );
            let made = sphere_wall(&far, &rim(0.0), &quarter(0.0), [0.0, 1.0])
                .unwrap()
                .unwrap();
            for uv in grid(made.domain) {
                let (p, _) = at_wall(&made.surface, uv);
                assert!((dot(p, p) - 109.0).abs() < 1e-9, "{z}: {p:?}");
            }
        }
        // a slide sweeps no sphere
        let slide = Motion::Slide {
            by: [0.0, 1.0, 0.0],
        };
        assert_eq!(
            sphere_wall(&slide, &rim(0.0), &quarter(0.0), [0.0, 1.0]).unwrap(),
            None
        );
    }

    /// The seam's direction is the corner's, square to the axis, whatever its weight and height.
    #[test]
    fn a_torus_frame_starts_at_its_forms_corner() {
        let [with, against] =
            torus_frames_from_seam([1.0, 2.0, 3.0], [0.0, 0.0, 2.0], [0.5, 2.5, 2.0, 0.5]).unwrap();
        // the corner is (1, 5, 4): along y from the centre
        assert_eq!(with.x_axis, [0.0, 1.0, 0.0]);
        assert_eq!(with.y_axis, [-1.0, 0.0, 0.0]);
        assert_eq!(against.x_axis, with.x_axis);
        assert_eq!(against.y_axis, [1.0, 0.0, 0.0]);
        // on the axis there is no direction
        assert!(torus_frames_from_seam([0.0; 3], [0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]).is_none());
    }

    /// A turn's or a screw's end matrix is a rotation to rounding however far its axis is, and
    /// moves a point where the motion does.
    #[test]
    fn an_end_matrix_far_from_its_axis_is_a_rotation() {
        let axis = unit([0.48, -0.6, 0.64]).unwrap();
        for (point, axis) in [
            ([0.0, 29.4, 0.0], [0.0, 0.0, 1.0]),
            ([-1300.0, 2100.0, 40_000.0], axis),
        ] {
            for k in 1..60_u8 {
                let angle = 0.1 * f64::from(k);
                for motion in [
                    Motion::Turn { point, axis, angle },
                    Motion::Screw {
                        point,
                        axis,
                        angle,
                        rise: 7.0,
                    },
                ] {
                    let m = motion.end_matrix();
                    let rows = [0, 1, 2].map(|i| [m[i][0], m[i][1], m[i][2]]);
                    for (i, a) in rows.iter().enumerate() {
                        for (j, b) in rows.iter().enumerate() {
                            let expected = if i == j { 1.0 } else { 0.0 };
                            let off = (dot(*a, *b) - expected).abs();
                            assert!(off <= 8.0 * f64::EPSILON, "{motion:?}: {i} {j} {off:e}");
                        }
                    }
                    let p = [3.0, -5.0, 11.0];
                    let to = motion.at(p, 1.0);
                    for c in 0..3 {
                        let q = m[3][c] + (0..3).map(|i| p[i] * m[i][c]).sum::<f64>();
                        assert!(
                            (q - to[c]).abs() <= 1e-15 * 60_000.0,
                            "{motion:?}: {q} {to:?}"
                        );
                    }
                }
            }
        }
    }

    /// The outline's pieces linked by their corners and, where it leaves the reach, by turns along
    /// the reach's edge.
    #[test]
    fn a_shadow_links_by_its_corners_and_its_turns_along_the_reach() {
        let piece = |first: f64, last: f64, from: Option<u32>, to: Option<u32>| ShadowEnds {
            first,
            last,
            from,
            to,
        };
        let bar = [
            piece(1.0, 1.1, None, Some(7)),
            piece(-0.9, -1.0, None, None),
            piece(1.1, 1.0, Some(7), None),
        ];
        // the second leaves with nothing below it to go on with
        assert_eq!(link_shadow_pieces(&bar), None);
        let bar = [
            piece(-1.0, 0.0, None, Some(7)),
            piece(0.0, 1.0, Some(7), None),
        ];
        assert_eq!(link_shadow_pieces(&bar), Some(vec![vec![0, 1]]));
        // two that leave above one that comes back: which goes on with it is not known
        let nested = [piece(-1.0, 2.0, None, None), piece(-2.0, 1.0, None, None)];
        assert_eq!(link_shadow_pieces(&nested), None);
        // corners a hair apart are told apart
        let near = [
            piece(0.0, 1e-9, Some(1), Some(2)),
            piece(1e-9, 0.0, Some(3), Some(1)),
        ];
        assert_eq!(link_shadow_pieces(&near), None);
    }

    /// Which faces of a torus face nowhere toward its axis, by its own angles: a round (the
    /// outer half, the solid inside the tube) and a fillet (the inner half, the solid outside it),
    /// not the other way about, nor a face that crosses from one half to the other or is the
    /// whole torus.
    #[test]
    fn a_torus_with_a_hole_faces_its_axis() {
        use core::f64::consts::{FRAC_PI_2, PI};
        let z = [0.0, 0.0, 1.0];
        let off = |v: [f64; 2], w: f64, sense: f64| {
            let torus = Surface::Torus {
                frame: Frame {
                    origin: [0.0; 3],
                    x_axis: [1.0, 0.0, 0.0],
                    y_axis: [0.0, 1.0, 0.0],
                },
                major_radius: 3.0,
                minor_radius: 1.0,
                tube_start: 0.0,
            };
            let own = [det::cos(w), 0.0, det::sin(w)];
            let at = add([3.0, 0.0, 0.0], own);
            faces_off_axis(
                &torus,
                None,
                [[0.0, 2.0 * PI], v],
                at,
                mul(own, sense),
                [0.0; 3],
                z,
                1e-6,
            )
        };
        assert!(off([0.0, FRAC_PI_2], 0.5, 1.0) && off([-FRAC_PI_2, FRAC_PI_2], 0.5, 1.0));
        assert!(off([FRAC_PI_2, PI], 2.0, -1.0) && off([FRAC_PI_2, 3.0 * FRAC_PI_2], 3.0, -1.0));
        assert!(!off([0.0, FRAC_PI_2], 0.5, -1.0) && !off([FRAC_PI_2, PI], 2.0, 1.0));
        assert!(!off([0.0, 2.0], 0.5, 1.0) && !off([0.0, 2.0 * PI], 0.5, 1.0));
        // a tube of radius 1 run d past its half leaves a pit 1 - cos d deep: 5e-7 at d = 1e-3,
        // within 1e-6; 2e-6 at d = 2e-3, past it
        assert!(off([-FRAC_PI_2 - 1e-3, 0.0], -0.5, 1.0));
        assert!(!off([-FRAC_PI_2 - 2e-3, 0.0], -0.5, 1.0));
    }

    /// A degree-1 spline from (0, 0, 0) to (0, 0, 4) between two planes turns between them as the
    /// line does (a lofted bar's edges are such splines); a spline whose middle point stands off
    /// that line, or one that runs back along it, is no line.
    #[test]
    fn a_straight_spline_turns_its_faces_as_its_line_does() {
        let plane = |u: V, v: V| Surface::Plane {
            origin: [0.0; 3],
            u_axis: u,
            v_axis: v,
        };
        let (a, b) = (
            plane([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            plane([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        );
        let spline = |points: Vec<V>| Curve::Spline {
            knots: vec![0.0, 0.0, 0.5, 1.0, 1.0],
            points,
        };
        let straight = spline(vec![[0.0; 3], [0.0, 0.0, 2.0], [0.0, 0.0, 4.0]]);
        assert!(edge_turn_constant(&straight, [&a, &b]));
        let bent = spline(vec![[0.0; 3], [0.1, 0.0, 2.0], [0.0, 0.0, 4.0]]);
        assert!(!edge_turn_constant(&bent, [&a, &b]));
        let back = spline(vec![[0.0; 3], [0.0, 0.0, 5.0], [0.0, 0.0, 4.0]]);
        assert!(!edge_turn_constant(&back, [&a, &b]));
    }

    fn close(a: V, b: V) -> bool {
        norm(sub(a, b)) <= 1e-12 * (1.0 + norm(a))
    }

    #[test]
    fn a_turn_moves_a_point_round_its_axis() {
        let m = Motion::Turn {
            point: [1.0, 0.0, 0.0],
            axis: [0.0, 0.0, 2.0],
            angle: core::f64::consts::FRAC_PI_2,
        }
        .checked()
        .unwrap();
        assert!(close(m.at([2.0, 0.0, 3.0], 1.0), [1.0, 1.0, 3.0]));
    }

    #[test]
    fn whole_turns_and_still_motions_are_refused() {
        let turn = |angle| Motion::Turn {
            point: [0.0; 3],
            axis: [0.0, 0.0, 1.0],
            angle,
        };
        assert_eq!(turn(7.0).checked(), Err(Refusal::WholeTurn));
        assert_eq!(turn(0.0).checked(), Err(Refusal::Motion));
        assert_eq!(
            Motion::Slide { by: [0.0; 3] }.checked(),
            Err(Refusal::Motion)
        );
    }

    #[test]
    fn a_cylinder_slid_along_its_axis_moves_along_itself() {
        let frame = Frame {
            origin: [0.0; 3],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        };
        let s = Surface::Cylinder { frame, radius: 2.0 };
        let m = Motion::Slide {
            by: [0.0, 0.0, 5.0],
        };
        let reach = Reach {
            points: &[[0.0; 3]],
            bulge: 2.0,
        };
        assert_eq!(characteristic(&s, &m, reach), Ok(Characteristic::Along));
    }

    #[test]
    fn a_skew_turn_of_a_cylinder_is_refused() {
        let frame = Frame {
            origin: [0.0, 3.0, 0.0],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        };
        let s = Surface::Cylinder { frame, radius: 1.0 };
        let m = Motion::Turn {
            point: [0.0; 3],
            axis: [1.0, 0.0, 0.0],
            angle: 1.0,
        };
        let reach = Reach {
            points: &[[0.0; 3]],
            bulge: 2.0,
        };
        assert_eq!(characteristic(&s, &m, reach), Err(Refusal::SkewAxes));
    }

    /// The arc's net lies on the path: its middle evaluates onto the circle.
    #[test]
    fn a_path_runs_round_the_circle() {
        let m = Motion::Turn {
            point: [0.0; 3],
            axis: [0.0, 0.0, 1.0],
            angle: 3.0,
        };
        let Ok(Curve::RationalSpline { knots, homogeneous }) =
            path(&m, [2.0, 0.0, 1.0], 1e-9, 1e-9)
        else {
            panic!("no arc")
        };
        assert_eq!(knots.first(), Some(&0.0));
        assert_eq!(knots.last(), Some(&1.0));
        let last = homogeneous.last().unwrap();
        assert!(close(
            [last[0], last[1], last[2]],
            turn([0.0; 3], [0.0, 0.0, 1.0], 3.0, [2.0, 0.0, 1.0])
        ));
    }

    /// A screw's path ends where the motion puts the point, and its middle keeps the point's
    /// distance from the axis.
    #[test]
    fn a_screw_path_ends_where_the_motion_does() {
        let m = Motion::Screw {
            point: [0.0; 3],
            axis: [0.0, 0.0, 1.0],
            angle: 9.0,
            rise: 5.0,
        }
        .checked()
        .unwrap();
        let p = [3.0, 1.0, 2.0];
        let Ok(Curve::RationalSpline { homogeneous, .. }) = path(&m, p, 1e-9, 1e-7) else {
            panic!("no path")
        };
        let last = homogeneous.last().unwrap();
        assert!(close([last[0], last[1], last[2]], m.at(p, 1.0)));
        assert!(homogeneous.len() > 13, "{} points", homogeneous.len());
    }

    /// A quarter circle continued past its ends stays on the circle and keeps its own
    /// parameter inside; a screwed circle's edge at the seam runs along the turn and a radial
    /// line does not.
    #[test]
    fn a_continued_arc_stays_on_its_circle() {
        let w = core::f64::consts::FRAC_1_SQRT_2;
        let arc = Curve::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![
                [2.0, 0.0, 0.0, 1.0],
                [2.0 * w, 2.0 * w, 0.0, w],
                [0.0, 2.0, 0.0, 1.0],
            ],
        };
        let long = continued(&arc, [0.0, 1.0]).unwrap();
        let (short, longer) = (
            crate::eval::CurveEval::new(&arc).unwrap(),
            crate::eval::CurveEval::new(&long).unwrap(),
        );
        for t in [-0.05, -0.02, 0.0, 0.3, 0.5, 1.0, 1.03, 1.05] {
            let p = longer.point(t).unwrap();
            assert!(
                ((p.x * p.x + p.y * p.y).sqrt() - 2.0).abs() < 1e-12,
                "{t}: {p:?}"
            );
            if (0.0..=1.0).contains(&t) {
                let q = short.point(t).unwrap();
                assert!((p - q).length() < 1e-12, "{t}");
            }
        }
        let screw = Motion::Screw {
            point: [2.0, 0.0, 0.0],
            axis: [0.0, 0.0, 1.0],
            angle: 1.0,
            rise: 0.01,
        };
        // about (2, 0, 0) the arc's ends move square to the radius from there, not along the
        // arc; about the arc's own centre they move along it
        assert!(!runs_along_at_an_end(&screw, &arc, [0.0, 1.0]));
        let about_centre = Motion::Screw {
            point: [0.0; 3],
            axis: [0.0, 0.0, 1.0],
            angle: 1.0,
            rise: 0.01,
        };
        assert!(runs_along_at_an_end(&about_centre, &arc, [0.0, 1.0]));
    }

    /// A curve that runs along the motion but cannot be continued (its continuation would take
    /// a weight below zero) keeps its own curve for the wall: the continuation never adds a
    /// refusal.
    #[test]
    fn a_curve_that_cannot_be_continued_is_kept_as_it_is() {
        // a rational quadratic from (0, 2, 0) along +x with a heavy middle weight: its weight
        // function 1 - 2u(1 - u)(w - 1) goes below zero just before u = 0
        let heavy = Curve::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![
                [0.0, 2.0, 0.0, 1.0],
                [20.0, 40.0, 0.0, 20.0],
                [2.0, 3.0, 0.0, 1.0],
            ],
        };
        assert_eq!(continued(&heavy, [0.0, 1.0]), Err(Refusal::CurveKind));
        // a turn about z moves (0, 2, 0) along -x: the curve runs along the motion there
        let turn = Motion::Screw {
            point: [0.0; 3],
            axis: [0.0, 0.0, 1.0],
            angle: 1.0,
            rise: 0.01,
        };
        assert!(runs_along_at_an_end(&turn, &heavy, [0.0, 1.0]));
        assert_eq!(wall_carrier(&turn, &heavy, [0.0, 1.0]), heavy);
        // a clamped arc about the turn's own centre is continued
        let w = core::f64::consts::FRAC_1_SQRT_2;
        let arc = Curve::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![
                [2.0, 0.0, 0.0, 1.0],
                [2.0 * w, 2.0 * w, 0.0, w],
                [0.0, 2.0, 0.0, 1.0],
            ],
        };
        assert_eq!(
            wall_carrier(&turn, &arc, [0.0, 1.0]),
            continued(&arc, [0.0, 1.0]).unwrap()
        );
    }

    /// A plane along the axis screwed: its characteristic plane is the turn's, moved off the
    /// axis by the lead; a cone off the screw's axis is refused.
    #[test]
    fn a_screw_cuts_a_plane_and_refuses_an_offset_cone() {
        let m = Motion::Screw {
            point: [0.0; 3],
            axis: [0.0, 0.0, 1.0],
            angle: 1.0,
            rise: 2.0,
        };
        let reach = Reach {
            points: &[[0.0; 3]],
            bulge: 1.0,
        };
        // the plane x + z = 0: n · v = (n × a) · x + 2 n · a = 0, n × a = (0, -1, 0)/√2
        let plane = Surface::Plane {
            origin: [0.0; 3],
            u_axis: [0.0, 1.0, 0.0],
            v_axis: [1.0, 0.0, -1.0],
        };
        let Ok(Characteristic::Cut(tools)) = characteristic(&plane, &m, reach) else {
            panic!("no cut")
        };
        let Some((Surface::Plane { origin, .. }, _)) = tools.first() else {
            panic!("no plane")
        };
        // -y · √2/2 ... : y = 2 (n · a) / |n × a| · ... the tool passes through y = ±2
        assert!((origin[1].abs() - 2.0).abs() < 1e-12, "{origin:?}");
        let cone = Surface::Cone {
            frame: Frame {
                origin: [5.0, 0.0, 0.0],
                x_axis: [1.0, 0.0, 0.0],
                y_axis: [0.0, 1.0, 0.0],
            },
            radius_at_origin: 1.0,
            half_angle: 0.3,
        };
        assert_eq!(characteristic(&cone, &m, reach), Err(Refusal::ScrewOffAxis));
    }

    /// A box's top edge along +x, the top (normal +z) its first face and the +y side (normal +y)
    /// its second: the top's boundary, seen from above, runs round it along -x, so with the
    /// derivative +x it runs against it. Convex either way round; with the side facing -y (a
    /// floor meeting the wall beyond it) concave; a floor whose neighbour is tangent to it
    /// (normals equal) tangent, which `edge_convex` takes as convex; a derivative of zero has no
    /// sense.
    #[test]
    fn an_edge_sense_is_convex_concave_or_tangent() {
        let (top, side, x) = ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]);
        let back = [-1.0, 0.0, 0.0];
        assert_eq!(
            edge_sense(top, side, x, false, [0.0; 2]),
            Some(EdgeSense::Convex)
        );
        assert_eq!(
            edge_sense(top, side, back, true, [0.0; 2]),
            Some(EdgeSense::Convex)
        );
        let wall = [0.0, -1.0, 0.0];
        assert_eq!(
            edge_sense(top, wall, x, false, [0.0; 2]),
            Some(EdgeSense::Concave)
        );
        assert_eq!(
            edge_sense(top, top, x, false, [0.0; 2]),
            Some(EdgeSense::Tangent)
        );
        assert!(edge_convex(top, top, x, false));
        assert!(!edge_convex(top, wall, x, false));
        // a turn of 1e-6 within normals known to 1e-6 each is tangent, and convex when exact
        let tilted = [0.0, 1e-6, 1.0];
        assert_eq!(
            edge_sense(top, tilted, x, false, [1e-6; 2]),
            Some(EdgeSense::Tangent)
        );
        assert_eq!(
            edge_sense(top, tilted, x, false, [0.0; 2]),
            Some(EdgeSense::Convex)
        );
        assert_eq!(edge_sense(top, side, [0.0; 3], false, [0.0; 2]), None);
        assert!(!edge_convex(top, side, [0.0; 3], false));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
