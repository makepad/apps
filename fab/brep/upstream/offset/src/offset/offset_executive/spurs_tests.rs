
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;
    use crate::curve::projected_curve::OwnsCurve;
    use crate::geom::attribute::{Attribute, AttributeStore, Behavior};
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::math::Vec2;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::{CPoint, NOW, NOZ};
    use crate::nurbs::srf_basic::Surface as NurbSurface;
    use crate::surface::plane::Plane;
    use crate::topology::{Region, RegionId};

    use super::super::p1::OffsetOperation;

    fn at(x: f64, y: f64) -> Point3 {
        Point3::new(x, y, 0.0)
    }

    fn line(from: Point3, to: Point3) -> Curve {
        Curve::from(crate::curve::line::Line::from_points(from, to, 3))
    }

    /// A sheet of one face on the plane `z = 0`, its one loop walking `curves` in turn.
    fn sheet(k: &mut Kernel, curves: Vec<Curve>) -> (Brep, FaceId) {
        let mut b = Brep::new();
        let region = b
            .add_region_record(Region {
                in_brep: true,
                ..Region::default()
            })
            .unwrap();
        b.set_infinite_region(Some(region));
        let key_of = super::super::attributes::copy_key;
        let mut records = topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut env = edge::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &key_of,
        };
        let input = FaceCurvesInput {
            loops: vec![curves.len()],
            orientations: vec![OrientType::Same; curves.len()],
            curves_3d: Some(curves.into_iter().map(Some).collect()),
            ..FaceCurvesInput::default()
        };
        let made = make_face_with_curve_owners(
            k,
            &mut b,
            Some(region),
            input,
            Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z)),
            &Extent2d::from_points(Point2::new(-20.0, -20.0), Point2::new(20.0, 20.0)),
            OrientType::Same,
            None,
            &|f| key_of(EntityRef::Face(f)),
            &mut Vec::new(),
            &mut env,
        )
        .unwrap();
        (b, made.face.unwrap())
    }

    /// The curve `(5 - 5t, 1 + height q(t) / q(1/8))` with `q = t (t - 1/4) (t - 1/2)
    /// (t - 3/4) (t - 1)`: at `y = 1` at all five quarters, at `1 + height` at `t = 1/8`.
    fn wave(height: f64) -> Curve {
        // q's power coefficients a_0..a_5, from its roots
        let mut a = vec![1.0_f64];
        for root in SAMPLES {
            let mut next = vec![0.0; a.len() + 1];
            for (j, &c) in a.iter().enumerate() {
                next[j + 1] += c;
                next[j] -= root * c;
            }
            a = next;
        }
        let peak = SAMPLES.iter().fold(1.0, |q, root| q * (0.125 - root));
        let choose =
            |n: usize, k: usize| (0..k).fold(1.0, |acc, i| acc * (n - i) as f64 / (i + 1) as f64);
        let points = (0..=5)
            .map(|i| {
                let q: f64 = (0..=i).map(|j| choose(i, j) / choose(5, j) * a[j]).sum();
                CPoint::new(5.0 - i as f64, 1.0 + height * q / peak, 0.0, NOW)
            })
            .collect();
        let knots = [[0.0; 6], [1.0; 6]].concat();
        let net = NurbCurve::new(points, 5, knots).unwrap();
        Curve::from(BSplineCurve::from_nurb(net, 3, false))
    }

    /// Two rings pinched apart over a height of 1: the lower one's top is `top`, running
    /// from its right end to its left one, the upper one's bottom runs straight above it.
    fn pinched(k: &mut Kernel, top: Curve) -> (Brep, FaceId) {
        let whole = top.natural_interval();
        let from = top.evaluate_point(k, whole.min()).unwrap();
        let to = top.evaluate_point(k, whole.max()).unwrap();
        let (right, left) = (from.x, to.x);
        let curves = vec![
            line(at(left, -9.0), at(right, -9.0)),
            line(at(right, -9.0), at(right, 5.0)),
            line(at(right, 5.0), at(left, 5.0)),
            line(at(left, 5.0), at(left, to.y + 1.0)),
            line(at(left, to.y + 1.0), at(right, from.y + 1.0)),
            line(at(right, from.y + 1.0), from),
            top,
            line(to, at(left, -9.0)),
        ];
        sheet(k, curves)
    }

    /// A ring whose curved side crosses the other ring only between the quarters of its
    /// interval leaves the face as it was; one that stays below it does not.
    #[test]
    fn rings_that_cross_between_the_quarters_of_a_curve_are_declined() {
        let mut k = Kernel::default();
        let (b, f) = pinched(&mut k, wave(0.5));
        let rings = plan(&k, &b, f).unwrap();
        assert_eq!(rings.map(|rings| rings.len()), Some(2));
        let (b, f) = pinched(&mut k, wave(2.0));
        let top = wave(2.0);
        for (t, y) in SAMPLES.map(|t| (t, 1.0)).into_iter().chain([(0.125, 3.0)]) {
            assert!((top.evaluate_point(&k, t).unwrap().y - y).abs() < 1e-12);
        }
        assert!(plan(&k, &b, f).unwrap().is_none());
    }

    /// `curve` as a curve on `plane`, or on the net of it.
    fn on_surface(k: &Kernel, curve: &Curve, plane: &Plane, net: bool) -> Curve {
        let b = curve.b_spline_base().unwrap().gw_nurb().unwrap();
        let points = b.cpts().iter().map(|p| {
            let uv = plane.project_point_to_uv_domain(at(p.x, p.y));
            CPoint::new(uv.x, uv.y, NOZ, NOW)
        });
        let uv = NurbCurve::new(points.collect(), b.degree(), b.knots().to_vec()).unwrap();
        let uv = Curve::from(BSplineCurve::from_nurb(uv, 2, false));
        let surface = if net {
            Surface::from(plane.base_with_nurb().unwrap().into_owned())
        } else {
            Surface::from(plane.copy())
        };
        Curve::from(CrvOnSurf::new(k, uv, surface, None, 2).unwrap())
    }

    /// `curve` a little above the plane `z = 0`, projected onto it.
    fn projected(k: &Kernel, mut curve: Curve) -> Curve {
        let mut up = Axis2Placement::IDENTITY;
        up.set_canonical(Vec3::new(0.0, 0.0, 3.0), Vec3::X, Vec3::Y)
            .unwrap();
        curve.transform(k, &up, None).unwrap();
        let (on, along) = (Some(Vec3::ZERO), Some(Vec3::Z));
        let kind = ProjectionType::Parallel;
        Curve::from(ProjectedCurve::new(curve, on, along, None, kind, OwnsCurve::Yes).unwrap())
    }

    /// The offset of `base` by `distance` to its right.
    fn offset(base: Curve, distance: f64) -> Curve {
        let whole = base.natural_interval();
        Curve::from(OffsetCurve::new(3, base, whole, Vec3::Z, distance, true).unwrap())
    }

    /// A side that is made of another curve is read through that one: the rings are told
    /// apart, and rebuilt, or declined as those of a B-spline side are.
    #[test]
    fn a_side_made_of_another_curve_is_read_through_it() {
        let mut k = Kernel::default();
        let domain = Extent2d::from_points(Point2::new(-100.0, -100.0), Point2::new(100.0, 100.0));
        // turned and scaled unevenly, so that neither shows in the UV curve
        let (x, y) = (Vec3::new(0.6, 0.8, 0.0), Vec3::new(-0.8, 0.6, 0.0));
        let plane = Plane::new(Vec3::ZERO, x, y, Vec2::new(2.0, 0.5), &domain);
        let straight = |y: f64| line(at(5.0, y), at(0.0, y));
        for (name, low, high) in [
            (
                "on a plane",
                on_surface(&k, &wave(0.5), &plane, false),
                Some(on_surface(&k, &wave(2.0), &plane, false)),
            ),
            (
                "on a net",
                on_surface(&k, &wave(0.5), &plane, true),
                Some(on_surface(&k, &wave(2.0), &plane, true)),
            ),
            (
                "projected",
                projected(&k, wave(0.5)),
                Some(projected(&k, wave(2.0))),
            ),
            ("offset line", offset(straight(0.5), 0.5), None),
            ("offset line down", offset(straight(1.5), -0.5), None),
            (
                "offset by nothing",
                offset(wave(0.5), 0.0),
                Some(offset(wave(2.0), 0.0)),
            ),
        ] {
            let (mut b, f) = pinched(&mut k, low);
            let chains = plan(&k, &b, f).unwrap();
            let chains = chains.unwrap_or_default();
            assert_eq!(chains.len(), 2, "{name}");
            let pieces = certain_pieces(&k, &mut b, f, &chains, OrientType::Same).unwrap();
            assert_eq!(pieces.map(|p| p.len()), Some(2), "{name}");
            if let Some(high) = high {
                let (b, f) = pinched(&mut k, high);
                assert!(plan(&k, &b, f).unwrap().is_none(), "{name}");
            }
        }
    }

    /// The hull of a piece of an offset holds the offset, and closes in on it: no point of
    /// the curve is past it in any direction, whichever way the parameter runs.
    #[test]
    fn the_hull_of_an_offset_holds_it_and_closes_in() {
        let k = Kernel::default();
        for (distance, back) in [(0.4, false), (-0.4, false), (0.4, true)] {
            let mut curve = offset(wave(0.5), distance);
            if back {
                let whole = curve.natural_interval();
                curve.reverse_parameterization(&k, &whole).unwrap();
            }
            let mut widest = 0.0_f64;
            for i in 0..64 {
                let (lo, hi) = (f64::from(i) / 64.0, f64::from(i + 1) / 64.0);
                let piece = Extent1d::from_min_max(lo, hi);
                let hull = hull(&k, &curve, &piece).unwrap().unwrap();
                widest = hull.iter().fold(widest, |w, &(_, error)| w.max(error));
                for j in 0..=8 {
                    let t = lo + (hi - lo) * f64::from(j) / 8.0;
                    let x = curve.evaluate_point(&k, t).unwrap();
                    for (u, v) in [(1.0, 0.0), (2.0, 1.0), (1.0, 1.0), (1.0, 2.0)]
                        .into_iter()
                        .flat_map(|(u, v)| [(u, v), (-v, u), (-u, -v), (v, -u)])
                    {
                        let n = at(u, v);
                        let reach = hull
                            .iter()
                            .map(|&(p, error)| p.dot(n) + error * (n.x.abs() + n.y.abs()))
                            .fold(f64::NEG_INFINITY, f64::max);
                        assert!(x.dot(n) <= reach, "{distance} {back} {t}: {x:?} {hull:?}");
                    }
                }
            }
            assert!(widest < 0.1, "{distance} {back}: {widest}");
        }
    }

    /// A direction too short to square parts nothing it should not: two sides 1e-9 apart,
    /// one of them 1e-77 long.
    #[test]
    fn a_direction_that_underflows_does_not_part_touching_hulls() {
        let p = [(at(0.0, 0.0), 0.0), (at(1e-77, 0.0), 0.0)];
        let over = |gap: f64| [(at(0.0, gap), 0.0), (at(1.0, gap), 0.0)];
        assert!(!hulls_apart(&p, &over(1e-9), 1e-6));
        assert!(hulls_apart(&p, &over(1e-3), 1e-6));
    }

    /// [`repair`] of `b`, a sheet named as [`sheet`] names it, with the attributes given.
    fn repaired(k: &mut Kernel, b: &mut Brep, attributes: &mut AttributeStore) {
        let key_of = super::super::attributes::copy_key;
        let unused = key_of(EntityRef::Vertex(VertexId::from_index(u32::MAX)));
        let curve_ref = |_: EdgeId, _: i64| unused;
        let source_lists = |_: bool, _: RegionId| [unused, unused];
        let mut notifications = OffsetNotifications {
            records: &mut topology::NotifyRecords::new(),
            attributes,
            original_key_of: &key_of,
            result_key_of: &key_of,
            original_curve_ref: &curve_ref,
            result_curve_ref: &curve_ref,
            boolean_source_lists: &source_lists,
            result_brep: unused,
            merge_identities: None,
        };
        let mut exec = OffsetExecutive::new(OffsetOperation::SolidOffset, 1.0, 1e-6);
        b.set_editing_enabled(true);
        repair(&mut exec, k, b, &mut notifications).unwrap();
    }

    /// `top` has no hull at its ends or at all, and a face with it as a side is rebuilt into
    /// its two rings, as before curved sides had to be proved apart.
    fn rebuilt_without_a_hull(k: &mut Kernel, top: Curve) {
        let whole = top.natural_interval();
        assert!(hull(k, &top, &whole).unwrap().is_none());
        let (mut b, f) = pinched(k, top);
        repaired(k, &mut b, &mut AttributeStore::default());
        let faces = bp1::faces(&b, None).unwrap();
        assert_eq!(faces.len(), 2);
        assert!(!faces.contains(&f));
    }

    /// A side on the border of a B-spline surface's net, as the edges of an untrimmed face
    /// are: the box of its UV hull, its error included, reaches past the net.
    #[test]
    fn a_side_on_the_border_of_a_net_is_rebuilt() {
        let mut k = Kernel::default();
        let side = wave(0.5);
        let base = side.b_spline_base().unwrap().gw_nurb().unwrap();
        // the wall standing on the side, its lower border the side itself
        let rows = base.cpts().iter().map(|p| {
            let up = |z: f64| CPoint::new(p.x, p.y, z, NOW);
            vec![up(0.0), up(3.0)]
        });
        let across = vec![0.0, 0.0, 1.0, 1.0];
        let wall = NurbSurface::new(rows.collect(), 5, 1, base.knots().to_vec(), across).unwrap();
        let wall = Surface::from(BSplineSurface::from_nurb(wall, false));
        let uv = BSplineCurve::create_line_segment(2, at(0.0, 0.0), at(1.0, 0.0)).unwrap();
        let top = CrvOnSurf::new(&k, Curve::from(uv), wall, None, 2).unwrap();
        rebuilt_without_a_hull(&mut k, Curve::from(top));
    }

    /// A side on a fillet's procedural blend, whose net is not the surface: the foot of a
    /// round on the plane `z = 0`.
    #[test]
    fn a_side_on_a_procedural_blend_is_rebuilt() {
        let (mut k, round) = crate::surface::extend::test_support::round_blend(1, true);
        let round = Surface::from(round);
        let domain = round.natural_uv_domain_with_nurb(&k).unwrap();
        let (lo, hi) = (domain.min(), domain.max());
        let uv = BSplineCurve::create_line_segment(2, at(hi.x, hi.y), at(lo.x, hi.y)).unwrap();
        let top = CrvOnSurf::new(&k, Curve::from(uv), round, None, 2).unwrap();
        rebuilt_without_a_hull(&mut k, Curve::from(top));
    }

    /// The vertices of a rebuilt face take the attributes of those its sides end at, also
    /// where these lie 1e-7 off the sides' ends, and take none where a side was cut.
    #[test]
    fn rebuilt_vertices_take_the_attributes_of_kept_ends_and_none_of_cut_ones() {
        let mut k = Kernel::default();
        let (mut b, _) = pinched(&mut k, wave(0.5));
        let key = |v: VertexId| super::super::attributes::copy_key(EntityRef::Vertex(v)).key;
        let mut attributes = AttributeStore::default();
        // the two ends of the side the pinch cuts in two, each with an attribute of its own
        let ends = [(at(5.0, -9.0), 20001), (at(5.0, 5.0), 20002)];
        for (end, id) in ends {
            let vertices = bp1::vertices(&b, None).unwrap();
            let on = |&v: &VertexId| b.vertex(v).unwrap().point == end;
            let v = vertices.into_iter().find(on).unwrap();
            let made = attributes.insert(Attribute::new(id, Behavior::Copy));
            attributes.add_attribute(key(v), made.unwrap()).unwrap();
            b.vertex_mut(v).unwrap().point.x += 1e-7;
        }
        repaired(&mut k, &mut b, &mut attributes);
        assert_eq!(bp1::faces(&b, None).unwrap().len(), 2);
        let vertices = bp1::vertices(&b, None).unwrap();
        assert_eq!(vertices.len(), 8);
        for v in vertices {
            let point = b.vertex(v).unwrap().point;
            for (end, id) in ends {
                let found = attributes.find_attribute(key(v), id).is_some();
                let here = (point - end).length() < 1e-6;
                assert_eq!(found, here, "attribute {id} at {point:?}");
            }
        }
    }

    /// Curves are proved apart up to the gap the tolerance asks for, at any angle.
    #[test]
    fn curves_are_apart_by_more_than_the_tolerance() {
        let k = Kernel::default();
        let top = wave(0.5);
        let whole = top.natural_interval();
        let highest = (0..=1000)
            .map(|i| top.evaluate_point(&k, f64::from(i) / 1000.0).unwrap().y)
            .fold(0.0, f64::max);
        let apart = |gap: f64| {
            let over = line(at(-1.0, highest + gap), at(6.0, highest + gap));
            let over_whole = over.natural_interval();
            proved_apart(&k, (&top, whole), (&over, over_whole), 1e-3)
                .unwrap()
                .unwrap()
        };
        assert!(apart(2e-3));
        assert!(!apart(1e-4));
        assert!(!apart(-1e-2));
    }

    /// A loop running in to a hole and back falls into a ring and a hole wound the other
    /// way: declined, with no trim made and no tolerance raised on the body.
    #[test]
    fn a_declined_face_keeps_its_trims_and_tolerances() {
        let mut k = Kernel::default();
        let corners = [
            at(0.0, 0.0),
            at(9.0, 0.0),
            at(9.0, 9.0),
            at(0.0, 9.0),
            at(0.0, 5.0),
            at(3.0, 5.0),
            at(3.0, 6.0),
            at(6.0, 6.0),
            at(6.0, 3.0),
            at(4.0, 3.0),
            at(4.0, 5.0),
        ];
        let back = [at(0.0, 5.0), at(0.0, 0.0)];
        let next = corners.iter().chain(&back).skip(1);
        let curves = corners.iter().chain(&back).zip(next);
        let (mut b, f) = sheet(&mut k, curves.map(|(&p, &q)| line(p, q)).collect());
        let chains = plan(&k, &b, f).unwrap().unwrap();
        assert_eq!(chains.len(), 2);
        let state = |b: &Brep| -> Vec<(bool, f64)> {
            chains
                .iter()
                .flatten()
                .map(|s| {
                    let e = eu::edge(b, s.source).unwrap().unwrap();
                    let trim = eu::uv_trim_curve(b, s.source).unwrap().0;
                    (trim.is_some(), b.edge(e).unwrap().tolerance)
                })
                .collect()
        };
        let before = state(&b);
        assert!(before.iter().any(|&(trim, _)| !trim));
        let pieces = certain_pieces(&k, &mut b, f, &chains, OrientType::Same).unwrap();
        assert!(pieces.is_none());
        assert_eq!(state(&b), before);
    }

    #[test]
    fn segments_that_cross_in_their_interiors_touch() {
        let a = (Point3::new(0.0, 0.0, 0.0), Point3::new(4.0, 4.0, 0.0));
        let c = (Point3::new(0.0, 4.0, 0.0), Point3::new(6.0, 0.0, 0.0));
        assert!(segments_touch(a.0, a.1, c.0, c.1, 1e-7));
    }

    #[test]
    fn separate_and_parallel_segments_do_not_touch() {
        let p = Point3::new(0.0, 0.0, 0.0);
        let q = Point3::new(4.0, 0.0, 0.0);
        let above = Point3::new(0.0, 1.0, 0.0);
        let above_end = Point3::new(4.0, 1.0, 0.0);
        assert!(!segments_touch(p, q, above, above_end, 1e-7));
        let far = Point3::new(9.0, 0.0, 0.0);
        let far_end = Point3::new(12.0, 0.0, 0.0);
        assert!(!segments_touch(p, q, far, far_end, 1e-7));
        assert!(segments_touch(
            p,
            q,
            Point3::new(3.0, 0.0, 0.0),
            far_end,
            1e-7
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
