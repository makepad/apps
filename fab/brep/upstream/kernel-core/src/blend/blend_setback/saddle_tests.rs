
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::super::{distances, fill_hole_to, net_of, Edge, FillOrders, Round};
    use super::*;
    use crate::nurbs::b_spline_curve::KnotType;
    use crate::nurbs::b_spline_surface::{
        BSplineSurface, BSplineSurfaceForm, CanonicalSurfaceData, SurfParamType,
    };
    use crate::surface::surface::Surface;

    /// The order-2 section between two planes (thumbweight 0) along `t`: contact `c1(t)` on
    /// the first face, `c2(t)` on the second, the edge's point `e(t)`, over `[s, s + len]`.
    fn round(
        c1: impl Fn(f64) -> Point3,
        c2: impl Fn(f64) -> Point3,
        e: impl Fn(f64) -> Point3,
        s: f64,
    ) -> Surface {
        let mut pts = Vec::new();
        let mut w = Vec::new();
        for t in [s, s + 10.0] {
            let (r1, r2, ee) = (c1(t), c2(t), e(t));
            pts.extend([r1, (r1 + ee) * 0.5, ee, ee, (ee + r2) * 0.5, r2]);
            w.extend([1.0, 0.4, 0.1, 0.1, 0.4, 1.0]);
        }
        Surface::from(
            BSplineSurface::create_canonical(&CanonicalSurfaceData {
                u_degree: 1,
                v_degree: 5,
                control_points: &pts,
                form: BSplineSurfaceForm::Unspecified,
                u_multiplicities: &[2, 2],
                v_multiplicities: &[6, 6],
                u_knots: &[s, s + 10.0],
                v_knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: Some(&w),
                uv_domain: None,
            })
            .unwrap(),
        )
    }

    /// A step's corner at the origin, rounded 2 with the order-2 section and filled to G2 at
    /// the rule's setbacks: the material `y > 0` and (`z < 0` or `x < 0`); the x edge convex
    /// (faces y = 0, z = 0), the y edge concave (z = 0, x = 0), the z edge convex (x = 0,
    /// y = 0). The front face y = 0 has a reflex angle at the vertex.
    fn step_corner() -> (Vec<Face>, Vec<Net>, Vec<usize>) {
        let k = Kernel::default();
        let r = 2.0;
        let o = Point3::new(0.0, 0.0, 0.0);
        let faces = vec![
            Face::plane(o, Vec3::new(0.0, -1.0, 0.0)),
            Face::plane(o, Vec3::new(0.0, 0.0, 1.0)),
            Face::plane(o, Vec3::new(1.0, 0.0, 0.0)),
        ];
        let edges = [
            (Vec3::new(1.0, 0.0, 0.0), [0, 1]),
            (Vec3::new(0.0, 1.0, 0.0), [1, 2]),
            (Vec3::new(0.0, 0.0, 1.0), [2, 0]),
        ]
        .map(|(away, faces)| Edge {
            away,
            radius: r,
            faces,
        });
        let sb = distances(&faces, &edges).unwrap().setbacks;
        let p = Point3::new;
        let rounds = [
            round(
                |t| p(t, 0.0, -r),
                |t| p(t, r, 0.0),
                |t| p(t, 0.0, 0.0),
                sb[0],
            ),
            round(
                |t| p(r, t, 0.0),
                |t| p(0.0, t, r),
                |t| p(0.0, t, 0.0),
                sb[1],
            ),
            round(
                |t| p(0.0, r, t),
                |t| p(-r, 0.0, t),
                |t| p(0.0, 0.0, t),
                sb[2],
            ),
        ];
        let input: Vec<Round<'_>> = rounds
            .iter()
            .zip(&sb)
            .map(|(surface, &end)| Round {
                surface,
                along: SurfParamType::U,
                end,
                corner_above: false,
            })
            .collect();
        let orders = FillOrders {
            rounds: 2,
            faces: 2,
        };
        let fill = fill_hole_to(&k, &faces, &input, orders, 1e-9).unwrap();
        let nets = fill.patches.iter().map(|p| net_of(p).unwrap()).collect();
        (faces, nets, fill.face)
    }

    /// The step's fill is certified off the kept parts of its two mixed faces (z = 0 and
    /// x = 0); with an interior part carried over the kept part of z = 0, it is not.
    #[test]
    fn kept_face_accepts_the_step_and_rejects_a_fill_reaching_the_face() {
        let k = Kernel::default();
        let (faces, nets, cycle) = step_corner();
        let o = Point3::new(0.0, 0.0, 0.0);
        let mixed: Vec<usize> = (0..3)
            .filter(|&m| faces[cycle[m]].normal.y == 0.0)
            .collect();
        assert_eq!(mixed.len(), 2);
        for &m in &mixed {
            assert!(clear_of_kept_face(&k, &nets, m, &faces[cycle[m]], o, 1e-9).unwrap());
        }
        // interior part m carried 4 along x and y, over the kept part of face z = 0 (past
        // both rails, x = 2 and y = 2)
        let m = (0..3).find(|&m| faces[cycle[m]].normal.z == 1.0).unwrap();
        let mut pulled = nets.clone();
        for h in &mut pulled[3 + m].pts {
            h[0] += 4.0 * h[3];
            h[1] += 4.0 * h[3];
        }
        assert!(!clear_of_kept_face(&k, &pulled, m, &faces[cycle[m]], o, 1e-9).unwrap());
    }

    /// The step's patches are certified to face one way against their rounds' outward
    /// normals; a patch is not certified against a direction in its own tangent plane.
    #[test]
    fn normal_side_of_the_step_fill() {
        let (faces, nets, cycle) = step_corner();
        let n = 3;
        let mut sum = Vec3::ZERO;
        for f in &faces {
            sum += f.normal;
        }
        let corner = sum.unitize().unwrap();
        let mut sides = Vec::new();
        for (i, net) in nets.iter().enumerate() {
            let d = if i < n {
                (faces[cycle[i]].normal + faces[cycle[(i + 1) % n]].normal)
                    .unitize()
                    .unwrap()
            } else {
                corner
            };
            sides.push(certified_side(net, d).unwrap());
        }
        assert!(
            sides.iter().all(|&s| s != 0.0 && s == sides[0]),
            "{sides:?}"
        );
        // along its round's end section the setback patch's normal is square to the round's
        // edge: against the edge's direction it is not certified to either side
        let edge = faces[cycle[0]]
            .normal
            .cross(faces[cycle[1]].normal)
            .unitize()
            .unwrap();
        assert_eq!(certified_side(&nets[0], edge).unwrap(), 0.0);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
