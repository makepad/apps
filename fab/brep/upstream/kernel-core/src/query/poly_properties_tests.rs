
    use super::*;

    /// A unit cube `[0, 1]^3` with outward faces and radial pairs, as the difftest
    /// builds it.
    fn cube(k: &Kernel, flip: bool) -> PolyBrep {
        let pts = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 1.0, 1.0],
            [0.0, 1.0, 1.0],
        ];
        let mut faces: Vec<Vec<usize>> = vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ];
        if flip {
            for f in &mut faces {
                f.reverse();
            }
        }
        let mut b = PolyBrep::new(k, 1e-5);
        let r = b.add_region().unwrap();
        let s = b.add_shell(r).unwrap();
        let vs: Vec<_> = pts
            .iter()
            .map(|p| b.add_vertex(k, Vec3::new(p[0], p[1], p[2]), 1e-5).unwrap())
            .collect();
        let mut edges = Vec::new();
        for f in &faces {
            let face = b.add_face(k, s, 1e-5, None).unwrap();
            let lp = b.start_poly_edge_loop(face).unwrap();
            for j in 0..f.len() {
                let (a, c) = (vs[f[j]], vs[f[(j + 1) % f.len()]]);
                let (pa, pc) = (b.vertex_point(a).unwrap(), b.vertex_point(c).unwrap());
                let e = b.add_poly_edge(k, lp, 1e-5, pa, pc, a).unwrap();
                edges.push((f[j], f[(j + 1) % f.len()], e));
            }
            let _ = b.finish_poly_edge_loop(lp);
        }
        for &(a, c, e) in &edges {
            if a < c {
                let mate = edges.iter().find(|x| x.0 == c && x.1 == a).unwrap().2;
                b.link_radials(&[e, mate]).unwrap();
            }
        }
        b
    }

    #[test]
    fn cube_is_a_manifold_solid_of_volume_one() {
        let k = Kernel::default();
        let mut b = cube(&k, false);
        assert!(poly_brep_is_manifold_solid(&b).unwrap());
        let v = poly_brep_compute_volume(&k, &mut b).unwrap();
        assert!((v.abs() - 1.0).abs() < 1e-12, "{v}");
    }

    #[test]
    fn mass_properties_ignore_the_winding() {
        let k = Kernel::default();
        let o = Point3::ZERO;
        let a = poly_brep_compute_mass_properties(&k, &mut cube(&k, false), 2.0, o).unwrap();
        let b = poly_brep_compute_mass_properties(&k, &mut cube(&k, true), 2.0, o).unwrap();
        assert!((a.volume - 1.0).abs() < 1e-12);
        assert!((a.mass - 2.0).abs() < 1e-12);
        assert!((a.area - 6.0).abs() < 1e-12);
        assert!((a.centroid - Vec3::new(0.5, 0.5, 0.5)).length() < 1e-12);
        // Ixx about the corner = density * (1/3 + 1/3)
        assert!((a.moments_of_inertia.x - 2.0 * 2.0 / 3.0).abs() < 1e-12);
        assert!((a.volume - b.volume).abs() < 1e-12);
    }

    #[test]
    fn open_mesh_is_not_a_manifold_solid() {
        let k = Kernel::default();
        let mut b = PolyBrep::new(&k, 1e-5);
        let r = b.add_region().unwrap();
        let s = b.add_shell(r).unwrap();
        let vs: Vec<_> = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
            .iter()
            .map(|p| b.add_vertex(&k, Vec3::new(p[0], p[1], p[2]), 1e-5).unwrap())
            .collect();
        let face = b.add_face(&k, s, 1e-5, None).unwrap();
        let lp = b.start_poly_edge_loop(face).unwrap();
        for j in 0..3 {
            let (a, c) = (vs[j], vs[(j + 1) % 3]);
            let (pa, pc) = (b.vertex_point(a).unwrap(), b.vertex_point(c).unwrap());
            b.add_poly_edge(&k, lp, 1e-5, pa, pc, a).unwrap();
        }
        let _ = b.finish_poly_edge_loop(lp);
        assert!(!poly_brep_is_manifold_solid(&b).unwrap());
        assert!(poly_brep_compute_mass_properties(&k, &mut b, 1.0, Point3::ZERO).is_err());
        let p = b
            .compute_properties(&k, Point3::ZERO, MassPropertiesType::Area)
            .unwrap();
        assert!((p.area.abs() - 0.5).abs() < 1e-12);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
