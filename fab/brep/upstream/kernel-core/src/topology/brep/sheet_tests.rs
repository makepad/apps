
    use super::*;
    use crate::nurbs::math::NOW;
    use crate::topology::EdgeId;

    /// Independently constructed exact spline surfaces S(u,v) = (u,v,uv) have
    /// trims overlapping on [1/4,3/4] x [1/8,7/8]. The intersection curves form
    /// the rim of this region. If an overlap verdict is treated as a measured
    /// whole-surface distance, `FaceIntersect` takes both faces' edges and
    /// returns two copies of each shared side.
    #[test]
    fn overlapping_spline_faces_return_each_boundary_once() {
        use crate::intersect::api_intersectors::{intersect_faces, FaceBodies};

        const TOL: f64 = 1e-6;

        let mut k = Kernel::default();
        let make_face = |k: &mut Kernel, u_min, u_max| {
            let net = NurbSurface::new(
                vec![
                    vec![
                        CPoint::new(0.0, 0.0, 0.0, NOW),
                        CPoint::new(0.0, 1.0, 0.0, NOW),
                    ],
                    vec![
                        CPoint::new(1.0, 0.0, 0.0, NOW),
                        CPoint::new(1.0, 1.0, 1.0, NOW),
                    ],
                ],
                1,
                1,
                vec![0.0, 0.0, 1.0, 1.0],
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap();
            let mut b = new_brep(k, USE_DEFAULT, USE_DEFAULT).unwrap();
            b.set_tolerance(TOL);
            let trim = Extent2d::from_bounds(u_min, 0.125, u_max, 0.875);
            let f = face_on(k, &mut b, of(&net), &trim).unwrap();
            b.refresh_cached_topology();
            (b, f)
        };
        let (mut a, fa) = make_face(&mut k, 0.0, 0.75);
        let (mut b, fb) = make_face(&mut k, 0.25, 1.0);
        let hit = intersect_faces(&k, FaceBodies::Two(&mut a, &mut b), fa, fb, true).unwrap();

        assert_eq!(hit.curves.len(), 4, "one curve for each overlap side");
        assert!(hit.points.unwrap().is_empty());
        let sides = [
            (true, 0.25, 0.125, 0.875),
            (true, 0.75, 0.125, 0.875),
            (false, 0.125, 0.25, 0.75),
            (false, 0.875, 0.25, 0.75),
        ];
        let mut seen = [false; 4];
        for curve in &hit.curves {
            let ivl = curve.natural_interval();
            let samples = [0.0, 0.25, 0.5, 0.75, 1.0]
                .map(|t| curve.evaluate_point(&k, ivl.evaluate(t)).unwrap());
            assert!(samples.iter().all(|p| (p.z - p.x * p.y).abs() < TOL));
            let side = sides
                .iter()
                .position(|&(fixed_x, level, lo, hi)| {
                    let axes = |p: Point3| if fixed_x { (p.x, p.y) } else { (p.y, p.x) };
                    let (_, start) = axes(samples[0]);
                    let (_, end) = axes(samples[4]);
                    (start.min(end) - lo).abs() < TOL
                        && (start.max(end) - hi).abs() < TOL
                        && samples.iter().all(|&p| {
                            let (fixed, along) = axes(p);
                            (fixed - level).abs() < TOL && (lo - TOL..=hi + TOL).contains(&along)
                        })
                })
                .expect("each curve spans one complete, expected overlap side");
            assert!(!seen[side], "duplicate overlap side {side}");
            seen[side] = true;
        }
        assert!(seen.into_iter().all(|matched| matched));
    }

    /// A row of the crease's net at `x`, `z`: y from 0 to 4.
    fn row(x: f64, z: f64) -> Vec<CPoint> {
        vec![CPoint::new(x, 0.0, z, NOW), CPoint::new(x, 4.0, z, NOW)]
    }

    /// A surface of degree 1 both ways on the rows at `(x, z)`, over u knots `u`.
    fn spline(rows: &[(f64, f64)], u: &[f64]) -> NurbSurface {
        NurbSurface::new(
            rows.iter().map(|&(x, z)| row(x, z)).collect(),
            1,
            1,
            u.to_vec(),
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap()
    }

    /// The crease: flat from x = 0 to 5, then up to z = 5; its knot u = 0.5 the crease.
    fn crease() -> NurbSurface {
        spline(
            &[(0.0, 0.0), (5.0, 0.0), (5.0, 5.0)],
            &[0.0, 0.0, 0.5, 1.0, 1.0],
        )
    }

    fn of(n: &NurbSurface) -> Surface {
        Surface::from(BSplineSurface::from_gw_nurb(n))
    }

    /// The net and knots, bit for bit.
    fn bits(s: &NurbSurface) -> (Vec<u64>, Vec<u64>, Vec<[u64; 4]>) {
        let knots = |x: &[f64]| x.iter().map(|t| t.to_bits()).collect();
        let net = s
            .rows()
            .flatten()
            .map(|c| [c.x.to_bits(), c.y.to_bits(), c.z.to_bits(), c.w.to_bits()])
            .collect();
        (knots(s.u_knots()), knots(s.v_knots()), net)
    }

    #[test]
    fn a_sheet_cut_from_a_surface_gives_the_surface_back() {
        let mut k = Kernel::default();
        let s = crease();
        let (b, made) = sheet_of(&mut k, of(&s), &[0.5], &[], 1e-6).unwrap();
        assert_eq!(made.len(), 2);
        let pieces = one_surface(&k, &b).unwrap().unwrap();
        assert_eq!(pieces.u_cuts, [0.5]);
        assert!(pieces.v_cuts.is_empty());
        // the faces in the order the sheet made them
        let ids = |x: &[(FaceId, Extent2d)]| x.iter().map(|(f, _)| *f).collect::<Vec<_>>();
        assert_eq!(ids(&pieces.faces), ids(&made));
        let SurfaceKind::BSpline(back) = pieces.surface.kind() else {
            panic!("not a B-spline: {:?}", pieces.surface.kind());
        };
        assert_eq!(bits(back.gw_nurb().unwrap()), bits(&s));
        // the first piece is on the whole box's u min side and both v sides, not its u max
        let (_, first) = made[0];
        assert!(pieces.on_side(&first, BoxSide::UMin));
        assert!(!pieces.on_side(&first, BoxSide::UMax));
        assert!(pieces.on_side(&first, BoxSide::VMin) && pieces.on_side(&first, BoxSide::VMax));
    }

    #[test]
    fn faces_that_do_not_continue_each_other_are_not_one_surface() {
        let mut k = Kernel::default();
        let left = spline(&[(0.0, 0.0), (5.0, 0.0)], &[0.0, 0.0, 0.5, 0.5]);
        let sheet = |k: &mut Kernel, right: &NurbSurface| {
            let mut b = new_brep(k, USE_DEFAULT, USE_DEFAULT).unwrap();
            for n in [&left, right] {
                let s = of(n);
                let bx = s.natural_uv_domain_with_nurb(k).unwrap();
                face_on(k, &mut b, s, &bx).unwrap();
            }
            b.refresh_cached_topology();
            b
        };
        // the right piece where the left one ends: one surface
        let meets = spline(&[(5.0, 0.0), (5.0, 5.0)], &[0.5, 0.5, 1.0, 1.0]);
        let b = sheet(&mut k, &meets);
        assert!(one_surface(&k, &b).unwrap().is_some());
        // lifted off it by 1: not
        let lifted = spline(&[(5.0, 1.0), (5.0, 6.0)], &[0.5, 0.5, 1.0, 1.0]);
        let b = sheet(&mut k, &lifted);
        assert!(one_surface(&k, &b).unwrap().is_none());
    }

    /// The edge of `b` through `p`.
    fn edge_through(k: &Kernel, b: &Brep, p: [f64; 3]) -> EdgeId {
        let p = Point3::new(p[0], p[1], p[2]);
        crate::topology::brep::p1::edges(b, None)
            .unwrap()
            .into_iter()
            .find(|&e| {
                crate::query::api_queries::edge_closest_point(k, b, e, p)
                    .is_ok_and(|c| c.closest.distance < 1e-9)
            })
            .unwrap_or_else(|| panic!("no edge through {p:?}"))
    }

    fn mapped(m: &Merged, e: EdgeId) -> Option<EdgeId> {
        m.edges.iter().find(|(o, _)| *o == e).unwrap().1
    }

    /// tangency-labs/solidcraft#16634: a seam 5e-6 mm from the sheet's boundary, on a body with a
    /// 1e-6 tolerance, is not the boundary edge. It is gone, so the two faces it joined merge.
    #[test]
    fn a_seam_within_ten_tolerances_of_a_boundary_edge_is_gone_and_its_faces_merge() {
        let mut k = Kernel::default();
        let s = spline(&[(0.0, 0.0), (10.0, 0.0)], &[0.0, 0.0, 1.0, 1.0]);
        let (b, _) = sheet_of(&mut k, of(&s), &[5e-7], &[], 1e-6).unwrap();
        assert_eq!(b.face_list().len(), 2);
        let m = merged_faces(&mut k, &b).expect("the seam is gone, so the two faces merge");
        assert_eq!(faces(&m.brep, None).unwrap().len(), 1);
    }

    /// A real join still maps after the ten-tolerance window is narrowed (#16634). The tiny
    /// boundary pieces of a sheet cut ten tolerances from its edge are five tolerances from that
    /// edge's start; they lie on the joined edge, so they map to it. Only the parallel seam, ten
    /// tolerances from the boundary, is gone.
    #[test]
    fn a_joined_boundary_piece_at_five_tolerances_still_maps_to_its_joined_edge() {
        let mut k = Kernel::default();
        let s = spline(&[(0.0, 0.0), (10.0, 0.0)], &[0.0, 0.0, 1.0, 1.0]);
        let (b, _) = sheet_of(&mut k, of(&s), &[1e-6], &[], 1e-6).unwrap();
        let tiny_bottom = edge_through(&k, &b, [5e-6, 0.0, 0.0]);
        let tiny_top = edge_through(&k, &b, [5e-6, 4.0, 0.0]);
        let seam = edge_through(&k, &b, [1e-5, 2.0, 0.0]);
        let m = merged_faces(&mut k, &b).unwrap();
        let bottom = edge_through(&k, &m.brep, [5.0, 0.0, 0.0]);
        let top = edge_through(&k, &m.brep, [5.0, 4.0, 0.0]);
        assert_eq!(mapped(&m, tiny_bottom), Some(bottom));
        assert_eq!(mapped(&m, tiny_top), Some(top));
        assert_eq!(mapped(&m, seam), None);
    }

    /// solidcraft#13619: a least-squares fit of a smooth grid (`lst_sq_approx` of
    /// z = 3 sin(x/12) cos(y/9) on 30 × 20 points 2 mm apart, a 7 × 6 bicubic net) makes a sheet
    /// of one face on its whole box, four edges round it, and the body check passes it with no
    /// finding at all, as `surface.from_net` and every net edit build their sheets.
    #[test]
    fn a_least_squares_fit_makes_a_valid_one_face_sheet() {
        use crate::math::det;
        use crate::nurbs::crv_fit::p1::ParamMethod;
        use crate::topology::brep::{validity_allowing_kinks, KinkedValidity};
        let grid: Vec<Vec<crate::math::Vec3>> = (0..30)
            .map(|i| {
                (0..20)
                    .map(|j| {
                        let (x, y) = (2.0 * f64::from(i), 2.0 * f64::from(j));
                        crate::math::Vec3::new(x, y, 3.0 * det::sin(x / 12.0) * det::cos(y / 9.0))
                    })
                    .collect()
            })
            .collect();
        let fit = crate::nurbs::srf_fit::lst_sq_approx(&grid, 6, 5, 3, 3, ParamMethod::ChordLength)
            .expect("the fit");
        let mut k = Kernel::default();
        let (mut b, _) =
            sheet_on(&mut k, of(&fit), 1e-6).expect("a sheet on the fit (#13619: 1001)");
        assert_eq!((b.face_list().len(), b.edge_list().len()), (1, 4));
        assert_eq!(
            validity_allowing_kinks(&mut k, &mut b).unwrap(),
            KinkedValidity::Valid(Vec::new())
        );
    }

    /// A net with a crease (degree 1, an interior knot) makes a valid sheet but for kink
    /// findings, which the check allows by their typed codes; nothing else is found.
    #[test]
    fn a_creased_sheet_is_valid_but_for_its_kinks() {
        use crate::topology::brep::{validity_allowing_kinks, KinkedValidity};
        let mut k = Kernel::default();
        let (mut b, _) = sheet_on(&mut k, of(&crease()), 1e-6).expect("a creased sheet");
        match validity_allowing_kinks(&mut k, &mut b).unwrap() {
            KinkedValidity::Valid(kinks) => {
                // the crease is found (a check that dropped kink findings would pass an empty
                // list), and every finding is a kink
                assert!(!kinks.is_empty(), "the crease makes no kink finding");
                assert!(
                    kinks
                        .iter()
                        .all(|f| crate::geom::assert_array::labels::KINKS.contains(&f.code)),
                    "{kinks:?}"
                );
            }
            other => panic!("{other:?}"),
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
