
    use super::*;
    use crate::topology::brep::validation::{check_brep, CheckLevel};

    #[test]
    fn heals_lifted_edge_and_displaced_vertex_on_box() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0)
                .unwrap();

        // Displace vertex 0 by 3e-4 mm (fails #0-#3, within 0.2 mm max_gap and within 1000 * tol).
        let v0 = b.vertex_list()[0];
        let old_pt = b.vertex(v0).unwrap().point;
        b.vertex_mut(v0).unwrap().point = old_pt + Vec3::new(3.0e-4, 0.0, 0.0);

        // Lift an edge's curve far from vertex 0 so Test #4 fails cleanly.
        let e_target = b
            .edge_list()
            .iter()
            .copied()
            .find(|&e| {
                let (s, t) = edge::start_end_vertices(&b, e).unwrap();
                s != Some(v0) && t != Some(v0)
            })
            .unwrap();
        let shift = crate::geom::axis2_placement::Axis2Placement::new(
            Point3::new(0.0, 0.0, 2.5e-4),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        b.edge_mut(e_target)
            .unwrap()
            .curve
            .as_mut()
            .unwrap()
            .transform(&k, &shift, None)
            .unwrap();

        let before = check_brep(&mut k, &mut b, CheckLevel::Level2).unwrap();
        assert!(!before.is_valid(), "expected Bad Gap failures before heal");

        let healed = heal_bad_gaps(&k, &mut b, 0.2).unwrap();
        assert!(!healed.moved_vertices.is_empty());
        assert!(!healed.grown_edges.is_empty());

        let after = check_brep(&mut k, &mut b, CheckLevel::Level2).unwrap();
        assert!(
            after.is_valid(),
            "expected valid brep after heal_bad_gaps, failed: {:?}",
            after
                .reports
                .reports()
                .iter()
                .chain(after.pointer_reports.reports().iter())
                .filter(|r| !r.ok)
                .collect::<Vec<_>>()
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
