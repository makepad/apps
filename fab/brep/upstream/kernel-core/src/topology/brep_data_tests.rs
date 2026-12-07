
    use super::*;
    use crate::geom::attribute::{Attribute, Behavior};

    fn ascii_reader(text: &str) -> DatabaseReader {
        let mut db = DatabaseReader::new();
        db.open_for_read(text.as_bytes().to_vec(), FileType::Ascii);
        db
    }

    fn binary_reader(bytes: Vec<u8>) -> DatabaseReader {
        let mut db = DatabaseReader::new();
        db.open_for_read(bytes, FileType::Binary);
        db
    }

    struct Bin(Vec<u8>);
    impl Bin {
        fn l(mut self, v: u64) -> Self {
            self.0.extend(v.to_ne_bytes());
            self
        }
        fn d(mut self, v: f64) -> Self {
            self.0.extend(v.to_ne_bytes());
            self
        }
        fn b(mut self, v: i32) -> Self {
            self.0.extend(v.to_ne_bytes());
            self
        }
    }

    const DISK_HEAD: &str = "//Brep Starts
1.0 0.0 0.0 - Color
0.000001 - Brep Tolerance
0 - Manifold
0 - Allow Composites

//Region Data
1 Regions In Brep
0 - Start Region
//cols
0 1 0 1

//Shell Data
1 Shells In Brep
//a
//b
//c
0 0 1 2 0

//Composite Face Data
0 Composite Faces In Brep

//Faceuse Data
2 Faceuses In Brep
//cols
0 0 1
1 0 0

//Face Data
1 Faces In Brep
//a
//b
0 0.000001 0 0 1 0
-5.0 5.0 -1.5 3.5

//Loop Data
1 Loops In Brep
//a
//b
0 0 2 0

//Composite Edge Data
1 Composite Edges In Brep
//cols
0 2 0 1

//Edgeuse Data
2 Edgeuses In Brep
//a
//b
//c
//d
0 0 0 0 1 0 -1 0
1 0 1 0 1 1 -2 1

//Edge Data
1 Edges In Brep
//cols
0 0.000001 0 0 1 0 2.0 1.0

//Vertex Data
1 Vertices In Brep
//cols
0 0.000001 5.0 0.0 0.0

// UV-Curve Data
0 UV-Curves In Brep

// 3D-Curve Data
0 3D-Curves In Brep

// Surface Data
0 Surfaces In Brep
";

    #[test]
    fn reads_version_30_ascii_topology() {
        let k = Kernel::default();
        let mut store = AttributeStore::new();
        let mut all = Vec::new();
        let mut attrs = AttributeSink::new(&mut store, &mut all, 0);
        let mut db = ascii_reader(DISK_HEAD);
        let bd = BrepData::read_from_db(&k, 30, &mut attrs, &mut db, true).unwrap();
        assert_eq!(bd.color, Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(bd.zone_tol_3d, 0.000001);
        assert_eq!(bd.manifold, 0);
        assert_eq!(bd.data_source_type, DataSourceType::SmLib);
        assert_eq!((bd.num_regions, bd.start_region), (1, 0));
        let r = &bd.regions[0];
        assert_eq!((r.num_shells, r.start_shell, r.is_void), (1, 0, 1));
        assert_eq!(r.topology.flags, 0);
        let s = &bd.shells[0];
        assert_eq!((s.shell_type, s.num_faceuses, s.faceuse_start), (0, 2, 0));
        assert_eq!(bd.faceuses.len(), 2);
        assert_eq!(bd.faceuses[1].orientation, 0);
        let f = &bd.faces[0];
        assert_eq!(f.uv_domain, Extent2d::from_bounds(-5.0, -1.5, 5.0, 3.5));
        assert_eq!(bd.loops[0].num_eu, 2);
        assert_eq!(bd.cedges, vec![1, 2, 0, 1]);
        assert!(bd.cfaces.is_empty());
        assert_eq!(bd.edgeuses[1].next_eu, -2);
        assert_eq!(bd.edgeuses[1].uv_curve, 1);
        // min > max: SetMinMax fails and the zero-filled interval stays
        assert_eq!(bd.edges[0].interval, Extent1d::from_raw(0.0, 0.0));
        assert_eq!(bd.vertices[0].point, Vec3::new(5.0, 0.0, 0.0));
        assert!(bd.uv_curves.is_empty() && bd.surfaces.is_empty());
    }

    #[test]
    fn reads_binary_records_and_attributes() {
        let k = Kernel::default();
        let mut store = AttributeStore::new();
        let existing = store
            .insert(Attribute::new(7, Behavior::StandaloneReference))
            .unwrap();
        let mut all = vec![Some(existing)];
        // version 45, attributes: brep [0], one region, empty everywhere else
        let bytes = Bin(Vec::new())
            .l(1)
            .l(0) // brep attributes: [0]
            .b(1) // manifold
            .b(0) // composites
            .l(1) // regions
            .l(0) // start region
            .l(5) // flags
            .l(6)
            .l(7)
            .l(1) // num shells
            .l(0) // start shell
            .b(0) // void
            .l(1)
            .l(3) // region attributes: [3]
            .l(0) // shells
            .l(0) // cfaces
            .l(0) // faceuses
            .l(0) // faces
            .l(0) // loops
            .l(0) // cedges
            .l(0) // edgeuses
            .l(0) // edges
            .l(0) // vertices
            .l(0) // uv curves
            .l(0) // 3d curves
            .l(0) // surfaces
            .d(0.0);
        let mut db = binary_reader(bytes.0);
        let mut attrs = AttributeSink::new(&mut store, &mut all, 100);
        let bd = BrepData::read_from_db(&k, 45, &mut attrs, &mut db, true).unwrap();
        assert_eq!(bd.attributes, vec![0]);
        assert_eq!(bd.zone_tol_3d, ZONE_TOL_3D); // not read for version > 43
        assert_eq!(bd.regions[0].topology.attributes, vec![3]);
        assert_eq!(bd.regions[0].topology.flags, 5);
        assert_eq!(all.len(), 4);
        assert_eq!(all[0], Some(existing));
        assert!(all[1].is_none() && all[2].is_none() && all[3].is_some());
    }

    #[test]
    fn huge_counts_are_rejected() {
        let k = Kernel::default();
        let mut store = AttributeStore::new();
        let mut all = Vec::new();
        let mut attrs = AttributeSink::new(&mut store, &mut all, 0);
        let bytes = Bin(Vec::new())
            .d(0.0)
            .d(0.0)
            .d(0.0)
            .d(1e-5)
            .b(0)
            .b(0)
            .l(u64::MAX)
            .l(0);
        let mut db = binary_reader(bytes.0);
        assert!(matches!(
            BrepData::read_from_db(&k, 30, &mut attrs, &mut db, false),
            Err(SolidError::InvalidInput { .. })
        ));
        let mut db = binary_reader(Bin(Vec::new()).d(0.0).0);
        assert!(BrepData::read_from_db(&k, 30, &mut attrs, &mut db, false).is_err());
    }

    /// [`DISK_HEAD`] with one bilinear B-spline surface whose last knot ends exactly
    /// at end of data (no trailing newline).
    fn disk_with_surface_at_eof() -> String {
        DISK_HEAD.replace(
            "0 Surfaces In Brep\n",
            "1 Surfaces In Brep\n0 - Surface:\nSurface Type: 15002\n1 1\n1 1\n0\n\
             0 0 0\n1 0 0\n0 1 0\n1 1 1\n0\n0\n1\n1\n0\n0\n1\n1",
        )
    }

    #[test]
    fn last_record_ending_at_eof_reads_fully() {
        let k = Kernel::default();
        let mut store = AttributeStore::new();
        let mut all = Vec::new();
        let mut attrs = AttributeSink::new(&mut store, &mut all, 0);
        let text = disk_with_surface_at_eof();
        assert!(!text.ends_with('\n'));
        let mut db = ascii_reader(&text);
        let bd = BrepData::read_from_db(&k, 30, &mut attrs, &mut db, true).unwrap();
        assert_eq!(bd.surfaces.len(), 1);
        assert_eq!(bd.vertices.len(), 1);
        // the final extraction hit end of data
        assert!(db.in_stream().is_some_and(InputStream::eof));
        // the same stream with a trailing newline reads the same records
        let mut db = ascii_reader(&format!("{text}\n"));
        let bd2 = BrepData::read_from_db(&k, 30, &mut attrs, &mut db, true).unwrap();
        assert_eq!(bd2.surfaces.len(), 1);
        assert_eq!(bd2.vertices, bd.vertices);
    }

    #[test]
    fn huge_count_on_a_failed_ascii_stream_is_rejected() {
        let k = Kernel::default();
        let mut store = AttributeStore::new();
        let mut all = Vec::new();
        let mut attrs = AttributeSink::new(&mut store, &mut all, 0);
        // Vertex count close to the remaining byte count, then end of data: every
        // further record would consume nothing (zero-filled, ~80 bytes each in memory).
        let head = DISK_HEAD.split("//Vertex Data").next().unwrap().to_owned();
        let pad = 1 << 20;
        let text = format!(
            "{head}//Vertex Data\n{pad} Vertices In Brep\n//cols\n{}",
            " ".repeat(pad + 64)
        );
        let mut db = ascii_reader(&text);
        let start = std::time::Instant::now();
        let r = BrepData::read_from_db(&k, 30, &mut attrs, &mut db, true);
        assert!(
            matches!(
                r,
                Err(SolidError::InvalidInput { reason, .. })
                    if reason == "stream ended before all declared records were read"
            ),
            "{r:?}"
        );
        assert!(start.elapsed().as_secs() < 5);
    }

    #[test]
    fn huge_count_on_a_failed_binary_stream_is_rejected() {
        let k = Kernel::default();
        let mut store = AttributeStore::new();
        let mut all = Vec::new();
        let mut attrs = AttributeSink::new(&mut store, &mut all, 0);
        // One composite edge declaring as many items as there are bytes left, then
        // end of data.
        let pad = 1usize << 20;
        let mut bytes = Bin(Vec::new())
            .d(0.0)
            .d(0.0)
            .d(0.0)
            .d(1e-5)
            .b(0)
            .b(0)
            .l(0) // regions
            .l(0) // start region
            .l(0) // shells
            .l(1) // cfaces
            .l(pad as u64) // items of the composite face
            .0;
        bytes.extend(std::iter::repeat_n(0u8, pad));
        let mut db = binary_reader(bytes);
        let r = BrepData::read_from_db(&k, 30, &mut attrs, &mut db, false);
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
        // a huge record count ends the same way
        let mut bytes = Bin(Vec::new())
            .d(0.0)
            .d(0.0)
            .d(0.0)
            .d(1e-5)
            .b(0)
            .b(0)
            .l(pad as u64) // regions
            .l(0)
            .0;
        bytes.extend(std::iter::repeat_n(0u8, pad));
        let mut db = binary_reader(bytes);
        assert!(BrepData::read_from_db(&k, 30, &mut attrs, &mut db, false).is_err());
    }

    #[test]
    fn key_counter_exhaustion_is_rejected() {
        let mut store = AttributeStore::new();
        let mut all = Vec::new();
        // The counter starts at `AttributeSink::new`'s `first_key`, which the
        // `BrepData` readers pass in, so a sink created there has no key to hand out:
        // the last `u64` key would have no successor.
        let mut attrs = AttributeSink::new(&mut store, &mut all, u64::MAX);
        let r = attrs.new_key();
        assert!(
            matches!(
                r,
                Err(SolidError::InvalidInput { operation, reason })
                    if operation == "topology::brep_data::new_key"
                        && reason == "object keys exhausted"
            ),
            "{r:?}"
        );
        // a rejected allocation leaves the counter where it was
        assert_eq!(attrs.next_key(), u64::MAX);
        assert!(attrs.new_key().is_err());
        assert_eq!(attrs.next_key(), u64::MAX);

        // one key before the boundary is still handed out, without wrapping the counter
        let mut attrs = AttributeSink::new(&mut store, &mut all, u64::MAX - 1);
        assert_eq!(attrs.new_key().unwrap(), ObjectKey(u64::MAX - 1));
        assert_eq!(attrs.next_key(), u64::MAX);
        assert!(attrs.new_key().is_err());
        assert_eq!(attrs.next_key(), u64::MAX);

        // normal allocation control
        let mut attrs = AttributeSink::new(&mut store, &mut all, 5);
        assert_eq!(attrs.new_key().unwrap(), ObjectKey(5));
        assert_eq!(attrs.next_key(), 6);
        assert_eq!(attrs.new_key().unwrap(), ObjectKey(6));

        // the readers propagate the sink's failure instead of reusing a key
        let k = Kernel::default();
        let mut db = ascii_reader("Object Type 14033\n1\n1\n0\n3\n0 0 0\n1 1 1\n0\n0\n1\n1\n1 0\n");
        let mut attrs = AttributeSink::new(&mut store, &mut all, u64::MAX);
        let r = read_curve_from_db(&k, 3, 31, &mut attrs, &mut db, true);
        assert!(
            matches!(
                r,
                Err(SolidError::InvalidInput { operation, .. })
                    if operation == "topology::brep_data::new_key"
            ),
            "{r:?}"
        );
        assert_eq!(attrs.next_key(), u64::MAX);
    }

    #[test]
    fn old_curve_types_and_attribute_slots() {
        let k = Kernel::default();
        let mut store = AttributeStore::new();
        let mut all = vec![None];
        let mut attrs = AttributeSink::new(&mut store, &mut all, 0);
        // a version 31 line curve type is SM_ERR
        let mut db = ascii_reader("Object Type 14001\n");
        assert!(
            read_curve_from_db(&k, 3, 31, &mut attrs, &mut db, true).is_err_and(|e| e
                .upstream_status()
                == Some(1001)
                && e.topology_failure()
                    == Some(&TopologyFailure::RecordTypeUnknown { type_code: 14001 }))
        );
        // version 31 B-spline line segment with an attribute index into an empty slot
        let text = "Object Type 14033\n1\n1\n0\n3\n0 0 0\n1 1 1\n0\n0\n1\n1\n1 0\n";
        let mut db = ascii_reader(text);
        let mut store2 = AttributeStore::new();
        let mut all2: Vec<Option<AttributeHandle>> = vec![None];
        let mut attrs2 = AttributeSink::new(&mut store2, &mut all2, 0);
        let c = read_curve_from_db(&k, 3, 31, &mut attrs2, &mut db, true);
        // index 0 is listed: slot 0 got a placeholder, so the curve gets it
        let c = c.unwrap();
        assert_eq!(c.object.type_code(), BSPLINE_CURVE_TYPE);
        assert_eq!(attrs2.store.attributes(c.key).len(), 1);
        // the same record cut before the line's end: the line skip fails, so no placeholder
        // is made and the listed slot stays empty
        let mut db = ascii_reader(text.trim_end_matches('\n'));
        let mut store3 = AttributeStore::new();
        let mut all3: Vec<Option<AttributeHandle>> = vec![None];
        let mut attrs3 = AttributeSink::new(&mut store3, &mut all3, 0);
        assert!(read_curve_from_db(&k, 3, 31, &mut attrs3, &mut db, true)
            .is_err_and(|e| e.upstream_status() == Some(1006)
                && e.topology_failure() == Some(&TopologyFailure::AttributeSlotEmpty)));
    }

    #[test]
    fn read_from_file_headers() {
        let k = Kernel::default();
        let text = format!("Version 45\nHealer Version 3\n{EMPTY_ASCII_BODY}");
        // version 45 without attributes: no tolerance read
        let bd = BrepData::read_from_file(&k, text.into_bytes(), FileType::Ascii);
        let bd = bd.unwrap();
        assert_eq!(bd.healer_version(), 3);
        // DISK_HEAD's records have no flags, which version 45 records have: the stream
        // fails and the shell count is never stored (upstream's lCount is left
        // uninitialised, #2058)
        let text = format!("Version 45\nHealer Version 3\n{DISK_HEAD}");
        assert!(matches!(
            BrepData::read_from_file(&k, text.into_bytes(), FileType::Ascii),
            Err(SolidError::InvalidInput { .. })
        ));
        let bd = BrepData::read_from_file(&k, DISK_HEAD.as_bytes().to_vec(), FileType::Ascii);
        assert_eq!(bd.unwrap().healer_version(), 0);
        let mut d = BrepData::default();
        assert_eq!(d.manifold, 0);
        d.set_healer_version(9);
        assert_eq!(d.healer_version(), 9);
        assert_eq!(DataSourceType::Alias.code(), 14);
        assert_eq!(RegionData::default().start_shell, UNDEF_ULONG);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
