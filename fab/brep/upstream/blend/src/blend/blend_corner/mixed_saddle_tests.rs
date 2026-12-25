
    use super::{mixed_saddle_plan, MixedSaddlePlan};
    use crate::kernel::{Kernel, KernelOptions};
    use crate::math::Point3;
    use crate::primitive::api_primitives::create_box;
    use crate::topology::edge;

    #[test]
    fn all_convex_equal_radii_box_corner_is_not_applicable() {
        let mut k = Kernel::new(&KernelOptions::default());
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let v0 = b.vertex_list()[0];
        let inc = crate::topology::vertex::edges(&b, v0, None).unwrap();
        assert_eq!(inc.len(), 3);
        let plan = mixed_saddle_plan(&k, &mut b, &inc, &[2.0, 2.0, 2.0]).unwrap();
        assert!(matches!(plan, MixedSaddlePlan::NotApplicable));
    }

    #[test]
    fn all_convex_three_distinct_radii_stays_not_applicable() {
        let mut k = Kernel::new(&KernelOptions::default());
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 20.0, 20.0, 20.0).unwrap();
        let v0 = b.vertex_list()[0];
        let inc = crate::topology::vertex::edges(&b, v0, None).unwrap();
        assert_eq!(inc.len(), 3);
        let plan = mixed_saddle_plan(&k, &mut b, &inc, &[2.0, 3.0, 4.0]).unwrap();
        assert!(matches!(plan, MixedSaddlePlan::NotApplicable));
    }

    #[test]
    fn all_convex_equal_pair_with_distinct_third_plans_two_passes() {
        let mut k = Kernel::new(&KernelOptions::default());
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 20.0, 20.0, 20.0).unwrap();
        let v0 = b.vertex_list()[0];
        let inc = crate::topology::vertex::edges(&b, v0, None).unwrap();
        assert_eq!(inc.len(), 3);
        for sizes in [[2.0, 2.0, 3.0], [2.0, 2.0, 1.0]] {
            let plan = mixed_saddle_plan(&k, &mut b, &inc, &sizes).unwrap();
            let MixedSaddlePlan::Passes(passes) = plan else {
                panic!("expected two passes for {sizes:?}");
            };
            let (first, first_sizes) = passes.first_pass();
            assert_eq!(first, vec![inc[2]]);
            assert_eq!(first_sizes, vec![sizes[2]]);
        }
    }

    #[test]
    fn full_round_plate_consuming_odd_edge_is_not_applicable() {
        let mut k = Kernel::new(&KernelOptions::default());
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 40.0, 30.0, 6.0).unwrap();
        let edges = b.edge_list().to_vec();
        assert_eq!(edges.len(), 12);
        let mut sizes = Vec::with_capacity(12);
        for &e in &edges {
            let (Some(s), Some(t)) = edge::start_end_vertices(&b, e).unwrap() else {
                panic!("box edge missing endpoints");
            };
            let ps = b.vertex(s).unwrap().point;
            let pt = b.vertex(t).unwrap().point;
            let is_vertical = (ps.z - pt.z).abs() > 1.0;
            sizes.push(if is_vertical { 2.0 } else { 3.0 });
        }
        let plan = mixed_saddle_plan(&k, &mut b, &edges, &sizes).unwrap();
        assert!(matches!(plan, MixedSaddlePlan::NotApplicable));
    }

    #[test]
    fn fewer_than_three_edges_or_mismatched_sizes_is_not_applicable() {
        let mut k = Kernel::new(&KernelOptions::default());
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let edges = b.edge_list().to_vec();
        let two = [edges[0], edges[1]];
        assert!(matches!(
            mixed_saddle_plan(&k, &mut b, &two, &[1.0, 1.0]).unwrap(),
            MixedSaddlePlan::NotApplicable
        ));
        let three = [edges[0], edges[1], edges[2]];
        assert!(matches!(
            mixed_saddle_plan(&k, &mut b, &three, &[1.0, 1.0]).unwrap(),
            MixedSaddlePlan::NotApplicable
        ));
        assert!(edge::start_end_vertices(&b, edges[0]).unwrap().0.is_some());
    }

    #[test]
    fn equal_radius_convex_corner_overflowing_short_upright_plans_two_passes() {
        let mut k = Kernel::new(&KernelOptions::default());
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 3.0).unwrap();
        let top_corner = b
            .vertex_list()
            .iter()
            .copied()
            .find(|&v| {
                let p = b.vertex(v).unwrap().point;
                p.x.abs() < 1e-9 && p.y.abs() < 1e-9 && (p.z - 3.0).abs() < 1e-9
            })
            .unwrap();
        let inc = crate::topology::vertex::edges(&b, top_corner, None).unwrap();
        assert_eq!(inc.len(), 3);
        let upright = inc
            .iter()
            .copied()
            .find(|&e| {
                let (Some(s), Some(t)) = edge::start_end_vertices(&b, e).unwrap() else {
                    return false;
                };
                (b.vertex(s).unwrap().point.z - b.vertex(t).unwrap().point.z).abs() > 1.0
            })
            .unwrap();

        // Below thickness (r = 2.9 < 3.0): stays on single-pass Ball.
        let below = mixed_saddle_plan(&k, &mut b, &inc, &[2.9, 2.9, 2.9]).unwrap();
        assert!(matches!(below, MixedSaddlePlan::NotApplicable));

        // At and past thickness (r = 3.0, 3.5, 5.0): upright runs in pass 1, top pair in pass 2.
        for r in [3.0, 3.5, 5.0] {
            let plan = mixed_saddle_plan(&k, &mut b, &inc, &[r, r, r]).unwrap();
            let MixedSaddlePlan::Passes(passes) = plan else {
                panic!("expected two passes for r={r}");
            };
            let (first, first_sizes) = passes.first_pass();
            assert_eq!(first, vec![upright]);
            assert_eq!(first_sizes, vec![r]);
        }

        // Top and bottom corners sharing the same upright edge at r = 3.5 must stay NotApplicable.
        let bot_corner = b
            .vertex_list()
            .iter()
            .copied()
            .find(|&v| {
                let p = b.vertex(v).unwrap().point;
                p.x.abs() < 1e-9 && p.y.abs() < 1e-9 && p.z.abs() < 1e-9
            })
            .unwrap();
        let mut both_ends = inc.clone();
        for e in crate::topology::vertex::edges(&b, bot_corner, None).unwrap() {
            if !both_ends.contains(&e) {
                both_ends.push(e);
            }
        }
        let both_sizes = vec![3.5; both_ends.len()];
        let both = mixed_saddle_plan(&k, &mut b, &both_ends, &both_sizes).unwrap();
        assert!(matches!(both, MixedSaddlePlan::NotApplicable));

        // A non-finite endpoint on the upright edge must return a typed refusal naming that edge.
        b.vertex_mut(bot_corner).unwrap().point.z = f64::NAN;
        let err = mixed_saddle_plan(&k, &mut b, &inc, &[3.5, 3.5, 3.5])
            .err()
            .expect("non-finite edge length must be refused");
        assert_eq!(err.entity(), Some(crate::error::EntityRef::Edge(upright)));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
