
    use super::*;
    use crate::kernel::Kernel;

    /// The ASCII bytes `write_surface` writes for `s`.
    fn surface_bytes(s: &Surface) -> Result<Vec<u8>> {
        let mut db = DatabaseWriter::open_for_write(FileType::Ascii);
        db.begin_writing();
        write_surface(s, &mut db, DATABASE_VERSION)?;
        db.end_writing();
        Ok(db.into_bytes())
    }

    /// A lazy surface of extrusion and a lazy cone (no NURB yet) are written with the
    /// NURB their `MakeNurb` gives: the bytes equal those of the same surface with its
    /// NURB made first (upstream's `GetOrCreateGwNurbPointer`). A surface that has its
    /// NURB is written byte for byte as before.
    /// A lazy line (`Line::from_points`, no NURB yet, as upstream's two-point `SmLine`) is
    /// written to a version 32 database (the B-spline part only) with the NURB its
    /// `MakeNurb` gives: the bytes equal those of the same line with its NURB made first
    /// (upstream's `pBSP->SmBSplineCurve::WriteToDB` on the line itself).
    /// A swept surface made with `empty()` has no generator curve: its write names that,
    /// with upstream's `SM_ERR_NULL_POINTER`, as the caller's input.
    #[test]
    fn a_swept_surface_without_generator_names_it() {
        use crate::surface::surf_of_extrusion::SurfOfExtrusion;
        use crate::surface::surf_of_revolution::SurfOfRevolution;
        for s in [
            Surface::from(SurfOfRevolution::empty()),
            Surface::from(SurfOfExtrusion::empty()),
        ] {
            let e = surface_bytes(&s).unwrap_err();
            assert_eq!(
                e.topology_failure(),
                Some(&TopologyFailure::SurfaceWithoutGenerator),
                "{e:?}"
            );
            assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
            assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        }
    }

    /// An edge added and never linked has no edge use: flattening its B-rep names that,
    /// with upstream's `SM_ERR_NULL_POINTER`, as the caller's input, not a defect.
    #[test]
    fn an_edge_without_edge_use_names_it() {
        use crate::geom::object::ObjectRef;
        use crate::math::Point3;
        let mut b = Brep::new();
        let v0 = b.add_vertex(Point3::new(0.0, 0.0, 0.0)).unwrap();
        let v1 = b.add_vertex(Point3::new(1.0, 0.0, 0.0)).unwrap();
        b.add_edge(v0, v1).unwrap();
        let attributes = AttributeStore::default();
        let records = crate::topology::topology::NotifyRecords::default();
        let env = FromBrepEnv {
            attributes: &attributes,
            key_of: &|_: EntityRef| ObjectRef {
                type_code: 0,
                key: ObjectKey(0),
            },
            records: &records,
            curve_key: &|_: EdgeId| ObjectKey(0),
            uv_curve_key: &|_: EdgeuseId| ObjectKey(0),
            surface_key: &|_: FaceId| ObjectKey(0),
        };
        let e = BrepData::from_brep(&Kernel::default(), &b, &env, &mut Vec::new()).unwrap_err();
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::EdgeWithoutEdgeuses),
            "{e:?}"
        );
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert!(!e.is_defect());
    }

    #[test]
    fn a_lazy_line_writes_the_nurb_it_makes_at_version_32() {
        use crate::curve::line::Line;
        let bytes = |c: Curve| -> Result<Vec<u8>> {
            let store = AttributeStore::default();
            let mut all = Vec::new();
            let mut map = BTreeSet::new();
            let mut attrs = AttributeTable {
                store: &store,
                all: &mut all,
                map: &mut map,
            };
            let mut db = DatabaseWriter::open_for_write(FileType::Ascii);
            db.begin_writing();
            write_curve_to_db(
                &Keyed {
                    key: ObjectKey(0),
                    object: c,
                },
                32,
                &mut attrs,
                &mut db,
                false,
            )?;
            db.end_writing();
            Ok(db.into_bytes())
        };
        let lazy = Line::from_points(Vec3::new(1.0, 2.0, 3.0), Vec3::new(4.0, 6.0, 3.0), 3);
        assert!(lazy.base().gw_nurb().is_none());
        let mut made = lazy.clone();
        made.make_nurb().unwrap();
        let want = bytes(Curve::from(made)).unwrap();
        assert_eq!(bytes(Curve::from(lazy)).unwrap(), want);
    }

    #[test]
    fn lazy_surfaces_write_the_nurb_they_make() {
        use crate::geom::extent2d::Extent2d;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::surface::cone::Cone;
        use crate::surface::surf_of_extrusion::SurfOfExtrusion;
        let k = Kernel::default();

        let pw = vec![
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(1.0, 1.0, 0.0, NOW),
            CPoint::new(2.0, 0.0, 0.0, NOW),
            CPoint::new(3.0, 0.5, 0.0, NOW),
        ];
        let gen = NurbCurve::new(pw, 3, vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]).unwrap();
        let gen = Curve::from(BSplineCurve::from_nurb(gen, 3, false));
        let extrusion = SurfOfExtrusion::new(
            &k,
            gen,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 2.0),
            Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            false,
        )
        .unwrap();
        let cone = Cone::new_bounded(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            2.0,
            1.0,
            0.0,
            270.0,
            3.0,
            false,
            false,
            false,
        );
        for lazy in [Surface::from(extrusion), Surface::from(cone)] {
            assert!(
                surface_bytes(&lazy).is_err(),
                "a lazy surface has no NURB to write"
            );
            // the same make on a separate copy: what upstream writes
            let mut made = lazy.clone_for_evaluation().unwrap();
            match made.kind_mut() {
                SurfaceKind::SurfOfExtrusion(s) => s.make_nurb(&k).unwrap(),
                SurfaceKind::Cone(s) => s.make_nurb(&k).unwrap(),
                _ => unreachable!(),
            }
            let want = surface_bytes(&made).unwrap();
            let mut written = lazy.clone_for_evaluation().unwrap();
            make_missing_nurb(&k, &mut written).unwrap();
            assert_eq!(surface_bytes(&written).unwrap(), want);
            // a surface with its NURB: unchanged by make_missing_nurb
            let mut again = made.clone_for_evaluation().unwrap();
            make_missing_nurb(&k, &mut again).unwrap();
            assert_eq!(surface_bytes(&again).unwrap(), want);
        }
    }
    use crate::topology::database_io::fixed16;

    /// A version 42 file as `WriteToFile` writes it (topology only).
    const V42: &str = "Version 42
Healer Version 10
//Brep Starts
1.0000000000000000 0.0000000000000000 0.0000000000000000 - Color
0.0000010000000000 - Brep ZoneTol3d
1 - is Manifold:[1 = is, 0 = isn't]
0 - has Composites:[1 = does, 0 = doesn't]

//Region Data
2 Regions In Brep
0 - Start Region
//Index, Flags, UserId1, UserId2, Number Of Shells, First Shell, Is void Region
0 0 0 0 1 0 0
1 4 7 0 0 1 1

//Shell Data
1 Shells In Brep
//Index, Flags, UserId1, UserId2, 0(Faceuse), Orientation, Number Of Faceuses, Start Faceuse
//Index, Flags, UserId1, UserId2, 1(WireEdge), Edge
//Index, Flags, UserId1, UserId2, 2(Vertex), Vertex
0 0 0 0 0 1 2 0

//Composite Face Data
0 Composite Faces In Brep

//Faceuse Data
2 Faceuses In Brep
//Index, Flags, UserId1, UserId2, Face, Orientation
0 0 0 0 0 1
1 0 0 0 0 0

//Face Data
1 Faces In Brep
//Index, Flags, UserId1, UserId2, Tol, Surface, Outer Loop, # of Loops, Naturally Trimmed
//UMin, UMax, VMin, VMax
0 0 0 0 0.0000010000000000 0 0 1 0
-5.0000000000000000 5.0000000000000000 -1.5000000000000000 3.5000000000000000

//Loop Data
1 Loops In Brep
//Index, Flags, UserId1, UserId2, 0(Edgeuse), # Of Edgeuses, Start Edgeuse
//Index, Flags, UserId1, UserId2, 1(Vertex), Vertex
0 0 0 0 0 2 0

//Composite Edge Data
0 Composite Edges In Brep

//Edgeuse Data
2 Edgeuses In Brep
//Index, Flags, UserId1, UserId2, MateFlags, MateUserId1, MateUserId2, 0(Edge), Edge, Loop, Orientation, UV Curve, Next EU, Mate Next EU
//Index, Flags, UserId1, UserId2, MateFlags, MateUserId1, MateUserId2, 1(Vertex), Vertex, Loop, Orientation, UV Curve
//Index, Flags, UserId1, UserId2, MateFlags, MateUserId1, MateUserId2, 2(Wire Edge), Edge, Shell, Orientation, UV Curve
//Index, Flags, UserId1, UserId2, MateFlags, MateUserId1, MateUserId2, 3(Vertex At Pole), Vertex, Loop, Orientation, UV Curve
0 3 0 0 3 0 0 0 0 0 1 9999999 1 -1
1 0 0 0 0 0 0 0 0 0 0 9999999 0 -2

//Edge Data
1 Edges In Brep
//Index, Flags, UserId1, UserId2, Tol, Curve, Start Vertex, End Vertex, Primary Edgeuse, Param Min, Param Max
0 0 0 0 0.0000010000000000 0 0 0 0 0.0000000000000000 1.0000000000000000

//Vertex Data
1 Vertices In Brep
//Index, Flags, UserId1, UserId2, Tol, X, Y, Z
0 0 0 0 0.0000010000000000 5.0000000000000000 0.0000000000000000 -0.2500000000000000

// UV-Curve Data
0 UV-Curves In Brep

// 3D-Curve Data
0 3D-Curves In Brep

//Surface Data
0 Surfaces In Brep
";

    #[test]
    fn fixed16_matches_percent_16f() {
        assert_eq!(fixed16(0.1), "0.1000000000000000");
        assert_eq!(fixed16(-0.0), "-0.0000000000000000");
        assert_eq!(fixed16(1e-17), "0.0000000000000000");
        assert_eq!(fixed16(123_456_789.123), "123456789.1229999959468842");
        assert_eq!(fixed16(f64::INFINITY), "inf");
        assert_eq!(fixed16(f64::NEG_INFINITY), "-inf");
        assert_eq!(fixed16(f64::NAN), "nan");
    }

    #[test]
    fn ascii_write_reproduces_the_file() -> Result<()> {
        let k = Kernel::default();
        let mut bd = BrepData::read_from_file(&k, V42.as_bytes().to_vec(), FileType::Ascii)?;
        assert_eq!(bd.regions.get(1).map(|r| r.topology.user_index1), Some(7));
        let out = bd.write_to_file(FileType::Ascii)?;
        assert_eq!(String::from_utf8_lossy(&out), V42);
        Ok(())
    }

    #[test]
    fn binary_write_reads_back() -> Result<()> {
        let k = Kernel::default();
        let mut bd = BrepData::read_from_file(&k, V42.as_bytes().to_vec(), FileType::Ascii)?;
        let bin = bd.write_to_file(FileType::Binary)?;
        let mut back = BrepData::read_from_file(&k, bin.clone(), FileType::Binary)?;
        assert_eq!(back.healer_version(), HEALER_VERSION);
        assert_eq!(back.edgeuses.len(), 2);
        assert_eq!(back.edgeuses.get(1).map(|e| e.mate_next_eu), Some(-2));
        assert_eq!(back.vertices.first().map(|v| v.point.z), Some(-0.25));
        assert_eq!(back.write_to_file(FileType::Binary)?, bin);
        let text = back.write_to_file(FileType::Ascii)?;
        assert_eq!(String::from_utf8_lossy(&text), V42);
        Ok(())
    }

    #[test]
    fn indexed_attributes_line() {
        let mut db = DatabaseWriter::open_for_write(FileType::Ascii);
        write_indexed_attributes(&[], &mut db);
        write_indexed_attributes(&[3, 0], &mut db);
        assert_eq!(db.bytes(), b"            0 \n            2 3 0 \n");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
