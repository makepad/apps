
    use super::{
        foot_on_cell, joint_pair_clears, least_bound, on_rim, part_bound, strip_margin,
        toe_bound_over, wrapped, ArcBound, BoundPiece, BoundSide, Ft, PiecePath, StripCover,
    };
    use crate::blend::fillet_section::certificate::NurbsCurve;
    use crate::blend::fillet_section::interval::Ivl;
    use crate::blend::fillet_section::series::V3;
    use crate::blend::fillet_section::station::Nurbs;
    use crate::geom::extent2d::Extent2d;
    use crate::geom::vector2d::Point2;
    use crate::math::det;

    /// A pair of the joint's own edge is cleared without the generic proof only where a point
    /// taken the pad about the curve is still within the band's margin `η` of its root:
    /// `pad (1 + |m| |e′| / (m·e′)) < η`. A straight joint (`m = e′ = x`) with an edge's pad of
    /// `1e-4` clears at a leg of 1 (`η = 0.01`); a loose imported edge (pad `1e-3`) at a leg of
    /// 0.01 (`η = 1.25e-3`) does not (reach `2e-3`), nor does a joint whose `e′` turns over the
    /// hull (`m·e′ ≥ 0.2`, `|m| ≈ 1.4`: reach `8 pad`) at a pad of `2e-4` on that leg, though it
    /// does on the leg of 1. A box with `m·e′` not positive never clears.
    #[test]
    fn a_joint_pair_is_cleared_only_where_the_pad_stays_inside_the_band() {
        let at = |v: f64| Ivl::new(v, v);
        let x = V3 {
            x: at(1.0),
            y: at(0.0),
            z: at(0.0),
        };
        assert!(joint_pair_clears(x, x, 1e-4, strip_margin(1.0)));
        assert!(joint_pair_clears(x, x, 1e-3, strip_margin(1.0)));
        assert!(!joint_pair_clears(x, x, 1e-3, strip_margin(0.01)));
        let turning = V3 {
            x: Ivl::new(0.2, 1.0),
            y: Ivl::new(0.0, 0.98),
            z: at(0.0),
        };
        assert!(joint_pair_clears(turning, x, 2e-4, strip_margin(1.0)));
        assert!(!joint_pair_clears(turning, x, 2e-4, strip_margin(0.01)));
        let across = V3 {
            x: Ivl::new(-0.1, 1.0),
            y: at(1.0),
            z: at(0.0),
        };
        assert!(!joint_pair_clears(across, x, 0.0, strip_margin(1.0)));
    }

    /// The strip's enclosure clears an edge's points only where they lie farther than the pad
    /// (the edge's and the face's tolerances) and the form's distance from the support
    /// outside every box over their stations, and never where no box is over them: one box
    /// `[0, 1]^3` over the stations `[0, 1]`, pad `1e-3`, a point past its face at `x = 1`.
    #[test]
    fn the_strip_s_enclosure_clears_a_point_only_past_the_pad() {
        let unit = Ivl::new(0.0, 1.0);
        let cover = |widen: f64| StripCover {
            boxes: vec![(
                [0.0, 1.0],
                V3 {
                    x: unit,
                    y: unit,
                    z: unit,
                },
            )],
            widen,
        };
        let at = |x: f64| V3 {
            x: Ivl::new(x, x),
            y: Ivl::new(0.5, 0.5),
            z: Ivl::new(0.5, 0.5),
        };
        let (pad, ts) = (1e-3, Ivl::new(0.25, 0.5));
        assert!(
            !cover(0.0).clears(at(1.0 + 0.5 * pad), ts, pad),
            "within the pad"
        );
        assert!(
            cover(0.0).clears(at(1.0 + 2.0 * pad), ts, pad),
            "past the pad"
        );
        assert!(
            !cover(0.0).clears(at(1.0 + 2.0 * pad), ts, 3.0 * pad),
            "a wider pad"
        );
        assert!(
            !cover(2.0 * pad).clears(at(1.0 + 2.0 * pad), ts, pad),
            "the form's distance"
        );
        assert!(
            !cover(0.0).clears(at(5.0), Ivl::new(2.0, 3.0), pad),
            "no box over the stations"
        );
        assert!(
            !cover(0.0).clears(at(5.0), ts, f64::NAN),
            "a pad not finite"
        );
        assert!(!cover(0.0).clears(at(5.0), ts, -pad), "a negative pad");
    }

    /// A Newton that stops past a periodic direction's seam has not met the face's end; past
    /// a bounded direction's end (or on it) it has. A foot past the seam is moved into the
    /// domain by whole periods; a bounded direction is left as it is.
    #[test]
    fn a_periodic_seam_is_no_rim_and_a_foot_past_it_is_wrapped() {
        let tau = core::f64::consts::TAU;
        let domain = Extent2d::from_bounds(0.0, -1.0, tau, 1.0);
        let periodic_u = [Some(tau), None];
        assert!(!on_rim(&domain, periodic_u, Point2::new(tau + 0.3, 0.0)));
        assert!(!on_rim(&domain, periodic_u, Point2::new(0.0, 0.0)));
        assert!(on_rim(&domain, periodic_u, Point2::new(1.0, 1.0)));
        assert!(on_rim(&domain, periodic_u, Point2::new(1.0, -1.5)));
        assert!(on_rim(&domain, [None, None], Point2::new(tau + 0.3, 0.0)));
        let w = wrapped(&domain, periodic_u, Point2::new(tau + 0.3, 1.5));
        assert!((w.x - 0.3).abs() <= 1e-12 && w.y == 1.5, "{w:?}");
        let w = wrapped(&domain, periodic_u, Point2::new(-0.5, 0.2));
        assert!((w.x - (tau - 0.5)).abs() <= 1e-12, "{w:?}");
    }

    /// A foot past the edge of its support's domain is taken at the edge only where its
    /// distance from the foot the equations name is proved within twice the root's gap plus
    /// the solve's tolerance (and the form's own rounding): a plane whose domain ends `past`
    /// short of the foot at the leg 5 from a root `gap` above the plane. Taken a tenth of a
    /// micrometre past with the root as far off, refused three times as far past and with the
    /// root off by more than `FOOT_ROOT_GAP`. With no NURBS form to prove it on, the foot is
    /// judged by its Newton correction, as before the proof: taken and refused alike.
    #[test]
    fn a_foot_past_the_face_s_edge_is_taken_only_where_it_is_proved_near() {
        use super::{rim_foot, ProofSupport, RimEdge, FOOT_ROOT_GAP};
        use crate::geom::vector3d::{Point3, Vec3};
        use crate::kernel::{Kernel, KernelOptions};
        use crate::nurbs::b_spline_surface_n_lib::p2::EvaluateFlags;
        use crate::surface::plane::Plane;
        use crate::surface::surface::Surface;
        let k = Kernel::new(&KernelOptions::default());
        let n = Vec3::new(0.0, 0.0, 1.0);
        let surface = Surface::from(Plane::from_normal(Point3::ZERO, n));
        let at = |u: f64, v: f64| {
            surface
                .evaluate(&k, Point2::new(u, v), 0, 0, EvaluateFlags::default())
                .unwrap()[0][0]
        };
        let origin = at(0.0, 0.0);
        let du = at(1.0, 0.0) - origin;
        let scale = du.length();
        let b = du.unitize().unwrap();
        let tangent = n.cross(b);
        let z = 5.0;
        let tol = 1e-11 * (1.0 + z);
        let support = ProofSupport::of(&k, &surface).unwrap();
        assert!(support.is_some(), "a plane has a NURBS form");
        let take = |gap: f64, past: f64, support: Option<&ProofSupport>| {
            let root = origin + n * gap;
            let reach = (z * z - gap * gap).sqrt();
            let end = (reach - past) / scale;
            let domain = Extent2d::from_bounds(-10.0 / scale, -10.0, end, 10.0);
            let edge = RimEdge {
                domain: &domain,
                root,
                root_uv: Point2::new(0.0, 0.0),
                tangent,
                b,
                z,
                tol,
            };
            let got = rim_foot(&k, &surface, support, &edge, Point2::new(end + 1.0, 0.0)).unwrap();
            got.map(|(p, uv)| (p, uv, origin + b * reach))
        };
        let gap = 1e-7;
        let Some((p, uv, foot)) = take(gap, gap, support.as_ref()) else {
            panic!("past by the root's gap: not taken");
        };
        assert!(p.distance(foot) <= 2.0 * gap + tol, "{p:?} {foot:?}");
        assert!(
            p.distance(foot) <= 2.0 * FOOT_ROOT_GAP + tol,
            "{p:?} {foot:?}"
        );
        assert!(uv.y == 0.0, "{uv:?}");
        let Some((p, _, foot)) = take(gap, gap, None) else {
            panic!("no form: the estimate did not take it");
        };
        assert!(p.distance(foot) <= 2.0 * gap + tol, "{p:?} {foot:?}");
        assert!(
            take(gap, 3.0 * gap, support.as_ref()).is_none(),
            "past by more than twice the gap"
        );
        assert!(
            take(gap, 3.0 * gap, None).is_none(),
            "no form, past by more than twice the gap"
        );
        assert!(
            take(2.0 * FOOT_ROOT_GAP, gap, support.as_ref()).is_none(),
            "the root off the support"
        );
    }

    /// A foot just past a procedural blend's edge still lands: the blend's NURBS form is its
    /// net, only near its definition, so the foot is not proved on it but judged by its Newton
    /// correction, as before the proof. The root is a tenth of a micrometre off the blend at
    /// the middle of its domain, the foot on the far u edge at the same v, and the domain ends
    /// that far short of the foot: taken, near the foot; three times as far short: refused. A
    /// plane's form is the plane, so its feet are proved.
    #[test]
    fn a_foot_just_past_a_procedural_blend_s_edge_still_lands() {
        use super::{form_is_the_surface, rim_foot, ProofSupport, RimEdge};
        use crate::geom::vector3d::{Point3, Vec3};
        use crate::nurbs::b_spline_surface_n_lib::p2::EvaluateFlags;
        use crate::surface::plane::Plane;
        use crate::surface::surface::Surface;
        let (k, pb) = crate::surface::extend::test_support::round_blend(1, true);
        let blend = Surface::from(pb);
        let support = ProofSupport::of(&k, &blend).unwrap();
        assert!(support.is_some(), "a procedural blend has a form: its net");
        assert!(
            !form_is_the_surface(&k, &blend).unwrap(),
            "its net is not it"
        );
        let plane = Surface::from(Plane::from_normal(Point3::ZERO, Vec3::new(0.0, 0.0, 1.0)));
        assert!(
            form_is_the_surface(&k, &plane).unwrap(),
            "a plane's form is the plane"
        );
        let natural = blend.natural_uv_domain_with_nurb(&k).unwrap();
        let (lo, hi) = (natural.min(), natural.max());
        let jet = |uv: Point2| {
            let d = blend
                .evaluate(&k, uv, 1, 1, EvaluateFlags::default())
                .unwrap();
            (d[0][0], d[1][0], d[0][1])
        };
        let v = 0.5 * (lo.y + hi.y);
        let root_uv = Point2::new(0.5 * (lo.x + hi.x), v);
        let foot_uv = Point2::new(hi.x, v);
        let (on, ru, rv) = jet(root_uv);
        let (foot, fu, _) = jet(foot_uv);
        let gap = 1e-7;
        let root = on + ru.cross(rv).unitize().unwrap() * gap;
        // the foot's equations hold at `foot`: `|foot − root| = z`, `(foot − root)·tangent = 0`
        let w = foot - root;
        let z = w.length();
        let b = w.unitize().unwrap();
        let tangent = (rv - b * rv.dot(b)).unitize().unwrap();
        let tol = 1e-11 * (1.0 + root.max_dimension() + z);
        let take = |past: f64| {
            let domain = Extent2d::from_bounds(lo.x, lo.y, hi.x - past / fu.length(), hi.y);
            let edge = RimEdge {
                domain: &domain,
                root,
                root_uv,
                tangent,
                b,
                z,
                tol,
            };
            rim_foot(&k, &blend, support.as_ref(), &edge, foot_uv).unwrap()
        };
        let Some((p, uv)) = take(gap) else {
            panic!("a foot just past a procedural blend's edge did not land");
        };
        assert!(p.distance(foot) <= 2.0 * gap + tol, "{p:?} {foot:?}");
        assert!(uv.x < hi.x && uv.y == v, "{uv:?}");
        assert!(
            take(3.0 * gap).is_none(),
            "past by three times the root's gap"
        );
    }

    /// The quarter circle's weight at its middle control point.
    const W: f64 = core::f64::consts::FRAC_1_SQRT_2;

    /// The unit circle as nine rational quadratic control points `(x, y, w)` on the knots
    /// 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 4: a quarter turn a span.
    const CIRCLE: [(f64, f64, f64); 9] = [
        (1.0, 0.0, 1.0),
        (1.0, 1.0, W),
        (0.0, 1.0, 1.0),
        (-1.0, 1.0, W),
        (-1.0, 0.0, 1.0),
        (-1.0, -1.0, W),
        (0.0, -1.0, 1.0),
        (1.0, -1.0, W),
        (1.0, 0.0, 1.0),
    ];

    /// The rod's radius, its axis' `x` and `y`, and the plate's level.
    const ROD: (f64, f64, f64) = (15.0, 50.0, 10.0);

    /// The circle's angle at its parameter `u` in `0..=4`.
    fn angle(u: f64) -> f64 {
        let k = match u {
            u if u >= 3.0 => 3.0,
            u if u >= 2.0 => 2.0,
            u if u >= 1.0 => 1.0,
            _ => 0.0,
        };
        let t = u - k;
        let x = (1.0 - t) * (1.0 - t) + 2.0 * W * t * (1.0 - t);
        let y = 2.0 * W * t * (1.0 - t) + t * t;
        k * core::f64::consts::FRAC_PI_2 + det::atan2(y, x)
    }

    /// A rod standing on a plate, as the forms a joint's bound is enclosed on: the plate
    /// (bilinear, its parameters `x` and `y`), the rod's side (the circle swept up 40, `u`
    /// the circle's parameter and `v` the height above the plate), and the leader, the
    /// rod's circle on the plate.
    fn rod_on_a_plate() -> (Nurbs, Nurbs, NurbsCurve) {
        let (r, c, level) = ROD;
        let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 4.0];
        let mut plate = Vec::new();
        for x in [0.0, 100.0] {
            for y in [0.0, 100.0] {
                plate.extend_from_slice(&[x, y, level, 1.0]);
            }
        }
        let (mut side, mut circle) = (Vec::new(), Vec::new());
        for (x, y, w) in CIRCLE {
            let (px, py) = (c + r * x, c + r * y);
            for z in [level, level + 40.0] {
                side.extend_from_slice(&[px * w, py * w, z * w, w]);
            }
            circle.extend_from_slice(&[px * w, py * w, level * w, w]);
        }
        (
            Nurbs {
                p: 1,
                q: 1,
                nu: 2,
                nv: 2,
                u: vec![0.0, 0.0, 100.0, 100.0],
                v: vec![0.0, 0.0, 100.0, 100.0],
                pw: plate,
            },
            Nurbs {
                p: 2,
                q: 1,
                nu: 9,
                nv: 2,
                u: knots.clone(),
                v: vec![0.0, 0.0, 40.0, 40.0],
                pw: side,
            },
            NurbsCurve {
                p: 2,
                n: 9,
                u: knots,
                pw: circle,
            },
        )
    }

    /// The plate's foot at the leader's parameter `s` with the leg `leg`: its `x` and `y`.
    fn plate_foot(s: f64, leg: f64) -> [f64; 2] {
        let (r, c, _) = ROD;
        let (sin, cos) = det::sin_cos(angle(s));
        [c + (r + leg) * cos, c + (r + leg) * sin]
    }

    /// The piece `from..to` of the joint with the legs `legs`, each foot's path as its
    /// proof would hold it: the plate's about the chord of its path, in a box half as wide
    /// again as 65 samples of it need, moved by `off` (the box moved back, so the foot is
    /// still in it); the rod's exact (`u` the leader's parameter, `v` the leg).
    fn piece(from: f64, to: f64, legs: [f64; 2], off: f64) -> BoundPiece {
        let [leg1, leg2] = legs;
        let middle = 0.5 * (from + to);
        let (a, b) = (plate_foot(from, leg1), plate_foot(to, leg1));
        let mid = [0.5 * (a[0] + b[0]) + off, 0.5 * (a[1] + b[1]) - off];
        let slope = [(b[0] - a[0]) / (to - from), (b[1] - a[1]) / (to - from)];
        let mut held = [Ivl::new(f64::INFINITY, f64::NEG_INFINITY); 2];
        for j in 0..=64 {
            let t = from + (to - from) * f64::from(j) / 64.0;
            let x = plate_foot(t, leg1);
            for (i, h) in held.iter_mut().enumerate() {
                let d = x[i] - (mid[i] + slope[i] * (t - middle));
                *h = Ivl::new(h.lo.min(d), h.hi.max(d));
            }
        }
        let held = held.map(|h| {
            let pad = 0.25 * (h.hi - h.lo) + 1e-12;
            Ivl::new(h.lo - pad, h.hi + pad)
        });
        let exact = [Ivl::new(-1e-12, 1e-12); 2];
        BoundPiece {
            from,
            to,
            paths: [
                PiecePath {
                    mid,
                    slope,
                    region: held,
                    held,
                },
                PiecePath {
                    mid: [middle, leg2],
                    slope: [1.0, 0.0],
                    region: exact,
                    held: exact,
                },
            ],
        }
    }

    /// The rod joint's two sides with the legs `legs`.
    fn sides<'a>(plate: &'a Nurbs, side: &'a Nurbs, legs: [f64; 2]) -> [BoundSide<'a>; 2] {
        let [leg1, leg2] = legs;
        [
            BoundSide {
                cn: plate,
                period: [None, None],
                leg: leg1,
            },
            BoundSide {
                cn: side,
                period: [Some(4.0), None],
                leg: leg2,
            },
        ]
    }

    /// The float below `x` and the float above it (positive `x`).
    fn beside(x: f64) -> (f64, f64) {
        (
            f64::from_bits(x.to_bits() - 1),
            f64::from_bits(x.to_bits() + 1),
        )
    }

    /// The bound on a concave sagitta round the rod with equal legs `leg`, the same at
    /// every parameter: both toes at 45 degrees, `(c / 2) tan(22.5 degrees)`. A convex arc's
    /// overhang bound there is the same: `(c / 2) tan((90 - 45) / 2 degrees)`.
    fn rod_bound(leg: f64) -> f64 {
        leg * core::f64::consts::FRAC_1_SQRT_2 * det::tan(core::f64::consts::FRAC_PI_8)
    }

    /// A part that runs across a knot of the leader is not enclosed (the leader's model is
    /// one polynomial piece's), and a piece across one is cut there and enclosed part by
    /// part: round the rod (knots a quarter turn apart) the lower end over such a piece is
    /// the closed form's to a ten-thousandth and never above it, for a concave arc's bound
    /// and for a convex arc's overhang bound (the same closed form at these toes). So with
    /// the knot a float inside either end of the piece, where the part cut off is a float
    /// wide and its middle is one of its ends.
    #[test]
    fn a_piece_across_a_knot_of_the_leader_is_enclosed_part_by_part() {
        let (plate, side, leader) = rod_on_a_plate();
        let legs = [4.0; 2];
        let both = sides(&plate, &side, legs);
        let across = piece(0.96, 1.05, legs, 0.0);
        let whole = part_bound(&across, &both, &leader, 0.96, 1.05, ArcBound::Concave).unwrap();
        assert!(whole.is_none(), "enclosed across the knot: {whole:?}");
        let truth = rod_bound(4.0);
        for (from, to) in [
            (0.96, 1.05),
            (beside(1.0).0, 1.05),
            (0.96, beside(1.0).1),
            (beside(2.0).0, 2.05),
            (2.96, beside(3.0).1),
        ] {
            let pieces = [piece(from, to, legs, 0.0)];
            for arc in [ArcBound::Concave, ArcBound::Overhang] {
                let (lower, _) = least_bound(&pieces, &both, &leader, arc, &|| Ok(()))
                    .unwrap()
                    .unwrap_or_else(|why| panic!("{arc:?} {from}..{to}: {why}"));
                assert!(
                    lower <= truth * (1.0 + 1e-12) && lower >= truth * (1.0 - 1e-4),
                    "{arc:?} {from}..{to}: {lower} against {truth}"
                );
            }
        }
    }

    /// A foot is enclosed from a box that does not hold 0: with no Newton step the path's
    /// polynomial is the line the piece was proved about, here moved half a millimetre off
    /// the foot's path with its box moved back, and the mean value's Jacobian is needed
    /// between the two (taken over the box alone, the step finds no foot on the cell). The
    /// plate's foot round the rod stays inside the model at 33 parameters of the part.
    #[test]
    fn a_foot_is_enclosed_about_a_path_its_box_is_far_from() {
        use crate::blend::fillet_section::feet_tm::curve_derivs_tm;
        let (plate, side, leader) = rod_on_a_plate();
        let legs = [4.0; 2];
        let both = sides(&plate, &side, legs);
        let (from, to) = (0.40, 0.44);
        let (at, delta) = (0.5 * (from + to), 0.5 * (to - from) * (1.0 + 1e-12));
        let derivatives = curve_derivs_tm(&leader, at, delta, 1, 2).unwrap();
        let (e, e1) = (&derivatives[0], &derivatives[1]);
        for off in [0.0, 0.5, -0.5] {
            let moved = piece(from, to, legs, off);
            let path = &moved.paths[0];
            let line = [0, 1].map(|i| {
                Ft::from_poly(
                    &[Ivl::from(path.mid[i]), Ivl::from(path.slope[i] * delta)],
                    Ivl::from(0.0),
                )
            });
            let found = foot_on_cell(&both[0], [(0.0, 1), (0.0, 1)], line, path.held, e, e1, 0)
                .unwrap()
                .expect("the foot is enclosed");
            let [(foot, _)] = found.as_slice() else {
                panic!("off by {off}: {} feet", found.len());
            };
            for j in 0..=32 {
                let t = -1.0 + f64::from(j) / 16.0;
                let [x, y] = plate_foot(at + delta * t, 4.0);
                let (bx, by) = (foot.x.at(t), foot.y.at(t));
                assert!(
                    bx.lo <= x && x <= bx.hi && by.lo <= y && y <= by.hi,
                    "off by {off} at {t}: ({x}, {y}) outside {bx:?}, {by:?}"
                );
            }
        }
    }

    /// A concave arc's bound at a foot, and a convex arc's overhang bound, is enclosed only
    /// where the other foot stays off the support's tangent plane at the foot: with the other
    /// foot crossing it over the part there is none, and with it clear of the plane there is
    /// one.
    #[test]
    fn a_concave_arc_s_other_foot_is_enclosed_off_the_tangent_plane() {
        let fixed = |x: f64| Ft::constant(Ivl::from(x));
        let point = |x: f64, y: f64, z: Ft| V3 {
            x: fixed(x),
            y: fixed(y),
            z,
        };
        let (foot, root) = (point(0.0, 0.0, fixed(0.0)), point(-1.0, 0.0, fixed(0.0)));
        let (normal, tangent) = (point(0.0, 0.0, fixed(1.0)), point(0.0, 1.0, fixed(0.0)));
        // the other foot's height over the tangent plane: from -0.5 to 0.5, and 0.4 to 0.6
        let crossing = Ft::from_poly(&[Ivl::from(0.0), Ivl::from(0.5)], Ivl::from(0.0));
        let clear = Ft::from_poly(&[Ivl::from(0.5), Ivl::from(0.1)], Ivl::from(0.0));
        let bound = |height: Ft, arc: ArcBound| {
            let other = point(-0.5, 0.0, height);
            toe_bound_over(&foot, &other, &normal, &root, &tangent, arc)
        };
        for arc in [ArcBound::Concave, ArcBound::Overhang] {
            assert!(
                bound(crossing, arc).is_none(),
                "{arc:?}: a bound with the other foot across"
            );
            let (lower, upper) = bound(clear, arc).expect("a bound with the other foot clear");
            assert!(lower > 0.0 && lower <= upper, "{arc:?}: {lower} {upper}");
        }
    }

    /// On a plane a concave arc's other foot has to lie on the side the other face leaves
    /// the root on. Between the planes `y = 0` and `x = 0` along `z`, the foot on `x = 0`
    /// at `y = 4` is there; mirrored to `y = -4`, as on a curved support that has come back
    /// through the plane's level, the first plane is not proved.
    #[test]
    fn a_concave_arc_on_a_plane_needs_the_other_foot_on_the_bead_s_side() {
        use super::{leader_of, normal_at, FootBlend, FootStation};
        use crate::curve::curve::Curve;
        use crate::geom::extent1d::Extent1d;
        use crate::geom::vector3d::{Point3, Vec3};
        use crate::kernel::{Kernel, KernelOptions};
        use crate::primitive::api_curves::create_line_segment;
        use crate::surface::plane::Plane;
        use crate::surface::surface::Surface;
        let k = Kernel::new(&KernelOptions::default());
        let line =
            create_line_segment(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, 10.0)).unwrap();
        let leader = leader_of(&Curve::from(line)).unwrap();
        let (knots, _) = leader.knots(None).unwrap();
        let (lo, hi) = (*knots.first().unwrap(), *knots.last().unwrap());
        let interval = Extent1d::from_min_max(lo, hi);
        let tangent = Vec3::new(0.0, 0.0, 1.0);
        let origin = Point2::new(0.0, 0.0);
        // each plane's normal and the direction it leaves the root in
        let planes = [
            (Vec3::new(0.0, 1.0, 0.0), Vec3::new(1.0, 0.0, 0.0)),
            (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)),
        ];
        let surfaces = planes.map(|(n, _)| Surface::from(Plane::from_normal(Point3::ZERO, n)));
        let mut sides = [1.0; 2];
        for ((surface, (_, into)), side) in surfaces.iter().zip(planes).zip(sides.iter_mut()) {
            let n = normal_at(&k, surface, origin).unwrap().unwrap();
            if n.cross(tangent).dot(into) < 0.0 {
                *side = -1.0;
            }
        }
        let [first, second] = surfaces;
        let blend =
            FootBlend::from_parts(leader, interval, [Some(first), Some(second)], sides).unwrap();
        let station = |y: f64| FootStation {
            t: 0.5 * (interval.min() + interval.max()),
            root: Point3::new(0.0, 0.0, 5.0),
            tangent,
            feet: [Point3::new(4.0, 0.0, 5.0), Point3::new(0.0, y, 5.0)],
            uv: [origin; 2],
            root_uv: [origin; 2],
        };
        assert_eq!(blend.arc_unproved(&k, &station(4.0)).unwrap(), None);
        assert_eq!(blend.arc_unproved(&k, &station(-4.0)).unwrap(), Some(0));
    }

    /// A square inside corner between two planes along the z axis from 0 to 10, as a foot
    /// blend, with the leader's interval.
    fn square_corner(k: &crate::kernel::Kernel) -> (super::FootBlend, [f64; 2]) {
        use super::{leader_of, normal_at, FootBlend};
        use crate::curve::curve::Curve;
        use crate::geom::extent1d::Extent1d;
        use crate::geom::vector3d::{Point3, Vec3};
        use crate::primitive::api_curves::create_line_segment;
        use crate::surface::plane::Plane;
        use crate::surface::surface::Surface;
        let line =
            create_line_segment(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, 10.0)).unwrap();
        let leader = leader_of(&Curve::from(line)).unwrap();
        let (knots, _) = leader.knots(None).unwrap();
        let (lo, hi) = (*knots.first().unwrap(), *knots.last().unwrap());
        let interval = Extent1d::from_min_max(lo, hi);
        let tangent = Vec3::new(0.0, 0.0, 1.0);
        let origin = Point2::new(0.0, 0.0);
        // each plane's normal and the direction it leaves the root in
        let planes = [
            (Vec3::new(0.0, 1.0, 0.0), Vec3::new(1.0, 0.0, 0.0)),
            (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)),
        ];
        let surfaces = planes.map(|(n, _)| Surface::from(Plane::from_normal(Point3::ZERO, n)));
        let mut sides = [1.0; 2];
        for ((surface, (_, into)), side) in surfaces.iter().zip(planes).zip(sides.iter_mut()) {
            let n = normal_at(k, surface, origin).unwrap().unwrap();
            if n.cross(tangent).dot(into) < 0.0 {
                *side = -1.0;
            }
        }
        let [first, second] = surfaces;
        let blend =
            FootBlend::from_parts(leader, interval, [Some(first), Some(second)], sides).unwrap();
        (blend, [lo, hi])
    }

    /// How many of the polls `run` makes of the kernel's cancel token are this operation's
    /// own: `run` is stopped at each of its polls in turn, and those that stop it as
    /// cancelled by `OP` are counted. Uncancelled, `run` has to pass.
    fn own_polls<T>(run: impl Fn(&crate::kernel::Kernel) -> crate::Result<T>) -> u64 {
        use super::OP;
        use crate::kernel::{CancelToken, Kernel, KernelOptions};
        use crate::SolidError;
        let counting = CancelToken::after_polls(u64::MAX);
        let mut k = Kernel::new(&KernelOptions::default());
        k.set_cancel_token(counting.clone());
        assert!(run(&k).is_ok(), "the proof does not pass uncancelled");
        let total = counting.polls().unwrap();
        let mut own = 0;
        for limit in 1..=total {
            let mut k = Kernel::new(&KernelOptions::default());
            k.set_cancel_token(CancelToken::after_polls(limit));
            if let Err(SolidError::Cancelled { operation }) = run(&k) {
                if operation == OP {
                    own += 1;
                }
            }
        }
        own
    }

    /// A point within the pad of a box over the station next to its own is not cleared: the
    /// stations asked of the strip's enclosure are the point's own widened by as far as the
    /// pad moves them ([`super::StripRoots::widened`]). Two boxes along x over the stations
    /// 0 to 1 and 1 to 2, a gap between them; the joint `e(t) = (t, 0, 0)` (`g = x − t`,
    /// `g_t = −1`, `|e′| = 1`); the point at x = 0.9995, its station 0.9995, the pad 0.001:
    /// within the pad of the second box only. Asked over its own station alone it would be
    /// cleared.
    #[test]
    fn a_point_within_the_pad_of_the_next_station_s_box_is_not_cleared() {
        use super::{StripCover, StripRoots};
        use crate::blend::fillet_section::interval::Ivl;
        use crate::blend::fillet_section::series::V3;
        let span = |x0: f64, x1: f64| V3 {
            x: Ivl::new(x0, x1),
            y: Ivl::new(-1.0, 1.0),
            z: Ivl::new(-1.0, 1.0),
        };
        let cover = StripCover {
            boxes: vec![([0.0, 1.0], span(0.0, 0.998)), ([1.0, 2.0], span(1.0, 2.0))],
            widen: 0.0,
        };
        let p = V3 {
            x: Ivl::from(0.9995),
            y: Ivl::from(0.0),
            z: Ivl::from(0.0),
        };
        let roots = StripRoots {
            ts: Ivl::from(0.9995),
            piece: [0.0, 2.0],
            gt: Ivl::from(-1.0),
            speed: 1.0,
        };
        let own = Ivl::from(0.9995);
        assert!(cover.clears(p, own, 0.0), "off both boxes with no pad");
        assert!(
            cover.clears(p, own, 1e-3),
            "its own station's box alone is not within the pad"
        );
        let widened = roots.widened(1e-3).unwrap();
        assert!(widened.hi >= 1.0005, "{widened:?}");
        assert!(
            !cover.clears(p, widened, 1e-3),
            "cleared within the pad of the next station's box"
        );
    }

    /// A cancelled proof stops at its next piece. The sagitta bound's work list polls what
    /// it is given before each part: stopped at any of its polls it returns the cancellation
    /// at once. The rise's and the feet's work lists poll the kernel's token before each
    /// piece: each is stopped by polls of its own. With a poll taken out, the bound's is
    /// never called, the rise has no poll of its own, and the feet's proof has no more
    /// than the rise's.
    #[test]
    fn a_cancelled_proof_stops_at_its_next_piece() {
        use super::OP;
        use crate::kernel::{Kernel, KernelOptions};
        use crate::SolidError;
        use core::cell::Cell;
        // the bound over a piece across a knot of the leader: two parts at least
        let (plate, side, leader) = rod_on_a_plate();
        let legs = [4.0; 2];
        let both = sides(&plate, &side, legs);
        let pieces = [piece(0.96, 1.05, legs, 0.0)];
        let (polls, stop_at) = (Cell::new(0_u32), Cell::new(u32::MAX));
        let poll = || {
            polls.set(polls.get() + 1);
            if polls.get() >= stop_at.get() {
                Err(SolidError::cancelled(OP))
            } else {
                Ok(())
            }
        };
        let free = least_bound(&pieces, &both, &leader, ArcBound::Concave, &poll).unwrap();
        assert!(free.is_ok(), "{free:?}");
        let total = polls.get();
        assert!(total >= 2, "the bound's work list polled {total} times");
        for stop in 1..=total {
            polls.set(0);
            stop_at.set(stop);
            let stopped = least_bound(&pieces, &both, &leader, ArcBound::Concave, &poll);
            assert!(
                matches!(stopped, Err(SolidError::Cancelled { .. })),
                "poll {stop}: {stopped:?}"
            );
            assert_eq!(polls.get(), stop, "the bound ran on after poll {stop}");
        }
        // the rise and the feet in a square corner, by the kernel's token
        let k = Kernel::new(&KernelOptions::default());
        let (blend, segment) = square_corner(&k);
        let rise = own_polls(|k| blend.prove_rise(k, segment));
        assert!(rise > 0, "the rise's work list does not poll");
        let with_feet = own_polls(|k| blend.prove_segment(k, [5.0; 2], segment));
        assert!(
            with_feet > rise,
            "the feet's work list does not poll: {with_feet} polls with the rise's {rise}"
        );
    }

    /// The rise's normals are enclosed over the root's place on a support, proved, not over
    /// the box between the root's two ends. On `S(u, v) = (u, v, v²)` the root `u = t`,
    /// `v = 4t(1 − t)` has the same `v` at both ends of a piece about `t = 1/2` and a larger
    /// one between them, `v = 1` in the middle, where the normal is `(0, −2, 1)`. The proved
    /// box holds the root at every parameter sampled and the normal over it holds the
    /// middle's; the normal over the box between the ends does not.
    #[test]
    fn a_root_that_curves_between_its_ends_is_enclosed_with_its_normal() {
        use super::{icross, FootBlend, ProofSupport};
        use crate::geom::vector3d::Point3;
        use crate::kernel::{Kernel, KernelOptions};
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::surface::surface::Surface;
        let k = Kernel::new(&KernelOptions::default());
        // S over u in 0..1 and v in 0..2: a line in u, the parabola (v, v²) in v
        let net: Vec<Vec<CPoint>> = [0.0, 1.0]
            .iter()
            .map(|&u| {
                [(0.0, 0.0), (1.0, 0.0), (2.0, 4.0)]
                    .iter()
                    .map(|&(v, z)| CPoint::new(u, v, z, NOW))
                    .collect()
            })
            .collect();
        let (across, up) = ([0.0, 0.0, 1.0, 1.0], [0.0, 0.0, 0.0, 2.0, 2.0, 2.0]);
        let surface =
            Surface::from(BSplineSurface::from_data(1, 2, 1, 2, 3, 5, &net, &across, &up).unwrap());
        let support = ProofSupport::of(&k, &surface).unwrap().unwrap();
        // the leader e(t) = S(t, 4t(1 − t)) = (t, 4t(1 − t), 16t²(1 − t)²), of degree 4
        let third = 1.0 / 3.0;
        let mut pw = Vec::new();
        for (x, y, z) in [
            (0.0, 0.0, 0.0),
            (0.25, 1.0, 0.0),
            (0.5, 4.0 * third, 8.0 * third),
            (0.75, 1.0, 0.0),
            (1.0, 0.0, 0.0),
        ] {
            pw.extend_from_slice(&[x, y, z, 1.0]);
        }
        let leader = NurbsCurve {
            p: 4,
            n: 5,
            u: vec![0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0],
            pw,
        };
        let root = |t: f64| {
            let v = 4.0 * t * (1.0 - t);
            Point3::new(t, v, v * v)
        };
        // the widest of four pieces about the middle that is proved (the proof halves too)
        let proved = [0.25, 0.125, 0.0625, 0.03125].into_iter().find_map(|half| {
            let piece = [0.5 - half, 0.5 + half];
            FootBlend::root_box(&k, &support, &leader, piece.map(root), piece)
                .unwrap()
                .map(|held| (piece, held))
        });
        let ([lo, hi], held) = proved.expect("the root's place is proved over no piece");
        let inside = |x: f64, iv: Ivl| iv.lo - 1e-12 <= x && x <= iv.hi + 1e-12;
        for i in 0..=16_u32 {
            let t = lo + (hi - lo) * f64::from(i) / 16.0;
            let v = 4.0 * t * (1.0 - t);
            assert!(
                inside(t, held[0]) && inside(v, held[1]),
                "the root at t = {t}, ({t}, {v}), is not in {held:?}"
            );
        }
        let normal_over = |x: [Ivl; 2]| {
            let p = support.partials(x, 1).unwrap().unwrap();
            icross(p.at(1, 0), p.at(0, 1))
        };
        let n = normal_over(held);
        assert!(
            inside(0.0, n.x) && inside(-2.0, n.y) && inside(1.0, n.z),
            "the middle's normal (0, -2, 1) is not in {n:?}"
        );
        // the box between the piece's ends: the same v at both, so not the middle's normal
        let ends = normal_over([Ivl::new(lo, hi), Ivl::from(4.0 * lo * (1.0 - lo))]);
        assert!(
            !inside(-2.0, ends.y),
            "the box between the ends holds the middle's normal: {ends:?}"
        );
    }

    /// A side's proof is not empty. In a square corner between two planes the first side's
    /// feet at a leg of 5 are proved between three of its stations, one piece between each
    /// two (a straight joint on a plane, [`FootBlend::long_piece`]). With the last station's
    /// foot moved onto the other branch (across the edge, on the plane's continuation) they
    /// are not: a piece stays unproved, a miss, not a pass. And a station of the net is
    /// solved from the proved pieces: it has the feet a search finds, and with a side's
    /// pieces moved off the foot that side's foot is a defect, never "no toe".
    #[test]
    fn a_foot_on_the_other_branch_is_not_proved() {
        use super::{FootStation, LegLaw, Miss, MissKind, SideMiss};
        use crate::kernel::{Kernel, KernelOptions};
        let k = Kernel::new(&KernelOptions::default());
        let (blend, [lo, hi]) = square_corner(&k);
        let legs = [5.0, 5.0];
        let law = LegLaw::whole(legs);
        let mut stations: Vec<FootStation> = Vec::new();
        for share in [0.0, 0.25, 0.5] {
            let t = lo + share * (hi - lo);
            let made = blend.side_station(&k, 0, t, 5.0, stations.last()).unwrap();
            stations.push(made.unwrap());
        }
        let work = blend.side_work(&k, 0, law, &stations).unwrap().unwrap();
        let proved = blend.prove_work(&k, 0, law, work).unwrap();
        // the joint is straight on a plane: each stretch between stations is one piece
        let pieces = proved.as_ref().map(|p| (p.pieces.len(), p.halvings));
        assert!(pieces.is_ok_and(|n| n == (2, 0)), "{proved:?}");
        let last = stations.last_mut().unwrap();
        let [foot, _] = last.feet;
        last.feet = [last.root - (foot - last.root); 2];
        let work = blend.side_work(&k, 0, law, &stations).unwrap().unwrap();
        let moved = blend.prove_work(&k, 0, law, work).unwrap();
        assert!(matches!(moved, Err(SideMiss::Unproved { .. })), "{moved:?}");
        // a station of the net takes its feet from the proved pieces: the feet a search
        // finds, where the pieces are the proof's
        let mut proof = blend.prove_segment(&k, legs, [lo, hi]).unwrap();
        let forms = blend.proof_forms(&k).unwrap();
        let t = lo + 0.37 * (hi - lo);
        let searched = blend.try_station(&k, t, legs, None).unwrap().unwrap();
        let made = blend
            .proved_station(&k, t, legs, (&forms, &proof.sides), None)
            .unwrap()
            .unwrap();
        for (foot, want) in made.feet.iter().zip(searched.feet) {
            assert!(foot.distance(want) < 1e-9, "{foot:?} {want:?}");
        }
        // with the first side's pieces moved off the foot, its foot is not the proved one: a
        // defect of that side, not "no toe at the leg"
        for piece in &mut proof.sides[0] {
            piece.path.mid = piece.path.mid.map(|x| x + 1.0);
        }
        let off = blend
            .proved_station(&k, t, legs, (&forms, &proof.sides), None)
            .unwrap();
        match off {
            Err(Miss::Foot { side: 0, kind, .. }) => assert_ne!(kind, MissKind::NoToe, "{off:?}"),
            _ => panic!("{off:?}"),
        }
    }

    /// "No toe at the leg" is decided against the leg at the station (#23874): in a tapered
    /// end's zone the leg law's, not the weld's. The square corner's first face ends 40 from
    /// the root (its box). A solve at the middle of the joint that did not converge, with a
    /// leg of 45, is "no toe" for the whole leg; in a taper whose tip is the joint's end the
    /// leg there is 22.5, which the face reaches, so the miss stays a solve that did not
    /// converge. Near the zone's whole section the leg, 42.75, is past the face again: "no
    /// toe". The reach's work list polls the kernel's token before each cell, and a cancel
    /// met while a shaped end's zones are cut stops the toes' laws instead of skipping the span.
    #[test]
    fn no_toe_in_a_tapered_end_is_decided_at_the_station_s_leg() {
        use super::{BeadEnd, FootRamp, LegLaw, Miss, MissKind};
        use crate::geom::extent3d::Extent3d;
        use crate::geom::vector3d::Point3;
        use crate::kernel::{CancelToken, Kernel, KernelOptions};
        use crate::SolidError;
        let k = Kernel::new(&KernelOptions::default());
        let (mut blend, [lo, hi]) = square_corner(&k);
        blend.boxes = [
            Some(Extent3d::from_points(
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(40.0, 0.0, 10.0),
            )),
            None,
        ];
        let at = |share: f64| lo + share * (hi - lo);
        let missed = |t: f64| Miss::Foot {
            t,
            side: 0,
            kind: MissKind::NotConverged {
                residual: 1.0,
                step: 1.0,
                tolerance: 1e-9,
            },
        };
        let no_toe = |law: LegLaw, t: f64| {
            let decided = blend.decided(&k, missed(t), &[], law).unwrap();
            matches!(
                decided,
                Miss::Foot {
                    kind: MissKind::NoToe,
                    ..
                }
            )
        };
        let whole = LegLaw::whole([45.0; 2]);
        assert!(no_toe(whole, at(0.5)), "the whole leg is past the face");
        let taper = LegLaw {
            legs: [45.0; 2],
            ramp: Some(FootRamp {
                full: lo,
                tip: hi,
                shape: BeadEnd::Taper,
            }),
        };
        assert!(!no_toe(taper, at(0.5)), "the face reaches the leg there");
        assert!(no_toe(taper, at(0.05)), "the leg near the whole section");
        // the reach stops at its next cell when cancelled
        let polls = own_polls(|k| blend.reach_below(k, 0, at(0.5), 45.0));
        assert!(polls > 0, "the reach's work list does not poll");
        // a cancel in a tapered end's span is reported, at every poll the laws make
        let ends = [BeadEnd::Taper; 2];
        let counting = CancelToken::after_polls(u64::MAX);
        let mut k = Kernel::new(&KernelOptions::default());
        k.set_cancel_token(counting.clone());
        let laws = blend.toe_laws(&k, [4.0; 2], &[], ends).unwrap();
        assert!(!laws.is_empty(), "the tapered ends make no zones");
        let total = counting.polls().unwrap();
        assert!(total > 0, "the laws do not poll");
        for limit in 1..=total {
            let mut k = Kernel::new(&KernelOptions::default());
            k.set_cancel_token(CancelToken::after_polls(limit));
            let stopped = blend.toe_laws(&k, [4.0; 2], &[], ends);
            assert!(
                stopped.as_ref().is_err_and(SolidError::is_cancelled),
                "poll {limit}: {stopped:?}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
