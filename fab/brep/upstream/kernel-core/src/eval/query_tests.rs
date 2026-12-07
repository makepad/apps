
    use super::{
        enclosing_box, ray_crossings, ray_reaches_box, ray_surface, Face, Hom, Query, Record,
    };
    use crate::eval::{Frame, Surface};
    use crate::math::{Vec2, Vec3};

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

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
