
    use super::*;
    use crate::geom::vector2d::{Point2, Vec2};
    use crate::math::det;
    use crate::math::Vec3;
    use crate::primitive::api_primitives::{create_box, create_cylinder, create_sphere};
    use crate::query::api_queries::face_bounding_box;
    use crate::query::distance_bound::face_distance_lower_bound;
    use crate::query::exact::{distance2, le, Exact, Samples};
    use crate::surface::plane::Plane;
    use crate::topology::brep::p1 as brep_p1;
    use crate::topology::{Brep, FaceId};

    /// Point-to-rectangle distance with exact clamped differences, including corners.
    fn rectangle_distance2(p: Point3, lo: Point3, hi: Point3) -> Exact {
        let nearest = Point3::new(
            p.x.clamp(lo.x, hi.x),
            p.y.clamp(lo.y, hi.y),
            p.z.clamp(lo.z, hi.z),
        );
        distance2(p, nearest)
    }

    /// The first binary64 `want` above `sqrt(norm2)-radius`, without taking a root.
    /// Every fixture's distance is positive and below 8; 64 is only a bisection
    /// bracket. A huge target could stop immediately at a non-nearest patch centre.
    fn want_above_exact_distance(norm2: &Exact, radius: f64) -> f64 {
        let above = |want| {
            Exact::of(want)
                .add(&Exact::of(radius))
                .square()
                .sub(norm2)
                .sign()
                == Ordering::Greater
        };
        let (mut lo, mut hi) = (0.0_f64, 64.0_f64);
        assert!(!above(lo) && above(hi));
        while lo.next_up() < hi {
            let mid = lo + (hi - lo) * 0.5;
            if above(mid) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        hi
    }

    /// Axis-aligned box faces: `bound^2 <= distance^2` exactly, before and after
    /// refinement, at the origin and at coordinate scale `2^20`.
    #[test]
    fn rectangle_bounds_stay_below_exact_distances() {
        let mut rng = Samples::new();
        let mut k = Kernel::default();
        // Two scales isolate ordinary and far analytic constants;
        // eight points per scale cover face interiors, edges and corners.
        // Coordinate scale 2^29 is covered by the nonanalytic bilinear sheet in
        // extracted_and_restricted_bounds_stay_below_the_exact_plane below.
        for scale in [0.0, det::powi(2.0_f64, 20)] {
            // Dyadic origins with short mantissas ensure adding 16 is exact. A
            // full-mantissa origin alone would not guarantee this across a binade.
            let c = Point3::new(1.5 * scale, -scale, scale * 0.5);
            // api_primitives::xy_frame is the identity frame translated to c;
            // box_faces uses the Y,Z axes on the x side, domains [0,16]^2, and
            // translates the opposite plane by X*16. No rotated-frame rounding.
            let side = 16.0;
            let b = create_box(&mut k, c, side, side, side).unwrap();
            let x = c.x + side;
            assert_eq!(
                Exact::of(c.x)
                    .add(&Exact::of(side))
                    .sub(&Exact::of(x))
                    .sign(),
                Ordering::Equal
            );
            let f = faces(&b)
                .into_iter()
                .min_by(|&a, &bface| {
                    let cost = |f| {
                        let bx = face_bounding_box(&k, &b, f, true).unwrap();
                        (bx.min().x - x).abs() + (bx.max().x - x).abs()
                    };
                    cost(a).total_cmp(&cost(bface))
                })
                .unwrap();
            let face = b.face(f).unwrap();
            let surf = face.surface.as_ref().unwrap();
            let lo = Point3::new(x, c.y, c.z);
            let hi = Point3::new(x, c.y + side, c.z + side);
            for i in 0..8 {
                let p = Point3::new(
                    if i == 0 {
                        x.next_up()
                    } else {
                        x + rng.mantissa()
                    },
                    c.y + if i % 2 == 0 { 8.0 } else { -rng.mantissa() },
                    c.z + if i % 3 == 0 { 18.0 } else { rng.mantissa() },
                );
                let exact2 = rectangle_distance2(p, lo, hi);
                // The second target is only one float beyond the exact distance,
                // so an off-centre projection requires subdivision, up to the cap.
                for want in [0.0, want_above_exact_distance(&exact2, 0.0)] {
                    for bound in [
                        face_distance_lower_bound(&k, &b, f, p, want).unwrap(),
                        surface_distance_lower_bound(&k, surf, Some(&face.uv_domain), p, want)
                            .unwrap(),
                    ] {
                        assert!(bound >= 0.0);
                        le(&Exact::of(bound).square(), &exact2);
                    }
                }
            }
        }
    }

    /// Outside a sphere, `bound <= |p-c|-r` iff `(bound+r)^2 <= |p-c|^2`;
    /// both the addition and each coordinate difference are exact expansions.
    #[test]
    fn sphere_bounds_stay_below_exact_distances() {
        let mut rng = Samples::new();
        let mut k = Kernel::default();
        // Coordinate scale 2^29 is covered by the nonanalytic bilinear sheet below;
        // these analytic sphere fixtures exercise scales through 2^20.
        for scale in [0.0, det::powi(2.0_f64, 20)] {
            let c = Point3::new(scale * rng.mantissa(), -scale, scale * 0.5);
            let radius = rng.mantissa();
            let b = create_sphere(&mut k, c, radius).unwrap();
            for _ in 0..16 {
                let p = c + Point3::new(
                    2.0 * rng.mantissa(),
                    -2.0 * rng.mantissa(),
                    2.0 * rng.mantissa(),
                );
                let exact2 = distance2(p, c);
                assert_eq!(
                    exact2.sub(&Exact::of(radius).square()).sign(),
                    Ordering::Greater,
                    "the outside-sphere inequality requires |p-c| > radius"
                );
                // Taking the minimum covers the complete sphere, rather than claiming
                // that every trimmed face has the whole sphere's distance.
                for want in [0.0, want_above_exact_distance(&exact2, radius)] {
                    let bound = faces(&b)
                        .into_iter()
                        .map(|f| face_distance_lower_bound(&k, &b, f, p, want).unwrap())
                        .fold(f64::INFINITY, f64::min);
                    assert!(bound >= 0.0);
                    le(&Exact::of(bound).add(&Exact::of(radius)).square(), &exact2);
                }
            }
        }
    }

    /// Exact de Casteljau evaluation on expansions; convex weights are formed exactly.
    fn exact_eval(h: &Bernstein2, u: f64, v: f64) -> Exact {
        fn curve(mut c: Vec<Exact>, t: f64) -> Exact {
            let complement = Exact::of(1.0).sub(&Exact::of(t));
            while c.len() > 1 {
                c = c
                    .windows(2)
                    .map(|w| w[0].mul(&complement).add(&w[1].scale(t)))
                    .collect();
            }
            c.pop().unwrap()
        }
        curve(
            h.coefficients()
                .chunks_exact(h.degrees().1 + 1)
                .map(|r| curve(r.iter().copied().map(Exact::of).collect(), v))
                .collect(),
            u,
        )
    }

    /// A rational point `(X,Y,Z)/W`: `bound^2 W^2 <= X^2+Y^2+Z^2`,
    /// so neither projection nor the reference norm is rounded.
    fn below_homogeneous_point(bound: f64, p: &[Exact; 4]) {
        assert_eq!(p[3].sign(), Ordering::Greater);
        let norm2 = p[..3]
            .iter()
            .fold(Exact::of(0.0), |s, x| s.add(&x.square()));
        le(&Exact::of(bound).square().mul(&p[3].square()), &norm2);
    }

    /// Constant and bicubic positive-weight nets: the hull bound is no larger than
    /// every exactly projected control point or exactly evaluated patch sample.
    #[test]
    fn hull_bounds_stay_below_exact_rational_points() {
        let mut rng = Samples::new();
        // 128 nets of each degree. Constant nets make the box tight; almost-constant
        // bicubics make the tilted support tight and also exercise summation of u.
        for degree in [0, 1, 3] {
            for _ in 0..128 {
                let base = [rng.mantissa(), -rng.mantissa(), rng.mantissa()];
                let count = (degree + 1) * (degree + 1);
                let weights: Vec<_> = (0..count).map(|_| rng.mantissa()).collect();
                let h = std::array::from_fn(|axis| {
                    Bernstein2::new(
                        degree,
                        degree,
                        weights
                            .iter()
                            .map(|&w| {
                                if axis == 3 {
                                    w
                                } else {
                                    // 2^-40 is above ulps but keeps the support nearly
                                    // attained, rather than testing a loose hull only.
                                    base[axis] * w + rng.mantissa() * det::powi(2.0_f64, -40)
                                }
                            })
                            .collect(),
                    )
                    .unwrap()
                });
                for err in [0.0, gamma(2)] {
                    let bound = hull_bound(&h, err).unwrap();
                    assert!(bound >= 0.0);
                    for i in 0..count {
                        let point =
                            std::array::from_fn(|axis| Exact::of(h[axis].coefficients()[i]));
                        below_homogeneous_point(bound, &point);
                        // An allowed coefficient perturbation towards the origin,
                        // with increased weight: directly exercises quotient widening.
                        let perturbed = std::array::from_fn(|axis| {
                            let x = h[axis].coefficients()[i];
                            Exact::of(x).add(&Exact::of(if axis == 3 {
                                err
                            } else {
                                -err.copysign(x)
                            }))
                        });
                        below_homogeneous_point(bound, &perturbed);
                    }
                    // Dyadic corners, centre and off-centre samples; exact evaluation
                    // also checks the interior where the hull support is attained.
                    for (u, v) in [(0.0, 0.0), (1.0, 1.0), (0.5, 0.5), (0.25, 0.75)] {
                        below_homogeneous_point(
                            bound,
                            &std::array::from_fn(|axis| exact_eval(&h[axis], u, v)),
                        );
                    }
                }
            }
        }
    }

    /// Interior-knot extraction and non-dyadic UV restriction of a planar spline:
    /// `bound^2 <= (p.z-height)^2` exactly, with the projection inside the rectangle.
    #[test]
    fn extracted_and_restricted_bounds_stay_below_the_exact_plane() {
        let k = Kernel::default();
        let mut rng = Samples::new();
        // Two extraction scales and one very far bilinear scale, each with 16
        // full-mantissa heights. The extraction charge carried through translation
        // would leave weights unproved at the largest scale, so the bilinear case
        // isolates translation/restriction there without an extraction charge.
        for scale in [1.0, det::powi(2.0_f64, 20), det::powi(2.0_f64, 29)] {
            for _ in 0..16 {
                let height = rng.mantissa() * scale;
                let points: Vec<_> = [0.0, 1.0, 3.0, 4.0]
                    .into_iter()
                    .flat_map(|x| [Point3::new(x, 0.0, height), Point3::new(x, 2.0, height)])
                    .collect();
                let net = if scale == det::powi(2.0_f64, 29) {
                    BSplineSurface::create_bilinear_surface(
                        Point3::new(0.0, 0.0, height),
                        Point3::new(4.0, 0.0, height),
                        Point3::new(0.0, 2.0, height),
                        Point3::new(4.0, 2.0, height),
                    )
                    .unwrap()
                } else {
                    // Interior multiplicity 1 is below degree 2: extraction inserts.
                    BSplineSurface::create_canonical(&CanonicalSurfaceData {
                        u_degree: 2,
                        v_degree: 1,
                        control_points: &points,
                        form: BSplineSurfaceForm::Unspecified,
                        u_multiplicities: &[3, 1, 3],
                        v_multiplicities: &[2, 2],
                        u_knots: &[0.0, 0.5, 1.0],
                        v_knots: &[0.0, 1.0],
                        knot_type: KnotType::Unspecified,
                        weights: None,
                        uv_domain: None,
                    })
                    .unwrap()
                };
                let surf = Surface::from(net);
                let mut restricted = Extent2d::default();
                // 0.1 and 0.9 force rounded restriction ratios; symmetry retains
                // the point (2,1,height), whose distance is the exact normal gap.
                restricted.set_min_max_coords(0.1, 0.1, 0.9, 0.9).unwrap();
                let p = Point3::new(2.0, 1.0, height + rng.mantissa());
                let exact2 = Exact::of(p.z).sub(&Exact::of(height)).square();
                for uv in [None, Some(&restricted)] {
                    // Zero asks for the initial bound; the first float above the
                    // exact gap exercises refinement on the two-span net.
                    for want in [0.0, want_above_exact_distance(&exact2, 0.0)] {
                        let bound = surface_distance_lower_bound(&k, &surf, uv, p, want).unwrap();
                        le(&Exact::of(bound).square(), &exact2);
                    }
                }
            }
        }
    }

    /// Each quarter's coefficient error encloses exact midpoint de Casteljau,
    /// independently of the other hull charges which could hide this rounding.
    #[test]
    fn quarters_enclose_exact_subdivision_coefficients() {
        // Bernstein2::rows chunks by dv+1, so (i,j) lives at i*(dv+1)+j.
        // Piece::quarters splits u, then v and returns [ll,lr,rl,rr].
        // split_1d computes (1-t)*a+t*b, hence at t=1/2 both products
        // are exact in this normal-range corpus; its sum has the same rounding
        // as (a+b)*1/2. The oracle computes that sum exactly before scaling.
        fn split(c: &[Exact]) -> (Vec<Exact>, Vec<Exact>) {
            let mut c = c.to_vec();
            let (mut l, mut r) = (Vec::new(), Vec::new());
            while !c.is_empty() {
                l.push(c.first().unwrap().clone());
                r.push(c.last().unwrap().clone());
                c = c.windows(2).map(|w| w[0].add(&w[1]).scale(0.5)).collect();
            }
            r.reverse();
            (l, r)
        }
        fn exact_quarters(h: &Bernstein2) -> [Vec<Exact>; 4] {
            let (du, dv) = h.degrees();
            let mut halves = [Vec::new(), Vec::new()];
            for j in 0..=dv {
                let column: Vec<_> = (0..=du)
                    .map(|i| Exact::of(h.coefficients()[i * (dv + 1) + j]))
                    .collect();
                let (l, r) = split(&column);
                halves[0].push(l);
                halves[1].push(r);
            }
            let mut out = std::array::from_fn(|_| Vec::new());
            for (side, columns) in halves.iter().enumerate() {
                for i in 0..=du {
                    let row: Vec<_> = columns.iter().map(|c| c[i].clone()).collect();
                    let (l, r) = split(&row);
                    out[2 * side].extend(l);
                    out[2 * side + 1].extend(r);
                }
            }
            out
        }
        let mut rng = Samples::new();
        // 32 nets of each degree through 4: repeated averaging builds residuals
        // across multiple levels while leaving the exact oracle small.
        for degree in 1..=4 {
            for _ in 0..32 {
                let h = std::array::from_fn(|_| {
                    Bernstein2::new(
                        degree,
                        degree,
                        (0..(degree + 1) * (degree + 1))
                            .map(|_| rng.mantissa())
                            .collect(),
                    )
                    .unwrap()
                });
                let exact = h.each_ref().map(exact_quarters);
                let quarters = Piece::new(h, 0.0, 0, [0.0, 1.0, 0.0, 1.0])
                    .unwrap()
                    .quarters()
                    .unwrap();
                for (q, quarter) in quarters.iter().enumerate() {
                    for (axis, component) in quarter.h.iter().enumerate() {
                        for (rounded, reference) in
                            component.coefficients().iter().zip(&exact[axis][q])
                        {
                            let error = Exact::of(*rounded).sub(reference);
                            le(&error, &Exact::of(quarter.err));
                            le(&Exact::of(-quarter.err), &error);
                        }
                    }
                }
            }
        }
    }

    /// The homogeneous coefficients `X W, Y W, Z W, W` of `s`'s stored net, row by row.
    fn stored_net(k: &Kernel, s: &Surface) -> [Vec<f64>; 4] {
        let form = as_b_spline(k, s).unwrap().unwrap();
        let mut c: [Vec<f64>; 4] = std::array::from_fn(|_| Vec::new());
        for row in form.gw_nurb().unwrap().rows() {
            for q in row {
                let w = if q.w == NOW { 1.0 } else { q.w };
                for (dst, v) in c.iter_mut().zip([q.x, q.y, q.z, w]) {
                    dst.push(v);
                }
            }
        }
        c
    }

    fn unit(v: [f64; 3]) -> [f64; 3] {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    }

    fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    }

    /// A plane placed 2^10 to 2^30 out whose face lies near the origin, the point just off
    /// it: the form's corners `O + u X + v Y` round on the size of the placement, far above
    /// the face's coordinates and the point's, and only the analytic term
    /// (`gamma_32 (2 M + |O|)`) charges that. Exact, with the stored axes `X`, `Y` and
    /// `N = X x Y`: `bound^2 |N|^2 <= ((p - O) . N)^2`, the face's foot inside its box.
    #[test]
    fn a_plane_placed_far_away_is_bounded_below_its_definition() {
        let k = Kernel::default();
        let mut rng = Samples::new();
        // 256 planes: placements 2^10 to 2^30 out, faces 2^-3 to 2^3 wide, distances
        // 2^-10 to 2^3, signs and tilts from the sample index.
        for i in 0..256_i32 {
            let sign = |bit: i32| if (i >> bit) & 1 == 0 { 1.0 } else { -1.0 };
            let n = unit([
                sign(0) * rng.mantissa(),
                sign(1) * rng.mantissa(),
                rng.mantissa(),
            ]);
            let x = unit(cross(n, [rng.mantissa(), -rng.mantissa(), rng.mantissa()]));
            let y = cross(n, x);
            let far = det::powi(2.0_f64, 10 + i % 21);
            let (s0, t0) = (
                sign(2) * rng.mantissa() * far,
                sign(3) * rng.mantissa() * far,
            );
            let c = rng.mantissa() * det::powi(2.0_f64, (i / 3) % 9 - 4);
            let o = Point3::new(
                -s0 * x[0] - t0 * y[0] + c * n[0],
                -s0 * x[1] - t0 * y[1] + c * n[1],
                -s0 * x[2] - t0 * y[2] + c * n[2],
            );
            let half = rng.mantissa() * det::powi(2.0_f64, (i / 5) % 7 - 3);
            let dom = Extent2d::from_bounds(s0 - half, t0 - half, s0 + half, t0 + half);
            let plane = Plane::new(
                o,
                Vec3::new(x[0], x[1], x[2]),
                Vec3::new(y[0], y[1], y[2]),
                Vec2::new(1.0, 1.0),
                &dom,
            );
            let pos = *plane.position();
            let s = Surface::from(plane);
            let d = c + rng.mantissa() * det::powi(2.0_f64, (i / 7) % 14 - 10);
            let p = Point3::new(d * n[0], d * n[1], d * n[2]);
            let (o, xs, ys) = (pos.origin(), pos.x_axis(), pos.y_axis());
            let (xs, ys) = ([xs.x, xs.y, xs.z], [ys.x, ys.y, ys.z]);
            let normal: [Exact; 3] = std::array::from_fn(|j| {
                let (a, b) = ((j + 1) % 3, (j + 2) % 3);
                Exact::of(xs[a])
                    .scale(ys[b])
                    .sub(&Exact::of(xs[b]).scale(ys[a]))
            });
            let (pv, ov) = ([p.x, p.y, p.z], [o.x, o.y, o.z]);
            let mut height = Exact::of(0.0);
            let mut n2 = Exact::of(0.0);
            for j in 0..3 {
                height = height.add(&Exact::of(pv[j]).sub(&Exact::of(ov[j])).mul(&normal[j]));
                n2 = n2.add(&normal[j].square());
            }
            let bound = surface_distance_lower_bound(&k, &s, None, p, 0.0).unwrap();
            le(&Exact::of(bound).square().mul(&n2), &height.square());
        }
    }

    /// A UV box inside the rounding of the patches' knot range but past every patch leaves
    /// no piece to bound: the caller's box, named.
    #[test]
    fn a_box_past_every_patch_is_refused_by_name() {
        use crate::error::query::QueryFailure;
        let k = Kernel::default();
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let plane = Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &dom,
        );
        let s = Surface::from(plane);
        let full = s.natural_uv_domain_with_nurb(&k).unwrap();
        let u1 = full.max().x;
        let du = 4.0 * f64::EPSILON * u1.abs().max(1.0);
        let past = Extent2d::from_bounds(u1, full.min().y, u1 + du, full.max().y);
        let p = Point3::new(0.5, 0.5, 1.0);
        let e = surface_distance_lower_bound(&k, &s, Some(&past), p, 0.0).unwrap_err();
        assert_eq!(e.query_failure(), Some(&QueryFailure::NoPatchInBox), "{e}");
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
    }

    /// A flat rational sheet far from the origin, the point just above it: `z = hz` exactly
    /// (hz and the weights have short mantissas, so every `Z W = hz W` is exact), and
    /// translating to the point rounds each `p.z W` on the size of `p`, far above the
    /// distance, which only the translation term (`gamma_2 (|H| + |p W|)`) charges. The foot
    /// `(p.x, p.y, hz)` lies on the sheet, so `bound^2 <= (p.z - hz)^2`, exactly.
    #[test]
    fn a_far_rational_sheet_is_bounded_below_its_height() {
        let k = Kernel::default();
        let mut rng = Samples::new();
        // a 23-bit mantissa (hz, x0, y0) and 25-bit weights in [1/2, 1): products exact
        let short = |m: f64, bits: i32| {
            (m * det::powi(2.0_f64, bits - 1)).floor() * det::powi(2.0_f64, 1 - bits)
        };
        // 64 sheets 2^4 to 2^28 out, 2^-2 to 2^4 wide, 2^-12 to 2^3 below or above the point
        for i in 0..64_i32 {
            let sign = |bit: i32| if (i >> bit) & 1 == 0 { 1.0 } else { -1.0 };
            let far = det::powi(2.0_f64, 4 + (i * 7) % 25);
            let hz = sign(0) * short(rng.mantissa(), 23) * far;
            let (x0, y0) = (
                sign(1) * short(rng.mantissa(), 23) * far,
                sign(2) * short(rng.mantissa(), 23) * far,
            );
            let half = det::powi(2.0_f64, i % 7 - 2);
            let weights: Vec<f64> = (0..4).map(|_| 0.5 * short(rng.mantissa(), 25)).collect();
            let corners: Vec<Point3> = [-half, half]
                .into_iter()
                .flat_map(|du| [-half, half].map(|dv| Point3::new(x0 + du, y0 + dv, hz)))
                .collect();
            let s = Surface::from(
                BSplineSurface::create_canonical(&CanonicalSurfaceData {
                    u_degree: 1,
                    v_degree: 1,
                    control_points: &corners,
                    form: BSplineSurfaceForm::Unspecified,
                    u_multiplicities: &[2, 2],
                    v_multiplicities: &[2, 2],
                    u_knots: &[0.0, 1.0],
                    v_knots: &[0.0, 1.0],
                    knot_type: KnotType::Unspecified,
                    weights: Some(&weights),
                    uv_domain: None,
                })
                .unwrap(),
            );
            let [_, _, z, w] = stored_net(&k, &s);
            for (&z, &w) in z.iter().zip(&w) {
                assert_ne!(w, 1.0, "the sheet stays rational");
                assert_eq!(
                    Exact::of(z).sub(&Exact::of(hz).scale(w)).sign(),
                    Ordering::Equal
                );
            }
            let gap = sign(3) * rng.mantissa() * det::powi(2.0_f64, (i * 5) % 16 - 12);
            let p = Point3::new(
                x0 + half * (rng.mantissa() - 1.5),
                y0 + half * (rng.mantissa() - 1.5),
                hz + gap,
            );
            let exact2 = Exact::of(p.z).sub(&Exact::of(hz)).square();
            for want in [0.0, want_above_exact_distance(&exact2, 0.0)] {
                let bound = surface_distance_lower_bound(&k, &s, None, p, want).unwrap();
                le(&Exact::of(bound).square(), &exact2);
            }
        }
    }

    /// `C(t)` of one row of a clamped curve of degree `p` with the single interior knot `t`
    /// (knots `0^(p+1), t, 1^(p+1)`), in exact arithmetic: `t` inserted `p - 1` times
    /// (Boehm). Every insertion's `alpha = (t - u_i) / (u_{i+p} - u_i)` is 0, 1 or `t`, since
    /// the knots are 0, `t` and 1, so `alpha` and `1 - alpha` are exact.
    fn exact_at_knot(row: &[Exact], p: usize, t: f64) -> Exact {
        let mut knots: Vec<f64> = std::iter::repeat_n(0.0, p + 1)
            .chain([t])
            .chain(std::iter::repeat_n(1.0, p + 1))
            .collect();
        let mut points = row.to_vec();
        let complement = Exact::of(1.0).sub(&Exact::of(t));
        for _ in 1..p {
            let span = knots.iter().rposition(|&u| u <= t).unwrap();
            let mut next = Vec::new();
            for i in 0..=points.len() {
                next.push(if i + p <= span {
                    points[i].clone()
                } else if i > span || knots[i] == t {
                    points[i - 1].clone()
                } else if knots[i + p] == t {
                    points[i].clone()
                } else {
                    points[i].scale(t).add(&points[i - 1].mul(&complement))
                });
            }
            points = next;
            knots.insert(span + 1, t);
        }
        let first = knots.iter().position(|&u| u == t).unwrap();
        points[first - 1].clone()
    }

    /// The knot oracle on a closed form: with the control values `binom(p, 2)` times the
    /// blossom of `u^2` (the sum of the products of each pair of the point's knots, exact
    /// for a dyadic `t`), the curve is `binom(p, 2) u^2`, so `C(t) = binom(p, 2) t^2`.
    #[test]
    fn the_exact_knot_insertion_reproduces_a_square() {
        for p in 2..=6 {
            for t in [0.25, 0.375, 0.5, 0.6875] {
                let knots: Vec<f64> = std::iter::repeat_n(0.0, p + 1)
                    .chain([t])
                    .chain(std::iter::repeat_n(1.0, p + 1))
                    .collect();
                let row: Vec<Exact> = (0..p + 2)
                    .map(|i| {
                        let k = &knots[i + 1..=i + p];
                        let mut pairs = Exact::of(0.0);
                        for a in 0..p {
                            for b in a + 1..p {
                                pairs = pairs.add(&Exact::of(k[a]).scale(k[b]));
                            }
                        }
                        pairs
                    })
                    .collect();
                let pairs = (p * (p - 1) / 2) as f64;
                let want = Exact::of(t).square().scale(pairs);
                assert_eq!(
                    exact_at_knot(&row, p, t).sub(&want).sign(),
                    Ordering::Equal,
                    "p = {p}, t = {t}"
                );
            }
        }
    }

    /// A sheet of degree `p` in u with one simple interior knot `t`, a ridge at the knot,
    /// the point above the ridge: the extraction's `p - 1` insertions round each new
    /// coefficient on the size of the net, which only the extraction term
    /// (`gamma_{16 (p + q)}` of the net's largest coefficient) charges. `C(t)`, exact
    /// ([`exact_at_knot`]), is a point of the sheet, so `bound^2 <= |p - C(t)|^2`, or the
    /// bound is refused. The first case was found by hill climbing the extraction's
    /// rounding against the bound with that term removed (a ridge 2^23.7 out, degree 5):
    /// with the term its weights are not proved positive and the bound is refused, without
    /// it the bound claims more than the distance. 32 ridges of degree 2 to 6 up to 2^20
    /// out follow, all bounded.
    #[test]
    fn an_extracted_ridge_is_bounded_below_its_knot_point() {
        let k = Kernel::default();
        let check = |p: usize, t: f64, gap: f64, z: &[f64]| {
            let knots: Vec<f64> = std::iter::repeat_n(0.0, p + 1)
                .chain([t])
                .chain(std::iter::repeat_n(1.0, p + 1))
                .collect();
            let mut points = Vec::new();
            for (i, &z) in z.iter().enumerate() {
                // the Greville abscissa, scaled
                let x = knots[i + 1..=i + p].iter().sum::<f64>() / p as f64 * 4.0;
                points.extend([Point3::new(x, 0.0, z), Point3::new(x, 2.0, z)]);
            }
            let s = Surface::from(
                BSplineSurface::create_canonical(&CanonicalSurfaceData {
                    u_degree: p,
                    v_degree: 1,
                    control_points: &points,
                    form: BSplineSurfaceForm::Unspecified,
                    u_multiplicities: &[p + 1, 1, p + 1],
                    v_multiplicities: &[2, 2],
                    u_knots: &[0.0, t, 1.0],
                    v_knots: &[0.0, 1.0],
                    knot_type: KnotType::Unspecified,
                    weights: None,
                    uv_domain: None,
                })
                .unwrap(),
            );
            let net = stored_net(&k, &s);
            // C(t) at v = 1/2: the mean of the two rows' knot points
            let at: [Exact; 4] = std::array::from_fn(|a| {
                let row = |j: usize| -> Vec<Exact> {
                    (0..z.len()).map(|i| Exact::of(net[a][2 * i + j])).collect()
                };
                exact_at_knot(&row(0), p, t)
                    .add(&exact_at_knot(&row(1), p, t))
                    .scale(0.5)
            });
            assert_eq!(at[3].sub(&Exact::of(1.0)).sign(), Ordering::Equal);
            let foot = s.evaluate_point(&k, Point2::new(t, 0.5)).unwrap();
            let q = Point3::new(foot.x, 1.0, foot.z + gap);
            let exact2 = at[..3]
                .iter()
                .zip([q.x, q.y, q.z])
                .fold(Exact::of(0.0), |sum, (c, x)| {
                    sum.add(&Exact::of(x).sub(c).square())
                });
            let mut bounded = 0;
            for want in [0.0, want_above_exact_distance(&exact2, 0.0)] {
                match surface_distance_lower_bound(&k, &s, None, q, want) {
                    Ok(bound) => {
                        le(&Exact::of(bound).square(), &exact2);
                        bounded += 1;
                    }
                    // the charges, carried through the translation, leave the weights
                    // unproved far out: refused, never over-claimed
                    Err(SolidError::Unsupported { .. }) => {}
                    Err(e) => panic!("{e:?}"),
                }
            }
            bounded
        };
        // refused with the term: its weights are not proved positive
        let found = check(
            5,
            f64::from_bits(0x3fd4_b75d_5285_638b),
            f64::from_bits(0xbf63_73f0_a9b3_1dac),
            &[
                0xc169_e968_ab9d_1810,
                0xc169_e97b_ec40_da97,
                0xc169_e97c_2566_9c2f,
                0xc169_e97c_6f5a_c094,
                0xc169_e97b_8411_d9c2,
                0xc169_e97b_751d_ae9f,
                0xc169_ea50_a262_b198,
            ]
            .map(f64::from_bits),
        );
        assert_eq!(found, 0);
        let mut rng = Samples::new();
        let mut bounded = 0;
        for i in 0..32_i32 {
            let p = 2 + (i % 5) as usize;
            let t = 0.1 + 0.8 * (rng.mantissa() - 1.0);
            let up = if i % 2 == 0 { 1.0 } else { -1.0 };
            let height = up * rng.mantissa() * det::powi(2.0_f64, (i * 7) % 21);
            let bend = rng.mantissa() * det::powi(2.0_f64, -(i % 20)) * height.abs().max(1.0);
            let knots: Vec<f64> = std::iter::repeat_n(0.0, p + 1)
                .chain([t])
                .chain(std::iter::repeat_n(1.0, p + 1))
                .collect();
            let z: Vec<f64> = (0..p + 2)
                .map(|j| {
                    let g = knots[j + 1..=j + p].iter().sum::<f64>() / p as f64;
                    height - up * bend * (g - t) * (g - t)
                })
                .collect();
            bounded += check(
                p,
                t,
                up * rng.mantissa() * det::powi(2.0_f64, -(i % 15)),
                &z,
            );
        }
        // every ridge up to 2^20 out is bounded, at both targets
        assert_eq!(bounded, 64);
    }

    fn faces(b: &Brep) -> Vec<FaceId> {
        brep_p1::faces(b, None).unwrap()
    }

    /// The face of the 10 mm box at the origin whose box lies on `x = 10`.
    fn box_side(k: &Kernel, b: &Brep) -> FaceId {
        faces(b)
            .into_iter()
            .find(|&f| {
                let bx = face_bounding_box(k, b, f, true).unwrap();
                (bx.min().x - 10.0).abs() < 1e-9 && (bx.max().x - 10.0).abs() < 1e-9
            })
            .unwrap()
    }

    #[test]
    fn a_plane_face_is_bounded_by_its_distance_and_proves_it() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let f = box_side(&k, &b);
        // straight out of the face: 5; past its edge: to the edge's nearest point, (10, 10, 5),
        // sqrt(25 + 225). The plane's form carries its analytic constants' rounding,
        // gamma_32 (2 M + |O|) (no knot insertion: one span), which the quotient widening
        // scales by the distance: proved to 1e-10 relative here
        for (p, exact) in [
            (Point3::new(15.0, 5.0, 5.0), 5.0),
            (Point3::new(15.0, 25.0, 5.0), 250.0_f64.sqrt()),
        ] {
            let d = face_distance_lower_bound(&k, &b, f, p, exact * (1.0 - 1e-10)).unwrap();
            assert!((exact * (1.0 - 1e-10)..=exact).contains(&d), "{d}");
        }
    }

    #[test]
    fn a_sphere_is_bounded_by_its_distance_from_every_side() {
        let mut k = Kernel::default();
        let b = create_sphere(&mut k, Point3::ZERO, 5.0).unwrap();
        for i in 0..24 {
            let t = f64::from(i) * 0.37;
            let dir = Point3::new(
                det::cos(t) * det::cos(0.3 * t),
                det::sin(t) * det::cos(0.3 * t),
                det::sin(0.3 * t),
            );
            let p = dir * 7.0;
            // the sphere's distance from p is 2, over all its faces
            let mut least = f64::INFINITY;
            for f in faces(&b) {
                least =
                    least.min(face_distance_lower_bound(&k, &b, f, p, 2.0 * (1.0 - 1e-6)).unwrap());
            }
            assert!(least <= 2.0 + 1e-12, "{i}: {least} above the distance");
            assert!(least >= 2.0 * (1.0 - 1e-6), "{i}: {least} not proved");
        }
    }

    /// A sphere far from the origin (its centre at 2^20): its form's constants round on the
    /// size of the centre, far above the net's own span, which the analytic term charges
    /// (`gamma_32 (2 M + |O|)`). Asked for more than the distance, the bound subdivides until
    /// its pieces are far finer than that rounding, and must stay at or below the exact
    /// distance (`p - c` is exact, so `|p - c| - r` is within 1e-15 of it). (The translation's
    /// and the subdivisions' own charges, of the same order, keep it below without the term
    /// too: the term is the proof's, see `notes-kprim/HANDOFF.md`. At 2^30 the term leaves the
    /// weights unproved: refused, never over-claimed.)
    #[test]
    fn a_far_sphere_is_bounded_below_its_exact_distance() {
        let mut k = Kernel::default();
        let c = Point3::new(1_048_576.0, -524_288.0, 262_144.0);
        let b = create_sphere(&mut k, c, 1.0).unwrap();
        for i in 0..24 {
            let t = f64::from(i) * 0.37;
            let dir = Point3::new(
                det::cos(t) * det::cos(0.3 * t),
                det::sin(t) * det::cos(0.3 * t),
                det::sin(0.3 * t),
            );
            let p = c + dir * 3.0;
            let exact = (p - c).length() - 1.0;
            let mut least = f64::INFINITY;
            for f in faces(&b) {
                least = least.min(face_distance_lower_bound(&k, &b, f, p, exact + 1e-9).unwrap());
            }
            assert!(
                least <= exact - 1e-15,
                "{i}: {least} above the distance {exact}"
            );
        }
    }

    #[test]
    fn a_bound_asked_beyond_the_distance_stays_below_it() {
        let mut k = Kernel::default();
        let b = create_cylinder(&mut k, Point3::ZERO, 3.0, 10.0).unwrap();
        // from the axis at mid height: the side wall is 3 away, the caps 5
        let p = Point3::new(0.0, 0.0, 5.0);
        for f in faces(&b) {
            let d = face_distance_lower_bound(&k, &b, f, p, 100.0).unwrap();
            assert!(d <= 5.0 + 1e-12, "{d}");
        }
        // every point of the wall's circle at mid height is nearest: the pieces a bound
        // within 1e-3 of it takes grow as the inverse square root of that precision
        let least = faces(&b)
            .into_iter()
            .map(|f| face_distance_lower_bound(&k, &b, f, p, 3.0 * (1.0 - 1e-3)).unwrap())
            .fold(f64::INFINITY, f64::min);
        assert!(
            (3.0 * (1.0 - 1e-3)..=3.0 + 1e-12).contains(&least),
            "{least}"
        );
    }

    #[test]
    fn solve_distance_refuses_invalid_queries_before_certifying_the_surface() {
        let k = Kernel::default();
        let surface = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Point3::ZERO,
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
                Point3::new(1.0, 1.0, 0.0),
            )
            .unwrap(),
        );
        let domain = surface.natural_uv_domain_with_nurb(&k).unwrap();
        for (point, want) in [
            (Point3::new(f64::NAN, 0.0, 0.0), 1.0),
            (Point3::ZERO, f64::INFINITY),
            (Point3::ZERO, -1.0),
        ] {
            assert!(matches!(
                surface_solve_distance_lower_bound(&k, &surface, &domain, point, want),
                Err(SolidError::InvalidInput { .. })
            ));
        }
    }

    #[test]
    fn translating_a_plane_and_point_preserves_the_distance_certificate() {
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let bound = |x| {
            let origin = Point3::new(x, 0.0, 0.0);
            let plane = Plane::new(origin, Vec3::X, Vec3::Y, Vec2::new(1.0, 1.0), &domain);
            plane_distance_lower_bound(&plane, Point3::new(x, 0.0, 2.0)).unwrap()
        };
        // At both placements the point is exactly two units above the XY plane,
        // so the certificate must exclude a target of one and must not exceed two.
        let local = bound(0.0);
        assert!(local > 1.0 && local <= 2.0);
        assert_eq!(bound(1e15), local);
    }

    #[test]
    fn surface_solve_keeps_the_conservative_plane_bound_for_a_distant_tangent_origin() {
        let k = Kernel::default();
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let surface = Surface::from(Plane::new(
            Point3::new(2e15, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &domain,
        ));
        let point = Point3::new(0.0, 0.0, 2.0);
        // The shared bound subtracts gamma(10) * 6 * 2e15, which exceeds the
        // exact distance of 2. It therefore cannot certify discarding this candidate.
        let bound = surface_solve_distance_lower_bound(&k, &surface, &domain, point, 1.0).unwrap();
        assert_eq!(bound, Some(0.0));
    }

    #[test]
    fn plane_depth_ignores_a_distant_tangent_origin_and_keeps_its_side() {
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let plane = Plane::new(
            Point3::new(2e15, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &domain,
        );
        let front = Point3::new(0.0, 0.0, 2.0);
        let back = Point3::new(0.0, 0.0, -2.0);
        for (point, reverse) in [(front, false), (back, true)] {
            let depth = plane_side_distance_lower_bound(&plane, point, reverse).unwrap();
            assert!(depth > 1.999999999 && depth <= 2.0, "{depth}");
            assert_eq!(
                plane_side_distance_lower_bound(&plane, point, !reverse),
                Some(0.0)
            );
        }
    }

    #[test]
    fn plane_depth_bounds_a_normal_whose_squared_length_is_subnormal() {
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        // A failed canonical placement leaves X as Z and retains the supplied Y.
        let plane = Plane::new(
            Point3::ZERO,
            Vec3::ZERO,
            Vec3::new(0.0, 2.5e-162, 0.0),
            Vec2::new(1.0, 1.0),
            &domain,
        );
        let depth =
            plane_side_distance_lower_bound(&plane, Point3::new(-1.0, 0.0, 0.0), false).unwrap();
        assert!(depth > 0.999999999 && depth <= 1.0, "{depth}");
    }

    /// A sphere of radius 1000 about (1, 2, 3): from its centre, 5 from it, on it (a 3-4-5
    /// point, 600 and 800 off), and 200 outside it, the bound is at most the exact distance and
    /// within a millionth of a micrometre of it per millimetre of size (#27213: the patch bound
    /// stays about a millimetre short from the centre). A radius not positive gives none.
    #[test]
    fn a_sphere_is_bounded_by_its_exact_distance() {
        let c = Point3::new(1.0, 2.0, 3.0);
        for (off, exact) in [
            (Vec3::ZERO, 1000.0),
            (Vec3::new(3.0, 4.0, 0.0), 995.0),
            (Vec3::new(600.0, 0.0, 800.0), 0.0),
            (Vec3::new(0.0, 0.0, 1200.0), 200.0),
        ] {
            let lo = sphere_distance_lower_bound(c, 1000.0, c + off).unwrap();
            assert!(
                lo <= exact && lo >= exact - 1e-9 * 2200.0,
                "{off:?}: {lo} vs {exact}"
            );
        }
        for r in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(sphere_distance_lower_bound(c, r, c), None, "{r}");
        }
    }

    /// The sphere's bound against exact arithmetic, no square root in the oracle: `lo` is at
    /// most `||p - c| - r|` when `lo + r <= |p - c|` or `|p - c| <= r - lo`, compared squared
    /// on error-free expansions. 4096 spheres of full-mantissa centres and radii at four scales
    /// (1, 2^20, 2^-20 and 1e6, so a centre a million out), with `p` on the sphere as rounded,
    /// one ulp of the radius inside it, or anywhere within half the radius of it. A point not
    /// finite, or one whose squared distance overflows, gives none.
    #[test]
    fn the_sphere_bound_is_at_most_the_exact_distance() {
        use std::cmp::Ordering;
        let at_most = |lo: f64, c: Point3, r: f64, p: Point3| {
            let d2 = distance2(p, c);
            let out = d2.sub(&Exact::of(r).add(&Exact::of(lo)).square()).sign() != Ordering::Less;
            let r_lo = Exact::of(r).sub(&Exact::of(lo));
            let inside =
                r_lo.sign() != Ordering::Less && r_lo.square().sub(&d2).sign() != Ordering::Less;
            lo == 0.0 || out || inside
        };
        let mut rng = Samples::new();
        for i in 0..4096 {
            let scale = match i % 4 {
                0 => 1.0,
                1 => det::powi(2.0_f64, 20),
                2 => det::powi(2.0_f64, -20),
                _ => 1e6,
            };
            let c = Point3::new(
                rng.mantissa() * scale,
                -rng.mantissa() * scale,
                rng.mantissa() * scale,
            );
            let r = rng.mantissa() * scale;
            let dir = Vec3::new(
                rng.mantissa() - 1.5,
                rng.mantissa() - 1.5,
                rng.mantissa() - 1.5,
            );
            let t = match i % 3 {
                0 => 1.0,
                1 => 1.0 - f64::EPSILON,
                _ => 0.5 + rng.mantissa() * 0.5,
            };
            let p = c + dir * (r * t / dir.length());
            let lo = sphere_distance_lower_bound(c, r, p).unwrap();
            assert!(at_most(lo, c, r, p), "{i}: {c:?} {r} {p:?}: {lo}");
        }
        let c = Point3::new(1.0, 2.0, 3.0);
        for p in [
            Point3::new(f64::NAN, 0.0, 0.0),
            Point3::new(f64::INFINITY, 0.0, 0.0),
            Point3::new(1e200, 1e200, 0.0),
        ] {
            assert_eq!(sphere_distance_lower_bound(c, 1.0, p), None, "{p:?}");
        }
    }

    #[test]
    fn a_point_not_finite_is_refused() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let f = box_side(&k, &b);
        assert!(matches!(
            face_distance_lower_bound(&k, &b, f, Point3::new(f64::NAN, 0.0, 0.0), 1.0),
            Err(SolidError::InvalidInput { .. })
        ));
    }
    use crate::geom::extent2d::Extent2d;
    use crate::nurbs::b_spline_curve::p1::KnotType;
    use crate::nurbs::b_spline_surface::p1::{
        BSplineSurface, BSplineSurfaceForm, CanonicalSurfaceData,
    };

    /// The face's surface bound over half its UV box is the bound of the half: from a point
    /// beyond the half, at least the bound of the whole, and never more than the half's
    /// sampled distance.
    #[test]
    fn a_face_bounded_over_part_of_its_box_takes_the_part() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let f = box_side(&k, &b);
        let surf = b.face(f).unwrap().surface.clone().unwrap();
        let whole = b.face(f).unwrap().uv_domain;
        let (lo, hi) = (whole.min(), whole.max());
        let mut half = Extent2d::default();
        half.set_min_max_coords(lo.x, lo.y, 0.5 * (lo.x + hi.x), hi.y)
            .unwrap();
        // the sampled least distance over the half, from a point off the face's far half
        let probe = |p: Point3| {
            let mut best = f64::INFINITY;
            for i in 0..=200 {
                for j in 0..=200 {
                    let uv = half.evaluate(f64::from(i) / 200.0, f64::from(j) / 200.0);
                    best = best.min(surf.evaluate_point(&k, uv).unwrap().distance(p));
                }
            }
            best
        };
        for p in [Point3::new(15.0, 9.0, 9.0), Point3::new(15.0, 1.0, 1.0)] {
            let sampled = probe(p);
            let all = surface_distance_lower_bound(&k, &surf, Some(&whole), p, 4.0).unwrap();
            let part =
                surface_distance_lower_bound(&k, &surf, Some(&half), p, sampled * (1.0 - 1e-9))
                    .unwrap();
            assert!(
                part >= all - 1e-12 && part <= sampled + 1e-12,
                "{all} {part} {sampled}"
            );
            assert!(part >= sampled * (1.0 - 1e-9) - 1e-9, "{part} {sampled}");
        }
    }

    /// A quadratic sheet of two spans (interior knot at 0.5): the bound reaches the sampled
    /// distance and stays below it.
    #[test]
    fn a_multi_span_spline_is_bounded() {
        let k = Kernel::default();
        let pts: Vec<Point3> = [0.0, 1.0, 3.0, 4.0]
            .iter()
            .zip([0.0, 2.0, -1.0, 0.5])
            .flat_map(|(&x, z)| [Point3::new(x, 0.0, z), Point3::new(x, 2.0, z + 0.3)])
            .collect();
        let s = Surface::from(
            BSplineSurface::create_canonical(&CanonicalSurfaceData {
                u_degree: 2,
                v_degree: 1,
                control_points: &pts,
                form: BSplineSurfaceForm::Unspecified,
                u_multiplicities: &[3, 1, 3],
                v_multiplicities: &[2, 2],
                u_knots: &[0.0, 0.5, 1.0],
                v_knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                uv_domain: None,
            })
            .unwrap(),
        );
        let p = Point3::new(2.0, 1.0, 4.0);
        let dom = s.natural_uv_domain_with_nurb(&k).unwrap();
        let mut sampled = f64::INFINITY;
        for i in 0..=400 {
            for j in 0..=40 {
                let uv = dom.evaluate(f64::from(i) / 400.0, f64::from(j) / 40.0);
                sampled = sampled.min(s.evaluate_point(&k, uv).unwrap().distance(p));
            }
        }
        let d = surface_distance_lower_bound(&k, &s, None, p, sampled * (1.0 - 1e-4)).unwrap();
        assert!(
            (sampled * (1.0 - 1e-4)..=sampled + 1e-12).contains(&d),
            "{d} {sampled}"
        );
    }

    /// One decomposition serves many boxes: [`BezierPatches::pieces_about`] gives each box's
    /// pieces about each point bit for bit as [`pieces_about`] does from the surface (the
    /// two-span quadratic sheet above, boxes on a span, across its knot and the whole sheet).
    #[test]
    fn one_decomposition_gives_every_box_the_same_pieces() {
        let k = Kernel::default();
        let pts: Vec<Point3> = [0.0, 1.0, 3.0, 4.0]
            .iter()
            .zip([0.0, 2.0, -1.0, 0.5])
            .flat_map(|(&x, z)| [Point3::new(x, 0.0, z), Point3::new(x, 2.0, z + 0.3)])
            .collect();
        let s = Surface::from(
            BSplineSurface::create_canonical(&CanonicalSurfaceData {
                u_degree: 2,
                v_degree: 1,
                control_points: &pts,
                form: BSplineSurfaceForm::Unspecified,
                u_multiplicities: &[3, 1, 3],
                v_multiplicities: &[2, 2],
                u_knots: &[0.0, 0.5, 1.0],
                v_knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                uv_domain: None,
            })
            .unwrap(),
        );
        let patches = BezierPatches::of(&k, &s).unwrap();
        let bits = |(pieces, slack): (Vec<Piece>, f64)| {
            let mut out = vec![slack.to_bits()];
            for q in pieces {
                out.push(q.err.to_bits());
                out.extend(q.uv.iter().map(|x| x.to_bits()));
                for h in &q.h {
                    out.extend(h.coefficients().iter().map(|x| x.to_bits()));
                }
            }
            out
        };
        for (lo, hi) in [(0.0, 0.5), (0.1, 0.3), (0.25, 0.75), (0.5, 1.0), (0.0, 1.0)] {
            let rect = Extent2d::from_bounds(lo, 0.2, hi, 1.0);
            for p in [Point3::new(2.0, 1.0, 4.0), Point3::new(-3.0, 0.5, 1.0)] {
                assert_eq!(
                    bits(patches.pieces_about(Some(&rect), p).unwrap()),
                    bits(pieces_about(&k, &s, Some(&rect), p).unwrap()),
                    "{lo} {hi} {p:?}"
                );
            }
        }
        // one patch at a time: each the same bits as among every patch's, and the rectangles
        // theirs, without a box
        let rects = patches.rectangles().unwrap();
        for p in [Point3::new(2.0, 1.0, 4.0), Point3::new(-3.0, 0.5, 1.0)] {
            let (all, slack) = patches.pieces_about(None, p).unwrap();
            assert_eq!(rects.len(), all.len());
            assert_eq!(patches.slack().to_bits(), slack.to_bits());
            for (i, (whole, rect)) in all.into_iter().zip(&rects).enumerate() {
                let one = patches.piece_about(i, p).unwrap();
                assert_eq!(
                    bits((vec![one], slack)),
                    bits((vec![whole.clone()], slack)),
                    "{i}"
                );
                assert_eq!(rect.map(f64::to_bits), whole.uv.map(f64::to_bits), "{i}");
            }
            let past = patches.piece_about(rects.len(), p).unwrap_err();
            assert!(past.is_defect(), "{past:?}");
        }
    }

    /// A procedural blend evaluates on its definition, which its net is within its bound of:
    /// the net (the unit square in z = 0) is 1 from (0.5, 0.5, 1), and the bound is 1 less the
    /// definition's 1e-3, not more.
    #[test]
    fn a_procedural_blend_is_bounded_less_its_definitions_bound() {
        use crate::blend::fillet_section::section::GnSectionFsg;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::surface::procedural_blend::{BlendDefinitionInput, ProceduralBlend};
        let k = Kernel::default();
        let bilinear = |p: [Point3; 4]| {
            BSplineSurface::create_bilinear_surface(p[0], p[1], p[2], p[3]).unwrap()
        };
        let line = |a: Point3, b: Point3| BSplineCurve::create_line_segment(3, a, b).unwrap();
        let (l, r) = (10.0, 2.0);
        let o = Point3::ZERO;
        let a = Surface::from(bilinear([
            o,
            Point3::new(l, 0.0, 0.0),
            Point3::new(0.0, 0.0, l),
            Point3::new(l, 0.0, l),
        ]));
        let b = Surface::from(bilinear([
            o,
            Point3::new(l, 0.0, 0.0),
            Point3::new(0.0, l, 0.0),
            Point3::new(l, l, 0.0),
        ]));
        let net = bilinear([
            o,
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
        ]);
        let leader = line(Point3::new(0.0, r, r), Point3::new(l, r, r));
        let seed = line(Point3::new(0.0, r / l, 0.0), Point3::new(1.0, r / l, 0.0));
        let input = BlendDefinitionInput {
            supports: [&a, &b],
            sides: [-1.0, 1.0],
            offsets: [r, r],
            law: None,
            order: 2,
            thumbweight: 0.0,
            leader: &leader,
            seeds: [&seed, &seed],
            bound: 1e-3,
            chamfer: None,
        };
        let pb = ProceduralBlend::create(&k, &net, &input, |n, w| {
            GnSectionFsg::is_valid(n as usize, w)
        })
        .unwrap();
        let s = Surface::from(pb);
        let d =
            surface_distance_lower_bound(&k, &s, None, Point3::new(0.5, 0.5, 1.0), 0.99).unwrap();
        assert!((1.0 - 1e-3 - 1e-9..=1.0 - 1e-3 + 1e-12).contains(&d), "{d}");
    }

    #[test]
    fn what_cannot_be_bounded_is_refused() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let f = box_side(&k, &b);
        let surf = b.face(f).unwrap().surface.clone().unwrap();
        let p = Point3::new(20.0, 0.0, 0.0);
        for want in [f64::NAN, -1.0, f64::INFINITY] {
            assert!(matches!(
                surface_distance_lower_bound(&k, &surf, None, p, want),
                Err(SolidError::InvalidInput { .. })
            ));
        }
        // a UV box outside the surface's patches
        let dom = surf.natural_uv_domain_with_nurb(&k).unwrap();
        let (lo, hi) = (dom.min(), dom.max());
        let mut out = Extent2d::default();
        out.set_min_max_coords(hi.x + 1.0, lo.y, hi.x + 2.0, hi.y)
            .unwrap();
        assert!(matches!(
            surface_distance_lower_bound(&k, &surf, Some(&out), p, 1.0),
            Err(SolidError::InvalidInput { .. })
        ));
        // an offset surface has no NURBS form
        let off = Surface::from(
            crate::surface::offset_surface::OffsetSurface::new(&k, 1.0, surf, true, 0).unwrap(),
        );
        assert!(matches!(
            surface_distance_lower_bound(&k, &off, None, p, 1.0),
            Err(SolidError::Unsupported { .. })
        ));
    }

    #[test]
    fn curve_distance_bound_encloses_polynomial_and_rational_segments() {
        use crate::nurbs::crv_basic::Curve;
        use crate::nurbs::math::CPoint;
        let k = Kernel::default();
        let knots = vec![0.0, 0.0, 1.0, 1.0];
        for points in [
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(2.0, 0.0, 0.0, NOW),
            ],
            vec![
                CPoint::new(0.0, 0.0, 0.0, 1.0),
                CPoint::new(4.0, 0.0, 0.0, 2.0),
            ],
        ] {
            let curve = Curve::new(points, 1, knots.clone()).unwrap();
            let p = Point3::new(1.0, 3.0, 0.0);
            let lower = bspline_curve_distance_lower_bound(&k, &curve, p, 2.99).unwrap();
            assert!((2.99..=3.0).contains(&lower), "{lower}");
            // A non-nearest endpoint has distance sqrt(10), while the true
            // minimum is 3. The bound must not certify the endpoint.
            let lower = bspline_curve_distance_lower_bound(&k, &curve, p, 10.0_f64.sqrt()).unwrap();
            assert!(lower <= 3.0, "{lower}");
        }
    }

    #[test]
    fn curve_distance_bound_refuses_unclamped_knots() {
        use crate::nurbs::crv_basic::Curve;
        use crate::nurbs::math::CPoint;
        let curve = Curve::new(
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(1.0, 0.0, 0.0, NOW),
            ],
            1,
            vec![0.0, 1.0, 2.0, 3.0],
        )
        .unwrap();
        assert!(matches!(
            bspline_curve_distance_lower_bound(&Kernel::default(), &curve, Point3::ZERO, 0.0),
            Err(SolidError::Unsupported { .. })
        ));
    }

    /// Every point of the wall's circle at mid height is nearest to the axis: a bound asked
    /// to within 1e-12 of it stops at the piece cap, below the distance, and certified.
    #[test]
    fn the_cap_stops_a_bound_below_the_distance() {
        let mut k = Kernel::default();
        let b = create_cylinder(&mut k, Point3::ZERO, 3.0, 10.0).unwrap();
        let p = Point3::new(0.0, 0.0, 5.0);
        let mut least = f64::INFINITY;
        for f in faces(&b) {
            let d = face_distance_lower_bound(&k, &b, f, p, 3.0 * (1.0 - 1e-12)).unwrap();
            assert!(d.is_finite() && d <= 5.0 + 1e-12, "{d}");
            least = least.min(d);
        }
        assert!(
            least < 3.0 * (1.0 - 1e-12),
            "the cap stopped it short: {least}"
        );
    }

    /// A net with a coefficient that is not finite is refused before anything (it was left out
    /// of the boxes, the bound 0 by luck).
    #[test]
    fn a_net_not_finite_is_refused() {
        let k = Kernel::default();
        let nan = Point3::new(f64::NAN, 0.0, 0.0);
        let s = Surface::from(
            BSplineSurface::create_bilinear_surface(
                nan,
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
                Point3::new(1.0, 1.0, 0.0),
            )
            .unwrap(),
        );
        assert!(!measurable(&k, &s).unwrap());
        assert!(matches!(
            surface_distance_lower_bound(&k, &s, None, Point3::new(0.0, 0.0, 1.0), 0.5),
            Err(SolidError::Unsupported { .. })
        ));
    }

    /// A large net restricted to a tiny box: the restriction's rounding is measured on the
    /// net before it (1e6 across), so the bound stays below the exact distance, 1e-3.
    #[test]
    fn a_large_net_on_a_tiny_box_stays_below_the_distance() {
        let k = Kernel::default();
        let w = 1e6;
        let s = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Point3::new(-w, -w, 0.3),
                Point3::new(w, -w, 0.7),
                Point3::new(-w, w, 0.1),
                Point3::new(w, w, 0.9),
            )
            .unwrap(),
        );
        let dom = s.natural_uv_domain_with_nurb(&k).unwrap();
        let c = dom.evaluate(0.5, 0.5);
        let mut tiny = Extent2d::default();
        tiny.set_min_max_coords(c.x, c.y, c.x + 1e-12, c.y + 1e-12)
            .unwrap();
        let at = s.evaluate_point(&k, c).unwrap();
        let p = at + Vec3::new(0.0, 0.0, 1e-3);
        let d = surface_distance_lower_bound(&k, &s, Some(&tiny), p, 0.0).unwrap();
        // the surface over the tiny box is within its size of `at`: no nearer than 1e-3 less it
        assert!(d <= 1e-3 + 1e-12, "{d}");
    }

    /// Coefficients 0 and 4 within 1 can be 1 and 3: the quotient is off by a third, exactly.
    /// The nearest number to a third is below it, so the bound is above that one. Weights
    /// within their error of 0 have no bound.
    #[test]
    fn a_quotients_error_bound_is_not_below_the_error() {
        let bound = quotient_error(1.0, 4.0, 0.0).unwrap();
        assert!(bound > 1.0 / 3.0 && bound < 1.0 / 3.0 + 1e-12, "{bound:e}");
        // 2 and 4 within 1, the quotient 0.5 at most: 3 / 3 against 2 / 4 is off by a half
        let bound = quotient_error(1.0, 4.0, 0.5).unwrap();
        assert!((0.5..0.5 + 1e-12).contains(&bound), "{bound:e}");
        assert!(quotient_error(1.0, 1.0, 0.0).is_none());
        assert!(quotient_error(2.0, 1.0, 0.0).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
