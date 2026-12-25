
    use super::super::{traced, Reach};
    use super::*;
    use crate::eval::geometry::Curve;

    /// Where the ridge below has its crest, and the bump beside it: in one cell of the trace's
    /// grid (96 across), the bump's four knot spans 0.004 wide.
    const CREST: f64 = 48.2 / 96.0;
    const BUMP: [f64; 2] = [48.65 / 96.0, 48.5 / 96.0];
    const SPAN: f64 = 0.0008;

    /// The ridge `z = -(x - CREST)²` over the unit square as a cubic spline with its knots crowded
    /// about [`BUMP`], the control point there raised by `height`: a bump four spans wide. The
    /// ridge's control heights are the blossom of its square.
    fn ridge(height: f64) -> Surface {
        let knots = BUMP.map(|c| {
            let mut k = vec![0.0; 4];
            k.extend((-3..=3).map(|i| c + f64::from(i) * SPAN));
            k.extend([1.0; 4]);
            k
        });
        let three = |k: &[f64], i: usize| [k[i + 1], k[i + 2], k[i + 3]];
        let mean = |[a, b, c]: [f64; 3]| (a + b + c) / 3.0;
        let points = (0..11)
            .map(|i| {
                let t = three(&knots[0], i);
                let [a, b, c] = t.map(|x| x - CREST);
                (0..11)
                    .map(|j| {
                        let bump = if i == 5 && j == 5 { height } else { 0.0 };
                        let z = bump - (a * b + a * c + b * c) / 3.0;
                        [mean(t), mean(three(&knots[1], j)), z]
                    })
                    .collect()
            })
            .collect();
        Surface::Spline {
            u_knots: knots[0].clone(),
            v_knots: knots[1].clone(),
            points,
        }
    }

    /// The rectangle `u` by `v`'s boundary as four straight trims.
    fn rectangle([u0, u1]: [f64; 2], [v0, v1]: [f64; 2]) -> Vec<Curve2> {
        let c = [[u0, v0], [u1, v0], [u1, v1], [u0, v1], [u0, v0]];
        c.windows(2)
            .map(|w| Curve2::Spline {
                knots: vec![0.0, 0.0, 1.0, 1.0],
                points: w.to_vec(),
            })
            .collect()
    }

    /// The unit square's face cut at `u = cut`, slid along x: right of the crest the slide leaves
    /// the surface's side the normal points to, left of it it does not.
    fn cut_at(surface: &Surface, cut: f64) -> Result<usize, Unproved> {
        let slide = Motion::Slide {
            by: [1.0, 0.0, 0.0],
        };
        let pieces = [(false, [0.0, cut]), (true, [cut, 1.0])].map(|(along_normal, u)| Piece {
            along_normal,
            trims: rectangle(u, [0.0, 1.0]),
        });
        let locate = |at: Option<[f64; 2]>| -> Result<Option<usize>, ()> {
            let Some([u, v]) = at else { return Ok(None) };
            let within = u > 0.0 && u < 1.0 && v > 0.0 && v < 1.0;
            Ok((within && u != cut).then_some(usize::from(u > cut)))
        };
        one_sided(surface, &slide, &pieces, 2e-6, locate).map_err(|e| match e {
            Failed::Unproved(u) => u,
            Failed::Caller(()) => unreachable!(),
        })
    }

    /// A ridge cut at its crest is proved; cut a hair off it, within the length allowed, too; and
    /// cut 1e-5 off it, refused for the trim.
    #[test]
    fn a_ridge_cut_at_its_crest_is_proved_and_beside_it_is_not() {
        let plain = ridge(0.0);
        let work = cut_at(&plain, CREST).unwrap();
        assert!(work < 20_000, "{work}");
        assert!(cut_at(&plain, CREST + 1e-6).is_ok());
        assert!(matches!(
            cut_at(&plain, CREST + 1e-5),
            Err(Unproved::Trim(_))
        ));
        // sorted the wrong way round it is no proof either
        assert!(cut_at(&plain, 0.25).is_err());
    }

    /// A piece with a trim off the surface is not proved, whether the others lie on it or not.
    #[test]
    fn a_trim_off_the_surface_is_refused() {
        let slide = Motion::Slide {
            by: [1.0, 0.0, 0.0],
        };
        let prove = |u: [f64; 2]| {
            let pieces = [Piece {
                along_normal: true,
                trims: rectangle(u, [0.0, 1.0]),
            }];
            one_sided(&ridge(0.0), &slide, &pieces, 2e-6, |_| Ok::<_, ()>(None))
        };
        assert!(prove([0.6, 1.0]).is_ok());
        // a side of the surface missed by rounding is still that side
        assert!(prove([0.6, 1.0 + 1e-12]).is_ok());
        // a piece wholly past the side, by rounding: its trims are looked at all the same
        let sliver = prove([1.0 + 1e-12, 1.0 + 5e-10]);
        assert!(!matches!(sliver, Ok(0)), "{sliver:?}");
        for u in [[0.6, 3.0], [2.0, 3.0]] {
            let r = prove(u);
            assert!(
                matches!(r, Err(Failed::Unproved(Unproved::Trim(0)))),
                "{u:?} {r:?}"
            );
        }
    }

    /// The bump beside the crest has a closed characteristic of its own, inside the very grid cell
    /// the crest runs through. The trace finds the crest alone and says nothing: a cell it traces a
    /// curve through is not looked at for a second one. The proof refuses the pieces, at every height at
    /// which the bump's flank outruns the ridge's slope there (0.0094 at its middle).
    #[test]
    fn a_second_characteristic_in_a_traced_cell_is_refused() {
        let slide = Motion::Slide {
            by: [1.0, 0.0, 0.0],
        };
        let points = [[0.0; 3], [1.0, 1.0, 0.0]];
        let reach = Reach {
            points: &points,
            bulge: 1.0,
        };
        for height in [3e-5, 1e-4, 1e-3] {
            let bumped = ridge(height);
            let found = traced::traced(&bumped, &slide, reach, 1e-6, None).unwrap();
            for c in &found.curves {
                let Curve::Spline { points, .. } = c else {
                    unreachable!()
                };
                assert!(points.iter().all(|p| (p[0] - CREST).abs() < 1e-4), "{c:?}");
            }
            let proof = cut_at(&bumped, CREST);
            assert!(
                matches!(proof, Err(Unproved::Inside(_))),
                "{height}: {proof:?}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
