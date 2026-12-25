
    use super::*;

    const Z: [f64; 3] = [0.0, 0.0, 1.0];

    fn wall(x: f64, y: f64, radius: f64) -> Wall {
        Wall {
            point: [x, y, 0.0],
            axis: Z,
            radius,
        }
    }

    /// The wall round z of radius 2 between the heights 0 and `h`, in `facets` flat facets of two
    /// triangles each, facing out or in.
    fn facets(facets: u32, h: f64, inside: bool) -> Vec<[[f64; 3]; 3]> {
        let at = |k: u32, z: f64| {
            let a = std::f64::consts::TAU * f64::from(k % facets) / f64::from(facets);
            [2.0 * a.det_cos(), 2.0 * a.det_sin(), z]
        };
        (0..facets)
            .flat_map(|k| {
                let (a, b, c, d) = (at(k, 0.0), at(k + 1, 0.0), at(k + 1, h), at(k, h));
                [[a, b, c], [a, c, d]]
            })
            .map(|[a, b, c]| if inside { [a, c, b] } else { [a, b, c] })
            .collect()
    }

    fn length(strokes: &[[[f64; 3]; 2]]) -> f64 {
        strokes
            .iter()
            .map(|[a, b]| length_squared(sub(*a, *b)).sqrt())
            .sum()
    }

    #[test]
    fn a_cylinder_is_found_on_its_own_walls_only() {
        // a plate of 40 x 40 holes; one more wall about the first hole's axis with another radius,
        // and the first hole's own wall again (two threads on one wall)
        let mut walls: Vec<Wall> = (0..1600)
            .map(|i| wall(f64::from(i % 40) * 10.0, f64::from(i / 40) * 10.0, 2.5))
            .collect();
        walls.push(wall(0.0, 0.0, 4.0));
        walls.push(wall(0.0, 0.0, 2.5));
        let index = WallIndex::new(walls.clone());
        // the face names its axis by another point and the other way along
        for (i, w) in walls.iter().enumerate() {
            let face = Wall {
                point: [w.point[0], w.point[1], -7.5],
                axis: [0.0, 0.0, -1.0],
                radius: w.radius,
            };
            let mut found: Vec<usize> = index.on(&face).collect();
            found.sort_unstable();
            let want = if [0, 1601].contains(&i) {
                vec![0, 1601]
            } else {
                vec![i]
            };
            assert_eq!(found, want);
        }
        // off by more than the tolerance (2.5e-6), in place or in radius: none
        assert_eq!(index.on(&wall(1e-5, 0.0, 2.5)).count(), 0);
        assert_eq!(index.on(&wall(0.0, 0.0, 2.50001)).count(), 0);
        assert_eq!(index.on(&wall(f64::NAN, 0.0, 2.5)).count(), 0);
        assert_eq!(WallIndex::default().on(&wall(0.0, 0.0, 1.0)).count(), 0);
    }

    /// The index finds exactly what trying every wall finds, for walls every way round and faces
    /// whose axes are off by as much as [`Wall::is`] allows.
    /// A cylinder a hair under the tolerance away, square to its axis and along the direction the
    /// keys are measured in: the farthest apart two keys of one wall can be.
    #[test]
    fn the_index_finds_a_wall_at_the_edge_of_the_tolerance() {
        let length = length_squared(ACROSS).sqrt();
        let across = scaled(ACROSS, 1.0 / length);
        let axis = cross(across, Z);
        let axis = scaled(axis, 1.0 / length_squared(axis).sqrt());
        let at = |point: [f64; 3]| Wall {
            point,
            axis,
            radius: 1.0,
        };
        let (here, there) = (at([0.0; 3]), at(scaled(across, 9.9999e-7)));
        assert!(here.is(&there) && there.is(&here));
        assert_eq!(WallIndex::new([there]).on(&here).count(), 1);
        assert_eq!(WallIndex::new([here]).on(&there).count(), 1);
    }

    #[test]
    fn the_index_finds_what_trying_every_wall_finds() {
        let mut found = 0;
        let walls: Vec<Wall> = (0..300u32)
            .map(|i| {
                let t = f64::from(i);
                let v = [
                    (t * 1.7).det_sin(),
                    (t * 2.3).det_cos(),
                    (t * 0.9).det_sin(),
                ];
                Wall {
                    point: [t % 17.0 * 9.0, t % 11.0 * 13.0, t % 5.0 * 21.0],
                    axis: scaled(v, 1.0 / length_squared(v).sqrt()),
                    radius: 1.0 + t % 3.0,
                }
            })
            .collect();
        let index = WallIndex::new(walls.iter().copied());
        for w in &walls {
            for lean in [0.0, 1.0e-3, 1.4e-3, 2.0e-3] {
                let side = quarter_radials(w.axis, 1.0)[1];
                let v = add(w.axis, scaled(side, lean));
                let face = Wall {
                    point: add(w.point, scaled(w.axis, 40.0)),
                    axis: scaled(v, 1.0 / length_squared(v).sqrt()),
                    radius: w.radius,
                };
                let mut got: Vec<usize> = index.on(&face).collect();
                got.sort_unstable();
                let every: Vec<usize> = (0..walls.len()).filter(|i| walls[*i].is(&face)).collect();
                assert_eq!(got, every, "{w:?} leaning {lean}");
                found += got.len();
            }
        }
        assert!(found >= 900, "{found}");
    }

    #[test]
    fn phases_rise_with_the_turn_for_a_right_hand_and_stay_together_across_the_seam() {
        let hatch = |axis: [f64; 3], start: f64, turns: f64| {
            let w = Wall {
                axis,
                ..wall(0.0, 0.0, 2.0)
            };
            let mut hatch = HelixHatch::new(w, false, [start, start + 9.0], 0.5, turns).unwrap();
            // measured from x
            (hatch.radial, hatch.tangent) = ([1.0, 0.0, 0.0], cross(axis, [1.0, 0.0, 0.0]));
            hatch
        };
        let at = |turn: f64, h: f64| {
            let a = std::f64::consts::TAU * turn;
            [2.0 * a.det_cos(), 2.0 * a.det_sin(), h]
        };
        // from height 1 in steps of 0.5: a quarter turn anticlockwise seen from +z takes a quarter
        // of `turns` off the phase, so the stroke through a point rises there for a right hand (3)
        // and falls for a left hand (-3); a step up adds 2
        for turns in [3.0, -3.0] {
            let corners = [at(0.0, 1.0), at(0.25, 1.0), at(0.0, 2.0)];
            let got = hatch(Z, 1.0, turns).phases(corners).unwrap();
            let want = [0.0, -turns / 4.0, 2.0];
            assert!(
                got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-12),
                "{turns}: {got:?}"
            );
        }
        // the hand does not depend on which way the axis points: about -z, heights measured down
        // from -1, every phase is the negative of the one about +z, so the strokes (whole
        // numbers) are the same helices
        let corners = [at(0.1, 1.3), at(0.35, 1.1), at(-0.2, 2.4)];
        let up = hatch(Z, 1.0, 3.0).phases(corners).unwrap();
        let down = hatch([0.0, 0.0, -1.0], -1.0, 3.0).phases(corners).unwrap();
        assert!(
            up.iter().zip(down).all(|(u, d)| (u + d).abs() < 1e-12),
            "{up:?} {down:?}"
        );
        // a triangle across the half turn: the corners keep together, not a whole turn apart
        let seam = [at(0.49, 1.0), at(0.51, 1.0), at(0.5, 1.5)];
        let seam = hatch(Z, 1.0, 1.0).phases(seam).unwrap();
        assert!(
            (seam[1] - seam[0] + 0.02).abs() < 1e-9 && (seam[2] - seam[0] - 0.99).abs() < 1e-9,
            "{seam:?}"
        );
        // corners remembered from the last triangle give the phases of ones worked out
        let mut kept = hatch(Z, 1.0, 1.0);
        for [a, b, c] in facets(7, 3.0, false) {
            let fresh = hatch(Z, 1.0, 1.0).phases([a, b, c]);
            assert_eq!(kept.phases([a, b, c]), fresh);
        }
        // a corner on the axis or a number not finite: none
        assert!(
            kept.phases([[0.0; 3], at(0.0, 1.0), at(0.1, 1.0)])
                .is_none()
        );
        assert!(
            kept.phases([at(0.0, f64::NAN), at(0.0, 1.0), at(0.1, 1.0)])
                .is_none()
        );
    }

    /// One stroke a facet and turn, not one a triangle, and their length is the helix's: on `n`
    /// flat facets of a wall of radius 2, a turn is `2 n · 2 sin(π/n)` round and the lead up.
    #[test]
    fn strokes_are_whole_across_a_flat_facet_and_as_long_as_the_helix() {
        for (inside, turns) in [(false, 1.0), (true, 1.0), (false, -1.0), (false, 3.0)] {
            let mut hatch =
                HelixHatch::new(wall(0.0, 0.0, 2.0), inside, [1.0, 9.0], 0.5, turns).unwrap();
            let mut out = Vec::new();
            for t in facets(32, 10.0, inside) {
                hatch.draw(t, &mut out);
            }
            // 8 mm of strokes half a millimetre apart: the pattern rises 0.5 · turns a turn, so
            // each of the |turns| strokes winds 16 / |turns| times: 16 turns in all, of 32 facets
            let round = 32.0 * 4.0 * (std::f64::consts::PI / 32.0).det_sin();
            let lead = 0.5 * turns;
            let want = 16.0 / turns.abs() * turns.abs() * (round * round + lead * lead).sqrt();
            assert!(
                (length(&out) - want).abs() < 1e-6 * want,
                "{} for {want}",
                length(&out)
            );
            // 16 turns of 32 facets, and at most one more part of a facet at each stroke's ends
            let most = 512 + 2 * turns.abs() as usize;
            assert!(
                (512..=most).contains(&out.len()),
                "{turns}: {} strokes",
                out.len()
            );
            for [a, b] in &out {
                assert!(a[2] >= 1.0 - 1e-9 && a[2] <= 9.0 + 1e-9);
                let turn = a[0] * b[1] - a[1] * b[0];
                assert_eq!(turn * (b[2] - a[2]) > 0.0, turns > 0.0);
            }
            // facing the other way: nothing
            let mut none = Vec::new();
            for t in facets(32, 10.0, !inside) {
                hatch.draw(t, &mut none);
            }
            assert!(none.is_empty());
        }
    }

    /// A wall in one facet row over a very long thread gets every stroke of it.
    #[test]
    fn a_long_wall_gets_every_stroke() {
        let mut hatch =
            HelixHatch::new(wall(0.0, 0.0, 2.0), false, [0.0, 1000.0], 0.5, 1.0).unwrap();
        let mut out = Vec::new();
        for t in facets(16, 1000.0, false) {
            hatch.draw(t, &mut out);
        }
        assert!(
            (2000 * 16..=2000 * 16 + 2).contains(&out.len()),
            "{}",
            out.len()
        );
    }

    #[test]
    fn numbers_that_make_no_hatch_are_refused() {
        let w = wall(0.0, 0.0, 2.0);
        let ok = |w: Wall, span: [f64; 2], spacing: f64, turns: f64| {
            HelixHatch::new(w, false, span, spacing, turns).is_some()
        };
        assert!(ok(w, [0.0, 1.0], 0.5, 1.0));
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(!ok(wall(bad, 0.0, 2.0), [0.0, 1.0], 0.5, 1.0));
            assert!(!ok(
                Wall {
                    axis: [bad, 0.0, 0.0],
                    ..w
                },
                [0.0, 1.0],
                0.5,
                1.0
            ));
            assert!(!ok(w, [bad, 1.0], 0.5, 1.0) && !ok(w, [0.0, bad], 0.5, 1.0));
            assert!(!ok(w, [0.0, 1.0], bad, 1.0) && !ok(w, [0.0, 1.0], 0.5, bad));
        }
        assert!(!ok(w, [1.0, 1.0], 0.5, 1.0) && !ok(w, [0.0, 1.0], 0.0, 1.0));
        assert!(!ok(
            Wall {
                axis: [0.0; 3],
                ..w
            },
            [0.0, 1.0],
            0.5,
            1.0
        ));
        assert!(!ok(w, [0.0, 1.0], 1e-12, 1.0), "too many strokes");
        // corners on the axis or not finite: no strokes, no panic
        let mut hatch = HelixHatch::new(w, false, [0.0, 1.0], 0.5, 1.0).unwrap();
        let mut out = Vec::new();
        hatch.draw([[0.0; 3]; 3], &mut out);
        hatch.draw(
            [[f64::NAN, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 1.0]],
            &mut out,
        );
        hatch.draw(
            [[f64::INFINITY, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 1.0]],
            &mut out,
        );
        assert!(out.is_empty());
    }

    /// Two walls of one mesh and a face on no wall: each hatch draws on its own wall only, two on
    /// one wall both draw, each face is asked about once, and the limit holds.
    #[test]
    fn a_mesh_is_hatched_wall_by_wall() {
        let mut mesh = Mesh::default();
        for (face, x) in [(0, 0.0), (1, 10.0), (2, 20.0)] {
            for tri in facets(12, 3.0, false) {
                let first = u32::try_from(mesh.positions.len()).unwrap();
                mesh.positions
                    .extend(tri.map(|[px, y, z]| cad_values::Vec3::from([px + x, y, z])));
                mesh.push_triangle([first, first + 1, first + 2], face);
            }
        }
        let hatches = || {
            [(0.0, 1.0), (10.0, 1.0), (10.0, -1.0)].map(|(x, turns)| {
                HelixHatch::new(wall(x, 0.0, 2.0), false, [0.0, 3.0], 0.5, turns).unwrap()
            })
        };
        let mut asked = Vec::new();
        let mut draw = |most: usize| {
            let on = |face: u32| {
                asked.push(face);
                (face < 2).then(|| wall(f64::from(face) * 10.0, 0.0, 2.0))
            };
            hatch_mesh(&mesh, &mut hatches(), on, most)
        };
        let all = draw(usize::MAX);
        // (the last one may still miss its facet's second half)
        let some = draw(7);
        assert_eq!((some.len(), &some[..6]), (7, &all[..6]));
        assert!(draw(0).is_empty());
        assert_eq!(asked[..3], [0, 1, 2]);
        let near = |x: f64| {
            let own = all.iter().filter(|[a, _]| (a[0] - x).abs() < 3.0);
            length(&own.copied().collect::<Vec<_>>())
        };
        assert!(near(0.0) > 60.0, "{}", near(0.0));
        assert!((near(10.0) - 2.0 * near(0.0)).abs() < 1e-9);
        assert_eq!(near(20.0), 0.0);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
