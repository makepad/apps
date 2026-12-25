
    use super::*;
    use crate::primitive::api_primitives::create_wedge;

    #[test]
    fn corner_reach_factor_scales_acute_unblended_side_edges_by_cot_angle() -> Result<()> {
        let mut kernel = Kernel::default();
        // Triangular prism in XY: base [0, 3] along X, slanted edge (0, 0) -> (3, 1),
        // meeting at origin with angle a = atan(1 / 3) => cot(a) = 3, cot(a / 2) = 3 + sqrt(10).
        let wedge = create_wedge(
            &mut kernel,
            Point3::ZERO,
            [3.0, 1.0, 2.0],
            [3.0, 3.0],
            [0.0, 2.0],
        )?;
        let origin_v = wedge
            .vertices()
            .ids()
            .find(|&v| {
                wedge
                    .vertex(v)
                    .is_ok_and(|vt| vt.point.distance(Point3::ZERO) < 1e-6)
            })
            .expect("origin vertex");
        let base_e = vertex::edges(&wedge, origin_v, None)?
            .into_iter()
            .find(|&e| {
                leaving(&kernel, &wedge, e, origin_v)
                    .ok()
                    .flatten()
                    .is_some_and(|t| (t - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-6)
            })
            .expect("base edge along +X");
        let slant_e = vertex::edges(&wedge, origin_v, None)?
            .into_iter()
            .find(|&e| {
                leaving(&kernel, &wedge, e, origin_v)
                    .ok()
                    .flatten()
                    .is_some_and(|t| t.x > 0.5 && t.y > 0.2)
            })
            .expect("slanted edge");

        let unblended = corner_reach_factor(&kernel, &wedge, base_e, origin_v, &[base_e], 1.0)?;
        assert!(
            (unblended - 3.0).abs() < 1e-9,
            "expected cot(atan(1/3)) = 3.0 for unblended acute side edge, got {unblended}"
        );
        let blended =
            corner_reach_factor(&kernel, &wedge, base_e, origin_v, &[base_e, slant_e], 1.0)?;
        let expected_blended = 3.0 + 10.0_f64.sqrt();
        assert!(
            (blended - expected_blended).abs() < 1e-9,
            "expected cot(a/2) = {expected_blended} for blended acute corner, got {blended}"
        );

        // At a 60-degree wedge (base 1, height sqrt(3)), cot(60°) < 1 so unblended stays 1.0.
        let wide = create_wedge(
            &mut kernel,
            Point3::ZERO,
            [1.0, 3.0_f64.sqrt(), 2.0],
            [1.0, 1.0],
            [0.0, 2.0],
        )?;
        let wide_v = wide
            .vertices()
            .ids()
            .find(|&v| {
                wide.vertex(v)
                    .is_ok_and(|vt| vt.point.distance(Point3::ZERO) < 1e-6)
            })
            .expect("wide origin vertex");
        let wide_base = vertex::edges(&wide, wide_v, None)?
            .into_iter()
            .find(|&e| {
                leaving(&kernel, &wide, e, wide_v)
                    .ok()
                    .flatten()
                    .is_some_and(|t| (t - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-6)
            })
            .expect("wide base edge");
        let wide_unblended =
            corner_reach_factor(&kernel, &wide, wide_base, wide_v, &[wide_base], 1.0)?;
        assert!(
            (wide_unblended - 1.0).abs() < 1e-9,
            "expected 1.0 when unblended angle >= 45°, got {wide_unblended}"
        );
        Ok(())
    }

    /// #34107: on an R=25 sphere minus an r=15 cylinder at z=10.1, the cylinder seam edge at
    /// x=+15, z=10.1 lies inside the rolling-ball band strictly above r = 297.99 / 80 = 3.724875.
    /// `short_seam_piece_faces` must leave r = 2.0 untouched, select the cylinder seam at r = 6.0
    /// and r = 8.0, and refuse joining when pieces ask for different sizes or chamfer sides.
    #[test]
    fn seam_inside_band_leaves_small_radius_untouched_and_turns_swallowed_cylinder_seam(
    ) -> Result<()> {
        use crate::boolean::api_brep::boolean_difference;
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::primitive::api_primitives::{create_cylinder_on, create_sphere};

        let mut kernel = Kernel::default();
        let sphere = create_sphere(&mut kernel, Point3::ZERO, 25.0)?;
        let frame = Axis2Placement::new(
            Point3::new(0.0, -30.0, 10.1),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, -1.0),
        );
        let cutter = create_cylinder_on(&mut kernel, &frame, 15.0, 60.0)?;
        let mut body = boolean_difference(&mut kernel, sphere, cutter)?;
        body.set_editing_enabled(true);

        let mut rim_edges = Vec::new();
        let mut split_vertex = None;
        for &e in &body.edge_list().to_vec() {
            if edge::is_seam(&kernel, &mut body, e)? {
                continue;
            }
            let fs = edge::faces(&body, e, None)?;
            if fs.len() == 2 && on_cones_or_spheres(&body, e)? {
                split_vertex = edge::start_vertex(&body, e)?;
            } else if fs.len() == 2 {
                rim_edges.push(e);
            }
        }
        let split_v = split_vertex.expect("cylinder seam-split vertex");
        assert!(rim_edges.len() >= 2);

        // Control: at r = 2.0 (< 3.724875), the cylinder rail crosses the seam -> untouched.
        assert!(
            short_seam_piece_faces(&kernel, &mut body, &rim_edges, &[2.0], PieceLength::Short)?
                .is_empty(),
            "r = 2.0 crosses the cylinder seam and must not trigger seam turning"
        );

        // Above r = 3.724875 the seam is seen from geometry alone: left where it is on a blend's
        // first try, taken off the chain on its second.
        for r in [6.0, 8.0] {
            let (left, seen) = with_band_seams(false, || {
                short_seam_piece_faces(&kernel, &mut body, &rim_edges, &[r], PieceLength::Short)
            });
            assert!(left?.is_empty(), "r = {r}: taken on the first try");
            assert!(seen, "r = {r}: the swallowed cylinder seam is not seen");
            let (taken, _) = with_band_seams(true, || {
                short_seam_piece_faces(&kernel, &mut body, &rim_edges, &[r], PieceLength::Short)
            });
            assert!(!taken?.is_empty(), "r = {r}: not taken on the second try");
        }
        let (small, seen) = with_band_seams(true, || {
            short_seam_piece_faces(&kernel, &mut body, &rim_edges, &[2.0], PieceLength::Short)
        });
        assert!(small?.is_empty() && !seen, "r = 2.0 crosses the seam");

        // Unequal sizes on rim pieces must refuse joining the seam split.
        let mut mixed_sizes = body.clone_standing_for_self_keeping_definitions()?;
        let reaches: Vec<f64> = (0..rim_edges.len()).map(|i| 6.0 + i as f64).collect();
        assert!(
            with_band_seams(true, || chain_off_short_seam_pieces(
                &mut kernel,
                &mut mixed_sizes,
                &rim_edges,
                &reaches,
                &[],
                PieceLength::Short
            ))
            .0?
            .is_none(),
            "must refuse joining a seam split with unequal sizes"
        );

        // Equal sizes at r = 6.0 join the seam split and remove `split_v`.
        let kept = with_band_seams(true, || {
            chain_off_short_seam_pieces(
                &mut kernel,
                &mut body,
                &rim_edges,
                &[6.0],
                &[],
                PieceLength::Short,
            )
        })
        .0?
        .expect("r = 6.0 must join the swallowed cylinder seam split");
        assert!(!body.vertex_list().contains(&split_v));
        assert!(kept.len() < rim_edges.len());
        Ok(())
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
