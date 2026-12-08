
    use super::*;

    const Z: [f64; 3] = [0.0, 0.0, 1.0];
    const X: [f64; 3] = [1.0, 0.0, 0.0];
    const Y: [f64; 3] = [0.0, 1.0, 0.0];

    #[test]
    fn square_walls_and_the_rest() {
        let top = Wall::Plane { u: X, v: Y };
        let side = Wall::Plane { u: X, v: Z };
        let tilted = Wall::Plane {
            u: X,
            v: [0.0, 0.1, 1.0],
        };
        let upright = Wall::Cylinder { x: X, y: Y };
        let lying = Wall::Cylinder { x: Y, y: Z };
        // A quadratic curve in z = 0 moved up by 3 and by 7: an extrusion along z, given either
        // way round, rational (weights 1, 0.5, 1).
        let row = |z: f64| {
            vec![
                [0.0, 0.0, z, 1.0],
                [1.0, 0.5, 0.5 * z, 0.5],
                [2.0, 0.0, z, 1.0],
            ]
        };
        let extruded = Wall::Net(vec![row(0.0), row(3.0), row(7.0)]);
        let columns = (0..3)
            .map(|j| [row(0.0)[j], row(3.0)[j]].to_vec())
            .collect();
        let extruded_v = Wall::Net(columns);
        // The second row also leans over in x: not along z.
        let leaning = Wall::Net(vec![
            row(0.0),
            vec![
                [0.5, 0.0, 3.0, 1.0],
                [1.5, 0.5, 1.5, 0.5],
                [2.5, 0.0, 3.0, 1.0],
            ],
        ]);
        let square = [side.clone(), upright, extruded, extruded_v];
        assert_eq!(walls_square(&top, &square), Some(true));
        for other in [tilted, lying, leaning, Wall::Other] {
            let mut walls = square.to_vec();
            walls.push(other.clone());
            assert_eq!(walls_square(&top, &walls), Some(false), "{other:?}");
        }
        assert_eq!(walls_square(&upright_face(), &square), None);
        assert_eq!(walls_square(&Wall::Plane { u: X, v: X }, &square), None);
        let through = Wall::PlaneThrough {
            origin: [1.0, 1.0, 5.0],
            u_point: [2.0, 1.0, 5.0],
            v_point: [1.0, 2.0, 5.0],
        };
        assert_eq!(walls_square(&through, &[side]), Some(true));
    }

    #[test]
    fn walls_drafted_at_one_angle() {
        let top = Wall::Plane { u: X, v: Y };
        let (s, c) = det::sin_cos(5.0_f64.to_radians());
        // A wall leaning in over the face by 5 degrees on the way up: its outward normal
        // tips up. One on the side x = +1 and one on y = -1, and a cone about z.
        let side = |nu: [f64; 3]| WallAt {
            wall: Wall::Plane { u: X, v: Z },
            normal: nu,
            face_normal: Z,
        };
        let east = side([c, 0.0, s]);
        let south = side([0.0, -c, s]);
        let cone = WallAt {
            wall: Wall::Cone { x: X, y: Y },
            normal: [-c * 0.6, c * 0.8, s],
            face_normal: Z,
        };
        let Some(Draft::Along(a)) = walls_draft(&top, &[east.clone(), south.clone(), cone.clone()])
        else {
            panic!("drafted")
        };
        assert!((a + 5.0_f64.to_radians()).abs() < 1e-12, "{a}");
        // Leaning out: the normal tips down.
        let out = side([c, 0.0, -s]);
        assert_eq!(
            walls_draft(&top, std::slice::from_ref(&out)),
            Some(Draft::Along(5.0_f64.to_radians()))
        );
        // Square walls are drafted by 0.
        let upright = WallAt {
            wall: Wall::Cylinder { x: X, y: Y },
            normal: X,
            face_normal: Z,
        };
        assert_eq!(
            walls_draft(&top, &[side(X), upright.clone()]),
            Some(Draft::Along(0.0))
        );
        // Two angles, a cone lying down, a cylinder beside a drafted wall, any other surface,
        // a face normal off the plane's: no one draft.
        let lying = WallAt {
            wall: Wall::Cone { x: Y, y: Z },
            ..cone.clone()
        };
        let other = WallAt {
            wall: Wall::Other,
            ..east.clone()
        };
        let off = WallAt {
            face_normal: [0.0, 0.1, 1.0],
            ..east.clone()
        };
        for walls in [
            vec![east.clone(), out],
            vec![lying],
            vec![east.clone(), upright],
            vec![other],
            vec![off],
        ] {
            assert_eq!(walls_draft(&top, &walls), Some(Draft::Other), "{walls:?}");
        }
        assert_eq!(walls_draft(&upright_face(), &[east]), None);
    }

    fn upright_face() -> Wall {
        Wall::Cylinder { x: X, y: Y }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
