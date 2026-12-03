
    use super::*;
    use crate::blend::fillet_geom::p1::{FilletEdge, FilletGeom, FilletVertex};
    use crate::intersect::point_class::PointClassType;
    use crate::math::Vec3;

    /// A corner store resolving only corner types, through `F`; a blend corner (`NByTwo`)
    /// is one closed blend meeting itself.
    struct CornerTypes<F>(F);

    impl<F: Fn(FilletCornerId) -> Result<FilletCornerType>> SplitCorners for CornerTypes<F> {
        fn corner_of_vertex(&self, _: crate::topology::VertexId) -> Option<FilletCornerId> {
            None
        }
        fn lookup(&self) -> CornerLookup<'_> {
            CornerLookup::default()
        }
        fn corner_mut(
            &mut self,
            _: FilletCornerId,
        ) -> Result<&mut crate::blend::fillet_corner::p3::FilletCorner> {
            Err(SolidError::null_pointer(OP))
        }
        fn corner_type(&self, id: FilletCornerId) -> Result<FilletCornerType> {
            (self.0)(id)
        }
        fn meets_itself(&self, id: FilletCornerId) -> Result<bool> {
            Ok((self.0)(id)? == FilletCornerType::NByTwo)
        }
    }

    struct NoOwnership;
    impl RolloverOwnership for NoOwnership {
        fn edge_owner(&self, _: EdgeId) -> Result<(ObjectRef, Option<ObjectRef>)> {
            Err(SolidError::invalid_input(OP, "unexpected owner lookup"))
        }
        fn owner_changed(
            &mut self,
            _: &mut crate::curve::curve::Curve,
            _: OwnerChange,
        ) -> Result<()> {
            Err(SolidError::invalid_input(
                OP,
                "unexpected owner notification",
            ))
        }
    }

    fn classified_rails(k: &Kernel, fb: &mut FilletBrep) -> FilletGeomId {
        let mut geom = FilletGeom::new(k, None, FilletGeomType::Default).unwrap();
        for i in 0..2 {
            let a = fb.brep_mut().add_vertex(Vec3::ZERO).unwrap();
            let b = fb.brep_mut().add_vertex(Vec3::X).unwrap();
            let edge = fb.brep_mut().add_edge(a, b).unwrap();
            let vu = fb
                .brep_mut()
                .add_vertexuse_record(crate::topology::Vertexuse {
                    vertex: Some(a),
                    ..crate::topology::Vertexuse::default()
                })
                .unwrap();
            let eu = fb
                .brep_mut()
                .add_edgeuse_record(crate::topology::Edgeuse {
                    edge: Some(edge),
                    vertexuse: Some(vu),
                    ..crate::topology::Edgeuse::default()
                })
                .unwrap();
            fb.brep_mut().edge_mut(edge).unwrap().edgeuses.push(eu);

            fb.insert_fillet_vertex(a, FilletVertex::new(k, Some(FilletCornerId(42 + i as u32))));
            let mut record = FilletEdge::with_corner(None);
            let mut cc = CurveClassification::new(k);
            cc.set_size(k, 1).unwrap();
            cc.at_mut(0)
                .unwrap()
                .mid
                .set_class_object(PointClassType::Edge, Some(EntityRef::Edge(edge)));
            record.set_indexed_curve_class(Some(&cc)).unwrap();
            fb.insert_fillet_edge(edge, record);
            geom.set_rail(i, Some(edge));
        }
        fb.add_geom(geom)
    }

    #[test]
    fn resolver_is_lazy_and_failure_preserves_caller_output() {
        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let id = classified_rails(&k, &mut fb);
        let mut solver = FilletSolver::new(1e-5, 1e-3, 1e-3);
        let mut target = Brep::new();
        let mut adjusted = vec![FilletCornerId(9), FilletCornerId(9)];
        solver
            .process_roll_over(
                &k,
                &mut target,
                &mut fb,
                id,
                &mut CornerTypes(|_| panic!("known rails must not resolve a corner")),
                &mut adjusted,
                &mut NoOwnership,
            )
            .unwrap();
        let rail = fb.geom(id).unwrap().rail(1).unwrap();
        fb.fillet_edge_mut(rail)
            .unwrap()
            .curve_class
            .as_mut()
            .unwrap()
            .at_mut(0)
            .unwrap()
            .mid
            .set_class_object(PointClassType::Unknown, None);
        let refusal = SolidError::invalid_input(OP, "unresolved corner");
        let result = solver.process_roll_over(
            &k,
            &mut target,
            &mut fb,
            id,
            &mut CornerTypes(|corner| {
                assert_eq!(corner, FilletCornerId(42));
                Err(refusal.clone())
            }),
            &mut adjusted,
            &mut NoOwnership,
        );
        assert_eq!(result, Err(refusal));
        assert_eq!(adjusted, [FilletCornerId(9), FilletCornerId(9)]);
        let result = solver.process_roll_over(
            &k,
            &mut target,
            &mut fb,
            id,
            &mut CornerTypes(|_| Ok(FilletCornerType::NByTwo)),
            &mut adjusted,
            &mut NoOwnership,
        );
        assert_eq!(
            result,
            Err(SolidError::invalid_input(
                "blend::fillet_solver::p3",
                "solver without edge use",
            ))
        );
    }

    /// A rail crossing a side edge that joins both ends of the filleted edge (a loop of two
    /// edges) is judged at the end nearer the crossing only. The filleted edge runs along x
    /// from 0 to 10; a rail beside it at y = 1 that leaves its face at x = 4 and comes back
    /// at x = 6, heading +x, is past neither end, so its run off the face is judged.
    #[test]
    fn a_side_edge_crossing_on_a_loop_of_two_edges_is_judged_at_its_nearer_end() {
        let jets = [(Vec3::ZERO, Vec3::X), (Vec3::new(10.0, 0.0, 0.0), Vec3::X)];
        let both = [0, 1];
        let at = |x: f64| Vec3::new(x, 1.0, 0.0);
        // mid-edge: leaving near the start heading in, coming back near the end heading out
        assert_eq!(
            rails_fit::crossing_end(&both, jets, at(4.0), Vec3::X, true),
            None
        );
        assert_eq!(
            rails_fit::crossing_end(&both, jets, at(6.0), Vec3::X, false),
            None
        );
        // near an end, heading past it: leaving out past the end, coming back in past the start
        assert_eq!(
            rails_fit::crossing_end(&both, jets, at(9.5), Vec3::X, true),
            Some(1)
        );
        assert_eq!(
            rails_fit::crossing_end(&both, jets, at(0.5), Vec3::X, false),
            Some(0)
        );
        // a side edge at one end only: that end, by the heading alone (an end face sloping
        // back over the face is crossed before the end's cross section)
        assert_eq!(
            rails_fit::crossing_end(&[1], jets, at(4.0), Vec3::X, true),
            Some(1)
        );
        assert_eq!(
            rails_fit::crossing_end(&[1], jets, at(4.0), -Vec3::X, true),
            None
        );
        assert_eq!(
            rails_fit::crossing_end(&[], jets, at(9.5), Vec3::X, true),
            None
        );
    }

    /// The radial sector test at a crossing refuses a non-finite dot product, which a
    /// negated convex check would classify as concave and so as material-bounding.
    #[test]
    fn a_non_finite_radial_sector_dot_is_refused_not_concave() {
        assert_eq!(rails_fit::concave_from_dots(0.5, 0.5).ok(), Some(false));
        assert_eq!(rails_fit::concave_from_dots(-0.5, 0.5).ok(), Some(true));
        assert!(rails_fit::concave_from_dots(f64::NAN, 0.5).is_err());
        assert!(rails_fit::concave_from_dots(0.5, f64::NAN).is_err());
        assert!(rails_fit::concave_from_dots(f64::INFINITY, 0.5).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
