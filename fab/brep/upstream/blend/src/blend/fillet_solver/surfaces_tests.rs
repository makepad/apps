
    use super::*;
    use crate::blend::fillet_custom_solver::SurfaceId;
    use crate::blend::fillet_geom::p1::{FilletBrep, FilletGeomId, FilletGeomType, FilletSolverId};
    use crate::math::Point3;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::surface::offset_surface::SS_UNKNOWN;

    fn offset(k: &Kernel, distance: f64) -> OffsetSurface {
        let net = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(0.0, 1.0, 0.0, NOW),
            ],
            vec![
                CPoint::new(1.0, 0.0, 0.0, NOW),
                CPoint::new(1.0, 1.0, 0.0, NOW),
            ],
        ];
        let nurb = crate::nurbs::srf_basic::Surface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        OffsetSurface::new(
            k,
            distance,
            Surface::from(BSplineSurface::from_nurb(nurb, false)),
            SurfaceId::Free(8),
            SS_UNKNOWN,
        )
        .unwrap()
    }

    fn actual(k: &Kernel) -> ConstantRadiusAssistedFs {
        ConstantRadiusAssistedFs::from_parts(
            1e-5,
            1e-3,
            0.01,
            [0.5, 0.5],
            [Some(offset(k, 99.0)), Some(offset(k, 101.0))],
            [-1.0, -1.0],
            [None, None],
        )
    }

    fn geometry(k: &Kernel) -> FilletGeom {
        let mut geometry = FilletGeom::new(k, None, FilletGeomType::Default).unwrap();
        geometry.solver = Some(FilletSolverId(37));
        geometry.off_surfs = [Some(offset(k, 7.0)), Some(offset(k, 8.0))];
        geometry
    }

    #[test]
    fn selected_objects_and_nested_jacobian_writes_stay_in_actual_geometry() {
        let k = Kernel::default();
        let mut actual = actual(&k);
        actual
            .solver
            .set_fillet_geom_for_surfaces(Some(FilletGeomId(57)));
        let mut geometry = geometry(&k);
        let selected = std::ptr::from_ref(geometry.off_surfs[0].as_ref().unwrap());
        let mut view = GeometrySolver {
            actual: &mut actual,
            geometry: &mut geometry,
        };
        assert!(std::ptr::eq(
            view.solver_surface(0).unwrap().unwrap(),
            selected
        ));
        assert_eq!(
            view.solver_surface(0).unwrap().unwrap().offset_distance(),
            7.0
        );
        let mut load = JacobianLoad {
            rail_index: 0,
            surface1: None,
            surface2: None,
            surf1_offset: 0,
            surf2_offset: 0,
            x: &[0.25, 0.75, 0.25, 0.75],
        };
        let mut equations = 0;
        let mut parameters = 0;
        assert!(view
            .load_jacobian(
                &k,
                &mut equations,
                &mut parameters,
                &mut load,
                &mut [0.0; 3],
                None
            )
            .unwrap());
        assert_eq!(
            view.solver_surface(0).unwrap().unwrap().offset_distance(),
            -0.5
        );
        assert_eq!(
            view.solver_surface(1).unwrap().unwrap().offset_distance(),
            -0.5
        );
        assert_eq!(
            view.actual.solver.surfaces[0]
                .as_ref()
                .unwrap()
                .surface
                .offset_distance(),
            99.0
        );
        assert_eq!(
            view.actual.solver.surfaces[1]
                .as_ref()
                .unwrap()
                .surface
                .offset_distance(),
            101.0
        );
        assert_eq!(
            view.actual.solver.fillet_geom_for_surfaces(),
            Some(FilletGeomId(57))
        );
        assert_eq!(equations, 3);
        assert_eq!(parameters, 4);
    }

    #[test]
    fn actual_geometry_context_is_restored_on_target_lookup_failure() {
        let k = Kernel::default();
        let mut actual = actual(&k);
        let saved = Some(FilletGeomId(57));
        actual.solver.set_fillet_geom_for_surfaces(saved);
        let mut pseudo = FilletBrep::new();
        let g = pseudo.add_geom(geometry(&k));
        let error = pseudo
            .rail_edgeuse_intersect_with_geometry(
                &k,
                g,
                &mut actual,
                &mut Brep::new(),
                0,
                EdgeuseId::from_index(0),
                0.5,
                &mut TsectPnt::default(),
            )
            .unwrap_err();
        assert!(!error.is_unported(), "{error:?}");
        assert_eq!(actual.solver.fillet_geom_for_surfaces(), saved);
        assert_eq!(
            actual.solver.surfaces[0]
                .as_ref()
                .unwrap()
                .surface
                .offset_distance(),
            99.0
        );
        assert_eq!(
            pseudo.geom(g).unwrap().off_surfs[0]
                .as_ref()
                .unwrap()
                .offset_distance(),
            7.0
        );
        assert_eq!(
            pseudo.geom_mut(g).unwrap().off_surfs[0]
                .as_mut()
                .unwrap()
                .surface
                .evaluate_point_extending(&k, Point2::new(0.25, 0.75))
                .unwrap(),
            Point3::new(0.25, 0.75, 7.0)
        );
    }

    fn distance(slot: Option<&OffsetSurfaceSlot>) -> Option<f64> {
        slot.map(|slot| slot.surface.offset_distance())
    }

    #[test]
    fn get_and_set_surface_reach_the_lent_geometry_surfaces() {
        let k = Kernel::default();
        let mut solver = FilletSolver::new(1e-5, 1e-3, 0.01);
        solver.surfaces = [
            Some(OffsetSurfaceSlot {
                key: 1,
                surface: offset(&k, 99.0),
            }),
            None,
        ];
        let mut pseudo = FilletBrep::new();
        let g = pseudo.add_geom(geometry(&k));
        let other = pseudo.add_geom(geometry(&k));
        pseudo.geom_mut(other).unwrap().off_surfs = [Some(offset(&k, 3.0)), None];

        // SetFilletGeomForSurfaces without its surfaces in the solver: refused
        solver.set_fillet_geom_for_surfaces(Some(g));
        assert!(matches!(
            solver.surface(0),
            Err(SolidError::InvalidInput { .. })
        ));
        solver.set_fillet_geom_for_surfaces(None);

        let r = with_geometry_surfaces(&mut solver, &mut pseudo, g, |fs, pseudo| {
            let s = fs.solver_mut();
            assert_eq!(s.fillet_geom_for_surfaces(), Some(g));
            // GetSurface -> m_pFGForSurfaces->GetOffsetSurface
            assert_eq!(distance(s.surface(0)?), Some(7.0));
            assert_eq!(distance(s.surface(1)?), Some(8.0));
            assert!(pseudo.geom(g)?.off_surfs.iter().all(Option::is_none));
            // SetSurface -> m_pFGForSurfaces->SetOffsetSurface
            s.set_surface(
                1,
                Some(OffsetSurfaceSlot {
                    key: 5,
                    surface: offset(&k, 9.0),
                }),
            )?;
            assert_eq!(distance(s.surface(1)?), Some(9.0));
            assert!(s.set_surface(2, None).is_err());
            // the same geometry again (a nested ReCalcFilletGeom/RailEdgeuseIntersect)
            with_geometry_surfaces(fs, pseudo, g, |fs, _| {
                assert_eq!(distance(fs.solver().surface(0)?), Some(7.0));
                assert_eq!(distance(fs.solver().surface(1)?), Some(9.0));
                Ok(())
            })?;
            // another geometry, then back to this one
            with_geometry_surfaces(fs, pseudo, other, |fs, _| {
                assert_eq!(fs.solver().fillet_geom_for_surfaces(), Some(other));
                assert_eq!(distance(fs.solver().surface(0)?), Some(3.0));
                // no surface for the rail: GetOffsetSurface's fallback recurses (UB-204)
                assert!(matches!(
                    fs.solver().surface(1),
                    Err(SolidError::InvalidInput { .. })
                ));
                Ok(())
            })?;
            assert_eq!(fs.solver().fillet_geom_for_surfaces(), Some(g));
            assert_eq!(distance(fs.solver().surface(1)?), Some(9.0));
            Ok(())
        });
        r.unwrap();
        assert_eq!(solver.fillet_geom_for_surfaces(), None);
        assert_eq!(solver.lent_geometry, None);
        assert_eq!(distance(solver.surface(0).unwrap()), Some(99.0));
        assert!(solver.surface(1).unwrap().is_none());
        let back = &pseudo.geom(g).unwrap().off_surfs;
        assert_eq!(
            back[0].as_ref().map(OffsetSurface::offset_distance),
            Some(7.0)
        );
        assert_eq!(
            back[1].as_ref().map(OffsetSurface::offset_distance),
            Some(9.0)
        );
        let back = &pseudo.geom(other).unwrap().off_surfs;
        assert_eq!(
            back[0].as_ref().map(OffsetSurface::offset_distance),
            Some(3.0)
        );
    }

    #[test]
    fn base_solver_geometry_context_resolves_offsets_and_guards_ub_204() {
        let k = Kernel::default();
        let mut solver = FilletSolver::new(1e-5, 1e-3, 0.01);
        let saved = Some(FilletGeomId(91));
        solver.set_fillet_geom_for_surfaces(saved);

        let mut pseudo = FilletBrep::new();
        let g = pseudo.add_geom(geometry(&k));
        let err = pseudo
            .rail_edgeuse_intersect_with_geometry(
                &k,
                g,
                &mut solver,
                &mut Brep::new(),
                0,
                EdgeuseId::from_index(0),
                0.5,
                &mut TsectPnt::default(),
            )
            .unwrap_err();
        assert!(!err.is_unported(), "{err:?}");
        assert_eq!(solver.fillet_geom_for_surfaces(), saved);

        pseudo.geom_mut(g).unwrap().off_surfs[1] = None;
        let ub = pseudo
            .rail_edgeuse_intersect_with_geometry(
                &k,
                g,
                &mut solver,
                &mut Brep::new(),
                0,
                EdgeuseId::from_index(0),
                0.5,
                &mut TsectPnt::default(),
            )
            .unwrap_err();
        assert!(matches!(ub, SolidError::InvalidInput { .. }), "{ub:?}");
        assert_eq!(solver.fillet_geom_for_surfaces(), saved);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
