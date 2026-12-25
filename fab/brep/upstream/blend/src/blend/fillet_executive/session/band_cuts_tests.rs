
    use super::{
        least_on_arc, leave_foreign_sections_unjudged, segment_enters_triangle, Band, ConcaveFill,
        SectionShape,
    };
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

    /// T-4812's sliver rim, rounded 2 on its edge along a round 10 (the reaches measured there,
    /// to 0.01): 32 sections whose ball centres lie 4.75 to 7.47 from the edge, but the one at
    /// station 26 solved to a ball touching the faces' extensions 31.8 away, wholly outside the
    /// part. It is not the band's section: left unjudged, the band does not cut the part there.
    #[test]
    fn a_section_far_past_both_neighbours_is_not_judged_a_cut() {
        let mut reaches = vec![
            4.81, 4.87, 4.94, 5.03, 5.12, 5.21, 5.27, 5.29, 5.30, 5.28, 5.21, 5.10, 5.00, 4.94,
            4.95, 5.05, 5.27, 5.66, 6.41, 6.05, 6.33, 6.59, 7.12, 6.78, 7.47, 6.49, 6.27, 5.86,
            5.57, 6.27, 5.27, 4.75,
        ];
        reaches[26] = 31.78;
        let mut states = vec![0_u8; 32];
        states[26] = 1;
        leave_foreign_sections_unjudged(&mut states, &reaches);
        assert_eq!(states[26], 2);
        assert!(states.iter().enumerate().all(|(i, &s)| i == 26 || s == 0));
    }

    /// Two foreign sections side by side are each judged against the sections that keep
    /// material either side of the pair, not against each other.
    #[test]
    fn foreign_sections_side_by_side_are_judged_against_the_band_around_them() {
        let mut reaches = vec![5.0; 8];
        reaches[3] = 30.0;
        reaches[4] = 29.0;
        let mut states = vec![0_u8; 8];
        states[3] = 1;
        states[4] = 1;
        leave_foreign_sections_unjudged(&mut states, &reaches);
        assert_eq!(states, vec![0, 0, 0, 2, 2, 0, 0, 0]);
    }

    /// A real cut stays a cut: the run of sections through a bridge (the round r 9 of
    /// `wr696_band_cuts`) is the band's own, its ball centres as far from the edge as those of
    /// the sections that keep material either side; so is a section whose centre is somewhat
    /// farther (under twice), and one at an end with no section kept beyond it.
    #[test]
    fn a_cutting_run_as_far_out_as_its_neighbours_stays_a_cut() {
        let reaches = vec![12.7; 8];
        let mut states = vec![0, 0, 1, 1, 1, 0, 0, 1];
        let before = states.clone();
        leave_foreign_sections_unjudged(&mut states, &reaches);
        assert_eq!(states, before);
        let mut reaches = vec![5.0; 6];
        reaches[2] = 9.9;
        let mut states = vec![0, 0, 1, 0, 0, 0];
        leave_foreign_sections_unjudged(&mut states, &reaches);
        assert_eq!(states[2], 1);
        // no section keeps material: nothing to judge the run against
        let mut states = vec![1_u8; 4];
        leave_foreign_sections_unjudged(&mut states, &[5.0, 50.0, 5.0, 5.0]);
        assert_eq!(states, vec![1; 4]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
