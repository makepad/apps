
    use super::*;

    #[test]
    fn short_side_length_uses_only_active_control_points() {
        // A short linear span followed by a long one. The far control
        // point must not enter the length bound on the first span.
        for (w1, w2) in [(1.0, 1.0), (2.0, 0.001)] {
            let xs = [0.0, 1e-6, 400.0];
            let ws = [1.0, w1, w2];
            let net = Nurbs {
                p: 1,
                q: 1,
                nu: 3,
                nv: 2,
                u: vec![0.0, 0.0, 1e-6, 1.0, 1.0],
                v: vec![0.0, 0.0, 1.0, 1.0],
                pw: xs
                    .iter()
                    .zip(ws)
                    .flat_map(|(&x, w)| [x * w, 0.0, 0.0, w, x * w, w, 0.0, w])
                    .collect(),
            };
            let u = Ivl::new(0.25e-6, 0.75e-6);
            let position = |t: f64| 1e-6 * t * w1 / (1.0 - t + t * w1);
            let exact = position(0.75) - position(0.25);
            for side in [0.0, 1.0] {
                let bound = side_length(&net, u, Ivl::from(side)).unwrap();
                assert!(
                    bound.hi >= exact && bound.hi <= 3e-6,
                    "{bound:?}, exact={exact}"
                );
            }
            let crossed = side_length(&net, Ivl::new(0.5e-6, 0.5), Ivl::from(0.0)).unwrap();
            let t = (0.5 - 1e-6) / (1.0 - 1e-6);
            let x = (1e-6 * w1 * (1.0 - t) + 400.0 * w2 * t) / (w1 * (1.0 - t) + w2 * t);
            assert!(crossed.hi >= x - position(0.5), "{crossed:?}");
            assert!(side_speed_bound(&net, Ivl::new(-0.1, 0.5), Ivl::from(0.0)).is_none());
        }
    }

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

    /// `volume_sign_within_cells` bounds all the cells evaluated: fewer than the starting cells
    /// refuses before the rest are evaluated; the starting cells and a few more leave the
    /// quarter shell (which needs some 150 refinement cells) undecided at the budget; ample
    /// cells decide it as `volume_sign` does, on the same cells.
    #[test]
    fn a_cell_cap_bounds_the_starting_cells_and_the_refinement() -> Result<()> {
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
        let start = Work::new(&k, &mut b)?.counts.cells;
        assert!(start > 1);
        let refused = volume_sign_within_cells(&k, &mut b, start - 1);
        assert!(
            matches!(refused, Err(SolidError::Unsupported { reason, .. }) if reason.contains("past the cells")),
            "{refused:?}"
        );
        match volume_sign_within_cells(&k, &mut b, start + 16)? {
            VolumeSign::Undecided(e) => {
                assert_eq!(e.stop, EnclosureStop::Budget);
                assert!(e.counts.cells <= start + 16, "{e:?}");
            }
            other => panic!("{other:?}"),
        }
        let (VolumeSign::Positive(full), VolumeSign::Positive(capped)) = (
            volume_sign(&k, &mut b)?,
            volume_sign_within_cells(&k, &mut b, start + 4096)?,
        ) else {
            panic!("the quarter shell is not decided positive with and without the cap");
        };
        assert_eq!(full, capped);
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
        assert!(w
            .pieces
            .iter()
            .all(|p| !constant_u(&w.curves[p.curve], p.span)));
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

    /// #22808: a strip's cut is a small part of a pcurve's span, and a rail's straight
    /// pcurve along a round runs across all the round's knot lines in one span, so every
    /// line lies in the span's hull. The cut `(0.301, 0.309)` of the pcurve `u = t`,
    /// `v = 1/4` crosses the four lines `0.302 ... 0.308` of the 499 lines `i / 500`: only
    /// those four are visited, and the cuts are those of every line visited one by one,
    /// two about each crossing, at `t = u`.
    #[test]
    fn a_cut_of_a_straight_pcurve_visits_only_the_knot_lines_it_crosses() -> Result<()> {
        let cn = NurbsCurve {
            p: 1,
            n: 2,
            u: vec![0.0, 0.0, 1.0, 1.0],
            pw: vec![0.0, 0.25, 0.0, 1.0, 1.0, 0.25, 0.0, 1.0],
        };
        let lines_u: Vec<f64> = (1..500).map(|i| f64::from(i) / 500.0).collect();
        let (a, z) = (0.301, 0.309);
        let samples = crossing_samples(&cn, 1, a, z)?;
        let visited = lines_between(&lines_u, &samples, 0);
        assert_eq!(visited, &[0.302, 0.304, 0.306, 0.308]);

        let mut cuts = Vec::new();
        add_knot_crossings(&cn, 1, a, z, &lines_u, &[], &mut cuts)?;
        let mut every = Vec::new();
        for &line in &lines_u {
            crossings(&cn, 1, a, z, 0, line, &samples, &mut every)?;
        }
        assert_eq!(cuts, every);
        assert_eq!(cuts.len(), 8, "{cuts:?}");
        for (pair, line) in cuts.chunks(2).zip(visited) {
            assert!(
                pair.iter().all(|&t| (t - line).abs() < 1e-12),
                "{pair:?} about {line}"
            );
        }
        Ok(())
    }

    /// Cached rational `SpanPoly` preserves both soundness (enclosing exact point partials across
    /// a grid) and per-cell `Shift::Middle` narrowness on a far-rational cylindrical face, at the
    /// span's middle, off-center near the span edge, at high quotient order past `(p, q)`, and
    /// with both shared and non-shared midpoints.
    #[test]
    fn rational_span_poly_matches_far_rational_narrowness_and_encloses_grid() {
        use crate::blend::fillet_section::certificate::nurbs_partials_within_span;
        use crate::blend::fillet_section::station::nurbs_partials;
        const NARROWER: f64 = 6.0;

        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_cylinder(
            &mut k,
            Point3::new(25.0, 30.0, 20.0),
            3.0,
            20.0,
        )
        .unwrap();
        let w = Work::new(&k, &mut b).unwrap();
        let weight = |cn: &Nurbs, i: usize, j: usize| cn.pw[4 * (i * cn.nv + j) + 3];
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
        let mid_k = |kv: &[f64]| 0.5 * (kv.first().unwrap() + kv.last().unwrap());
        let (ku, kv) = (
            span(&cn.u, cn.p, cn.nu, mid_k(&cn.u)),
            span(&cn.v, cn.q, cn.nv, mid_k(&cn.v)),
        );
        let sp = SpanPoly::build(cn, ku, kv).unwrap();
        assert!(matches!(sp.data, SpanCoeffs::Rational { .. }));

        let (u0, u1) = (knot(&cn.u, ku as isize), knot(&cn.u, ku as isize + 1));
        let (v0, v1) = (knot(&cn.v, kv as isize), knot(&cn.v, kv as isize + 1));
        let (um_span, vm_span) = (0.5 * (u0 + u1), 0.5 * (v0 + v1));
        let (hu, hv) = ((u1 - u0) / 32.0, (v1 - v0) / 32.0);
        // Cell 1: the 1/16th cell centered at the span middle (same cell as
        // `a_far_rational_cells_partials_are_taken_about_the_cell`).
        // Cell 2: a 1/16th cell shifted near the corner of the span to exercise Ruffini-Horner.
        let cells = [
            (
                Ivl::new(um_span - hu, um_span + hu),
                Ivl::new(vm_span - hv, vm_span + hv),
                true,
            ),
            (
                Ivl::new(u0 + 0.05 * (u1 - u0), u0 + 0.1125 * (u1 - u0)),
                Ivl::new(v1 - 0.1125 * (v1 - v0), v1 - 0.05 * (v1 - v0)),
                false,
            ),
        ];

        let comps = |p: V3<Ivl>| [p.x, p.y, p.z];
        let overlaps = |a: Ivl, b: Ivl| a.lo <= b.hi && b.lo <= a.hi;
        let grid = |a: f64, b: f64, n: i32| {
            if n == 4 {
                b
            } else {
                a + (b - a) * f64::from(n) / 4.0
            }
        };

        for &(u_box, v_box, check_origin_ratio) in &cells {
            let u_m = Ivl::from(u_box.mid());
            let v_m = Ivl::from(v_box.mid());
            // Also test a deliberately off-center midpoint (30% off box center) to exercise the
            // separate-shift (`!share`) branch of `eval_lk1` and `eval_pair`.
            let u_m_off = Ivl::from(u_box.lo + 0.8 * (u_box.hi - u_box.lo));
            let v_m_off = Ivl::from(v_box.lo + 0.2 * (v_box.hi - v_box.lo));

            for &(um_t, vm_t) in &[(u_m, v_m), (u_m_off, v_m_off)] {
                let ([s1, su1, sv1], sm1) = sp.eval_lk1(u_box, v_box, Some((um_t, vm_t))).unwrap();
                let sm1 = sm1.unwrap();
                let lk = 4;
                let (pr, pm) = sp
                    .eval_pair(u_box, v_box, lk, Some((um_t, vm_t, lk - 1)))
                    .unwrap();
                let pm = pm.unwrap();

                let at_mid = nurbs_partials(cn, ku, kv, um_t, vm_t, lk - 1);
                for (xe, ee) in comps(at_mid.at(0, 0)).iter().zip(comps(sm1)) {
                    assert!(ee.is_finite() && overlaps(*xe, ee));
                }
                for a in 0..lk {
                    for c in 0..(lk - a) {
                        for (xe, ee) in comps(at_mid.at(a, c)).iter().zip(comps(pm.at(a, c))) {
                            assert!(
                                ee.is_finite() && overlaps(*xe, ee),
                                "pm P[{a}][{c}]: {xe:?} vs {ee:?}"
                            );
                        }
                    }
                }

                for i in 0..=4 {
                    for j in 0..=4 {
                        let u = grid(u_box.lo, u_box.hi, i);
                        let v = grid(v_box.lo, v_box.hi, j);
                        let at = nurbs_partials(cn, ku, kv, Ivl::from(u), Ivl::from(v), lk);
                        for (pa, pb, v_lk1) in [(0, 0, s1), (1, 0, su1), (0, 1, sv1)] {
                            for (xe, ee) in comps(at.at(pa, pb)).iter().zip(comps(v_lk1)) {
                                assert!(
                                    ee.is_finite() && overlaps(*xe, ee),
                                    "lk1 P[{pa}][{pb}] at ({u},{v}): {xe:?} vs {ee:?}"
                                );
                            }
                        }
                        for a in 0..=lk {
                            for c in 0..=(lk - a) {
                                for (xe, ee) in comps(at.at(a, c)).iter().zip(comps(pr.at(a, c))) {
                                    assert!(
                                        ee.is_finite() && overlaps(*xe, ee),
                                        "pair P[{a}][{c}] at ({u},{v}): {xe:?} vs {ee:?}"
                                    );
                                }
                            }
                        }
                    }
                }
            }

            // Compare narrowness against `piece_partials` (and against origin-centred for Cell 1).
            let (pr2, _) = sp.eval_pair(u_box, v_box, 2, None).unwrap();
            let direct = piece_partials(cn, (ku, kv), u_box, v_box, 2).unwrap();
            let w_ivl = |i: Ivl| i.hi - i.lo;
            for a in 0..=2 {
                for c in 0..=(2 - a) {
                    for (cached, dir_v) in comps(pr2.at(a, c)).iter().zip(comps(direct.at(a, c))) {
                        assert!(
                            w_ivl(*cached) <= 1.5 * w_ivl(dir_v) + 1e-12,
                            "P[{a}][{c}] widened: {cached:?} vs {dir_v:?}"
                        );
                    }
                }
            }
            if check_origin_ratio {
                let old = nurbs_partials_within_span(
                    cn, ku, kv, u_box.lo, u_box.hi, v_box.lo, v_box.hi, 2,
                )
                .unwrap();
                let (a, c) = if along_u { (1, 0) } else { (0, 1) };
                for (n, o) in comps(pr2.at(a, c)).into_iter().zip(comps(old.at(a, c))) {
                    assert!(
                        NARROWER * w_ivl(n) <= w_ivl(o),
                        "cached P[{a}][{c}]: {n:?} against origin {o:?}"
                    );
                }
            }
        }
    }

    /// Higher-degree (`p = 4, q = 4`) rational `SpanPoly` works through `eval_lk1` and `eval_pair`
    /// past its polynomial degree; extreme weight-ratio shift cancellation returns `None` so callers
    /// fall back to `piece_partials`; non-positive control weights are not cached.
    #[test]
    fn rational_span_poly_high_degree_and_fallback() {
        use crate::blend::fillet_section::station::nurbs_partials;

        // Degree (4, 4) rational patch far from the origin.
        let (p, q, nu, nv) = (4, 4, 5, 5);
        let u = vec![0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0];
        let v = vec![0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0];
        let mut pw = Vec::new();
        for i in 0..nu {
            for j in 0..nv {
                let w = 1.0 + 0.15 * ((i * 3 + j * 5) % 4) as f64;
                let x = 500.0 + i as f64 * 0.8;
                let y = -300.0 + j as f64 * 0.6;
                let z = 200.0 + ((i + j) % 3) as f64 * 0.25;
                pw.extend([x * w, y * w, z * w, w]);
            }
        }
        let net = Nurbs {
            p,
            q,
            nu,
            nv,
            u,
            v,
            pw,
        };
        let sp = SpanPoly::build(&net, 4, 4).unwrap();
        assert!(matches!(sp.data, SpanCoeffs::Rational { .. }));
        let u_box = Ivl::new(0.7, 0.85);
        let v_box = Ivl::new(0.1, 0.25);
        let u_m = Ivl::from(u_box.mid());
        let v_m = Ivl::from(v_box.mid());
        let ([s1, su1, sv1], sm1) = sp.eval_lk1(u_box, v_box, Some((u_m, v_m))).unwrap();
        assert!(sm1.is_some());
        let lk = 5;
        let (pr, pm) = sp
            .eval_pair(u_box, v_box, lk, Some((u_m, v_m, lk - 1)))
            .unwrap();
        assert!(pm.is_some());

        let comps = |v: V3<Ivl>| [v.x, v.y, v.z];
        let overlaps = |a: Ivl, b: Ivl| a.lo <= b.hi && b.lo <= a.hi;
        for i in 0..=4 {
            for j in 0..=4 {
                let uu = if i == 4 {
                    u_box.hi
                } else {
                    u_box.lo + (u_box.hi - u_box.lo) * f64::from(i) / 4.0
                };
                let vv = if j == 4 {
                    v_box.hi
                } else {
                    v_box.lo + (v_box.hi - v_box.lo) * f64::from(j) / 4.0
                };
                let at = nurbs_partials(&net, 4, 4, Ivl::from(uu), Ivl::from(vv), lk);
                for (pa, pb, v_lk1) in [(0, 0, s1), (1, 0, su1), (0, 1, sv1)] {
                    for (xe, ee) in comps(at.at(pa, pb)).iter().zip(comps(v_lk1)) {
                        assert!(ee.is_finite() && overlaps(*xe, ee));
                    }
                }
                for a in 0..=lk {
                    for c in 0..=(lk - a) {
                        for (xe, ee) in comps(at.at(a, c)).iter().zip(comps(pr.at(a, c))) {
                            assert!(ee.is_finite() && overlaps(*xe, ee));
                        }
                    }
                }
            }
        }

        // Extreme weight ratio: `w[0,0] = 1e14`, rest `1.0`. Near `(0.999, 0.999)` the true
        // weight is ~1.0 while shifting from `(0.5, 0.5)` where `W ~ 1.5e12` loses precision, so
        // `SpanPoly` must return `None` to trigger the `piece_partials` fallback.
        let mut pw_ext = Vec::new();
        for i in 0_u32..4 {
            for j in 0_u32..4 {
                let w = if i == 0 && j == 0 { 1e14 } else { 1.0 };
                pw_ext.extend([f64::from(i) * w, f64::from(j) * w, 0.0, w]);
            }
        }
        let ext = Nurbs {
            p: 3,
            q: 3,
            nu: 4,
            nv: 4,
            u: vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            v: vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            pw: pw_ext,
        };
        let sp_ext = SpanPoly::build(&ext, 3, 3).unwrap();
        let corner_u = Ivl::new(0.999, 0.999);
        let corner_v = Ivl::new(0.999, 0.999);
        assert!(sp_ext.eval_lk1(corner_u, corner_v, None).is_none());
        assert!(sp_ext.eval_pair(corner_u, corner_v, 2, None).is_none());
        assert!(piece_partials(&ext, (3, 3), corner_u, corner_v, 2).is_some());

        // Non-positive control weight is refused by `SpanPoly::build`.
        let mut bad = ext;
        bad.pw[3] = -1.0;
        assert!(SpanPoly::build(&bad, 3, 3).is_none());
    }

    /// Closed-form containment oracle for cached rational `SpanPoly` derivatives, including
    /// orders strictly above the polynomial degree (`p = q = 1`, verified through `lk = 4`).
    #[test]
    fn rational_span_poly_closed_form_derivative_containment() {
        // Bilinear rational patch on [0, 1]^2 with W(u, v) = (1 + u)(1 + v):
        //   x(u, v) = 100 + 1 / (1 + u)
        //   y(u, v) = -50 + 1 / (1 + v)
        //   z(u, v) = 200 + 1 / ((1 + u)(1 + v))
        // Homogeneous control points P_h[i, j] = (x*w, y*w, z*w, w):
        //   (0,0): w=1, (101, -49, 201, 1)
        //   (0,1): w=2, (202, -99, 401, 2)
        //   (1,0): w=2, (201, -98, 401, 2)
        //   (1,1): w=4, (402, -198, 801, 4)
        let net = Nurbs {
            p: 1,
            q: 1,
            nu: 2,
            nv: 2,
            u: vec![0.0, 0.0, 1.0, 1.0],
            v: vec![0.0, 0.0, 1.0, 1.0],
            pw: vec![
                101.0, -49.0, 201.0, 1.0, 202.0, -99.0, 401.0, 2.0, 201.0, -98.0, 401.0, 2.0,
                402.0, -198.0, 801.0, 4.0,
            ],
        };
        let sp = SpanPoly::build(&net, 1, 1).unwrap();
        assert!(matches!(sp.data, SpanCoeffs::Rational { .. }));

        let fact = |k: usize| (1..=k).fold(1.0_f64, |acc, m| acc * m as f64);
        let pow = |base: f64, exp: usize| (0..exp).fold(1.0_f64, |acc, _| acc * base);
        let exact_deriv = |u: f64, v: f64, a: usize, c: usize| -> [f64; 3] {
            let sign_a = if a % 2 == 0 { 1.0 } else { -1.0 };
            let sign_c = if c % 2 == 0 { 1.0 } else { -1.0 };
            let du = pow(1.0 + u, a + 1);
            let dv = pow(1.0 + v, c + 1);
            let x = if c > 0 {
                0.0
            } else if a == 0 {
                100.0 + 1.0 / (1.0 + u)
            } else {
                sign_a * fact(a) / du
            };
            let y = if a > 0 {
                0.0
            } else if c == 0 {
                -50.0 + 1.0 / (1.0 + v)
            } else {
                sign_c * fact(c) / dv
            };
            let z = if a == 0 && c == 0 {
                200.0 + 1.0 / ((1.0 + u) * (1.0 + v))
            } else {
                sign_a * sign_c * fact(a) * fact(c) / (du * dv)
            };
            [x, y, z]
        };

        let u_box = Ivl::new(0.25, 0.375);
        let v_box = Ivl::new(0.5, 0.625);
        let lk = 4; // strictly exceeds polynomial degree p = q = 1
        let ([s1, su1, sv1], _) = sp.eval_lk1(u_box, v_box, None).unwrap();
        let (pr, _) = sp.eval_pair(u_box, v_box, lk, None).unwrap();

        let comps = |p: V3<Ivl>| [p.x, p.y, p.z];
        for i in 0..=4 {
            let u = u_box.lo + (u_box.hi - u_box.lo) * f64::from(i) / 4.0;
            for j in 0..=4 {
                let v = v_box.lo + (v_box.hi - v_box.lo) * f64::from(j) / 4.0;
                for (pa, pb, v_lk1) in [(0, 0, s1), (1, 0, su1), (0, 1, sv1)] {
                    let ex = exact_deriv(u, v, pa, pb);
                    for (val, ivl) in ex.into_iter().zip(comps(v_lk1)) {
                        assert!(
                            ivl.lo <= val && val <= ivl.hi,
                            "lk1 P[{pa}][{pb}] at ({u},{v}): {val} not in {ivl:?}"
                        );
                    }
                }
                for a in 0..=lk {
                    for c in 0..=(lk - a) {
                        let ex = exact_deriv(u, v, a, c);
                        for (val, ivl) in ex.into_iter().zip(comps(pr.at(a, c))) {
                            assert!(
                                ivl.lo <= val && val <= ivl.hi,
                                "pair P[{a}][{c}] at ({u},{v}): {val} not in {ivl:?}"
                            );
                        }
                    }
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
