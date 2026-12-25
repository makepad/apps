
    use super::{SimpleFit, SimpleShape, best_fit, enclosing_ball, enclosing_circle};
    use crate::det::{cos, sin};
    use crate::vector::{dot, length_squared, sub};
    use cad_mesh::Mesh;
    use cad_values::Vec3;

    /// `p` turned 30° about z, then 20° about x, then moved by (5, -3, 7): off every axis.
    fn turned(p: [f64; 3]) -> [f64; 3] {
        let (a, b) = (30f64.to_radians(), 20f64.to_radians());
        let [x, y, z] = p;
        let (x, y) = (x * cos(a) - y * sin(a), x * sin(a) + y * cos(a));
        let (y, z) = (y * cos(b) - z * sin(b), y * sin(b) + z * cos(b));
        [x + 5.0, y - 3.0, z + 7.0]
    }

    fn mesh(points: &[[f64; 3]], triangles: Vec<[u32; 3]>) -> Mesh {
        let at = |&[x, y, z]: &[f64; 3]| Vec3::new(x, y, z);
        Mesh {
            positions: points.iter().map(at).collect(),
            triangles,
            ..Mesh::default()
        }
    }

    /// A box from the origin to `size`, its faces facing out.
    fn cuboid(size: [f64; 3]) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
        let [sx, sy, sz] = size;
        // Corner i is at x = sx when bit 0 of i is set, at y = sy for bit 1, at z = sz for bit 2.
        let corner = |i: u32| {
            let bit = |b: u32| f64::from((i >> b) & 1);
            [bit(0) * sx, bit(1) * sy, bit(2) * sz]
        };
        let quads = [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ];
        let triangles = quads
            .iter()
            .flat_map(|&[a, b, c, d]| [[a, b, c], [a, c, d]])
            .collect();
        ((0..8).map(corner).collect(), triangles)
    }

    /// A prism of `sides` sides round the z axis, `radius` to each corner, from z = 0 to
    /// `length`.
    fn prism(sides: u32, radius: f64, length: f64) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
        let n = sides;
        let corner = |i: u32, z: f64| {
            let a = std::f64::consts::TAU * f64::from(i) / f64::from(n);
            [radius * cos(a), radius * sin(a), z]
        };
        let mut points: Vec<[f64; 3]> = (0..n).map(|i| corner(i, 0.0)).collect();
        points.extend((0..n).map(|i| corner(i, length)));
        points.extend([[0.0, 0.0, 0.0], [0.0, 0.0, length]]);
        let (bottom, top) = (2 * n, 2 * n + 1);
        let mut triangles = Vec::new();
        for i in 0..n {
            let j = (i + 1) % n;
            triangles.extend([
                [i, j, n + j],
                [i, n + j, n + i],
                [bottom, j, i],
                [top, n + i, n + j],
            ]);
        }
        (points, triangles)
    }

    /// A sphere of `radius` round the origin: two poles, and `rings` - 1 rings of `around`
    /// points between them.
    fn globe(radius: f64, rings: u32, around: u32) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
        let mut points = vec![[0.0, 0.0, radius], [0.0, 0.0, -radius]];
        for k in 1..rings {
            let polar = std::f64::consts::PI * f64::from(k) / f64::from(rings);
            for i in 0..around {
                let a = std::f64::consts::TAU * f64::from(i) / f64::from(around);
                let r = radius * sin(polar);
                points.push([r * cos(a), r * sin(a), radius * cos(polar)]);
            }
        }
        let at = |k: u32, i: u32| 2 + (k - 1) * around + i % around;
        let mut triangles = Vec::new();
        for i in 0..around {
            triangles.push([0, at(1, i), at(1, i + 1)]);
            triangles.push([1, at(rings - 1, i + 1), at(rings - 1, i)]);
            for k in 1..rings - 1 {
                triangles.push([at(k, i), at(k + 1, i), at(k + 1, i + 1)]);
                triangles.push([at(k, i), at(k + 1, i + 1), at(k, i + 1)]);
            }
        }
        (points, triangles)
    }

    /// Whether `shape` holds `p`, to 1e-7.
    fn holds(shape: &SimpleShape, p: [f64; 3]) -> bool {
        let tol = 1e-7;
        match *shape {
            SimpleShape::Box { centre, axes, size } => {
                let d = sub(p, centre);
                let inside = |(a, s): ([f64; 3], f64)| 2.0 * dot(d, a).abs() <= s + tol;
                axes.into_iter().zip(size).all(inside)
            }
            SimpleShape::Cylinder {
                centre,
                axes,
                radius,
                length,
            } => {
                let d = sub(p, centre);
                let along = dot(d, axes[2]);
                let (wide, radial) = (radius + tol, length_squared(d) - along * along);
                along.abs() <= length / 2.0 + tol && radial <= wide * wide
            }
            SimpleShape::Sphere { centre, radius } => {
                let wide = radius + tol;
                length_squared(sub(p, centre)) <= wide * wide
            }
        }
    }

    /// The fit of the closed mesh `points`, `triangles`, which holds every point.
    fn fit_of(points: &[[f64; 3]], triangles: Vec<[u32; 3]>) -> SimpleFit {
        let mesh = mesh(points, triangles);
        let fit = best_fit(&mesh).expect("a closed mesh has a fit");
        for &p in points {
            assert!(holds(&fit.shape, p), "{p:?} outside {fit:?}");
        }
        fit
    }

    /// A box turned off every axis is fitted by a box of its own size along its own sides, which
    /// it fills: its principal axes are its sides.
    #[test]
    fn a_turned_box_is_its_own_box() {
        let (points, triangles) = cuboid([40.0, 20.0, 10.0]);
        let points: Vec<[f64; 3]> = points.into_iter().map(turned).collect();
        let fit = fit_of(&points, triangles);
        let SimpleShape::Box { centre, axes, size } = fit.shape else {
            panic!("a box: {fit:?}");
        };
        // Its frame is its axes and its centre, as a row-vector placement map.
        let [[x, y, z], ..] = axes;
        let [c0, c1, c2] = centre;
        let frame = fit.shape.frame();
        assert_eq!((frame[0], frame[3]), ([x, y, z, 0.0], [c0, c1, c2, 1.0]));
        let mut sides = size;
        sides.sort_by(f64::total_cmp);
        for (got, want) in sides.into_iter().zip([10.0, 20.0, 40.0]) {
            assert!((got - want).abs() < 1e-6, "{sides:?}");
        }
        let middle = turned([20.0, 10.0, 5.0]);
        assert!(length_squared(sub(centre, middle)) < 1e-12, "{centre:?}");
        assert!((fit.fill - 1.0).abs() < 1e-9, "{}", fit.fill);
    }

    /// A round bar, as a prism of many sides turned off every axis, is fitted by a cylinder along
    /// its axis, as wide and as long as the bar.
    #[test]
    fn a_turned_round_bar_is_a_cylinder_along_its_axis() {
        let (points, triangles) = prism(96, 5.0, 30.0);
        let points: Vec<[f64; 3]> = points.into_iter().map(turned).collect();
        let fit = fit_of(&points, triangles);
        let SimpleShape::Cylinder {
            centre,
            axes,
            radius,
            length,
        } = fit.shape
        else {
            panic!("a cylinder: {fit:?}");
        };
        assert!((radius - 5.0).abs() < 1e-6, "{radius}");
        assert!((length - 30.0).abs() < 1e-6, "{length}");
        let axis = sub(turned([0.0, 0.0, 1.0]), turned([0.0, 0.0, 0.0]));
        assert!((dot(axes[2], axis).abs() - 1.0).abs() < 1e-9, "{axes:?}");
        let middle = turned([0.0, 0.0, 15.0]);
        assert!(length_squared(sub(centre, middle)) < 1e-12, "{centre:?}");
        assert!(fit.fill > 0.99 && fit.fill <= 1.0, "{}", fit.fill);
    }

    /// A ball is fitted by a sphere of its radius round its centre, not by the cylinder or the
    /// box round it.
    #[test]
    fn a_ball_is_a_sphere() {
        let (points, triangles) = globe(10.0, 16, 32);
        let points: Vec<[f64; 3]> = points.into_iter().map(turned).collect();
        let fit = fit_of(&points, triangles);
        let SimpleShape::Sphere { centre, radius } = fit.shape else {
            panic!("a sphere: {fit:?}");
        };
        // Four points close together on the surface can put the centre a little off by
        // rounding; the radius then reaches the farthest point from it.
        assert!((radius - 10.0).abs() < 1e-4, "{radius}");
        let middle = turned([0.0, 0.0, 0.0]);
        assert!(length_squared(sub(centre, middle)) < 1e-8, "{centre:?}");
    }

    /// An L whose legs lie along x and y has its principal axes along the diagonals, where its
    /// box is larger: it gets the box along its own sides.
    #[test]
    fn an_l_keeps_the_box_along_its_sides_when_that_box_is_smaller() {
        // An L in the xy plane, 5 thick: a 40 × 10 leg along x and a 10 × 30 leg along y.
        let outline = [
            [0.0, 0.0],
            [40.0, 0.0],
            [40.0, 10.0],
            [10.0, 10.0],
            [10.0, 40.0],
            [0.0, 40.0],
        ];
        let mut points: Vec<[f64; 3]> = outline.iter().map(|&[x, y]| [x, y, 0.0]).collect();
        points.extend(outline.iter().map(|&[x, y]| [x, y, 5.0]));
        // Fans from corner 0, which sees every other corner: the bottom faces down, the top up.
        let mut triangles = Vec::new();
        for k in 1..5 {
            triangles.push([0, k + 1, k]);
            triangles.push([6, k + 6, k + 7]);
        }
        for i in 0..6 {
            let j = (i + 1) % 6;
            triangles.push([i, j, j + 6]);
            triangles.push([i, j + 6, i + 6]);
        }
        let fit = fit_of(&points, triangles);
        let SimpleShape::Box { size, .. } = fit.shape else {
            panic!("a box: {fit:?}");
        };
        let volume: f64 = size.iter().product();
        assert!((volume - 40.0 * 40.0 * 5.0).abs() < 1e-6, "{size:?}");
        // The L fills 700 of the 1600 mm² square round it.
        assert!((fit.fill - 700.0 / 1600.0).abs() < 1e-9, "{}", fit.fill);
    }

    /// An open mesh, a box missing a face, has no inside to fit; nor has an empty one.
    #[test]
    fn an_open_mesh_has_no_fit() {
        let (points, mut triangles) = cuboid([1.0, 2.0, 3.0]);
        triangles.truncate(10);
        assert_eq!(best_fit(&mesh(&points, triangles)), None);
        assert_eq!(best_fit(&Mesh::default()), None);
    }

    /// The smallest circle and ball: on the two points farthest apart when they are a diameter,
    /// through three or four points when not, and on the ends of points on one line.
    #[test]
    fn the_smallest_circle_and_ball_hold_every_point() {
        assert_eq!(enclosing_circle(&[]), None);
        assert_eq!(enclosing_ball(&[]), None);
        let points = [[0.0, 0.0], [4.0, 0.0], [2.0, 1.0], [1.0, -1.0]];
        let (c, r) = enclosing_circle(&points).unwrap();
        assert!((c[0] - 2.0).abs() < 1e-12 && c[1].abs() < 1e-12, "{c:?}");
        assert!((r - 2.0).abs() < 1e-12, "{r}");
        // An equilateral triangle of side 2: the circle through its corners.
        let h = 3f64.sqrt();
        let triangle = [[0.0, 0.0], [2.0, 0.0], [1.0, h]];
        let (c, r) = enclosing_circle(&triangle).unwrap();
        assert!((r - 2.0 / h).abs() < 1e-12, "{r}");
        assert!((c[0] - 1.0).abs() < 1e-12, "{c:?}");
        // Points on one line: the circle on the two at its ends.
        let line = [[0.0, 0.0], [1.0, 1.0], [3.0, 3.0], [2.0, 2.0]];
        let (c, r) = enclosing_circle(&line).unwrap();
        assert!((r - 1.5 * 2f64.sqrt()).abs() < 1e-12, "{r}");
        assert!((c[0] - 1.5).abs() < 1e-12, "{c:?}");
        // A regular tetrahedron's corners: the ball through all four.
        let tetra = [
            [1.0, 1.0, 1.0],
            [1.0, -1.0, -1.0],
            [-1.0, 1.0, -1.0],
            [-1.0, -1.0, 1.0],
        ];
        let (c, r) = enclosing_ball(&tetra).unwrap();
        assert!(length_squared(c) < 1e-24, "{c:?}");
        assert!((r - 3f64.sqrt()).abs() < 1e-12, "{r}");
        // A square's corners, four points in one plane: the ball on its diagonal.
        let square = [
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 2.0, 0.0],
            [0.0, 2.0, 0.0],
        ];
        let (c, r) = enclosing_ball(&square).unwrap();
        assert!(length_squared(sub(c, [1.0, 1.0, 0.0])) < 1e-24, "{c:?}");
        assert!((r - 2f64.sqrt()).abs() < 1e-12, "{r}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
