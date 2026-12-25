
    use super::*;
    use crate::geom::context::MarkType;
    use crate::math::Vec3;
    use crate::surface::plane::Plane;
    use crate::topology::shell::ShellMembers;

    #[test]
    fn a_closed_face_splits_off_and_releases_only_its_own_lock() {
        let mut k = Kernel::default();
        let mut b = Brep::new();
        let region = b
            .add_region_record(Region {
                in_brep: true,
                is_void: 1,
                ..Region::default()
            })
            .unwrap();
        let shell = b
            .add_shell_record(Shell {
                region: Some(region),
                shell_type: ShellType::Faceuse,
                ..Shell::default()
            })
            .unwrap();
        b.region_mut(region).unwrap().shells.push(shell);
        let face = b.add_face_record(Face::new(shell)).unwrap();
        let first = b
            .add_faceuse_record(Faceuse {
                shell: Some(shell),
                face: Some(face),
                ..Faceuse::default()
            })
            .unwrap();
        let second = b
            .add_faceuse_record(Faceuse {
                shell: Some(shell),
                face: Some(face),
                mate: Some(first),
                ..Faceuse::default()
            })
            .unwrap();
        b.faceuse_mut(first).unwrap().mate = Some(second);
        b.face_mut(face).unwrap().faceuse = Some(first);
        b.shell_mut(shell).unwrap().members = ShellMembers::Faceuses(vec![first, second]);
        let mut outer = MarkLock::new(
            std::slice::from_mut(&mut k.context),
            0,
            MarkType::Mark.code(),
        )
        .unwrap();
        let mut state = crate::topology::brep::p2::RegionNotifyState::new(&b);
        let result = test_closure_split_region_attempt(
            &mut k,
            &mut b,
            &mut Marks::default(),
            &mut state.env(),
            true,
            first,
        );
        // both uses were distributed by the traversals: no rays, no emptied shell
        let attempt = result.unwrap();
        assert!(attempt.status.is_ok());
        assert_eq!(attempt.shell, Some(ShellId::from_index(1)));
        assert_eq!(attempt.region, Some(RegionId::from_index(1)));
        // the new region got its (default) SmTopology record
        assert_eq!(state.records.len(), 2);
        assert!(k.context.is_mark_locked(MarkType::Mark));
        assert!(!k.context.is_mark_locked(MarkType::Mark2));
        assert_eq!(b.regions().len(), 2);
        assert_eq!(b.region(RegionId::from_index(1)).unwrap().is_void(), 0);
        assert_eq!(b.region(region).unwrap().is_void(), 1);
        assert_eq!(
            b.faceuse(first).unwrap().shell,
            Some(ShellId::from_index(1))
        );
        assert_eq!(b.faceuse(second).unwrap().shell, Some(shell));
        outer.release(std::slice::from_mut(&mut k.context)).unwrap();
    }

    #[test]
    fn ignored_native_status_preserves_outputs_but_never_hides_rust_refusals() {
        let partial = || RegionSplitAttempt {
            status: Ok(()),
            shell: Some(ShellId::from_index(7)),
            region: Some(RegionId::from_index(11)),
        };
        let error = SolidError::sm_err("native::split");
        let attempt = finish_split_attempt(partial(), Err(error.clone())).unwrap();
        assert_eq!(attempt.status, Err(error));
        assert_eq!(attempt.shell, Some(ShellId::from_index(7)));
        assert_eq!(attempt.region, Some(RegionId::from_index(11)));
        for error in [
            SolidError::invalid_input(OP, "typed resolver required"),
            SolidError::unported("SmBrep::TestClosureSplitRegion", "topology.brep_p6"),
        ] {
            assert_eq!(
                finish_split_attempt(partial(), Err(error.clone())).unwrap_err(),
                error
            );
        }
    }

    #[test]
    fn missing_split_links_are_outer_errors_even_for_unchecked_callers() {
        let mut b = Brep::new();
        let seed = b.add_faceuse_record(Faceuse::default()).unwrap();
        let mut state = crate::topology::brep::p2::RegionNotifyState::default();
        let result = test_closure_split_region_attempt(
            &mut Kernel::default(),
            &mut b,
            &mut Marks::default(),
            &mut state.env(),
            true,
            seed,
        );
        assert!(matches!(result, Err(SolidError::InvalidInput { .. })));
        assert_eq!(b.shells().len(), 0);
        assert_eq!(b.regions().len(), 0);
    }

    #[test]
    fn extreme_loop_counts_fail_before_allocation_from_the_count() {
        let mut b = Brep::new();
        let region = b.add_region_record(Region::default()).unwrap();
        let surface = Surface::from(Plane::from_normal(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ));
        let options = FaceTopologyOptions {
            region: Some(region),
            edge_loops: &[usize::MAX],
            ..FaceTopologyOptions::default()
        };
        let mut state = crate::topology::brep::p2::ArenaNotifyState::new(&b);
        assert!(matches!(
            make_face_topology(
                &mut Kernel::default(),
                &mut b,
                &mut Marks::default(),
                &mut state.env(None),
                Some(surface),
                OrientType::Same,
                &options
            ),
            Err(SolidError::InvalidInput { .. })
        ));
        assert_eq!(b.faces().len(), 0);
        assert_eq!(b.loopuses().len(), 0);
    }

    fn z_plane() -> Surface {
        Surface::from(Plane::from_normal(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ))
    }

    #[test]
    fn edgeless_face_gets_a_new_shell_and_its_primary_faceuse() {
        for orientation in [OrientType::Same, OrientType::Opposite] {
            let mut k = Kernel::default();
            let mut b = Brep::new_with_infinite_region().unwrap();
            let region = b.infinite_region().unwrap();
            let mut state = crate::topology::brep::p2::ArenaNotifyState::new(&b);
            let before = k.context.current_mark(MarkType::Mark);
            let made = make_face_topology(
                &mut k,
                &mut b,
                &mut Marks::default(),
                &mut state.env(None),
                Some(z_plane()),
                orientation,
                &FaceTopologyOptions::default(),
            )
            .unwrap();
            let shell = made.shell.unwrap();
            assert_eq!(made.region, None);
            assert_eq!(b.region(region).unwrap().shells, vec![shell]);
            let face = b.face(made.face).unwrap();
            let primary = face.faceuse.unwrap();
            assert_eq!(b.faceuse(primary).unwrap().orientation, OrientType::Same);
            let ShellMembers::Faceuses(members) = &b.shell(shell).unwrap().members else {
                panic!("face-use shell expected");
            };
            assert_eq!(members.len(), 2);
            assert_eq!(b.faceuse(members[0]).unwrap().orientation, orientation);
            assert!(face.loops.is_empty());
            assert_eq!(face.tolerance, b.tolerance());
            // the mark lock claimed (and released) a new mark
            assert!(k.context.current_mark(MarkType::Mark) > before);
            assert!(!k.context.is_mark_locked(MarkType::Mark));
        }
    }

    #[test]
    fn a_shell_vertex_becomes_a_vertex_loop_and_its_shell_is_deleted() {
        let mut k = Kernel::default();
        let mut b = Brep::new_with_infinite_region().unwrap();
        let region = b.infinite_region().unwrap();
        let mut state = crate::topology::brep::p2::ArenaNotifyState::new(&b);
        let (old_shell, v) = crate::topology::brep::p9::make_shell_vertex(
            &mut b,
            None,
            Vec3::new(0.5, 0.5, 0.0),
            &mut state.env(None),
        )
        .unwrap();
        state.seed(&b);
        let made = make_face_topology(
            &mut k,
            &mut b,
            &mut Marks::default(),
            &mut state.env(None),
            Some(z_plane()),
            OrientType::Same,
            &FaceTopologyOptions {
                loop_vertices: &[v],
                ..FaceTopologyOptions::default()
            },
        )
        .unwrap();
        let shell = made.shell.unwrap();
        assert_eq!(b.region(region).unwrap().shells, vec![shell]);
        // `delete pShell`: the emptied vertex shell's record left its arena
        assert!(b.shell(old_shell).is_err());
        let uses = &b.vertex(v).unwrap().vertexuses;
        assert_eq!(uses.len(), 2);
        let face = b.face(made.face).unwrap();
        assert_eq!(face.loops.len(), 1);
        for &vu in uses {
            let VertexuseOwner::Loopuse(Some(lu)) = b.vertexuse(vu).unwrap().owner else {
                panic!("loop vertex use expected");
            };
            assert_eq!(
                b.loopuse(lu).unwrap().start,
                LoopuseStart::Vertexuse(Some(vu))
            );
            assert_eq!(b.loopuse(lu).unwrap().orientation, OrientType::Same);
        }
    }

    #[test]
    fn a_null_surface_or_region_fails_before_allocation() {
        let mut b = Brep::new();
        let mut state = crate::topology::brep::p2::ArenaNotifyState::new(&b);
        let r = make_face_topology_attempt(
            &mut Kernel::default(),
            &mut b,
            &mut Marks::default(),
            &mut state.env(None),
            Some(z_plane()),
            OrientType::Same,
            &FaceTopologyOptions::default(),
        )
        .unwrap();
        let e = r.status.unwrap_err();
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        // a B-rep without an infinite region, and no region given: the caller's body
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::NoInfiniteRegion)
        );
        assert_eq!(r.face, None);
        assert_eq!(b.faces().len(), 0);
        assert_eq!(b.shells().len(), 0);

        // a region, and no surface: the caller's argument
        let mut k = Kernel::default();
        let mut b = crate::topology::brep::p3::new_brep(&mut k, -1.0, -1.0).unwrap();
        let shells = b.shells().len();
        let mut state = crate::topology::brep::p2::ArenaNotifyState::new(&b);
        let r = make_face_topology_attempt(
            &mut k,
            &mut b,
            &mut Marks::default(),
            &mut state.env(None),
            None,
            OrientType::Same,
            &FaceTopologyOptions::default(),
        )
        .unwrap();
        let e = r.status.unwrap_err();
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.topology_failure(), Some(&TopologyFailure::NoSurfaceGiven));
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(r.face, None);
        assert_eq!(b.faces().len(), 0);
        assert_eq!(b.shells().len(), shells);
    }

    #[test]
    fn nest_ray_keeps_start_point_and_retries_opposite_only_on_start_hit() {
        let far = Point3::new(100_000.0, -200_000.0, 50_000.0);
        let ray = Vec3::new(1.0, 1.0, 1.0).unitize().unwrap();
        let zone_tol = 1e-6;
        let expected_region = RegionId::from_index(2);

        // Far from the origin, the bbox cull margin stays near the tolerance scale instead of
        // growing with EFF_ZERO_SQRT * |far| (~0.2 mm).
        let margin = nest_cull_margin(far, zone_tol);
        assert!(margin > EFF_ZERO * (1.0 + far.max_dimension()));
        assert!(margin < 1e-4, "margin {margin} too large far from origin");

        // Normal case: fires once along `ray` without retrying.
        let mut dirs = Vec::new();
        let got = fire_nest_ray(ray, zone_tol, |dir, mut state| {
            dirs.push(dir);
            state.region = Some(expected_region);
            ShellRayAttempt {
                status: Ok(()),
                state,
            }
        })
        .unwrap();
        assert_eq!(got, Some(expected_region));
        assert_eq!(dirs, vec![ray]);

        // Start-hit fallback: retries once along `-ray` (same unshifted start point) when the
        // first fire hits the target shell at its start.
        let mut retry_dirs = Vec::new();
        let got = fire_nest_ray(ray, zone_tol, |dir, mut state| {
            retry_dirs.push(dir);
            if retry_dirs.len() == 1 {
                ShellRayAttempt {
                    status: Err(SolidError::topology(
                        OP,
                        TopologyFailure::HitAtRayStart {
                            distance: 0.0,
                            tolerance: zone_tol,
                        },
                    )),
                    state,
                }
            } else {
                state.region = Some(expected_region);
                ShellRayAttempt {
                    status: Ok(()),
                    state,
                }
            }
        })
        .unwrap();
        assert_eq!(got, Some(expected_region));
        assert_eq!(retry_dirs, vec![ray, -ray]);

        // Both directions hit at start: refuses instead of stepping through the face.
        let err = fire_nest_ray(ray, zone_tol, |_dir, state| ShellRayAttempt {
            status: Err(SolidError::topology(
                OP,
                TopologyFailure::HitAtRayStart {
                    distance: -zone_tol,
                    tolerance: zone_tol,
                },
            )),
            state,
        })
        .unwrap_err();
        assert_eq!(
            err.topology_failure(),
            Some(&TopologyFailure::HitAtRayStart {
                distance: -zone_tol,
                tolerance: zone_tol,
            })
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
