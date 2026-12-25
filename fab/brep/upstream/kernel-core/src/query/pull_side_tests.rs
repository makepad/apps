
    use super::*;

    fn xy() -> Pull {
        Pull {
            origin: Vec3::new(0.0, 0.0, 0.0),
            direction: Vec3::new(0.0, 0.0, 1.0),
            on_plane: 1e-9,
            size: 10.0,
        }
    }

    fn plane(normal: [f64; 3], point: [f64; 3]) -> Analytic {
        Analytic::Plane {
            normal: Vec3::from_array(normal),
            point: Vec3::from_array(point),
        }
    }

    fn cylinder(origin: [f64; 3], axis: [f64; 3], radius: f64) -> Analytic {
        Analytic::Cylinder {
            origin: Vec3::from_array(origin),
            axis: Vec3::from_array(axis),
            radius,
        }
    }

    /// Planes along the pull, across it and at a slant, either normal's sense.
    #[test]
    fn planes_lie_along_across_or_at_a_slant() {
        let pull = xy();
        let lie = |s: Option<Analytic>| lie(s.as_ref(), &pull);
        assert_eq!(
            lie(Some(plane([1.0, 0.0, 0.0], [5.0, 0.0, 0.0]))),
            Lie::Along
        );
        assert_eq!(
            lie(Some(plane([0.0, 0.0, 1.0], [0.0, 0.0, 5.0]))),
            Lie::Across
        );
        assert_eq!(
            lie(Some(plane([0.0, 0.0, -1.0], [0.0, 0.0, 5.0]))),
            Lie::Across
        );
        assert_eq!(
            lie(Some(plane([0.6, 0.0, 0.8], [0.0, 0.0, 0.0]))),
            Lie::Other
        );
    }

    /// Rounds about the pull lie along it, rounds cut through their axis or centre by the plane
    /// are cut through it, a cylinder across the pull off the plane lies across, and a surface
    /// with no analytic form is other.
    #[test]
    fn rounds_lie_along_the_pull_cut_through_their_axis_or_across() {
        let pull = xy();
        let lie = |s: Option<Analytic>| lie(s.as_ref(), &pull);
        assert_eq!(
            lie(Some(cylinder([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 3.0))),
            Lie::Along
        );
        assert_eq!(
            lie(Some(cylinder([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 3.0))),
            Lie::CutThroughAxis
        );
        assert_eq!(
            lie(Some(cylinder([0.0, 0.0, 5.0], [1.0, 0.0, 0.0], 3.0))),
            Lie::RoundAcross
        );
        let ball = Some(Analytic::Sphere {
            centre: Vec3::new(0.0, 0.0, 0.0),
            radius: 2.0,
        });
        assert_eq!(lie(ball), Lie::CutThroughAxis);
        assert_eq!(lie(None), Lie::Other);
    }

    /// #35612 (QA, 12-21): a torus about an axis along the pull, centred on the plane (a bend
    /// revolved about z, parted on XY through its middle), is cut along its tube's core circle,
    /// so it lies cut through its axis; centred off the plane, or about an axis at a slant, it
    /// is another face.
    #[test]
    fn a_torus_about_the_pull_centred_on_the_plane_is_cut_through_its_axis() {
        let pull = xy();
        let torus = |centre: [f64; 3], axis: [f64; 3]| Analytic::Torus {
            centre: Vec3::new(centre[0], centre[1], centre[2]),
            axis: Vec3::new(axis[0], axis[1], axis[2]),
            major: 40.0,
            minor: 12.0,
        };
        let lie = |s: Analytic| lie(Some(&s), &pull);
        assert_eq!(
            lie(torus([0.0, 0.0, 0.0], [0.0, 0.0, 1.0])),
            Lie::CutThroughAxis
        );
        assert_eq!(
            lie(torus([0.0, 0.0, 0.0], [0.0, 0.0, -1.0])),
            Lie::CutThroughAxis
        );
        assert_eq!(lie(torus([0.0, 0.0, 5.0], [0.0, 0.0, 1.0])), Lie::Other);
        assert_eq!(lie(torus([0.0, 0.0, 0.0], [0.0, 1.0, 1.0])), Lie::Other);
    }

    /// A cylinder tangent to two parallel planes on opposite sides of its axis is a full-round
    /// end, whichever way their normals are stored; one between two planes at an angle is a
    /// corner round.
    #[test]
    fn a_cylinder_between_two_opposite_planes_is_a_full_round_end() {
        let end = Some(cylinder([0.0, 0.0, 0.0], [0.0, 1.0, 0.0], 2.0));
        let below = Some(plane([0.0, 0.0, -1.0], [0.0, 0.0, -2.0]));
        let above = Some(plane([0.0, 0.0, 1.0], [0.0, 0.0, 2.0]));
        let above_flipped = Some(plane([0.0, 0.0, -1.0], [0.0, 0.0, 2.0]));
        let beside = Some(plane([1.0, 0.0, 0.0], [2.0, 0.0, 0.0]));
        assert!(full_round(&[end, below, above], 0));
        assert!(full_round(&[end, below, above_flipped], 0));
        assert!(!full_round(&[end, below, beside], 0), "a corner round");
    }

    /// Planes in the plane the pull starts from are counted, either normal's sense.
    #[test]
    fn faces_on_plane_counts_planes_lying_in_it() {
        let region = Extent3d::from_points(Vec3::new(-5.0, -5.0, -5.0), Vec3::new(5.0, 5.0, 5.0));
        let close = Pull {
            on_plane: 1e-6,
            ..xy()
        };
        let on = Some(plane([0.0, 0.0, -1.0], [3.0, 1.0, 0.0]));
        let off = Some(plane([0.0, 0.0, 1.0], [0.0, 0.0, 4.0]));
        assert_eq!(faces_on_plane(&[on, off], &close, &region), Some(1));
        let none = Pull {
            direction: Vec3::new(0.0, 0.0, 0.0),
            ..close
        };
        assert_eq!(
            faces_on_plane(&[on, off], &none, &region),
            None,
            "no direction"
        );
        // A plane at 5e-8 rad to XY through the origin: within 2.5e-7 mm of it over a box 10 mm
        // across about the origin, but 5e-4 mm above it at x = 10,000 mm; in the plane only over
        // a body near the origin, however close its given point is.
        let slant = Some(plane([-5e-8, 0.0, 1.0], [0.0, 0.0, 0.0]));
        assert_eq!(faces_on_plane(&[slant], &close, &region), Some(1));
        let far =
            Extent3d::from_points(Vec3::new(9995.0, -5.0, -5.0), Vec3::new(10005.0, 5.0, 5.0));
        assert_eq!(faces_on_plane(&[slant], &close, &far), Some(0));
        assert_eq!(faces_on_plane(&[on], &close, &far), Some(1));
        // with no tolerance, only the plane given by the pull's own numbers is surely in it (any
        // other is known only to its rounding), and an axis exactly in it still has the plane cut
        // through it
        let exact = Pull {
            on_plane: 0.0,
            ..xy()
        };
        let itself = Some(plane([0.0, 0.0, 1.0], [0.0, 0.0, 0.0]));
        assert_eq!(faces_on_plane(&[itself, off], &exact, &region), Some(1));
        let lying = Some(cylinder([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 3.0));
        assert_eq!(lie(lying.as_ref(), &exact), Lie::CutThroughAxis);
        // at the parting plane's own tolerance, 1e-9 times the body's size: a face exactly in the
        // plane counts over a body at the origin, and one 1.1e-8 mm off it doesn't
        let fine = Pull {
            on_plane: 1e-8,
            ..xy()
        };
        let just_off = Some(plane([0.0, 0.0, 1.0], [0.0, 0.0, 1.1e-8]));
        assert_eq!(faces_on_plane(&[on, just_off], &fine, &region), Some(1));
        // a direction so short its square underflows is still a direction
        let tiny = Pull {
            direction: Vec3::new(0.0, 0.0, 1e-200),
            ..close
        };
        assert_eq!(faces_on_plane(&[on, off], &tiny, &region), Some(1));
    }

    /// Tangency: a cylinder and a plane along its side, a torus and the coaxial cylinder its
    /// tube meets, and a torus and a plane touching its tube; and two pieces of one plane are
    /// one plane.
    #[test]
    fn tangent_surfaces_and_one_plane_in_pieces() {
        let side = cylinder([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 3.0);
        let flat = plane([1.0, 0.0, 0.0], [3.0, 7.0, 0.0]);
        let torus = Analytic::Torus {
            centre: Vec3::new(0.0, 0.0, 5.0),
            axis: Vec3::new(0.0, 0.0, 1.0),
            major: 2.0,
            minor: 1.0,
        };
        let top = plane([0.0, 0.0, 1.0], [0.0, 0.0, 6.0]);
        assert!(tangent(&side, &flat) && tangent(&flat, &side));
        assert!(tangent(&torus, &side) && tangent(&side, &torus));
        assert!(tangent(&torus, &top) && tangent(&top, &torus));
        assert!(!tangent(&flat, &top));
        let tol = 1e-6;
        let around = |centre: [f64; 3], half: f64| {
            let c = Vec3::new(centre[0], centre[1], centre[2]);
            let h = Vec3::new(half, half, half);
            Extent3d::from_points(c - h, c + h)
        };
        let small = around([0.0, 0.0, 6.0], 10.0);
        assert!(same_plane(
            &plane([0.0, 0.0, 1.0], [0.0, 0.0, 6.0]),
            &plane([0.0, 0.0, -1.0], [4.0, 2.0, 6.0]),
            tol,
            &small
        ));
        assert!(!same_plane(
            &plane([0.0, 0.0, 1.0], [0.0, 0.0, 6.0]),
            &plane([0.0, 0.0, 1.0], [0.0, 0.0, 5.0]),
            tol,
            &small
        ));
        // the same two pairs far from the origin: one plane stays one, 1 mm apart stays two, and
        // 0.05 mm apart is two planes too
        let far = 1e8;
        let distant = around([0.0, 0.0, far], 10.0);
        assert!(same_plane(
            &plane([0.0, 0.0, 1.0], [0.0, 0.0, far]),
            &plane([0.0, 0.0, 1.0], [3.0, 1.0, far]),
            tol,
            &distant
        ));
        assert!(!same_plane(
            &plane([0.0, 0.0, 1.0], [0.0, 0.0, far]),
            &plane([0.0, 0.0, 1.0], [0.0, 0.0, far + 1.0]),
            tol,
            &distant
        ));
        assert!(!same_plane(
            &plane([0.0, 0.0, 1.0], [0.0, 0.0, 1e6]),
            &plane([0.0, 0.0, 1.0], [0.0, 0.0, 1e6 + 0.05]),
            tol,
            &around([0.0, 0.0, 1e6], 10.0)
        ));
        // two planes through one point, 5e-7 rad apart: 5e-4 mm apart at the corners of a box
        // 2 m across, so one plane at a tolerance just above that and two just below it; over a
        // box 20 mm across they are 5e-6 mm apart
        let tilted = plane([5e-7, 0.0, 1.0], [0.0, 0.0, 6.0]);
        let level = plane([0.0, 0.0, 1.0], [0.0, 0.0, 6.0]);
        let wide = around([0.0, 0.0, 6.0], 1000.0);
        assert!(same_plane(&level, &tilted, 5.1e-4, &wide));
        assert!(!same_plane(&level, &tilted, 4.9e-4, &wide));
        assert!(same_plane(&level, &tilted, 5.1e-6, &small));
        assert!(!same_plane(&level, &tilted, 4.9e-6, &small));
        // One plane given by two points a billion millimetres from a box 20 mm across, as the
        // foot of the world origin can be: their rounding alone is some 6e-6 mm there, so they
        // are surely one plane at 1e-4 mm, but not at 1e-6 mm, finer than they are known to.
        let foot = plane([0.0, 0.0, 1.0], [-1e9, 0.0, 6.0]);
        let other = plane([0.0, 0.0, 1.0], [0.0, 1e9, 6.0]);
        assert!(same_plane(&foot, &other, 1e-4, &small));
        assert!(!same_plane(&foot, &other, 1e-6, &small));
        // Oblique planes given by points far from the box, about 1.08e-5 mm and 4.1e-7 mm apart
        // there: two planes, not one, at tolerances below that, however their points round.
        let cube = around([0.0, 0.0, 0.0], 10.0);
        assert!(!same_plane(
            &plane([1.0, 1.0, 0.0], [0.0, 0.0, 0.0]),
            &plane([1.0, 1.0, 0.0], [1e11, -99_999_999_999.999_98, 0.0]),
            3.46e-6,
            &cube
        ));
        let unit_cube = around([0.0, 0.0, 0.0], 1.0);
        assert!(!same_plane(
            &plane([1.0, 1.0, 1.0], [1e10, -1.25e9, -8.75e9]),
            &plane([1.0, 1.0, 1.0], [1e10, -1_249_999_999.999_999_3, -8.75e9]),
            12f64.sqrt() * 1e-7,
            &unit_cube
        ));
        assert!(!same_plane(
            &plane([0.6, 0.8, 0.0], [4e15, -3e15, 0.0]),
            &plane([0.6, 0.8, 0.0], [0.0, 0.0, 0.0]),
            1e-6,
            &small
        ));
    }

    /// Faces on one plane share the first face of their group, and every face of a group lies on
    /// that face's plane, whatever their order: three parallel faces 0, 0.75 and 1.5 tolerances
    /// apart make two groups in that order, and one when the middle one comes first (both others
    /// lie within a tolerance of it); a face never points at another that is itself in a group.
    #[test]
    fn plane_groups_name_a_face_every_face_of_the_group_lies_on() {
        let k = Kernel::new(&crate::KernelOptions::default());
        let tol = 1e-3;
        let region = Extent3d::from_points(Vec3::new(-5.0, -5.0, -5.0), Vec3::new(5.0, 5.0, 5.0));
        let at = |z: f64| Some(plane([0.0, 0.0, 1.0], [0.0, 0.0, z]));
        let groups =
            plane_groups(&k, &[at(0.0), at(0.75 * tol), at(1.5 * tol)], tol, &region).unwrap();
        assert_eq!(groups, vec![Some(0), Some(0), Some(2)]);
        let groups =
            plane_groups(&k, &[at(0.75 * tol), at(0.0), at(1.5 * tol)], tol, &region).unwrap();
        assert_eq!(groups, vec![Some(0), Some(0), Some(0)]);
        for (i, g) in groups.iter().enumerate() {
            let g = g.unwrap();
            assert_eq!(
                groups[g],
                Some(g),
                "face {i}'s group starts at a face of its own group"
            );
        }
        let groups = plane_groups(
            &k,
            &[
                None,
                at(0.0),
                Some(cylinder([0.0; 3], [1.0, 0.0, 0.0], 1.0)),
            ],
            tol,
            &region,
        )
        .unwrap();
        assert_eq!(groups, vec![None, Some(1), None]);
    }

    /// A round kept in two pieces (split at its seam), each meeting one of two opposite planes:
    /// neither piece alone is a full round, both are with the other piece's plane.
    #[test]
    fn a_round_in_two_pieces_is_a_full_round_over_both() {
        let surfaces = vec![
            Some(cylinder([0.0, 0.0, 10.0], [0.0, 1.0, 0.0], 20.0)),
            Some(cylinder([0.0, 0.0, 10.0], [0.0, 1.0, 0.0], 20.0)),
            Some(plane([1.0, 0.0, 0.0], [20.0, 0.0, 0.0])),
            Some(plane([-1.0, 0.0, 0.0], [-20.0, 0.0, 0.0])),
        ];
        let meets = |face| {
            vec![Tangent {
                face,
                shares_edge: true,
            }]
        };
        let tangents = vec![meets(2), meets(3), Vec::new(), Vec::new()];
        assert!(!full_round(&met(&surfaces, 0, &tangents[0]), 0));
        assert!(!full_round(&met(&surfaces, 1, &tangents[1]), 1));
        assert!(full_round_in_pieces(&surfaces, 0, &[1], &tangents));
        assert!(full_round_in_pieces(&surfaces, 1, &[0], &tangents));
        // a piece meeting no plane adds none
        let lone = vec![meets(2), Vec::new(), Vec::new(), Vec::new()];
        assert!(!full_round_in_pieces(&surfaces, 0, &[1], &lone));
    }

    /// A full-round end only between planes it meets along an edge: a quarter round between
    /// z = -2 and x = 2 is no end because some other face lies in z = 2.
    #[test]
    fn a_full_round_end_meets_both_planes() {
        let surfaces = [
            Some(cylinder([0.0, 0.0, 0.0], [0.0, 1.0, 0.0], 2.0)),
            Some(plane([0.0, 0.0, -1.0], [0.0, 0.0, -2.0])),
            Some(plane([1.0, 0.0, 0.0], [2.0, 0.0, 0.0])),
            Some(plane([0.0, 0.0, 1.0], [0.0, 0.0, 2.0])),
        ];
        assert!(
            full_round(&surfaces, 0),
            "as surfaces alone, the far plane makes it an end"
        );
        let meets = |face, shares_edge| Tangent { face, shares_edge };
        let quarter = [meets(1, true), meets(2, true), meets(3, false)];
        assert!(!full_round(&met(&surfaces, 0, &quarter), 0));
        let end = [meets(1, true), meets(2, true), meets(3, true)];
        assert!(full_round(&met(&surfaces, 0, &end), 0));
    }

    /// A missing answer about the geometry reads as none; a cancel, a call the kernel doesn't
    /// support (an unknown face-use orientation) and a dangling id are passed on as errors.
    #[test]
    fn only_a_missing_answer_reads_as_none() {
        let off_face: Result<()> = Err(SolidError::invalid_input("test", "a point off the face"));
        assert!(matches!(answer(off_face), Ok(None)));
        let fine: Result<u8> = Ok(3);
        assert!(matches!(answer(fine), Ok(Some(3))));
        for e in [
            SolidError::cancelled("test"),
            SolidError::Unsupported {
                operation: "test",
                reason: "an unknown face-use orientation",
            },
        ] {
            let r: Result<()> = Err(e);
            assert!(answer(r).is_err());
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
