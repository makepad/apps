
    use super::*;
    use crate::sweep::{extrude, Curve, DraftCorner};

    fn line(a: [f64; 2], b: [f64; 2]) -> Curve {
        Curve::Line {
            start: [a[0], a[1], 0.0],
            end: [b[0], b[1], 0.0],
        }
    }

    fn arc(center: [f64; 2], radius: f64, from: f64, to: f64) -> Curve {
        Curve::Arc {
            center: [center[0], center[1], 0.0],
            axis: [0.0, 0.0, 1.0],
            reference: [1.0, 0.0, 0.0],
            radius,
            start: from.to_radians(),
            end: to.to_radians(),
        }
    }

    fn polygon(points: &[[f64; 2]]) -> Vec<Curve> {
        let next = points.iter().cycle().skip(1);
        points.iter().zip(next).map(|(a, b)| line(*a, *b)).collect()
    }

    /// A section's area, the squares of the radii its arcs run between, and the distances of its
    /// straight sides that face away.
    type Form = (f64, Vec<[f64; 2]>, Vec<f64>);

    /// Sections turned about the origin, each against its closed form: a circle of radius `r`
    /// about the origin meets the section in arcs, each `angle` longer for the turn, less what a
    /// gap over a side facing away saves where it closes. That is the integral of
    /// `r (angle - 2 acos(d / r))` from the side's distance `d` to where it is nothing,
    /// `d^2 (tan(angle / 2) - angle / 2)`. And wherever the parts join, they make the same solid.
    #[test]
    fn a_turned_prism_is_its_sections_closed_form() {
        // the box of 8 by 6 with corners rounded to 1
        let rounded = vec![
            line([11.0, -3.0], [17.0, -3.0]),
            arc([17.0, -2.0], 1.0, -90.0, 0.0),
            line([18.0, -2.0], [18.0, 2.0]),
            arc([17.0, 2.0], 1.0, 0.0, 90.0),
            line([17.0, 3.0], [11.0, 3.0]),
            arc([11.0, 2.0], 1.0, 90.0, 180.0),
            line([10.0, 2.0], [10.0, -2.0]),
            arc([11.0, -2.0], 1.0, 180.0, 270.0),
        ];
        // discs of radius 5 about (20, 0) less what is past a chord 3 from the centre
        let (wide, narrow) = (126.869_897_645_844_02, 53.130_102_354_155_98);
        let flat_out = vec![
            arc([20.0, 0.0], 5.0, narrow, 360.0 - narrow),
            line([23.0, -4.0], [23.0, 4.0]),
        ];
        let flat_in = vec![
            arc([20.0, 0.0], 5.0, -wide, wide),
            line([17.0, 4.0], [17.0, -4.0]),
        ];
        // a side bowed out: by 10 about (8, 0), and by 50 about (-32, 0), flatter than the turn
        let bowed = vec![
            arc(
                [8.0, 0.0],
                10.0,
                wide - 163.739_795_291_688_04,
                163.739_795_291_688_04 - wide,
            ),
            line([16.0, 6.0], [12.0, 6.0]),
            line([12.0, 6.0], [12.0, -6.0]),
            line([12.0, -6.0], [16.0, -6.0]),
        ];
        let sixteen = 16.260_204_708_311_957;
        let flatter = vec![
            arc([-32.0, 0.0], 50.0, -sixteen, sixteen),
            line([16.0, 14.0], [12.0, 14.0]),
            line([12.0, 14.0], [12.0, -14.0]),
            line([12.0, -14.0], [16.0, -14.0]),
        ];
        let segment = |r: f64, half: f64| {
            let a = half.to_radians();
            r * r * (a - a.sin() * a.cos())
        };
        let disc = 25.0 * std::f64::consts::PI;
        let far = {
            let r = 293.0_f64.sqrt() + 1.0;
            r * r
        };
        let cases: [(&str, Vec<Curve>, Form); 8] = [
            (
                "box",
                polygon(&[[10.0, -3.0], [18.0, -3.0], [18.0, 3.0], [10.0, 3.0]]),
                (48.0, vec![[333.0, 100.0], [333.0, 324.0]], vec![18.0]),
            ),
            (
                "around",
                polygon(&[[-2.0, -3.0], [6.0, -3.0], [6.0, 3.0], [-2.0, 3.0]]),
                (
                    48.0,
                    vec![[45.0, 9.0], [45.0, 36.0], [13.0, 9.0], [13.0, 4.0]],
                    vec![2.0, 3.0, 3.0, 6.0],
                ),
            ),
            (
                "rounded",
                rounded,
                (
                    44.0 + std::f64::consts::PI,
                    vec![[far, 100.0], [far, 324.0]],
                    vec![18.0],
                ),
            ),
            (
                "flat out",
                flat_out,
                (
                    disc - segment(5.0, narrow),
                    vec![[545.0, 225.0], [545.0, 529.0]],
                    vec![23.0],
                ),
            ),
            (
                "flat in",
                flat_in,
                (disc - segment(5.0, narrow), vec![[625.0, 289.0]], vec![]),
            ),
            (
                "bowed",
                bowed,
                (
                    48.0 + segment(10.0, 90.0 - narrow),
                    vec![[324.0, 144.0]],
                    vec![],
                ),
            ),
            (
                "disc round it",
                vec![arc([2.0, 0.0], 5.0, 0.0, 360.0)],
                // one arc whose gap is nothing at 3 and all round at 7; what closes is below
                (disc, vec![[49.0, 9.0]], vec![]),
            ),
            (
                "flatter",
                flatter,
                (
                    112.0 + segment(50.0, sixteen),
                    vec![[452.0, 144.0], [452.0, 324.0]],
                    vec![],
                ),
            ),
        ];
        let mut faults = Vec::new();
        for (name, section, (area, arcs, away)) in cases {
            let body = extrude(
                &section,
                [0.0, 0.0, 1.0],
                4.0,
                0.0,
                DraftCorner::default(),
                true,
            )
            .unwrap();
            for degrees in [0.001, 0.02, 0.5, 3.0, 10.0] {
                let angle = f64::to_radians(degrees);
                let turn = Motion::Turn {
                    point: [0.0; 3],
                    axis: [0.0, 0.0, 1.0],
                    angle,
                };
                let longer: f64 = arcs.iter().map(|[r, s]| 0.5 * angle * (r - s)).sum();
                let half = 0.5 * angle;
                let mut closed: f64 = away.iter().map(|d| d * d * (half.tan() - half)).sum();
                // a round side facing away, radius `r` about a centre `c` behind the origin: the
                // gap's half at radius `q` is acos((r^2 - c^2 - q^2) / (2 c q))
                if let Some((r, c)) = match name {
                    "flatter" => Some((50.0_f64, 32.0_f64)),
                    "disc round it" => Some((5.0, 2.0)),
                    _ => None,
                } {
                    let near = r - c;
                    let gap = |q: f64| ((r * r - c * c - q * q) / (2.0 * c * q)).min(1.0).acos();
                    // to where the gap's half is `half`, by q = near + s^2
                    let end = (r * r - c * c * half.sin().powi(2)).sqrt() - c * half.cos();
                    let (steps, width) = (20_000, (end - near).sqrt() / 20_000.0);
                    closed += (0..steps)
                        .map(|k| {
                            let s = (f64::from(k) + 0.5) * width;
                            let q = near + s * s;
                            2.0 * q * (half - gap(q)) * 2.0 * s * width
                        })
                        .sum::<f64>();
                }
                let exact = 4.0 * (area + longer - closed);
                let (cut, _) = cut_at_characteristics(&body, &turn).unwrap();
                let measured = |b: Body| {
                    let faces = b.to_record().unwrap().0.faces.len();
                    (b.volume(1e-10).unwrap(), b.area(1e-10).unwrap(), faces)
                };
                let joined = swept_from_cut(&body, &cut, &turn, false).map(measured);
                let drawn = turned_prism(&body, &turn).map(|b| b.map(measured));
                let ok = match (&joined, &drawn) {
                    (joined, Ok(Some((w, b, _)))) => {
                        (exact - w).abs() <= 1e-8 * exact
                            && joined.as_ref().map_or(true, |(v, a, _)| {
                                (v - w).abs() <= 1e-9 * v && (a - b).abs() <= 1e-9 * a
                            })
                    }
                    _ => false,
                };
                if !ok {
                    faults.push(format!("{name} {degrees}: {exact} {joined:?} {drawn:?}"));
                }
            }
        }
        assert!(faults.is_empty(), "{faults:#?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
