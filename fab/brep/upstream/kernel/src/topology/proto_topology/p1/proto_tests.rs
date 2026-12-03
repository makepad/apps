
    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct H(usize, ClassObjectKind);

    impl ClassObject for H {
        fn class_kind(&self) -> ClassObjectKind {
            self.1
        }
    }

    fn manager(k: &Kernel) -> ProtoTopologyManager<H> {
        let b = H(100, ClassObjectKind::Other);
        let e = Brep::new();
        ProtoTopologyManager::new(k, (b, &e), (b, &e), b, 1e-5, 1e-3, -1.0).unwrap()
    }

    /// Unlisting what is not listed is an `SM_ERR` that says so.
    #[test]
    fn unlisting_a_missing_entry_is_a_typed_failure() {
        let k = Kernel::default();
        let mut m = manager(&k);
        let pv = m.new_proto_vertex(Point3::ZERO, 1e-5).unwrap();
        let e = m
            .proto_vertex_mut(pv)
            .unwrap()
            .remove_vertex_definition(VertexDefId::from_index(7))
            .unwrap_err();
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(e.topology_failure(), Some(&TopologyFailure::NotOnOwnerList));
        let e = m
            .remove_proto_vertex(ProtoVertexId::from_index(99))
            .unwrap_err();
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(e.topology_failure(), Some(&TopologyFailure::NotOnOwnerList));
    }

    /// An entry the caller names that is not on the list, or a proto vertex that is
    /// neither end of the proto edge, is the caller's argument: class `invalid_input`,
    /// with the status upstream reports (`SM_ERR`).
    #[test]
    fn a_list_entry_or_end_the_caller_names_wrongly_is_invalid_input() {
        use crate::error::{ErrorKind, SM_ERR};
        let k = Kernel::default();
        let mut m = manager(&k);
        let pv = m.new_proto_vertex(Point3::ZERO, 1e-5).unwrap();
        let other = m.new_proto_vertex(Point3::X, 1e-5).unwrap();
        let pe = m
            .new_proto_edge(&k, Some(pv), None, Extent1d::from_raw(0.0, 1.0))
            .unwrap();
        let unlisted = TopologyFailure::NotOnOwnerList;
        let errors = [
            (
                m.proto_vertex_mut(pv)
                    .unwrap()
                    .remove_vertex_definition(VertexDefId::from_index(7))
                    .unwrap_err(),
                unlisted,
            ),
            (
                m.proto_vertex_mut(pv)
                    .unwrap()
                    .remove_proto_edge(ProtoEdgeId::from_index(7))
                    .unwrap_err(),
                unlisted,
            ),
            (
                m.proto_edge_mut(pe)
                    .unwrap()
                    .remove_edge_definition(EdgeDefId::from_index(7))
                    .unwrap_err(),
                unlisted,
            ),
            (
                m.proto_edge_mut(pe)
                    .unwrap()
                    .remove_proto_vertex(Some(other))
                    .unwrap_err(),
                TopologyFailure::ProtoVertexNotAnEnd,
            ),
            (
                m.remove_proto_vertex(ProtoVertexId::from_index(99))
                    .unwrap_err(),
                unlisted,
            ),
            (
                m.remove_proto_edge(ProtoEdgeId::from_index(99))
                    .unwrap_err(),
                unlisted,
            ),
        ];
        for (e, cause) in errors {
            assert_eq!(e.topology_failure(), Some(&cause), "{e}");
            assert_eq!(e.kind(), ErrorKind::InvalidInput, "{e}");
            assert_eq!(e.upstream_status(), Some(SM_ERR), "{e}");
            assert!(!e.is_defect(), "{e}");
        }
    }

    #[test]
    fn deleting_a_closed_proto_edge_unlinks_both_incident_entries() {
        let k = Kernel::default();
        let mut m = manager(&k);
        let vertex = m.new_proto_vertex(Point3::ZERO, 1e-5).unwrap();
        let interval = Extent1d::from_raw(0.0, 1.0);
        let gone = m
            .new_proto_edge(&k, Some(vertex), Some(vertex), interval)
            .unwrap();
        let kept = m.new_proto_edge(&k, Some(vertex), None, interval).unwrap();
        let incident = m.proto_vertex_mut(vertex).unwrap();
        incident.add_proto_edge(gone);
        incident.add_proto_edge(kept);
        incident.add_proto_edge(gone);

        assert!(m.delete_proto_edge_object(gone).is_empty());
        assert!(m.proto_edge(gone).is_none());
        assert_eq!(m.proto_vertex(vertex).unwrap().proto_edges(), &[kept]);
        assert!(m.proto_edge(kept).is_some());
        // Repeated cleanup cannot disturb the remaining live edge.
        assert!(m.delete_proto_edge_object(gone).is_empty());
        assert_eq!(m.proto_vertex(vertex).unwrap().proto_edges(), &[kept]);
        m.delete_proto_vertex_object(vertex);
        assert_eq!(m.proto_edge(kept).unwrap().start_proto_vertex(), None);
    }

    #[test]
    fn deleting_a_proto_edge_after_vertex_combination_unlinks_every_entry() {
        let k = Kernel::default();
        let mut m = manager(&k);
        let start = m.new_proto_vertex(Point3::ZERO, 1e-5).unwrap();
        let end = m.new_proto_vertex(Point3::X, 1e-5).unwrap();
        let gone = m
            .new_proto_edge(&k, Some(start), Some(end), Extent1d::from_raw(0.0, 1.0))
            .unwrap();
        m.proto_vertex_mut(start).unwrap().add_proto_edge(gone);
        m.proto_vertex_mut(end).unwrap().add_proto_edge(gone);
        m.combine_proto_vertex(start, end).unwrap();
        assert_eq!(m.proto_vertex(start).unwrap().proto_edges(), &[gone, gone]);

        m.delete_proto_edge_object(gone);
        assert!(m.proto_vertex(start).unwrap().proto_edges().is_empty());
    }

    /// Two segments crossing at an angle of 1e-9 (their determinant rounds to zero, and the
    /// closest pair the clamped solve finds is 1e-9 apart) are not proved apart, however
    /// small the radii. Regions are one place by the coincidence rule
    /// (`within_coincidence_tol`): within the larger radius, never under the contact
    /// tolerance (the system zone tolerance, 1e-5 here), and the rounding of the copies
    /// past it (`γ_32` of the coordinates' size, 1.5: 5.3e-15). Parallel segments 1.5e-5
    /// apart with radii of 1e-5 are proved apart (upstream's intersection tolerance, the
    /// radii's sum of 2e-5, took them for one); 0.9e-5 apart they are one. A radius of
    /// 3e-5 takes in a segment 2.5e-5 off whatever the other's; radii of 1e-7 still reach
    /// the contact tolerance (0.9e-5 apart: one; 1.1e-5: two). A NaN is apart.
    #[test]
    fn near_parallel_crossing_regions_are_not_proved_apart() {
        let k = Kernel::default();
        let seg = |a: Point3, b: Point3, radius: f64| DeclaredContact { a, b, radius };
        let one = seg(
            Point3::new(-1.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            1e-12,
        );
        let other = seg(
            Point3::new(-0.5, -1e-9, 0.0),
            Point3::new(1.5, 1e-9, 0.0),
            1e-12,
        );
        assert!(one.overlaps(&k, &other));
        assert!(other.overlaps(&k, &one));
        let at = |off: f64, radius: f64| {
            seg(
                Point3::new(-0.5, off, 0.0),
                Point3::new(1.5, off, 0.0),
                radius,
            )
        };
        let one = at(0.0, 1e-5);
        for (off, radius, overlaps) in [
            (1.5e-5, 1e-5, false),
            (0.9e-5, 1e-5, true),
            (2.5e-5, 3e-5, true),
            (3.1e-5, 3e-5, false),
        ] {
            let parallel = at(off, radius);
            assert_eq!(one.overlaps(&k, &parallel), overlaps, "{off:e} {radius:e}");
            assert_eq!(parallel.overlaps(&k, &one), overlaps, "{off:e} {radius:e}");
        }
        let small = at(0.0, 1e-7);
        assert!(small.overlaps(&k, &at(0.9e-5, 1e-7)));
        assert!(!small.overlaps(&k, &at(1.1e-5, 1e-7)));
        let ball = DeclaredContact::of_point(Point3::new(0.3, 1.5e-5, 0.0), 1e-5);
        assert!(!one.overlaps(&k, &ball));
        assert!(DeclaredContact::of_point(Point3::new(0.3, 0.9e-5, 0.0), 1e-5).overlaps(&k, &one));
        let nan = DeclaredContact::of_point(Point3::new(f64::NAN, 0.0, 0.0), 1.0);
        assert!(!one.overlaps(&k, &nan));
    }

    /// Two points are one proto vertex within the larger of their tolerances (the coincidence
    /// rule), not their sum: with tolerances of 1e-5 (the contact tolerance too), a point
    /// 1.5e-5 from a proto vertex is past both balls, so it is two points (the sum, 2e-5,
    /// made them one); 0.9e-5 away it is one. A proto vertex with a tolerance of 2e-5 takes a
    /// point of tolerance 1e-5 1.5e-5 away (within its own ball); 2.1e-5 away it does not.
    #[test]
    fn two_points_are_one_proto_vertex_within_the_larger_tolerance() {
        let k = Kernel::default();
        let mut m = manager(&k);
        let tol = 1e-5;
        let pv = m.new_proto_vertex(Point3::new(1.0, 2.0, 3.0), tol).unwrap();
        m.add_proto_vertex(pv);
        let at = |x: f64| Point3::new(1.0 + x, 2.0, 3.0);
        assert_eq!(
            m.find_proto_vertex_within(&k, at(1.5e-5), tol, None)
                .unwrap(),
            None
        );
        assert_eq!(
            m.find_proto_vertex_within(&k, at(0.9e-5), tol, None)
                .unwrap(),
            Some(pv)
        );
        m.proto_vertex_mut(pv).unwrap().set_raw_tolerance(2e-5);
        assert_eq!(
            m.find_proto_vertex_within(&k, at(1.5e-5), tol, None)
                .unwrap(),
            Some(pv)
        );
        assert_eq!(
            m.find_proto_vertex_within(&k, at(2.1e-5), tol, None)
                .unwrap(),
            None
        );
    }

    /// A proto vertex combined into another hands over the uncertainty regions of its
    /// points: a point that only the combined-away proto vertex's region reached is found
    /// at the survivor after the combine, as before it.
    #[test]
    fn a_combined_proto_vertex_keeps_the_regions_of_its_points() {
        let k = Kernel::default();
        let mut m = manager(&k);
        let tol = 1e-6;
        let kept = m.new_proto_vertex(Point3::ZERO, tol).unwrap();
        let gone = m
            .new_proto_vertex(Point3::new(1e-4, 0.0, 0.0), tol)
            .unwrap();
        m.add_proto_vertex(kept);
        m.add_proto_vertex(gone);
        // a crossing at `gone` known only to 4e-4 along x
        m.note_region(
            gone,
            DeclaredContact::of_crossing(
                Point3::new(1e-4, 0.0, 0.0),
                tol,
                Vec3::X,
                Some((4e-4, 0.0)),
                1e-3,
            ),
        );
        let query = Point3::new(4.5e-4, 0.0, 0.0);
        assert_eq!(
            m.find_proto_vertex_within(&k, query, tol, None).unwrap(),
            Some(gone)
        );
        m.combine_proto_vertex(kept, gone).unwrap();
        m.remove_proto_vertex(gone).unwrap();
        m.delete_proto_vertex_object(gone);
        // (no vertex definitions to average: the survivor keeps its own position)
        m.proto_vertex_mut(kept).unwrap().set_position(Point3::ZERO);
        assert_eq!(
            m.find_proto_vertex_within(&k, query, tol, None).unwrap(),
            Some(kept)
        );
        // a point the region does not reach stays apart
        let off = Point3::new(4.5e-4, 1e-4, 0.0);
        assert_eq!(
            m.find_proto_vertex_within(&k, off, tol, None).unwrap(),
            None
        );
    }

    #[test]
    fn a_forgotten_proto_edge_leaves_every_face_and_overlap_list() {
        // 93efd6d (#369): SplitIntersectingProtoEdges deleted a combined-away proto
        // edge that proto faces and other proto edges still listed
        let k = Kernel::default();
        let mut m = manager(&k);
        let ivl = Extent1d::from_raw(0.0, 1.0);
        let [kept, gone, other] = [(); 3].map(|()| m.new_proto_edge(&k, None, None, ivl).unwrap());
        for pe in [kept, gone, other] {
            m.add_proto_edge(pe);
        }
        let f1 = m.new_proto_face(None, None, &[gone, other, gone]).unwrap();
        let f2 = m.new_proto_face(None, None, &[kept, gone]).unwrap();
        m.add_proto_face(f1);
        m.add_proto_face(f2);
        m.proto_edge_mut(other).unwrap().add_overlapping_pe(gone);
        m.proto_edge_mut(kept).unwrap().add_overlapping_pe(gone);
        m.proto_edge_mut(kept).unwrap().add_overlapping_pe(other);
        let coinc = |m: &ProtoTopologyManager<H>, pf| {
            m.proto_face(pf).unwrap().coinc_proto_edges().to_vec()
        };

        // the faces gone bounded are bounded by kept, once
        m.hand_over_coincident_proto_edge(kept, gone);
        assert_eq!(coinc(&m, f1), vec![gone, other, gone, kept]);
        assert_eq!(coinc(&m, f2), vec![kept, gone]);
        // unlisting alone keeps upstream's lists
        m.remove_proto_edge(gone).unwrap();
        assert_eq!(coinc(&m, f2), vec![kept, gone]);
        assert_eq!(m.proto_edges(), &[kept, other]);
        // the library's delete drops every reference first
        m.forget_proto_edge(gone);
        let _ = m.delete_proto_edge_object(gone);
        assert_eq!(coinc(&m, f1), vec![other, kept]);
        assert_eq!(coinc(&m, f2), vec![kept]);
        assert!(m.proto_edge(other).unwrap().overlapping_pes().is_empty());
        assert_eq!(m.proto_edge(kept).unwrap().overlapping_pes(), &[other]);
    }

    /// A cylinder of radius 5.25 touching the plane z = 0 along the x axis (a web running into
    /// its bend): 1.7e-6 off that line, still within a tolerance of 2.2e-4, the normals differ
    /// by 1.7e-6 / 5.25 = 3.2e-7, under the 2.2e-4 / 5.25 = 4.2e-5 a point that close can see:
    /// tangent. Two planes at right angles, and the cylinder cut by a plane through its axis's
    /// height, cross.
    #[test]
    fn a_crossing_of_a_flat_and_the_round_it_runs_into_is_not_a_crease() {
        use crate::surface::implicit::Implicit;
        let r = 5.25;
        let flat = Implicit::Plane {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vec3::new(0.0, 0.0, 1.0),
        };
        let round = Implicit::Cone {
            origin: Point3::new(0.0, 0.0, r),
            axis: Vec3::new(1.0, 0.0, 0.0),
            radius: r,
            tan_angle: 0.0,
        };
        let near = Point3::new(10.0, 1.7e-6, 0.0);
        assert_eq!(
            implicits_tangent_within(&flat, &round, near, 2.2e-4),
            Some(true)
        );
        let side = Implicit::Plane {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vec3::new(1.0, 0.0, 0.0),
        };
        assert_eq!(
            implicits_tangent_within(&flat, &side, Point3::new(0.0, 3.0, 0.0), 2.2e-4),
            Some(false)
        );
        let across = Implicit::Plane {
            origin: Point3::new(0.0, 0.0, r),
            normal: Vec3::new(0.0, 0.0, 1.0),
        };
        assert_eq!(
            implicits_tangent_within(&across, &round, Point3::new(10.0, r, r), 2.2e-4),
            Some(false)
        );
        let torus = Implicit::Torus {
            centre: Point3::new(0.0, 0.0, 0.0),
            axis: Vec3::new(0.0, 0.0, 1.0),
            major: 10.0,
            minor: 1.0,
        };
        assert_eq!(implicits_tangent_within(&flat, &torus, near, 2.2e-4), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
