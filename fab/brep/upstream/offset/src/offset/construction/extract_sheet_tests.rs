
    use super::*;

    /// A 1 × 2 rectangle turns about +z with twice its area, 4, at the origin and 1e9 away
    /// alike: the products are taken about its first point, not the origin.
    #[test]
    fn a_polygons_vector_area_does_not_depend_on_where_it_lies() {
        for at in [0.0, 1e9] {
            let p = |x: f64, y: f64| Point3::new(at + x, at + y, at);
            let n = vector_area(&[p(0.0, 0.0), p(1.0, 0.0), p(1.0, 2.0), p(0.0, 2.0)]);
            assert_eq!(n, Vec3::new(0.0, 0.0, 4.0), "at {at}");
        }
        assert_eq!(vector_area(&[]), Vec3::ZERO);
    }

    /// The turned-face check names the first face in the body's face order whose `d`-side
    /// sheet is turned inside out, whatever order the sheets come in, and ignores a turned
    /// sheet on the other side; it polls cancellation as it goes through the sheets.
    #[test]
    fn a_turned_face_is_the_first_in_face_order_and_its_scan_can_be_cancelled() {
        use solidcore_kernel::geom::extent2d::Extent2d;
        use solidcore_kernel::geom::vector2d::Vec2;
        use solidcore_kernel::kernel::CancelToken;
        use solidcore_kernel::surface::plane::Plane;
        use solidcore_kernel::surface::surface::p2::Surface;

        use super::super::mitres::TrimmedSheet;
        use crate::primitive::api_primitives::create_box;

        let mut k = Kernel::default();
        let block = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let faces = bp1::faces(&block, None).unwrap();
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let plane = Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &domain,
        );
        let sheet = |id: usize, face: FaceId, class: SheetClass, side: SheetSide| TrimmedSheet {
            id: SheetId(id),
            role: SheetRole::OffsetFace {
                source: face,
                displacement: 0.0,
                class,
                side,
            },
            surface: Surface::from(plane.clone()),
            uv_domain: domain,
            tolerance: 0.0,
            outward_reversed: false,
            loops: Vec::new(),
        };
        // d < 0: the `d` side is the reversed one. Face 0 is turned on the forward side only,
        // face 4 before face 2 among the sheets, face 1 not turned.
        let raw = RawOffsetSurface {
            tolerance: 1e-6,
            sheets: vec![
                sheet(0, faces[0], SheetClass::Inverted, SheetSide::Forward),
                sheet(1, faces[1], SheetClass::Regular, SheetSide::Reversed),
                sheet(2, faces[4], SheetClass::Inverted, SheetSide::Reversed),
                sheet(3, faces[2], SheetClass::Inverted, SheetSide::Reversed),
            ],
            edges: Vec::new(),
            vertices: Vec::new(),
            dropped_spines: Vec::new(),
            vertex_graph_corners: Vec::new(),
            unextended: Vec::new(),
        };
        assert_eq!(turned_face(&k, &block, &raw, -1.0).unwrap(), Some(faces[2]));
        // d > 0: only face 0's forward sheet is on the `d` side and turned
        assert_eq!(turned_face(&k, &block, &raw, 1.0).unwrap(), Some(faces[0]));
        let plain = RawOffsetSurface {
            sheets: vec![sheet(0, faces[1], SheetClass::Regular, SheetSide::Reversed)],
            ..raw.clone()
        };
        assert_eq!(turned_face(&k, &block, &plain, -1.0).unwrap(), None);
        // the first poll of the scan stops it
        k.set_cancel_token(CancelToken::after_polls(1));
        let error = turned_face(&k, &block, &raw, -1.0).unwrap_err();
        assert!(error.is_cancelled(), "{error}");
    }

    /// A finite distance shorter than the body's tolerance (half a block's) is refused as
    /// [`OffsetFailure::DistanceUnresolved`] with that reason's own comparison status,
    /// `SM_ERR_INVALID_INPUT` (its row in the kernel's status table), not the joined sheet's
    /// `SM_ERR`.
    #[test]
    fn an_unresolved_distance_keeps_its_own_status() {
        use solidcore_kernel::error::SM_ERR_INVALID_INPUT;

        use crate::primitive::api_primitives::create_box;

        let mut k = Kernel::default();
        let mut block = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let options = ConstructionOptions::default();
        let distance = block.tolerance() / 2.0;
        assert!(distance > 0.0);
        let error = construct_offset_sheet(&mut k, &mut block, distance, &options).unwrap_err();
        assert!(
            matches!(
                error.offset_failure(),
                Some(OffsetFailure::DistanceUnresolved { .. })
            ),
            "{error}"
        );
        assert_eq!(error.sm_status(), Some(SM_ERR_INVALID_INPUT));
    }

    /// The scans of the input before S2 (an edge three faces share, a closed set beside an
    /// open sheet) and of S2's sheets (an edge turned over) poll cancellation as they walk:
    /// uncancelled, a block has neither and its plain sheet nothing turned over; with the
    /// first poll cancelled, each stops on it.
    #[test]
    fn the_joined_sheets_scans_can_be_cancelled() {
        use solidcore_kernel::geom::extent2d::Extent2d;
        use solidcore_kernel::geom::vector2d::Vec2;
        use solidcore_kernel::kernel::CancelToken;
        use solidcore_kernel::surface::plane::Plane;
        use solidcore_kernel::surface::surface::p2::Surface;

        use super::super::mitres::TrimmedSheet;
        use crate::primitive::api_primitives::create_box;

        let mut k = Kernel::default();
        let block = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let faces = bp1::faces(&block, None).unwrap();
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let plane = Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &domain,
        );
        let raw = RawOffsetSurface {
            tolerance: 1e-6,
            sheets: vec![TrimmedSheet {
                id: SheetId(0),
                role: SheetRole::OffsetFace {
                    source: faces[0],
                    displacement: 1.0,
                    class: SheetClass::Regular,
                    side: SheetSide::Forward,
                },
                surface: Surface::from(plane),
                uv_domain: domain,
                tolerance: 0.0,
                outward_reversed: false,
                loops: Vec::new(),
            }],
            edges: Vec::new(),
            vertices: Vec::new(),
            dropped_spines: Vec::new(),
            vertex_graph_corners: Vec::new(),
            unextended: Vec::new(),
        };
        assert_eq!(non_manifold_edge(&k, &block).unwrap(), None);
        assert_eq!(closed_beside_open(&k, &block).unwrap(), None);
        assert_eq!(turned_over(&k, &block, &raw, 1.0).unwrap(), None);
        k.set_cancel_token(CancelToken::after_polls(1));
        let error = non_manifold_edge(&k, &block).unwrap_err();
        assert!(error.is_cancelled(), "{error}");
        let error = closed_beside_open(&k, &block).unwrap_err();
        assert!(error.is_cancelled(), "{error}");
        let error = turned_over(&k, &block, &raw, 1.0).unwrap_err();
        assert!(error.is_cancelled(), "{error}");
    }

    /// A lamina corner the convention could not solve is not joined naming the face its cause
    /// names (a rail missing that face's offset: `FacesApart`), with that cause kept in the
    /// error's chain; a corner whose parts are missing (`Defect`) names no face and stays a
    /// defect through its cause.
    #[test]
    fn an_unsolved_lamina_corner_keeps_its_cause_and_face() {
        let face = FaceId::from_index(3);
        let apart = OffsetFailure::FacesApart { face };
        let error = corner_not_joined(&VertexGraphCorner {
            vertex: VertexId::from_index(0),
            cause: apart,
        });
        assert_eq!(
            error.offset_failure(),
            Some(&OffsetFailure::SheetNotJoined {
                defect: LAMINA_CORNER_UNSOLVED,
                stage: S2_BUILD,
                cause: Some(apart.kind()),
                face: Some(face),
                edge: None,
                unextended: None,
            })
        );
        assert_eq!(error.entity(), Some(EntityRef::Face(face)));
        assert_eq!(
            error.cause().and_then(SolidError::offset_failure),
            Some(&apart)
        );
        let missing = OffsetFailure::Defect {
            why: "a lamina corner's mitre has no curve",
        };
        let error = corner_not_joined(&VertexGraphCorner {
            vertex: VertexId::from_index(0),
            cause: missing,
        });
        assert_eq!(error.entity(), None);
        assert!(error.is_defect(), "{error}");
        assert_eq!(
            error.cause().and_then(SolidError::offset_failure),
            Some(&missing)
        );
    }

    /// A gap the closedness check finds stays the gap where an unmoved sheet at it kept its
    /// face's domain because its extension failed: the edge off that sheet is still
    /// `CurveOffSheet`, with the extension's failure beside it; a gap on no unextended sheet
    /// has nothing beside it.
    #[test]
    fn a_gap_beside_an_unextended_sheet_stays_the_gap() {
        use solidcore_kernel::error::ErrorKind;
        use solidcore_kernel::geom::extent2d::Extent2d;
        use solidcore_kernel::geom::vector2d::Vec2;
        use solidcore_kernel::surface::plane::Plane;
        use solidcore_kernel::surface::surface::p2::Surface;

        use super::super::mitres::{MitreEdgeId, TrimmedSheet};

        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let plane = Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &domain,
        );
        let face = FaceId::from_index(0);
        let sheet = |id: usize, side: SheetSide| TrimmedSheet {
            id: SheetId(id),
            role: SheetRole::OffsetFace {
                source: face,
                displacement: 0.0,
                class: SheetClass::Regular,
                side,
            },
            surface: Surface::from(plane.clone()),
            uv_domain: domain,
            tolerance: 0.0,
            outward_reversed: false,
            loops: Vec::new(),
        };
        let raw = RawOffsetSurface {
            tolerance: 1e-6,
            sheets: vec![sheet(0, SheetSide::Forward), sheet(1, SheetSide::Reversed)],
            edges: Vec::new(),
            vertices: Vec::new(),
            dropped_spines: Vec::new(),
            vertex_graph_corners: Vec::new(),
            unextended: vec![(face, SheetSide::Forward, ErrorKind::OffsetFolds, "extend")],
        };
        let gap = |sheet: usize| ClosednessDefect::CurveOffSheet {
            edge: MitreEdgeId(0),
            sheets: vec![SheetId(sheet)],
            limit: 1e-6,
        };
        assert_eq!(
            gap_not_joined(&raw, &gap(0), Some(face), None),
            OffsetFailure::SheetNotJoined {
                defect: "CurveOffSheet",
                stage: S2_CHECK,
                cause: None,
                face: Some(face),
                edge: None,
                unextended: Some((ErrorKind::OffsetFolds, "extend")),
            }
        );
        assert_eq!(
            gap_not_joined(&raw, &gap(1), None, None),
            OffsetFailure::SheetNotJoined {
                defect: "CurveOffSheet",
                stage: S2_CHECK,
                cause: None,
                face: None,
                edge: None,
                unextended: None,
            }
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
