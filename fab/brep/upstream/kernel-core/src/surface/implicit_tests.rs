
    use super::*;
    use crate::math::Point3;
    use crate::nurbs::b_spline_curve::KnotType;
    use crate::nurbs::b_spline_surface::{BSplineSurfaceForm, CanonicalSurfaceData};
    use crate::primitive::api_primitives as ap;

    /// The NURBS form of an analytic surface, and its implicit equation.
    fn form_and_equation(k: &Kernel, s: &Surface) -> (BSplineSurface, Implicit) {
        let form = crate::blend::fillet_section::station::as_b_spline(k, s)
            .unwrap()
            .unwrap();
        (
            form.into_owned(),
            AnalyticSupport::of(s).unwrap().implicit(),
        )
    }

    /// The side bounds' reading and decomposition are bounded before they start. A net of
    /// degree 2 whose patches would hold more than `MAX_SIDE_POINTS` control points (100 ×
    /// 100 spans, 9 points each: 90,000) has no bound and is not decomposed; one well under it
    /// (10 × 10 spans) has a bound entry for each of its 100 patches. So for a net of more
    /// points than that, which would make fewer (degree 1, every inner knot of multiplicity
    /// 3: 302 × 302 = 91,204 points, 101 × 101 spans of 4 points = 40,804 made), and for a
    /// single patch of a degree above `MAX_DEGREE` (19 × 2 points). The points are counted
    /// before any knot is read, and a knot vector longer than the net asks is refused unread.
    #[test]
    fn the_side_bounds_decompose_a_bounded_net_only() {
        use crate::nurbs::math::{CPoint, NOW};
        let grid = |p: usize, q: usize, u: Vec<f64>, v: Vec<f64>| {
            let (n, m) = (u.len() - p - 1, v.len() - q - 1);
            let rows = (0..n)
                .map(|i| {
                    (0..m)
                        .map(|j| CPoint::new(i as f64, j as f64, 0.0, NOW))
                        .collect()
                })
                .collect();
            crate::nurbs::srf_basic::Surface::new(rows, p, q, u, v).unwrap()
        };
        let quadratic = |spans: u32| {
            let knots: Vec<f64> = [0.0, 0.0]
                .into_iter()
                .chain((0..=spans).map(f64::from))
                .chain([f64::from(spans); 2])
                .collect();
            grid(2, 2, knots.clone(), knots)
        };
        let sphere = Revolution::Sphere {
            centre: Vec3::new(0.0, 0.0, 0.0),
            radius: 5.0,
        };
        let small = quadratic(10);
        assert_eq!(bezier_points(&small, &mut 0), Some(900));
        assert_eq!(side_points(&small), Some(900));
        assert_eq!(side_bounds(&small, &sphere, None).unwrap().len(), 100);
        let large = quadratic(100);
        assert_eq!(bezier_points(&large, &mut 0), Some(90_000));
        assert!(side_points(&large).is_some_and(|n| n > MAX_SIDE_POINTS));
        assert!(side_bounds(&large, &sphere, None).unwrap().is_empty());
        // (0, 0, 1, 1, 1, 2, 2, 2, …, 100, 100, 100, 101, 101)
        let tripled: Vec<f64> = [0.0, 0.0]
            .into_iter()
            .chain((1..=100).flat_map(|k| [f64::from(k); 3]))
            .chain([101.0, 101.0])
            .collect();
        let dense = grid(1, 1, tripled.clone(), tripled);
        assert_eq!(bezier_points(&dense, &mut 0), Some(40_804));
        assert_eq!(side_points(&dense), Some(91_204));
        assert!(side_bounds(&dense, &sphere, None).unwrap().is_empty());
        let ends = |d: usize| [vec![0.0; d + 1], vec![1.0; d + 1]].concat();
        let high = grid(MAX_DEGREE + 1, 1, ends(MAX_DEGREE + 1), ends(1));
        assert_eq!(bezier_points(&high, &mut 0), Some(38));
        assert_eq!(side_points(&high), None);
        assert!(side_bounds(&high, &sphere, None).unwrap().is_empty());
        // the preflight counted: the small net's spans read 11 knots each way (its 15 less
        // the degree's 2 at each end); the dense net, past the limit by its points alone,
        // reads none; a knot vector longer than its points and degree ask is refused, with
        // none read
        let mut reads = 0;
        assert_eq!(side_points_reading(&small, &mut reads), Some(900));
        assert_eq!(reads, 22);
        let mut reads = 0;
        assert_eq!(side_points_reading(&dense, &mut reads), Some(91_204));
        assert_eq!(reads, 0);
        let knots: Vec<f64> = [0.0, 0.0]
            .into_iter()
            .chain((0..=10).map(f64::from))
            .chain([10.0; 2])
            .collect();
        let long: Vec<f64> = knots.iter().copied().chain([10.0; 1000]).collect();
        let rows = small.cpts();
        let padded = crate::nurbs::srf_basic::Surface::new(rows, 2, 2, long, knots).unwrap();
        let mut reads = 0;
        assert_eq!(side_points_reading(&padded, &mut reads), None);
        assert_eq!(reads, 0);
        assert!(side_bounds(&padded, &sphere, None).unwrap().is_empty());
    }

    /// The cone about Z through the origin, radius `radius` there.
    fn cone(radius: f64, tan_angle: f64) -> Implicit {
        Implicit::Cone {
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            radius,
            tan_angle,
        }
    }

    /// [`off_surface_bound`] of a plane patch a known distance off a plane: the bilinear
    /// patch at x = 2 (y, z from 0 to 1) lies 0.5 from the plane x = 1.5, and its equation
    /// is linear in the homogeneous coordinates (weights 1), so the bound is 0.5 within a
    /// few roundings (PROVEN: never below the true distance), and on the plane x = 2 only
    /// the counted rounding (the slack `2 γ₄₈ · 4 · 2 ≈ 8.5e-14`, `4 = |H|∞ + |O|∞ W`, plus
    /// the coefficients' `τ = γ₃₂ · 4 ≈ 1.4e-14`, under 2e-13). Not a number in a control
    /// point or in the equation has no bound. Cut from a net a million times larger, the
    /// same patch carries that net's rounding: at least `2 γ₄₈ · 2e6 · 2 ≈ 4.3e-8`.
    #[test]
    fn a_plane_patch_off_a_plane_is_bounded_by_its_distance() {
        let patch = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 1,
            control_points: &[
                Point3::new(2.0, 0.0, 0.0),
                Point3::new(2.0, 1.0, 0.0),
                Point3::new(2.0, 0.0, 1.0),
                Point3::new(2.0, 1.0, 1.0),
            ],
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[2, 2],
            v_multiplicities: &[2, 2],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&[1.0; 4]),
            uv_domain: None,
        })
        .unwrap();
        let plane = |x: f64| Implicit::Plane {
            origin: Vec3::new(x, 0.0, 0.0),
            normal: Vec3::X,
        };
        let off = off_surface_bound(&patch, &plane(1.5), &patch)
            .unwrap()
            .unwrap();
        assert!((0.5..=0.5 * (1.0 + 1e-12)).contains(&off), "{off:e}");
        let on = off_surface_bound(&patch, &plane(2.0), &patch)
            .unwrap()
            .unwrap();
        assert!((0.0..=2e-13).contains(&on), "{on:e}");
        let large = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 1,
            control_points: &[
                Point3::new(2e6, 0.0, 0.0),
                Point3::new(2e6, 1.0, 0.0),
                Point3::new(2e6, 0.0, 1.0),
                Point3::new(2e6, 1.0, 1.0),
            ],
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[2, 2],
            v_multiplicities: &[2, 2],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&[1.0; 4]),
            uv_domain: None,
        })
        .unwrap();
        let from_large = off_surface_bound(&patch, &plane(2.0), &large)
            .unwrap()
            .unwrap();
        assert!(from_large >= 2.0 * gamma(48) * 2e6 * 2.0, "{from_large:e}");
        // (not a number in the equation, or in a control point)
        let nan_plane = Implicit::Plane {
            origin: Vec3::new(f64::NAN, 0.0, 0.0),
            normal: Vec3::X,
        };
        assert_eq!(off_surface_bound(&patch, &nan_plane, &patch).unwrap(), None);
        assert_eq!(
            off_surface_bound(&patch, &cone(1.0, f64::NAN), &patch).unwrap(),
            None
        );
        let nan_patch = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 1,
            control_points: &[
                Point3::new(2.0, 0.0, 0.0),
                Point3::new(f64::NAN, 1.0, 0.0),
                Point3::new(2.0, 0.0, 1.0),
                Point3::new(2.0, 1.0, 1.0),
            ],
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[2, 2],
            v_multiplicities: &[2, 2],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&[1.0; 4]),
            uv_domain: None,
        });
        // (a patch so small that its coefficients' rounding `τ` is below
        // `MIN_POSITIVE / ε`, where underflow is outside the `γ` model: no bound)
        let tiny = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 1,
            control_points: &[
                Point3::new(2e-300, 0.0, 0.0),
                Point3::new(2e-300, 1e-300, 0.0),
                Point3::new(2e-300, 0.0, 1e-300),
                Point3::new(2e-300, 1e-300, 1e-300),
            ],
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[2, 2],
            v_multiplicities: &[2, 2],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&[1.0; 4]),
            uv_domain: None,
        })
        .unwrap();
        let tiny_plane = Implicit::Plane {
            origin: Vec3::new(1.5e-300, 0.0, 0.0),
            normal: Vec3::X,
        };
        assert_eq!(off_surface_bound(&tiny, &tiny_plane, &tiny).unwrap(), None);
        // (not a number in one coordinate of a source point outside the patch, the others
        // finite: `max` would hide it, and the source's size would not be a number)
        let mut source = patch.gw_nurb().unwrap().clone();
        source.cpt_mut(0, 1).unwrap().x = f64::NAN;
        let source = BSplineSurface::from_nurb(source, true);
        assert_eq!(
            off_surface_bound(&patch, &plane(1.5), &source).unwrap(),
            None
        );
        // (a surface that cannot be made from it is refused earlier, as well)
        if let Ok(nan_patch) = nan_patch {
            assert_eq!(
                off_surface_bound(&nan_patch, &plane(2.0), &nan_patch).unwrap_or(None),
                None
            );
        }
    }

    /// [`off_surface_bound`] of a cylinder r 50, z 0 to 100, as the kernel stores it (a
    /// rational form, exact in exact arithmetic): within roundings of 0 against its own
    /// equation, and against the cylinders r 50 ∓ 1e-3 about the same axis, which every
    /// point of it lies exactly 1e-3 from, at least 1e-3 (PROVEN: never below the true
    /// distance) and at most 5e-3: `|ρ² − ρ_P²| / ρ_P` is `(ρ + ρ_P) / ρ_P ≈ 2` times the
    /// distance, and the rational form's weights 1 and √2/2 give coefficients up to `W₀⁻² =
    /// 2` times the values (ARGUED, so about 4e-3).
    #[test]
    fn a_cylinder_is_bounded_by_its_distance_from_a_coaxial_cylinder() {
        let k = Kernel::default();
        let s = Surface::from(ap::create_cylinder_surface(&k, Point3::ZERO, 50.0, 100.0).unwrap());
        let (form, own) = form_and_equation(&k, &s);
        let on = off_surface_bound(&form, &own, &form).unwrap().unwrap();
        assert!((0.0..=1e-9).contains(&on), "{on:e}");
        for r in [50.0 - 1e-3, 50.0 + 1e-3] {
            let off = off_surface_bound(&form, &cone(r, 0.0), &form)
                .unwrap()
                .unwrap();
            assert!((1e-3..=5e-3).contains(&off), "{r} {off:e}");
        }
    }

    /// [`off_surface_bound`] of a frustum r 50 at z 0 to r 30 at z 100 as the kernel
    /// stores it: within roundings of 0 against its own equation; against the cone of the
    /// same axis and angle shifted out by 1e-3 in radius (every point of the frustum is
    /// 1e-3 · cos(semi-angle) from it), at least that distance (PROVEN) and at most eight
    /// times it: `|ρ² − ρ_P²|` is up to `(50 + 50)` times the radial offset and is divided
    /// by the least radius 30, the weights give up to 2 more, and the radial offset is
    /// `√(1 + t²)` times the distance (ARGUED, so about 6.8; MEASURED 6.80). A sphere's
    /// equation has no bound (`None`).
    #[test]
    fn a_cone_is_bounded_by_its_distance_from_a_shifted_cone() {
        let k = Kernel::default();
        let s =
            Surface::from(ap::create_cone_surface(&k, Point3::ZERO, 50.0, 30.0, 100.0).unwrap());
        let (form, own) = form_and_equation(&k, &s);
        let on = off_surface_bound(&form, &own, &form).unwrap().unwrap();
        assert!((0.0..=1e-9).contains(&on), "{on:e}");
        let Implicit::Cone {
            origin,
            axis,
            radius,
            tan_angle,
        } = own
        else {
            panic!("{own:?}");
        };
        let shifted = Implicit::Cone {
            origin,
            axis,
            radius: radius + 1e-3,
            tan_angle,
        };
        let d = 1e-3 / (1.0 + tan_angle * tan_angle).sqrt();
        let off = off_surface_bound(&form, &shifted, &form).unwrap().unwrap();
        assert!(d <= off && off <= 8.0 * d, "{d:e} {off:e}");
        let sphere = Implicit::Sphere {
            centre: Vec3::ZERO,
            radius: 50.0,
        };
        assert_eq!(off_surface_bound(&form, &sphere, &form).unwrap(), None);
    }

    /// solidcore#3472: [`cone_radius_floor`] of the frustum r 50 at z 0 to r 30 at z 100
    /// against its own equation is its least radius 30, less only its roundings (PROVEN:
    /// at most 30, the floor encloses it). Cut at half the generator's span (`net_cut`),
    /// each half's floor is its own least radius, 40 below and 30 above (whichever end the
    /// generator starts at), the 40 less what the cut reaches past the half: `net_cut` cuts
    /// a box widened by `2e-8 (1 + |bound|)` past the extraction's snapping (MEASURED
    /// 39.9999998). Against the same cone narrowed by 40 (radii 10 to −10) the
    /// frustum runs through the apex onto the other nappe, and the floor is negative,
    /// about −10. A sphere's equation is not a cone (`None`).
    #[test]
    fn a_cone_radius_floor_is_the_least_radius_over_the_net() {
        use crate::boolean::topology_intersector::curved_strip::net_cut;
        let k = Kernel::default();
        let s =
            Surface::from(ap::create_cone_surface(&k, Point3::ZERO, 50.0, 30.0, 100.0).unwrap());
        let (form, own) = form_and_equation(&k, &s);
        let near = |got: f64, want: f64| want - 1e-9 <= got && got <= want;
        let whole = cone_radius_floor(&form, &own, &form).unwrap().unwrap();
        assert!(near(whole, 30.0), "{whole}");
        // the generator runs along v unless the parameters are swapped: cut its span in two
        // and find the halves' floors 40 and 30 in some order
        let dom = form.natural_uv_domain();
        let halves = [(0.0, 0.5), (0.5, 1.0)].map(|(a, b)| {
            [
                Extent2d::from_bounds(
                    dom.min().x,
                    dom.v_interval().evaluate(a),
                    dom.max().x,
                    dom.v_interval().evaluate(b),
                ),
                Extent2d::from_bounds(
                    dom.u_interval().evaluate(a),
                    dom.min().y,
                    dom.u_interval().evaluate(b),
                    dom.max().y,
                ),
            ]
        });
        let floors = |i: usize| {
            let mut got = halves.map(|h| {
                let cut = BSplineSurface::from_nurb(net_cut(&form, &h[i]).unwrap(), true);
                cone_radius_floor(&cut, &own, &form).unwrap().unwrap()
            });
            got.sort_by(f64::total_cmp);
            got
        };
        let [low, high] = [floors(0), floors(1)]
            .into_iter()
            .find(|f| f[1] > 35.0)
            .unwrap();
        // (the cut half reaches past the middle by the widening, where the radius is lower)
        let past = |got: f64, want: f64| want - 1e-6 <= got && got <= want;
        assert!(near(low, 30.0) && past(high, 40.0), "{low} {high}");
        let Implicit::Cone {
            origin,
            axis,
            radius,
            tan_angle,
        } = own
        else {
            panic!("{own:?}");
        };
        let narrowed = Implicit::Cone {
            origin,
            axis,
            radius: radius - 40.0,
            tan_angle,
        };
        let through = cone_radius_floor(&form, &narrowed, &form).unwrap().unwrap();
        assert!(near(through, -10.0), "{through}");
        let sphere = Implicit::Sphere {
            centre: Vec3::ZERO,
            radius: 50.0,
        };
        assert_eq!(cone_radius_floor(&form, &sphere, &form).unwrap(), None);
    }

    /// A homogeneous point and the length of the longest chain of
    /// [`CPoint::combine2`](crate::nurbs::math::CPoint::combine2) levels behind it.
    type Tracked = (crate::nurbs::math::CPoint, usize);

    fn mix(a: f64, x: Tracked, b: f64, y: Tracked) -> Tracked {
        (
            crate::nurbs::math::CPoint::combine2(a, x.0, b, y.0),
            x.1.max(y.1) + 1,
        )
    }

    /// One column (or row) of `extract_patch` over `[a, b]`, its loops as written there
    /// (`a`, `b` inside the domain and off the knots, so nothing snaps).
    fn extract_line(pts: &[Tracked], p: usize, u: &[f64], a: f64, b: f64) -> Vec<Tracked> {
        use crate::nurbs::knots::{KnotVector, Side};
        let kv = KnotVector::from_slice(u).unwrap();
        let (span_l, mul) = kv.find_span_and_mult(p, a, Side::Left).unwrap();
        let (span_r, mur) = kv.find_span_and_mult(p, b, Side::Left).unwrap();
        let (p, span_l, mul, span_r, mur) = (
            p as isize,
            span_l as isize,
            mul as isize,
            span_r as isize,
            mur as isize,
        );
        let at = |i: isize| u[i as usize];
        let (is, ie) = (span_l - p, span_r - mur);
        let n = ie - is;
        let mut aw: Vec<Tracked> = pts[is as usize..=ie as usize].to_vec();
        let ll = span_l - p;
        for i in 1..=p - mul {
            for j in 0..=p - i - mul {
                let left = at(ll + i + j);
                let alf = (a - left) / (at(span_l + j + 1) - left);
                let (j, oma) = (j as usize, 1.0 - alf);
                aw[j] = mix(alf, aw[j + 1], oma, aw[j]);
            }
        }
        let (lr, lk) = (span_r - p, n - p + mur);
        for i in 1..=p - mur {
            let mut j = p - i - mur;
            while j >= 0 {
                let k = (lk + i + j) as usize;
                let left = at(lr + i + j).max(a);
                let alf = (b - left) / (at(span_r + j + 1) - left);
                aw[k] = mix(alf, aw[k], 1.0 - alf, aw[k - 1]);
                j -= 1;
            }
        }
        aw
    }

    /// One column (or row) of [`decompose_to_bez`], its loops as written there: the
    /// Bézier segments.
    fn decompose_line(pts: &[Tracked], p: usize, u: &[f64]) -> Vec<Vec<Tracked>> {
        let r = u.len() - 1;
        let mut bw: Vec<Tracked> = pts[..=p].to_vec();
        let mut nbw = bw.clone();
        let (mut al, mut om) = (vec![0.0; p], vec![0.0; p]);
        let (mut isu, mut ieu) = (p, p + 1);
        let mut out = Vec::new();
        while ieu < r {
            let i0 = ieu;
            while ieu < r && u[ieu] == u[ieu + 1] {
                ieu += 1;
            }
            let mlu = ieu - i0 + 1;
            // (the last strip ends at the clamped end, `mlu = p + 1`: no insertion, and
            // nothing is saved)
            let ru = p.saturating_sub(mlu);
            if mlu < p {
                let num = u[ieu] - u[isu];
                for i in (mlu + 1..=p).rev() {
                    let x = num / (u[isu + i] - u[isu]);
                    al[i - mlu - 1] = x;
                    om[i - mlu - 1] = 1.0 - x;
                }
                for i in 1..=ru {
                    let su = mlu + i;
                    for j in (su..=p).rev() {
                        bw[j] = mix(al[j - su], bw[j], om[j - su], bw[j - 1]);
                    }
                    if ieu < r {
                        nbw[ru - i] = bw[p];
                    }
                }
            }
            out.push(bw.clone());
            if ieu < r {
                for i in ru..=p {
                    nbw[i] = pts[ieu - p + i];
                }
            }
            isu = ieu;
            ieu += 1;
            core::mem::swap(&mut bw, &mut nbw);
        }
        out
    }

    /// The deepest chain over the Bézier patches of `net` (rows u, columns v), decomposed
    /// as [`decompose_to_bez`] does, each point checked bit-equal to `real`'s.
    fn deepest(
        net: &[Vec<Tracked>],
        p: usize,
        q: usize,
        u: &[f64],
        v: &[f64],
        real: &[Vec<crate::nurbs::srf_basic::Surface>],
    ) -> usize {
        let cols: Vec<Vec<Vec<Tracked>>> = (0..net[0].len())
            .map(|l| {
                let col: Vec<Tracked> = net.iter().map(|row| row[l]).collect();
                decompose_line(&col, p, u)
            })
            .collect();
        let mut depth = 0;
        for (iu, real_row) in real.iter().enumerate() {
            assert_eq!(cols[0].len(), real.len());
            for k in 0..=p {
                let row: Vec<Tracked> = cols.iter().map(|c| c[iu][k]).collect();
                let segs = decompose_line(&row, q, v);
                assert_eq!(segs.len(), real_row.len());
                for (seg, patch) in segs.iter().zip(real_row) {
                    let got: Vec<_> = patch.rows().nth(k).unwrap().to_vec();
                    let want: Vec<_> = seg.iter().map(|t| t.0).collect();
                    assert_eq!(got, want, "p {p} q {q} strip {iu} row {k}");
                    depth = seg.iter().fold(depth, |d, t| d.max(t.1));
                }
            }
        }
        depth
    }

    /// B7 of #18612's review: [`off_surface_bound`]'s `γ` covers the longest chain of
    /// knot-insertion levels its patches carry. For degrees 1 to 10 in u and v, on
    /// nets with simple interior knots (where the decomposition's chains through saved
    /// points are longest, `p (p − 1) / 2`) and with knots of mixed multiplicity, the
    /// loops of `extract_patch` and [`decompose_to_bez`] run on tracked points (bit-equal
    /// to the real ones), from the net itself (`form` as its own `source`) and from every
    /// patch cut from inside one span to inside the same or a later one. The deepest chain
    /// `L` must be within [`insertion_levels`] and `γ`'s index at least `8 L + 9` (eight
    /// roundings a level, one for the size's feedback, eight for the coefficients'
    /// scale). MEASURED: simple knots give the decomposition alone exactly
    /// `p (p − 1) / 2 + q (q − 1) / 2`, the cut patches 4 levels at `(1, 1)` (the count's
    /// 4), 41 at `(9, 1)` and 96 at `(10, 10)` (counted 130). The count before r4,
    /// `32 (p + q) + 8` from `L ≤ 4 (p + q) − 4`, fails it from `(1, 9)` and `(9, 1)`.
    #[test]
    fn the_rounding_count_covers_the_insertion_chains() {
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as Net;
        use crate::nurbs::srf_tool::p1::extract_patch;
        // clamped knots on [0, spans] with interior multiplicities `mults`
        let knots = |p: usize, mults: &[usize]| {
            let mut u = vec![0.0; p + 1];
            for (i, &m) in mults.iter().enumerate() {
                let t = (i + 1) as f64 + 0.13 * ((i * 7) % 5) as f64;
                u.extend(std::iter::repeat_n(t, m.min(p)));
            }
            let end = (mults.len() + 1) as f64 + 0.5;
            u.extend(std::iter::repeat_n(end, p + 1));
            u
        };
        let mut worst = 0;
        for p in 1..=10_usize {
            for q in 1..=10_usize {
                let simple = |d: usize| vec![1; d + 2];
                let mixed = |d: usize| (0..d + 3).map(|i| [1, 2, 1, 3][i % 4]).collect::<Vec<_>>();
                for (mu, mv) in [(simple(p), simple(q)), (mixed(p), mixed(q))] {
                    let (u, v) = (knots(p, &mu), knots(q, &mv));
                    let (rows, cols) = (u.len() - p - 1, v.len() - q - 1);
                    let net: Vec<Vec<CPoint>> = (0..rows)
                        .map(|i| {
                            (0..cols)
                                .map(|j| {
                                    let (x, y) = (i as f64, j as f64);
                                    let w = 1.0 + 0.25 * det::sin(1.3 * x + 0.7 * y).abs();
                                    CPoint::new(
                                        w * (x + 0.1 * det::sin(y)),
                                        w * (y + 0.1 * det::cos(x)),
                                        w * det::sin(0.3 * x * y),
                                        w,
                                    )
                                })
                                .collect()
                        })
                        .collect();
                    let tracked: Vec<Vec<Tracked>> = net
                        .iter()
                        .map(|row| row.iter().map(|&c| (c, 0)).collect())
                        .collect();
                    let source = Net::new(net, p, q, u.clone(), v.clone()).unwrap();
                    // the net decomposed as it is
                    let own = deepest(&tracked, p, q, &u, &v, &decompose_to_bez(&source).unwrap());
                    // patches cut from it, each from inside a span to inside a later one
                    // (or the same), the same choice in u and v: the extraction's chains
                    // feed the decomposition's
                    let spans = |k: &[f64], d: usize| -> Vec<usize> {
                        (d..k.len() - d - 1).filter(|&i| k[i] < k[i + 1]).collect()
                    };
                    let (su, sv) = (spans(&u, p), spans(&v, q));
                    let inside = |k: &[f64], i: usize, f: f64| k[i] + f * (k[i + 1] - k[i]);
                    let mut from_cut = 0;
                    for a in 0..su.len().max(sv.len()) {
                        for b in a..su.len().max(sv.len()) {
                            let pick = |s: &[usize], i: usize| s[i.min(s.len() - 1)];
                            let (ul, ur) = (
                                inside(&u, pick(&su, a), 0.37),
                                inside(&u, pick(&su, b), 0.61),
                            );
                            let (vl, vr) = (
                                inside(&v, pick(&sv, a), 0.41),
                                inside(&v, pick(&sv, b), 0.58),
                            );
                            let rect = crate::nurbs::geom::Rectangle {
                                ul,
                                ur,
                                vb: vl,
                                vt: vr,
                            };
                            let cut = extract_patch(&source, rect).unwrap();
                            let (_, _, cr, cs) = cut.array_sizes();
                            let aw: Vec<Vec<Tracked>> = (0..cols)
                                .map(|l| {
                                    let col: Vec<Tracked> =
                                        tracked.iter().map(|row| row[l]).collect();
                                    extract_line(&col, p, &u, ul, ur)
                                })
                                .collect();
                            let cut_net: Vec<Vec<Tracked>> = (0..aw[0].len())
                                .map(|i| {
                                    let row: Vec<Tracked> = aw.iter().map(|c| c[i]).collect();
                                    extract_line(&row, q, &v, vl, vr)
                                })
                                .collect();
                            let real: Vec<Vec<CPoint>> =
                                cut.rows().map(<[CPoint]>::to_vec).collect();
                            let mirror: Vec<Vec<CPoint>> = cut_net
                                .iter()
                                .map(|row| row.iter().map(|t| t.0).collect())
                                .collect();
                            assert_eq!(real, mirror, "p {p} q {q} box {a} {b}: the extraction");
                            from_cut = from_cut.max(deepest(
                                &cut_net,
                                p,
                                q,
                                &cut.u_knots()[..=cr],
                                &cut.v_knots()[..=cs],
                                &decompose_to_bez(&cut).unwrap(),
                            ));
                        }
                    }
                    let chain = own.max(from_cut);
                    worst = worst.max(chain);
                    assert!(
                        chain <= insertion_levels(p, q),
                        "p {p} q {q}: {chain} levels, {} counted",
                        insertion_levels(p, q)
                    );
                    assert!(
                        rounding_index(p, q) >= 8 * chain + 9,
                        "p {p} q {q}: γ index {} below 8 · {chain} + 9",
                        rounding_index(p, q)
                    );
                    // (simple knots: the decomposition alone reaches its count)
                    if mu.iter().all(|&m| m == 1) && mv.iter().all(|&m| m == 1) {
                        assert_eq!(own, p * (p - 1) / 2 + q * (q - 1) / 2, "p {p} q {q}");
                    }
                }
            }
        }
        assert_eq!(worst, 96, "the deepest chain, at (10, 10)");
    }

    /// #25712: a near-semicircular cylinder whose `reparam_mult_knots` placed unequal interior
    /// double knots builds as a drafted cone via `exact_form_converter`, round-trips its label,
    /// and both a turned support frame (#2588) and a Moebius-reparametrised span are still
    /// refused.
    #[test]
    fn drafted_near_semicircle_cone_builds_and_refuses_moebius() {
        use crate::kernel::KernelOptions;
        use crate::nurbs::math::CPoint;
        let k = Kernel::new(&KernelOptions::default());
        let placement = Axis2Placement::IDENTITY;
        let radius = 5.0_f64;
        let height = 8.0_f64;
        let angle_rad = 1.0_f64.to_radians();
        let slope = -det::tan(angle_rad);

        for eps in [2.834e-12_f64, -4.006e-12_f64] {
            let sweep_deg = (PI + eps).to_degrees();
            let mut cyl = Cone::new_cylinder_bounded(
                placement.origin(),
                placement.x_axis(),
                placement.y_axis(),
                radius,
                0.0,
                sweep_deg,
                height,
                false,
                false,
                false,
            );
            cyl.make_nurb(&k).unwrap();
            let leaned = cyl.lean_cylinder(&k, slope, 0.0).unwrap();
            let form = leaned.rev.base().copy();
            let support = AnalyticSupport::Cone {
                placement,
                base_radius: radius,
                semi_angle_deg: -1.0,
            };
            let built = support.build(&k, form.copy()).unwrap();
            assert_eq!(AnalyticSupport::of(&built), Some(support));
            // Check interior evaluation at both spans.
            let dom = form.natural_uv_domain();
            for fu in [0.15, 0.37, 0.63, 0.85] {
                for fv in [0.2, 0.8] {
                    let uv = dom.evaluate(fu, fv);
                    let got = built.evaluate_point(&k, uv).unwrap();
                    let want = form.evaluate_point(uv).unwrap();
                    let off = (got - want).length();
                    assert!(
                        off <= 64.0 * f64::EPSILON * 10.0,
                        "eps={eps:e}: off={off:e}"
                    );
                }
            }
            // Turning the support frame by 1e-6 rad about its axis must still be refused (#2588).
            let (ct, st) = (det::cos(1e-6_f64), det::sin(1e-6_f64));
            let turned_support = AnalyticSupport::Cone {
                placement: Axis2Placement::new(
                    placement.origin(),
                    placement.x_axis() * ct + placement.y_axis() * st,
                    -placement.x_axis() * st + placement.y_axis() * ct,
                ),
                base_radius: radius,
                semi_angle_deg: -1.0,
            };
            assert!(
                turned_support.build(&k, form).is_err(),
                "eps={eps:e}: turned support frame must be refused"
            );
        }

        // A Moebius reparametrisation of the sweep span must still be refused.
        for c in [2.0_f64, 1.0 + 1e-6] {
            let w = core::f64::consts::FRAC_1_SQRT_2 * c;
            let arc = [(2.0, 0.0, 1.0), (2.0, 2.0, w), (0.0, 2.0, c * c)];
            let rows: Vec<Vec<CPoint>> = [0.0, 5.0]
                .iter()
                .map(|&z| {
                    arc.iter()
                        .map(|&(x, y, wt)| CPoint::new(x * wt, y * wt, z * wt, wt))
                        .collect()
                })
                .collect();
            let nurb = crate::nurbs::srf_basic::Surface::new(
                rows,
                1,
                2,
                vec![0.0, 0.0, 1.0, 1.0],
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap();
            let moved = BSplineSurface::from_nurb(nurb, true);
            let support = AnalyticSupport::Cylinder {
                placement,
                radius: 2.0,
            };
            assert!(
                support.build(&k, moved).is_err(),
                "Moebius reparametrisation c={c} must be refused"
            );
        }
    }

    /// SolidCraft #26082: `place_on` must verify `evaluates_as` and fall back to
    /// `Reading::AboutAxis` when a stored cylinder or cone placement's `x_axis` is rotated by a
    /// quarter turn (90°, 180°, 270°) from the form's first meridian, rather than returning a
    /// `Cone` whose STEP points and NURBS `base` normals disagree by that rotation. A non-quarter
    /// rotation must be refused.
    #[test]
    fn place_on_handles_quarter_rotated_placement_and_refuses_turned_frame() {
        use crate::kernel::KernelOptions;
        use crate::nurbs::knots::Side;
        let k = Kernel::new(&KernelOptions::default());
        let origin = Point3::new(18.8, 5.55, 1.75);
        let radius = 0.85_f64;
        let height = 3.0_f64;
        let axis_z = Point3::new(0.0, 1.0, 0.0);
        let x0 = Point3::new(0.0, 0.0, 1.0);
        let y0 = axis_z.cross(x0);

        // Sweep from 90° to 270° in `(x0, y0)`: the form's first meridian lies along `y0`,
        // 90° from `placement.x_axis()` (`x0`), matching the cylinder support in SolidCraft #26082.
        for &(start_deg, end_deg) in &[(90.0_f64, 270.0_f64), (180.0, 360.0), (270.0, 360.0)] {
            let mut cyl = Cone::new_cylinder_bounded(
                origin, x0, y0, radius, start_deg, end_deg, height, false, false, false,
            );
            cyl.make_nurb(&k).unwrap();
            let form = cyl.rev.base().copy();
            let support = AnalyticSupport::Cylinder {
                placement: cyl.rev.position,
                radius,
            };
            let placed = support.place_on(&k, &form).unwrap();
            assert_eq!(AnalyticSupport::of(&placed), Some(support));
            let dom = form.natural_uv_domain();
            for fu in [0.1, 0.5, 0.9] {
                for fv in [0.2, 0.8] {
                    let uv = dom.evaluate(fu, fv);
                    let got_p = placed.evaluate_point(&k, uv).unwrap();
                    let want_p = form.evaluate_point(uv).unwrap();
                    assert!(
                        (got_p - want_p).length() < 1e-11,
                        "sweep ({start_deg}, {end_deg}) point mismatch: {}",
                        (got_p - want_p).length()
                    );
                    let got_n = placed
                        .evaluate_normal(&k, uv, Side::Right, Side::Right)
                        .unwrap();
                    let radial = (got_p - origin) - axis_z * (got_p - origin).dot(axis_z);
                    let want_n = radial / radial.length();
                    assert!(
                        got_n.dot(want_n).abs() > 0.999_999,
                        "sweep ({start_deg}, {end_deg}) normal dot {} (expected ~1)",
                        got_n.dot(want_n)
                    );
                }
            }

            // A non-quarter frame rotation must be refused by `place_on`.
            let (ct, st) = (det::cos(0.1_f64), det::sin(0.1_f64));
            let turned = AnalyticSupport::Cylinder {
                placement: Axis2Placement::new(origin, x0 * ct + y0 * st, -x0 * st + y0 * ct),
                radius,
            };
            assert!(
                turned.place_on(&k, &form).is_err(),
                "sweep ({start_deg}, {end_deg}): turned frame must be refused by place_on"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
