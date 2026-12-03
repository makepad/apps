
    use super::*;
    use crate::geom::attribute::ObjectKey;
    use crate::math::det;
    use crate::primitive::api_primitives::create_box;
    use crate::topology::topology::NotifyRecords;

    fn dummy_key(entity: EntityRef) -> ObjectRef {
        let idx = match entity {
            EntityRef::Brep(i) => i.index(),
            EntityRef::Region(i) => i.index(),
            EntityRef::Shell(i) => i.index(),
            EntityRef::Face(i) => i.index(),
            EntityRef::Faceuse(i) => i.index(),
            EntityRef::Loop(i) => i.index(),
            EntityRef::Loopuse(i) => i.index(),
            EntityRef::Edge(i) => i.index(),
            EntityRef::Edgeuse(i) => i.index(),
            EntityRef::Vertex(i) => i.index(),
            EntityRef::Vertexuse(i) => i.index(),
        };
        ObjectRef {
            key: ObjectKey(u64::from(idx) + 1),
            type_code: 0,
        }
    }

    #[test]
    fn shared_vertex_move_refused_when_exceeding_incident_edge_tolerance() -> Result<()> {
        let mut k = Kernel::default();
        let mut original = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0)?;
        let mut offset = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0)?;

        // Pick a corner vertex of `offset` and one of its 3 incident edges (`self_e`).
        // Even if `self_e` has a wide tolerance (`0.05`), moving the shared corner vertex
        // by `0.2` pulls it away from the other two tight-tolerance (`1e-5`) incident
        // edges past `tau_inc + max(tau_v, tau_self, tau_inc) = 1e-5 + 0.05 = 0.05001`,
        // so `verify_vertex_move_on_incident_edges` must refuse the move.
        let v_id = crate::topology::brep::p1::vertices(&offset, None)?[0];
        let v_pt = offset.vertex(v_id)?.point;
        let inc_edges = vertex::edges(&offset, v_id, None)?;
        assert_eq!(inc_edges.len(), 3);
        let self_e = inc_edges[0];

        let mut records = NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut backend = EdgeBrep {
            kernel: &k,
            original: &mut original,
            offset: &mut offset,
            curves: Vec::new(),
            surfaces: Vec::new(),
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            original_key_of: &dummy_key,
            offset_key_of: &dummy_key,
            marks: MarkSource::Records,
        };

        let v_h = Handle::topology(Arena::Offset, EntityRef::Vertex(v_id));
        let self_h = Handle::topology(Arena::Offset, EntityRef::Edge(self_e));

        // Within tolerance (`0.01 <= 1e-5 + 0.05`): accepted.
        OffsetGeometryCreation::verify_vertex_move_on_incident_edges(
            &k,
            &mut backend,
            Some(v_h),
            v_pt + Point3::new(0.01, 0.0, 0.0),
            self_h,
            0.05,
            None,
        )?;

        // Beyond incident edge endpoint bound (`0.2 > 1e-5 + 0.05`): refused with `SM_ERR`.
        let err = OffsetGeometryCreation::verify_vertex_move_on_incident_edges(
            &k,
            &mut backend,
            Some(v_h),
            v_pt + Point3::new(0.2, 0.0, 0.0),
            self_h,
            0.05,
            None,
        )
        .unwrap_err();
        assert_eq!(err.sm_status(), Some(1001));
        Ok(())
    }

    /// Splitting a cylinder rim adds a vertex between the same two supports, not
    /// a third material support. Moving its UV curve by whole periods changes no
    /// 3D point, even when it no longer crosses either source seam chart line.
    /// At zero offset, the ordinary endpoint candidates must keep the half rim.
    #[test]
    fn periodic_chart_miss_without_a_third_support_keeps_ordinary_trim() -> Result<()> {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::nurbs::b_spline_curve_n_lib::TrimMode;
        use crate::nurbs::b_spline_surface::SurfParamType;
        use crate::primitive::api_primitives::create_cylinder;
        use crate::surface::surface::SurfaceKind;

        let mut k = Kernel::default();
        let mut original = create_cylinder(&mut k, Point3::ZERO, 5.0, 10.0)?;
        let tolerance = original.tolerance();
        let side = original
            .faces()
            .ids()
            .find(|&f| {
                matches!(
                    original.face(f).unwrap().surface.as_ref().unwrap().kind(),
                    SurfaceKind::Cone(_)
                )
            })
            .unwrap();
        let domain = original
            .face(side)?
            .surface
            .as_ref()
            .unwrap()
            .natural_uv_domain_with_nurb(&k)?;
        assert!(original.face(side)?.surface.as_ref().unwrap().is_periodic(
            &k,
            &domain,
            SurfParamType::U
        )?);
        let period = domain.u_interval().length();
        let rim = original
            .edges()
            .ids()
            .find(|&e| edge::is_closed(&original, e).unwrap())
            .unwrap();
        let at = edge::interval(&original, rim)?.evaluate(0.5);
        original.set_editing_enabled(true);
        let (first, _, inserted) =
            crate::heal::stitch::p1::make_vertex_split_edge(&mut k, &mut original, rim, at)?;
        assert_eq!(vertex::edges(&original, inserted.unwrap(), None)?.len(), 2);
        let first = first.unwrap();
        let expected = edge::interval(&original, first)?;
        let base = edge::upward_edgeuse_of_face(&original, first, Some(side))?.unwrap();
        let other = eu::radial(&original, base)?.unwrap();
        assert_ne!(eu::face(&original, base)?, eu::face(&original, other)?);
        let neighbours = [
            eu::cw_edgeuse(&original, base)?.unwrap(),
            eu::ccw_edgeuse(&original, base)?.unwrap(),
        ];
        assert!(neighbours.into_iter().any(|u| {
            let e = eu::edge(&original, u).unwrap().unwrap();
            edge::is_seam_of_surface(&k, &mut original, e, side).unwrap()
        }));

        let mut curve = edge::curve(&original, first)?.unwrap().clone();
        let mut interval = expected;
        curve.trim(&k, &mut interval, TrimMode::Silent)?;
        assert_eq!(interval, expected);
        let mut uv = eu3::create_uv_trim_curve(&k, &mut original, base, false, None)?.curve;
        let ordinary_uv = uv.copy(&k)?;
        uv.transform(
            &k,
            &Axis2Placement::new(Point3::new(2.0 * period, 0.0, 0.0), Vec3::X, Vec3::Y),
            None,
        )?;
        for t in [uv.natural_interval().min(), uv.natural_interval().max()] {
            assert!(uv.evaluate_point(&k, t)?.x > domain.max().x);
        }
        // The native evaluator reads the natural chart. Identify the translated
        // chart with it before evaluating the same lift at both ends and inside.
        for t in [expected.min(), expected.evaluate(0.5), expected.max()] {
            let shifted = uv.evaluate_point(&k, t)?;
            let point = original
                .face(side)?
                .surface
                .as_ref()
                .unwrap()
                .evaluate_point(&k, Point2::new(shifted.x - 2.0 * period, shifted.y))?;
            assert!(point.distance(curve.evaluate_point(&k, t)?) <= tolerance);
        }
        let other_uv = eu3::create_uv_trim_curve(&k, &mut original, other, false, None)?.curve;
        let mut offset = original.clone_standing_for_self()?;
        let marked: BTreeSet<_> = original.edgeuses().ids().collect();
        let mut inner = OffsetExecutive::new(OffsetOperation::SolidOffset, 0.0, tolerance);
        for &u in &marked {
            inner.relate_edgeuses(u, u);
        }
        let mut executive = Executive {
            inner: &mut inner,
            original_key_of: &dummy_key,
            offset_key_of: &dummy_key,
            made: BTreeMap::new(),
        };
        let mut records = NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut backend = EdgeBrep {
            kernel: &k,
            original: &mut original,
            offset: &mut offset,
            curves: Vec::new(),
            surfaces: Vec::new(),
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            original_key_of: &dummy_key,
            offset_key_of: &dummy_key,
            marks: MarkSource::Set(&marked),
        };
        let curve = backend.insert_curve(curve).unwrap();
        let ordinary_uv = backend.insert_curve(ordinary_uv).unwrap();
        let uv = backend.insert_curve(uv).unwrap();
        let other_uv = backend.insert_curve(other_uv).unwrap();
        for uv in [ordinary_uv, uv] {
            let trimmed = OffsetGeometryCreation::new(0.0, tolerance).trim_extended_edge(
                &k,
                &mut backend,
                &mut executive,
                Handle::topology(Arena::Original, EntityRef::Edgeuse(base)),
                Some(Handle::topology(Arena::Original, EntityRef::Edgeuse(other))),
                None,
                None,
                curve,
                Some(uv),
                Some(other_uv),
                MarkType::Mark,
            )?;
            assert_eq!(trimmed, Some(expected));
        }
        assert!(inner.periodic_boundary_ends.is_empty());
        Ok(())
    }

    /// What [`trim_seam_piece`] returns.
    struct SeamTrim {
        /// The "same point" tolerance of the trim (10 x approx tol).
        same_tol: f64,
        /// The trim on the whole circle.
        trimmed: Option<Extent1d>,
        /// The piece's ends carried radially onto the whole circle, in the order of
        /// the piece's own interval.
        want: [Point3; 2],
        /// The whole circle's points at the ends of the trim.
        got: Option<[Point3; 2]>,
    }

    /// Trims, at offset `dist`, the short piece of a cylinder rim (radius 5) split
    /// `chord` from its seam vertex (after the seam when `after`, else before it), onto
    /// the rim's whole closed circle grown by `dist` (its seam where the rim's is), from
    /// the edge use that starts at the seam vertex.
    fn trim_seam_piece(after: bool, chord: f64, dist: f64) -> Result<SeamTrim> {
        use crate::primitive::api_primitives::create_cylinder;
        use crate::surface::surface::SurfaceKind;

        let mut k = Kernel::default();
        let mut original = create_cylinder(&mut k, Point3::ZERO, 5.0, 10.0)?;
        let tolerance = original.tolerance();
        let side = original
            .faces()
            .ids()
            .find(|&f| {
                matches!(
                    original.face(f).unwrap().surface.as_ref().unwrap().kind(),
                    SurfaceKind::Cone(_)
                )
            })
            .unwrap();
        let rim = original
            .edges()
            .ids()
            .find(|&e| edge::is_closed(&original, e).unwrap())
            .unwrap();
        let rim_ivl = edge::interval(&original, rim)?;
        let circle = edge::curve(&original, rim)?.unwrap().clone();
        let seam = circle.evaluate_point(&k, rim_ivl.min())?;
        // the parameter `chord` along the rim (radius 5) from the seam
        let step = 2.0 * det::asin(chord / 10.0) / (2.0 * std::f64::consts::PI) * rim_ivl.length();
        let at = if after {
            rim_ivl.min() + step
        } else {
            rim_ivl.max() - step
        };
        original.set_editing_enabled(true);
        let (first, second, _) =
            crate::heal::stitch::p1::make_vertex_split_edge(&mut k, &mut original, rim, at)?;
        let short = [first.unwrap(), second.unwrap()]
            .into_iter()
            .min_by(|&a, &b| {
                let la = edge::interval(&original, a).unwrap().length();
                let lb = edge::interval(&original, b).unwrap().length();
                la.total_cmp(&lb)
            })
            .unwrap();
        let piece = edge::interval(&original, short)?;
        let up = edge::upward_edgeuse_of_face(&original, short, Some(side))?.unwrap();
        let down = eu::radial(&original, up)?.unwrap();
        let mut offset = original.clone_standing_for_self()?;
        let marked: BTreeSet<_> = original.edgeuses().ids().collect();
        let mut inner = OffsetExecutive::new(OffsetOperation::SolidOffset, dist, tolerance);
        for &u in &marked {
            inner.relate_edgeuses(u, u);
        }
        let mut executive = Executive {
            inner: &mut inner,
            original_key_of: &dummy_key,
            offset_key_of: &dummy_key,
            made: BTreeMap::new(),
        };
        // the whole circle grown by `dist` about its centre (the origin: the rim at
        // the cylinder's base), its parameter that of the rim
        let center = Point3::ZERO;
        let rim_mid = circle.evaluate_point(&k, rim_ivl.evaluate(0.5))?;
        assert!((seam + rim_mid).length() < 1e-12, "{seam:?} {rim_mid:?}");
        let s = (5.0 + dist) / 5.0;
        let grown = |p: Point3| center + (p - center) * s;
        let mut whole = circle.copy(&k)?;
        if dist != 0.0 {
            whole.transform(
                &k,
                &crate::geom::axis2_placement::Axis2Placement::IDENTITY,
                Some(Vec3::new(s, s, s)),
            )?;
        }
        assert_eq!(whole.natural_interval(), rim_ivl);
        let want = [
            grown(circle.evaluate_point(&k, piece.min())?),
            grown(circle.evaluate_point(&k, piece.max())?),
        ];
        let whole_copy = whole.copy(&k)?;
        let uv_up = eu3::create_uv_trim_curve(&k, &mut original, up, false, None)?.curve;
        let uv_down = eu3::create_uv_trim_curve(&k, &mut original, down, false, None)?.curve;
        let mut records = NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut backend = EdgeBrep {
            kernel: &k,
            original: &mut original,
            offset: &mut offset,
            curves: Vec::new(),
            surfaces: Vec::new(),
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            original_key_of: &dummy_key,
            offset_key_of: &dummy_key,
            marks: MarkSource::Set(&marked),
        };
        let use_of = |u| Handle::topology(Arena::Original, EntityRef::Edgeuse(u));
        // the edge use that starts at the seam vertex is the base
        let starts_at_seam = |b: &EdgeBrep<'_>, u| -> Result<bool> {
            let v = b.edgeuse_vertex(use_of(u))?.unwrap();
            Ok(b.vertex_point(v)?.distance(seam) <= tolerance)
        };
        let (base, other, uv_base, uv_other) = if starts_at_seam(&backend, up)? {
            (up, down, uv_up, uv_down)
        } else {
            assert!(starts_at_seam(&backend, down)?);
            (down, up, uv_down, uv_up)
        };
        let circle_h = backend.insert_curve(whole).unwrap();
        let uv_base = backend.insert_curve(uv_base).unwrap();
        let uv_other = backend.insert_curve(uv_other).unwrap();
        let creation = OffsetGeometryCreation::new(dist, tolerance);
        let same_tol = 10.0 * creation.this_approx_tol_3d();
        let trimmed = creation.trim_extended_edge(
            &k,
            &mut backend,
            &mut executive,
            use_of(base),
            Some(use_of(other)),
            None,
            None,
            circle_h,
            Some(uv_base),
            Some(uv_other),
            MarkType::Mark,
        )?;
        let got = match trimmed {
            Some(t) => Some([
                whole_copy.evaluate_point(&k, t.min())?,
                whole_copy.evaluate_point(&k, t.max())?,
            ]),
            None => None,
        };
        Ok(SeamTrim {
            same_tol,
            trimmed,
            want,
            got,
        })
    }

    /// Follow-up to #17806 (WR-673): a short open piece of a cylinder rim, on either side
    /// of the rim circle's seam, trims at zero offset onto the whole circle to its own
    /// interval, the short arc between its vertices. Before the fix the piece just before
    /// the seam whose vertices lie within the "same point" tolerance (chord 5e-5) lost its
    /// second trim point: the span from it round to the first point at the natural end
    /// was taken for the first point again, and the trim gave no interval, while its
    /// mirror just after the seam kept `[0, 5e-5]`. With that fixed, the piece with a
    /// chord of 1.5e-5 before the seam (its other arc's middle within approx tol of the
    /// trim points) took the long way round, `[0, 2*pi*5 - 1.5e-5]`. The same holds onto a
    /// circle grown or shrunk by the offset, where the base edge lies off the curve.
    #[test]
    fn a_short_open_edge_beside_a_closed_curves_seam_keeps_its_trim_interval() -> Result<()> {
        for dist in [0.0, 0.5, -0.5] {
            for after in [true, false] {
                for chord in [0.5, 1e-3, 5e-5, 1.5e-5] {
                    let r = trim_seam_piece(after, chord, dist)?;
                    if chord < 1e-3 {
                        // the case the fix is about: the vertices within the tolerance
                        assert!(chord < r.same_tol, "{chord} {}", r.same_tol);
                    }
                    let case = format!("{dist} {after} {chord}: {:?}", r.trimmed);
                    let got = r.got.unwrap_or_else(|| panic!("{case}: no trim"));
                    // the trim runs from the piece's first end to its second, the short
                    // arc, up to the projection's last digits
                    for (g, w) in got.into_iter().zip(r.want) {
                        assert!(g.distance(w) <= 1e-9, "{case}: {g:?} {w:?}");
                    }
                    let t = r.trimmed.unwrap();
                    assert!(t.length() < 1.0, "{case}");
                }
            }
        }
        Ok(())
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
