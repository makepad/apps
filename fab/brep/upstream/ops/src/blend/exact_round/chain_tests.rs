
    use crate::blend::{blend_ordered, Blend, BlendOptions, Corners};
    use solidcore_record::brep as r;

    /// The record index of each edge of `rec` both of whose ends `keep` holds.
    fn edges_where(rec: &r::Brep, keep: impl Fn([f64; 3]) -> bool) -> Vec<usize> {
        rec.edges
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                e.vertices
                    .iter()
                    .all(|&v| keep(rec.vertices[v as usize].point))
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// A 40 x 30 x 20 box with its four vertical edges rounded r 5, then its top rim (four lines
    /// and four quarter arcs, one closed tangent chain round the top face) rounded r 2: the
    /// rim's rounds are put together in closed form, a cylinder along each line and a torus
    /// along each arc, and the volume is the one
    /// Pappus's theorem gives: the prism less the spandrel, `(1 - pi/4) r^2`, along the straight
    /// runs and turned about each corner's axis at its centroid's distance from it.
    /// The rounded box of the test below with a small void just under its top rim's front run,
    /// within the rim round's reach: the chain is not built here (a void is another shell, which
    /// these rounds do not read), and the blend goes the general way.
    #[test]
    fn a_void_within_the_rim_round_s_reach_is_left_to_the_general_way() {
        let body = crate::make_box([0.0; 3], [40.0, 30.0, 20.0]).unwrap();
        let (rec, order) = body.to_record().unwrap();
        let vertical: Vec<usize> = edges_where(&rec, |p| {
            [0.0, 40.0].contains(&p[0]) && [0.0, 30.0].contains(&p[1])
        })
        .into_iter()
        .filter(|&i| {
            let [a, b] = rec.edges[i]
                .vertices
                .map(|v| rec.vertices[v as usize].point);
            a[0] == b[0] && a[1] == b[1]
        })
        .collect();
        blend_ordered(
            &body,
            &order,
            Blend::Round,
            &vertical,
            &[5.0],
            &[],
            Corners::Filled,
            BlendOptions::default(),
        )
        .unwrap();
        // 1.75 from the front top run's line at its nearest, inside the r 2 round's reach
        let void = crate::make_sphere([20.0, 1.8, 18.2], 0.8).unwrap();
        let body = crate::boolean::boolean(body, void, crate::boolean::BooleanOp::Subtract)
            .unwrap()
            .unwrap();
        let (rec, order) = body.to_record().unwrap();
        let rim = edges_where(&rec, |p| (p[2] - 20.0).abs() < 1e-9);
        assert_eq!(rim.len(), 8);
        let tried = super::try_chain(
            &body,
            Some(&order),
            &rim,
            2.0,
            crate::body::Contract::Closed,
            None,
        )
        .unwrap();
        assert!(tried.is_none(), "the void is in the round's reach");
    }

    #[test]
    fn a_rounded_box_s_top_rim_is_rounded_in_closed_form() {
        let body = crate::make_box([0.0; 3], [40.0, 30.0, 20.0]).unwrap();
        let (rec, order) = body.to_record().unwrap();
        let vertical = edges_where(&rec, |p| {
            [0.0, 40.0].contains(&p[0]) && [0.0, 30.0].contains(&p[1])
        });
        let vertical: Vec<usize> = vertical
            .into_iter()
            .filter(|&i| {
                let [a, b] = rec.edges[i]
                    .vertices
                    .map(|v| rec.vertices[v as usize].point);
                a[0] == b[0] && a[1] == b[1]
            })
            .collect();
        assert_eq!(vertical.len(), 4);
        blend_ordered(
            &body,
            &order,
            Blend::Round,
            &vertical,
            &[5.0],
            &[],
            Corners::Filled,
            BlendOptions::default(),
        )
        .unwrap();
        let (rec, order) = body.to_record().unwrap();
        let rim = edges_where(&rec, |p| (p[2] - 20.0).abs() < 1e-9);
        assert_eq!(rim.len(), 8);
        let made = blend_ordered(
            &body,
            &order,
            Blend::Round,
            &rim,
            &[2.0],
            &[],
            Corners::Filled,
            BlendOptions::default(),
        )
        .unwrap();
        assert_eq!(made.made.len(), 8);
        let (out, _) = body.to_record().unwrap();
        // the four corners' rounds and the rim's four straight runs (the fillet sessions trace
        // the runs' rounds as cones that only meet the planes within tolerance), and the tori
        let cylinders = out
            .faces
            .iter()
            .filter(|f| matches!(f.surface, r::Surface::Cylinder { .. }))
            .count();
        assert_eq!(cylinders, 8, "each straight run's round is a cylinder");
        // each corner's round is a torus, held as the sessions hold the circle class's rounds
        // (the surface of revolution of its section, with its definition), its NURBS form a
        // rational biquadratic net: about the vertical axis through its corner's centre, major
        // radius rc - r, tube centre r under the top, minor radius r; every point of it is on it
        let (rc, r) = (5.0f64, 2.0f64);
        let centres = [
            [rc, rc],
            [40.0 - rc, rc],
            [rc, 30.0 - rc],
            [40.0 - rc, 30.0 - rc],
        ];
        let mut tori = 0;
        for f in &out.faces {
            assert!(
                !matches!(f.surface, r::Surface::RationalSpline { .. }),
                "no round is left a bare NURBS"
            );
            let (
                r::Surface::Torus { .. } | r::Surface::Blend { .. },
                Some(r::Surface::RationalSpline { homogeneous, .. }),
            ) = (&f.surface, &f.nurbs)
            else {
                continue;
            };
            assert_eq!(
                (homogeneous.len(), homogeneous.iter().map(Vec::len).max()),
                (3, Some(3))
            );
            let bern = |t: f64| [(1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t];
            let at = |u: f64, v: f64| {
                let (bu, bv) = (bern(u), bern(v));
                let mut h = [0.0; 4];
                for (i, col) in homogeneous.iter().enumerate() {
                    for (j, c) in col.iter().enumerate() {
                        for (hk, ck) in h.iter_mut().zip(c) {
                            *hk += bu[i] * bv[j] * ck;
                        }
                    }
                }
                [h[0] / h[3], h[1] / h[3], h[2] / h[3]]
            };
            let mid = at(0.5, 0.5);
            let centre = centres
                .iter()
                .min_by(|a, b| {
                    let d = |c: &[f64; 2]| (mid[0] - c[0]).hypot(mid[1] - c[1]);
                    d(a).total_cmp(&d(b))
                })
                .unwrap();
            for i in 0..=8 {
                for j in 0..=8 {
                    let p = at(f64::from(i) / 8.0, f64::from(j) / 8.0);
                    let rho = (p[0] - centre[0]).hypot(p[1] - centre[1]);
                    let tube = (rho - (rc - r)).hypot(p[2] - (20.0 - r));
                    assert!(
                        (tube - r).abs() < 1e-9,
                        "{p:?} is {tube} from the core circle"
                    );
                }
            }
            tori += 1;
        }
        assert_eq!(tori, 4, "each corner's round is a torus");
        let v = body.volume(1e-10).unwrap();
        let pi = std::f64::consts::PI;
        let prism = (40.0 * 30.0 - (4.0 - pi) * rc * rc) * 20.0;
        let spandrel = (1.0 - pi / 4.0) * r * r;
        // the spandrel's centroid's distance from the corner, per r
        let k = (10.0 - 3.0 * pi) / (3.0 * (4.0 - pi));
        let straight = 2.0 * (40.0 - 2.0 * rc) + 2.0 * (30.0 - 2.0 * rc);
        let corners = 4.0 * (pi / 2.0) * spandrel * (rc - k * r);
        let want = prism - spandrel * straight - corners;
        assert!((v - want).abs() < 1e-7 * want, "{v} vs {want}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
