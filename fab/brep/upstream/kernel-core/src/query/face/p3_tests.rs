
    use super::*;
    use crate::curve::line::BoundedLineOptions;
    use crate::intersect::point_class::ClassObjectKind;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::nurbs::srf_basic::Surface as NurbSurface;
    use crate::primitive::api_trim_ops::trim_surface_with_3d_curves;
    use crate::surface::plane::Plane;
    use crate::topology::face::p4::{find_vertex_sector, FindVertexSectorArgs, VertexSector};
    use crate::topology::{
        Edge, Edgeuse, EdgeuseOwner, Face, Faceuse, FaceuseId, Loop, Loopuse, LoopuseId,
        LoopuseStart, Vertex, VertexId, Vertexuse, VertexuseId, VertexuseOwner,
    };

    /// A unit-square planar face over `[0, 1]^2` (lifted to `z`) with UV trim lines.
    fn square(b: &mut Brep, z: f64) -> FaceId {
        let s = b.add_shell().unwrap();
        let o = Point3::new(0.0, 0.0, z);
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let plane = Plane::new(o, Vec3::X, Vec3::Y, Vec2::new(1.0, 1.0), &dom);
        let f = b
            .add_face_record(Face {
                surface: Some(Surface::from(plane)),
                faceuse: Some(FaceuseId::from_index(0)),
                uv_domain: dom,
                tolerance: 1e-6,
                ..Face::new(s)
            })
            .unwrap();
        let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        for &(x, y) in &corners {
            b.add_vertex_record(Vertex {
                point: Point3::new(x, y, z),
                tolerance: 1e-6,
                ..Vertex::default()
            })
            .unwrap();
        }
        b.add_faceuse_record(Faceuse {
            shell: Some(s),
            face: Some(f),
            mate: None,
            orientation: OrientType::Same,
            loopuses: vec![LoopuseId::from_index(0)],
            ..Faceuse::default()
        })
        .unwrap();
        b.add_loopuse_record(Loopuse {
            faceuse: Some(FaceuseId::from_index(0)),
            loop_: Some(LoopId::from_index(0)),
            mate: None,
            start: LoopuseStart::Edgeuse(Some(EdgeuseId::from_index(0))),
            ..Loopuse::default()
        })
        .unwrap();
        b.add_loop_record(Loop {
            face: f,
            edges: Vec::new(),
            loopuse: Some(LoopuseId::from_index(0)),
        })
        .unwrap();
        for i in 0..4u32 {
            let (x0, y0) = corners[i as usize];
            let (x1, y1) = corners[((i + 1) % 4) as usize];
            let unit = Extent1d::from_min_max(0.0, 1.0);
            let line = |a: Point3, c: Point3, dim: u64| {
                Curve::from(Line::bounded(
                    a,
                    c - a,
                    &unit,
                    &BoundedLineOptions {
                        dim,
                        ..BoundedLineOptions::default()
                    },
                ))
            };
            b.add_edge_record(Edge {
                vertices: [VertexId::from_index(i), VertexId::from_index((i + 1) % 4)],
                edgeuses: vec![EdgeuseId::from_index(i)],
                interval: Extent1d::from_min_max(0.0, 1.0),
                tolerance: 1e-6,
                curve: Some(line(Point3::new(x0, y0, z), Point3::new(x1, y1, z), 3)),
            })
            .unwrap();
            b.add_edgeuse_record(Edgeuse {
                edge: Some(EdgeId::from_index(i)),
                owner: EdgeuseOwner::Loopuse(Some(LoopuseId::from_index(0))),
                ccw: Some(EdgeuseId::from_index((i + 1) % 4)),
                cw: Some(EdgeuseId::from_index((i + 3) % 4)),
                vertexuse: Some(VertexuseId::from_index(i)),
                orientation: OrientType::Same,
                uv_trim_curve: Some(line(Point3::new(x0, y0, 0.0), Point3::new(x1, y1, 0.0), 2)),
                ..Edgeuse::default()
            })
            .unwrap();
            b.add_vertexuse_record(Vertexuse {
                vertex: Some(VertexId::from_index(i)),
                owner: VertexuseOwner::Edgeuse(Some(EdgeuseId::from_index(i))),
                ..Vertexuse::default()
            })
            .unwrap();
        }
        f
    }

    #[test]
    fn tight_box_of_a_plane_face_is_its_edges_box() {
        let k = Kernel::default();
        let mut b = Brep::new();
        let f = square(&mut b, 2.0);
        let bx = calculate_tight_bounding_box(&k, &b, f).unwrap();
        assert_eq!(bx.min(), Point3::new(0.0, 0.0, 2.0));
        assert_eq!(bx.max(), Point3::new(1.0, 1.0, 2.0));
    }

    /// A bicubic height field over `[-20, 20]^2` (eight uniform spans each way, control
    /// points at their Greville abscissae, so its parameters are `x` and `y`). Control
    /// point `(5, 5)` has height 9, whose basis function is 2/3 at its middle; control
    /// point `(0, 0)` has height `corner`, nonzero on `[-20, -15)` each way only.
    fn crowned_height_field(corner: f64) -> Surface {
        let n = 11;
        // Unique knots -20, -15, ..., 20 with end multiplicity 4 (cubic).
        let mut knots = vec![-20.0; 4];
        knots.extend((1..8).map(|k| -20.0 + 5.0 * f64::from(k)));
        knots.extend([20.0; 4]);
        let greville: Vec<f64> = (0..n)
            .map(|i| (knots[i + 1] + knots[i + 2] + knots[i + 3]) / 3.0)
            .collect();
        let net: Vec<Vec<CPoint>> = (0..n)
            .map(|i| {
                (0..n)
                    .map(|j| {
                        let z = match (i, j) {
                            (5, 5) => 9.0,
                            (0, 0) => corner,
                            _ => 0.0,
                        };
                        CPoint::new(greville[i], greville[j], z, NOW)
                    })
                    .collect()
            })
            .collect();
        let nurb = NurbSurface::new(net, 3, 3, knots.clone(), knots).unwrap();
        Surface::from(BSplineSurface::from_nurb(nurb, false))
    }

    /// The tight box of the crowned height field trimmed to the square `[-10, 10]^2` (its
    /// loop is four lines on `z = 0`).
    fn crowned_trimmed_face_box(corner: f64) -> Extent3d {
        let (k, b, f) = crowned_trimmed_face(corner);
        calculate_tight_bounding_box(&k, &b, f).unwrap()
    }

    /// The kernel, B-rep and face of [`crowned_trimmed_face_box`].
    fn crowned_trimmed_face(corner: f64) -> (Kernel, Brep, FaceId) {
        let mut k = Kernel::default();
        let interval = Extent1d::from_min_max(0.0, 1.0);
        let corners = [(-10.0, -10.0), (10.0, -10.0), (10.0, 10.0), (-10.0, 10.0)];
        let curves = (0..4)
            .map(|i| {
                let (x0, y0) = corners[i];
                let (x1, y1) = corners[(i + 1) % 4];
                Curve::from(
                    Line::create_line_segment(
                        3,
                        Point3::new(x0, y0, 0.0),
                        Point3::new(x1, y1, 0.0),
                        Some(&interval),
                    )
                    .unwrap(),
                )
            })
            .collect();
        let b = trim_surface_with_3d_curves(&mut k, crowned_height_field(corner), &[4], curves)
            .unwrap();
        let faces = crate::topology::brep::p1::faces(&b, None).unwrap();
        assert_eq!(faces.len(), 1);
        (k, b, faces[0])
    }

    /// WR-588 (#1799): the trimmed face rises to 4 at its middle, where its surface's
    /// global maximum (50 at the corner outside the trim) is not inside the face.
    #[test]
    fn tight_box_finds_a_trimmed_faces_peak_when_the_surface_peaks_outside() {
        let bx = crowned_trimmed_face_box(50.0);
        assert!((bx.max().z - 4.0).abs() <= 1e-9, "z max {}", bx.max().z);
        assert!((bx.min().z - 0.0).abs() <= 1e-9, "z min {}", bx.min().z);
        assert!((bx.min().x + 10.0).abs() <= 1e-9 && (bx.max().x - 10.0).abs() <= 1e-9);
        assert!((bx.min().y + 10.0).abs() <= 1e-9 && (bx.max().y - 10.0).abs() <= 1e-9);
    }

    /// A face on `surface` over `dom` made by `MakeFaceWithCurves` from one UV loop through
    /// `corners` (counter-clockwise), each side a line.
    fn face_from_uv_polygon(
        k: &mut Kernel,
        surface: Surface,
        dom: &Extent2d,
        corners: &[(f64, f64)],
    ) -> (Brep, FaceId) {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::topology::brep::p2::ArenaNotifyState;
        use crate::topology::brep::p7::{make_face_with_curves, FaceCurvesInput};
        use crate::topology::brep_cache::{arena_identity, CacheObject};
        let at = |(u, v): (f64, f64)| Point3::new(u, v, 0.0);
        let n = corners.len();
        let uv = (0..n)
            .map(|i| {
                Curve::from(
                    BSplineCurve::create_line_segment(2, at(corners[i]), at(corners[(i + 1) % n]))
                        .unwrap(),
                )
            })
            .collect();
        let input = FaceCurvesInput {
            loops: vec![n],
            curves_3d: None,
            uv_curves: Some(uv),
            orientations: vec![OrientType::Same; n],
            loop_points: Vec::new(),
        };
        let mut b = Brep::new_with_infinite_region().unwrap();
        let region = b.infinite_region();
        let made = {
            let mut state = ArenaNotifyState::new(&b);
            let this_face = |face| arena_identity(CacheObject::Face(face));
            let mut env = state.env(None);
            make_face_with_curves(
                k,
                &mut b,
                region,
                input,
                surface,
                dom,
                OrientType::Same,
                None,
                &this_face,
                &mut env,
            )
            .unwrap()
        };
        (b, made.face.unwrap())
    }

    /// The height field `z = t(u) g(v)` over the unit square (`x = u`, `y = v`) of #16356's
    /// tests: a tent `t` (degree 1, 0 at u = 0 and 1, 1 at the C0 knot u = 1/2) and a quintic
    /// `g` with control values `g`, trimmed to the polygon `corners` (counter-clockwise).
    /// Returns the box top of the face.
    fn ridge_face_top(g: [f64; 6], corners: &[(f64, f64)]) -> f64 {
        let tent = [0.0, 1.0, 0.0];
        let net: Vec<Vec<CPoint>> = (0..3)
            .map(|i| {
                (0..6)
                    .map(|j| {
                        let (x, y) = (0.5 * f64::from(i as u8), f64::from(j as u8) / 5.0);
                        CPoint::new(x, y, tent[i] * g[j], NOW)
                    })
                    .collect()
            })
            .collect();
        let knots_u = vec![0.0, 0.0, 0.5, 1.0, 1.0];
        let knots_v = vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
        let nurb = NurbSurface::new(net, 1, 5, knots_u, knots_v).unwrap();
        let surface = Surface::from(BSplineSurface::from_nurb(nurb, false));
        let mut k = Kernel::default();
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let (b, f) = face_from_uv_polygon(&mut k, surface, &dom, corners);
        calculate_tight_bounding_box(&k, &b, f).unwrap().max().z
    }

    /// #37200: a face that touches a plane along slanted trims is boxed to that plane. Over the
    /// triangle with barycentric coordinates `a, b, c` the height field is
    /// `27 (27 a b c)^2`: 27 at the triangle's centre, where `a b c` is greatest (1/27), and zero
    /// with its slope along every side, never below. Its control points pass the plane in
    /// every cell on a side, so the search reaches its cell limit, and the cells it had left
    /// counted with bounds far below the plane.
    #[test]
    fn a_face_that_touches_a_plane_along_slanted_trims_is_boxed_to_it() {
        const N: usize = 6;
        // Polynomials in u and v, `[i][j]` the factor of `u^i v^j`.
        type Poly = [[f64; N + 1]; N + 1];
        let corners = [(0.1, 0.1), (0.9, 0.2), (0.4, 0.9)];
        let times = |a: &Poly, b: &Poly| {
            let mut out: Poly = [[0.0; N + 1]; N + 1];
            for (i, j, k, l) in
                (0..=N)
                    .flat_map(|i| (0..=N).map(move |j| (i, j)))
                    .flat_map(|(i, j)| {
                        (0..=N - i).flat_map(move |k| (0..=N - j).map(move |l| (i, j, k, l)))
                    })
            {
                out[i + k][j + l] += a[i][j] * b[k][l];
            }
            out
        };
        let mut root: Poly = [[0.0; N + 1]; N + 1];
        root[0][0] = 27.0;
        for i in 0..3 {
            let ((x0, y0), (x1, y1), (x2, y2)) =
                (corners[i], corners[(i + 1) % 3], corners[(i + 2) % 3]);
            // zero along the side from corner 0 to corner 1, one at corner 2
            let at = |x: f64, y: f64| (x1 - x0) * (y - y0) - (y1 - y0) * (x - x0);
            let mut side: Poly = [[0.0; N + 1]; N + 1];
            side[0][0] = at(0.0, 0.0) / at(x2, y2);
            side[1][0] = -(y1 - y0) / at(x2, y2);
            side[0][1] = (x1 - x0) / at(x2, y2);
            root = times(&root, &side);
        }
        let height = times(&root, &root);
        // Bernstein's coefficients of `u^a` over degree N are `C(i, a) / C(N, a)`.
        let choose = |n: usize, k: usize| {
            (0..k).fold(1.0, |c, t| c * (n as f64 - t as f64) / (t as f64 + 1.0))
        };
        let net: Vec<Vec<CPoint>> = (0..=N)
            .map(|i| {
                (0..=N)
                    .map(|j| {
                        let mut z = 0.0;
                        for (a, row) in height.iter().enumerate() {
                            for (b, c) in row.iter().enumerate() {
                                z += c * choose(i, a) / choose(N, a) * choose(j, b) / choose(N, b);
                            }
                        }
                        let (x, y) = (20.0 * i as f64 / N as f64, 20.0 * j as f64 / N as f64);
                        CPoint::new(x, y, 27.0 * z, NOW)
                    })
                    .collect()
            })
            .collect();
        let knots: Vec<f64> = [0.0, 1.0].into_iter().flat_map(|t| [t; N + 1]).collect();
        let nurb = NurbSurface::new(net, N, N, knots.clone(), knots).unwrap();
        let surface = Surface::from(BSplineSurface::from_nurb(nurb, false));
        let mut k = Kernel::default();
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let (b, f) = face_from_uv_polygon(&mut k, surface, &dom, &corners);
        let bx = calculate_tight_bounding_box(&k, &b, f).unwrap();
        // The search ends within the zone tolerance.
        let tol = zone_tol3d(&k, b.face(f).unwrap().tolerance);
        assert!(tol <= 1e-4, "the face's tolerance {tol}");
        assert!(
            bx.min().z <= 1e-9 && bx.min().z >= -tol - 1e-6,
            "z min {}",
            bx.min().z
        );
        assert!((bx.max().z - 27.0).abs() <= 1e-6, "z max {}", bx.max().z);
    }

    /// #16356's ridge: `g` rises to 1.2791354208441552 at v = 0.20863 (exact in rationals),
    /// dips and rises to 1.45 near v = 0.89.
    const RIDGE: [f64; 6] = [0.2, 2.8, 0.2, 0.2, 2.2, 1.2];

    /// #16356: a cell set aside as monotone (4.) leaves its rising side to the cell beyond
    /// it, which may have been set aside rising toward the same side. On [`RIDGE`] the face is
    /// the square `[0.05, 0.95]^2` with a notch from its top side down to (0.5, 0.62) that
    /// takes the higher peak out, so its own highest point is the lower one, inside it: its
    /// edges reach only 1.0214. Both cells beside the ridge rise toward it in u and their
    /// greatest is in the notch, so both were set aside and the box ended at the edges'.
    /// Mirrored in v (the notch from the bottom side), the ridge outside the face is searched
    /// from its other end, and its points there, up to 1.45, must not count.
    #[test]
    fn tight_box_finds_a_peak_on_a_ridge_between_two_monotone_cells() {
        let peak = 1.279_135_420_844_155;
        // (the bottom or top side has a vertex on the ridge, so that no edge crosses the crease)
        let notched_top = [
            (0.05, 0.05),
            (0.5, 0.05),
            (0.95, 0.05),
            (0.95, 0.95),
            (0.75, 0.95),
            (0.5, 0.62),
            (0.25, 0.95),
            (0.05, 0.95),
        ];
        let mut mirrored = RIDGE;
        mirrored.reverse();
        let notched_bottom = [
            (0.05, 0.05),
            (0.25, 0.05),
            (0.5, 0.38),
            (0.75, 0.05),
            (0.95, 0.05),
            (0.95, 0.95),
            (0.5, 0.95),
            (0.05, 0.95),
        ];
        for (g, corners) in [(RIDGE, &notched_top), (mirrored, &notched_bottom)] {
            let top = ridge_face_top(g, corners);
            // (a piece is set aside within EFF_ZERO_SQRT of `best`, as a cell is)
            assert!(
                top >= peak - EFF_ZERO_SQRT,
                "{g:?}: box top {top} below the face's peak {peak}"
            );
            assert!(
                top <= peak + EFF_ZERO_SQRT,
                "{g:?}: box top {top} above the face's peak {peak}"
            );
        }
    }

    /// #16356: the face of [`RIDGE`] cut to `v >= 0.45` below the notch holds the ridge only
    /// from v = 0.45 (0.979) down through its dip and up to the notch's tip at v = 0.62
    /// (1.0212): its highest point is on the notch's side, 1.0213745651426607 (exact in
    /// rationals) at a quarter of the way up it, which its fitted edge takes to 1.02137397.
    /// The ridge rises on in the notch to 1.45, outside the face: searched, it adds nothing,
    /// and the box is the edges' as before.
    #[test]
    fn a_ridge_that_rises_on_outside_the_face_adds_nothing() {
        let corners = [
            (0.05, 0.45),
            (0.5, 0.45),
            (0.95, 0.45),
            (0.95, 0.95),
            (0.75, 0.95),
            (0.5, 0.62),
            (0.25, 0.95),
            (0.05, 0.95),
        ];
        let top = ridge_face_top(RIDGE, &corners);
        let side = 1.021_374_565_142_660_7;
        // (its fitted edge holds the side to within 1e-6; the trims' boxes clear the ridge in
        // the notch, so no piece of it counts)
        assert!(
            top >= side - 1e-6,
            "box top {top} below the notch's side {side}"
        );
        assert!(
            top <= side + EFF_ZERO_SQRT,
            "box top {top} above the notch's side {side}"
        );
    }

    /// #16356: four cells set aside round a corner, each rising toward the next one's side
    /// across it (left to right below, then up, then right to left above, then down), pass
    /// their highest points on round the corner and back: only the corner holds them. The
    /// crowned face peaks at 4 there, at the middle of its square; the four cells are its
    /// quarters, and the corner counts. Rising away from the sides instead (each toward the
    /// outside), the cells hold their own points and nothing is searched.
    #[test]
    fn cells_that_pass_their_sides_round_a_corner_hold_it() {
        let (k, b, f) = crowned_trimmed_face(0.0);
        let surface = b.face(f).unwrap().surface.clone().unwrap();
        let mut lb: LazyBrep<'_> = (&b).into();
        let up = Vec3::new(0.0, 0.0, 1.0);
        let limits = SearchLimits {
            max_depth: FACE_EXTREME_MAX_DEPTH,
            max_cells: FACE_EXTREME_MAX_CELLS,
        };
        let quarter = |u0: f64, v0: f64| Extent2d::from_bounds(u0, v0, u0 + 10.0, v0 + 10.0);
        let rise = |along_v: bool, up: bool| vec![Rise { along_v, up }];
        let set_aside = |cells: Vec<(Extent2d, Vec<Rise>)>| SetAside {
            cells,
            trims: None,
            knots_u: &[],
            knots_v: &[],
            wrap_u: None,
            wrap_v: None,
        };
        let round = set_aside(vec![
            (quarter(-10.0, -10.0), rise(false, true)),
            (quarter(0.0, -10.0), rise(true, true)),
            (quarter(0.0, 0.0), rise(false, false)),
            (quarter(-10.0, 0.0), rise(true, false)),
        ]);
        let top =
            hold_set_aside_sides(&k, &mut lb, f, &surface, 1e-6, up, 0.0, limits, &round).unwrap();
        assert!((top - 4.0).abs() <= 1e-9, "z max {top}");
        let outward = set_aside(vec![
            (quarter(-10.0, -10.0), rise(false, false)),
            (quarter(0.0, -10.0), rise(false, true)),
            (quarter(0.0, 0.0), rise(true, true)),
            (quarter(-10.0, 0.0), rise(true, true)),
        ]);
        let top = hold_set_aside_sides(&k, &mut lb, f, &surface, 1e-6, up, 0.0, limits, &outward)
            .unwrap();
        assert_eq!(top, 0.0);
    }

    /// A rational single-span patch (degree 2 in u, 1 in v) of the quarter cylinder of
    /// radius 1 about the z axis (z = v): control points `(1, 0)`, `(mid_x, mid_y)`, `(0, 1)`
    /// along u with weights `[1, sqrt(2)/2, 1]` (homogeneous `(w x, w y, w z, w)`).
    fn quarter_cylinder_patch(mid_x: f64, mid_y: f64) -> Surface {
        let w = [1.0, std::f64::consts::FRAC_1_SQRT_2, 1.0];
        let xy = [(1.0, 0.0), (mid_x, mid_y), (0.0, 1.0)];
        let net: Vec<Vec<CPoint>> = (0..3)
            .map(|i| {
                let (x, y) = xy[i];
                [0.0, 1.0]
                    .iter()
                    .map(|&z| CPoint::new(x * w[i], y * w[i], z * w[i], w[i]))
                    .collect()
            })
            .collect();
        let u = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let v = vec![0.0, 0.0, 1.0, 1.0];
        let nurb = NurbSurface::new(net, 2, 1, u, v).unwrap();
        Surface::from(BSplineSurface::from_nurb(nurb, false))
    }

    /// The cylinder's rational patch is monotone along its axis (`S . z = v` rises over
    /// the whole cell), so [`cell_rises`] settles a cell there.
    #[test]
    fn rational_cylinder_patch_is_monotone_along_its_axis() {
        let k = Kernel::default();
        let patch = quarter_cylinder_patch(1.0, 1.0);
        let cell = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        assert!(!cell_rises(&k, &patch, &cell, Vec3::new(0.0, 0.0, 1.0))
            .unwrap()
            .is_empty());
    }

    /// With the middle control point raised to `(2, 2)`, `S . x` rises then falls along u
    /// (control values 1, 2, 0): no cell of it is settled by [`cell_rises`].
    #[test]
    fn rational_patch_with_raised_middle_is_not_monotone_along_x() {
        let k = Kernel::default();
        let patch = quarter_cylinder_patch(2.0, 2.0);
        let cell = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        assert!(cell_rises(&k, &patch, &cell, Vec3::new(1.0, 0.0, 0.0))
            .unwrap()
            .is_empty());
    }

    /// The face of the offset by `0.5` of [`quarter_cylinder_patch`] (an offset surface: a
    /// cylinder of radius 1.5 about the z axis over angles 0 to 90 degrees and z 0 to 1)
    /// trimmed to angles 20 to 70 degrees and z 0.25 to 0.75: two lines along the axis and
    /// two arcs of radius 1.5.
    fn offset_cylinder_face() -> (Kernel, Brep, FaceId) {
        use crate::curve::arc::ArcDefinition;
        use crate::curve::ellipse::Ellipse;
        use crate::surface::offset_surface::OffsetSurface;
        let mut k = Kernel::default();
        let r = 1.5;
        let (a0, a1) = (20.0_f64.to_radians(), 70.0_f64.to_radians());
        let (z0, z1) = (0.25, 0.75);
        let at = |a: f64, z: f64| Point3::new(r * det::cos(a), r * det::sin(a), z);
        let interval = Extent1d::from_min_max(0.0, 1.0);
        let line = |p: Point3, q: Point3| {
            Curve::from(Line::create_line_segment(3, p, q, Some(&interval)).unwrap())
        };
        // (an arc from angle `from` to `to` at height `z`, turning about -z when it runs back)
        let arc = |k: &Kernel, z: f64, from: f64, to: f64| {
            let def = ArcDefinition {
                centre: Point3::new(0.0, 0.0, z),
                axis: Vec3::new(0.0, 0.0, if to > from { 1.0 } else { -1.0 }),
                reference: Vec3::new(det::cos(from), det::sin(from), 0.0),
                radius: r,
                start: 0.0,
                end: (to - from).abs(),
            };
            Curve::from(Ellipse::arc(k, &def).unwrap())
        };
        let curves = vec![
            arc(&k, z0, a0, a1),
            line(at(a1, z0), at(a1, z1)),
            arc(&k, z1, a1, a0),
            line(at(a0, z1), at(a0, z0)),
        ];
        let base = quarter_cylinder_patch(1.0, 1.0);
        let surface = Surface::from(OffsetSurface::new(&k, 0.5, base, true, 0).unwrap());
        let b = trim_surface_with_3d_curves(&mut k, surface, &[4], curves).unwrap();
        let faces = crate::topology::brep::p1::faces(&b, None).unwrap();
        assert_eq!(faces.len(), 1);
        (k, b, faces[0])
    }

    /// #21660: an offset face's tight box is its own, in closed form: `x = 1.5 cos a` falls
    /// and `y = 1.5 sin a` rises with the angle `a` over the face's 20 to 70 degrees, so x
    /// spans `[1.5 cos 70, 1.5 cos 20]`, y `[1.5 sin 20, 1.5 sin 70]` and z the trim's
    /// `[0.25, 0.75]`. Its surface runs on past the trim to x and y 1.5, which is not the
    /// face's: an offset surface has no subpatch whose control points bound a cell.
    #[test]
    fn an_offset_faces_tight_box_is_its_trims_not_its_surfaces() {
        let (k, b, f) = offset_cylinder_face();
        let bx = calculate_tight_bounding_box(&k, &b, f).unwrap();
        let (a0, a1) = (20.0_f64.to_radians(), 70.0_f64.to_radians());
        let want_min = Point3::new(1.5 * det::cos(a1), 1.5 * det::sin(a0), 0.25);
        let want_max = Point3::new(1.5 * det::cos(a0), 1.5 * det::sin(a1), 0.75);
        let (lo, hi) = (bx.min(), bx.max());
        for (got, want) in [
            (lo.x, want_min.x),
            (lo.y, want_min.y),
            (lo.z, want_min.z),
            (hi.x, want_max.x),
            (hi.y, want_max.y),
            (hi.z, want_max.z),
        ] {
            assert!(
                (got - want).abs() <= 1e-9,
                "box {lo:?} {hi:?}, want {want_min:?} {want_max:?}"
            );
        }
    }

    /// #21660: a cell at the search's limits counts with its own bound, not with the
    /// solver's value. Along `(x + y) / sqrt 2` the offset face rises to its radius 1.5 at
    /// 45 degrees; a solve that finds only 1.2 there (a value the surface takes, which bounds
    /// nothing) and limits of no division leave the first cell, the box of the face's trims,
    /// at the limits, which then counts with the enclosure of its definition over that box:
    /// that bound exactly, and at least the face's 1.5.
    #[test]
    fn a_cell_at_the_limits_counts_with_its_bound_not_the_solvers_value() {
        let (k, b, f) = offset_cylinder_face();
        let face = b.face(f).unwrap();
        let surface = face.surface.clone().unwrap();
        let domain = face.uv_domain;
        let mut lb: LazyBrep<'_> = (&b).into();
        let mut short = |_: &mut LazyBrep<'_>, _: &Surface, _: &Extent2d, _: Vec3| {
            Ok(CellDirectedMax {
                top: 1.2,
                in_face: false,
                found: true,
                face_top: -crate::math::BIG_DOUBLE,
                outside: false,
            })
        };
        let dir = Vec3::new(1.0, 1.0, 0.0) * std::f64::consts::FRAC_1_SQRT_2;
        let got = face_directed_max_with(
            &k,
            &mut lb,
            f,
            &surface,
            &domain,
            1e-6,
            dir,
            0.0,
            SearchLimits {
                max_depth: 0,
                max_cells: 0,
            },
            &mut short,
        )
        .unwrap();
        let trims = crate::query::contact::trim_boxes(&k, &b, f)
            .unwrap()
            .unwrap();
        let probe = Point2::new(
            0.5 * (domain.min().x + domain.max().x),
            0.5 * (domain.min().y + domain.max().y),
        );
        let net = NetSurface::of_exact(&k, &surface, &[probe])
            .unwrap()
            .unwrap();
        let bound = net_cell(&net, &trims_domain(&trims, &domain), dir)
            .unwrap()
            .unwrap()
            .top;
        assert!(got == bound && got >= 1.5, "got {got}, bound {bound}");
    }

    /// #21660: the enclosure of the offset cylinder's definition holds the surface over a
    /// cell, and its first partials decide monotony. Over an eighth of the face's trim box in
    /// u, x (`1.5 cos a`) falls with the angle and z (`v`) rises: both monotone, z bounded
    /// from its greatest 0.75 by at most the offset's distance 0.5 (the enclosure of the
    /// normal is not the normal: it is first order in the cell). Over the whole box `(x + y) / sqrt 2` peaks at 45
    /// degrees, inside it: not monotone, and bounded by at least 1.5.
    #[test]
    fn the_offsets_enclosure_bounds_a_cell_and_decides_its_monotony() {
        let (k, b, f) = offset_cylinder_face();
        let face = b.face(f).unwrap();
        let surface = face.surface.clone().unwrap();
        let domain = face.uv_domain;
        let trims = crate::query::contact::trim_boxes(&k, &b, f)
            .unwrap()
            .unwrap();
        let whole = trims_domain(&trims, &domain);
        let (u0, u1) = (whole.min().x, whole.max().x);
        let (um, du) = (0.5 * (u0 + u1), (u1 - u0) / 16.0);
        let cell = Extent2d::from_bounds(um - du, 0.25, um + du, 0.75);
        let probe = Point2::new(
            0.5 * (domain.min().x + domain.max().x),
            0.5 * (domain.min().y + domain.max().y),
        );
        let net = NetSurface::of_exact(&k, &surface, &[probe])
            .unwrap()
            .unwrap();
        let on = |cell: &Extent2d, dir: Vec3| net_cell(&net, cell, dir).unwrap().unwrap();
        let corner = surface
            .evaluate_point(&k, Point2::new(um - du, 0.25))
            .unwrap();
        let x = on(&cell, Vec3::new(1.0, 0.0, 0.0));
        assert!(x.monotone && x.top >= corner.x, "{x:?} {corner:?}");
        let z = on(&cell, Vec3::new(0.0, 0.0, 1.0));
        assert!(z.monotone && z.top >= 0.75 && z.top <= 1.25, "{z:?}");
        let diagonal = on(
            &whole,
            Vec3::new(1.0, 1.0, 0.0) * std::f64::consts::FRAC_1_SQRT_2,
        );
        assert!(!diagonal.monotone && diagonal.top >= 1.5, "{diagonal:?}");
    }

    /// #21660: a cell no trim curve's box meets is wholly outside the face when its middle
    /// is; one inside the face, or one a trim crosses, is not.
    #[test]
    fn a_cell_the_trims_do_not_meet_is_outside_when_its_middle_is() {
        let (k, b, f) = offset_cylinder_face();
        let trims = crate::query::contact::trim_boxes(&k, &b, f)
            .unwrap()
            .unwrap();
        let u_lo = trims.iter().map(|t| t[0]).fold(f64::INFINITY, f64::min);
        let u_hi = trims.iter().map(|t| t[1]).fold(f64::NEG_INFINITY, f64::max);
        let domain = b.face(f).unwrap().uv_domain;
        let mut lb: LazyBrep<'_> = (&b).into();
        let mut outside =
            |cell: Extent2d| cell_outside_face(&k, &mut lb, f, &trims, &cell, 1e-6).unwrap();
        // below the trims in u (angles under 20 degrees), the whole height
        let (d0, d1) = (domain.min(), domain.max());
        assert!(u_lo > d0.x);
        assert!(outside(Extent2d::from_bounds(
            d0.x,
            d0.y,
            0.5 * (d0.x + u_lo),
            d1.y
        )));
        // the middle of the face, clear of its trims
        let (um, vm) = (0.5 * (u_lo + u_hi), 0.5);
        let h = 0.01 * (u_hi - u_lo);
        assert!(!outside(Extent2d::from_bounds(
            um - h,
            vm - 0.01,
            um + h,
            vm + 0.01
        )));
        // the whole domain, which the trims cross
        assert!(!outside(domain));
    }

    /// An analytic face (the quarter-cylinder side of a partial cylinder of radius 5 and
    /// height 10, a cone-kind surface whose base is a B-spline) boxes at `[0,5] x [0,5] x
    /// [0,10]`.
    #[test]
    fn tight_box_of_an_analytic_cylinder_face_is_the_same_with_the_search() {
        let mut k = Kernel::default();
        let brep = crate::primitive::api_primitives::create_partial_cylinder(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            5.0,
            10.0,
            0.0,
            90.0,
        )
        .unwrap();
        let faces = crate::topology::brep::p1::faces(&brep, None).unwrap();
        let side = faces
            .into_iter()
            .find(|&f| {
                matches!(
                    brep.face(f).unwrap().surface.as_ref().map(Surface::kind),
                    Some(SurfaceKind::Cone(_))
                )
            })
            .unwrap();
        // Its height is linear in v, so the whole face is monotone along z through the
        // B-spline base of the cone-kind surface (rule 4 of the search).
        let face = brep.face(side).unwrap();
        let surface = face.surface.as_ref().unwrap();
        assert!(
            !cell_rises(&k, surface, &face.uv_domain, Vec3::new(0.0, 0.0, 1.0))
                .unwrap()
                .is_empty()
        );
        let bx = calculate_tight_bounding_box(&k, &brep, side).unwrap();
        let (lo, hi) = (bx.min(), bx.max());
        for (got, want) in [
            (lo.x, 0.0),
            (lo.y, 0.0),
            (lo.z, 0.0),
            (hi.x, 5.0),
            (hi.y, 5.0),
            (hi.z, 10.0),
        ] {
            assert!((got - want).abs() <= 1e-6, "{got} vs {want}");
        }
    }

    /// #16249: a cell left unsolved at the search's limits counts with its subpatch's
    /// control-point hull (plus its rounding), raised into the bound so far, not with the
    /// solve's `-BIG_DOUBLE`, which threw away the box of the edges (z 0) and every cell
    /// before it. Every cell here is unsolved (a solve that fails, whose error is
    /// ignored) and the crown is no cell's monotone, so the cell holding the peak reaches
    /// the cell limit, the depth limit, or both. The face rises to 4 at its middle; its
    /// whole net's hull is 9.
    #[test]
    fn unsolved_cell_at_the_search_limits_keeps_a_bound_on_the_face() {
        let (k, b, f) = crowned_trimmed_face(0.0);
        let face = b.face(f).unwrap();
        let surface = face.surface.clone().unwrap();
        let domain = face.uv_domain;
        let mut lb: LazyBrep<'_> = (&b).into();
        let mut unsolved = |_: &mut LazyBrep<'_>, _: &Surface, _: &Extent2d, _: Vec3| {
            Ok(CellDirectedMax {
                top: -crate::math::BIG_DOUBLE,
                in_face: false,
                found: false,
                face_top: -crate::math::BIG_DOUBLE,
                outside: false,
            })
        };
        let up = Vec3::new(0.0, 0.0, 1.0);
        for (max_depth, max_cells) in [(16, 0), (0, 4096), (2, 4096), (2, 3)] {
            let limits = SearchLimits {
                max_depth,
                max_cells,
            };
            let top = face_directed_max_with(
                &k,
                &mut lb,
                f,
                &surface,
                &domain,
                1e-6,
                up,
                0.0,
                limits,
                &mut unsolved,
            )
            .unwrap();
            assert!(
                (4.0..=9.0 + 1e-9).contains(&top),
                "depth {max_depth}, cells {max_cells}: z max {top}"
            );
        }
    }

    /// #13753: a solve's value is no bound on its cell. Every solve here finds a point at
    /// z = 0 on the face's boundary (the edges' value, not inside the face), as the solve
    /// over the Mixed chamfer face did: a cell is set aside only on its control points, so
    /// the cell holding the crown's peak (4) is divided to the search's limits and counts
    /// there with its hull (at most the whole net's, 9), not with the solve's 0, which set
    /// every cell aside at once.
    #[test]
    fn a_solve_that_misses_the_peak_does_not_set_its_cell_aside() {
        let (k, b, f) = crowned_trimmed_face(0.0);
        let face = b.face(f).unwrap();
        let surface = face.surface.clone().unwrap();
        let domain = face.uv_domain;
        let mut lb: LazyBrep<'_> = (&b).into();
        let mut missed = |_: &mut LazyBrep<'_>, _: &Surface, _: &Extent2d, _: Vec3| {
            Ok(CellDirectedMax {
                top: 0.0,
                in_face: false,
                found: true,
                face_top: -crate::math::BIG_DOUBLE,
                outside: false,
            })
        };
        let up = Vec3::new(0.0, 0.0, 1.0);
        for (max_depth, max_cells) in [(16, 4096), (2, 4096), (16, 3)] {
            let limits = SearchLimits {
                max_depth,
                max_cells,
            };
            let top = face_directed_max_with(
                &k,
                &mut lb,
                f,
                &surface,
                &domain,
                1e-6,
                up,
                0.0,
                limits,
                &mut missed,
            )
            .unwrap();
            assert!(
                (4.0..=9.0 + 1e-9).contains(&top),
                "depth {max_depth}, cells {max_cells}: z max {top}"
            );
        }
    }

    /// #13753: the search asks for cancellation at every cell, as a face's search can now
    /// divide to its cell limit. The token is cancelled by the third solve, inside the
    /// search of one direction: the search stops there with the cancellation.
    #[test]
    fn a_cancelled_search_stops_at_its_next_cell() {
        let (mut k, b, f) = crowned_trimmed_face(0.0);
        let token = crate::kernel::CancelToken::new();
        k.set_cancel_token(token.clone());
        let face = b.face(f).unwrap();
        let surface = face.surface.clone().unwrap();
        let domain = face.uv_domain;
        let mut lb: LazyBrep<'_> = (&b).into();
        let mut solves = 0;
        let mut cancelling = |_: &mut LazyBrep<'_>, _: &Surface, _: &Extent2d, _: Vec3| {
            solves += 1;
            if solves == 3 {
                token.cancel();
            }
            Ok(CellDirectedMax {
                top: 0.0,
                in_face: false,
                found: true,
                face_top: -crate::math::BIG_DOUBLE,
                outside: false,
            })
        };
        let limits = SearchLimits {
            max_depth: FACE_EXTREME_MAX_DEPTH,
            max_cells: FACE_EXTREME_MAX_CELLS,
        };
        let got = face_directed_max_with(
            &k,
            &mut lb,
            f,
            &surface,
            &domain,
            1e-6,
            Vec3::new(0.0, 0.0, 1.0),
            0.0,
            limits,
            &mut cancelling,
        );
        assert!(matches!(got, Err(SolidError::Cancelled { .. })), "{got:?}");
    }

    /// A tube closed in v, built as a loft's side face is: u runs along four sections (a
    /// cubic whose control magnitudes are `1, 1.1, 1.05, 0.9` over `[0, 1]`), v around the
    /// closed loop of an ellipse of semi-axes 1 and 0.6 (nine control points, degree 2,
    /// weights `1` and `1/sqrt 2`, knots `0,0,0,1,1,2,2,3,3,4,4,4`; `v = 0` and `v = 4`
    /// meet). Its greatest x is 1.052 at `u = 0.354`, a ridge inside the face at `v` near
    /// 1, past the face's ends at 1: no edge of it holds that value.
    fn closed_tube_with_a_bulge() -> Surface {
        let scale = [1.0, 1.1, 1.05, 0.9];
        let w = 1.0 / 2.0_f64.sqrt();
        let loop_xy = [
            (0.0, 0.6),
            (1.0, 0.6),
            (1.0, 0.0),
            (1.0, -0.6),
            (0.0, -0.6),
            (-1.0, -0.6),
            (-1.0, 0.0),
            (-1.0, 0.6),
            (0.0, 0.6),
        ];
        let weights = [1.0, w, 1.0, w, 1.0, w, 1.0, w, 1.0];
        let net: Vec<Vec<CPoint>> = (0..4)
            .map(|i| {
                loop_xy
                    .iter()
                    .zip(weights)
                    .map(|(&(x, y), weight)| {
                        CPoint::weighted(
                            Vec3::new(scale[i] * x, scale[i] * y, 10.0 * i as f64),
                            weight,
                        )
                    })
                    .collect()
            })
            .collect();
        let u = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let v = vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 4.0];
        let nurb = NurbSurface::new(net, 3, 2, u, v).unwrap();
        Surface::from(BSplineSurface::from_nurb(nurb, false))
    }

    /// The kernel, B-rep and face over [`closed_tube_with_a_bulge`]'s whole domain
    /// (`[0, 1]` by `[0, 4]`), with no edges: the box it starts from is none at all.
    fn closed_tube_face() -> (Kernel, Brep, FaceId) {
        let mut b = Brep::new();
        let s = b.add_shell().unwrap();
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 4.0);
        let f = b
            .add_face_record(Face {
                surface: Some(closed_tube_with_a_bulge()),
                faceuse: None,
                uv_domain: domain,
                tolerance: 1e-6,
                ..Face::new(s)
            })
            .unwrap();
        (Kernel::default(), b, f)
    }

    /// #23004: a face closed in a way is decided on its cells' control points, as one open
    /// both ways is. The whole-domain solve of the loft's side face found 38, its greatest
    /// edge, and missed the ridge at 40.1244: the fork set the cell aside on that value and
    /// boxed the face to 38. Here the solve reports the value 1 the ends hold and misses the
    /// ridge; the cells' hulls bound the face, and the box holds every point of it.
    #[test]
    fn a_closed_faces_ridge_is_boxed_although_the_solve_misses_it() {
        let (k, b, f) = closed_tube_face();
        let face = b.face(f).unwrap();
        let surface = face.surface.clone().unwrap();
        let domain = face.uv_domain;
        let mut sampled = 0.0_f64;
        for i in 0..=100 {
            let u = domain.min().x + 0.01 * (domain.max().x - domain.min().x) * f64::from(i);
            for j in 0..=100 {
                let v = domain.min().y + 0.01 * (domain.max().y - domain.min().y) * f64::from(j);
                let mut eval = SurfaceEval::with_uv(&k, Some(&surface), u, v);
                let p = eval_pos(&mut eval).unwrap();
                sampled = sampled.max(p.x);
            }
        }
        let mut lb: LazyBrep<'_> = (&b).into();
        let mut missed = |_: &mut LazyBrep<'_>, _: &Surface, _: &Extent2d, _: Vec3| {
            Ok(CellDirectedMax {
                top: 1.0,
                in_face: false,
                found: true,
                face_top: -crate::math::BIG_DOUBLE,
                outside: false,
            })
        };
        let top = face_directed_max_with(
            &k,
            &mut lb,
            f,
            &surface,
            &domain,
            1e-6,
            Vec3::new(1.0, 0.0, 0.0),
            1.0,
            SearchLimits {
                max_depth: FACE_EXTREME_MAX_DEPTH,
                max_cells: FACE_EXTREME_MAX_CELLS,
            },
            &mut missed,
        )
        .unwrap();
        assert!(
            top >= sampled,
            "x max {top} is below the face's own {sampled}"
        );
        assert!(top <= 1.1, "x max {top} is above the control points' 1.1");
    }
    /// The rounding of a subpatch's hull is a small finite bound for the crown, and none
    /// when it overflows (a rational net with coordinates near `1e100` and weights `1e-300`
    /// and 1): an unsolved cell then counts with the surface's loose box, not the hull.
    #[test]
    fn sub_patch_rounding_overflow_falls_back_to_the_loose_box() {
        let crown = crowned_height_field(0.0);
        let SurfaceKind::BSpline(bs) = crown.kind() else {
            panic!("the crown is a B-spline");
        };
        let r = sub_patch_rounding(bs).unwrap();
        assert!(r > 0.0 && r < 1e-11, "rounding {r}");

        let w = [[1e-300, 1.0], [1.0, 1.0]];
        let net: Vec<Vec<CPoint>> = (0..2)
            .map(|i| {
                (0..2)
                    .map(|j| {
                        let (x, y) = ([0.0, 1e100][i], [0.0, 1e100][j]);
                        CPoint::new(x * w[i][j], y * w[i][j], 1e100 * w[i][j], w[i][j])
                    })
                    .collect()
            })
            .collect();
        let knots = vec![0.0, 0.0, 1.0, 1.0];
        let nurb = NurbSurface::new(net, 1, 1, knots.clone(), knots).unwrap();
        let wild = Surface::from(BSplineSurface::from_nurb(nurb, false));
        let SurfaceKind::BSpline(wild_bs) = wild.kind() else {
            panic!("a B-spline");
        };
        assert!(sub_patch_rounding(wild_bs).is_none());
        let (k, b, f) = crowned_trimmed_face(0.0);
        let lb: LazyBrep<'_> = (&b).into();
        let cell = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        // the cell then counts with the surface's loose box over it, which holds the
        // patch's highest control value 1e100, not with the hull 1 alone
        let top = unsolved_cell_top(&k, &lb, f, &wild, &cell, Some(1.0), Vec3::Z).unwrap();
        assert!(top >= 1e100, "loose top {top}");
    }

    /// A procedural blend's base is its net, which lies within the definition's certified
    /// bound of the surface its evaluation answers from: a cell bounded by the net's hull
    /// is raised by that bound as well as by the hull's rounding.
    #[test]
    fn a_procedural_blends_hull_is_raised_by_its_nets_bound() {
        use crate::surface::procedural_blend::{BlendDefinitionInput, ProceduralBlend};
        let square = |z: f64| {
            BSplineSurface::create_bilinear_surface(
                Point3::new(0.0, 0.0, z),
                Point3::new(10.0, 0.0, z),
                Point3::new(0.0, 10.0, z),
                Point3::new(10.0, 10.0, z),
            )
            .unwrap()
        };
        let line = || {
            BSplineCurve::create_line_segment(
                3,
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
            )
            .unwrap()
        };
        let (s0, s1) = (Surface::from(square(0.0)), Surface::from(square(1.0)));
        let (leader, seed0, seed1) = (line(), line(), line());
        let bound = 1e-3;
        let input = BlendDefinitionInput {
            supports: [&s0, &s1],
            sides: [1.0, 1.0],
            offsets: [2.0, 2.0],
            law: None,
            order: 1,
            thumbweight: 0.0,
            leader: &leader,
            seeds: [&seed0, &seed1],
            bound,
            chamfer: None,
        };
        let k0 = Kernel::default();
        let pb = ProceduralBlend::create(&k0, &square(0.5), &input, |_, w| w < 1.0).unwrap();
        let rounding = sub_patch_rounding(pb.net()).unwrap();
        let blend = Surface::from(pb);
        let (k, b, f) = crowned_trimmed_face(0.0);
        let lb: LazyBrep<'_> = (&b).into();
        let cell = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let top = unsolved_cell_top(&k, &lb, f, &blend, &cell, Some(0.5), Vec3::Z).unwrap();
        assert!(top >= 0.5 + rounding + bound, "top {top}");

        // The same enclosure decides whether a cell can skip its solve. Its hull
        // alone is below all three starting values, but the certificate and the
        // extraction rounding keep the first two cells eligible for an exact solve.
        for (best, expected_calls) in [
            (0.5 + bound / 2.0, 1),
            (0.5 + bound + rounding / 2.0, 1),
            (0.5 + 2.0 * bound, 0),
        ] {
            let mut lb: LazyBrep<'_> = (&b).into();
            let mut calls = 0;
            let got = face_directed_max_with(
                &k,
                &mut lb,
                f,
                &blend,
                &cell,
                0.0,
                Vec3::Z,
                best,
                SearchLimits {
                    max_depth: 0,
                    max_cells: 0,
                },
                &mut |_, _, _, _| {
                    calls += 1;
                    Ok(CellDirectedMax {
                        top: best,
                        in_face: true,
                        found: true,
                        face_top: best,
                        outside: false,
                    })
                },
            )
            .unwrap();
            assert_eq!(got, best);
            assert_eq!(calls, expected_calls, "starting bound {best}");
        }
    }

    /// The surface's global maximum lies inside the trim (no peak outside): the face's
    /// extreme 4, as upstream's global solve gives it.
    #[test]
    fn tight_box_with_the_peak_inside_the_trim_agrees_with_upstream() {
        let bx = crowned_trimmed_face_box(0.0);
        assert!((bx.max().z - 4.0).abs() <= 1e-9, "z max {}", bx.max().z);
    }

    /// WR-660's swept cap: a cell past its surface's domain (by one ulp, or by more) has
    /// the surface's points over its intersection with that domain, and the subpatch over
    /// that intersection decides it; a cell clear of the domain has no subpatch, and nor
    /// has a cell past the domain of a surface that evaluates out of bounds.
    #[test]
    fn a_cell_past_its_surfaces_domain_is_decided_on_the_part_inside_it() {
        let k = Kernel::default();
        let surface = crowned_height_field(0.0);
        // One ulp below u = -20, and 3 past v = 20; u = -5 is a knot, so no snapping.
        let cell = Extent2d::from_bounds(f64::next_down(-20.0), -20.0, -5.0, 23.0);
        let patch = cell_patch(&k, &surface, &cell)
            .unwrap()
            .expect("a subpatch");
        let d = patch.natural_uv_domain();
        assert_eq!(
            [d.min().x, d.min().y, d.max().x, d.max().y].map(f64::to_bits),
            [-20.0_f64, -20.0, -5.0, 20.0].map(f64::to_bits)
        );
        let clear = Extent2d::from_bounds(21.0, -20.0, 22.0, 20.0);
        assert!(cell_patch(&k, &surface, &clear).unwrap().is_none());
        // Evaluating out of bounds, the surface extrapolates past its domain: the
        // subpatch over the intersection does not hold those points, so it decides nothing.
        let SurfaceKind::BSpline(bs) = surface.kind() else {
            panic!("a B-spline");
        };
        bs.set_out_of_bounds_enabled_in_place(true);
        assert!(cell_patch(&k, &surface, &cell).unwrap().is_none());
        let inside = Extent2d::from_bounds(-20.0, -20.0, -5.0, 20.0);
        assert!(cell_patch(&k, &surface, &inside).unwrap().is_some());
    }

    /// A face made over a UV domain far smaller than the tolerance has no vertex and no
    /// edge. Its box is the control-point hull of the surface's subpatch over that domain:
    /// finite, holding the face's points, and as small as the patch. The search would have
    /// taken the empty box of its edges as its bounds and returned them as points, +-1e20 on
    /// every axis.
    #[test]
    fn tight_box_of_a_face_without_edges_is_its_surfaces_box() {
        edgeless_face_box_holds_its_surface(&crowned_height_field(0.0));
    }

    /// (#17685) An edgeless face whose surface has an infinite or a NaN control point, or
    /// an infinite weight, has no finite bound to name: the box is the typed refusal ("has
    /// no finite bound"), as `edgeless_face_bodies_fail_check_brep_level_2` rules for its
    /// "nan net" case. Main returned Ok with the empty box's inverted bounds (+-1e20) for
    /// the infinite one, and a NaN one passed the loose box's min and max to a box of the
    /// other control points.
    #[test]
    fn edgeless_face_on_a_non_finite_net_is_refused() {
        use crate::topology::brep::p2::ArenaNotifyState;
        use crate::topology::brep::p8::{create_face_from_surface, FaceBuildEnv};
        // An infinite or NaN z, then an infinite weight (the rest of that net weighted 1).
        for (bad, weight) in [
            (f64::INFINITY, false),
            (f64::NAN, false),
            (f64::INFINITY, true),
        ] {
            let knots = vec![0.0, 0.0, 1.0, 1.0];
            let mut net = vec![
                vec![
                    CPoint::new(0.0, 0.0, 0.0, NOW),
                    CPoint::new(0.0, 1.0, 0.0, NOW),
                ],
                vec![
                    CPoint::new(1.0, 0.0, 0.0, NOW),
                    CPoint::new(1.0, 1.0, 0.0, NOW),
                ],
            ];
            let good = NurbSurface::new(net.clone(), 1, 1, knots.clone(), knots.clone()).unwrap();
            if weight {
                for row in &mut net {
                    for c in row.iter_mut() {
                        *c = CPoint::new(c.x, c.y, c.z, 1.0);
                    }
                }
                net[1][1] = CPoint::new(1.0, 1.0, 0.0, bad);
            } else {
                net[1][1] = CPoint::new(1.0, 1.0, bad, NOW);
            }
            let nurb = NurbSurface::new(net, 1, 1, knots.clone(), knots).unwrap();
            let mut k = Kernel::default();
            let mut b = crate::topology::brep::p3::new_brep(
                &mut k,
                crate::geom::tol::USE_DEFAULT,
                crate::geom::tol::USE_DEFAULT,
            )
            .unwrap();
            let domain = Extent2d::from_bounds(0.5, 0.5, 0.500_001, 0.500_001);
            let f = {
                let mut state = ArenaNotifyState::new(&b);
                let mut env = state.env(None);
                let mut marks = crate::topology::topology_traverser::Marks::default();
                let this_face = |f: FaceId| loopuse::notify_ref(EntityRef::Face(f));
                let mut fenv = FaceBuildEnv {
                    env: &mut env,
                    marks: &mut marks,
                    this_face: &this_face,
                };
                let surface = Surface::from(BSplineSurface::from_nurb(good, false));
                create_face_from_surface(&mut k, &mut b, Some(surface), &domain, &mut fenv).unwrap()
            };
            assert!(face_edges(&b, f).unwrap().is_empty(), "no edges");
            // made on the finite patch (a non-finite one is refused when its face is made),
            // then given the non-finite one over the same domain
            b.face_mut(f).unwrap().surface =
                Some(Surface::from(BSplineSurface::from_nurb(nurb, false)));
            let got = calculate_tight_bounding_box(&k, &b, f);
            assert!(
                matches!(&got, Err(SolidError::InvalidInput { reason, .. })
                    if reason.contains("has no finite bound")),
                "{bad} (weight {weight}): {got:?}"
            );
        }
    }

    /// (#17685) `query.brep` gen0128: a biquadratic patch whose u = 0 row of control
    /// points lies on the z axis, so that side of the face is a curve that runs up the
    /// axis, stops and turns back down. The face is highest there, at the peak of that
    /// curve, 0.4367128727741329 (exact rational arithmetic on the net, to 6e-22). The
    /// search counts only points inside the face; the side's extreme comes from its
    /// edge's tight box, which ended at 0.43534 before the curve's tight box took the
    /// points where z stops changing. The box holds the peak to within 4 ulp and no more
    /// than rounding above it.
    #[test]
    fn tight_box_holds_a_face_side_that_turns_back() {
        use crate::topology::brep::p2::ArenaNotifyState;
        use crate::topology::brep::p8::{create_face_from_surface, FaceBuildEnv};
        let rows: [[[f64; 3]; 5]; 3] = [
            [
                [0.0, 0.0, 0.336_409_316_230_782_1],
                [0.0, 0.0, 0.448_428_932_357_200_6],
                [0.0, 0.0, 0.412_240_069_159_368_5],
                [0.0, 0.0, -0.128_554_999_916_893],
                [0.0, 0.0, -0.388_250_346_477_554_63],
            ],
            [
                [1.0, 0.0, -0.464_284_290_957_214],
                [1.0, 1.0, 0.263_688_656_688_936_7],
                [1.0, 2.0, 0.294_186_553_657_282_3],
                [1.0, 3.0, -0.419_737_902_943_591_15],
                [1.0, 4.0, 0.065_511_759_192_359_3],
            ],
            [
                [2.0, 0.0, 0.056_174_992_418_487_78],
                [2.0, 1.0, -0.497_924_535_172_539_54],
                [2.0, 2.0, 0.161_691_281_757_247_23],
                [2.0, 3.0, 0.341_229_374_113_694_9],
                [2.0, 4.0, -0.463_918_657_057_931],
            ],
        ];
        let net: Vec<Vec<CPoint>> = rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|p| CPoint::new(p[0], p[1], p[2], NOW))
                    .collect()
            })
            .collect();
        let knots_v = vec![
            0.0,
            0.0,
            0.0,
            0.324_471_410_413_183_8,
            0.897_412_383_425_158_5,
            1.0,
            1.0,
            1.0,
        ];
        let nurb =
            NurbSurface::new(net, 2, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0], knots_v).unwrap();
        let surface = Surface::from(BSplineSurface::from_nurb(nurb, false));
        let mut k = Kernel::default();
        let mut b = crate::topology::brep::p3::new_brep(
            &mut k,
            crate::geom::tol::USE_DEFAULT,
            crate::geom::tol::USE_DEFAULT,
        )
        .unwrap();
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let f = {
            let mut state = ArenaNotifyState::new(&b);
            let mut env = state.env(None);
            let mut marks = crate::topology::topology_traverser::Marks::default();
            let this_face = |f: FaceId| loopuse::notify_ref(EntityRef::Face(f));
            let mut fenv = FaceBuildEnv {
                env: &mut env,
                marks: &mut marks,
                this_face: &this_face,
            };
            create_face_from_surface(&mut k, &mut b, Some(surface), &domain, &mut fenv).unwrap()
        };
        let top = calculate_tight_bounding_box(&k, &b, f).unwrap().max().z;
        let (peak_lo, peak_hi) = (0.436_712_872_774_132_9, 0.436_712_872_774_132_95);
        // The side is the curve at a parameter where z changes by at most its rounding
        // from the peak: within 4 ulp of the exact interval, on both sides.
        assert!(
            top >= peak_lo - 4.0 * f64::EPSILON * peak_lo,
            "box top {top} below the peak {peak_lo}"
        );
        assert!(
            top <= peak_hi + 4.0 * f64::EPSILON,
            "box top {top} above the peak"
        );
    }

    /// The same for a plane, which the box's planar early return used to leave empty.
    #[test]
    fn tight_box_of_a_planar_face_without_edges_is_its_planes_box() {
        let plane = Plane::from_normal(Vec3::new(0.0, 0.0, 2.0), Vec3::new(0.0, 0.0, 1.0));
        edgeless_face_box_holds_its_surface(&Surface::from(plane));
    }

    /// A plane evaluates analytically (`O + u su X + v sv Y`), not through its bilinear
    /// base: its edgeless box holds the analytic points over the domain, the four corners
    /// and points between them, and stays within a few roundings of their box (a plane at
    /// z 2, so z is 2 to rounding).
    #[test]
    fn edgeless_plane_box_holds_its_analytic_points() {
        let plane = Plane::new(
            Point3::new(3.0, -7.0, 2.0),
            Vec3::new(0.6, 0.8, 0.0),
            Vec3::new(-0.8, 0.6, 0.0),
            Vec2::new(1.7, 0.3),
            &Extent2d::from_bounds(-50.0, -50.0, 50.0, 50.0),
        );
        let domain = Extent2d::from_bounds(-11.3, 4.1, 23.9, 17.7);
        let bx = plane_evaluation_box(&plane, &domain).expect("finite");
        let (lo, hi) = (bx.min(), bx.max());
        let mut exact_lo = Point3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut exact_hi = -exact_lo;
        for i in 0..=20 {
            for j in 0..=20 {
                let uv = domain.evaluate(f64::from(i) / 20.0, f64::from(j) / 20.0);
                let p = plane.evaluate_point(uv);
                assert!(
                    p.x >= lo.x && p.y >= lo.y && p.z >= lo.z,
                    "{p:?} below {lo:?}"
                );
                assert!(
                    p.x <= hi.x && p.y <= hi.y && p.z <= hi.z,
                    "{p:?} above {hi:?}"
                );
                exact_lo = Point3::new(
                    exact_lo.x.min(p.x),
                    exact_lo.y.min(p.y),
                    exact_lo.z.min(p.z),
                );
                exact_hi = Point3::new(
                    exact_hi.x.max(p.x),
                    exact_hi.y.max(p.y),
                    exact_hi.z.max(p.z),
                );
            }
        }
        for (a, b) in [(lo, exact_lo), (exact_hi, hi)] {
            let gap = b - a;
            assert!(
                gap.x <= 1e-12 && gap.y <= 1e-12 && gap.z <= 1e-14,
                "widened by {gap:?}"
            );
        }
        // past the analytic domain the plane clamps, so the box ends where the clamp does
        let past = plane_evaluation_box(&plane, &Extent2d::from_bounds(40.0, 40.0, 90.0, 90.0));
        let inside = plane_evaluation_box(&plane, &Extent2d::from_bounds(40.0, 40.0, 50.0, 50.0));
        assert_eq!(past, inside);
    }

    /// A face whose edges have no curves gives no edge box, so the search's premise (the
    /// edges hold the face's extremes) fails as for a face without edges: the box is the
    /// surface's over the face's domain, holding the crown's peak and its trim corners.
    #[test]
    fn tight_box_of_a_face_whose_edges_have_no_curves_is_its_surfaces_box() {
        let (k, mut b, f) = crowned_trimmed_face(0.0);
        let edges = face_edges(&b, f).unwrap();
        assert!(!edges.is_empty());
        for e in edges {
            b.edge_mut(e).unwrap().curve = None;
        }
        let bx = calculate_tight_bounding_box(&k, &b, f).unwrap();
        let (lo, hi) = (bx.min(), bx.max());
        let surface = crowned_height_field(0.0);
        let domain = b.face(f).unwrap().uv_domain;
        for (s, t) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (0.5, 0.5)] {
            let p = surface.evaluate_point(&k, domain.evaluate(s, t)).unwrap();
            assert!(
                p.x >= lo.x
                    && p.y >= lo.y
                    && p.z >= lo.z
                    && p.x <= hi.x
                    && p.y <= hi.y
                    && p.z <= hi.z,
                "{p:?} outside {lo:?} .. {hi:?}"
            );
        }
        assert!(hi.z >= 4.0, "the crown's peak: z max {}", hi.z);
        assert!(
            lo.x.is_finite() && hi.x.is_finite() && hi.x - lo.x < 1e3,
            "{lo:?} .. {hi:?}"
        );
    }

    fn edgeless_face_box_holds_its_surface(surface: &Surface) {
        use crate::topology::brep::p2::ArenaNotifyState;
        use crate::topology::brep::p8::{create_face_from_surface, FaceBuildEnv};
        let mut k = Kernel::default();
        let mut b = crate::topology::brep::p3::new_brep(
            &mut k,
            crate::geom::tol::USE_DEFAULT,
            crate::geom::tol::USE_DEFAULT,
        )
        .unwrap();
        let domain = Extent2d::from_bounds(0.5, 0.5, 0.500_001, 0.500_001);
        let f = {
            let mut state = ArenaNotifyState::new(&b);
            let mut env = state.env(None);
            let mut marks = crate::topology::topology_traverser::Marks::default();
            let this_face = |f: FaceId| loopuse::notify_ref(EntityRef::Face(f));
            let mut fenv = FaceBuildEnv {
                env: &mut env,
                marks: &mut marks,
                this_face: &this_face,
            };
            create_face_from_surface(&mut k, &mut b, Some(surface.clone()), &domain, &mut fenv)
                .unwrap()
        };
        assert!(face_edges(&b, f).unwrap().is_empty(), "no edges");
        let bx = calculate_tight_bounding_box(&k, &b, f).unwrap();
        let (lo, hi) = (bx.min(), bx.max());
        // the surface's points over the domain (its corners and middle) lie in the box,
        // which is no wider than the patch (1e-6 across in x and y, the crown's slope there
        // is below 1, and the hull's rounding is far below that)
        for (s, t) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (0.5, 0.5)] {
            let p = surface.evaluate_point(&k, domain.evaluate(s, t)).unwrap();
            assert!(
                p.x >= lo.x
                    && p.y >= lo.y
                    && p.z >= lo.z
                    && p.x <= hi.x
                    && p.y <= hi.y
                    && p.z <= hi.z,
                "{p:?} outside {lo:?} .. {hi:?}"
            );
        }
        let size = hi - lo;
        assert!(
            size.x < 2e-6 && size.y < 2e-6 && size.z < 2e-6,
            "box {lo:?} .. {hi:?}"
        );
    }

    /// The one valid-to-refusal change of the edgeless branch is a face without edge boxes
    /// whose loose box is not finite. A face made over a domain under the tolerance has no
    /// edge, and its body fails `check_brep` at Level 2 on its topology (`SmBrep` test 126),
    /// finite or with a NaN in its net, its domain or its tolerance. Of those NaN cases only
    /// the NaN net reaches the refusal (its box has no finite bound); the domain and
    /// tolerance cases keep a finite hull or loose box.
    #[test]
    fn edgeless_face_bodies_fail_check_brep_level_2() {
        use crate::topology::brep::p2::ArenaNotifyState;
        use crate::topology::brep::p8::{create_face_from_surface, FaceBuildEnv};
        use crate::topology::brep::validation::{check_brep, BrepCheck, CheckLevel};
        let n = 4;
        let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let surface_with = |hole: f64| {
            let net: Vec<Vec<CPoint>> = (0..n)
                .map(|i| {
                    (0..n)
                        .map(|j| {
                            let z = if (i, j) == (1, 2) { hole } else { 0.0 };
                            CPoint::new(
                                f64::from(i as u32) / 3.0,
                                f64::from(j as u32) / 3.0,
                                z,
                                NOW,
                            )
                        })
                        .collect()
                })
                .collect();
            let nurb = NurbSurface::new(net, 3, 3, knots.clone(), knots.clone()).unwrap();
            Surface::from(BSplineSurface::from_nurb(nurb, false))
        };
        // (the face is made on a finite net, which face making requires, and then given the
        // net with the NaN, as a body read from a file can carry it)
        let surface = surface_with(0.25);
        let mut k = Kernel::default();
        let mut b = crate::topology::brep::p3::new_brep(
            &mut k,
            crate::geom::tol::USE_DEFAULT,
            crate::geom::tol::USE_DEFAULT,
        )
        .unwrap();
        let domain = Extent2d::from_bounds(0.5, 0.5, 0.500_001, 0.500_001);
        let f = {
            let mut state = ArenaNotifyState::new(&b);
            let mut env = state.env(None);
            let mut marks = crate::topology::topology_traverser::Marks::default();
            let this_face = |f: FaceId| loopuse::notify_ref(EntityRef::Face(f));
            let mut fenv = FaceBuildEnv {
                env: &mut env,
                marks: &mut marks,
                this_face: &this_face,
            };
            create_face_from_surface(&mut k, &mut b, Some(surface), &domain, &mut fenv).unwrap()
        };
        assert!(face_edges(&b, f).unwrap().is_empty(), "no edges");
        let good = b.clone_standing_for_self().unwrap();
        for variant in ["nan net", "nan domain", "nan tolerance"] {
            let mut b = good.clone_standing_for_self().unwrap();
            match variant {
                "nan net" => b.face_mut(f).unwrap().surface = Some(surface_with(f64::NAN)),
                "nan domain" => {
                    b.face_mut(f).unwrap().uv_domain =
                        Extent2d::from_bounds(0.5, 0.5, f64::NAN, 0.500_001);
                }
                _ => b.face_mut(f).unwrap().tolerance = f64::NAN,
            }
            let r = calculate_tight_bounding_box(&k, &b, f);
            let check = check_brep(&mut k, &mut b, CheckLevel::Level2);
            eprintln!(
                "{variant}: tight box {r:?}; check_brep Level 2 valid {:?} lines {:?}",
                check.as_ref().map(BrepCheck::is_valid),
                check.as_ref().map(BrepCheck::lines)
            );
            // a NaN in the net leaves no finite bound, so the box is the typed refusal; the
            // domain and tolerance cases keep a finite hull or loose box
            if variant == "nan net" {
                assert!(
                    matches!(&r, Err(SolidError::InvalidInput { reason, .. })
                        if reason.contains("has no finite bound")),
                    "{variant}: {r:?}"
                );
            } else {
                assert!(r.is_ok(), "{variant}: {r:?}");
            }
            assert!(!check.unwrap().is_valid(), "{variant} passes Level 2");
        }
        // The edgeless body itself, finite as made, fails Level 2 (its faceuse has no
        // loopuse, `SmBrep` test 126), as on main: the validation is not touched here.
        let mut b = good;
        let check = check_brep(&mut k, &mut b, CheckLevel::Level2).unwrap();
        assert!(!check.is_valid(), "the edgeless body passes Level 2");
    }

    #[test]
    fn sector_classification_into_the_face_is_inside() {
        let k = Kernel::default();
        let mut b = Brep::new();
        let f = square(&mut b, 0.0);
        let curve = Curve::from(Line::from_points(
            Point3::new(0.5, 0.0, 0.0),
            Point3::new(0.5, 0.5, 0.0),
            3,
        ));
        let eu = |orientation| SectorEdgeuse {
            edgeuse: EdgeuseId::from_index(0),
            param: 0.5,
            zone_tol_3d: 1e-6,
            orientation,
        };
        let input = SectorClassifyInput {
            eu1: eu(OrientType::Same),
            eu2: eu(OrientType::Opposite),
            curve: &curve,
            curve_interval: curve.natural_interval(),
            curve_orientation: OrientType::Same,
            curve_zone_tol_3d: 1e-6,
            on_singularity: false,
            singularity_uv: Point2::new(0.0, 0.0),
            uv_space_okay: true,
        };
        // both binormals point into the face along the curve: the "low work" exit
        let r = sector_classify_curve_on(&k, &mut b, f, &input).unwrap();
        assert_eq!(
            r,
            SectorClass {
                inside: true,
                possible_problem: false,
                problem: ClassifyProblem::None,
            }
        );
    }

    // #21178: [`sector_classify_curve_on`]'s loop-containment retry takes the side of a point
    // only once it is more than the intersection tolerance off both of the sector's edges.
    //
    // The face is the unit square on `z = 0` (edges and vertices to 1e-6), and the vertex is its
    // corner (1, 0), between the edge use along the bottom (into the vertex) and the one up the
    // right side (out of it). Each curve is a polyline (degree 1, parametrised by length) that
    // leaves the corner along the bottom edge, 2.5e-5 off it (inside the 4.1e-5 intersection
    // tolerance: 1e-6 for the edge, 4e-5 for the curve, but past the edge's own), over arc length
    // 1e-3 to 2e-2, and then turns square off it, out of the face or into it. Part 1 sees the
    // secants toggle (or runs out of curve), so the retry runs.

    /// The curve's tolerance.
    const CURVE_TOL: f64 = 4e-5;
    /// How far the curve runs off the bottom edge before it turns.
    const OFF: f64 = 2.5e-5;

    /// The polyline through `(x, y)` on `z = 0`, its parameter the arc length.
    fn polyline(points: &[(f64, f64)]) -> Curve {
        let mut knots = vec![0.0, 0.0];
        let mut s = 0.0;
        for w in points.windows(2) {
            s += det::hypot(w[1].0 - w[0].0, w[1].1 - w[0].1);
            knots.push(s);
        }
        knots.push(s);
        let pw = points
            .iter()
            .map(|&(x, y)| CPoint::new(x, y, 0.0, NOW))
            .collect();
        Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(pw, 1, knots).unwrap(),
            3,
            false,
        ))
    }

    /// A curve from the corner (1, 0) along the bottom edge, `side` × 2.5e-5 off it (+1 into the
    /// face), then square off it to `side_after` × 0.1.
    fn hugging(side: f64, side_after: f64) -> Curve {
        polyline(&[
            (1.0, 0.0),
            (0.999, side * OFF),
            (0.98, side * OFF),
            (0.98, side * OFF + side_after * 0.1),
        ])
    }

    /// The square with its vertices' vertex uses listed (`square` leaves them to the edge uses),
    /// trimmed from the plane over `[-1, 2]^2` (the same parameters), so that a point beside the
    /// square drops to its own UV point, not onto the square's edge.
    fn square_with_vertexuses(b: &mut Brep) -> FaceId {
        let f = square(b, 0.0);
        let wide = Extent2d::from_bounds(-1.0, -1.0, 2.0, 2.0);
        b.face_mut(f).unwrap().surface = Some(Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &wide,
        )));
        for i in 0..4 {
            b.vertex_mut(VertexId::from_index(i)).unwrap().vertexuses =
                vec![VertexuseId::from_index(i)];
        }
        f
    }

    /// [`sector_classify_curve_on`] at the corner (1, 0), as `FindVertexSector` asks it.
    fn classify(curve: &Curve) -> SectorClass {
        let k = Kernel::default();
        let mut b = Brep::new();
        let f = square_with_vertexuses(&mut b);
        let input = SectorClassifyInput {
            eu1: SectorEdgeuse {
                edgeuse: EdgeuseId::from_index(1),
                param: 0.0,
                zone_tol_3d: 1e-6,
                orientation: OrientType::Same,
            },
            eu2: SectorEdgeuse {
                edgeuse: EdgeuseId::from_index(0),
                param: 1.0,
                zone_tol_3d: 1e-6,
                orientation: OrientType::Opposite,
            },
            curve,
            curve_interval: curve.natural_interval(),
            curve_orientation: OrientType::Same,
            curve_zone_tol_3d: CURVE_TOL,
            on_singularity: false,
            singularity_uv: Point2::new(0.0, 0.0),
            uv_space_okay: true,
        };
        sector_classify_curve_on(&k, &mut b, f, &input).unwrap()
    }

    /// [`find_vertex_sector`] at the corner (1, 0), the entry booleans' make-edge and the B-rep
    /// make-edge paths use.
    fn vertex_sector(curve: &Curve) -> VertexSector {
        let k = Kernel::default();
        let mut b = Brep::new();
        let f = square_with_vertexuses(&mut b);
        let ivl = curve.natural_interval();
        find_vertex_sector(
            &k,
            &mut b,
            f,
            FindVertexSectorArgs {
                vertex: VertexId::from_index(1),
                curve,
                uv_curve: None,
                param_at_vertex: ivl.min(),
                param_ivl_end: ivl.max(),
                orientation: OrientType::Same,
                zone_tol_3d: CURVE_TOL,
                validate_sector: true,
                uv_space_okay: true,
            },
        )
        .unwrap()
    }

    /// [`sector_classify_curve_on`] at the corner (1, 0) of the square for a curve of the
    /// default tolerance over `interval`, the square's bottom and right
    /// edges, the ones that meet there, on `edges` where given, over their intervals.
    fn classify_at_corner(
        curve: &Curve,
        interval: Extent1d,
        orientation: OrientType,
        edges: Option<[(Curve, Extent1d); 2]>,
    ) -> SectorClass {
        let k = Kernel::default();
        let mut b = Brep::new();
        let f = square_with_vertexuses(&mut b);
        let (mut bottom_param, mut right_param) = (1.0, 0.0);
        if let Some(edges) = edges {
            (bottom_param, right_param) = (edges[0].1.max(), edges[1].1.min());
            for (i, (edge_curve, interval)) in (0..).zip(edges) {
                let edge = eu_edge(&b, EdgeuseId::from_index(i), OP_SECTOR).unwrap();
                let edge = b.edge_mut(edge).unwrap();
                edge.curve = Some(edge_curve);
                edge.interval = interval;
            }
        }
        let input = SectorClassifyInput {
            eu1: SectorEdgeuse {
                edgeuse: EdgeuseId::from_index(1),
                param: right_param,
                zone_tol_3d: 1e-5,
                orientation: OrientType::Same,
            },
            eu2: SectorEdgeuse {
                edgeuse: EdgeuseId::from_index(0),
                param: bottom_param,
                zone_tol_3d: 1e-5,
                orientation: OrientType::Opposite,
            },
            curve,
            curve_interval: interval,
            curve_orientation: orientation,
            curve_zone_tol_3d: 1e-5,
            on_singularity: false,
            singularity_uv: Point2::new(0.0, 0.0),
            uv_space_okay: true,
        };
        sector_classify_curve_on(&k, &mut b, f, &input).unwrap()
    }

    /// #29866: a curve with a corner at the crossing has two directions there, and the span
    /// that counts is the one its interval runs along. The curve goes through the square's
    /// corner (1, 0): one leg runs up and left into the square (3, 4 and 5 long), the other
    /// comes from below left, so that its direction runs up and right, out of the square.
    #[test]
    fn a_curve_that_turns_at_the_crossing_is_classified_by_its_own_span() {
        let (into, away, at) = ((0.7, 0.4), (0.7, -0.4), (1.0, 0.0));
        // (points, whether the leg into the square is the first span)
        for (points, first) in [([away, at, into], false), ([into, at, away], true)] {
            let curve = polyline(&points);
            for (span, inside) in [(first, true), (!first, false)] {
                let (interval, orientation) = if span {
                    (Extent1d::from_raw(0.0, 0.5), OrientType::Opposite)
                } else {
                    (Extent1d::from_raw(0.5, 1.0), OrientType::Same)
                };
                let r = classify_at_corner(&curve, interval, orientation, None);
                assert_eq!(r.inside, inside, "{points:?}, first span: {span}");
            }
        }
    }

    /// The same for an edge that turns at the crossing. The face's corner at (1, 0) opens
    /// 233 degrees, from the second edge, down and right, to the first, which comes along the
    /// bottom; the first edge's curve goes on straight down. Read from there, that edge would
    /// leave the corner straight up, and the curve, at 127 degrees, would lie past it.
    #[test]
    fn an_edge_that_turns_at_the_crossing_bounds_the_sector_by_its_own_span() {
        let first = polyline(&[(0.0, 0.0), (1.0, 0.0), (1.0, -1.0)]);
        let second = polyline(&[(1.0, 0.0), (1.6, -0.8)]);
        let curve = polyline(&[(1.0, 0.0), (0.4, 0.8)]);
        let unit = Extent1d::from_raw(0.0, 1.0);
        let edges = [(first, unit), (second, unit)];
        let r = classify_at_corner(
            &curve,
            curve.natural_interval(),
            OrientType::Same,
            Some(edges),
        );
        assert!(r.inside, "{r:?}");
    }

    /// A curve that runs 2.5e-5 inside the bottom edge and then leaves the face: outside, with no
    /// doubt. Before, the first point past the edge's own tolerance was read inside and certified.
    #[test]
    fn a_curve_within_tolerance_inside_an_edge_that_then_leaves_is_outside() {
        let r = classify(&hugging(1.0, -1.0));
        assert_eq!(
            r,
            SectorClass {
                inside: false,
                possible_problem: false,
                problem: ClassifyProblem::None,
            }
        );
    }

    /// The mirror: 2.5e-5 outside the bottom edge, then into the face: inside, with no doubt.
    #[test]
    fn a_curve_within_tolerance_outside_an_edge_that_then_enters_is_inside() {
        let r = classify(&hugging(-1.0, 1.0));
        assert_eq!(
            r,
            SectorClass {
                inside: true,
                possible_problem: false,
                problem: ClassifyProblem::None,
            }
        );
    }

    /// The same two curves through `FindVertexSector`: no sector for the one that leaves, the
    /// corner's for the one that enters.
    #[test]
    fn find_vertex_sector_takes_the_side_the_curve_leaves_to() {
        let out = vertex_sector(&hugging(1.0, -1.0));
        assert_eq!(out.vertexuse, None, "{out:?}");
        assert!(!out.possible_problem, "{out:?}");
        let into = vertex_sector(&hugging(-1.0, 1.0));
        assert_eq!(into.vertexuse, Some(VertexuseId::from_index(1)), "{into:?}");
        assert!(!into.possible_problem, "{into:?}");
    }

    /// A curve that never parts from the edge (2.5e-5 inside it to its end, 0.1 on): the reading
    /// is still inside, the farthest point's, but it is no proof, and the doubt stands.
    #[test]
    fn a_curve_that_never_parts_from_an_edge_keeps_its_doubt() {
        let r = classify(&polyline(&[(1.0, 0.0), (0.999, OFF), (0.9, OFF)]));
        assert!(r.inside, "{r:?}");
        assert!(r.possible_problem, "{r:?}");
        assert_ne!(r.problem, ClassifyProblem::None, "{r:?}");
    }

    /// The straight-line segment from `a` to `c` on z = 0, a 3D (`dim` 3) or UV (`dim` 2) curve.
    fn segment(a: (f64, f64), c: (f64, f64), dim: u64) -> Curve {
        Curve::from(
            Line::create_line_segment(
                dim,
                Point3::new(a.0, a.1, 0.0),
                Point3::new(c.0, c.1, 0.0),
                None,
            )
            .unwrap(),
        )
    }

    /// The square [-0.5, 0.5]^2 on z = 0 with a sliver notch cut in from its right side to the
    /// vertex (0, 0): its sides run from (0, 0) to (0.5, ±7e-6), 2.8e-5 rad apart, under the
    /// 1e-3 rad of the "too small" rule. One counterclockwise loop of line edges from vertex 0 at
    /// (0, 0), each vertex use listed, tolerances 1e-6.
    fn notched_square(b: &mut Brep) -> FaceId {
        let corners = [
            (0.0, 0.0),
            (0.5, 7e-6),
            (0.5, 0.5),
            (-0.5, 0.5),
            (-0.5, -0.5),
            (0.5, -0.5),
            (0.5, -7e-6),
        ];
        let n = 7u32;
        let s = b.add_shell().unwrap();
        let dom = Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0);
        let plane = Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &dom,
        );
        let f = b
            .add_face_record(Face {
                surface: Some(Surface::from(plane)),
                faceuse: Some(FaceuseId::from_index(0)),
                uv_domain: dom,
                tolerance: 1e-6,
                ..Face::new(s)
            })
            .unwrap();
        for &(x, y) in &corners {
            b.add_vertex_record(Vertex {
                point: Point3::new(x, y, 0.0),
                tolerance: 1e-6,
                ..Vertex::default()
            })
            .unwrap();
        }
        b.add_faceuse_record(Faceuse {
            shell: Some(s),
            face: Some(f),
            mate: None,
            orientation: OrientType::Same,
            loopuses: vec![LoopuseId::from_index(0)],
            ..Faceuse::default()
        })
        .unwrap();
        b.add_loopuse_record(Loopuse {
            faceuse: Some(FaceuseId::from_index(0)),
            loop_: Some(LoopId::from_index(0)),
            mate: None,
            start: LoopuseStart::Edgeuse(Some(EdgeuseId::from_index(0))),
            ..Loopuse::default()
        })
        .unwrap();
        b.add_loop_record(Loop {
            face: f,
            edges: Vec::new(),
            loopuse: Some(LoopuseId::from_index(0)),
        })
        .unwrap();
        for i in 0..n {
            let a = corners[i as usize];
            let c = corners[((i + 1) % n) as usize];
            b.add_edge_record(Edge {
                vertices: [VertexId::from_index(i), VertexId::from_index((i + 1) % n)],
                edgeuses: vec![EdgeuseId::from_index(i)],
                interval: Extent1d::from_min_max(0.0, 1.0),
                tolerance: 1e-6,
                curve: Some(segment(a, c, 3)),
            })
            .unwrap();
            b.add_edgeuse_record(Edgeuse {
                edge: Some(EdgeId::from_index(i)),
                owner: EdgeuseOwner::Loopuse(Some(LoopuseId::from_index(0))),
                ccw: Some(EdgeuseId::from_index((i + 1) % n)),
                cw: Some(EdgeuseId::from_index((i + n - 1) % n)),
                vertexuse: Some(VertexuseId::from_index(i)),
                orientation: OrientType::Same,
                uv_trim_curve: Some(segment(a, c, 2)),
                ..Edgeuse::default()
            })
            .unwrap();
            b.add_vertexuse_record(Vertexuse {
                vertex: Some(VertexId::from_index(i)),
                owner: VertexuseOwner::Edgeuse(Some(EdgeuseId::from_index(i))),
                ..Vertexuse::default()
            })
            .unwrap();
        }
        for i in 0..n {
            b.vertex_mut(VertexId::from_index(i)).unwrap().vertexuses =
                vec![VertexuseId::from_index(i)];
        }
        f
    }

    /// [`find_vertex_sector`] at the notch's tip of [`notched_square`] for the segment from the
    /// tip to `to`: the tip's vertex use when it runs into the face.
    fn notch_tip_sector(to: (f64, f64), uv_space_okay: bool) -> Option<VertexuseId> {
        let k = Kernel::default();
        let mut b = Brep::new();
        let f = notched_square(&mut b);
        let curve = segment((0.0, 0.0), to, 3);
        let ivl = curve.natural_interval();
        find_vertex_sector(
            &k,
            &mut b,
            f,
            FindVertexSectorArgs {
                vertex: VertexId::from_index(0),
                curve: &curve,
                uv_curve: None,
                param_at_vertex: ivl.min(),
                param_ivl_end: ivl.max(),
                orientation: OrientType::Same,
                zone_tol_3d: 1e-5,
                validate_sector: true,
                uv_space_okay,
            },
        )
        .unwrap()
        .vertexuse
    }

    /// The face lies all round the tip of a sliver notch but the notch (#10564): a curve leaving
    /// the tip in any direction but into the notch runs into the face, whose sector there is the
    /// whole turn less 2.8e-5 rad; one into the notch, between its sides, does not. The
    /// "too small to be inside" rule took the unsigned angle between the notch's sides, so it
    /// read the turn as the sliver and left every direction outside.
    #[test]
    fn the_turn_round_a_sliver_notchs_tip_is_inside_and_the_notch_is_not() {
        let tip = Some(VertexuseId::from_index(0));
        for uv in [true, false] {
            for to in [
                (-0.3, 0.0),
                (0.0, 0.3),
                (0.0, -0.3),
                (0.3, 0.17),
                (0.3, 0.016),
                (0.3, -0.0026),
            ] {
                assert_eq!(notch_tip_sector(to, uv), tip, "{to:?}, uv {uv}");
            }
            assert_eq!(
                notch_tip_sector((0.3, 0.0), uv),
                None,
                "into the notch, uv {uv}"
            );
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum H {
        Topo(EntityRef),
        Surface(FaceId),
        Curve(bool),
        EdgeCurve(EdgeId),
        Trim(EdgeuseId),
    }

    impl ClassObject for H {
        fn class_kind(&self) -> ClassObjectKind {
            match self {
                Self::Topo(e) => e.class_kind(),
                Self::Surface(_) => ClassObjectKind::Surface,
                Self::Curve(_) | Self::EdgeCurve(_) | Self::Trim(_) => ClassObjectKind::Curve,
            }
        }
    }

    impl LoopObject for H {
        fn from_loop(l: LoopId) -> Self {
            Self::Topo(EntityRef::Loop(l))
        }

        fn as_loop(&self) -> Option<LoopId> {
            match self {
                Self::Topo(e) => e.as_loop(),
                _ => None,
            }
        }

        fn as_vertex(&self) -> Option<VertexId> {
            match self {
                Self::Topo(e) => e.as_vertex(),
                _ => None,
            }
        }

        fn from_face(f: FaceId) -> Option<Self> {
            Some(Self::Topo(EntityRef::Face(f)))
        }

        fn from_face_surface(f: FaceId) -> Option<Self> {
            Some(Self::Surface(f))
        }

        fn from_classify_curve(uv: bool) -> Option<Self> {
            Some(Self::Curve(uv))
        }

        fn from_topology(t: EntityRef) -> Option<Self> {
            Some(Self::Topo(t))
        }

        fn as_topology(&self) -> Option<EntityRef> {
            match self {
                Self::Topo(t) => Some(*t),
                _ => None,
            }
        }

        fn from_edge_curve(e: EdgeId) -> Option<Self> {
            Some(Self::EdgeCurve(e))
        }

        fn as_edge_curve(&self) -> Option<EdgeId> {
            match self {
                Self::EdgeCurve(e) => Some(*e),
                _ => None,
            }
        }

        fn from_trim_curve(eu: EdgeuseId) -> Option<Self> {
            Some(Self::Trim(eu))
        }

        fn as_trim_curve(&self) -> Option<EdgeuseId> {
            match self {
                Self::Trim(eu) => Some(*eu),
                _ => None,
            }
        }
    }

    #[test]
    fn loop_object_curves_resolve_the_stored_curves() {
        let mut b = Brep::new();
        let f = square(&mut b, 0.0);
        let mut objects: LoopObjectCurves<H> = LoopObjectCurves::new(&b, f).unwrap();
        let line = |x: f64| {
            Curve::from(Line::from_points(
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(x, 1.0, 0.0),
                2,
            ))
        };
        let (h, hu) = objects
            .set_classify_curves(line(1.0), Some(line(2.0)))
            .unwrap();
        assert_eq!((h, hu), (H::Curve(false), Some(H::Curve(true))));
        assert!(ClassGeometry::curve(&objects, h).is_some());
        assert!(ClassGeometry::curve(&objects, H::Curve(true)).is_some());
        // the face's surface and edge curves resolve through the B-rep
        let s = objects.face_surface(f).unwrap();
        assert_eq!(s, H::Surface(f));
        assert!(ClassGeometry::surface(&objects, s).is_some());
        let e = EdgeId::from_index(0);
        let ec = objects.edge_curve(e);
        assert_eq!(ec, H::EdgeCurve(e));
        assert!(ClassGeometry::curve(&objects, ec).is_some());
        assert_eq!(
            objects.vertex(VertexId::from_index(0)),
            H::Topo(EntityRef::Vertex(VertexId::from_index(0)))
        );
        // a later call replaces both
        let (h2, hu2) = objects.set_classify_curves(line(3.0), None).unwrap();
        assert_eq!((h2, hu2), (H::Curve(false), None));
        assert!(objects.classify_uv_curve().is_none());
        // a handle type that cannot name curves cannot make them
        assert!(LoopObjectCurves::<EntityRef>::new(&b, f).is_err());
    }

    #[test]
    fn bisector_target_out_of_range_is_invalid() {
        let k = Kernel::default();
        let mut b = Brep::new();
        let f = square(&mut b, 0.0);
        let props: FaceProps<H> = FaceProps::for_face(f, 0);
        let mut objects: LoopObjectCurves<H> = LoopObjectCurves::new(&b, f).unwrap();
        let mut cc: CurveClassification<H> = CurveClassification::new(&k);
        let r = find_and_classify_loop_bisector(
            &k,
            &b,
            f,
            3,
            &[LoopId::from_index(0)],
            &[],
            &BTreeSet::new(),
            &props,
            &mut objects,
            &mut cc,
        );
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })));
    }

    #[test]
    fn bisector_into_sets_its_outputs_before_failing() {
        // upstream initialises the seam flags (references to the caller's variables)
        // before it fails on the target loop; ClassifyLoops ignores the status and reads
        // them
        let k = Kernel::default();
        let mut b = Brep::new();
        let f = square(&mut b, 0.0);
        let props: FaceProps<H> = FaceProps::for_face(f, 0);
        let mut objects: LoopObjectCurves<H> = LoopObjectCurves::new(&b, f).unwrap();
        let mut cc: CurveClassification<H> = CurveClassification::new(&k);
        let mut out = LoopBisector {
            start_on_seam: true,
            stop_on_seam: true,
            closed_3d: Some(true),
            has_curve: true,
        };
        let r = find_and_classify_loop_bisector_into(
            &k,
            &b,
            f,
            3,
            &[LoopId::from_index(0)],
            &[],
            &BTreeSet::new(),
            &props,
            &mut objects,
            &mut cc,
            &mut out,
        );
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })));
        assert_eq!(
            out,
            LoopBisector {
                start_on_seam: false,
                stop_on_seam: false,
                closed_3d: None,
                has_curve: false,
            }
        );
    }

    #[test]
    fn heal_loop_handles_name_the_bisector_objects() {
        // SmBrep::HealBrep's handles reach the bisector through SetProps_Stage3
        use crate::topology::brep::p1::HealLoopHandle;
        let mut b = Brep::new();
        let f = square(&mut b, 0.0);
        assert!(LoopObjectCurves::<HealLoopHandle>::new(&b, f).is_ok());
    }

    #[test]
    fn wr167_default_mask_membership() {
        let pts = [
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(2.0, 0.0, 0.0),
            Point3::new(3.0, 0.0, 0.0),
            Point3::new(4.0, 0.0, 0.0),
        ];
        for mask in 0u64..16 {
            for (i, &p) in pts.iter().enumerate() {
                assert_eq!(
                    find_element_in_masked_array(&pts, p, mask),
                    mask & (1 << i) != 0,
                    "mask={mask:#x}, i={i}"
                );
            }
            assert!(!find_element_in_masked_array(
                &pts,
                Point3::new(9.0, 0.0, 0.0),
                mask
            ));
        }
        let duplicates = [pts[0], pts[1], pts[0], pts[3]];
        assert!(find_element_in_masked_array(&duplicates, pts[0], 4));
        assert!(!find_element_in_masked_array(&duplicates, pts[0], 2));
        let mut long = vec![pts[0]; 70];
        for i in [63, 64, 69] {
            long[i] = Point3::new(i as f64, 0.0, 0.0);
        }
        assert!(find_element_in_masked_array(&long, long[63], 1u64 << 63));
        assert!(!find_element_in_masked_array(
            &long,
            long[63],
            !(1u64 << 63)
        ));
        for i in [64, 69] {
            assert!(!find_element_in_masked_array(&long, long[i], u64::MAX));
        }
    }

    #[test]
    fn wr167_find_element_in_masked_array_by_bit() {
        let pts = [
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 2.0, 0.0),
            Point3::new(-3.0, 0.0, 0.0),
            Point3::new(0.0, -4.0, 0.0),
        ];
        assert_eq!([SS_UMIN, SS_VMIN, SS_UMAX, SS_VMAX], [1, 2, 4, 8]);
        // UMIN must not select either maximum side.
        assert!(!find_element_in_masked_array(&pts, pts[2], SS_UMIN));
        assert!(!find_element_in_masked_array(&pts, pts[3], SS_UMIN));

        // The default matches element `ii` if and only if `(mask & (1 << ii)) != 0`:
        for mask in 0u64..16 {
            for (ii, &pt) in pts.iter().enumerate() {
                let want = (mask & (1u64 << ii)) != 0;
                assert_eq!(
                    find_element_in_masked_array(&pts, pt, mask),
                    want,
                    "mask={mask:#x}, ii={ii}"
                );
            }
        }
        assert!(!find_element_in_masked_array(
            &pts,
            Point3::new(9.0, 9.0, 9.0),
            0xF
        ));

        // Shift bounds safety for indices >= 64 (and bit 63 boundary):
        let mut long = vec![Point3::new(-1.0, -1.0, -1.0); 70];
        let p63 = Point3::new(63.0, 0.0, 0.0);
        let p64 = Point3::new(64.0, 0.0, 0.0);
        let p69 = Point3::new(69.0, 0.0, 0.0);
        long[63] = p63;
        long[64] = p64;
        long[69] = p69;
        assert!(find_element_in_masked_array(&long, p63, 1u64 << 63));
        assert!(!find_element_in_masked_array(&long, p63, !(1u64 << 63)));
        assert!(!find_element_in_masked_array(&long, p64, u64::MAX));
        assert!(!find_element_in_masked_array(&long, p69, u64::MAX));
    }

    #[test]
    fn wr167_bisector_skips_each_masked_pole_edge() {
        use crate::heal::face_props::Tri;

        let mut k_build = Kernel::default();

        // Asymmetric rectangle `[2, 8] x [2, 7]` on the plane `S(u, v) = (u, v, 0)` over
        // `[0, 12] x [0, 11]`, so adjacent edges are perpendicular and their classifying
        // bisectors have distinct start points, midpoints and orthogonal directions.
        let dom = Extent2d::from_bounds(0.0, 0.0, 12.0, 11.0);
        let plane = Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &dom,
        );
        let interval = Extent1d::from_min_max(0.0, 1.0);
        let corners = [(2.0, 2.0), (8.0, 2.0), (8.0, 7.0), (2.0, 7.0)];
        let curves = (0..4)
            .map(|i| {
                let (x0, y0) = corners[i];
                let (x1, y1) = corners[(i + 1) % 4];
                Curve::from(
                    Line::create_line_segment(
                        3,
                        Point3::new(x0, y0, 0.0),
                        Point3::new(x1, y1, 0.0),
                        Some(&interval),
                    )
                    .unwrap(),
                )
            })
            .collect();
        let b =
            trim_surface_with_3d_curves(&mut k_build, Surface::from(plane), &[4], curves).unwrap();
        let faces = crate::topology::brep::p1::faces(&b, None).unwrap();
        assert_eq!(faces.len(), 1);
        let f = faces[0];
        let loops = crate::topology::face::p2::loops(&b, f, false, None).unwrap();
        assert_eq!(loops.len(), 1);
        let tgt_loop = loops[0];
        let tgt_lu = b.loop_(tgt_loop).unwrap().loopuse.unwrap();
        let eus = loopuse::edgeuses(&b, tgt_lu, None, None).unwrap();
        assert_eq!(eus.len(), 4);

        let edge_midpoint = |eu: EdgeuseId| -> Point3 {
            let e = eu1::edge(&b, eu).unwrap().unwrap();
            let rec = b.edge(e).unwrap();
            rec.curve
                .as_ref()
                .unwrap()
                .evaluate_point(&k_build, rec.interval.mid())
                .unwrap()
        };
        let mid0 = edge_midpoint(eus[0]);
        let mid1 = edge_midpoint(eus[1]);
        assert!((mid0 - mid1).length() > 3.0);

        let run_case = |poles: u64, pole_points: [Point3; 4]| -> (Point3, Point3, Vec3) {
            let k = Kernel::default();
            let mut props: FaceProps<H> = FaceProps::for_face(f, 0);
            props.closed_u = Tri::False;
            props.closed_v = Tri::False;
            props.zone_tol_3d = b.face(f).unwrap().tolerance;
            props.poles = poles;
            props.pole_points = pole_points.to_vec();

            let mut objects: LoopObjectCurves<H> = LoopObjectCurves::new(&b, f).unwrap();
            let mut cc: CurveClassification<H> = CurveClassification::new(&k);
            let out = find_and_classify_loop_bisector(
                &k,
                &b,
                f,
                0,
                &[tgt_loop],
                &[ClassifyLoopIo::default()],
                &BTreeSet::new(),
                &props,
                &mut objects,
                &mut cc,
            )
            .unwrap();
            assert!(out.has_curve);
            assert_eq!(out.closed_3d, Some(false));
            assert!(cc.size() >= 1);

            let crv = objects.classify_curve().unwrap();
            let ivl = crv.natural_interval();
            let p_start = crv.evaluate_point(&k, ivl.min()).unwrap();
            let p_mid = crv.evaluate_point(&k, ivl.mid()).unwrap();
            let p_end = crv.evaluate_point(&k, ivl.max()).unwrap();
            let dir = (p_end - p_start).unitize().unwrap();
            (p_start, p_mid, dir)
        };

        let far = Point3::new(-99.0, -99.0, 0.0);

        // Each singular side selects its own pole and skips edge 0 for edge 1.
        for (slot, side_mask) in [(0, SS_UMIN), (1, SS_VMIN), (2, SS_UMAX), (3, SS_VMAX)] {
            let mut poles_arr = [far; 4];
            poles_arr[slot] = mid0;
            let (start, _, dir) = run_case(side_mask, poles_arr);
            assert!((mid1 - start).cross(dir).length() < 1e-9);
            assert!((mid0 - start).cross(dir).length() > 2.0);
        }

        // UMIN alone must not select the UMAX or VMAX pole slot.
        for slot in [2usize, 3] {
            let mut poles_arr = [far; 4];
            poles_arr[slot] = mid0;
            let (start, _, dir) = run_case(SS_UMIN, poles_arr);
            assert!((mid0 - start).cross(dir).length() < 1e-9);
            assert!((mid1 - start).cross(dir).length() > 2.0);
        }
    }

    #[test]
    fn is_between_is_open() {
        assert!(is_between(1.0, 0.0, 2.0));
        assert!(is_between(1.0, 2.0, 0.0));
        assert!(!is_between(0.0, 0.0, 2.0));
        assert!(!is_between(2.0, 0.0, 2.0));
    }

    #[test]
    fn project_is_double_cross() {
        let p = Vec3::new(0.0, 0.0, 1.0);
        let v = Vec3::new(1.0, 2.0, 3.0);
        assert_eq!(project(p, v), Vec3::new(1.0, 2.0, 0.0));
    }

    #[test]
    fn classify_problem_codes() {
        assert_eq!(ClassifyProblem::None as i32, 0);
        assert_eq!(ClassifyProblem::UnresolvedClassification as i32, 7);
    }

    /// A face on `surface` over `dom` made by `MakeFaceWithCurves` from UV loops: an outer
    /// rectangle `outer` (fractions of `dom`, counter-clockwise) and clockwise circles
    /// `holes` (`(u, v, r)` in fractions, `r` of the shorter side).
    fn face_with_holes(
        k: &mut Kernel,
        surface: Surface,
        dom: &Extent2d,
        outer: [f64; 4],
        holes: &[(f64, f64, f64)],
    ) -> (Brep, FaceId) {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::nurbs::b_spline_curve::{BSplineCurve, NurbCircleParam};
        use crate::topology::brep::p2::ArenaNotifyState;
        use crate::topology::brep::p7::{make_face_with_curves, FaceCurvesInput};
        use crate::topology::brep_cache::{arena_identity, CacheObject};
        let at = |a: f64, c: f64| {
            Point3::new(
                dom.min().x + a * dom.x_length(),
                dom.min().y + c * dom.y_length(),
                0.0,
            )
        };
        let [u0, v0, u1, v1] = outer;
        let corners = [at(u0, v0), at(u1, v0), at(u1, v1), at(u0, v1)];
        let mut uv = Vec::new();
        let mut orientations = Vec::new();
        for i in 0..4 {
            uv.push(Curve::from(
                BSplineCurve::create_line_segment(2, corners[i], corners[(i + 1) % 4]).unwrap(),
            ));
            orientations.push(OrientType::Same);
        }
        let side = dom.x_length().min(dom.y_length());
        for &(a, c, r) in holes {
            let mut frame = Axis2Placement::default();
            frame.set_canonical(at(a, c), Vec3::X, Vec3::Y).unwrap();
            uv.push(Curve::from(
                BSplineCurve::create_circle_segment(
                    2,
                    &frame,
                    r * side,
                    0.0,
                    360.0,
                    NurbCircleParam::Quadratic,
                )
                .unwrap(),
            ));
            orientations.push(OrientType::Opposite);
        }
        let mut loops = vec![4];
        loops.extend(holes.iter().map(|_| 1));
        let input = FaceCurvesInput {
            loops,
            curves_3d: None,
            uv_curves: Some(uv),
            orientations,
            loop_points: Vec::new(),
        };
        let mut b = Brep::new_with_infinite_region().unwrap();
        let region = b.infinite_region();
        let made = {
            let mut state = ArenaNotifyState::new(&b);
            let this_face = |face| arena_identity(CacheObject::Face(face));
            let mut env = state.env(None);
            make_face_with_curves(
                k,
                &mut b,
                region,
                input,
                surface,
                dom,
                OrientType::Same,
                None,
                &this_face,
                &mut env,
            )
            .unwrap()
        };
        (b, made.face.unwrap())
    }

    /// The loop of `f` that winds `uv` clockwise: the hole around it. (The probes avoid the
    /// circles' centres, which `ContainsUVPoint` reads as on the boundary.)
    fn hole_around(k: &Kernel, b: &mut Brep, f: FaceId, uv: Point2) -> LoopId {
        for l in crate::topology::face::p2::loops(b, f, false, None).unwrap() {
            let c = contains_uv_point(k, b, l, None, uv, 1e-6).unwrap();
            if c.containment == PointContainment::Inside && c.orientation == OrientType::Opposite {
                return l;
            }
        }
        panic!("no hole around {uv:?}");
    }

    /// #15247: a point beside one hole is held by the face only when the outer loop winds
    /// it and no other hole does: between two holes 0.02 apart, a point just outside the
    /// first lies in the second and is not held; past the outer loop nothing is held.
    #[test]
    fn a_point_beside_a_hole_is_in_the_face_only_outside_every_other_loop() {
        let mut k = Kernel::default();
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let plane = Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &dom,
        );
        let (mut b, f) = face_with_holes(
            &mut k,
            Surface::from(plane),
            &dom,
            [0.05, 0.05, 0.95, 0.95],
            &[(0.3, 0.5, 0.1), (0.52, 0.5, 0.1)],
        );
        let first = hole_around(&k, &mut b, f, Point2::new(0.33, 0.51));
        let holds = |b: &mut Brep, u: f64, v: f64| {
            holds_point_beside_hole(&k, b, f, first, Point2::new(u, v), 1e-6).unwrap()
        };
        // between the holes (the second spans u 0.42..0.62)
        assert!(holds(&mut b, 0.41, 0.5));
        // inside the second hole
        assert!(!holds(&mut b, 0.45, 0.5));
        // inside the first hole
        assert!(!holds(&mut b, 0.33, 0.51));
        // past the outer loop (u 0.05..0.95)
        assert!(!holds(&mut b, 0.97, 0.5));
        assert!(holds(&mut b, 0.8, 0.8));
    }

    /// #15247: on a cylinder, points are read in each loop's period. A second hole's trims
    /// lie a period past the face's domain (centred at 1.1 of the period): the point at 0.11,
    /// in that hole on the cylinder, is not held, though the hole winds it only at 1.11, so
    /// the test fails if inner loops are not moved. The point at -0.05 (the copy of 0.95 a
    /// drop onto the closed surface may return) lies in the hole at 0.94 and is not held; the
    /// point at -0.5 lies in the face and is held, though the outer loop winds it only at
    /// 0.5, so that fails if the outer loop is not moved.
    #[test]
    fn a_point_a_period_away_is_read_in_each_loops_period() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::surface::cone::Cone;
        let mut k = Kernel::default();
        let surface = Surface::from(
            Cone::create_canonical_cylinder(&k, &Axis2Placement::default(), 1.0).unwrap(),
        );
        let natural = surface.natural_uv_domain_with_nurb(&k).unwrap();
        let period = natural.x_length();
        let dom = Extent2d::from_bounds(natural.min().x, 0.0, natural.max().x, period);
        let (mut b, f) = face_with_holes(
            &mut k,
            surface,
            &dom,
            [0.0, 0.05, 1.0, 0.95],
            &[(0.94, 0.5, 0.05), (0.1, 0.3, 0.04)],
        );
        let u = |a: f64| natural.min().x + a * period;
        let hole = hole_around(&k, &mut b, f, Point2::new(u(0.95), 0.51 * period));
        let holds = |b: &mut Brep, a: f64| {
            holds_point_beside_hole(&k, b, f, hole, Point2::new(u(a), 0.51 * period), 1e-6).unwrap()
        };
        // the second hole's trim stored a period on (the circle about 1.1 of the period): read
        // where it is, the point at 0.11 is outside it, and it is moved there
        let beyond = hole_around(&k, &mut b, f, Point2::new(u(0.11), 0.31 * period));
        {
            use crate::geom::axis2_placement::Axis2Placement as Frame;
            use crate::nurbs::b_spline_curve::{BSplineCurve, NurbCircleParam};
            let eu = loopuse::loop_edgeuses(&b, beyond).unwrap()[0];
            let mut frame = Frame::default();
            frame
                .set_canonical(Point3::new(u(1.1), 0.3 * period, 0.0), Vec3::X, Vec3::Y)
                .unwrap();
            let circle = BSplineCurve::create_circle_segment(
                2,
                &frame,
                0.04 * period,
                0.0,
                360.0,
                NurbCircleParam::Quadratic,
            )
            .unwrap();
            b.edgeuse_mut(eu).unwrap().uv_trim_curve = Some(Curve::from(circle));
        }
        let at = Point2::new(u(0.11), 0.31 * period);
        let c = contains_uv_point(&k, &mut b, beyond, None, at, 1e-6).unwrap();
        assert_eq!(c.containment, PointContainment::Outside);
        let moved = into_loop_period(&k, &b, beyond, at, (Some(period), None)).unwrap();
        assert!((moved.x - u(1.11)).abs() < 1e-9, "{moved:?}");
        assert!(!holds_point_beside_hole(&k, &mut b, f, hole, at, 1e-6).unwrap());
        assert!(!holds(&mut b, -0.05));
        assert!(holds(&mut b, 0.5));
        // a point of the face one period away is held: each loop reads it in its period
        assert!(holds(&mut b, -0.5));
        // read without moving it, the hole does not wind the point
        let c = contains_uv_point(
            &k,
            &mut b,
            hole,
            None,
            Point2::new(u(-0.05), 0.51 * period),
            1e-6,
        )
        .unwrap();
        assert_eq!(c.containment, PointContainment::Outside);
    }

    /// tangency-labs/solidcraft#22578: a cylinder's side face meets each of its two seam
    /// vertices in two sectors, one on each side of the seam, a period apart in u at the same
    /// v; each of its caps meets the vertex in one sector, and has no other.
    #[test]
    fn a_seam_vertex_has_a_sector_on_each_side_of_the_seam() {
        use crate::primitive::api_primitives::create_cylinder;
        use crate::topology::brep::p1 as bp;
        let mut k = Kernel::default();
        let mut b = create_cylinder(&mut k, Point3::new(0.0, 0.0, 0.0), 3.0, 10.0).unwrap();
        let mut seen = [0usize; 2];
        for v in bp::vertices(&b, None).unwrap() {
            for vu in crate::topology::vertex::vertexuses(&b, v).unwrap() {
                let Some(fu) = vertexuse::faceuse(&b, vu).unwrap() else {
                    continue;
                };
                let f = eu1::faceuse_face(&b, fu).unwrap().unwrap();
                let surface = b.face(f).unwrap().surface.clone().unwrap();
                let own = vertexuse::compute_uv_point(&k, &mut b, vu, true).unwrap();
                let others = other_sector_uvs(&k, &mut b, vu).unwrap().unwrap();
                if matches!(surface.kind(), SurfaceKind::Plane(_)) {
                    assert!(others.is_empty(), "{others:?}");
                    seen[0] += 1;
                } else {
                    let period = surface.natural_uv_domain_with_nurb(&k).unwrap().x_length();
                    assert_eq!(others.len(), 1, "{others:?}");
                    assert!(((others[0].x - own.x).abs() - period).abs() < 1e-12 * period);
                    assert_eq!(others[0].y, own.y);
                    seen[1] += 1;
                }
            }
        }
        // two vertices, each on both caps' two face uses and twice on each of the side's two
        assert_eq!(seen, [4, 8]);
    }

    #[test]
    fn a_zero_vectors_status_keeps_the_operations_error() {
        let unit = Vec3::ZERO.unitize().unwrap_err();
        let e = unitize_ser(Vec3::ZERO, OP_SECTOR).unwrap_err();
        assert_eq!(e.query_failure(), Some(&QueryFailure::ZeroLengthVector));
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR_INVALID_INPUT));
        assert_eq!(e.cause(), Some(&unit));
        let angle = Vec3::ZERO.angle_between(Vec3::X).unwrap_err();
        let e = angle_ser(Vec3::ZERO, Vec3::X, OP_SECTOR).unwrap_err();
        assert_eq!(e.query_failure(), Some(&QueryFailure::ZeroLengthVector));
        assert_eq!(e.cause(), Some(&angle));
    }

    /// #22664: a cone or cylinder face is a ruled surface whose rulings are straight
    /// line segments, so its directed extrema lie on its boundary edges (or apex) and
    /// its tight bounding box needs no `face_directed_max` global surface solves.
    #[test]
    fn tight_box_of_cone_and_cylinder_faces_uses_no_global_solves() {
        use crate::primitive::api_primitives::{
            create_cone, create_cylinder, create_partial_cone, create_partial_cylinder,
        };
        let mut k = Kernel::default();
        let c30 = det::cos(30.0_f64.to_radians());
        let s30 = det::sin(30.0_f64.to_radians());
        let c120 = det::cos(120.0_f64.to_radians());
        let cases: [(&str, Brep, [f64; 6]); 5] = [
            (
                "full cone with apex",
                create_cone(&mut k, Point3::ZERO, 5.0, 0.0, 10.0).unwrap(),
                [-5.0, -5.0, 0.0, 5.0, 5.0, 10.0],
            ),
            (
                "truncated cone",
                create_cone(&mut k, Point3::ZERO, 5.0, 2.0, 10.0).unwrap(),
                [-5.0, -5.0, 0.0, 5.0, 5.0, 10.0],
            ),
            (
                "partial cone 30..120 deg",
                create_partial_cone(&mut k, Point3::ZERO, 5.0, 2.0, 10.0, 30.0, 120.0).unwrap(),
                [5.0 * c120, 2.0 * s30, 0.0, 5.0 * c30, 5.0, 10.0],
            ),
            (
                "full cylinder",
                create_cylinder(&mut k, Point3::ZERO, 5.0, 10.0).unwrap(),
                [-5.0, -5.0, 0.0, 5.0, 5.0, 10.0],
            ),
            (
                "partial cylinder 30..120 deg",
                create_partial_cylinder(&mut k, Point3::ZERO, 5.0, 10.0, 30.0, 120.0).unwrap(),
                [5.0 * c120, 5.0 * s30, 0.0, 5.0 * c30, 5.0, 10.0],
            ),
        ];
        for (label, brep, want) in cases {
            let faces = crate::topology::brep::p1::faces(&brep, None).unwrap();
            let side = faces
                .into_iter()
                .find(|&f| {
                    matches!(
                        brep.face(f).unwrap().surface.as_ref().map(Surface::kind),
                        Some(SurfaceKind::Cone(_))
                    )
                })
                .unwrap();
            let before = k.work_counters.face_extreme_control_points();
            let bx = calculate_tight_bounding_box(&k, &brep, side).unwrap();
            let used = k.work_counters.face_extreme_control_points() - before;
            let (lo, hi) = (bx.min(), bx.max());
            let got = [lo.x, lo.y, lo.z, hi.x, hi.y, hi.z];
            for (g, w) in got.iter().zip(want.iter()) {
                assert!((g - w).abs() <= 1e-6, "{label}: {got:?} vs {want:?}");
            }
            assert_eq!(
                used, 0,
                "{label}: expected 0 face_extreme_control_points, got {used}"
            );
        }
    }

    /// #24861: a whole sphere's tight bounding box is `[O - r, O + r]^3` regardless of how
    /// its axis is tilted (especially 1°..25° and 65°..89° where the coarse 5-point v grid
    /// landed on the pole), and needs zero `face_directed_max` global surface solves.
    /// Also checks a trimmed hemisphere and a partial sphere across arbitrary tilts.
    #[test]
    fn tight_box_of_tilted_and_partial_sphere_faces_is_exact_without_global_solves() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::primitive::api_primitives::{create_partial_sphere, create_sphere};
        use crate::topology::brep::p1::faces;
        use crate::topology::brep::p5::transform;

        let mut k = Kernel::default();
        let r = 5.0;

        // 1. Whole sphere tilted across 0..90 deg in the yz plane (including 1, 18, 20, 25,
        // 65, 89 deg from #24861) plus a general 3D tilt (off every coordinate plane).
        let mut frames = Vec::new();
        for deg in [
            0.0_f64, 1.0, 5.0, 18.0, 20.0, 25.0, 30.0, 45.0, 65.0, 89.0, 90.0,
        ] {
            let rad = deg.to_radians();
            let x = Vec3::X;
            let z = Vec3::new(0.0, det::sin(rad), det::cos(rad));
            let y = z.cross(x);
            let mut f = Axis2Placement::default();
            f.set_canonical(Point3::ZERO, x, y).unwrap();
            frames.push((format!("tilt {deg} deg"), f));
        }
        {
            let z = Vec3::new(0.2, 0.3, 0.9327379053088815).unitize().unwrap();
            let x = Vec3::Y.cross(z).unitize().unwrap();
            let y = z.cross(x);
            let mut f = Axis2Placement::default();
            f.set_canonical(Point3::new(10.0, -3.0, 4.0), x, y).unwrap();
            frames.push(("3d tilted translated".to_string(), f));
        }

        for (label, frame) in &frames {
            let mut b = create_sphere(&mut k, Point3::ZERO, r).unwrap();
            transform(&mut k, &mut b, frame, None, false).unwrap();
            let f = faces(&b, None).unwrap()[0];
            let origin = frame.origin();

            let before = k.work_counters.face_extreme_control_points();
            let face_bx = calculate_tight_bounding_box(&k, &b, f).unwrap();
            let brep_bx = crate::query::brep::calculate_tight_bounding_box(&k, &b).unwrap();
            let used = k.work_counters.face_extreme_control_points() - before;

            let want_lo = [origin.x - r, origin.y - r, origin.z - r];
            let want_hi = [origin.x + r, origin.y + r, origin.z + r];
            for (tag, bx) in [("face", face_bx), ("brep", brep_bx)] {
                for axis in 0..3 {
                    assert!(
                        (bx.min_at(axis) - want_lo[axis]).abs() <= 1e-9,
                        "{label} ({tag}) min[{axis}]: got {}, want {}",
                        bx.min_at(axis),
                        want_lo[axis]
                    );
                    assert!(
                        (bx.max_at(axis) - want_hi[axis]).abs() <= 1e-9,
                        "{label} ({tag}) max[{axis}]: got {}, want {}",
                        bx.max_at(axis),
                        want_hi[axis]
                    );
                }
            }
            assert_eq!(
                used, 0,
                "{label}: expected 0 face_extreme_control_points, got {used}"
            );
        }

        // 2. Partial sphere sector (u in [0, 150], v in [-90, 90], radius 5) — must not
        // include cardinal points outside the sector (e.g. -y or -x past 150°).
        let b = create_partial_sphere(&mut k, Point3::ZERO, r, 0.0, 150.0).unwrap();
        let side = faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                matches!(
                    b.face(f).unwrap().surface.as_ref().map(Surface::kind),
                    Some(SurfaceKind::Sphere(_))
                )
            })
            .unwrap();
        let before = k.work_counters.face_extreme_control_points();
        let bx = calculate_tight_bounding_box(&k, &b, side).unwrap();
        let used = k.work_counters.face_extreme_control_points() - before;
        let want_lo = [r * det::cos(150.0_f64.to_radians()), 0.0, -r];
        let want_hi = [r, r, r];
        for axis in 0..3 {
            assert!(
                (bx.min_at(axis) - want_lo[axis]).abs() <= 1e-9,
                "partial sphere min[{axis}]: got {}, want {}",
                bx.min_at(axis),
                want_lo[axis]
            );
            assert!(
                (bx.max_at(axis) - want_hi[axis]).abs() <= 1e-9,
                "partial sphere max[{axis}]: got {}, want {}",
                bx.max_at(axis),
                want_hi[axis]
            );
        }
        assert_eq!(used, 0, "partial sphere used {used} control points");
    }

    /// #24861: `face_directed_max` on a tilted sphere (bypassing `sphere_tight_box_complete`)
    /// also finds the exact maximum `5.0`, because `Signed3dDirectedMaximize` steps off the
    /// singular north pole instead of returning it unconverged.
    #[test]
    fn directed_maxes_beside_are_the_searches_one_after_another() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::primitive::api_primitives::create_sphere;
        use crate::topology::brep::p1::faces;
        use crate::topology::brep::p5::transform;

        let mut k = Kernel::default();
        let rad = 20.0_f64.to_radians();
        let z = Vec3::new(0.0, det::sin(rad), det::cos(rad));
        let y = z.cross(Vec3::X);
        let mut frame = Axis2Placement::default();
        frame.set_canonical(Point3::ZERO, Vec3::X, y).unwrap();
        let mut b = create_sphere(&mut k, Point3::ZERO, 5.0).unwrap();
        transform(&mut k, &mut b, &frame, None, false).unwrap();
        let f = faces(&b, None).unwrap()[0];
        let surface = b.face(f).unwrap().surface.clone().unwrap();
        let dom = b.face(f).unwrap().uv_domain;
        let tol = zone_tol3d(&k, b.face(f).unwrap().tolerance);
        let starts = [
            (Vec3::X, 0.0),
            (-Vec3::X, 0.0),
            (Vec3::Y, 0.0),
            (-Vec3::Y, 0.0),
            (Vec3::Z, 0.0),
            (-Vec3::Z, 0.0),
        ];
        let Some(beside) = directed_maxes_beside(&k, &b, f, &dom, tol, &starts) else {
            // (one core, or another test's call holds the workers)
            return;
        };
        let mut lb = LazyBrep::from(&b);
        for (got, &(dir, best)) in beside.iter().zip(&starts) {
            let here = face_directed_max(&k, &mut lb, f, &surface, &dom, tol, dir, best).unwrap();
            assert_eq!(got.to_bits(), here.to_bits(), "{dir:?}");
        }
    }

    #[test]
    fn face_directed_max_on_tilted_sphere_escapes_pole_to_find_maximum() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::primitive::api_primitives::create_sphere;
        use crate::topology::brep::p1::faces;
        use crate::topology::brep::p5::transform;

        let mut k = Kernel::default();
        for deg in [1.0_f64, 18.0, 20.0, 25.0] {
            let rad = deg.to_radians();
            let z = Vec3::new(0.0, det::sin(rad), det::cos(rad));
            let y = z.cross(Vec3::X);
            let mut frame = Axis2Placement::default();
            frame.set_canonical(Point3::ZERO, Vec3::X, y).unwrap();

            let mut b = create_sphere(&mut k, Point3::ZERO, 5.0).unwrap();
            transform(&mut k, &mut b, &frame, None, false).unwrap();
            let f = faces(&b, None).unwrap()[0];
            let surface = b.face(f).unwrap().surface.clone().unwrap();
            let dom = b.face(f).unwrap().uv_domain;
            let tol = zone_tol3d(&k, b.face(f).unwrap().tolerance);
            let pole_z = 5.0 * det::cos(rad);

            let mut lb = LazyBrep::from(&b);
            let got =
                face_directed_max(&k, &mut lb, f, &surface, &dom, tol, Vec3::Z, pole_z).unwrap();
            assert!(
                (got - 5.0).abs() <= 1e-9,
                "deg={deg}: face_directed_max returned {got}, want 5.0"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
