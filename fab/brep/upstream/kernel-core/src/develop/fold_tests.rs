
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::develop::DevelopFailure;
    use crate::math::{Vec2, HALF_PI};
    use crate::prism::profile::Seg2;

    fn bend() -> Surface {
        Surface::Cylinder {
            frame: Frame {
                origin: [0.0, 20.0, 5.0],
                x_axis: [0.0, 0.0, -1.0],
                y_axis: [1.0, 0.0, 0.0],
            },
            radius: 5.0,
        }
    }
    fn rect(x1: f64, y1: f64) -> Vec<Seg2> {
        let p = [
            Vec2::new(0.0, 0.0),
            Vec2::new(x1, 0.0),
            Vec2::new(x1, y1),
            Vec2::new(0.0, y1),
        ];
        (0..4)
            .map(|i| Seg2::Line {
                a: p[i],
                b: p[(i + 1) % 4],
            })
            .collect()
    }
    fn near(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() <= 1e-12)
    }

    /// A flat rectangle of the neutral width folds onto a quarter cylinder: two parallels, two rulings.
    #[test]
    fn a_flat_rectangle_folds_onto_a_quarter_cylinder() {
        let chart = Chart::of(&bend(), 0.5).unwrap();
        let w = 5.5 * HALF_PI;
        let f = fold_face(
            &chart,
            &Rigid2::IDENTITY,
            false,
            &[rect(w, 20.0)],
            0.0,
            1e-6,
        )
        .unwrap();
        assert_eq!(f.surface, bend());
        let d = f.domain;
        assert!((d[0][0]).abs() <= 1e-12 && (d[0][1] - HALF_PI).abs() <= 1e-12);
        assert!((d[1][0]).abs() <= 1e-12 && (d[1][1] - 20.0).abs() <= 1e-12);
        assert_eq!(f.loops, vec![vec![0, 1, 2, 3]]);
        let want = [
            [0.0, 20.0, 0.0],
            [5.0, 20.0, 5.0],
            [5.0, 0.0, 5.0],
            [0.0, 0.0, 0.0],
        ];
        assert_eq!(f.vertices.len(), 4);
        for (v, w) in f.vertices.iter().zip(want) {
            assert!(near(*v, w), "{v:?} {w:?}");
        }
        let e = &f.edges;
        match &e[0].curve {
            Curve::Circle { radius, .. } => assert_eq!(*radius, 5.0),
            c => panic!("{c:?}"),
        }
        assert!(e[0].forward && e[0].vertices == [0, 1]);
        assert!(e[0].interval[0].abs() <= 1e-12 && (e[0].interval[1] - HALF_PI).abs() <= 1e-12);
        assert!(matches!(e[1].curve, Curve::Line { .. }) && e[1].vertices == [1, 2]);
        match &e[2].curve {
            Curve::Circle { frame, .. } => assert!(near(frame.origin, [0.0, 0.0, 5.0])),
            c => panic!("{c:?}"),
        }
        assert!(!e[2].forward && e[2].vertices == [3, 2]);
        assert!(matches!(e[3].curve, Curve::Line { .. }) && e[3].vertices == [3, 0]);
        assert!(e.iter().all(|e| e.bound <= 1e-12));
    }

    /// A fold at a depth lies on the coaxial cylinder of radius R + at; a depth to the axis is refused.
    #[test]
    fn a_fold_at_a_depth_is_the_coaxial_cylinder() {
        let chart = Chart::of(&bend(), 0.5).unwrap();
        let w = 5.5 * HALF_PI;
        let f = fold_face(
            &chart,
            &Rigid2::IDENTITY,
            false,
            &[rect(w, 20.0)],
            1.0,
            1e-6,
        )
        .unwrap();
        assert!(matches!(&f.surface, Surface::Cylinder { radius, .. } if *radius == 6.0));
        assert!(near(f.vertices[1], [6.0, 20.0, 5.0]));
        let e = fold_face(
            &chart,
            &Rigid2::IDENTITY,
            false,
            &[rect(w, 20.0)],
            -5.0,
            1e-6,
        )
        .unwrap_err();
        assert_eq!(
            e.develop_failure(),
            Some(&DevelopFailure::NeutralRadius { radius: 0.0 })
        );
    }

    /// A flat placed by a motion folds where the motion puts it.
    #[test]
    fn a_placed_flat_folds_where_its_placement_puts_it() {
        let chart = Chart::of(&bend(), 0.5).unwrap();
        let w = 5.5 * HALF_PI;
        let pl = Rigid2::shifted(Vec2::new(30.0, 0.0));
        let l: Vec<Seg2> = rect(w, 20.0).iter().map(|s| pl.seg(s)).collect();
        let f = fold_face(&chart, &pl, false, &[l], 0.0, 1e-6).unwrap();
        let want = [
            [0.0, 20.0, 0.0],
            [5.0, 20.0, 5.0],
            [5.0, 0.0, 5.0],
            [0.0, 0.0, 0.0],
        ];
        for (v, w) in f.vertices.iter().zip(want) {
            assert!(near(*v, w), "{v:?} {w:?}");
        }
        let p = fold_point(&chart, &pl, false, Vec2::new(30.0, 0.0), 0.0).unwrap();
        assert!(near(p.to_array(), [0.0, 20.0, 0.0]));
    }

    /// A slanted line, an arc and a plane chart are the certified fold's, refused here.
    #[test]
    fn a_slanted_line_and_an_arc_are_the_certified_folds() {
        let chart = Chart::of(&bend(), 0.5).unwrap();
        let w = 5.5 * HALF_PI;
        let tri = vec![
            Seg2::Line {
                a: Vec2::new(0.0, 0.0),
                b: Vec2::new(w, 0.0),
            },
            Seg2::Line {
                a: Vec2::new(w, 0.0),
                b: Vec2::new(0.0, 20.0),
            },
            Seg2::Line {
                a: Vec2::new(0.0, 20.0),
                b: Vec2::new(0.0, 0.0),
            },
        ];
        let e = fold_face(&chart, &Rigid2::IDENTITY, false, &[tri], 0.0, 1e-6).unwrap_err();
        assert_eq!(e.develop_failure(), Some(&DevelopFailure::NoExactImage));
        let arc = Seg2::Arc {
            center: Vec2::new(0.0, 0.0),
            radius: 1.0,
            start: 0.0,
            sweep: HALF_PI,
        };
        let e = fold_face(&chart, &Rigid2::IDENTITY, false, &[vec![arc]], 0.0, 1e-6).unwrap_err();
        assert_eq!(e.develop_failure(), Some(&DevelopFailure::NoExactImage));
        let plane = Surface::Plane {
            origin: [0.0; 3],
            u_axis: [1.0, 0.0, 0.0],
            v_axis: [0.0, 1.0, 0.0],
        };
        let pc = Chart::of(&plane, 0.0).unwrap();
        let e = fold_face(&pc, &Rigid2::IDENTITY, false, &[rect(1.0, 1.0)], 0.0, 1e-6).unwrap_err();
        assert_eq!(e.develop_failure(), Some(&DevelopFailure::NoExactImage));
    }

    /// A plane's flat frame is its frame in space at the depth; a cylinder has none.
    #[test]
    fn a_planes_flat_frame_is_its_frame_in_space() {
        let plane = Surface::Plane {
            origin: [1.0, 2.0, 3.0],
            u_axis: [0.0, 2.0, 0.0],
            v_axis: [0.0, 0.0, 1.0],
        };
        let chart = Chart::of(&plane, 0.0).unwrap();
        let f = flat_frame(&chart, &Rigid2::IDENTITY, false, 0.5).unwrap();
        assert!(near(f.origin, [1.5, 2.0, 3.0]));
        assert!(near(f.x_axis, [0.0, 1.0, 0.0]));
        assert!(near(f.y_axis, [0.0, 0.0, 1.0]));
        let f = flat_frame(&chart, &Rigid2::turn(HALF_PI), false, 0.5).unwrap();
        assert!(near(f.x_axis, [0.0, 0.0, -1.0]));
        assert!(near(f.y_axis, [0.0, 1.0, 0.0]));
        let cyl = Chart::of(&bend(), 0.5).unwrap();
        let e = flat_frame(&cyl, &Rigid2::IDENTITY, false, 0.0).unwrap_err();
        assert_eq!(e.develop_failure(), Some(&DevelopFailure::NotExactClass));
    }

    /// A loop whose last segment stops short of its first start is a vertex gap before edge 0.
    #[test]
    fn an_open_loop_is_a_vertex_gap() {
        let chart = Chart::of(&bend(), 0.5).unwrap();
        let mut l = rect(5.5 * HALF_PI, 20.0);
        l[3] = Seg2::Line {
            a: Vec2::new(0.0, 20.0),
            b: Vec2::new(0.0, 0.1),
        };
        let e = fold_face(&chart, &Rigid2::IDENTITY, false, &[l], 0.0, 1e-6).unwrap_err();
        assert!(matches!(
            e.develop_failure(),
            Some(DevelopFailure::VertexGap {
                loop_index: 0,
                edge: 0,
                ..
            })
        ));
    }
    /// A join within half the tolerance in the flat of a thin neutral chart opens past it on the
    /// cylinder folded at another depth: the gap is measured in space.
    #[test]
    fn a_join_is_measured_on_the_folded_cylinder() {
        let chart = Chart::of(&bend(), -4.999).unwrap();
        let mut l = rect(0.001 * HALF_PI, 1.0);
        l[0] = Seg2::Line {
            a: Vec2::new(2.5e-7, 0.0),
            b: Vec2::new(0.001 * HALF_PI, 0.0),
        };
        // 2.5e-7 in the flat is 2.5e-4 of angle, about 1.25e-3 on the cylinder of radius 5.
        let e = fold_face(&chart, &Rigid2::IDENTITY, false, &[l], 0.0, 1e-6).unwrap_err();
        assert!(
            matches!(
                e.develop_failure(),
                Some(DevelopFailure::VertexGap {
                    loop_index: 0,
                    edge: 0,
                    gap
                }) if *gap > 1e-3
            ),
            "{e:?}"
        );
    }

    /// A mirrored flat folds onto the chart's mirror image, its loop reversed to wind about the
    /// natural normal, the face used against that normal.
    #[test]
    fn a_mirrored_flat_folds_reversed_against_the_normal() {
        let chart = Chart::of(&bend(), 0.5).unwrap();
        let w = 5.5 * HALF_PI;
        let f = fold_face(&chart, &Rigid2::IDENTITY, true, &[rect(w, 20.0)], 0.0, 1e-6).unwrap();
        assert!(!f.forward);
        let d = f.domain;
        assert!(d[0][0].abs() <= 1e-12 && (d[0][1] - HALF_PI).abs() <= 1e-12);
        assert!((d[1][0] + 20.0).abs() <= 1e-12 && d[1][1].abs() <= 1e-12);
        let want = [
            [0.0, 20.0, 0.0],
            [0.0, 40.0, 0.0],
            [5.0, 40.0, 5.0],
            [5.0, 20.0, 5.0],
        ];
        assert_eq!(f.vertices.len(), 4);
        for (v, w) in f.vertices.iter().zip(want) {
            assert!(near(*v, w), "{v:?} {w:?}");
        }
        let p = fold_point(&chart, &Rigid2::IDENTITY, true, Vec2::new(w, 20.0), 0.0).unwrap();
        assert!(near(p.to_array(), [5.0, 40.0, 5.0]));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
