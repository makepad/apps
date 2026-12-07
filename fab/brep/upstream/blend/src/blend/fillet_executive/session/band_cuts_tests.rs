
    use super::{least_on_arc, segment_enters_triangle, Band, ConcaveFill, SectionShape};
    use crate::math::det;
    use crate::math::{Point3, Vec3};
    use crate::topology::FaceId;

    /// A fill along an edge parallel to the band's covers it however the two run: along
    /// (1, 1, 0) / sqrt2 stored as the same rounded unit vector, whose dot product with
    /// itself rounds to 1 - 2u (`sqrt(1 - cos²)` read 2.1e-8 there, 2.1e-6 over the
    /// 100 mm band, past the 1e-6 tolerance). A fill turned 1e-6 rad off the band's edge
    /// (1e-4 over its length) does not.
    #[test]
    fn a_parallel_fill_covers_whatever_its_direction_and_a_skew_one_does_not() {
        let dir = Vec3::new(1.0, 1.0, 0.0).unitize().unwrap();
        assert!(dir.dot(dir) < 1.0, "the rounding this test is about");
        let o = Point3::new(0.0, 0.0, 0.0);
        let band = Band {
            shape: SectionShape::Chord,
            rails: [o, o],
            at: o,
            dir,
            span: [-50.0, 50.0],
            phi: 0.0,
        };
        let fill = |dir: Vec3| ConcaveFill {
            edge: o,
            centre: o,
            rails: [o, o],
            dir,
            radius: 1.0,
            span: [-60.0, 60.0],
            faces: [FaceId::from_index(0), FaceId::from_index(1)],
        };
        let tol = 1e-6;
        assert!(fill(dir).covers(&band, &[-50.0, 50.0], 0.0, tol));
        let (c, s) = (det::cos(1e-6_f64), det::sin(1e-6_f64));
        let skew = Vec3::new(c * dir.x - s * dir.y, s * dir.x + c * dir.y, 0.0);
        assert!(!fill(skew).covers(&band, &[-50.0, 50.0], 0.0, tol));
    }

    /// `least_on_arc` is the least of `a + b cos θ + c sin θ`: inside the arc at the angle
    /// of `-(b, c)`, `a - sqrt(b² + c²)`; at an end otherwise; and NaN where an input is.
    /// `segment_enters_triangle`: a segment along a side, or outside, does not enter; one
    /// across the inside, or wholly inside, does; a degenerate triangle counts as entered.
    #[test]
    fn a_segment_enters_a_triangle_only_through_its_inside() {
        let tri = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(4.0, 0.0, 0.0),
            Point3::new(0.0, 4.0, 0.0),
        ];
        let p = |x: f64, y: f64| Point3::new(x, y, 0.0);
        let tol = 1e-6;
        // along a side, and past it
        assert!(!segment_enters_triangle(
            p(-1.0, 0.0),
            p(9.0, 0.0),
            tri,
            tol
        ));
        // outside, beyond the long side
        assert!(!segment_enters_triangle(p(5.0, 0.0), p(0.0, 5.0), tri, tol));
        // across the inside, and wholly inside
        assert!(segment_enters_triangle(p(-1.0, 1.0), p(5.0, 1.0), tri, tol));
        assert!(segment_enters_triangle(p(0.5, 0.5), p(1.0, 1.0), tri, tol));
        // a degenerate triangle
        assert!(segment_enters_triangle(
            p(9.0, 9.0),
            p(10.0, 9.0),
            [tri[0]; 3],
            tol
        ));
    }

    #[test]
    fn least_on_arc_is_the_closed_form_minimum_and_keeps_nan() {
        let pi = std::f64::consts::PI;
        // 1 + cos θ is least, 0, at θ = π
        assert_eq!(least_on_arc(1.0, 1.0, 0.0, 0.5 * pi, 1.5 * pi), 0.0);
        // not reached on [0, π/2]: least at the end π/2, 1
        assert!((least_on_arc(1.0, 1.0, 0.0, 0.0, 0.5 * pi) - 1.0).abs() < 1e-15);
        assert!(least_on_arc(f64::NAN, 1.0, 0.0, 0.0, 1.0).is_nan());
        assert!(least_on_arc(1.0, 1.0, 0.0, f64::NAN, 1.0).is_nan());
        assert!(least_on_arc(1.0, 1.0, 0.0, 0.0, f64::NAN).is_nan());
        assert!(!(least_on_arc(1.0, f64::NAN, 0.0, 0.0, 1.0) >= 0.0));
    }

    /// #19824 review: the caller passes both the body and the solver, so a solver whose
    /// first edge use has no edge in the body is the caller's input
    /// (`BlendFailure::EdgeUseWithoutEdge` at the edge use, `SM_ERR_NULL_POINTER`), not a
    /// defect, for both entries.
    #[test]
    fn a_solver_edge_use_without_an_edge_is_the_callers_input() {
        use crate::blend::fillet_executive::session::SolverObject;
        use crate::blend::fillet_geom::p1::{FilletBrep, FilletSolverId};
        use crate::blend::fillet_standard_solver::p1::constant_radius_from_edgeuse;
        use crate::error::{EntityRef, ErrorKind, SM_ERR_NULL_POINTER};
        use crate::primitive::api_primitives::create_box;
        use crate::topology::edgeuse::p1 as eu;
        use crate::Kernel;

        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let e = b.edges().ids().next().unwrap();
        let edgeuse = eu::primary_edgeuse(&b, e).unwrap().unwrap();
        let mut pseudo = FilletBrep::new();
        let solver = constant_radius_from_edgeuse(
            &k,
            &mut b,
            &mut pseudo,
            FilletSolverId(0),
            1e-6,
            0.5,
            0.03,
            1.0,
            edgeuse,
            None,
        )
        .unwrap();
        let mut solver = SolverObject::ConstantRadius(Box::new(solver));
        b.edgeuse_mut(edgeuse).unwrap().edge = None;
        for breaks in [false, true] {
            let error = if breaks {
                super::band_breaks_through_the_part(&k, &mut b, &mut solver)
            } else {
                super::band_cuts_the_part(&k, &mut b, &mut solver)
            }
            .unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidInput, "{error:?}");
            assert!(!error.is_defect(), "{error:?}");
            assert_eq!(
                error.entity(),
                Some(EntityRef::Edgeuse(edgeuse)),
                "{error:?}"
            );
            assert_eq!(
                error.upstream_status(),
                Some(SM_ERR_NULL_POINTER),
                "{error:?}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
