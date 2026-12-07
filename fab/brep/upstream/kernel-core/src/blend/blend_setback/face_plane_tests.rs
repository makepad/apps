
    use super::*;

    /// A point on each kind of face maps by [`FacePlane::point`] to [`FacePlane::to_plane`]'s
    /// point, and a rational curve on it to the curve of its points.
    #[test]
    fn the_plane_of_a_net_is_the_plane_of_its_points() {
        let cylinder = Face {
            kind: FaceKind::Cylinder,
            axis: Vec3::new(0.0, 0.0, 1.0),
            radius: 10.0,
            ..Face::default()
        };
        let cone = Face {
            kind: FaceKind::Cone,
            axis: Vec3::new(0.0, 0.0, 1.0),
            radius: 2.0,
            slope: 0.5,
            ..Face::default()
        };
        let sphere = Face {
            kind: FaceKind::Sphere,
            radius: 10.0,
            ..Face::default()
        };
        let plane = Face::plane(Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 1.0));
        let on = |f: &Face, a: f64, h: f64| -> Point3 {
            match f.kind {
                FaceKind::Plane => Vec3::new(a, h, 1.0),
                FaceKind::Sphere => Vec3::new(
                    10.0 * det::cos(h) * det::cos(a),
                    10.0 * det::cos(h) * det::sin(a),
                    10.0 * det::sin(h),
                ),
                FaceKind::Cylinder | FaceKind::Cone => {
                    let rho = f.radius + f.slope * h;
                    Vec3::new(rho * det::cos(a), rho * det::sin(a), h)
                }
            }
        };
        for f in [cylinder, cone, sphere, plane] {
            let (p, q) = (on(&f, 0.3, 0.4), on(&f, 0.9, 0.6));
            let fp = FacePlane::new(&f, p, q).unwrap();
            for (a, h) in [(0.3, 0.4), (0.5, 0.45), (0.9, 0.6)] {
                let x = on(&f, a, h);
                let (want, _) = fp.to_plane(x, Vec3::new(1.0, 0.0, 0.0)).unwrap();
                let got = fp.point(x).unwrap();
                assert!(
                    (got[0] - want[0]).abs() <= 1e-13 && (got[1] - want[1]).abs() <= 1e-13,
                    "{:?}: {got:?} against {want:?}",
                    f.kind
                );
            }
            // the segment between two points, as a weighted net: its plane net's points are
            // the points' planes
            let (x0, x1) = (on(&f, 0.4, 0.5), on(&f, 0.6, 0.5));
            let seg = [
                [x0.x, x0.y, x0.z, 1.0],
                [x1.x * 2.0, x1.y * 2.0, x1.z * 2.0, 2.0],
            ];
            let pn = fp.net(&seg).unwrap();
            let first = pn.first().unwrap();
            let last = pn.last().unwrap();
            let (w0, w1) = (fp.point(x0).unwrap(), fp.point(x1).unwrap());
            assert!((first[0] / first[2] - w0[0]).abs() <= 1e-13);
            assert!((last[1] / last[2] - w1[1]).abs() <= 1e-13);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
