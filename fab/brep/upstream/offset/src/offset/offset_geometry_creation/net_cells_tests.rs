
    use super::*;
    use crate::blend::fillet_section::interval::Ivl;
    use crate::geom::extent2d::Extent2d;
    use crate::nurbs::b_spline_surface::{BSplineSurface as S, BSplineSurfaceForm};
    use crate::nurbs::math::{CPoint, NOW, NOZ};
    use crate::surface::surface::{Surface, SurfaceKind};

    fn sheet() -> S {
        let rows: Vec<_> = (0..=4)
            .map(|u| {
                (0..=3)
                    .map(|v| {
                        let w = 1.0 + f64::from(u + v);
                        CPoint {
                            x: f64::from(u) * w,
                            y: f64::from(v) * w,
                            z: 0.0,
                            w,
                        }
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        let uk = [0., 0., 1., 2., 3., 4., 4.];
        let vk = [0., 0., 1., 2., 3., 3.];
        S::from_data(4, 3, 1, 1, 6, 5, &rows, &uk, &vk).unwrap()
    }
    fn query(
        s: &S,
        uv: Extent2d,
        x: Ivl,
        y: Ivl,
        z: Ivl,
        budget: usize,
    ) -> Option<Vec<[usize; 2]>> {
        select_cells(&Kernel::default(), s, uv, [x, y, z], budget)
            .map(|result| result.expect("finite synthetic query"))
            .map(|hits| hits.cells.into_iter().map(|(_, ij)| ij).collect())
    }

    #[test]
    fn affine_cell_and_the_homogeneous_weights_are_preserved() {
        let full = Extent2d::from_bounds(0., 0., 4., 3.);
        let sheet = sheet();
        let x = Ivl::from(1.5);
        let y = Ivl::from(1.4);
        let z = Ivl::from(0.);
        assert_eq!(query(&sheet, full, x, y, z, 1), Some(vec![[2, 2]]));
        let source = Surface::from(sheet);
        let SurfaceKind::BSpline(base) = source.kind() else {
            panic!()
        };
        let cell = Surface::from(exact_bezier_piece(base, 2, 2).unwrap().unwrap());
        assert!(exact_bezier_piece(base, 0, 0).unwrap().is_none());
        let k = Kernel::default();
        for uv in [Point2::new(1.5, 1.4), Point2::new(1.75, 1.5)] {
            let from = source.evaluate_point(&k, uv).unwrap();
            let local = cell.evaluate_point(&k, uv).unwrap();
            assert!((from - local).length() < 8. * f64::EPSILON);
        }
        let SurfaceKind::BSpline(base) = source.kind() else {
            panic!()
        };
        assert!(query(base, full, x, y, z, 0).is_none());
    }
    #[test]
    fn contact_on_internal_knots_checks_each_closed_neighbor() {
        let s = sheet();
        let full = Extent2d::from_bounds(0., 0., 4., 3.);
        for (x, y, expected) in [
            (1. - 1e-10, 1. - 1e-10, vec![[1, 1]]),
            (1., 1., vec![[1, 1], [1, 2], [2, 1], [2, 2]]),
            (1. + 1e-10, 1. + 1e-10, vec![[2, 2]]),
        ] {
            assert_eq!(
                query(&s, full, x.into(), y.into(), 0.0.into(), 10),
                Some(expected)
            );
        }
    }
    #[test]
    fn line_close_to_a_fitted_net_remains_a_definition_candidate() {
        use crate::curve::line::Line;
        use crate::math::Point3;

        let surface = Surface::from(sheet());
        let k = Kernel::default();
        let uv = Extent2d::from_bounds(0.0, 0.0, 4.0, 3.0);
        let tolerance = 0.01;
        let bound = 0.10;
        let zone = (Ivl::from(tolerance) + Ivl::from(bound)).hi;
        let candidates = |distance, margin| {
            let line = Curve::from(
                Line::create_line_segment(
                    3,
                    Point3::new(1.25, 1.25, distance),
                    Point3::new(1.75, 1.75, distance),
                    None,
                )
                .unwrap(),
            );
            net_prune(&k, &surface, &line, uv, line.natural_interval(), margin)
                .unwrap()
                .unwrap()
                .cells
        };
        assert!(candidates(0.05, tolerance).is_empty());
        assert!(!candidates(0.05, zone).is_empty());
        assert!(!candidates(0.11, zone).is_empty());
        assert!(candidates(0.12, zone).is_empty());
    }

    #[test]
    fn filter_intersects_the_requested_domain_and_checks_its_ends() {
        let s = sheet();
        let y = Ivl::from(0.5);
        let z = Ivl::from(0.);
        let narrower = Extent2d::from_bounds(2.2, 0.2, 3.8, 1.8);
        assert_eq!(query(&s, narrower, 0.5.into(), y, z, 10), Some(vec![]));
        assert_eq!(
            query(&s, narrower, 2.4.into(), y, z, 10),
            Some(vec![[3, 1]])
        );
        let outside = Extent2d::from_bounds(-1e-12, 0., 4., 3.);
        assert!(query(&s, outside, 2.4.into(), y, z, 10).is_none());
    }
    #[test]
    fn degenerate_form_invalid_weights_and_nonfinite_components_fall_back() {
        let mut s = sheet();
        s.set_b_spline_surface_form(BSplineSurfaceForm::Polynomial);
        assert!(query(
            &s,
            Extent2d::from_bounds(0., 0., 4., 3.),
            0.5.into(),
            0.5.into(),
            0.0.into(),
            10
        )
        .is_none());
        let box_ = [Ivl::new(-1., 1.); 3];
        for point in [
            CPoint {
                x: 0.,
                y: 0.,
                z: 0.,
                w: 0.,
            },
            CPoint {
                x: 0.,
                y: 0.,
                z: 0.,
                w: -2.,
            },
            CPoint {
                x: 0.,
                y: 0.,
                z: NOZ,
                w: 1.,
            },
            CPoint {
                x: f64::INFINITY,
                y: 0.,
                z: 0.,
                w: 1.,
            },
        ] {
            assert!(separating_sides(point, box_).is_none());
        }
        assert_eq!(
            separating_sides(
                CPoint {
                    x: 2.,
                    y: 0.,
                    z: 0.,
                    w: NOW
                },
                box_
            ),
            Some(2)
        );
        assert_eq!(
            separating_sides(
                CPoint {
                    x: 2.,
                    y: 0.,
                    z: 0.,
                    w: 2.
                },
                box_
            ),
            Some(0)
        );
    }

    #[test]
    fn disjoint_hulls_need_a_strict_physical_gap() {
        let surface = Surface::from(sheet());
        let stub = [0.0; 4];
        let disconnected = [(stub, [1, 1]), (stub, [3, 1])];
        let touching = [(stub, [1, 1]), (stub, [2, 1])];
        assert!(separated_footprints(&surface, &disconnected, 0, 0.1));
        assert!(!separated_footprints(&surface, &disconnected, 0, 0.5));
        assert!(!separated_footprints(&surface, &disconnected, 1, 0.1));
        assert!(!separated_footprints(&surface, &touching, 0, 0.0));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
