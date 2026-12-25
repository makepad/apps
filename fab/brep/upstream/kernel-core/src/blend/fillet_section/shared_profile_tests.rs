
    use super::super::certificate::{gn_certify_span, gn_enclose, GnLaw, NurbsCurve};
    use super::super::station::{
        gn_solve_station_with, nurbs_partials, span, vec3, GnStation, StationOptions,
    };
    use super::*;
    use crate::error::SolidError;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::geom::extent2d::Extent2d;
    use crate::geom::vector3d::sqrt;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::surface::torus::{Torus, TorusOptions};

    /// The rounds of a disc's rim and of a scallop cut into it (radii 20 and 8, their centres
    /// 20 apart, both rims rounded R3.5): tubes of radius 3.5 about the circles of radius 16.5
    /// and 11.5 in the plane z = 0, their upper halves (a rim's round is an arc from its wall
    /// to the top, so the two profiles run on to one another's ends).
    const TUBE: f64 = 3.5;
    const CIRCLES: [(f64, f64); 2] = [(0.0, 16.5), (20.0, 11.5)];

    fn tube(k: &Kernel, at: Vec3, major: f64, minor: f64) -> Surface {
        let upper = Extent2d::from_bounds(0.0, 0.0, 360.0, 180.0);
        let opts = TorusOptions::default();
        let mut t = Torus::new(k, at, Vec3::X, Vec3::Y, upper, major, minor, opts).unwrap();
        t.make_nurb(k).unwrap();
        Surface::from(t)
    }

    fn rims(k: &Kernel) -> [Surface; 2] {
        CIRCLES.map(|(y, major)| tube(k, Vec3::new(0.0, y, 0.0), major, TUBE))
    }

    /// The centre of a ball of radius `r` inside both tubes, `q` outside the first circle in
    /// plan: it lies on both tubes of radius `3.5 - r`, so `q` inside the second, at the
    /// height `sqrt((3.5 - r)^2 - q^2)`. At `q = 0` the crossing runs out.
    fn centre(r: f64, q: f64) -> Vec3 {
        let (a, b) = (16.5 + q, 11.5 - q);
        let y = (400.0 + a * a - b * b) / 40.0;
        Vec3::new(
            sqrt(a * a - y * y),
            y,
            sqrt((TUBE - r) * (TUBE - r) - q * q),
        )
    }

    /// The balls' touch points on the two tubes: 3.5 from each tube's own centre line.
    fn feet(r: f64, q: f64) -> [Vec3; 2] {
        let m = centre(r, q);
        CIRCLES.map(|(y, major)| {
            let o = Vec3::new(0.0, y, 0.0);
            let plan = Vec3::new(m.x, m.y, 0.0) - o;
            let c = o + plan * (major / plan.length());
            c + (m - c) * (TUBE / (TUBE - r))
        })
    }

    /// A straight leader along the crossing's tangent where it runs out, that point at 4,
    /// and the parameter of the ball `q` on it.
    fn leader(r: f64) -> (BSplineCurve, impl Fn(f64) -> f64) {
        let tip = centre(r, 0.0);
        let x = tip.x;
        let t = Vec3::new((16.5 - 13.5 * 1.4) / x, 1.4, 0.0);
        let t = t * (1.0 / t.length());
        let l = BSplineCurve::create_line_segment(3, tip + t * 4.0, tip).unwrap();
        let d = l.natural_interval();
        let (lo, hi) = (d.min(), d.max());
        (l, move |q| {
            hi - (hi - lo) * (centre(r, q) - tip).dot(t) / 4.0
        })
    }

    fn nurbs(k: &Kernel, s: &Surface) -> Nurbs {
        Nurbs::of(&as_b_spline(k, s).unwrap().unwrap()).unwrap()
    }

    fn at(n: &Nurbs, u: f64, v: f64) -> [Vec3; 3] {
        let (ku, kv) = (span(&n.u, n.p, n.nu, u), span(&n.v, n.q, n.nv, v));
        let p = nurbs_partials(n, ku, kv, u, v, 1);
        [vec3(p.at(0, 0)), vec3(p.at(1, 0)), vec3(p.at(0, 1))]
    }

    /// The parameters of the net's point nearest `p`, on a grid.
    fn nearest(n: &Nurbs, p: Vec3) -> [f64; 2] {
        let mut best = (f64::INFINITY, [0.0; 2]);
        for i in 0..=400 {
            for j in 0..=200 {
                let u = n.u[0] + (n.u[n.u.len() - 1] - n.u[0]) * f64::from(i) / 400.0;
                let v = n.v[0] + (n.v[n.v.len() - 1] - n.v[0]) * f64::from(j) / 200.0;
                let d = (at(n, u, v)[0] - p).length();
                if d < best.0 {
                    best = (d, [u, v]);
                }
            }
        }
        best.1
    }

    struct Case {
        k: Kernel,
        faces: [Surface; 2],
        nets: [Nurbs; 2],
        leader: BSplineCurve,
        side: [f64; 2],
        r: f64,
    }

    impl Case {
        fn new(r: f64) -> Self {
            let k = Kernel::default();
            let faces = rims(&k);
            let nets = faces.each_ref().map(|f| nurbs(&k, f));
            let m = centre(r, 1.0);
            let ball = feet(r, 1.0);
            let side = [0, 1].map(|f| {
                let [u, v] = nearest(&nets[f], ball[f]);
                let [_, su, sv] = at(&nets[f], u, v);
                (m - ball[f]).dot(su.cross(sv)).signum()
            });
            Self {
                k,
                faces,
                nets,
                leader: leader(r).0,
                side,
                r,
            }
        }

        /// Grid seeds of the ball `q`'s feet.
        fn seed(&self, q: f64) -> [f64; 4] {
            let [a, b] = feet(self.r, q);
            let ([u0, v0], [u1, v1]) = (nearest(&self.nets[0], a), nearest(&self.nets[1], b));
            [u0, v0, u1, v1]
        }

        fn solve(&self, q: f64, rule: Option<StationRule>) -> Result<GnStation> {
            let s = leader(self.r).1(q);
            let opts = StationOptions {
                rule,
                ..StationOptions::default()
            };
            gn_solve_station_with(
                &self.k,
                self.faces.each_ref(),
                &self.leader,
                s,
                self.seed(q),
                [self.r; 2],
                self.side,
                Trunc::new(1, 0).unwrap(),
                1e-9,
                opts,
            )
            .0
            .map(|(st, _)| st)
        }

        /// The shared profile, the branch named by two balls' feet within the grid's step.
        fn shared(&self) -> SharedProfile {
            let seeds = [2.0, 0.5].map(|q| self.seed(q));
            SharedProfile::of(&self.k, self.faces.each_ref(), self.side, &seeds, 0.2)
                .unwrap()
                .expect("two tubes of one radius about circles in one plane")
        }
    }

    fn point(v: &super::super::series::VSer<f64>) -> Vec3 {
        Vec3::new(v.a[0].at(0, 0), v.a[1].at(0, 0), v.a[2].at(0, 0))
    }

    /// solidcore#3742: the stations solve to the closed form up to and at the point where the
    /// crossing runs out, where the general system has no regular root.
    #[test]
    fn stations_solve_to_the_point_where_the_crossing_runs_out() {
        for r in [1.0, 0.5, 0.25] {
            let case = Case::new(r);
            let rule = Some(StationRule::SharedProfile(case.shared()));
            for q in [2.0, 1.0, 0.1, 1e-3, 1e-6, 0.0] {
                let st = case.solve(q, rule).unwrap();
                let off = (point(&st.v) - centre(r, q)).length();
                assert!(off < 1e-11, "r {r} q {q}: the centre {off:e} off");
                for (f, p) in st.f.iter().zip(feet(r, q)) {
                    let off = (point(f) - p).length();
                    assert!(off < 1e-11, "r {r} q {q}: a foot {off:e} off");
                }
            }
            // at the end both feet are the top's crossing of the two circles
            let end = case.solve(0.0, rule).unwrap();
            assert!((point(&end.f[0]) - point(&end.f[1])).length() < 1e-12);
            assert!(case.solve(0.0, None).is_err(), "r {r}");
        }
    }

    /// The feet are enclosed and the round's span certified over the last stretch, the end
    /// included, where the general system proves nothing.
    #[test]
    fn the_last_span_is_proved_with_its_end() {
        for r in [1.0, 0.5, 0.25] {
            let case = Case::new(r);
            let shared = case.shared();
            let rule = Some(StationRule::SharedProfile(shared));
            let law = GnLaw::SharedProfile(shared);
            let ln = NurbsCurve::of(&case.leader).unwrap();
            let nets = [&case.nets[0], &case.nets[1]];
            let [far, a, b] = [0.05, 0.01, 0.0].map(|q| case.solve(q, rule).unwrap());
            let over = |law: Option<&GnLaw<'_>>| {
                let rr = [r; 2];
                gn_enclose(&case.k, nets, &ln, &a, &b, rr, case.side, 0, 2, law, None).unwrap()
            };
            let e = over(Some(&law)).expect("proved with the shared profile");
            assert!(over(None).is_none(), "r {r}");
            for q in [0.01, 0.006, 0.002, 1e-4, 0.0] {
                let st = case.solve(q, rule).unwrap();
                for (x, e) in st.x.iter().zip(&e.x) {
                    let (x, e) = (x.at(0, 0), e.at(0, 0));
                    assert!(e.lo - 1e-12 <= x && x <= e.hi + 1e-12, "r {r} q {q}");
                }
            }
            let bound = gn_certify_span(
                &case.k,
                nets,
                &ln,
                case.faces.each_ref(),
                &case.leader,
                &far,
                &b,
                [r; 2],
                case.side,
                1,
                1e-6,
                None,
                Some(&law),
                None,
            )
            .unwrap();
            assert!(bound <= 1e-6, "r {r}: {bound:e}");
        }
    }

    /// After a motion with a uniform scale the moved supports read as the same profile (a
    /// motion derives it again, as a read does), and its system has the moved feet.
    #[test]
    fn a_motion_carries_the_profile() {
        let case = Case::new(1.0);
        let shared = case.shared();
        let third = 1.0 / 3.0;
        let place = Axis2Placement::new(
            Vec3::new(40.0, -7.0, 3.0),
            Vec3::new(2.0 * third, 2.0 * third, third),
            Vec3::new(-2.0 * third, third, 2.0 * third),
        );
        let factor = 2.5;
        let by = Some(Vec3::new(factor, factor, factor));
        let moved = |v: Vec3| place.transform_point(v * factor);
        let mut faces = case.faces.clone();
        for f in &mut faces {
            f.transform(&case.k, &place, by).unwrap();
        }
        let mut leader = case.leader.clone();
        leader.transform(&place, by).unwrap();
        let seeds = [2.0, 0.5].map(|q| case.seed(q));
        let read = SharedProfile::of(&case.k, faces.each_ref(), case.side, &seeds, 0.5)
            .unwrap()
            .expect("the moved tubes share their profile");
        assert_eq!((read.at, read.slope), (shared.at, shared.slope));
        assert!((read.scale - shared.scale * factor).abs() <= 1e-12 * read.scale);
        {
            let rule = read;
            for q in [1.0, 1e-3, 0.0] {
                let at = case
                    .solve(q, Some(StationRule::SharedProfile(shared)))
                    .unwrap();
                let opts = StationOptions {
                    rule: Some(StationRule::SharedProfile(rule)),
                    ..StationOptions::default()
                };
                let st = gn_solve_station_with(
                    &case.k,
                    faces.each_ref(),
                    &leader,
                    at.s,
                    case.seed(q),
                    [factor; 2],
                    case.side,
                    Trunc::new(1, 0).unwrap(),
                    1e-9,
                    opts,
                )
                .0
                .unwrap()
                .0;
                let off = (point(&st.v) - moved(centre(1.0, q))).length();
                assert!(off < 1e-10, "q {q}: {off:e}");
            }
        }
    }

    /// The series leaves the coefficients a truncation does not compute at 0
    /// (`Trunc::computing`), as every other series operation does.
    #[test]
    fn the_series_keeps_only_what_the_truncation_computes() {
        let mut x = [(); 4].map(|()| Ser::constant(0.0));
        x[2].set(1, 0, 1.0);
        let d = [(); 3].map(|()| Ser::constant(0.0));
        let tr = Trunc::new(1, 0).unwrap();
        let p = SharedProfile::sample();
        // (x2 - slope x1) scale, with x1 = 0 and the shift the constant term's alone
        assert_eq!(p.close_series(&d, &x, tr)[2].at(1, 0), 2.5);
        assert_eq!(p.close_series(&d, &x, tr.computing(0, 0))[2].at(1, 0), 0.0);
    }

    /// The profile's equation stands for the heights only where one ball of one radius
    /// closes on both tubes: a pair of radii is refused, not solved as the first's.
    #[test]
    fn a_shared_profile_station_takes_one_radius() {
        let case = Case::new(1.0);
        let opts = StationOptions {
            rule: Some(StationRule::SharedProfile(case.shared())),
            ..StationOptions::default()
        };
        let solved = gn_solve_station_with(
            &case.k,
            case.faces.each_ref(),
            &case.leader,
            leader(1.0).1(0.0),
            case.seed(0.0),
            [1.0, 0.5],
            case.side,
            Trunc::new(1, 0).unwrap(),
            1e-9,
            opts,
        )
        .0;
        assert!(
            matches!(solved, Err(SolidError::InvalidInput { .. })),
            "{solved:?}"
        );
    }

    /// Only a pair proved to share its profile, on the branch its feet run along.
    #[test]
    fn other_pairs_keep_the_general_system() {
        let case = Case::new(1.0);
        let seeds = [case.seed(2.0)];
        let of = |b: &Surface, tol: f64| {
            SharedProfile::of(&case.k, [&case.faces[0], b], case.side, &seeds, tol).unwrap()
        };
        let o = Vec3::new(0.0, 20.0, 0.0);
        assert!(of(&case.faces[1], 0.2).is_some());
        // another radius, another height, and a tilted circle
        assert!(of(&tube(&case.k, o, 11.5, 3.5 + 1e-9), 0.2).is_none());
        assert!(of(&tube(&case.k, o + Vec3::Z * 1e-9, 11.5, TUBE), 0.2).is_none());
        let faces = case.faces.each_ref();
        let read = |sides: [f64; 2], feet: &[[f64; 4]]| {
            SharedProfile::of(&case.k, faces, sides, feet, 0.2).unwrap()
        };
        assert!(read(case.side, &seeds).is_some());
        // feet at unequal heights are on no crossing of the two
        let mut other = case.seed(2.0);
        other[1] = 0.5 * (other[1] + other[3]);
        assert_eq!(read(case.side, &[other]), None);
        assert_eq!(read(case.side, &[]), None);
        // a ball inside one tube and outside the other has its centres at unequal heights
        // where the parameters agree; outside both they agree again
        let [a, b] = case.side;
        assert_eq!(read([a, -b], &seeds), None);
        assert_eq!(read([-a, b], &seeds), None);
        assert!(read([-a, -b], &seeds).is_some());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
