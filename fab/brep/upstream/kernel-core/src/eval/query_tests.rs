
    use super::{
        enclosing_box, ray_crossings, ray_reaches_box, ray_surface, Face, Hom, Query, Record,
    };
    use crate::eval::{Frame, Surface};
    use crate::math::{Vec2, Vec3};

    /// `n` walls standing on a zigzag along x (pitch 1, 1 deep), 10 high and leaning 0.3 along y at
    /// one top corner, so none is flat; every second one is used against its natural normal. With
    /// each wall's middle and the way the zigzag runs there.
    fn zigzag_walls(n: usize) -> (Query, Vec<(Vec3, Vec3)>) {
        let at = |i: usize| (i as f64, (i % 2) as f64);
        let side = |from: [f64; 2], to: [f64; 2]| super::Use {
            edge: 0,
            forward: true,
            pcurve: super::Curve2::Spline {
                knots: vec![0., 0., 1., 1.],
                points: vec![from, to],
            },
        };
        let mut faces = Vec::new();
        let mut middles = Vec::new();
        for i in 0..n {
            let ((x0, y0), (x1, y1)) = (at(i), at(i + 1));
            faces.push(Face {
                deviation: Some(0.0),
                parameters: Some(Surface::Spline {
                    u_knots: vec![0., 0., 1., 1.],
                    v_knots: vec![0., 0., 1., 1.],
                    points: vec![
                        vec![[x0, y0, 0.], [x0, y0, 10.]],
                        vec![[x1, y1, 0.], [x1, y1 + 0.3, 10.]],
                    ],
                }),
                surface: None,
                domain: [[0., 1.], [0., 1.]],
                forward: Some(i % 2 == 0),
                loops: vec![super::Loop::Edges(vec![
                    side([0., 0.], [1., 0.]),
                    side([1., 0.], [1., 1.]),
                    side([1., 1.], [0., 1.]),
                    side([0., 1.], [0., 0.]),
                ])],
            });
            // The mean of the four corners: a bilinear wall's point at (1/2, 1/2).
            let middle = Vec3::new(0.5 * (x0 + x1), 0.5 * (y0 + y1) + 0.075, 5.);
            middles.push((middle, Vec3::new(x1 - x0, y1 - y0, 0.)));
        }
        let edges = vec![super::Edge {
            curve: None,
            interval: [0., 1.],
            faces: Vec::new(),
        }];
        (Query::new(Record { edges, faces }), middles)
    }

    /// Which walls face against the curve they stand on is read with work in step with the number
    /// of walls: a wall's middle is near the boxes of that wall and at most its two neighbours, so
    /// `n` middles are projected onto at most 3 n walls, not n². Every second wall is turned, and
    /// those are the ones found.
    #[test]
    fn faces_against_many_walls_projects_onto_the_walls_near_each_sample() {
        for n in [40, 80] {
            let (q, middles) = zigzag_walls(n);
            let against = q.faces_against(Vec3::Z, &middles, 1e-6);
            assert_eq!(against, (1..n).step_by(2).collect::<Vec<_>>());
            let projected = q.projected.get();
            assert!((n..=3 * n).contains(&projected), "{n} walls: {projected}");
        }
    }

    /// Far from the origin the box of a weighted wall and the wall's evaluated points round apart: at
    /// 1e10 mm a unit in the last place is 2e-6 mm. A face that holds a point near the tolerance is
    /// still found there.
    #[test]
    fn a_face_far_from_the_origin_is_found_at_every_point_it_holds() {
        let accept = 4e-6;
        let (near, _) = zigzag_walls(1);
        let mut held = 0;
        for i in 0..40 {
            let x = 1e10 + 0.37 * f64::from(i);
            let row = |y: f64, w: f64| vec![[x * w, y * w, 0., w], [x * w, y * w, 10. * w, w]];
            let mut record = near.record().clone();
            record.faces[0].parameters = Some(Surface::RationalSpline {
                u_knots: vec![0., 0., 1., 1.],
                v_knots: vec![0., 0., 1., 1.],
                homogeneous: vec![row(0., 0.7), row(1., 1.3)],
            });
            let q = Query::new(record);
            for uv in [[0.3, 0.4], [0.5, 0.5], [0.8, 0.7]] {
                let on = q.face_point(0, uv).unwrap();
                for off in [-1., -0.9, -0.5, 0., 0.5, 0.9, 1.] {
                    let p = on + Vec3::X * (off * accept);
                    if q.face_contains(0, p, accept) {
                        held += 1;
                        assert_eq!(q.faces_at(p, accept).len(), 1, "x {x} uv {uv:?} off {off}");
                    }
                }
            }
        }
        assert!(held > 400, "{held}");
    }

    /// The faces found at a point are those that hold it when every face is asked, with the point
    /// on a wall, off it by less than the tolerance, off it by more, and far away. The last wall
    /// stands in the plane y = 0 with a box of no thickness: only the tolerance decides there.
    #[test]
    fn faces_at_a_point_are_those_that_hold_it_when_every_face_is_asked() {
        let (q, middles) = zigzag_walls(9);
        let mut record = q.record().clone();
        let mut flat = record.faces[0].clone();
        flat.parameters = Some(Surface::Spline {
            u_knots: vec![0., 0., 1., 1.],
            v_knots: vec![0., 0., 1., 1.],
            points: vec![
                vec![[20., 0., 0.], [20., 0., 10.]],
                vec![[21., 0., 0.], [21., 0., 10.]],
            ],
        });
        record.faces.push(flat);
        let q = Query::new(record);
        let accept = 1e-3;
        let on = Vec3::new(20.5, 0., 5.);
        for off in [0., 0.9 * accept, -0.9 * accept] {
            let found = q.faces_at(on + Vec3::Y * off, accept);
            assert_eq!(found.iter().map(|x| x.1).collect::<Vec<_>>(), [9], "{off}");
        }
        for off in [1.1 * accept, -1.1 * accept, 50.] {
            assert_eq!(q.faces_at(on + Vec3::Y * off, accept), [], "{off}");
        }
        for (middle, _) in middles {
            for off in [0., 0.5 * accept, 3. * accept, 0.2] {
                let p = middle + Vec3::Y * off;
                let mut found: Vec<usize> = q.faces_at(p, accept).iter().map(|x| x.1).collect();
                found.sort_unstable();
                let asked: Vec<usize> = (0..q.record().faces.len())
                    .filter(|f| q.face_contains(*f, p, accept))
                    .collect();
                assert_eq!(found, asked, "{p:?}");
            }
        }
    }

    /// A ball patch lies on its sphere, so a ray meets it where it meets the sphere: from
    /// (−5, 2, 3) along x, the sphere of radius 2 about (1, 2, 3) is met 6 ∓ 2 along, at 4 and 8
    /// (s² − 12 s + 32 = 0). A torus is not met exactly yet: no answer, rather than none met.
    #[test]
    fn a_ray_meets_a_ball_patch_on_its_sphere_and_refuses_a_torus() {
        let ball = Surface::BallPatch {
            center: [1., 2., 3.],
            radius: 2.,
        };
        let mut met = ray_surface(&ball, Vec3::new(-5., 2., 3.), Vec3::X).unwrap_or_default();
        met.sort_by(f64::total_cmp);
        assert_eq!(met, vec![4., 8.]);
        let frame = Frame {
            origin: [0.; 3],
            x_axis: [1., 0., 0.],
            y_axis: [0., 1., 0.],
        };
        let torus = Surface::Torus {
            frame,
            major_radius: 5.,
            minor_radius: 1.,
            tube_start: 0.,
        };
        assert_eq!(ray_surface(&torus, Vec3::new(-10., 0., 0.), Vec3::X), None);
    }

    /// A trim piece of a degree no profile segment holds (a line elevated to degree 14, as a fold's
    /// pcurves come) is read on the piece itself: the line from (0, 0) to (2, 2) crosses y = 1 at
    /// x = 1, so the ray along +x from (0.5, 1) crosses it once and the one from (1.5, 1) not at all;
    /// from (1, 1), on the piece, the halvings never settle. The same line with weights 1, 2, 1 ... (a
    /// rational piece) is the same line, read the same way.
    #[test]
    fn a_trim_piece_past_degree_nine_is_read_on_itself() {
        let line = |w: &dyn Fn(usize) -> f64| -> Vec<Hom> {
            (0..=14)
                .map(|i| {
                    let (s, w) = (i as f64 / 14.0, w(i));
                    [2.0 * s * w, 2.0 * s * w, 0.0, w]
                })
                .collect()
        };
        for ctrl in [
            line(&|_| 1.0),
            line(&|i| if i % 2 == 0 { 1.0 } else { 2.0 }),
        ] {
            assert_eq!(ray_crossings(&ctrl, Vec2::new(0.5, 1.0)), Some(1));
            assert_eq!(ray_crossings(&ctrl, Vec2::new(1.5, 1.0)), Some(0));
            assert_eq!(ray_crossings(&ctrl, Vec2::new(0.5, 3.0)), Some(0));
            assert_eq!(ray_crossings(&ctrl, Vec2::new(1.0, 1.0)), None);
        }
    }

    /// A spline's box is its control points', a NURBS surface's its points dropped from their
    /// weights (none when a weight is not positive), a torus's the cube round its sphere of
    /// radius R + r; a ray passing clear of the box reaches no point of it, and one into it may.
    #[test]
    fn a_ray_passing_clear_of_a_freeform_surfaces_box_cannot_meet_it() {
        let spline = Surface::Spline {
            u_knots: vec![0., 0., 1., 1.],
            v_knots: vec![0., 0., 1., 1.],
            points: vec![
                vec![[0., 0., 0.], [0., 2., 1.]],
                vec![[3., 0., -1.], [3., 2., 4.]],
            ],
        };
        let (lo, hi) = enclosing_box(&spline).unwrap();
        assert_eq!((lo, hi), (Vec3::new(0., 0., -1.), Vec3::new(3., 2., 4.)));
        // Above it along x, beside it along z, and behind the ray's start: clear.
        assert!(!ray_reaches_box(
            Vec3::new(-5., 1., 9.),
            Vec3::X,
            lo,
            hi,
            1e-9,
            f64::INFINITY
        ));
        assert!(!ray_reaches_box(
            Vec3::new(1., 7., -5.),
            Vec3::Z,
            lo,
            hi,
            1e-9,
            f64::INFINITY
        ));
        assert!(!ray_reaches_box(
            Vec3::new(9., 1., 1.),
            Vec3::X,
            lo,
            hi,
            1e-9,
            f64::INFINITY
        ));
        // Through it, from inside it, and along one of its faces: may meet.
        assert!(ray_reaches_box(
            Vec3::new(-5., 1., 1.),
            Vec3::X,
            lo,
            hi,
            1e-9,
            f64::INFINITY
        ));
        assert!(ray_reaches_box(
            Vec3::new(1., 1., 1.),
            Vec3::Z,
            lo,
            hi,
            1e-9,
            f64::INFINITY
        ));
        assert!(ray_reaches_box(
            Vec3::new(-5., 2., 4.),
            Vec3::X,
            lo,
            hi,
            1e-9,
            f64::INFINITY
        ));
        let d = Vec3::new(1., 1., 0.) * (0.5_f64).sqrt();
        assert!(ray_reaches_box(
            Vec3::new(-1., -1., 0.),
            d,
            lo,
            hi,
            1e-9,
            f64::INFINITY
        ));
        // Through it, but stopping short of it: clear.
        assert!(!ray_reaches_box(
            Vec3::new(-5., 1., 1.),
            Vec3::X,
            lo,
            hi,
            1e-9,
            4.0
        ));
        assert!(ray_reaches_box(
            Vec3::new(-5., 1., 1.),
            Vec3::X,
            lo,
            hi,
            1e-9,
            5.5
        ));
        let weighted = Surface::RationalSpline {
            u_knots: vec![0., 0., 1., 1.],
            v_knots: vec![0., 0., 1., 1.],
            homogeneous: vec![
                vec![[0., 0., 0., 1.], [0., 4., 2., 2.]],
                vec![[6., 0., 0., 2.], [3., 2., 1., 1.]],
            ],
        };
        assert_eq!(
            enclosing_box(&weighted),
            Some((Vec3::new(0., 0., 0.), Vec3::new(3., 2., 1.)))
        );
        let unweighted = Surface::RationalSpline {
            u_knots: vec![0., 0., 1., 1.],
            v_knots: vec![0., 0., 1., 1.],
            homogeneous: vec![
                vec![[0., 0., 0., 1.], [0., 4., 2., 0.]],
                vec![[6., 0., 0., 2.], [3., 2., 1., 1.]],
            ],
        };
        assert_eq!(enclosing_box(&unweighted), None);
        // A weight that is no finite number (its point would read as the origin) gives no box.
        for bad in [f64::INFINITY, f64::NAN] {
            let malformed = Surface::RationalSpline {
                u_knots: vec![0., 0., 1., 1.],
                v_knots: vec![0., 0., 1., 1.],
                homogeneous: vec![
                    vec![[0., 0., 0., 1.], [0., 4., 2., bad]],
                    vec![[6., 0., 0., 2.], [3., 2., 1., 1.]],
                ],
            };
            assert_eq!(enclosing_box(&malformed), None, "{bad}");
        }
        let torus = Surface::Torus {
            frame: Frame {
                origin: [1., 2., 3.],
                x_axis: [1., 0., 0.],
                y_axis: [0., 0., 1.],
            },
            major_radius: 5.,
            minor_radius: 1.,
            tube_start: 0.,
        };
        assert_eq!(
            enclosing_box(&torus),
            Some((Vec3::new(-5., -4., -3.), Vec3::new(7., 8., 9.)))
        );
    }

    #[test]
    fn an_unreadable_face_only_affects_rays_that_reach_its_parameter_net() {
        // The unknown patch is in [10,11] x [0,1] with z in [1,2]. It cannot block
        // the wall segment at x=0, but must remain unknown at x=10.5.
        let q = Query::new(Record {
            edges: Vec::new(),
            faces: vec![Face {
                deviation: Some(0.0),
                parameters: Some(Surface::Spline {
                    u_knots: vec![0., 0., 1., 1.],
                    v_knots: vec![0., 0., 1., 1.],
                    points: vec![
                        vec![[10., 0., 1.], [10., 1., 1.]],
                        vec![[11., 0., 2.], [11., 1., 2.]],
                    ],
                }),
                surface: None,
                domain: [[0., 1.], [0., 1.]],
                forward: Some(true),
                loops: Vec::new(),
            }],
        });
        // An unreadable definition remains unknown to the general query, even
        // when its net is distant. Only the segment query uses that certificate.
        assert_eq!(
            q.ray_known(Vec3::new(0., 0.5, 0.), Vec3::Z, 1e-9, 4.),
            (Vec::new(), Some(0))
        );
        assert_eq!(q.ray(Vec3::new(0., 0.5, 0.), Vec3::Z, 1e-9, 4.), Err(0));
        assert_eq!(
            q.ray_known_in_segment(Vec3::new(0., 0.5, 0.), Vec3::Z, 1e-9, 4.),
            (Vec::new(), None)
        );
        assert_eq!(
            q.ray_known_in_segment(Vec3::new(10.5, 0.5, 0.), Vec3::Z, 1e-9, 4.),
            (Vec::new(), Some(0))
        );
        assert_eq!(
            q.ray_known_in_segment(Vec3::new(10.5, 0.5, 0.), Vec3::Z, 1e-9, 0.5),
            (Vec::new(), None)
        );
    }

    #[test]
    fn a_faces_deviation_keeps_rays_outside_its_bare_net_untested() {
        let q = Query::new(Record {
            edges: Vec::new(),
            faces: vec![Face {
                deviation: Some(0.0),
                parameters: Some(Surface::Spline {
                    u_knots: vec![0., 0., 1., 1.],
                    v_knots: vec![0., 0., 1., 1.],
                    points: vec![
                        vec![[10., 0., 1.], [10., 1., 1.]],
                        vec![[11., 0., 2.], [11., 1., 2.]],
                    ],
                }),
                surface: None,
                domain: [[0., 1.], [0., 1.]],
                forward: Some(true),
                loops: Vec::new(),
            }],
        });
        // x=9.5 misses [10,11], but lies inside its deviation-1 enclosure.
        for (deviation, untested) in [
            (Some(1.0), Some(0)),
            (Some(0.0), None),
            (None, Some(0)),
            (Some(-1.0), Some(0)),
            (Some(f64::NAN), Some(0)),
            (Some(f64::INFINITY), Some(0)),
        ] {
            let mut record = q.record.clone();
            record.faces[0].deviation = deviation;
            let q = Query::new(record);
            assert_eq!(
                q.ray_known_in_segment(Vec3::new(9.5, 0.5, 0.), Vec3::Z, 1e-9, 4.),
                (Vec::new(), untested),
                "{deviation:?}"
            );
        }
    }

    #[test]
    fn a_flat_parameter_net_does_not_prune_a_named_surface() {
        // This plane's patch is [10,11] x [0,1] at z=1. Its zero z
        // extent must not certify exclusion of the separately named support.
        let q = Query::new(Record {
            edges: Vec::new(),
            faces: vec![Face {
                deviation: Some(0.0),
                parameters: Some(Surface::Spline {
                    u_knots: vec![0., 0., 1., 1.],
                    v_knots: vec![0., 0., 1., 1.],
                    points: vec![
                        vec![[10., 0., 1.], [10., 1., 1.]],
                        vec![[11., 0., 1.], [11., 1., 1.]],
                    ],
                }),
                surface: Some(Surface::Plane {
                    origin: [0., 0., 1.],
                    u_axis: [1., 0., 0.],
                    v_axis: [0., 1., 0.],
                }),
                domain: [[0., 1.], [0., 1.]],
                forward: Some(true),
                loops: Vec::new(),
            }],
        });
        assert_eq!(q.face_box(0), None);
    }

    #[test]
    fn a_ray_meeting_a_faces_plane_off_its_net_misses_it() {
        // A face on the plane z = 1 whose parameter net covers only x = 2 to 3 (y = 0 to 1): the
        // ray up from x = 0 meets the plane, but off the net, so off the face: a definite miss,
        // not an untested face.
        let plane = Surface::Plane {
            origin: [0., 0., 1.],
            u_axis: [1., 0., 0.],
            v_axis: [0., 1., 0.],
        };
        let net = Surface::Spline {
            u_knots: vec![0., 0., 1., 1.],
            v_knots: vec![0., 0., 1., 1.],
            points: vec![
                vec![[2., 0., 1.], [2., 1., 1.]],
                vec![[3., 0., 1.], [3., 1., 1.]],
            ],
        };
        let q = Query::new(Record {
            edges: Vec::new(),
            faces: vec![Face {
                deviation: Some(0.0),
                parameters: Some(net),
                surface: Some(plane),
                domain: [[0., 1.], [0., 1.]],
                forward: Some(true),
                loops: Vec::new(),
            }],
        });
        assert_eq!(
            q.ray_known(Vec3::new(0., 0.5, 0.), Vec3::Z, 1e-9, 2.0),
            (Vec::new(), None)
        );
        assert_eq!(
            q.ray(Vec3::new(0., 0.5, 0.), Vec3::Z, 1e-9, 2.0),
            Ok(Vec::new())
        );
    }

    #[test]
    fn a_ray_meeting_a_faces_plane_off_its_net_but_inside_the_nets_box_leaves_it_untested() {
        // A face on z = 1 whose net is a square turned 45 degrees (corners on the axes at 1), so
        // its box is [-1, 1] by [-1, 1]: the ray up through (0.8, 0.8) meets the plane off the
        // net (the net's search finds no point within accept) but inside its box, which cannot
        // rule a point out. That is no proof of a miss: the face is untested, not passed over.
        let plane = Surface::Plane {
            origin: [0., 0., 1.],
            u_axis: [1., 0., 0.],
            v_axis: [0., 1., 0.],
        };
        let net = Surface::Spline {
            u_knots: vec![0., 0., 1., 1.],
            v_knots: vec![0., 0., 1., 1.],
            points: vec![
                vec![[0., -1., 1.], [-1., 0., 1.]],
                vec![[1., 0., 1.], [0., 1., 1.]],
            ],
        };
        let q = Query::new(Record {
            edges: Vec::new(),
            faces: vec![Face {
                deviation: Some(0.0),
                parameters: Some(net),
                surface: Some(plane),
                domain: [[0., 1.], [0., 1.]],
                forward: Some(true),
                loops: Vec::new(),
            }],
        });
        let o = Vec3::new(0.8, 0.8, 0.);
        assert_eq!(q.ray_known(o, Vec3::Z, 1e-9, 2.0), (Vec::new(), Some(0)));
        assert_eq!(q.ray(o, Vec3::Z, 1e-9, 2.0), Err(0));
        // Outside the box (x = 2), a definite miss.
        assert_eq!(
            q.ray_known(Vec3::new(2., 0., 0.), Vec3::Z, 1e-9, 2.0),
            (Vec::new(), None)
        );
    }

    #[test]
    fn a_ball_face_bounded_by_a_vertex_loop_is_met_where_its_sphere_is() {
        // One face, the whole sphere of radius 2 about the origin, bounded by a vertex loop (a
        // ball cavity as a STEP file gives it): the ray along x from (-5, 0, 0) meets it at 3 and
        // 7, both on the face. With no loops on a plane, nothing says where the face ends: the
        // face is untested.
        let frame = Frame {
            origin: [0., 0., 0.],
            x_axis: [1., 0., 0.],
            y_axis: [0., 1., 0.],
        };
        let ball = Surface::Sphere { frame, radius: 2. };
        let q = Query::new(Record {
            edges: Vec::new(),
            faces: vec![Face {
                deviation: Some(0.0),
                parameters: Some(ball.clone()),
                surface: Some(ball),
                domain: [
                    [0., std::f64::consts::TAU],
                    [-std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2],
                ],
                forward: Some(false),
                loops: vec![super::Loop::Vertex(Some([0., 0., 2.]))],
            }],
        });
        let (hits, untested) = q.ray_known(Vec3::new(-5., 0., 0.), Vec3::X, 1e-9, 10.0);
        assert!(
            untested.is_none() && hits.len() == 2,
            "{hits:?} {untested:?}"
        );
        assert!(
            (hits[0].0 - 3.0).abs() < 1e-9 && (hits[1].0 - 7.0).abs() < 1e-9,
            "{hits:?}"
        );
        let plane = Surface::Plane {
            origin: [0., 0., 1.],
            u_axis: [1., 0., 0.],
            v_axis: [0., 1., 0.],
        };
        let open = Query::new(Record {
            edges: Vec::new(),
            faces: vec![Face {
                deviation: Some(0.0),
                parameters: Some(plane.clone()),
                surface: Some(plane),
                domain: [[-1., 1.], [-1., 1.]],
                forward: Some(true),
                loops: Vec::new(),
            }],
        });
        assert_eq!(
            open.ray_known(Vec3::ZERO, Vec3::Z, 1e-9, 2.0),
            (Vec::new(), Some(0))
        );
    }

    #[test]
    fn a_face_whose_loop_cannot_be_read_is_untested_where_the_ray_meets_it() {
        // The plane z = 1 with readable parameters, bounded by one loop whose pcurve is no
        // curve the kernel can read (a spline with no knots) along an edge with no curve: the
        // ray up from the origin meets the plane well away from any edge, and whether that is
        // inside the loop cannot be said.
        let plane = Surface::Plane {
            origin: [0., 0., 1.],
            u_axis: [1., 0., 0.],
            v_axis: [0., 1., 0.],
        };
        let q = Query::new(Record {
            edges: vec![super::Edge {
                curve: None,
                interval: [0., 1.],
                faces: vec![0],
            }],
            faces: vec![Face {
                deviation: Some(0.0),
                parameters: Some(plane.clone()),
                surface: Some(plane),
                domain: [[-1., 1.], [-1., 1.]],
                forward: Some(true),
                loops: vec![super::Loop::Edges(vec![super::Use {
                    edge: 0,
                    forward: true,
                    pcurve: crate::eval::Curve2::Spline {
                        knots: Vec::new(),
                        points: Vec::new(),
                    },
                }])],
            }],
        });
        assert_eq!(
            q.ray_known(Vec3::ZERO, Vec3::Z, 1e-9, 5.0),
            (Vec::new(), Some(0))
        );
        assert_eq!(q.ray(Vec3::ZERO, Vec3::Z, 1e-9, 5.0), Err(0));
    }

    #[test]
    fn a_face_the_ray_meets_but_cannot_evaluate_is_untested_not_passed_over() {
        // One face on the plane z = 1 with no parameters the kernel can read: the ray up from
        // the origin meets its surface 1 out but cannot say whether the point is on the face.
        let plane = Surface::Plane {
            origin: [0., 0., 1.],
            u_axis: [1., 0., 0.],
            v_axis: [0., 1., 0.],
        };
        let q = Query::new(Record {
            edges: Vec::new(),
            faces: vec![Face {
                deviation: Some(0.0),
                parameters: None,
                surface: Some(plane),
                domain: [[-1., 1.], [-1., 1.]],
                forward: Some(true),
                loops: Vec::new(),
            }],
        });
        assert_eq!(
            q.ray_known(Vec3::ZERO, Vec3::Z, 1e-9, 5.0),
            (Vec::new(), Some(0))
        );
        assert_eq!(q.ray(Vec3::ZERO, Vec3::Z, 1e-9, 5.0), Err(0));
        // Short of it, or away from it, nothing is in doubt.
        assert_eq!(
            q.ray_known(Vec3::ZERO, Vec3::Z, 1e-9, 0.5),
            (Vec::new(), None)
        );
        assert_eq!(q.ray(Vec3::ZERO, -Vec3::Z, 1e-9, 5.0), Ok(Vec::new()));
    }

    #[test]
    fn exact_analytic_edge_closest_handles_line_and_circle_arc() {
        use crate::eval::vec::VecExt;
        // Quarter circle of radius 2 in XY from t = 0 to pi/2.
        let frame = Frame {
            origin: [0., 0., 0.],
            x_axis: [1., 0., 0.],
            y_axis: [0., 1., 0.],
        };
        let q = Query::new(Record {
            edges: vec![super::Edge {
                curve: Some(crate::eval::Curve::Circle { frame, radius: 2.0 }),
                interval: [0.0, std::f64::consts::FRAC_PI_2],
                faces: vec![0],
            }],
            faces: Vec::new(),
        });
        // Interior point along 45 deg: closest point is (sqrt(2), sqrt(2), 0).
        let (d, pt) = q
            .exact_analytic_edge_closest(0, Vec3::new(3.0, 3.0, 0.0))
            .unwrap();
        let expected = Vec3::new(2.0_f64.sqrt(), 2.0_f64.sqrt(), 0.0);
        assert!(pt.dist(expected) < 1e-12, "pt = {pt:?}");
        assert!((d - (3.0 * 2.0_f64.sqrt() - 2.0)).abs() < 1e-12, "d = {d}");
        // Outside arc range (negative y): clamped to start endpoint (2, 0, 0).
        let (_, pt_end) = q
            .exact_analytic_edge_closest(0, Vec3::new(2.0, -3.0, 0.0))
            .unwrap();
        assert!(
            pt_end.dist(Vec3::new(2.0, 0.0, 0.0)) < 1e-12,
            "pt = {pt_end:?}"
        );
    }

    #[test]
    fn closest_on_surface_matches_closed_form_analytics() {
        use super::{box_clears_ball, closest_on_surface};
        use crate::eval::vec::VecExt;
        let frame = Frame {
            origin: [0., 0., 0.],
            x_axis: [1., 0., 0.],
            y_axis: [0., 1., 0.],
        };
        let cyl = Surface::Cylinder {
            frame: frame.clone(),
            radius: 3.0,
        };
        let (d, foot) = closest_on_surface(&cyl, Vec3::new(5.0, 0.0, 4.0)).unwrap();
        assert!((d - 2.0).abs() < 1e-12);
        assert!(foot.unwrap().dist(Vec3::new(3.0, 0.0, 4.0)) < 1e-12);

        // 45-degree cone r(z) = z (r0 = 0, half_angle = pi/4): point (0, 0, 2) has dist sqrt(2).
        let cone = Surface::Cone {
            frame,
            radius_at_origin: 0.0,
            half_angle: std::f64::consts::FRAC_PI_4,
        };
        let (d_axis, foot_axis) = closest_on_surface(&cone, Vec3::new(0.0, 0.0, 2.0)).unwrap();
        assert!((d_axis - 2.0_f64.sqrt()).abs() < 1e-12 && foot_axis.is_none());
        // Below the apex: clamped to apex (0, 0, 0).
        let (d_below, foot_below) = closest_on_surface(&cone, Vec3::new(1.0, 0.0, -2.0)).unwrap();
        assert!((d_below - 5.0_f64.sqrt()).abs() < 1e-12);
        assert!(foot_below.unwrap().dist(Vec3::ZERO) < 1e-12);

        // Box clearance against a ball.
        let (lo, hi) = (Vec3::new(10.0, 0.0, 0.0), Vec3::new(12.0, 2.0, 2.0));
        assert!(box_clears_ball(Vec3::new(0.0, 1.0, 1.0), 9.5, lo, hi, 1e-6));
        assert!(!box_clears_ball(
            Vec3::new(0.0, 1.0, 1.0),
            10.5,
            lo,
            hi,
            1e-6
        ));
    }

    /// A cylinder face whose parameterisation puts the angle in `v` (either via a NURBS form
    /// whose `u` runs along the axis or via swapped pcurves on its axial edges) is distinguished
    /// from the standard angle-in-`u` form; a non-cylinder face returns `None`.
    #[test]
    fn cylinder_angle_in_v_detects_swapped_form_and_pcurves() {
        let frame = Frame {
            origin: [0., 0., 0.],
            x_axis: [1., 0., 0.],
            y_axis: [0., 1., 0.],
        };
        let cyl = Surface::Cylinder { frame, radius: 2.5 };
        let line_pcurve = |a: [f64; 2], b: [f64; 2]| crate::eval::Curve2::Spline {
            knots: vec![0., 0., 1., 1.],
            points: vec![a, b],
        };
        let seam = super::Edge {
            curve: Some(crate::eval::Curve::Line {
                start: [2.5, 0., 0.],
                end: [2.5, 0., 4.],
            }),
            interval: [0., 1.],
            faces: vec![0, 0],
        };
        // Analytic face with seam pcurve running along v -> angle in u (`false`).
        let standard = Query::new(Record {
            edges: vec![seam.clone()],
            faces: vec![Face {
                deviation: Some(0.0),
                parameters: Some(cyl.clone()),
                surface: Some(cyl.clone()),
                domain: [[0., std::f64::consts::TAU], [0., 4.]],
                forward: Some(false),
                loops: vec![super::Loop::Edges(vec![
                    super::Use {
                        edge: 0,
                        forward: true,
                        pcurve: line_pcurve([0., 0.], [0., 4.]),
                    },
                    super::Use {
                        edge: 0,
                        forward: false,
                        pcurve: line_pcurve([0., 0.], [0., 4.]),
                    },
                ])],
            }],
        });
        assert_eq!(standard.cylinder_angle_in_v(0), Some(false));
        assert_eq!(standard.cylinder_angle_in_v(1), None);

        // Analytic face with seam pcurve running along u -> angle in v (`true`).
        let swapped = Query::new(Record {
            edges: vec![seam.clone()],
            faces: vec![Face {
                deviation: Some(0.0),
                parameters: Some(cyl.clone()),
                surface: Some(cyl.clone()),
                domain: [[0., 4.], [0., std::f64::consts::TAU]],
                forward: Some(false),
                loops: vec![super::Loop::Edges(vec![
                    super::Use {
                        edge: 0,
                        forward: true,
                        pcurve: line_pcurve([0., 0.], [4., 0.]),
                    },
                    super::Use {
                        edge: 0,
                        forward: false,
                        pcurve: line_pcurve([0., 0.], [4., 0.]),
                    },
                ])],
            }],
        });
        assert_eq!(swapped.cylinder_angle_in_v(0), Some(true));

        // NURBS form whose u varies along z (height) and v varies around the cylinder (angle).
        let nurbs_height_in_u = Surface::Spline {
            u_knots: vec![0., 0., 1., 1.],
            v_knots: vec![0., 0., 1., 1.],
            points: vec![
                vec![[2.5, 0., 0.], [0., 2.5, 0.]],
                vec![[2.5, 0., 4.], [0., 2.5, 4.]],
            ],
        };
        let nurbs_q = Query::new(Record {
            edges: Vec::new(),
            faces: vec![Face {
                deviation: Some(0.0),
                parameters: Some(nurbs_height_in_u),
                surface: Some(cyl.clone()),
                domain: [[0., 1.], [0., 1.]],
                forward: Some(false),
                loops: Vec::new(),
            }],
        });
        assert_eq!(nurbs_q.cylinder_angle_in_v(0), Some(true));

        // Non-cylinder face -> None.
        let plane = Surface::Plane {
            origin: [0.; 3],
            u_axis: [1., 0., 0.],
            v_axis: [0., 1., 0.],
        };
        let plane_q = Query::new(Record {
            edges: Vec::new(),
            faces: vec![Face {
                deviation: Some(0.0),
                parameters: Some(plane.clone()),
                surface: Some(plane),
                domain: [[0., 1.], [0., 1.]],
                forward: Some(true),
                loops: Vec::new(),
            }],
        });
        assert_eq!(plane_q.cylinder_angle_in_v(0), None);
    }

    /// A radius-100 cylinder with bottom z = 0 and an elliptical top rim
    /// `p(t) = (100 cos t, 100 sin t, 200 - 20 sin t)` reaches z = 220 at `t = 3π/2`.
    /// Both the closed-form conic path (`Curve::Ellipse`, over the full loop and over `[π, 2π]`
    /// where both endpoints and the chord sit at z = 200) and the 3-arc rational NURBS path
    /// (where `t = 3π/2` is strictly interior to the arc `[4π/3, 2π]`, neither an endpoint nor the
    /// midpoint) recover `[0, 220]` within `1e-5` mm with `within_tolerance = true`.
    #[test]
    fn cylinder_axial_extent_finds_elliptical_rim_peak_for_conic_and_nurbs() {
        let cyl_frame = Frame {
            origin: [0., 0., 0.],
            x_axis: [1., 0., 0.],
            y_axis: [0., 1., 0.],
        };
        let cyl = Surface::Cylinder {
            frame: cyl_frame.clone(),
            radius: 100.,
        };
        let pcurve = crate::eval::Curve2::Spline {
            knots: vec![0., 0., 1., 1.],
            points: vec![[0., 0.], [1., 0.]],
        };
        let bottom = super::Edge {
            curve: Some(crate::eval::Curve::Circle {
                frame: cyl_frame.clone(),
                radius: 100.,
            }),
            interval: [0., std::f64::consts::TAU],
            faces: vec![0],
        };
        let r_y = crate::math::det::hypot(100., 20.);
        let ellipse_frame = Frame {
            origin: [0., 0., 200.],
            x_axis: [1., 0., 0.],
            y_axis: [0., 100. / r_y, -20. / r_y],
        };
        for interval in [
            [0., std::f64::consts::TAU],
            [std::f64::consts::PI, std::f64::consts::TAU],
        ] {
            let top = super::Edge {
                curve: Some(crate::eval::Curve::Ellipse {
                    frame: ellipse_frame.clone(),
                    radii: [100., r_y],
                }),
                interval,
                faces: vec![0],
            };
            let q = Query::new(Record {
                edges: vec![bottom.clone(), top],
                faces: vec![Face {
                    deviation: Some(0.0),
                    parameters: Some(cyl.clone()),
                    surface: Some(cyl.clone()),
                    domain: [[0., 220.], [0., std::f64::consts::TAU]],
                    forward: Some(false),
                    loops: vec![super::Loop::Edges(vec![
                        super::Use {
                            edge: 0,
                            forward: true,
                            pcurve: pcurve.clone(),
                        },
                        super::Use {
                            edge: 1,
                            forward: true,
                            pcurve: pcurve.clone(),
                        },
                    ])],
                }],
            });
            let ext = q.cylinder_axial_extent(0, 1e-5).unwrap();
            assert!(ext.within_tolerance, "{ext:?}");
            assert!(
                ext.range[0].abs() < 1e-9 && (ext.range[1] - 220.0).abs() < 1e-9,
                "interval={interval:?}: {ext:?}"
            );
        }

        // Exact 3-arc (120 deg each) rational quadratic NURBS of the same ellipse.
        // The peak z = 220 at t = 3π/2 lies strictly inside the third arc [4π/3, 2π].
        let s3 = 3.0_f64.sqrt();
        let w = 0.5_f64;
        let pt = |x: f64, y: f64, wt: f64| [x * wt, y * wt, (200.0 - 0.2 * y) * wt, wt];
        let nurbs_top = super::Edge {
            curve: Some(crate::eval::Curve::RationalSpline {
                knots: vec![0., 0., 0., 1., 1., 2., 2., 3., 3., 3.],
                homogeneous: vec![
                    pt(100., 0., 1.0),
                    pt(100., 100. * s3, w),
                    pt(-50., 50. * s3, 1.0),
                    pt(-200., 0., w),
                    pt(-50., -50. * s3, 1.0),
                    pt(100., -100. * s3, w),
                    pt(100., 0., 1.0),
                ],
            }),
            interval: [0., 3.],
            faces: vec![0],
        };
        let q_nurbs = Query::new(Record {
            edges: vec![bottom, nurbs_top],
            faces: vec![Face {
                deviation: Some(0.0),
                parameters: Some(cyl.clone()),
                surface: Some(cyl),
                domain: [[0., 220.], [0., std::f64::consts::TAU]],
                forward: Some(false),
                loops: vec![super::Loop::Edges(vec![
                    super::Use {
                        edge: 0,
                        forward: true,
                        pcurve: pcurve.clone(),
                    },
                    super::Use {
                        edge: 1,
                        forward: true,
                        pcurve,
                    },
                ])],
            }],
        });
        let ext = q_nurbs.cylinder_axial_extent(0, 1e-5).unwrap();
        assert!(ext.within_tolerance, "{ext:?}");
        assert!(
            ext.range[0].abs() < 1e-9 && (ext.range[1] - 220.0).abs() <= 1e-5,
            "{ext:?}"
        );
    }

    /// When a spline edge hits the halving budget before meeting `tolerance`, the query reports
    /// `within_tolerance = false` instead of claiming exactness; when an edge cannot be read, the
    /// query returns `None`.
    #[test]
    fn cylinder_axial_extent_reports_capped_subdivision_and_unreadable_edges() {
        let frame = Frame {
            origin: [0., 0., 0.],
            x_axis: [1., 0., 0.],
            y_axis: [0., 1., 0.],
        };
        let cyl = Surface::Cylinder {
            frame: frame.clone(),
            radius: 10.,
        };
        let pcurve = crate::eval::Curve2::Spline {
            knots: vec![0., 0., 1., 1.],
            points: vec![[0., 0.], [1., 0.]],
        };
        let bottom = super::Edge {
            curve: Some(crate::eval::Curve::Circle { frame, radius: 10. }),
            interval: [0., std::f64::consts::TAU],
            faces: vec![0],
        };
        // 4000 asymmetric quadratic Bézier arches alternating [10, 12, 10.5] and [10.5, 12, 10]:
        // each arch's peak (~11.1429) lies off its midpoint (t = 4/7 or 3/7), so each arch needs
        // multiple halvings to tighten its hull to 1e-5 mm, exceeding MAX_PIECES (16384).
        let spans = 4000usize;
        let mut knots = vec![0., 0., 0.];
        for i in 1..spans {
            knots.push(i as f64);
            knots.push(i as f64);
        }
        knots.extend([spans as f64, spans as f64, spans as f64]);
        let mut points = vec![[10., 0., 10.]];
        for i in 0..spans {
            let end_z = if i % 2 == 0 { 10.5 } else { 10.0 };
            points.push([10., 0., 12.]);
            points.push([10., 0., end_z]);
        }
        let capped_top = super::Edge {
            curve: Some(crate::eval::Curve::Spline { knots, points }),
            interval: [0., spans as f64],
            faces: vec![0],
        };
        let q = Query::new(Record {
            edges: vec![bottom.clone(), capped_top],
            faces: vec![Face {
                deviation: Some(0.0),
                parameters: Some(cyl.clone()),
                surface: Some(cyl.clone()),
                domain: [[0., 12.], [0., std::f64::consts::TAU]],
                forward: Some(false),
                loops: vec![super::Loop::Edges(vec![
                    super::Use {
                        edge: 0,
                        forward: true,
                        pcurve: pcurve.clone(),
                    },
                    super::Use {
                        edge: 1,
                        forward: true,
                        pcurve: pcurve.clone(),
                    },
                ])],
            }],
        });
        let ext = q.cylinder_axial_extent(0, 1e-5).unwrap();
        assert!(
            !ext.within_tolerance,
            "capped subdivision must report false: {ext:?}"
        );

        // Unreadable edge -> None (never falls back to ends and middle).
        let bad = Query::new(Record {
            edges: vec![
                bottom,
                super::Edge {
                    curve: None,
                    interval: [0., 1.],
                    faces: vec![0],
                },
            ],
            faces: vec![Face {
                deviation: Some(0.0),
                parameters: Some(cyl.clone()),
                surface: Some(cyl),
                domain: [[0., 10.], [0., std::f64::consts::TAU]],
                forward: Some(false),
                loops: vec![super::Loop::Edges(vec![
                    super::Use {
                        edge: 0,
                        forward: true,
                        pcurve: pcurve.clone(),
                    },
                    super::Use {
                        edge: 1,
                        forward: true,
                        pcurve,
                    },
                ])],
            }],
        });
        assert_eq!(bad.cylinder_axial_extent(0, 1e-5), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
