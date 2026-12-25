
    use super::*;

    /// The 15-point Gauss-Kronrod rule integrates `x^n` on `[-1, 1]` exactly up to degree 22
    /// and its embedded 7-point Gauss rule up to degree 13; and the 7-point rule's to 10 and 5.
    #[test]
    fn kronrod_rules_are_exact_to_their_degrees() {
        let rule = |nodes: &[f64], weights: &[f64], n: i32| -> f64 {
            nodes
                .iter()
                .zip(weights)
                .map(|(&x, &w)| {
                    if x == 0.0 {
                        w * if n == 0 { 1.0 } else { 0.0 }
                    } else {
                        w * (det::powi(x, n) + det::powi(-x, n))
                    }
                })
                .sum()
        };
        let exact = |n: i32| {
            if n % 2 == 1 {
                0.0
            } else {
                2.0 / f64::from(n + 1)
            }
        };
        for (nodes, kronrod, gauss, dk, dg) in [
            (
                &KRONROD_NODES[..],
                &KRONROD_WEIGHTS[..],
                &GAUSS_WEIGHTS[..],
                10,
                5,
            ),
            (
                &KRONROD15_NODES[..],
                &KRONROD15_WEIGHTS[..],
                &GAUSS7_WEIGHTS[..],
                22,
                13,
            ),
        ] {
            for n in 0..=dk {
                let got = rule(nodes, kronrod, n);
                assert!((got - exact(n)).abs() <= 1e-15, "Kronrod degree {n}: {got}");
            }
            for n in 0..=dg {
                let got = rule(nodes, gauss, n);
                assert!((got - exact(n)).abs() <= 1e-15, "Gauss degree {n}: {got}");
            }
            // and no further: the Gauss rule misses the next even power
            assert!((rule(nodes, gauss, dg + 1) - exact(dg + 1)).abs() > 1e-15);
        }
    }
    /// `gauss3_integrate`'s single piece integrates `x^n` exactly to degree 5 (to rounding:
    /// three terms summing to at most `(b - a) M^n` in size, `M` the larger end's size,
    /// through fewer than 16 roundings each, as is the closed form) and a constant
    /// exactly, and misses degree 6 by its error term `(b - a)^7 f^(6) / 2016000`
    /// (about 0.22 here): it is kept to integrands shown of degree 5 at most.
    #[test]
    fn the_fixed_gauss_piece_is_exact_to_degree_five() {
        let k = Kernel::default();
        let (a, b) = (-0.5_f64, 2.0_f64);
        for n in 0..=6 {
            let mut y = [0.0];
            gauss3_integrate(&k, (a, b), &mut y, |x, dy| {
                dy[0] = det::powi(x, n);
                Ok(())
            })
            .unwrap();
            let exact = (det::powi(b, n + 1) - det::powi(a, n + 1)) / f64::from(n + 1);
            let err = (y[0] - exact).abs();
            let bound =
                crate::mass::integrator::gamma(32) * (b - a) * det::powi(b.abs().max(a.abs()), n);
            if n <= 5 {
                assert!(err <= bound, "degree {n}: {} vs {exact}", y[0]);
            } else {
                assert!(err > 0.1, "degree {n}: {} vs {exact}", y[0]);
            }
        }
        for c in [1.0, 100.0, 20_000.0, -50.0, 1.0 / 3.0] {
            let mut y = [0.0];
            gauss3_integrate(&k, (a, b), &mut y, |_, dy| {
                dy[0] = c;
                Ok(())
            })
            .unwrap();
            assert_eq!(y[0], (b - a) * c, "{c}");
        }
    }
    /// The closure polygons' volume group against closed forms. A planar polygon at height
    /// `h` (normal +z) has `∫ z n_z dA = h A`, `∫ x z n_z dA = h A x̄` and `∫ x² z n_z dA =
    /// h ∫ x² dA`; the fan of ruled triangles integrates these degree-2 integrands exactly
    /// (3-point Gauss rules, exact to degree 5), so each agrees to rounding: a few dozen
    /// operations of relative error `EPSILON` each. A changed rule weight or node moves them
    /// by its own size.
    #[test]
    fn polygon_closure_meets_the_closed_forms() {
        let tol = 64.0 * f64::EPSILON;
        // (points, area, x̄, ȳ, ∫x² dA, ∫xy dA)
        let square = [
            Vec3::new(0.0, 0.0, 2.0),
            Vec3::new(1.0, 0.0, 2.0),
            Vec3::new(1.0, 1.0, 2.0),
            Vec3::new(0.0, 1.0, 2.0),
        ];
        let triangle = [
            Vec3::new(0.0, 0.0, 2.0),
            Vec3::new(2.0, 0.0, 2.0),
            Vec3::new(0.0, 3.0, 2.0),
        ];
        // the triangle x/2 + y/3 <= 1: ∫x² dA = ∫0..2 3 x² (1 - x/2) dx = 2 and
        // ∫xy dA = ∫0..2 x (9/2) (1 - x/2)² dx = 2² 3² / 24 = 1.5
        for (points, area, cx, cy, xx, xy) in [
            (&square[..], 1.0, 0.5, 0.5, 1.0 / 3.0, 0.25),
            (&triangle[..], 3.0, 2.0 / 3.0, 1.0, 2.0, 1.5),
        ] {
            let mut out = [0.0; 13];
            polygon_closure(points, &mut out);
            let h = 2.0;
            // the closure's orientation is the caller's; read it from the volume term
            let sign = out[0].signum();
            let want = [
                (0, h * area),
                (1, h * area * cx),
                (2, h * area * cy),
                (3, h * h * area / 2.0),
                (4, h * xx),
                (9, h * xy),
            ];
            for (i, w) in want {
                let got = sign * out[i];
                assert!(
                    (got - w).abs() <= tol * w.abs(),
                    "term {i}: {got} against the closed form {w} ({points:?})"
                );
            }
        }
    }

    /// The fixed rule takes only what its degree argument covers
    /// (tangency-labs/solidcore#3325): a plane's trims proved inside its analytic domain
    /// over a base inside it, or any trims with its out-of-bounds evaluation on; not trims
    /// past the domain with it off, a trim with no control points to read, a base below the
    /// domain, a thickness (or a NaN one), or a surface that is no plane. A cylinder cap's circle is no straight trim: its outer
    /// level stays adaptive over the cap's fixed inner one, and its area is still `pi r^2`
    /// to the accuracy asked.
    #[test]
    fn the_fixed_rule_takes_only_planes_it_is_proved_on() {
        use crate::surface::surface::SurfaceKind;
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0)
            .unwrap();
        let f = *faces(&b).unwrap().first().unwrap();
        let surface = crate::topology::face::p2::surface(&b, f).unwrap().unwrap();
        let SurfaceKind::Plane(plane) = surface.kind() else {
            panic!("a box face is a plane");
        };
        let d = plane.step_uv_domain();
        let (u0, u1, v0, v1) = (d.u_min(), d.u_max(), d.v_min(), d.v_max());
        assert!([u0, u1, v0, v1].iter().all(|x| x.is_finite()) && u0 < u1 && v0 < v1);
        // (degree 1 B-splines, whose control points `trims_past` reads; a `Line` with no
        // NURB form is not proved inside, and is taken as leaving)
        let line = |a: (f64, f64), z: (f64, f64)| {
            gap_segment(Point3::new(a.0, a.1, 0.0), Point3::new(z.0, z.1, 0.0)).unwrap()
        };
        // (strictly inside: `trims_past` proves a control point inside by an interval
        // quotient, rounded outward, so one on the domain's edge is not proved)
        let at = |s: f64, t: f64| (u0 + s * (u1 - u0), v0 + t * (v1 - v0));
        let (a, b, c, far) = (at(0.25, 0.25), at(0.75, 0.25), at(0.5, 0.75), at(2.0, 0.25));
        let inside = [line(a, b), line(b, c), line(c, a)];
        let past = [line(a, far), line(far, c), line(c, a)];
        assert!(inside.iter().chain(&past).all(straight));
        let unproved = [crate::curve::line::Line::from_points(
            Point3::new(a.0, a.1, 0.0),
            Point3::new(c.0, c.1, 0.0),
            2,
        )]
        .map(Curve::from);
        let base = a.1;
        assert!(!polynomial_iso_lines(surface, &unproved, base, 0.0));
        assert!(polynomial_iso_lines(surface, &inside, base, 0.0), "{d:?}");
        assert!(!polynomial_iso_lines(surface, &past, base, 0.0));
        assert!(!polynomial_iso_lines(surface, &inside, v0 - (v1 - v0), 0.0));
        for thickness in [0.1, f64::NAN] {
            assert!(!polynomial_iso_lines(surface, &inside, base, thickness));
        }
        let was = plane.is_out_of_bounds_enabled();
        plane.base().set_out_of_bounds_enabled_in_place(true);
        let continued = polynomial_iso_lines(surface, &past, base, 0.0);
        plane.base().set_out_of_bounds_enabled_in_place(was);
        assert!(
            continued,
            "with out-of-bounds evaluation on, a plane is affine everywhere"
        );

        let r = 2.0;
        let mut cylinder =
            crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, r, 3.0)
                .unwrap();
        let mut caps = 0;
        for f in faces(&cylinder).unwrap() {
            let surface = crate::topology::face::p2::surface(&cylinder, f)
                .unwrap()
                .unwrap()
                .clone();
            let trims =
                boundary(&k, &mut QueryTopology::Mutable((&mut cylinder).into()), f).unwrap();
            if !matches!(surface.kind(), SurfaceKind::Plane(_)) {
                assert!(!polynomial_iso_lines(&surface, &trims, 0.0, 0.0));
                continue;
            }
            caps += 1;
            assert!(
                !trims.iter().any(straight),
                "a cap's circle is no straight trim"
            );
            let accuracy = 1e-10;
            let area = face_area(&k, &mut cylinder, f, accuracy).unwrap();
            let exact = PI * r * r;
            assert!(
                (area.abs() - exact).abs() <= accuracy * exact,
                "{area} vs {exact}"
            );
        }
        assert_eq!(caps, 2);
    }
    /// A surface of degree 2 in u and 1 in v over `[0, 1] x [0, 2]` with a v knot at 1, its
    /// rulings twisted; `weights` along u, times `end` on the last v row.
    fn twisted(weights: [f64; 3], end: f64) -> Surface {
        use crate::nurbs::b_spline_curve::p1::KnotType;
        use crate::nurbs::b_spline_surface::{
            BSplineSurface, BSplineSurfaceForm, CanonicalSurfaceData,
        };
        let mut points = Vec::new();
        let mut w = Vec::new();
        for (i, wi) in weights.into_iter().enumerate() {
            let x = i as f64;
            for (j, wj) in [1.0, 1.0, end].into_iter().enumerate() {
                let v = j as f64;
                points.push(Point3::new(
                    x + 0.3 * v,
                    x * x * (1.0 - v),
                    2.0 * v + 0.4 * x * v * v,
                ));
                w.push(wi * wj);
            }
        }
        BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 2,
            v_degree: 1,
            control_points: &points,
            form: BSplineSurfaceForm::default(),
            u_multiplicities: &[3, 3],
            v_multiplicities: &[2, 1, 2],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0, 2.0],
            knot_type: KnotType::default(),
            weights: Some(&w),
            uv_domain: None,
        })
        .unwrap()
        .into()
    }

    /// An iso-u line read off its piece's two ends has the integrand the surface's own
    /// evaluation gives, to rounding, all along the piece and in every component: on a
    /// cylinder, a cone and a ruled surface that twists, up to a v knot from below and on
    /// from it. Lines that are not straight, or run past the domain the evaluation clamps
    /// to, or belong to a thick face, are not read so.
    #[test]
    fn a_straight_iso_line_is_read_off_its_ends() {
        let mut k = Kernel::default();
        let mut surfaces = vec![twisted([1.0, 0.6, 1.7], 1.0)];
        for b in curved_bodies(&mut k) {
            for f in faces(&b).unwrap() {
                surfaces.push(
                    crate::topology::face::p2::surface(&b, f)
                        .unwrap()
                        .unwrap()
                        .clone(),
                );
            }
        }
        let layout = PrecisePropertyLayout::new(PPF_ALL);
        let mut straight_surfaces = 0;
        let mut polynomial_pieces = 0;
        for surface in &surfaces {
            let Some((lo, hi)) = straight_iso_lines(&k, surface, 0.0).unwrap() else {
                continue;
            };
            straight_surfaces += 1;
            assert_eq!(straight_iso_lines(&k, surface, 0.1).unwrap(), None);
            assert_eq!(straight_iso_lines(&k, surface, f64::NAN).unwrap(), None);
            let iso = IsoLine {
                surface,
                origin: Point3::new(0.2, -0.7, 0.4),
                thickness: 0.0,
                layout: &layout,
                accuracy: 1e-10,
                scale: &[],
                polynomial: false,
                straight_v: Some((lo, hi)),
                rough: false,
            };
            let domain = surface.natural_uv_domain_with_nurb(&k).unwrap();
            let mut breaks = vec![lo];
            breaks.extend(surface_knots_inside(&k, surface, SurfParamType::V, lo, hi).unwrap());
            breaks.push(hi);
            for iu in 0..=8 {
                let u = domain.u_min() + (domain.u_max() - domain.u_min()) * f64::from(iu) / 8.0;
                let plain =
                    OdeIsoCurveLength::new(&k, surface, u, iso.origin, iso.thickness, &layout);
                for ends in breaks.windows(2) {
                    let (v0, v1) = (ends[0], ends[1]);
                    let line = iso.piece(&k, u, v0, v1).unwrap();
                    if line.is_polynomial() {
                        polynomial_pieces += 1;
                        // one 3-point Gauss piece of it is the surface's own integral
                        let n = layout.num_components;
                        let mut one = vec![0.0; n];
                        let mut many = vec![0.0; n];
                        let mut row = vec![0.0; n + 1];
                        gauss3_integrate(&k, (v0, v1), &mut one, |v, g| {
                            line.evaluate(v, &mut row)?;
                            g.copy_from_slice(&row[1..]);
                            Ok(())
                        })
                        .unwrap();
                        let scale = vec![1.0; n];
                        kronrod15_integrate(&k, v0, v1, 1e-12, &scale, &mut many, |v, g| {
                            plain.evaluate(v, &mut row)?;
                            g.copy_from_slice(&row[1..]);
                            Ok(())
                        })
                        .unwrap();
                        let size = many.iter().fold(1.0_f64, |m, x| m.max(x.abs()));
                        for (a, b) in one.iter().zip(&many) {
                            assert!((a - b).abs() <= 1e-13 * size, "u {u}: {a} vs {b}");
                        }
                    }
                    for iv in 1..8 {
                        let v = v0 + (v1 - v0) * f64::from(iv) / 8.0;
                        let mut want = vec![0.0; layout.num_components + 1];
                        let mut got = want.clone();
                        plain.evaluate(v, &mut want).unwrap();
                        line.evaluate(v, &mut got).unwrap();
                        let size = want.iter().fold(1.0_f64, |m, x| m.max(x.abs()));
                        for (g, w) in got.iter().zip(&want) {
                            assert!((g - w).abs() <= 1e-13 * size, "u {u} v {v}: {g} vs {w}");
                        }
                    }
                }
            }
            // a piece that leaves the range is evaluated on the surface, clamped
            let past = iso.piece(&k, domain.u_min(), lo, hi + 1.0).unwrap();
            let plain = OdeIsoCurveLength::new(
                &k,
                surface,
                domain.u_min(),
                iso.origin,
                iso.thickness,
                &layout,
            );
            let mut want = vec![0.0; layout.num_components + 1];
            let mut got = want.clone();
            plain.evaluate(hi + 0.5, &mut want).unwrap();
            past.evaluate(hi + 0.5, &mut got).unwrap();
            assert_eq!(got, want);
        }
        // the ruled surface, the cylinder's wall and the cone's
        assert_eq!(straight_surfaces, 3);
        // the last two at each of the nine u, and nowhere on the twisted one
        assert_eq!(polynomial_pieces, 18);
        // weights that change along v bend the parameter along the ruling
        let uneven = twisted([1.0, 0.6, 1.7], 2.0);
        assert_eq!(straight_iso_lines(&k, &uneven, 0.0).unwrap(), None);
    }
    /// A strip's correspondence keeps its ends and the points where it bends: a line keeps
    /// only its ends, one kink only it, a curve every point, and a table of no width in the
    /// trim's parameter every point.
    #[test]
    fn a_correspondence_keeps_only_its_bends() {
        let grid = |f: &dyn Fn(f64) -> f64| -> Vec<(f64, f64)> {
            (0..=64)
                .map(|i| {
                    let tau = 2.0 + 3.0 * f64::from(i) / 64.0;
                    (tau, f(tau))
                })
                .collect()
        };
        let line = grid(&|tau| 7.0 - 4.0 * tau);
        let ends = [line[0], line[64]];
        assert_eq!(correspondence_bends(&line, 12.0), ends);
        // a kink at the grid's 40th point (tau = 3.875)
        let kink = grid(&|tau| if tau <= 3.875 { tau } else { 3.0 * tau - 7.75 });
        assert_eq!(
            correspondence_bends(&kink, 7.0),
            [kink[0], kink[40], kink[64]]
        );
        // the inverse of x(t) = 0.6 t + 0.4 t^2 on the grid of tau in [0, 1]: bent everywhere
        let curve: Vec<(f64, f64)> = (0..=64)
            .map(|i| {
                let x = f64::from(i) / 64.0;
                (x, (-0.6 + (0.36 + 1.6 * x).sqrt()) / 0.8)
            })
            .collect();
        assert_eq!(correspondence_bends(&curve, 1.0), curve);
        // a bend under EFF_ZERO of the span is no bend; one well over it is, and the points
        // either side of it are off their chords through it
        let mut nudged = line.clone();
        nudged[20].1 += 0.5 * EFF_ZERO * 12.0;
        assert_eq!(correspondence_bends(&nudged, 12.0), ends);
        nudged[20].1 += 10.0 * EFF_ZERO * 12.0;
        assert_eq!(
            correspondence_bends(&nudged, 12.0),
            [line[0], line[19], nudged[20], line[21], line[64]]
        );
        let flat = vec![(1.0, 0.0), (1.0, 0.5), (1.0, 1.0)];
        assert_eq!(correspondence_bends(&flat, 1.0), flat);
    }

    use crate::geom::attribute::{Attribute, Behavior};

    #[test]
    fn vector_attribute_subclasses_supply_mass_values() {
        let value = Vec3::new(2.0, 0.3, 0.0);
        for attribute in [
            Attribute::vector3d(ids::MASS_PROPERTIES, value, Behavior::Copy),
            Attribute::color(ids::MASS_PROPERTIES, value, Behavior::Copy),
        ] {
            let mut store = AttributeStore::default();
            let key = ObjectKey(7);
            let handle = store.insert(attribute).unwrap();
            store.add_attribute(key, handle).unwrap();
            let attrs = PropertyAttributes {
                store: &store,
                key_of: &|_| key,
            };
            assert_eq!(
                attrs
                    .mass_vector(EntityRef::Edge(EdgeId::from_index(0)), Vec3::ZERO)
                    .unwrap(),
                value
            );
        }
    }
    /// A tube of triangular section, z from 0 to 1, closed along u (its first and last rows
    /// one) where `closed`, else its last row moved off the first.
    fn triangle_tube(closed: bool) -> Surface {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        let last = if closed { [1.0, 0.0] } else { [1.0, 0.5] };
        let ring = [[1.0, 0.0], [-0.5, 0.8], [-0.5, -0.8], last];
        let pw: Vec<Vec<CPoint>> = ring
            .iter()
            .map(|&[x, y]| vec![CPoint::new(x, y, 0.0, 1.0), CPoint::new(x, y, 1.0, 1.0)])
            .collect();
        let u = [0.0, 0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0, 1.0];
        let v = [0.0, 0.0, 1.0, 1.0];
        Surface::from(BSplineSurface::from_data(3, 1, 1, 1, 5, 3, &pw, &u, &v).unwrap())
    }

    /// The four sides of the uv box `[u0, u1] × [v0, v1]`.
    fn uv_box(u0: f64, u1: f64, v0: f64, v1: f64) -> Vec<Curve> {
        let corners = [(u0, v0), (u1, v0), (u1, v1), (u0, v1), (u0, v0)];
        corners
            .windows(2)
            .map(|w| {
                let (a, b) = (w[0], w[1]);
                Curve::from(
                    crate::nurbs::b_spline_curve::BSplineCurve::create_line_segment(
                        2,
                        Vec3::new(a.0, a.1, 0.0),
                        Vec3::new(b.0, b.1, 0.0),
                    )
                    .unwrap(),
                )
            })
            .collect()
    }

    /// Trims a whole period off a closed spline's knot range are moved back onto it before a
    /// face is integrated (a builder left them there; continued or clamped, the surface is
    /// another there), and only then: on the range, or on a surface that does not close.
    #[test]
    fn trims_a_period_round_a_closed_spline_are_moved_onto_its_range() {
        let k = Kernel::default();
        let tube = triangle_tube(true);
        let mut trims = uv_box(1.1, 1.4, 0.2, 0.8);
        let shift = period_shift(&tube, &trims).unwrap().expect("moved");
        for c in &mut trims {
            shifted(&k, c, &shift).unwrap();
        }
        let start = trims[0]
            .evaluate_point(&k, trims[0].natural_interval().min())
            .unwrap();
        assert!(
            (start.x - 0.1).abs() < 1e-12 && (start.y - 0.2).abs() < 1e-12,
            "{start:?}"
        );
        // A period below the range: moved up.
        let below = uv_box(-0.9, -0.6, 0.2, 0.8);
        assert!(period_shift(&tube, &below).unwrap().is_some());
        // On the range: nothing to move.
        assert!(period_shift(&tube, &uv_box(0.1, 0.4, 0.2, 0.8))
            .unwrap()
            .is_none());
        // A surface that does not close: trims off its range are not a period round.
        assert!(
            period_shift(&triangle_tube(false), &uv_box(1.1, 1.4, 0.2, 0.8))
                .unwrap()
                .is_none()
        );
        // Trims across the seam (no one move puts them all on the range), and trims whose control
        // box starts on the range but reaches past it (a rational trim's control points may lie
        // off the range while the trim does not), are left where they are.
        for (u0, u1) in [(0.9, 1.2), (0.1, 2.1), (1.1, 2.3)] {
            assert!(
                period_shift(&tube, &uv_box(u0, u1, 0.2, 0.8))
                    .unwrap()
                    .is_none(),
                "[{u0}, {u1}]"
            );
        }
    }

    #[test]
    fn face_area_makes_missing_uv_trims_on_the_callers_brep() {
        // Upstream's `SmFace::ComputePreciseProperties` builds its oriented trim boundary on
        // the face itself, so the UV trims it makes stay on the B-rep.
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0)
                .unwrap();
        let uses: Vec<_> = b.edgeuses().ids().collect();
        for u in uses {
            b.edgeuse_mut(u).unwrap().uv_trim_curve = None;
        }
        let f = *faces(&b).unwrap().first().unwrap();
        let area = face_area(&k, &mut b, f, 1e-6).unwrap();
        assert!((area - 1.0).abs() <= 1e-9, "{area}");
        assert!(
            b.edgeuses().iter().any(|(_, u)| u.uv_trim_curve.is_some()),
            "the trims are made on the box itself"
        );
    }
    /// A body whose topology links the caller left out (the B-rep's links are public) is
    /// the caller's: a named invalid-input cause with `SM_ERR_NULL_POINTER`, not a defect.
    #[test]
    fn a_missing_link_of_the_callers_body_is_refused_by_name() {
        let mut k = Kernel::default();
        let boxed = |k: &mut Kernel| {
            crate::primitive::api_primitives::create_box(k, Point3::ZERO, 1.0, 1.0, 1.0).unwrap()
        };
        // a face use without its mate
        let mut b = boxed(&mut k);
        let f = *faces(&b).unwrap().first().unwrap();
        let fu = b.face(f).unwrap().faceuse.unwrap();
        b.faceuse_mut(fu).unwrap().mate = None;
        let err = brep_volume_default(&k, &mut b, 1e-6).unwrap_err();
        assert_eq!(
            err.mass_failure(),
            Some(&MassFailure::FaceuseWithoutMate),
            "{err}"
        );
        assert_eq!(err.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(err.kind(), crate::error::ErrorKind::InvalidInput);
        assert!(!err.is_defect(), "{err}");
        // (`face_area` on a face without its face use, or with an edge use without its
        // edge, is refused earlier as invalid input, by `topology::face::p1` and `p4`)
    }
    /// A trim whose point is not finite is refused as such at once, not bisected to the
    /// depth bound and reported as step control.
    #[test]
    fn a_non_finite_trim_point_is_refused_by_name() {
        let k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(
            &mut Kernel::default(),
            Point3::ZERO,
            1.0,
            1.0,
            1.0,
        )
        .unwrap();
        let f = *faces(&b).unwrap().first().unwrap();
        let surface = crate::topology::face::p2::surface(&b, f).unwrap().unwrap();
        let layout = PrecisePropertyLayout::new(PPF_AREA);
        let scale = vec![1.0; layout.num_components];
        let iso = IsoLine {
            surface,
            origin: Point3::ZERO,
            thickness: 0.0,
            layout: &layout,
            accuracy: 1e-10,
            scale: &scale,
            polynomial: false,
            straight_v: None,
            rough: false,
        };
        let trim = Curve::from(crate::curve::line::Line::from_points(
            Point3::new(0.5, f64::NAN, 0.0),
            Point3::new(0.5, 1.0, 0.0),
            2,
        ));
        let mut scratch = vec![0.0; layout.num_components + 1];
        let mut dy = vec![0.0; layout.num_components];
        let err = trim_integrand(&k, &iso, &trim, 0.0, 0.5, &mut scratch, &mut dy).unwrap_err();
        assert!(err.to_string().contains("not finite"), "{err}");
        assert_eq!(err.mass_failure(), Some(&MassFailure::TrimNotFinite));
        assert_eq!(err.upstream_status(), Some(SM_ERR));
    }
    /// A constant integrand is integrated exactly: the piece's width times it, whatever its
    /// size (summed weight by weight, the rounded Kronrod weights' sum `2 + 2^-54` put
    /// 10^4 over `[0, 100]` 1 ulp over 10^6).
    #[test]
    fn a_constant_is_integrated_exactly() {
        let k = Kernel::default();
        for c in [1.0, 100.0, 10_000.0, 20_000.0, -50.0, 1.0 / 3.0] {
            for (a, b) in [(0.0, 100.0), (-1.0, 1.0), (0.0, 2.0), (-35.0, 65.0)] {
                let mut y = [0.0];
                kronrod_integrate(&k, a, b, 1e-10, &[1.0], &mut y, |_, dy| {
                    dy[0] = c;
                    Ok(())
                })
                .unwrap();
                assert_eq!(y[0], (b - a) * c, "{c} over [{a}, {b}]");
            }
        }
    }
    /// #15021: a 100 x 100 x 2 box away from the origin, about the middle of its box (as the
    /// app measures a body), has volume exactly 20000 and area exactly 20800: every face's
    /// integrand is constant.
    #[test]
    fn a_plate_box_is_measured_exactly() {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(-30.0, -35.0, 10.0),
            100.0,
            100.0,
            2.0,
        )
        .unwrap();
        let bbox = crate::query::api_queries::brep_bounding_box(&k, &b, true).unwrap();
        let store = no_attributes();
        let attrs = PropertyAttributes {
            store: &store,
            key_of: &|_| ObjectKey(0),
        };
        let p = brep_properties_in_box(
            &k,
            &mut b,
            1e-8,
            bbox.mid(),
            MassPropertyBehavior::default(),
            &attrs,
            &bbox,
        )
        .unwrap();
        assert_eq!(p.volume, 20_000.0, "{p:?}");
        assert_eq!(p.area, 20_800.0, "{p:?}");
    }

    /// #33013's turn is only for a body thin along one direction. A box 200 x 400 x 300
    /// shelled to a 0.5 wall is thin in every direction: about the middle of its box its face
    /// summands add up, by magnitude, to about 185 times its volume, as a thin ring's do, but
    /// its area spreads about as far every way. It is measured in one pass, as before the
    /// turn, both square (its least spread is along x, which the turn would take to z) and
    /// turned about x by the 3-4-5 rotation, and its volume is `200 400 300 - 199 399 299`.
    #[test]
    fn a_shelled_box_is_measured_in_one_pass_square_or_turned() {
        let exact = 200.0 * 400.0 * 300.0 - 199.0 * 399.0 * 299.0;
        for turned in [false, true] {
            let mut k = Kernel::default();
            let corner = Point3::new(-30.0, -35.0, 10.0);
            let outer =
                crate::primitive::api_primitives::create_box(&mut k, corner, 200.0, 400.0, 300.0)
                    .unwrap();
            let inner = crate::primitive::api_primitives::create_box(
                &mut k,
                corner + Vec3::new(0.5, 0.5, 0.5),
                199.0,
                399.0,
                299.0,
            )
            .unwrap();
            let mut b = crate::boolean::api_brep::boolean_difference(&mut k, outer, inner).unwrap();
            if turned {
                let about_x = [
                    [1.0, 0.0, 0.0, 0.0],
                    [0.0, 0.6, -0.8, 0.0],
                    [0.0, 0.8, 0.6, 0.0],
                    [0.0, 0.0, 0.0, 1.0],
                ];
                transform_matrix(&mut k, &mut b, &about_x, false).unwrap();
            }
            let bbox = crate::query::api_queries::brep_bounding_box(&k, &b, true).unwrap();
            let store = no_attributes();
            let attrs = PropertyAttributes {
                store: &store,
                key_of: &|_| ObjectKey(0),
            };
            k.work_counters.reset();
            let p = brep_properties_in_box(
                &k,
                &mut b,
                1e-8,
                bbox.mid(),
                MassPropertyBehavior::default(),
                &attrs,
                &bbox,
            )
            .unwrap();
            assert_eq!(k.work_counters.mass_turned_passes(), 0, "turned {turned}");
            assert!(
                (p.volume - exact).abs() <= 1e-6 * exact,
                "turned {turned}: volume {} where it is {exact}",
                p.volume
            );
        }
    }

    /// A tube 2000 across, 10 long and 0.01 thick in its wall, turned about x by the 3-4-5
    /// rotation: its two side faces' summands cancel about 6e4-fold, and its area spreads least
    /// along its axis, so it is measured again turned with its axis along z. A work budget spent
    /// in that second pass stops the measure as out of fuel: only failures other than a stop
    /// keep the first pass's measure.
    #[test]
    fn a_work_budget_spent_in_the_turned_pass_stops_the_measure() {
        let about_x = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.6, -0.8, 0.0],
            [0.0, 0.8, 0.6, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let measure = |cancel: crate::kernel::CancelToken| {
            let mut k = Kernel::default();
            let base = Point3::new(5.0, -3.0, 2.0);
            let outer =
                crate::primitive::api_primitives::create_cylinder(&mut k, base, 1000.0, 10.0)
                    .unwrap();
            let inner = crate::primitive::api_primitives::create_cylinder(
                &mut k,
                base + Vec3::new(0.0, 0.0, -1.0),
                999.99,
                12.0,
            )
            .unwrap();
            let mut b = crate::boolean::api_brep::boolean_difference(&mut k, outer, inner).unwrap();
            transform_matrix(&mut k, &mut b, &about_x, false).unwrap();
            let bbox = crate::query::api_queries::brep_bounding_box(&k, &b, true).unwrap();
            let store = no_attributes();
            let attrs = PropertyAttributes {
                store: &store,
                key_of: &|_| ObjectKey(0),
            };
            k.work_counters.reset();
            k.cancel = Some(cancel.clone());
            let p = brep_properties_in_box(
                &k,
                &mut b,
                1e-8,
                bbox.mid(),
                MassPropertyBehavior::default(),
                &attrs,
                &bbox,
            );
            (
                p,
                k.work_counters.mass_turned_passes(),
                cancel.polls().unwrap(),
            )
        };
        let (whole, turned, polls) = measure(crate::kernel::CancelToken::after_polls(u64::MAX));
        let exact = std::f64::consts::PI * (1000.0 * 1000.0 - 999.99 * 999.99) * 10.0;
        let whole = whole.unwrap();
        assert_eq!(turned, 1);
        assert!(
            (whole.volume - exact).abs() <= 1e-6 * exact,
            "volume {} where it is {exact}",
            whole.volume
        );
        // the last poll is the turned pass's
        let (spent, turned, _) = measure(crate::kernel::CancelToken::with_fuel(polls - 1));
        assert_eq!(turned, 1);
        assert!(
            spent.as_ref().is_err_and(SolidError::is_out_of_fuel),
            "{spent:?}"
        );
    }

    /// #27205: a cylinder of radius 0.0075 and height 0.015 based at (1e5, -2e5, 5e4), 1.5e7
    /// of its sizes from the origin, measures (it failed as not converging: its integrands,
    /// evaluated at world points, are only about 3e-9 exact relative to its size, and step
    /// control could not hold a piece to the 1e-8 asked) around the closed forms: volume
    /// `pi r^2 h`, the centroid half way up the axis, `m (3 r^2 + h^2) / 12` across the axis
    /// and `m r^2 / 2` along it about the centroid; and about its base centre, the same
    /// moments moved by the parallel-axis rule. The bounds: the body was built at world
    /// points, so each of its lengths is off by a few rounding units of 2.3e5 (3e-11 each,
    /// 4e-9 of the radius), at most 2e-8 of a volume and 4e-8 of a second moment, beside
    /// the 1e-8 the integration is asked for: 1e-7 and 1e-6 hold both with room.
    #[test]
    fn a_small_cylinder_far_from_the_origin_is_measured() {
        let (r, h) = (0.0075, 0.015);
        let base = Point3::new(1.0e5, -2.0e5, 5.0e4);
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_cylinder(&mut k, base, r, h).unwrap();
        let store = no_attributes();
        let attrs = PropertyAttributes {
            store: &store,
            key_of: &|_| ObjectKey(0),
        };
        let c = brep_mass_properties_estimated(
            &k,
            &mut b,
            1e-8,
            &MassPropertyRequest::centroidal(),
            &attrs,
        )
        .unwrap();
        let near = |got: f64, want: f64, rel: f64| (got - want).abs() <= rel * want.abs();
        let volume = PI * r * r * h;
        assert!(near(c.volume, volume, 1e-7), "{c:?}");
        let centre = base + Vec3::new(0.0, 0.0, h / 2.0);
        assert!((c.centroid - centre).length() <= 1e-7 * r, "{c:?}");
        let across = volume * (3.0 * r * r + h * h) / 12.0;
        let along = volume * r * r / 2.0;
        assert!(near(c.inertia.x, across, 1e-6), "{c:?}");
        assert!(near(c.inertia.y, across, 1e-6), "{c:?}");
        assert!(near(c.inertia.z, along, 1e-6), "{c:?}");
        // about the base centre: across the axis gains m (h/2)^2, along it nothing
        let p = brep_mass_properties_estimated(
            &k,
            &mut b,
            1e-8,
            &MassPropertyRequest::api(1.0, base),
            &attrs,
        )
        .unwrap();
        let shifted = across + volume * h * h / 4.0;
        assert!(near(p.inertia.x, shifted, 1e-6), "{p:?}");
        assert!(near(p.inertia.y, shifted, 1e-6), "{p:?}");
        assert!(near(p.inertia.z, along, 1e-6), "{p:?}");
    }

    /// #29866: a solid far smaller than a millimetre is measured, not refused as having no
    /// volume: a cylinder of radius 0.000015 and height 0.00002 (the size of the tip a block
    /// leaves of a cone) has volume `pi r^2 h` = 1.4e-14, under the 1e-12 a body of a
    /// millimetre or more must have, at the origin and 0.3 away from it. Its lengths are exact
    /// to a few rounding units of 0.3 (6e-17, 4e-12 of the radius), so 1e-7 of the volume
    /// holds with room beside the 1e-8 asked for.
    #[test]
    fn a_solid_smaller_than_a_micrometre_is_measured() {
        let (r, h) = (0.000_015, 0.000_02);
        for base in [Point3::new(0.0, 0.0, 0.0), Point3::new(0.3, 0.2, 0.19998)] {
            let mut k = Kernel::default();
            let mut b =
                crate::primitive::api_primitives::create_cylinder(&mut k, base, r, h).unwrap();
            let store = no_attributes();
            let attrs = PropertyAttributes {
                store: &store,
                key_of: &|_| ObjectKey(0),
            };
            let c = brep_mass_properties_estimated(
                &k,
                &mut b,
                1e-8,
                &MassPropertyRequest::centroidal(),
                &attrs,
            )
            .unwrap_or_else(|e| panic!("{base:?}: {e}"));
            let volume = PI * r * r * h;
            assert!(
                (c.volume - volume).abs() <= 1e-7 * volume,
                "{base:?}: {c:?}"
            );
            let centre = base + Vec3::new(0.0, 0.0, h / 2.0);
            assert!(
                (c.centroid - centre).length() <= 1e-6 * r,
                "{base:?}: {c:?}"
            );
        }
    }

    /// #38455: a trim that rises off `v = 0` by less than `1 / f64::MAX` makes iso-u pieces so
    /// short that one over their length is not finite: they are measured as any other. A
    /// cylinder of radius 2 and height 3, turned about x by the 3-4-5 rotation so its side has
    /// volume moments, its bottom circle's trim on the side drawn from `v = 0` to `v = rise`:
    /// its volume is still `pi r^2 h` and its area `2 pi r (r + h)`.
    #[test]
    fn a_trim_that_rises_by_next_to_nothing_is_measured() {
        use crate::surface::surface::SurfaceKind;
        let (r, h) = (2.0, 3.0);
        for rise in [f64::from_bits(1), 1e-309, 1e-300, 1e-24] {
            let mut k = Kernel::default();
            let mut b =
                crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, r, h)
                    .unwrap();
            let about_x = [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 0.6, -0.8, 0.0],
                [0.0, 0.8, 0.6, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ];
            transform_matrix(&mut k, &mut b, &about_x, false).unwrap();
            let mut raised = 0;
            for f in faces(&b).unwrap() {
                let surface = crate::topology::face::p2::surface(&b, f).unwrap().unwrap();
                if matches!(surface.kind(), SurfaceKind::Plane(_)) {
                    continue;
                }
                boundary(&k, &mut QueryTopology::Mutable((&mut b).into()), f).unwrap();
            }
            let uses: Vec<_> = b.edgeuses().ids().collect();
            for u in uses {
                let Some(trim) = b.edgeuse(u).unwrap().uv_trim_curve.as_ref() else {
                    continue;
                };
                let ivl = trim.natural_interval();
                let from = trim.evaluate_point(&k, ivl.min()).unwrap();
                let to = trim.evaluate_point(&k, ivl.max()).unwrap();
                let mid = trim
                    .evaluate_point(&k, 0.5 * (ivl.min() + ivl.max()))
                    .unwrap();
                if [from, mid, to].iter().any(|p| p.y != 0.0) {
                    continue;
                }
                let line = crate::nurbs::b_spline_curve::BSplineCurve::create_line_segment(
                    2,
                    Vec3::new(from.x, 0.0, 0.0),
                    Vec3::new(to.x, rise, 0.0),
                )
                .unwrap();
                b.edgeuse_mut(u).unwrap().uv_trim_curve = Some(line.into());
                raised += 1;
            }
            assert!(raised > 0, "a trim along v = 0 on the side");
            let store = no_attributes();
            let attrs = PropertyAttributes {
                store: &store,
                key_of: &|_| ObjectKey(0),
            };
            let c = brep_mass_properties_estimated(
                &k,
                &mut b,
                1e-8,
                &MassPropertyRequest::centroidal(),
                &attrs,
            )
            .unwrap_or_else(|e| panic!("rise {rise:e}: {e}"));
            let volume = PI * r * r * h;
            assert!(
                (c.volume - volume).abs() <= 1e-7 * volume,
                "rise {rise:e}: {c:?}"
            );
            let area = 2.0 * PI * r * (r + h);
            assert!((c.area - area).abs() <= 1e-7 * area, "rise {rise:e}: {c:?}");
        }
    }

    /// #27205: a body far from the origin holding a curve of a kind with no transform is not
    /// moved to be measured: it is measured where it stands, as it was before far bodies were
    /// moved. A 2 mm cube at (1e5, -2e5, 5e4), 1e5 of its sizes out, with one edge's curve
    /// replaced by a Hermite curve along the same segment: a move of it refuses, the body is
    /// told apart before any move is tried ([`moves_by_itself`]), and the cube still has
    /// volume 8 and area 24, exactly, its faces' integrands being constant, as the #15021
    /// plate's. The plain cube beside it is moved.
    #[test]
    fn a_far_body_that_cannot_be_moved_is_measured_where_it_stands() {
        use crate::curve::hermite_curve::HermiteCurve;
        let corner = Point3::new(1.0e5, -2.0e5, 5.0e4);
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, corner, 2.0, 2.0, 2.0).unwrap();
        let plain = b.clone_standing_for_self_keeping_definitions().unwrap();
        let e = edges(&b).unwrap()[0];
        let [v0, v1] = b.edge(e).unwrap().vertices;
        let (p0, p1) = (b.vertex(v0).unwrap().point, b.vertex(v1).unwrap().point);
        let owner = b.edge(e).unwrap().curve.as_ref().unwrap().owner();
        let mut hermite = Curve::from(HermiteCurve::new(p0, p1 - p0, p1, p1 - p0, 3));
        let _ = hermite.set_owner(owner, None);
        b.edge_mut(e).unwrap().curve = Some(hermite);
        assert!(moves_by_itself(&QueryTopology::Prepared(&plain)).unwrap());
        assert!(!moves_by_itself(&QueryTopology::Prepared(&b)).unwrap());
        // a move of this body refuses
        let to_origin = Axis2Placement::new(Point3::ZERO - corner, Vec3::X, Vec3::Y);
        let mut copy = b.clone_standing_for_self_keeping_definitions().unwrap();
        assert!(transform(&mut k, &mut copy, &to_origin, None, false).is_err());
        let store = no_attributes();
        let attrs = PropertyAttributes {
            store: &store,
            key_of: &|_| ObjectKey(0),
        };
        let m = brep_mass_properties_estimated(
            &k,
            &mut b,
            1e-8,
            &MassPropertyRequest::centroidal(),
            &attrs,
        )
        .unwrap();
        assert_eq!(m.volume, 8.0, "{m:?}");
        assert_eq!(m.area, 24.0, "{m:?}");
        assert!(
            (m.centroid - (corner + Vec3::new(1.0, 1.0, 1.0))).length() <= 1e-9,
            "{m:?}"
        );
    }

    /// [`brep_properties_in_box_terms`] returns [`brep_properties_in_box`]'s total bit for
    /// bit with two summands per face use of a box, and refuses a body with a shell vertex,
    /// whose ball it does not record.
    #[test]
    fn properties_terms_match_the_total_and_refuse_a_shell_vertex() {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(-3.0, 5.0, 1.0),
            7.0,
            2.0,
            3.0,
        )
        .unwrap();
        let bbox = crate::query::api_queries::brep_bounding_box(&k, &b, true).unwrap();
        let store = no_attributes();
        let attrs = PropertyAttributes {
            store: &store,
            key_of: &|_| ObjectKey(0),
        };
        let behavior = MassPropertyBehavior::default();
        let p =
            brep_properties_in_box(&k, &mut b, 1e-8, bbox.mid(), behavior, &attrs, &bbox).unwrap();
        let (total, terms) =
            brep_properties_in_box_terms(&k, &mut b, 1e-8, bbox.mid(), behavior, &attrs, &bbox)
                .unwrap();
        assert_eq!(total.volume.to_bits(), p.volume.to_bits());
        assert_eq!(total.area.to_bits(), p.area.to_bits());
        // (each of the 6 face uses, then its closure strips and corners)
        assert_eq!(terms.len(), 12, "{terms:?}");
        let mut sum = PreciseProperties::default();
        for t in &terms {
            add(&mut sum, t, 1.0);
        }
        assert_eq!(sum.volume.to_bits(), p.volume.to_bits());
        assert_eq!(sum.area.to_bits(), p.area.to_bits());

        crate::topology::brep::p2::make_shell_vertex_topology(&mut b, None).unwrap();
        let refused =
            brep_properties_in_box_terms(&k, &mut b, 1e-8, bbox.mid(), behavior, &attrs, &bbox);
        assert!(
            matches!(refused, Err(SolidError::Unsupported { .. })),
            "{refused:?}"
        );
        // (the total alone still measures it)
        brep_properties_in_box(&k, &mut b, 1e-8, bbox.mid(), behavior, &attrs, &bbox).unwrap();
    }
    fn no_attributes() -> AttributeStore {
        AttributeStore::default()
    }

    fn estimated(
        k: &Kernel,
        b: &mut Brep,
        request: &MassPropertyRequest,
    ) -> Result<EstimatedMassProperties> {
        let store = no_attributes();
        let attrs = PropertyAttributes {
            store: &store,
            key_of: &|_| ObjectKey(0),
        };
        brep_mass_properties_estimated(k, b, 1e-8, request, &attrs)
    }

    fn near(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol * b.abs().max(1.0)
    }

    /// A 1 x 2 x 3 box: volume 6, area 22, centroid its middle, centroidal inertia
    /// m (b^2 + c^2) / 12 and its turns, no products.
    #[test]
    fn centroidal_mass_properties_of_a_box() {
        let mut k = Kernel::default();
        let o = Point3::new(10.0, -20.0, 30.0);
        let mut b = crate::primitive::api_primitives::create_box(&mut k, o, 1.0, 2.0, 3.0).unwrap();
        let r = estimated(&k, &mut b, &MassPropertyRequest::centroidal()).unwrap();
        assert_eq!(r.requested_accuracy, 1e-8);
        assert!(
            near(r.volume, 6.0, 1e-9) && near(r.mass, 6.0, 1e-9),
            "{r:?}"
        );
        assert!(near(r.area, 22.0, 1e-9), "{r:?}");
        let c = o + Vec3::new(0.5, 1.0, 1.5);
        assert!((r.centroid - c).length() <= 1e-9, "{r:?}");
        let (ixx, iyy, izz) = (6.0 * 13.0 / 12.0, 6.0 * 10.0 / 12.0, 6.0 * 5.0 / 12.0);
        assert!(near(r.inertia.x, ixx, 1e-8), "{r:?}");
        assert!(near(r.inertia.y, iyy, 1e-8), "{r:?}");
        assert!(near(r.inertia.z, izz, 1e-8), "{r:?}");
        for p in [r.products.x, r.products.y, r.products.z] {
            assert!(p.abs() <= 1e-8, "{r:?}");
        }
        // the API request about the centroid agrees with the centroidal moments
        let api = estimated(&k, &mut b, &MassPropertyRequest::api(1.0, r.centroid)).unwrap();
        assert!((api.inertia - r.inertia).length() <= 1e-8, "{api:?}");
        assert!((api.products - r.products).length() <= 1e-8, "{api:?}");
    }

    /// A sphere of radius 2: volume 4/3 pi r^3, area 4 pi r^2, inertia 2/5 m r^2.
    #[test]
    fn centroidal_mass_properties_of_a_sphere() {
        let mut k = Kernel::default();
        let c = Point3::new(1.0, 2.0, -3.0);
        let mut b = crate::primitive::api_primitives::create_sphere(&mut k, c, 2.0).unwrap();
        let r = estimated(&k, &mut b, &MassPropertyRequest::centroidal()).unwrap();
        let v = 4.0 / 3.0 * PI * 8.0;
        assert!(near(r.volume, v, 1e-6), "{r:?}");
        assert!(near(r.area, 16.0 * PI, 1e-6), "{r:?}");
        assert!((r.centroid - c).length() <= 1e-6, "{r:?}");
        let i = 0.4 * v * 4.0;
        for m in [r.inertia.x, r.inertia.y, r.inertia.z] {
            assert!(near(m, i, 1e-6), "{r:?}");
        }
    }

    /// The estimated entry types each integration failure by its cause, and only step
    /// control as not converging.
    #[test]
    fn integration_failures_are_typed_by_cause() {
        use super::super::{OP_INTEGRAND, OP_STEP_CONTROL};
        const OP_SKIPPED_SPAN: &str = "mass::integrator::properties::skipped_span";
        assert!(matches!(
            typed_failure(SolidError::mass(OP_STEP_CONTROL, MassFailure::StepControl)),
            SolidError::NotConverged { .. }
        ));
        assert!(matches!(
            typed_failure(SolidError::mass(OP_INTEGRAND, MassFailure::Integrand)),
            SolidError::Degenerate { .. }
        ));
        assert!(matches!(
            typed_failure(SolidError::mass(OP_SKIPPED_SPAN, MassFailure::SkippedSpan)),
            SolidError::Unsupported { .. }
        ));
        // any other status stays as it came
        let other = SolidError::sm_err(OP);
        assert_eq!(typed_failure(other.clone()), other);
    }

    /// A box whose region is made void has no material: its area is its faces' (22) and
    /// its centroid the area's (the middle, by symmetry); the API request refuses it.
    #[test]
    fn a_body_with_no_material_measures_its_area_and_its_centroid() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
                .unwrap();
        let regions = crate::topology::brep::p1::regions(&b, None).unwrap();
        for r in regions {
            b.region_mut(r).unwrap().set_is_void(1);
        }
        assert!(!has_material(&b).unwrap());
        let r = estimated(&k, &mut b, &MassPropertyRequest::centroidal()).unwrap();
        assert!(near(r.area, 22.0, 1e-9), "{r:?}");
        assert_eq!((r.volume, r.mass), (0.0, 0.0));
        assert!(
            (r.centroid - Point3::new(0.5, 1.0, 1.5)).length() <= 1e-9,
            "{r:?}"
        );
        assert_eq!((r.inertia, r.products), (Vec3::ZERO, Vec3::ZERO));
        // every face is a sheet face now
        for f in faces(&b).unwrap() {
            assert!(sheet_face(&b, f).unwrap());
        }
        let refuse = MassPropertyRequest {
            area_centroid_without_material: false,
            ..MassPropertyRequest::centroidal()
        };
        assert!(estimated(&k, &mut b, &refuse).is_err());
        assert!(estimated(&k, &mut b, &MassPropertyRequest::api(1.0, Point3::ZERO)).is_err());
    }

    /// A torus's area 4 pi^2 R r about each face's middle (the API's) and about one point:
    /// the same area to the estimate's rounding, the API's bit for bit.
    #[test]
    fn brep_area_about_a_point_or_each_face() {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_torus(
            &mut k,
            Point3::new(3.0, 0.0, -1.0),
            4.0,
            1.0,
        )
        .unwrap();
        let exact = 4.0 * PI * PI * 4.0;
        let api = brep_area(&k, &mut b, 1e-8).unwrap();
        let mid = brep_area_about(&k, &mut b, 1e-8, AreaAbout::FaceMiddle).unwrap();
        assert_eq!(api.to_bits(), mid.to_bits());
        // `SmApiBrepComputeArea` as upstream sums it, `SmApiFaceComputeArea` face by face:
        // the one implementation gives its numbers bit for bit
        let mut upstream = 0.0;
        for f in faces(&b).unwrap() {
            upstream += face_area(&k, &mut b, f, 1e-8).unwrap();
        }
        assert_eq!(api.to_bits(), upstream.to_bits());
        let at = brep_area_about(&k, &mut b, 1e-8, AreaAbout::Point(Point3::ZERO)).unwrap();
        assert!(
            near(api, exact, 1e-7) && near(at, exact, 1e-7),
            "{api} {at} {exact}"
        );
        let bad = AreaAbout::Point(Point3::new(f64::NAN, 0.0, 0.0));
        assert!(brep_area_about(&k, &mut b, 1e-8, bad).is_err());
    }

    /// The estimated entries own their accuracy: not finite or not positive refused, the rest
    /// clamped to [1e-8, 1e-1] and reported as clamped.
    #[test]
    fn an_estimate_refuses_or_clamps_its_accuracy() {
        for bad in [0.0, -1e-6, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(estimate_accuracy(bad).is_err(), "{bad}");
        }
        assert_eq!(estimate_accuracy(1e-15).unwrap(), 1e-8);
        assert_eq!(estimate_accuracy(0.5).unwrap(), 1e-1);
        assert_eq!(estimate_accuracy(1e-5).unwrap(), 1e-5);
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
                .unwrap();
        let store = no_attributes();
        let attrs = PropertyAttributes {
            store: &store,
            key_of: &|_| ObjectKey(0),
        };
        let request = MassPropertyRequest::centroidal();
        for bad in [0.0, -1.0, f64::NAN] {
            assert!(brep_mass_properties_estimated(&k, &mut b, bad, &request, &attrs).is_err());
            assert!(brep_area_about(&k, &mut b, bad, AreaAbout::FaceMiddle).is_err());
        }
        let r = brep_mass_properties_estimated(&k, &mut b, 1e-12, &request, &attrs).unwrap();
        assert_eq!(r.requested_accuracy, 1e-8);
        let r = brep_mass_properties_estimated(&k, &mut b, 2.0, &request, &attrs).unwrap();
        assert_eq!(r.requested_accuracy, 1e-1);
    }

    /// A solid's faces are not sheet faces, so asking for the sheets' area adds none.
    #[test]
    fn a_solid_has_no_sheet_faces() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
                .unwrap();
        for f in faces(&b).unwrap() {
            assert!(!sheet_face(&b, f).unwrap());
        }
        let with = estimated(&k, &mut b, &MassPropertyRequest::centroidal()).unwrap();
        let without = MassPropertyRequest {
            sheet_faces_area: false,
            ..MassPropertyRequest::centroidal()
        };
        let without = estimated(&k, &mut b, &without).unwrap();
        assert_eq!(with, without);
    }

    /// A sheet inside a box, merged into it, lies in the box's material region on both
    /// sides (a fin): it is neither a boundary face nor void on both sides, and the area
    /// that counts every face once counts it (6 x 1 x 2 + 2 x 1 x 3 + 2 x 2 x 3 = 22, and
    /// the fin's 0.5 x 0.5).
    #[test]
    fn a_fin_inside_the_material_is_counted_once() {
        use crate::primitive::api_primitives::{create_box, create_plane};
        let mut k = Kernel::default();
        let a = create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0).unwrap();
        let fin = create_plane(&mut k, Point3::new(0.25, 0.5, 1.5), 0.5, 0.5).unwrap();
        let mut b = crate::boolean::api_brep::boolean_merge(&mut k, a, fin).unwrap();
        let fins: Vec<FaceId> = faces(&b)
            .unwrap()
            .into_iter()
            .filter(|&f| {
                let (x, y) = crate::topology::face::p2::faceuses(&b, f).unwrap();
                let region = |u: Option<FaceuseId>| {
                    let sh = b.faceuse(u.unwrap()).unwrap().shell.unwrap();
                    b.shell(sh).unwrap().region.unwrap()
                };
                region(x) == region(y)
            })
            .collect();
        assert_eq!(fins.len(), 1, "one face with one region on both sides");
        assert!(sheet_face(&b, fins[0]).unwrap());
        let r = estimated(&k, &mut b, &MassPropertyRequest::centroidal()).unwrap();
        assert!(near(r.area, 22.25, 1e-9), "{r:?}");
        assert!(near(r.volume, 6.0, 1e-9), "{r:?}");
    }

    /// WR-535 (the fork's tangency-labs/smlib@d2d9586): the merge of two overlapping 10
    /// mm cubes has three solid regions; its area counts only the faces between solid
    /// and void (800, not 1200 with the two inner faces counted from both sides), and
    /// its volume is the union's.
    #[test]
    fn merged_cubes_area_counts_solid_void_faces_only() {
        use crate::primitive::api_primitives::create_box;
        let mut k = Kernel::default();
        let a = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let b = create_box(&mut k, Point3::new(5.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let mut merged = crate::boolean::api_brep::boolean_merge(&mut k, a, b).unwrap();
        let store = AttributeStore::default();
        let attrs = PropertyAttributes {
            store: &store,
            key_of: &|_| ObjectKey(0),
        };
        let p = brep_properties(
            &k,
            &mut merged,
            1e-6,
            Point3::ZERO,
            MassPropertyBehavior::default(),
            &attrs,
        )
        .unwrap();
        assert!((p.area - 800.0).abs() <= 1e-6, "area {}", p.area);
        assert!((p.volume - 1500.0).abs() <= 1e-6, "volume {}", p.volume);
    }

    /// A region the kernel is unsure of is refused by name, never read as void (which
    /// would give a box volume 0) or as material.
    #[test]
    fn an_unsure_region_is_refused_by_name() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
                .unwrap();
        let infinite = b.infinite_region();
        let inner: Vec<RegionId> = crate::topology::brep::p1::regions(&b, None)
            .unwrap()
            .into_iter()
            .filter(|&r| Some(r) != infinite)
            .collect();
        assert_eq!(inner.len(), 1);
        b.region_mut(inner[0]).unwrap().set_is_void(2);
        assert_eq!(
            estimated(&k, &mut b, &MassPropertyRequest::centroidal()),
            Err(SolidError::UnsureRegion {
                operation: OP_REGION,
                region: inner[0],
            })
        );
        assert!(region_material(&b, inner[0]).is_err());
        // upstream's reading, kept for the API's request: UNSURE is void
        assert!(!upstream_region_is_material(&b, inner[0]).unwrap());
    }

    /// Upstream's boundary adds a partition's area from each side, so an area counting every
    /// face once would count it twice; with WR-535 the partitions are no part of the area (800).
    #[test]
    fn a_partition_is_no_part_of_the_area() {
        use crate::primitive::api_primitives::create_box;
        let mut k = Kernel::default();
        let a = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let b = create_box(&mut k, Point3::new(5.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let mut merged = crate::boolean::api_brep::boolean_merge(&mut k, a, b).unwrap();
        let partitions = faces(&merged)
            .unwrap()
            .into_iter()
            .filter(|&f| partition_face(&merged, f).unwrap())
            .count();
        assert_eq!(partitions, 2);
        let r = estimated(&k, &mut merged, &MassPropertyRequest::centroidal()).unwrap();
        assert!(near(r.area, 800.0, 1e-9), "{r:?}");
        assert!(near(r.volume, 1500.0, 1e-9), "{r:?}");
    }

    /// What a measure could change on a B-rep through a shared reference or by making a
    /// trim: each edge use's UV trim and gap cache, each edge's and face's tolerance, each
    /// face surface's trim cache slot.
    fn trims_and_caches(b: &Brep) -> String {
        use crate::topology::edgeuse::p1 as eu1;
        let mut out = Vec::new();
        for (u, r) in b.edgeuses().iter() {
            let gap = eu1::is_max_edge_face_gap_init(b, u).unwrap();
            out.push(format!("{u:?} {} {gap}", r.uv_trim_curve.is_some()));
        }
        for e in edges(b).unwrap() {
            out.push(format!("{e:?} {:?}", edge::tolerance(b, e).unwrap()));
        }
        for f in faces(b).unwrap() {
            let s = crate::topology::face::p2::surface(b, f).unwrap().unwrap();
            let face = b.face(f).unwrap();
            out.push(format!(
                "{f:?} {:?} {} {}",
                face.tolerance,
                s.has_trim_cache(),
                s.trim_cache_in_use()
            ));
        }
        out.join("\n")
    }

    /// Primitives with plane, cylinder, cone, sphere and torus faces.
    fn curved_bodies(k: &mut Kernel) -> Vec<Brep> {
        use crate::primitive::api_primitives as p;
        vec![
            p::create_box(k, Point3::new(1.0, -2.0, 3.0), 1.0, 2.0, 3.0).unwrap(),
            p::create_cylinder(k, Point3::new(0.5, 0.0, -1.0), 2.0, 3.0).unwrap(),
            p::create_cone(k, Point3::ZERO, 2.0, 1.0, 3.0).unwrap(),
            p::create_sphere(k, Point3::new(1.0, 2.0, -3.0), 2.0).unwrap(),
            p::create_torus(k, Point3::new(3.0, 0.0, -1.0), 4.0, 1.0).unwrap(),
        ]
    }

    /// The 5-point rule's one piece is exact to degree 7, and its 2-point rule to degree 3: on
    /// `x^3` over `[0, 2]` it takes one piece at any accuracy, on `x^7` one at a loose one, and
    /// it halves where the 2-point rule is off by more than the accuracy.
    #[test]
    fn the_five_point_rule_is_exact_to_degree_seven() {
        let k = Kernel::default();
        let take = |power: i32, accuracy: f64| {
            let (mut y, mut reads) = ([0.0], 0);
            let f = |x: f64, d: &mut [f64]| {
                reads += 1;
                d[0] = det::powf(x, f64::from(power));
                Ok(())
            };
            kronrod_integrate_with(KRONROD5, &k, (0.0, 2.0), accuracy, &[1.0], &mut y, f).unwrap();
            (y[0], reads)
        };
        for (power, accuracy) in [(0, 1e-12), (3, 1e-12), (7, 1.0)] {
            let (value, reads) = take(power, accuracy);
            let want = f64::from(2 << power) / f64::from(power + 1);
            assert!((value - want).abs() <= 1e-13 * want, "{power}: {value}");
            assert_eq!(reads, 5, "{power}");
        }
        assert!(take(7, 1e-6).1 > 5);
        // half a period of the cosine, as over a quarter turn of a round
        let (mut y, mut reads) = ([0.0], 0);
        let f = |x: f64, d: &mut [f64]| {
            reads += 1;
            d[0] = det::cos(x);
            Ok(())
        };
        let turn = (-0.5 * PI, 0.5 * PI);
        kronrod_integrate_with(KRONROD5, &k, turn, ROUGH_ESTIMATE, &[0.0], &mut y, f).unwrap();
        assert_eq!(reads, 5);
        assert!((y[0] - 2.0).abs() < 2e-4, "{}", y[0]);
    }

    /// At most four pieces, ends kept, and no break moved or made.
    #[test]
    fn a_rough_volume_starts_a_trim_with_few_pieces() {
        for n in 0..60_usize {
            let breaks: Vec<f64> = (0..n).map(|i| (i * i) as f64).collect();
            let few = fewer_breaks(&breaks);
            assert_eq!((few.first(), few.last()), (breaks.first(), breaks.last()));
            assert!(few.windows(2).all(|p| p[0] < p[1]) && few.iter().all(|t| breaks.contains(t)));
            assert!(few.len() <= ROUGH_PIECES + 1, "{n} breaks: {few:?}");
            if n <= ROUGH_PIECES + 1 {
                assert_eq!(few, breaks);
            }
        }
    }

    /// A flat face whose one trim, of degree 1, goes round the whole outline: an L of six corners
    /// and a comb of twenty. By [`rough_volume`]'s rule too, the area is the outline's (the
    /// shoelace formula's), and so is the volume below the plane `z = 1`: a piece across a
    /// corner would be read by a rule exact only between two knots (28 for the L's 51).
    #[test]
    fn a_rough_volume_keeps_every_corner_of_a_flat_faces_trim() {
        use crate::nurbs::b_spline_curve::p1::{
            BSplineCurve, BSplineCurveForm, CanonicalData, KnotType,
        };
        use crate::surface::plane::p1::Plane;
        let k = Kernel::default();
        let mut plane = Plane::from_normal(Point3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 1.0));
        plane.set_out_of_bounds_enabled(true);
        let surface = Surface::from(plane);
        let l = [
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 3.0),
            (3.0, 3.0),
            (3.0, 10.0),
            (0.0, 10.0),
        ];
        let mut comb = vec![(0.0, 0.0), (9.0, 0.0)];
        for tooth in (0..5).rev() {
            let x = 2.0 * f64::from(tooth);
            comb.extend([(x + 1.0, 8.0), (x, 8.0)]);
            if tooth > 0 {
                comb.extend([(x, 1.0), (x - 1.0, 1.0)]);
            }
        }
        for (outline, area) in [(l.to_vec(), 51.0), (comb, 44.0)] {
            let mut points: Vec<Point3> = outline
                .iter()
                .map(|&(x, y)| Point3::new(x, y, 0.0))
                .collect();
            points.push(points[0]);
            let shoelace: f64 = points
                .windows(2)
                .map(|p| 0.5 * (p[0].x * p[1].y - p[1].x * p[0].y))
                .sum();
            assert!((shoelace - area).abs() < 1e-12, "{shoelace}");
            let knots: Vec<f64> = (0..points.len()).map(|i| i as f64).collect();
            let mut multiplicities = vec![1; points.len()];
            multiplicities[0] = 2;
            multiplicities[points.len() - 1] = 2;
            let trim = Curve::from(
                BSplineCurve::create_canonical(&CanonicalData {
                    dim: 2,
                    degree: 1,
                    control_points: &points,
                    form: BSplineCurveForm::default(),
                    knot_multiplicities: &multiplicities,
                    knots: &knots,
                    knot_type: KnotType::default(),
                    weights: None,
                    trim: None,
                })
                .unwrap(),
            );
            for rough in [false, true] {
                let m = boundary_properties_by(
                    &k,
                    &surface,
                    std::slice::from_ref(&trim),
                    &Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0),
                    &Extent3d::from_points(
                        Point3::new(0.0, 0.0, 1.0),
                        Point3::new(10.0, 10.0, 1.0),
                    ),
                    OrientType::Same,
                    ROUGH_ACCURACY,
                    Point3::ZERO,
                    100.0,
                    0.0,
                    PPF_AREA | crate::topology::face::p2::PPF_VOLUME,
                    rough,
                )
                .unwrap();
                assert!((m.area.abs() - area).abs() < 1e-9, "{rough}: {}", m.area);
                assert!(
                    (m.volume.abs() - area).abs() < 1e-9,
                    "{rough}: {}",
                    m.volume
                );
            }
        }
    }

    /// [`rough_volume`] of the primitives, whose faces meet their edges exactly, is their volume
    /// (box 6, cylinder 12π, cone 7π, ball 32π/3, torus 8π²), more than a hundredth of their box;
    /// every other measure still closes the faces ([`MassPropertyBehavior`]). On a body without
    /// UV trims the test makes the trims a measure makes, and then answers the same read only.
    #[test]
    fn a_rough_volume_is_near_the_volume_and_makes_a_measures_trims() {
        use std::f64::consts::PI;
        assert!(MassPropertyBehavior::default().close_gaps);
        let mut k = Kernel::default();
        let volumes = [6.0, 12.0 * PI, 7.0 * PI, 32.0 * PI / 3.0, 8.0 * PI * PI];
        let bodies = curved_bodies(&mut k);
        assert_eq!(bodies.len(), volumes.len());
        let twins = curved_bodies(&mut k);
        for ((mut b, mut measured), want) in bodies.into_iter().zip(twins).zip(volumes) {
            brep_mass_properties_estimated(
                &k,
                &mut measured,
                1e-8,
                &MassPropertyRequest::centroidal(),
                &PropertyAttributes {
                    store: &no_attributes(),
                    key_of: &|_| ObjectKey(0),
                },
            )
            .unwrap();
            assert!(brep_clearly_encloses_volume(&k, &mut b).unwrap());
            assert_eq!(trims_and_caches(&b), trims_and_caches(&measured));
            assert!(brep_clearly_encloses_volume_prepared(&k, &b).unwrap());
            let bbox =
                qbrep::calculate_bounding_box(&k, &mut b, BoundingBoxOptions::default()).unwrap();
            let rough =
                rough_volume(&k, &mut QueryTopology::Mutable((&mut b).into()), &bbox).unwrap();
            assert!((rough - want).abs() < 1e-3 * want, "{rough} for {want}");
        }
    }

    /// A plate with four holes, all of it turned to splines (ten curved faces, curved edges),
    /// a sphere and a torus: what a measure works out beside each other (the box's edges and
    /// faces, a body's faces, a face's pieces within its body's faces or alone:
    /// `crate::beside`) is what it works out one
    /// after another with a cancel token that counts its polls, which works nothing out
    /// beside each other. The box and every mass property are the same bit for bit, and so is
    /// every work count.
    #[test]
    fn measures_worked_out_side_by_side_are_the_serial_ones_bit_for_bit() {
        use crate::primitive::api_primitives as p;
        let bodies = |k: &mut Kernel| {
            let mut plate = p::create_box(k, Point3::new(-1.0, 2.0, 0.5), 60.0, 40.0, 8.0).unwrap();
            for (i, x) in [10.0, 22.0, 34.0, 46.0].into_iter().enumerate() {
                let r = 2.0 + 0.5 * i as f64;
                let hole = p::create_cylinder(k, Point3::new(x, 20.0, -1.0), r, 12.0).unwrap();
                plate = crate::boolean::api_brep::boolean_difference(k, plate, hole).unwrap();
            }
            crate::topology::brep::p5::turn_to_nurbs_plain(k, &mut plate).unwrap();
            vec![
                plate,
                p::create_sphere(k, Point3::new(1.0, 2.0, -3.0), 2.0).unwrap(),
                p::create_torus(k, Point3::new(3.0, 0.0, -1.0), 4.0, 1.0).unwrap(),
            ]
        };
        let measure = |serial: bool| {
            let mut k = Kernel::default();
            let made = bodies(&mut k);
            k.work_counters.reset();
            if serial {
                k.cancel = Some(crate::kernel::CancelToken::after_polls(u64::MAX));
            }
            let mut out = Vec::new();
            for mut b in made {
                let bbox = crate::query::brep::calculate_tight_bounding_box(&k, &mut b).unwrap();
                let corners = [bbox.min(), bbox.max()].map(|c| [c.x, c.y, c.z].map(f64::to_bits));
                let m = estimated(&k, &mut b, &MassPropertyRequest::centroidal()).unwrap();
                out.push(format!("{corners:?} {m:?}"));
            }
            (out, format!("{:?}", k.work_counters))
        };
        let plate_faces = {
            let mut k = Kernel::default();
            faces(&bodies(&mut k)[0]).unwrap().len()
        };
        assert!(plate_faces >= 8, "{plate_faces} faces");
        assert_eq!(measure(false), measure(true));
    }

    /// A cube whose top front edge is moved off its faces' trims (#16735): a quadratic
    /// bowed 1e-5 out at its middle control point, run along the trims at a changing rate,
    /// so both of its uses' strips keep their grid's 64 pieces and have width all along.
    /// Measured with the pool (the faces beside each other, each strip's pieces beside each
    /// other within its face) and with a cancel token that counts its polls (which declines
    /// all sharing), the mass properties and every work count are equal bit for bit.
    #[test]
    fn strips_worked_out_side_by_side_are_the_serial_ones_bit_for_bit() {
        use crate::nurbs::b_spline_curve::p1::{
            BSplineCurve, BSplineCurveForm, CanonicalData, KnotType,
        };
        let measure = |serial: bool| {
            let mut k = Kernel::default();
            let mut b = crate::primitive::api_primitives::create_box(
                &mut k,
                Point3::ZERO,
                20.0,
                20.0,
                20.0,
            )
            .unwrap();
            // measured once first, which makes the edge uses' trims on the straight edges
            estimated(&k, &mut b, &MassPropertyRequest::centroidal()).unwrap();
            let e = edges(&b)
                .unwrap()
                .into_iter()
                .find(|&e| {
                    crate::query::api_queries::edge_closest_point(
                        &k,
                        &b,
                        e,
                        Point3::new(10.0, 0.0, 20.0),
                    )
                    .unwrap()
                    .closest
                    .distance
                        < 1e-9
                })
                .unwrap();
            let interval = b.edge(e).unwrap().interval;
            let line = b.edge(e).unwrap().curve.clone().unwrap();
            let a0 = line.evaluate_point(&k, interval.min()).unwrap();
            let a1 = line.evaluate_point(&k, interval.max()).unwrap();
            let out = Vec3::new(0.0, -1.0, 1.0) * (2e-5 / 2f64.sqrt());
            let curve = BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 2,
                control_points: &[a0, a0 + (a1 - a0) * 0.3 + out, a1],
                form: BSplineCurveForm::default(),
                knot_multiplicities: &[3, 3],
                knots: &[0.0, 1.0],
                knot_type: KnotType::default(),
                weights: None,
                trim: None,
            })
            .unwrap();
            let edge = b.edge_mut(e).unwrap();
            edge.curve = Some(curve.into());
            edge.interval = Extent1d::from_min_max(0.0, 1.0);
            edge.tolerance = 2e-5;
            k.work_counters.reset();
            if serial {
                k.cancel = Some(crate::kernel::CancelToken::after_polls(u64::MAX));
            }
            let m = estimated(&k, &mut b, &MassPropertyRequest::centroidal()).unwrap();
            // and each face's closure on its own, whose low bits the whole's sums would hide
            let closures: Vec<String> = faces(&b)
                .unwrap()
                .into_iter()
                .map(|f| {
                    let mut q = QueryTopology::Prepared(&b);
                    let c = gap_closure(&k, &mut q, f, Point3::new(1.0, 2.0, 3.0), 1e-9, 400.0)
                        .unwrap();
                    format!("{:?} {:?}", c.volume.to_bits(), c.moments)
                })
                .collect();
            (
                format!("{m:?}"),
                closures,
                k.work_counters.mass_closure_evaluations(),
                format!("{:?}", k.work_counters),
            )
        };
        let (pooled, serial) = (measure(false), measure(true));
        // (both of the bowed edge's uses keep their 64 pieces, so at least 4 x 64 x 7 with
        // the closures measured again face by face)
        assert!(pooled.2 >= 4 * 64 * 7, "{} closure evaluations", pooled.2);
        assert_eq!(pooled, serial);
    }

    /// On a body whose UV trims exist, each `_prepared` form gives the `&mut` form's
    /// answer bit for bit (one implementation) and changes nothing on the body.
    #[test]
    fn prepared_measures_match_the_mutable_ones_bit_for_bit() {
        let mut k = Kernel::default();
        let store = no_attributes();
        let attrs = PropertyAttributes {
            store: &store,
            key_of: &|_| ObjectKey(0),
        };
        let requests = [
            MassPropertyRequest::centroidal(),
            MassPropertyRequest::api(2.0, Point3::new(0.5, -1.0, 2.0)),
        ];
        let abouts = [AreaAbout::FaceMiddle, AreaAbout::Point(Point3::ZERO)];
        for mut b in curved_bodies(&mut k) {
            // the trims (and what else a measure makes) made once, as on any measured body
            estimated(&k, &mut b, &requests[0]).unwrap();
            crate::topology::brep::p2::create_missing_uv_trim_curves(&k, &mut b).unwrap();
            assert_eq!(missing_uv_trim(&b, None).unwrap(), None);
            let before = trims_and_caches(&b);
            for request in &requests {
                let read =
                    brep_mass_properties_estimated_prepared(&k, &b, 1e-8, request, &attrs).unwrap();
                let mut copy = b.clone_standing_for_self().unwrap();
                let made =
                    brep_mass_properties_estimated(&k, &mut copy, 1e-8, request, &attrs).unwrap();
                assert_eq!(format!("{read:?}"), format!("{made:?}"));
            }
            for about in abouts {
                let read = brep_area_about_prepared(&k, &b, 1e-8, about).unwrap();
                let mut copy = b.clone_standing_for_self().unwrap();
                let made = brep_area_about(&k, &mut copy, 1e-8, about).unwrap();
                assert_eq!(read.to_bits(), made.to_bits());
            }
            for f in faces(&b).unwrap() {
                let mut copy = b.clone_standing_for_self().unwrap();
                let read = face_area_prepared(&k, &b, f, 1e-8).unwrap();
                let made = face_area(&k, &mut copy, f, 1e-8).unwrap();
                assert_eq!(read.to_bits(), made.to_bits());
                let read = face_centroid_prepared(&k, &b, f, 1e-8).unwrap();
                let made = face_centroid(&k, &mut copy, f, 1e-8).unwrap();
                assert_eq!(format!("{read:?}"), format!("{made:?}"));
            }
            let all = faces(&b).unwrap();
            let one_by_one: Vec<_> = all
                .iter()
                .map(|&f| face_centroid_prepared(&k, &b, f, 1e-8).unwrap())
                .collect();
            let together: Vec<_> = face_centroids_prepared(&k, &b, &all, 1e-8)
                .into_iter()
                .map(|r| r.unwrap())
                .collect();
            assert_eq!(format!("{together:?}"), format!("{one_by_one:?}"));
            assert_eq!(trims_and_caches(&b), before, "the body is unchanged");
        }
    }

    /// On a body with an edge whose uses have no UV trim, each `_prepared` form makes
    /// nothing and asks for preparation; [`missing_uv_trim`] names a use of that edge.
    #[test]
    fn prepared_measures_ask_for_a_missing_trim() {
        let mut k = Kernel::default();
        let store = no_attributes();
        let attrs = PropertyAttributes {
            store: &store,
            key_of: &|_| ObjectKey(0),
        };
        for mut b in curved_bodies(&mut k) {
            crate::topology::brep::p2::create_missing_uv_trim_curves(&k, &mut b).unwrap();
            let e = *edges(&b).unwrap().first().unwrap();
            let uses = edge::edgeuses(&b, e, None, None).unwrap();
            for &u in &uses {
                b.edgeuse_mut(u).unwrap().uv_trim_curve = None;
            }
            let missing = missing_uv_trim(&b, None).unwrap();
            assert!(missing.is_some_and(|u| uses.contains(&u)), "{missing:?}");
            let before = trims_and_caches(&b);
            let request = MassPropertyRequest::centroidal();
            let asks = |r: Result<()>| matches!(r, Err(SolidError::PreparationRequired { .. }));
            assert!(asks(
                brep_mass_properties_estimated_prepared(&k, &b, 1e-8, &request, &attrs).map(|_| ())
            ));
            assert!(asks(
                brep_area_about_prepared(&k, &b, 1e-8, AreaAbout::FaceMiddle).map(|_| ())
            ));
            for f in faces(&b).unwrap() {
                if missing_uv_trim(&b, Some(f)).unwrap().is_none() {
                    continue;
                }
                assert!(asks(face_area_prepared(&k, &b, f, 1e-8).map(|_| ())));
                assert!(asks(face_centroid_prepared(&k, &b, f, 1e-8).map(|_| ())));
            }
            // asked together, exactly the faces that miss a trim ask for it
            let all = faces(&b).unwrap();
            let together = face_centroids_prepared(&k, &b, &all, 1e-8);
            assert_eq!(together.len(), all.len());
            for (&f, found) in all.iter().zip(together) {
                let misses = missing_uv_trim(&b, Some(f)).unwrap().is_some();
                assert_eq!(asks(found.map(|_| ())), misses);
            }
            assert_eq!(trims_and_caches(&b), before, "nothing is made");
            // the `&mut` form still makes the trim and measures
            estimated(&k, &mut b, &request).unwrap();
            assert_eq!(missing_uv_trim(&b, None).unwrap(), None);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
