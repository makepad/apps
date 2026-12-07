
    use super::*;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::geom::extent2d::Extent2d;
    use crate::math::det;
    use crate::math::Point3;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::b_spline_surface::{BSplineSurface, SurfParamType};
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::CPoint;
    use crate::surface::ball_patch::BallPatch;
    use crate::surface::sphere::Sphere;
    use crate::topology::brep::sheet::sheet_on;
    use std::f64::consts::PI;

    /// The angle between the unit vectors `n` and `d`.
    fn angle(n: Vec3, d: Vec3) -> f64 {
        det::atan2(n.cross(d).length(), n.dot(d))
    }

    /// A sheet of one face on `surface` over its whole box; each of the face's two uses'
    /// intervals from the unit `d`, checked against the outward normal (`face_normal_at_uv`)
    /// on an 11 x 11 grid of the box (a pole, where it has none, skipped): every angle lies in
    /// the interval, to the normal's own bound, and the interval is within `slack` of the
    /// grid's extremes. The two intervals, by their lower ends.
    fn sheet_intervals(k: &mut Kernel, surface: Surface, d: Vec3, slack: f64) -> [[f64; 2]; 2] {
        let (b, f) = sheet_on(k, surface, 1e-6).unwrap();
        let (one, other) = fp2::faceuses(&b, f).unwrap();
        let bx = fp2::surface(&b, f)
            .unwrap()
            .unwrap()
            .natural_uv_domain_with_nurb(k)
            .unwrap();
        let mut got = Vec::new();
        for fu in [one.unwrap(), other.unwrap()] {
            let sense = b.faceuse(fu).unwrap().orientation;
            let [lo, hi] = normal_angle_interval(k, &b, f, fu, d)
                .unwrap()
                .unwrap_or_else(|| panic!("{sense:?}: no interval"));
            let (mut least, mut most) = (f64::INFINITY, f64::NEG_INFINITY);
            for i in 0..=10 {
                for j in 0..=10 {
                    let (s, t) = (f64::from(i) / 10.0, f64::from(j) / 10.0);
                    let uv = Point2::new(
                        bx.min().x + s * (bx.max().x - bx.min().x),
                        bx.min().y + t * (bx.max().y - bx.min().y),
                    );
                    let Some(n) = outward_at(k, &b, f, uv, fu).unwrap() else {
                        continue;
                    };
                    let a = angle(n.value, d);
                    let off = 2.0 * n.bound + 1e-12;
                    assert!(
                        (lo - off..=hi + off).contains(&a),
                        "{sense:?} at {uv:?}: {a} outside [{lo}, {hi}]"
                    );
                    least = least.min(a);
                    most = most.max(a);
                }
            }
            assert!(
                lo >= least - slack && hi <= most + slack,
                "{sense:?}: [{lo}, {hi}] against the grid's [{least}, {most}]"
            );
            got.push([lo, hi]);
        }
        got.sort_by(|x, y| x[0].total_cmp(&y[0]));
        [got[0], got[1]]
    }

    /// The paraboloid `z = x^2 + y^2` over `[-a, a]^2`, an exact biquadratic Bezier net
    /// (normal `Du x Dv = (-2 x, -2 y, 1)`), as a B-spline surface.
    fn paraboloid(a: f64) -> Surface {
        let xs = [-a, 0.0, a];
        let zs = [a * a, -a * a, a * a];
        let rows = xs
            .iter()
            .zip(zs)
            .map(|(&x, zx)| {
                xs.iter()
                    .zip(zs)
                    .map(|(&y, zy)| CPoint::new(x, y, zx + zy, NOW))
                    .collect()
            })
            .collect();
        let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let net = NlSurface::new(rows, 2, 2, knots.clone(), knots).unwrap();
        Surface::from(BSplineSurface::from_nurb(net, false))
    }

    /// A B-spline face in both its senses (#23138 review): from `+z` one use's normals turn
    /// `0` to `atan(2 a sqrt 2)` (at the corners) and the other's `pi` less that to `pi`;
    /// from `+x` both a quarter turn less to more `atan(2 a)`. Each interval holds the
    /// outward normal over a grid of the face and its closed form, within `0.05`.
    #[test]
    fn a_b_spline_face_s_interval_holds_its_normals_in_both_senses() {
        let mut k = Kernel::default();
        let a = 0.25;
        let corner = det::atan(2.0 * a * 2.0_f64.sqrt());
        let [up, down] = sheet_intervals(&mut k, paraboloid(a), Vec3::new(0.0, 0.0, 1.0), 0.05);
        assert!(
            up[0] == 0.0 && (corner..=corner + 0.05).contains(&up[1]),
            "{up:?}"
        );
        assert!(
            (PI - corner - 0.05..=PI - corner).contains(&down[0]) && down[1] == PI,
            "{down:?}"
        );
        let side = det::atan(2.0 * a);
        let across = sheet_intervals(&mut k, paraboloid(a), Vec3::new(1.0, 0.0, 0.0), 0.05);
        for [lo, hi] in across {
            assert!(
                (0.5 * PI - side - 0.05..=0.5 * PI - side).contains(&lo),
                "{lo}"
            );
            assert!(
                (0.5 * PI + side..=0.5 * PI + side + 0.05).contains(&hi),
                "{hi}"
            );
        }
    }

    /// The parabola `y = x^2`, `x` in `[-a, a]` (a quadratic Bezier over `[0, 2]`), extruded
    /// 1 along `+z`, its generator along the net's `u` or, swapped, its `v`.
    fn parabola_extrusion(k: &Kernel, a: f64, swap: bool) -> Surface {
        let pw = vec![
            CPoint::new(-a, a * a, 0.0, NOW),
            CPoint::new(0.0, -a * a, 0.0, NOW),
            CPoint::new(a, a * a, 0.0, NOW),
        ];
        let cur = NurbCurve::new(pw, 2, vec![0.0, 0.0, 0.0, 2.0, 2.0, 2.0]).unwrap();
        let gen = Curve::from(BSplineCurve::from_nurb(cur, 3, false));
        let domain = Extent2d::from_bounds(0.0, 0.0, 2.0, 1.0);
        let start = Point3::new(-a, a * a, 0.0);
        let mut e =
            SurfOfExtrusion::new(k, gen, start, Vec3::new(0.0, 0.0, 1.0), domain, swap).unwrap();
        e.make_nurb(k).unwrap();
        Surface::from(e)
    }

    /// An extruded B-spline profile with and without `swap_uv` (#23138 review: a swapped
    /// extrusion's parameters were read as the generator's): its normal is along
    /// `(2 x, -1, 0)`, so from `+y` one use's normals turn `0` to `atan(2 a)` and the other's
    /// `pi` less that to `pi`, the same swapped or not; each holds a grid of the face. The
    /// swapped net's domain is the unswapped one's turned (generator `[0, 2]` along `v`).
    #[test]
    fn an_extruded_profile_s_interval_is_the_same_swapped_or_not() {
        let mut k = Kernel::default();
        let a = 0.5;
        let exact = det::atan(2.0 * a);
        let y = Vec3::new(0.0, 1.0, 0.0);
        for swap in [false, true] {
            let surface = parabola_extrusion(&k, a, swap);
            assert!(matches!(surface.kind(), SurfaceKind::SurfOfExtrusion(_)));
            let bx = surface.natural_uv_domain_with_nurb(&k).unwrap();
            let generator_along_v = bx.max().y > 1.5;
            assert_eq!(generator_along_v, swap, "{bx:?}");
            let [toward, away] = sheet_intervals(&mut k, surface, y, 0.05);
            assert!(
                toward[0] == 0.0 && (exact..=exact + 0.05).contains(&toward[1]),
                "{swap}: {toward:?}"
            );
            assert!(
                (PI - exact - 0.05..=PI - exact).contains(&away[0]) && away[1] == PI,
                "{swap}: {away:?}"
            );
        }
    }

    /// The piece `[u0, u1] x [v0, v1]` (fractions of its box) of the net of the sphere of
    /// radius `r` about `c`.
    fn sphere_piece(k: &Kernel, c: Point3, r: f64, u: [f64; 2], v: [f64; 2]) -> BSplineSurface {
        let sp = Sphere::create_canonical(k, &Axis2Placement::new(c, Vec3::X, Vec3::Y), r).unwrap();
        let mut s = Surface::from(sp.base().base().copy());
        for (param, [lo, hi]) in [(SurfParamType::U, u), (SurfParamType::V, v)] {
            let bx = s.natural_uv_domain_with_nurb(k).unwrap();
            let (a, b) = match param {
                SurfParamType::U => (bx.min().x, bx.max().x),
                _ => (bx.min().y, bx.max().y),
            };
            if hi < 1.0 {
                s = s.split_at(k, a + hi * (b - a), param).unwrap().0;
            }
            if lo > 0.0 {
                // the new box's start is `a`; the cut at `lo` of the old box
                s = s.split_at(k, a + lo * (b - a), param).unwrap().1;
            }
        }
        match s.kind() {
            SurfaceKind::BSpline(net) => net.copy(),
            other => panic!("a sphere's piece is a B-spline: {other:?}"),
        }
    }

    /// A ball patch is bounded by its sphere (#23138 review): a piece of a sphere's net as a
    /// ball patch, from the direction to its middle, has one use's normals from `0` and the
    /// other's to `pi`, each holding a grid of the face; the same net on a sphere it is not
    /// on (its centre moved) proves nothing. A cap to the pole: as a ball patch it is
    /// bounded (the sphere's normal is radial at the pole), as a plain B-spline net it is
    /// not (`Du x Dv` vanishes at the pole, so no cone holds it).
    #[test]
    fn a_ball_patch_is_bounded_by_its_sphere_and_a_net_s_pole_by_nothing() {
        let mut k = Kernel::default();
        let c = Point3::new(0.5, -1.0, 2.0);
        let r = 1.5;
        let piece = sphere_piece(&k, c, r, [0.3, 0.4], [0.55, 0.65]);
        let patch = Surface::from(BallPatch::create(&piece, c, r).unwrap());
        let bx = patch.natural_uv_domain_with_nurb(&k).unwrap();
        let mid = patch.evaluate_point(&k, bx.evaluate(0.5, 0.5)).unwrap();
        let d = (mid - c) / (mid - c).length();
        let [out, inward] = sheet_intervals(&mut k, patch, d, 0.3);
        assert!(out[0] == 0.0 && inward[1] == PI, "{out:?} {inward:?}");
        let off =
            Surface::from(BallPatch::create(&piece, c + Vec3::new(0.1, 0.0, 0.0), r).unwrap());
        let (b, f) = sheet_on(&mut k, off, 1e-6).unwrap();
        let (one, other) = fp2::faceuses(&b, f).unwrap();
        for fu in [one.unwrap(), other.unwrap()] {
            assert_eq!(normal_angle_interval(&k, &b, f, fu, d).unwrap(), None);
        }
        let cap = sphere_piece(&k, c, r, [0.25, 0.5], [0.8, 1.0]);
        let up = Vec3::new(0.0, 0.0, 1.0);
        sheet_intervals(
            &mut k,
            Surface::from(BallPatch::create(&cap, c, r).unwrap()),
            up,
            0.6,
        );
        let (b, f) = sheet_on(&mut k, Surface::from(cap), 1e-6).unwrap();
        let (one, other) = fp2::faceuses(&b, f).unwrap();
        for fu in [one.unwrap(), other.unwrap()] {
            assert_eq!(normal_angle_interval(&k, &b, f, fu, up).unwrap(), None);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
