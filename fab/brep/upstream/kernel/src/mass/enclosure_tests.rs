
    use super::*;

    /// The relative stop test holds only of a finite enclosure within `rel` of its
    /// magnitude: an unbounded one (a cell enclosed to the whole line, where `inf <= inf`)
    /// or one with a NaN end never counts as reached.
    #[test]
    fn the_relative_stop_needs_a_finite_enclosure() {
        let done = within(1e-2);
        assert!(done(Ivl::new(99.5, 100.0)));
        assert!(!done(Ivl::new(98.0, 100.0)));
        assert!(!done(Ivl::whole()));
        assert!(!done(Ivl::new(1.0, f64::INFINITY)));
        assert!(!done(Ivl::new(f64::NEG_INFINITY, -1.0)));
        assert!(!done(Ivl::new(f64::NAN, 1.0)));
    }

    /// A sheet's faces, void on both sides, have area enclosures, positive whichever use
    /// of each face is upward, face by face and over the whole sheet, though they bound no
    /// volume: the volume is still refused.
    #[test]
    fn a_sheet_face_has_an_area_enclosure() {
        use crate::primitive::api_curves::create_line_segment;
        let mut k = Kernel::default();
        // a 3 x 3 square and, apart from it, a 2 x 2 one: areas 9 and 4
        let squares = [(0.0, 3.0), (4.0, 2.0)];
        let mut curves: Vec<crate::curve::curve::Curve> = Vec::new();
        for (x0, s) in squares {
            let pts = [[x0, 0.0], [x0 + s, 0.0], [x0 + s, s], [x0, s]];
            for i in 0..4 {
                let (a, c) = (pts[i], pts[(i + 1) % 4]);
                curves.push(
                    create_line_segment(Point3::new(a[0], a[1], 0.0), Point3::new(c[0], c[1], 0.0))
                        .unwrap()
                        .into(),
                );
            }
        }
        let mut b = crate::primitive::api_trim_ops::create_planar_faces(&mut k, &curves).unwrap();
        let faces = crate::topology::brep::p1::faces(&b, None).unwrap();
        assert_eq!(faces.len(), 2);
        let holds = |e: &VolumeEnclosure, a: f64| {
            assert!(
                e.lo > 0.0 && e.lo <= a && a <= e.hi,
                "[{}, {}] for {a}",
                e.lo,
                e.hi
            );
            assert!(e.hi - e.lo <= 1e-8 * a, "[{}, {}] for {a}", e.lo, e.hi);
        };
        for flip in [None, Some(0), Some(1)] {
            if let Some(i) = flip {
                crate::topology::face::p1::flip_face_orientation(&mut b, faces[i]).unwrap();
            }
            let mut areas = [0.0; 2];
            for (i, &f) in faces.iter().enumerate() {
                let e = enclose_face_area_relative(&k, &mut b, &[f], 1e-9).unwrap();
                areas[i] = (e.lo + e.hi) / 2.0;
                let a = if (areas[i] - 9.0).abs() < 1.0 {
                    9.0
                } else {
                    4.0
                };
                holds(&e, a);
            }
            assert!((areas[0] - areas[1]).abs() > 1.0, "{areas:?}");
            let whole = enclose_quantity(&k, &mut b, Quantity::Area, 1e-8).unwrap();
            holds(&whole, 13.0);
        }
        assert!(enclose_volume(&k, &mut b, 1e-6).is_err());
    }

    /// The cylinder r 2, h 5, its side moved along x by `shift`.
    fn cylinder_side_moved(k: &mut Kernel, shift: f64) -> Brep {
        let mut b = crate::primitive::api_primitives::create_cylinder(
            k,
            Point3::new(0.0, 0.0, 0.0),
            2.0,
            5.0,
        )
        .unwrap();
        let side = crate::topology::brep::p1::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                let face = b.face(f).unwrap();
                let s = face.surface.as_ref().unwrap();
                s.evaluate_point(k, face.uv_domain.mid())
                    .is_ok_and(|p| (p.x * p.x + p.y * p.y - 4.0).abs() < 1e-9)
            })
            .unwrap();
        let mut by = crate::geom::axis2_placement::Axis2Placement::default();
        by.translate(crate::math::Vec3::new(shift, 0.0, 0.0));
        b.face_mut(side)
            .unwrap()
            .surface
            .as_mut()
            .unwrap()
            .transform(k, &by, None)
            .unwrap();
        b
    }

    /// Whether either side's box over the cell crosses or touches a knot line of its surface
    /// (the cell is then enclosed by its range).
    fn on_knot_line(w: &Work, strip: usize, spans: [usize; 2], t: (f64, f64)) -> bool {
        (0..2).any(|side| {
            let (face, cn) = w.strip_side(strip, side).unwrap();
            let d = curve_derivs_over(cn, Ivl::new(t.0, t.1), 0, Some(spans[side])).unwrap();
            let (u, _) = curve_series(&d, 0, 0);
            let (v, _) = curve_series(&d, 1, 0);
            piece_of(&face.cn, u, v).is_none()
        })
    }

    /// The strip cells ending on each strip's pieces' ends, `h` long.
    fn end_cells(w: &Work, h: f64) -> Vec<(usize, [usize; 2], (f64, f64))> {
        w.items
            .iter()
            .filter_map(|it| match it.kind {
                Kind::Strip { strip, spans } => Some((strip, spans, (it.t.1 - h, it.t.1))),
                Kind::Sweep { .. } => None,
            })
            .collect()
    }

    /// Where a strip's two sides meet, its cells' enclosures shrink with the cube of their
    /// length, on a knot line of a side's surface too. The cylinder's side meets its caps
    /// along circles whose pieces end on the side's knot lines (every quarter turn): a cell
    /// ending there is enclosed by its range, not its Taylor model. That range's gap
    /// (`X_2` less `X_1`, each bounded alone) shrinks only with the cell's length, so its
    /// enclosure with the square: at 0.1 long it was 8.2e-2 (`4 h^3` is 4e-3), where the
    /// Taylor cells are within 1e-12.
    #[test]
    fn strips_that_meet_shrink_with_the_cube_on_knot_lines() {
        let mut k = Kernel::default();
        let mut b = cylinder_side_moved(&mut k, 0.0);
        let w = Work::new(&k, &mut b).unwrap();
        let mut on_knots = 0;
        for h in [0.1, 0.05, 0.025] {
            for (strip, spans, t) in end_cells(&w, h) {
                let (e, _, _) = w.strip_cell(strip, spans, t, ORDER).unwrap();
                assert!(e.hi <= 4.0 * h * h * h, "{strip} {t:?}: {e:?}");
                on_knots += usize::from(on_knot_line(&w, strip, spans, t));
            }
        }
        assert!(on_knots >= 9, "{on_knots}");
    }

    /// Where the sides do not meet, a strip cell's enclosure still holds the strip: the side
    /// moved along x by `d` leaves at each cap a flat strip between a circle's arc and the
    /// same arc moved by `d`, whose flux of `(0, 0, z - z0)` is `(z - z0) d dy` in closed
    /// form (the sheared area `d dy` at the cap's height). Every cell ending on a piece's
    /// end, on a knot line or not, at lengths 0.4 to 1/40, encloses that.
    #[test]
    fn strips_apart_on_knot_lines_hold_their_closed_form() {
        let d = 1e-3;
        let mut k = Kernel::default();
        let mut b = cylinder_side_moved(&mut k, d);
        let w = Work::new(&k, &mut b).unwrap();
        let (mut checked, mut on_knots, mut positive) = (0, 0, 0);
        for h in [0.4, 0.1, 0.025] {
            for (strip, spans, t) in end_cells(&w, h) {
                let p = |side, at| w.point(strip, side, at).unwrap().map(Ivl::mid);
                let (a0, a1, b0) = (p(0, t.0), p(0, t.1), p(1, t.0));
                let flat = (a0[2] - a1[2]).abs() < 1e-12;
                let moved = (b0[0] - a0[0]).abs() - d;
                if !flat || moved.abs() > 1e-9 || (b0[1] - a0[1]).abs() > 1e-9 {
                    continue; // the seam: both sides on the moved face, which meet
                }
                let flux = ((a0[2] - w.z0) * d * (a1[1] - a0[1])).abs();
                let (e, _, least) = w.strip_cell(strip, spans, t, ORDER).unwrap();
                assert!(e.hi >= flux, "{strip} {t:?}: {e:?} < {flux}");
                // #18671: its least width bounds the widths of any cut of it, down to
                // eighths, from below (`Work::least`); the gap apart makes it positive
                // wherever the cap is off `z0`
                let mut cuts = vec![t];
                for _ in 0..3 {
                    cuts = cuts
                        .iter()
                        .flat_map(|&(a, b)| [(a, 0.5 * (a + b)), (0.5 * (a + b), b)])
                        .collect();
                    let sum: f64 = cuts
                        .iter()
                        .map(|&c| {
                            let (e, ..) = w.strip_cell(strip, spans, c, ORDER).unwrap();
                            e.hi - e.lo
                        })
                        .sum();
                    assert!(
                        sum >= least,
                        "{strip} {t:?} in {}: {sum} < {least}",
                        cuts.len()
                    );
                }
                // and the other way, as `Work::least` needs of the enclosures summed earlier:
                // a coarser cell's width bounds its cuts' least widths summed
                let parts: f64 = [(t.0, 0.5 * (t.0 + t.1)), (0.5 * (t.0 + t.1), t.1)]
                    .iter()
                    .map(|&c| w.strip_cell(strip, spans, c, ORDER).unwrap().2)
                    .sum();
                assert!(parts <= e.hi - e.lo, "{strip} {t:?}: {e:?} < {parts}");
                assert!(least <= e.hi - e.lo, "{strip} {t:?}: {e:?} {least}");
                positive += usize::from(least > 0.0);
                checked += 1;
                on_knots += usize::from(on_knot_line(&w, strip, spans, t));
            }
        }
        assert!(checked >= 18 && on_knots >= 6, "{checked} {on_knots}");
        assert!(positive >= 1, "{positive} of {checked}");
    }

    /// A knot of full multiplicity inside the vector breaks continuity; one at the ends, or
    /// one of the degree's multiplicity, does not.
    #[test]
    fn breaks_are_interior_knots_of_full_multiplicity() {
        let k = [0.0, 0.0, 0.0, 0.5, 0.5, 0.5, 1.0, 1.0, 1.0];
        assert!(breaks_within(&k, 2, Ivl::new(0.4, 0.5)));
        assert!(!breaks_within(&k, 2, Ivl::new(0.0, 0.4)));
        assert!(!breaks_within(&k, 3, Ivl::new(0.0, 1.0)));
        let c0 = [0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0];
        assert!(!breaks_within(&c0, 2, Ivl::new(0.0, 1.0)));
    }

    /// A product of series is the product of the polynomials, truncated.
    #[test]
    fn series_multiply_and_differentiate_as_polynomials() {
        // (1 + x + y)^2 = 1 + 2x + 2y + x^2 + 2xy + y^2
        let mut a = Bs::constant(Ivl::from(1.0));
        a.set(1, 0, Ivl::from(1.0));
        a.set(0, 1, Ivl::from(1.0));
        let s = a.mul(&a, XORD);
        for (i, j, c) in [
            (0, 0, 1.0),
            (1, 0, 2.0),
            (0, 1, 2.0),
            (2, 0, 1.0),
            (1, 1, 2.0),
            (0, 2, 1.0),
        ] {
            let v = s.at(i, j);
            assert!(v.lo <= c && c <= v.hi, "{i} {j}: {v:?}");
        }
        assert!(is_zero(s.at(3, 0)));
        let d = s.dx(2);
        assert!(d.at(0, 0).lo <= 2.0 && 2.0 <= d.at(0, 0).hi);
        assert!(d.at(0, 1).lo <= 2.0 && 2.0 <= d.at(0, 1).hi);
    }

    /// The bounds' sums and widths round up: 1 + 1e-16 is not a double, and rounded to the
    /// nearest it is 1, below the true sum.
    #[test]
    fn bounds_round_up() {
        assert!(mag3([Ivl::from(1.0), Ivl::from(1e-16), IZ]) > 1.0);
        assert!(width(Ivl::new(-1e-16, 1.0)) > 1.0);
    }

    /// A refinement budget too small to decide leaves the sign undecided, its enclosure
    /// holding the volume (the quarter shell R 1e4, t 1e-3, V 157.08, needs some 150
    /// refinement cells to decide).
    #[test]
    fn a_spent_budget_leaves_the_sign_undecided() {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_cylindrical_box(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            10.0,
            1e4,
            1e4 + 1e-3,
            0.0,
            90.0,
        )
        .unwrap();
        let v = 157.0796;
        match volume_sign_within(&k, &mut b, 16).unwrap() {
            VolumeSign::Undecided(e) => {
                assert_eq!(e.stop, EnclosureStop::Budget);
                assert!(e.lo < v && v < e.hi, "{e:?}");
            }
            other => panic!("{other:?}"),
        }
    }

    /// A budget of 0 refines nothing: refinement stops immediately at `EnclosureStop::Budget`
    /// with exactly the starting cells, leaving an undecided body undecided.
    #[test]
    fn a_budget_of_zero_refines_nothing() -> Result<()> {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_cylindrical_box(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            10.0,
            1e4,
            1e4 + 1e-3,
            0.0,
            90.0,
        )?;
        let w = Work::new(&k, &mut b)?;
        let start = w.counts.cells;
        match volume_sign_within(&k, &mut b, 0)? {
            VolumeSign::Undecided(e) => {
                assert_eq!(e.stop, EnclosureStop::Budget);
                assert_eq!(e.counts.cells, start);
            }
            other => panic!("{other:?}"),
        }
        Ok(())
    }

    /// A body with trims that needs refinement: reading starting cells S and calling
    /// `volume_sign_within(.., budget)` decides `Positive`. Without the fix, comparing total
    /// cells against the budget stops at the budget immediately when budget <= S with 0 refinement cuts,
    /// leaving the sign `Undecided`.
    #[test]
    fn a_body_with_many_trims_refines_within_half_its_starting_cells() -> Result<()> {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_cylindrical_box(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            10.0,
            1e4,
            1e4 + 1e-3,
            0.0,
            90.0,
        )?;
        let s = Work::new(&k, &mut b)?.counts.cells;
        // The quarter shell needs ~150 refinement cells to decide Positive.
        // Providing 200 refinement cells allows it to reach Positive.
        // Without the fix, a budget of 200 would compare total cells >= 200.
        // If s >= 200, it would halt immediately at step 0 as Undecided.
        let full = volume_sign(&k, &mut b)?;
        let needed = match full {
            VolumeSign::Positive(ref e) => e.counts.cells - s,
            other => panic!("expected Positive, got {other:?}"),
        };
        let sign = volume_sign_within(&k, &mut b, needed + 10)?;
        match sign {
            VolumeSign::Positive(e) => {
                assert_eq!(e.stop, EnclosureStop::Reached);
                assert!(
                    e.counts.cells > s,
                    "refinement occurred: {} > {s}",
                    e.counts.cells
                );
                assert!(
                    e.counts.cells <= s + needed + 10,
                    "bounded: {} <= {}",
                    e.counts.cells,
                    s + needed + 10
                );
            }
            other => {
                panic!("expected Positive within refinement budget {needed} + 10, got {other:?}")
            }
        }
        Ok(())
    }

    /// Enclosures intersect to their common part, and two that do not overlap (one of them
    /// unsound) are a mass failure, not an enclosure.
    #[test]
    fn enclosures_that_do_not_overlap_are_a_failure() {
        let e = intersect(Ivl::new(1.0, 3.0), Ivl::new(2.0, 4.0)).unwrap();
        assert_eq!((e.lo, e.hi), (2.0, 3.0));
        let r = intersect(Ivl::new(1.0, 2.0), Ivl::new(2.5, 4.0));
        assert!(
            matches!(
                r.as_ref().map_err(SolidError::mass_failure),
                Err(Some(MassFailure::Defect { .. }))
            ),
            "{r:?}"
        );
    }

    /// A body whose face use has no mate (the B-rep's links are public, and the enclosure
    /// does not validate the body) is the caller's: a named invalid-input cause with
    /// `SM_ERR_NULL_POINTER`, not a defect.
    #[test]
    fn a_face_use_without_its_mate_is_refused_by_name() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0)
                .unwrap();
        let f = b.faces().ids().next().unwrap();
        let fu = b.face(f).unwrap().faceuse.unwrap();
        b.faceuse_mut(fu).unwrap().mate = None;
        let err = enclose_volume(&k, &mut b, 1e-6).unwrap_err();
        assert_eq!(
            err.mass_failure(),
            Some(&MassFailure::FaceuseWithoutMate),
            "{err}"
        );
        assert_eq!(err.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert!(!err.is_defect(), "{err}");
    }

    /// The moments hold the closed forms.
    #[test]
    fn moments_hold_their_closed_forms() {
        let (xl, xh) = (Ivl::from(-0.5), Ivl::from(1.5));
        // int x^3 over [-0.5, 1.5] = (1.5^4 - 0.5^4) / 4 = 1.25
        let m = moment(xl, xh, 3);
        assert!(m.lo <= 1.25 && 1.25 <= m.hi && m.hi - m.lo < 1e-14);
        // int |x|^3 = (1.5^4 + 0.5^4) / 4 = 1.28125
        let a = abs_moment(xl, xh, 3);
        assert!(a.lo <= 1.28125 && 1.28125 <= a.hi);
    }

    /// Constant u is decided exactly, on the control points that define the piece: a segment
    /// along v (one u, weight 1) is constant, one along u is not, and one whose two weights or
    /// two `u w` differ in the last bit is not.
    #[test]
    fn constant_u_is_exact_on_the_piece_control_points() {
        assert!(constant_u(&segment([0.25, 0.0], [0.25, 1.0]).unwrap(), 1));
        assert!(!constant_u(&segment([0.0, 0.5], [1.0, 0.5]).unwrap(), 1));
        let mut seg = segment([0.25, 0.0], [0.25, 1.0]).unwrap();
        seg.pw[4] = f64::from_bits(0.25_f64.to_bits() + 1);
        assert!(!constant_u(&seg, 1));
        let mut seg = segment([0.25, 0.0], [0.25, 1.0]).unwrap();
        seg.pw[7] = 2.0;
        assert!(!constant_u(&seg, 1));
    }

    /// A piece of constant u adds no cell and leaves the enclosure as it was, bit for bit; a
    /// piece across u on the same face adds cells. A cylinder's seam is swept by no cell.
    #[test]
    fn a_piece_of_constant_u_adds_no_cell() {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_cylinder(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            2.0,
            5.0,
        )
        .unwrap();
        let mut w = Work::new(&k, &mut b).unwrap();
        // every piece Work made sweeps cells: a constant-u one was left out
        assert!(w.pieces.iter().all(|p| !constant_u(&p.cn, p.span)));
        // the curved face, and its parameter box
        let (face, (u0, u1), (v0, v1)) = w
            .faces
            .iter()
            .enumerate()
            .find(|(_, f)| f.cn.p > 1 || f.cn.q > 1)
            .map(|(i, f)| {
                let ends = |k: &[f64]| (*k.first().unwrap(), *k.last().unwrap());
                (i, ends(&f.cn.u), ends(&f.cn.v))
            })
            .unwrap();
        let um = 0.5 * (u0 + u1);
        let before = (w.pieces.len(), w.items.len(), w.total());
        w.add_piece(face, &segment([um, v0], [um, v1]).unwrap(), 1.0)
            .unwrap();
        let after = (w.pieces.len(), w.items.len(), w.total());
        assert_eq!((before.0, before.1), (after.0, after.1));
        assert_eq!(
            (before.2.lo.to_bits(), before.2.hi.to_bits()),
            (after.2.lo.to_bits(), after.2.hi.to_bits())
        );
        w.add_piece(face, &segment([u0, v1], [u1, v1]).unwrap(), 1.0)
            .unwrap();
        assert!(w.items.len() > before.1);
    }

    /// The box 40 x 30 x 20 with its edge through (20, 30, 20) rounded at radius 3: the
    /// round's face is rational and lies 20 to 40 from the origin.
    fn rounded_box(k: &mut Kernel) -> Brep {
        let mut b = crate::primitive::api_primitives::create_box(
            k,
            Point3::new(0.0, 0.0, 0.0),
            40.0,
            30.0,
            20.0,
        )
        .unwrap();
        let q = Point3::new(20.0, 30.0, 20.0);
        let e = b
            .edge_list()
            .iter()
            .copied()
            .find(|&e| {
                crate::query::api_queries::edge_closest_point(k, &b, e, q)
                    .is_ok_and(|c| c.closest.distance < 1e-9)
            })
            .unwrap();
        crate::blend::fillet_executive::api::fillet_edges(k, &mut b, &[e], 3.0, 1, 1, 1.0).unwrap();
        b
    }

    /// A cell of the round's face (a rational face 20 to 40 from the origin), a sixteenth of
    /// its piece each way: the partials taken about the cell's middle ([`piece_partials`])
    /// and about the origin ([`nurbs_partials_within_span`]) both hold the face's partials
    /// at a grid of points of the cell (each point's own interval enclosure lies inside them,
    /// so its exact partial does). Taken about the cell, each component of the first partial
    /// along the direction the weights vary in is at least `NARROWER` times narrower (7.8 to
    /// 17 times, measured). A box that is one point is enclosed exactly as before (no shift).
    /// Taken about the origin, the quotient's `w_ij S` terms are as wide
    /// as the face's distance from the origin: the area enclosure's cells then never proved
    /// `|S_u x S_v|^2` positive, fell back to range times area, and spent the whole budget.
    #[test]
    fn a_far_rational_cells_partials_are_taken_about_the_cell() {
        use crate::blend::fillet_section::certificate::nurbs_partials_within_span;
        use crate::blend::fillet_section::station::nurbs_partials;
        const NARROWER: f64 = 6.0;
        let mut k = Kernel::default();
        let mut b = rounded_box(&mut k);
        let w = Work::new(&k, &mut b).unwrap();
        let weight = |cn: &Nurbs, i: usize, j: usize| cn.pw[4 * (i * cn.nv + j) + 3];
        // whether the weights vary along u (else along v), on a rational face
        let varies = |cn: &Nurbs| {
            let along_u =
                (0..cn.nv).any(|j| (1..cn.nu).any(|i| weight(cn, i, j) != weight(cn, 0, j)));
            let along_v =
                (0..cn.nu).any(|i| (1..cn.nv).any(|j| weight(cn, i, j) != weight(cn, i, 0)));
            (along_u || along_v).then_some(along_u)
        };
        let (cn, along_u) = w
            .faces
            .iter()
            .find_map(|f| varies(&f.cn).map(|d| (&f.cn, d)))
            .unwrap();
        let mid = |k: &[f64]| 0.5 * (k.first().unwrap() + k.last().unwrap());
        let (ku, kv) = (
            span(&cn.u, cn.p, cn.nu, mid(&cn.u)),
            span(&cn.v, cn.q, cn.nv, mid(&cn.v)),
        );
        // a sixteenth of the piece each way, about its middle
        let cell = |k: &[f64], s: usize| {
            let (a, b) = (knot(k, s as isize), knot(k, s as isize + 1));
            let (m, h) = (0.5 * (a + b), (b - a) / 32.0);
            (m - h, m + h)
        };
        let ((ua, ub), (va, vb)) = (cell(&cn.u, ku), cell(&cn.v, kv));
        let lk = 2;
        let new = piece_partials(cn, (ku, kv), Ivl::new(ua, ub), Ivl::new(va, vb), lk).unwrap();
        let old = nurbs_partials_within_span(cn, ku, kv, ua, ub, va, vb, lk).unwrap();
        let comps = |p: V3<Ivl>| [p.x, p.y, p.z];
        let inside = |p: Ivl, e: Ivl| e.lo <= p.lo && p.hi <= e.hi;
        // the grid's last point is the box's end exactly (a + (b - a) may round past b)
        let grid = |a: f64, b: f64, n: i32| {
            if n == 4 {
                b
            } else {
                a + (b - a) * f64::from(n) / 4.0
            }
        };
        for i in 0..=4 {
            for j in 0..=4 {
                let u = grid(ua, ub, i);
                let v = grid(va, vb, j);
                let at = nurbs_partials(cn, ku, kv, Ivl::from(u), Ivl::from(v), lk);
                for a in 0..=lk {
                    for c in 0..=(lk - a) {
                        let x = comps(at.at(a, c));
                        for (name, e) in [("about the cell", &new), ("about the origin", &old)] {
                            for (xe, ee) in x.iter().zip(comps(e.at(a, c))) {
                                assert!(
                                    inside(*xe, ee),
                                    "{name}: P[{a}][{c}] at ({u}, {v}): {xe:?} not in {ee:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
        let width = |i: Ivl| i.hi - i.lo;
        let (a, c) = if along_u { (1, 0) } else { (0, 1) };
        for (n, o) in comps(new.at(a, c)).into_iter().zip(comps(old.at(a, c))) {
            assert!(
                NARROWER * width(n) <= width(o),
                "P[{a}][{c}]: {n:?} against {o:?}"
            );
        }
        // a box that is one point is enclosed as before, exactly
        let (u, v) = (0.5 * (ua + ub), 0.5 * (va + vb));
        assert_eq!(
            piece_partials(cn, (ku, kv), Ivl::from(u), Ivl::from(v), lk).unwrap(),
            nurbs_partials_within_span(cn, ku, kv, u, u, v, v, lk).unwrap()
        );
    }

    #[test]
    fn default_refinement_budget_scales_with_starting_cells() {
        assert_eq!(default_refinement_budget(0), CELL_BUDGET);
        assert_eq!(
            default_refinement_budget(CELL_BUDGET / CELL_BUDGET_PER_START),
            CELL_BUDGET
        );
        assert_eq!(
            default_refinement_budget(50_000),
            50_000 * CELL_BUDGET_PER_START
        );
        assert_eq!(default_refinement_budget(usize::MAX), MAX_CELL_BUDGET);
    }

    #[test]
    fn constant_v_at_is_exact_on_the_piece_control_points() {
        assert!(constant_v_at(
            &segment([0.0, 0.5], [1.0, 0.5]).unwrap(),
            1,
            0.5
        ));
        assert!(!constant_v_at(
            &segment([0.0, 0.5], [1.0, 0.5]).unwrap(),
            1,
            0.25
        ));
        assert!(!constant_v_at(
            &segment([0.0, 0.0], [1.0, 1.0]).unwrap(),
            1,
            0.0
        ));
        let mut seg = segment([0.0, 0.5], [1.0, 0.5]).unwrap();
        seg.pw[7] = 2.0;
        assert!(!constant_v_at(&seg, 1, 0.5));
    }

    #[test]
    fn elongated_z_body_uses_transverse_flux_axis_and_holds_volume() {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_cylinder(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            2.0,
            400.0,
        )
        .unwrap();
        let w = Work::new(&k, &mut b).unwrap();
        assert_ne!(w.weight.axis, 2);
        let exact = std::f64::consts::PI * 4.0 * 400.0;
        let e = enclose_volume(&k, &mut b, 1e-6 * exact).unwrap();
        assert_eq!(e.stop, EnclosureStop::Reached, "{e:?}");
        assert!(e.lo <= exact && exact <= e.hi, "{e:?} misses {exact}");
        match volume_sign(&k, &mut b).unwrap() {
            VolumeSign::Positive(v) => {
                assert!(v.lo <= exact && exact <= v.hi, "{v:?} misses {exact}");
            }
            other => panic!("expected Positive, got {other:?}"),
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
