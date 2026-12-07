
    use super::*;

    #[test]
    fn a_matching_polygon_needs_analytic_provenance_to_become_a_circle() {
        let points: Vec<_> = (0..12)
            .map(|k| {
                let a = std::f64::consts::TAU * f64::from(k) / 12.;
                [14. + 2. * det::cos(a), 20. + 2. * det::sin(a)]
            })
            .collect();
        let placement = Placement::default();
        let literal = ProfileExtrusion {
            profile: &points,
            holes: &[],
            analytic_rings: &[],
            depth_mm: 6.,
            direction: [0., 0., -1.],
            placement: &placement,
        };
        let sweep = prism(&literal, 100., 12).unwrap();
        assert_eq!((sweep.start, sweep.end), (-6., 0.));
        assert!(matches!(sweep.regions[0].outer, Ring::Polygon(_)));
        let analytic = ProfileExtrusion {
            analytic_rings: &[true],
            ..literal
        };
        let circle = &prism(&analytic, 100., 12).unwrap().regions[0].outer;
        assert!(matches!(circle, Ring::Circle { radius, .. } if (*radius - 2.).abs() < 1e-12));
        let oblique = ProfileExtrusion {
            direction: [1., 0., 1.],
            ..analytic
        };
        assert_eq!(prism(&oblique, 100., 12), Err(SweepRefusal::Oblique));
    }

    #[test]
    fn opposed_openings_on_the_same_slab_keep_their_placed_regions() {
        let placement = Placement::default();
        let ring = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
        let host = ProfileExtrusion {
            profile: &ring,
            holes: &[],
            analytic_rings: &[],
            depth_mm: 10.,
            direction: [0., 0., 1.],
            placement: &placement,
        };
        let reverse = Placement {
            origin: [5., 0., 10.],
            z_axis: [0., 0., -1.],
            ..placement.clone()
        };
        let openings = slabs(
            &host,
            [
                host,
                ProfileExtrusion {
                    placement: &reverse,
                    ..host
                },
            ],
            36,
        )
        .unwrap();
        assert_eq!(openings.len(), 1);
        assert_eq!(openings[0].regions.len(), 2);
        assert_eq!((openings[0].start, openings[0].end), (0., 10.));
        assert!(
            matches!(&openings[0].regions[1].outer, Ring::Polygon(p) if p.contains(&[6., -1.]))
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
