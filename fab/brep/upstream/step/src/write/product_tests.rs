
    use super::*;
    use crate::p21;
    use crate::write::real;

    #[test]
    fn numbers_and_strings() {
        assert_eq!(real(1.0), "1.0");
        assert_eq!(real(1e-6), "1.E-6");
        assert_eq!(real(-2.5e20), "-2.5E20");
        assert_eq!(real(3.0e100), "3.E100");
        assert_eq!(string("it's"), "'it''s'");
        assert_eq!(string("é"), "'\\X2\\00E9\\X0\\'");
        let ex = p21::parse(&format!("ISO-10303-21;DATA;#1=A({},{});ENDSEC;END-ISO-10303-21;", string("a'b\\é"), real(1e-6))).unwrap();
        let p = ex.get(1).unwrap().params();
        assert_eq!(p[0].as_str(), Some("a'b\\é"));
        assert_eq!(p[1].as_f64(), Some(1e-6));
        // Names of several non-ASCII characters in a row read back whole (#2344).
        for name in ["圆角", "凸台-拉伸7", "ネジ穴", "Gehäuse 😀"] {
            let ex = p21::parse(&format!("ISO-10303-21;DATA;#1=A({});ENDSEC;END-ISO-10303-21;", string(name))).unwrap();
            assert_eq!(ex.get(1).unwrap().params()[0].as_str(), Some(name));
        }
    }

    /// Each protocol declares its own schema, context and definition and parses back; AP203
    /// edition 2 leaves colours and layers out, and the default is AP242 as before.
    #[test]
    fn schema_variants_write_their_headers() {
        let bx = solidcore_ops::make_box([0.0; 3], [10.0, 20.0, 5.0]).unwrap();
        let (record, _) = bx.to_record().unwrap();
        let write = |schema: StepSchema| {
            let colour = Colour { rgb: [1.0, 0.5, 0.0], opacity: 1.0, name: "Orange".into() };
            let body = ExportBody { name: "Block".into(), record: &record, color: Some(colour.clone()), faces: vec![(0, colour)], layer: "Shell".into(), material: None };
            bodies(vec![body], &Header { file_name: "block.step".into(), schema, ..Default::default() }).unwrap()
        };
        let expected = [
            (
                StepSchema::Ap242,
                "FILE_SCHEMA(('AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF { 1 0 10303 442 1 1 4 }'));",
                "APPLICATION_CONTEXT('managed model based 3d engineering')",
                "'ap242_managed_model_based_3d_engineering',2014,",
            ),
            (
                StepSchema::Ap214,
                "FILE_SCHEMA(('AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }'));",
                "APPLICATION_CONTEXT('core data for automotive mechanical design processes')",
                "'automotive_design',2000,",
            ),
            (
                StepSchema::Ap203Ed2,
                "FILE_SCHEMA(('AP203_CONFIGURATION_CONTROLLED_3D_DESIGN_OF_MECHANICAL_PARTS_AND_ASSEMBLIES_MIM_LF { 1 0 10303 403 1 1 4 }'));",
                "APPLICATION_CONTEXT('configuration controlled 3d designs of mechanical parts and assemblies')",
                "'ap203_configuration_controlled_3d_design_of_mechanical_parts_and_assemblies',2011,",
            ),
        ];
        for (schema, file_schema, context, protocol) in expected {
            let text = write(schema);
            assert_eq!(text.matches("FILE_SCHEMA(").count(), 1, "{schema:?}");
            assert!(text.contains(file_schema), "{schema:?}: {}", text.lines().nth(4).unwrap_or_default());
            assert!(text.contains(context) && text.contains(protocol), "{schema:?}: its context and protocol definition");
            assert_eq!(p21::parse(&text).map(|_| ()).map_err(|e| e.to_string()), Ok(()), "{schema:?} parses");
            assert_eq!(text.matches("MANIFOLD_SOLID_BREP('Block'").count(), 1, "{schema:?}: the body is written");
            let presentation = schema != StepSchema::Ap203Ed2;
            for entity in ["COLOUR_RGB(", "STYLED_ITEM(", "MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION(", "PRESENTATION_LAYER_ASSIGNMENT("] {
                assert_eq!(text.contains(entity), presentation, "{schema:?}: {entity}");
            }
        }
        assert_eq!(Header::default().schema, StepSchema::Ap242);
        let default = bodies(vec![ExportBody { name: "Block".into(), record: &record, color: None, faces: Vec::new(), layer: String::new(), material: None }], &Header::default()).unwrap();
        assert!(default.contains("FILE_SCHEMA(('AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF { 1 0 10303 442 1 1 4 }'));\nENDSEC;\nDATA;\n"));
    }

    /// A solidcore box and a cut cylinder written in one call: one part with two named solids,
    /// AP242, and the errors for nothing to write.
    #[test]
    fn solidcore_bodies_write_as_one_part() {
        let bx = solidcore_ops::make_box([0.0; 3], [10.0, 20.0, 5.0]).unwrap();
        let cyl = solidcore_ops::make_cylinder([30.0, 0.0, 0.0], 2.0, 8.0).unwrap();
        let text = solidcore_bodies(&[("Block", &bx), ("Pin", &cyl)], &Header { file_name: "parts.step".into(), ..Default::default() }).unwrap();
        assert!(text.contains("AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF"));
        assert_eq!(text.matches("MANIFOLD_SOLID_BREP(").count(), 2, "{text}");
        assert!(text.contains("MANIFOLD_SOLID_BREP('Block'") && text.contains("MANIFOLD_SOLID_BREP('Pin'"));
        assert!(text.contains("PRODUCT('','parts'"));
        assert_eq!(solidcore_bodies(&[], &Header::default()), Err(ExportError::Nothing));
    }

    /// The edition is what the file says of itself, its schema identifier and the protocol's year:
    /// every other line is the Edition 1 file's, which is what is written unless asked otherwise.
    #[test]
    fn a_later_edition_changes_only_what_the_file_declares() {
        let bx = solidcore_ops::make_box([0.0; 3], [10.0, 20.0, 5.0]).unwrap();
        let write = |edition| solidcore_bodies(&[("Block", &bx)], &Header { file_name: "block.step".into(), edition, ..Default::default() }).unwrap();
        let first = write(Ap242Edition::First);
        assert_eq!(solidcore_bodies(&[("Block", &bx)], &Header { file_name: "block.step".into(), ..Default::default() }).unwrap(), first);
        for (edition, version, year) in [(Ap242Edition::Second, 3, 2020), (Ap242Edition::Third, 4, 2022), (Ap242Edition::Fourth, 7, 2025)] {
            let later = write(edition);
            assert_eq!(first.lines().count(), later.lines().count());
            let changed: Vec<_> = first.lines().zip(later.lines()).filter(|(a, b)| a != b).map(|(_, b)| b).collect();
            let [schema, protocol] = changed[..] else { panic!("{edition:?}: {changed:?}") };
            assert_eq!(schema, format!("FILE_SCHEMA(('AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF {{ 1 0 10303 442 {version} 1 4 }}'));"));
            assert!(protocol.contains("APPLICATION_PROTOCOL_DEFINITION(") && protocol.contains(&format!(",{year},")), "{protocol}");
        }
    }

    /// A face's surface is written once, for the face and for the curves of all its edges: a
    /// box's six planes, not again for each of the 24 uses of its edges.
    #[test]
    fn a_faces_surface_is_written_once() {
        let bx = solidcore_ops::make_box([0.0; 3], [10.0, 20.0, 5.0]).unwrap();
        let (record, _) = bx.to_record().unwrap();
        let mut w = Writer::default();
        let mut g = GeomWriter::new(&mut w);
        topology::brep(&mut g, &record, "Block").unwrap();
        assert_eq!(g.surfaces_written, 6);
        let text = solidcore_bodies(&[("Block", &bx)], &Header::default()).unwrap();
        assert_eq!(text.matches("=PCURVE(").count(), 24, "{text}");
    }

    /// An assembly placing a part (a box) once by `m` in an empty root.
    fn placed(m: [[f64; 4]; 4]) -> Result<String> {
        let bx = solidcore_ops::make_box([0.0; 3], [1.0, 2.0, 3.0]).unwrap();
        let (record, _) = bx.to_record().unwrap();
        let part = ExportProduct {
            part_number: String::new(),
            revision: String::new(),
            name: "Part".into(),
            bodies: vec![ExportBody { name: "B".into(), record: &record, color: None, faces: Vec::new(), layer: String::new(), material: None }],
            children: vec![],
        };
        let root = ExportProduct {
            part_number: String::new(),
            revision: String::new(),
            name: "Root".into(),
            bodies: vec![],
            children: vec![(1, m, String::new())],
        };
        products(&[root, part], 0, &Header::default())
    }

    const IDENTITY: [[f64; 4]; 4] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

    /// A rotation about z by a quarter turn and a translation is rigid and writes.
    #[test]
    fn a_rotation_and_translation_writes() {
        let m = [[0.0, 1.0, 0.0, 0.0], [-1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [50.0, -3.0, 7.0, 1.0]];
        let text = placed(m).unwrap();
        assert!(text.contains("NEXT_ASSEMBLY_USAGE_OCCURRENCE("), "{text}");
        assert!(placed(IDENTITY).is_ok());
    }

    /// A z axis that is not the unit x × y is refused, though x and y are a rotation's and z lies
    /// along x × y enough for `(x × y)·z` to pass: `[100, 0, 1]` and `[0, 0, 2]` were written as
    /// placement axes.
    #[test]
    fn a_z_axis_that_is_not_x_cross_y_is_not_rigid() {
        for z in [[100.0, 0.0, 1.0], [0.0, 0.0, 2.0], [0.0, 1e-3, 1.0]] {
            let mut m = IDENTITY;
            m[2] = [z[0], z[1], z[2], 0.0];
            assert_eq!(placed(m), Err(ExportError::NotRigid), "{z:?}");
        }
    }

    /// A homogeneous bottom row other than `0 0 0 1` (column-major: `m[0..3][3]` and `m[3][3]`) is
    /// refused: it was dropped, and the part written at an identity placement.
    #[test]
    fn a_non_affine_matrix_is_not_rigid() {
        for (col, v) in [(3, 2.0), (3, 0.0), (0, 0.5), (1, -1e-3), (2, 1.0)] {
            let mut m = IDENTITY;
            if let Some(slot) = m.get_mut(col).and_then(|c| c.get_mut(3)) {
                *slot = v;
            }
            assert_eq!(placed(m), Err(ExportError::NotRigid), "m[{col}][3] = {v}");
        }
    }

    /// A body only in a product the root does not reach is not written, so there is nothing to
    /// export: it wrote a file with no body.
    #[test]
    fn a_body_the_root_does_not_reach_is_nothing_to_export() {
        let bx = solidcore_ops::make_box([0.0; 3], [1.0, 2.0, 3.0]).unwrap();
        let (record, _) = bx.to_record().unwrap();
        let root = ExportProduct { part_number: String::new(), revision: String::new(), name: "Root".into(), bodies: vec![], children: vec![] };
        let stray = ExportProduct {
            part_number: String::new(),
            revision: String::new(),
            name: "Stray".into(),
            bodies: vec![ExportBody { name: "B".into(), record: &record, color: None, faces: Vec::new(), layer: String::new(), material: None }],
            children: vec![],
        };
        let list = [root, stray];
        let err = products(&list, 0, &Header::default()).unwrap_err();
        assert_eq!(err, ExportError::Nothing);
        assert_eq!(err.to_string(), "nothing to export");
        // From the product that holds it, it writes.
        assert!(products(&list, 1, &Header::default()).is_ok());
    }

    /// The header names no application: a default header writes empty fields, and every field is
    /// written as the caller gives it.
    #[test]
    fn the_header_is_the_callers() {
        let bx = solidcore_ops::make_box([0.0; 3], [1.0, 2.0, 3.0]).unwrap();
        let text = solidcore_bodies(&[("Block", &bx)], &Header::default()).unwrap();
        assert!(text.contains("FILE_DESCRIPTION((''),'2;1');\nFILE_NAME('','',(''),(''),'','','');\n"), "{text}");
        assert!(!text.contains("SolidCraft"), "{text}");
        let header = Header {
            part_number: String::new(),
            revision: String::new(),
            file_name: "f.step".into(),
            time_stamp: "2026-11-12T00:00:00".into(),
            author: "a".into(),
            organization: "o".into(),
            description: "d".into(),
            preprocessor_version: "p".into(),
            originating_system: "s".into(),
            edition: Ap242Edition::First,
            schema: StepSchema::Ap242,
        };
        let text = solidcore_bodies(&[("Block", &bx)], &header).unwrap();
        assert!(text.contains("FILE_DESCRIPTION(('d'),'2;1');\nFILE_NAME('f.step','2026-11-12T00:00:00',('a'),('o'),'p','s','');\n"), "{text}");
    }

    /// A box's record, and a body of it named `name`.
    fn box_record() -> Brep {
        solidcore_ops::make_box([0.0; 3], [1.0, 2.0, 3.0]).unwrap().to_record().unwrap().0
    }
    fn body<'a>(name: &str, record: &'a Brep) -> ExportBody<'a> {
        ExportBody { name: name.into(), record, color: None, faces: Vec::new(), layer: String::new(), material: None }
    }

    /// Each layer is one `PRESENTATION_LAYER_ASSIGNMENT` naming the solids of every body on it, in
    /// any product; a body with no layer is on none, and a blank name is no layer.
    #[test]
    fn bodies_on_a_layer_are_assigned_to_it() {
        let record = box_record();
        let on = |name: &str, layer: &str| ExportBody { layer: layer.into(), ..body(name, &record) };
        let list = [
            ExportProduct {
                part_number: String::new(),
                revision: String::new(),
                name: "Root".into(),
                bodies: vec![on("A", "Panels"), on("B", "Frame/Rails"), on("C", ""), on("D", "  ")],
                children: vec![(1, IDENTITY, String::new())],
            },
            ExportProduct {
                part_number: String::new(),
                revision: String::new(),
                name: "Child".into(),
                bodies: vec![on("E", "Panels")],
                children: vec![],
            },
        ];
        let text = products(&list, 0, &Header::default()).unwrap();
        let ex = p21::parse(&text).unwrap();
        let solid = |name: &str| {
            ex.entities
                .iter()
                .find(|(_, e)| e.name() == "MANIFOLD_SOLID_BREP" && e.params().first().and_then(p21::Param::as_str) == Some(name))
                .map(|(id, _)| *id)
                .unwrap()
        };
        let mut layers: Vec<(String, Vec<u64>)> = ex
            .entities
            .values()
            .filter(|e| e.name() == "PRESENTATION_LAYER_ASSIGNMENT")
            .map(|e| {
                let name = e.params().first().and_then(p21::Param::as_str).unwrap().to_string();
                let items = e.params().get(2).and_then(p21::Param::as_list).unwrap().iter().filter_map(p21::Param::as_ref_id).collect();
                (name, items)
            })
            .collect();
        layers.sort();
        assert_eq!(layers, vec![("Frame/Rails".to_string(), vec![solid("B")]), ("Panels".to_string(), vec![solid("A"), solid("E")])]);
    }

    #[test]
    fn exported_face_names_follow_record_faces_and_keep_body_names() {
        let mut record = box_record();
        let solidcore_record::brep::Shell::Faces { faces, .. } = &mut record.shells[0] else { panic!("box shell") };
        faces.reverse();
        let list = [
            ExportProduct {
                part_number: String::new(),
                revision: String::new(),
                name: "Root".into(),
                bodies: vec![body("Air", &record), body("Steel", &record)],
                children: vec![(1, IDENTITY, String::new())],
            },
            ExportProduct {
                part_number: String::new(),
                revision: String::new(),
                name: "Insert".into(),
                bodies: vec![body("Magnet", &record)],
                children: vec![],
            },
        ];
        let header = Header::default();
        let original = products_with_face_ids(&list, 0, &header).unwrap();
        let written = products_with_face_names(&list, 0, &header, |product, body, face| match (product, body, face) {
            (0, 0, 2 | 4) => "outer".into(),
            (1, 0, 1) => "probe's face".into(),
            _ => String::new(),
        })
        .unwrap();
        let ids = &original.face_ids;
        let mut expected = original.text;
        for (id, encoded) in [(ids[0][0][2], "outer"), (ids[0][0][4], "outer"), (ids[1][0][1], "probe''s face")] {
            let prefix = format!("#{id}=ADVANCED_FACE(''");
            assert!(expected.contains(&prefix));
            expected = expected.replace(&prefix, &format!("#{id}=ADVANCED_FACE('{encoded}'"));
        }
        assert_eq!(written.face_ids, *ids);
        assert_eq!(written.text, expected);
    }

    #[test]
    fn face_ids_keep_product_body_and_record_order() {
        let mut record = box_record();
        let solidcore_record::brep::Shell::Faces { faces, .. } = &mut record.shells[0] else { panic!("box shell") };
        faces.reverse();
        let order: Vec<_> = faces.iter().map(|face| face.face as usize).collect();
        let list = [
            ExportProduct {
                part_number: String::new(),
                revision: String::new(),
                name: "Unused".into(),
                bodies: vec![body("Unused", &record)],
                children: vec![],
            },
            ExportProduct {
                part_number: String::new(),
                revision: String::new(),
                name: "Root".into(),
                bodies: vec![body("First", &record), body("Second", &record)],
                children: vec![(2, IDENTITY, String::new())],
            },
            ExportProduct {
                part_number: String::new(),
                revision: String::new(),
                name: "Child".into(),
                bodies: vec![body("Third", &record)],
                children: vec![],
            },
        ];
        let written = products_with_face_ids(&list, 1, &Header::default()).unwrap();
        assert_eq!(written.text, products(&list, 1, &Header::default()).unwrap());
        assert_eq!(written.face_ids.iter().map(Vec::len).collect::<Vec<_>>(), vec![0, 2, 1]);
        let ex = p21::parse(&written.text).unwrap();
        let mut unique = std::collections::BTreeSet::new();
        for ids in written.face_ids.iter().flatten() {
            assert_eq!(ids.len(), 6);
            for &id in ids {
                assert!(unique.insert(id), "each body owns its written face");
                assert_eq!(ex.get(id).unwrap().name(), "ADVANCED_FACE");
            }
            // Faces are written in shell traversal order, not record order.
            let traversal: Vec<_> = order.iter().map(|&index| ids[index]).collect();
            assert!(traversal.windows(2).all(|pair| pair[0] < pair[1]));
        }
    }

    #[test]
    fn edge_ids_name_the_edge_curve_of_each_record_edge() {
        let record = box_record();
        let list = [
            ExportProduct {
                part_number: String::new(),
                revision: String::new(),
                name: "Unused".into(),
                bodies: vec![body("Unused", &record)],
                children: vec![],
            },
            ExportProduct {
                part_number: String::new(),
                revision: String::new(),
                name: "Root".into(),
                bodies: vec![body("First", &record), body("Second", &record)],
                children: vec![],
            },
        ];
        let written = products_with_face_ids(&list, 1, &Header::default()).unwrap();
        assert_eq!(written.edge_ids.iter().map(Vec::len).collect::<Vec<_>>(), vec![0, 2]);
        let ex = p21::parse(&written.text).unwrap();
        let param = |id: u64, at: usize| ex.get(id).and_then(|e| e.params().get(at));
        let point = |vertex: u64| -> [f64; 3] {
            let xyz = param(param(vertex, 1).unwrap().as_ref_id().unwrap(), 1).unwrap().as_list().unwrap();
            [0, 1, 2].map(|i| xyz[i].as_f64().unwrap())
        };
        let mut unique = std::collections::BTreeSet::new();
        for ids in written.edge_ids.iter().flatten() {
            assert_eq!(ids.len(), record.edges.len());
            for (edge, &id) in record.edges.iter().zip(ids) {
                assert!(unique.insert(id), "each body owns its written edge");
                assert_eq!(ex.get(id).unwrap().name(), "EDGE_CURVE");
                // The EDGE_CURVE runs from the record edge's start vertex to its end vertex.
                for (at, v) in [(1, edge.vertices[0]), (2, edge.vertices[1])] {
                    let written = point(param(id, at).unwrap().as_ref_id().unwrap());
                    let own = record.vertices[v as usize].point;
                    assert!((0..3).all(|i| (written[i] - own[i]).abs() < 1e-12), "edge end {written:?} is the record's {own:?}");
                }
            }
        }
    }

    #[test]
    fn vertex_ids_name_the_vertex_point_of_each_record_vertex() {
        let record = box_record();
        let list = [ExportProduct {
            part_number: String::new(),
            revision: String::new(),
            name: "Root".into(),
            bodies: vec![body("First", &record), body("Second", &record)],
            children: vec![],
        }];
        let written = products_with_face_ids(&list, 0, &Header::default()).unwrap();
        assert_eq!(written.vertex_ids.iter().map(Vec::len).collect::<Vec<_>>(), vec![2]);
        let ex = p21::parse(&written.text).unwrap();
        let param = |id: u64, at: usize| ex.get(id).and_then(|e| e.params().get(at));
        let mut unique = std::collections::BTreeSet::new();
        for (ids, edges) in written.vertex_ids.iter().flatten().zip(written.edge_ids.iter().flatten()) {
            assert_eq!(ids.len(), record.vertices.len());
            for (vertex, &id) in record.vertices.iter().zip(ids) {
                assert!(unique.insert(id), "each body owns its written vertex");
                assert_eq!(ex.get(id).unwrap().name(), "VERTEX_POINT");
                let xyz = param(param(id, 1).unwrap().as_ref_id().unwrap(), 1).unwrap().as_list().unwrap();
                assert!((0..3).all(|i| (xyz[i].as_f64().unwrap() - vertex.point[i]).abs() < 1e-12));
            }
            // The same VERTEX_POINTs the body's EDGE_CURVEs end at.
            for (edge, &curve) in record.edges.iter().zip(edges) {
                for (at, v) in [(1, edge.vertices[0]), (2, edge.vertices[1])] {
                    assert_eq!(param(curve, at).unwrap().as_ref_id(), Some(ids[v as usize]));
                }
            }
        }
    }

    /// Each solid representation's context and the names of the solids it lists, in file order.
    fn solids_by_context(text: &str) -> Vec<(Option<f64>, Vec<String>)> {
        let ex = p21::parse(text).unwrap();
        let mut reps: Vec<_> = ex.entities.iter().filter(|(_, e)| e.name() == "ADVANCED_BREP_SHAPE_REPRESENTATION").collect();
        reps.sort_by_key(|(id, _)| **id);
        reps.into_iter()
            .map(|(_, e)| {
                let p = e.params();
                let names = p[1]
                    .as_list()
                    .unwrap()
                    .iter()
                    .filter_map(|i| ex.get(i.as_ref_id()?))
                    .filter(|s| s.name() == "MANIFOLD_SOLID_BREP")
                    .map(|s| s.params()[0].as_str().unwrap().to_string())
                    .collect();
                (crate::units::context(&ex, p[2].as_ref_id().unwrap()).uncertainty, names)
            })
            .collect()
    }

    /// Each body is written in a context that states its own accuracy, not the loosest of the
    /// bodies beside it: a box beside a box with an edge 0.3 mm off its faces was written as good
    /// to 0.3 mm, and a reader took both as only that good (an Insert Design of the two read the
    /// first back at 0.3 mm). The file's context still states the loosest, runs of bodies as
    /// accurate share a context, and a file whose bodies are all as accurate has the one context
    /// it had.
    #[test]
    fn each_body_is_written_in_a_context_of_its_own_accuracy() {
        let tight = box_record();
        let own = accuracy(&tight);
        let mut loose = box_record();
        loose.edges[0].tolerance = 0.3;
        let text =
            bodies(vec![body("Tight", &tight), body("Loose", &loose), body("Twin", &tight), body("Third", &tight)], &Header::default()).unwrap();
        // Runs of bodies, each in the context of its accuracy, written last run first (the order
        // SolidCraft's reader meets them in is the reverse); the two tight runs share a context.
        let strings = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(
            solids_by_context(&text),
            vec![(Some(own), strings(&["Twin", "Third"])), (Some(0.3), strings(&["Loose"])), (Some(own), strings(&["Tight"]))],
            "{text}"
        );
        assert_eq!(text.matches("GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT(").count(), 2, "{text}");
        let ex = p21::parse(&text).unwrap();
        let shape = ex.entities.values().find(|e| e.name() == "SHAPE_REPRESENTATION").unwrap();
        assert_eq!(crate::units::context(&ex, shape.params()[2].as_ref_id().unwrap()).uncertainty, Some(0.3));
        // All as accurate: one context, as before.
        let text = bodies(vec![body("Tight", &tight), body("Twin", &tight)], &Header::default()).unwrap();
        assert_eq!(solids_by_context(&text), vec![(Some(own), strings(&["Tight", "Twin"]))]);
        assert_eq!(text.matches("GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT(").count(), 1, "{text}");
    }

    /// `levels` products in a chain, each placing the next twice (a shared child), the last
    /// holding a box.
    fn shared_chain(record: &Brep, levels: usize) -> Vec<ExportProduct<'_>> {
        (0..levels)
            .map(|i| {
                let last = i + 1 == levels;
                ExportProduct {
                    part_number: String::new(),
                    revision: String::new(),
                    name: format!("P{i}"),
                    bodies: if last { vec![body("B", record)] } else { vec![] },
                    children: if last { vec![] } else { vec![(i + 1, IDENTITY, String::new()), (i + 1, IDENTITY, String::new())] },
                }
            })
            .collect()
    }

    /// A tree that shares its children is checked once per product: the walk enters a product at
    /// most once per product and child reference, not once per path. 20 levels, each placing the
    /// next twice, have 2^19 paths (the old walk entered 2^20 - 1 times, and took hours from 40
    /// levels); 65 levels (2^64 paths) are allowed and 66 refused as too deep, as before.
    #[test]
    fn a_shared_tree_is_checked_in_linear_time() {
        let record = box_record();
        for levels in [20, 65, 66] {
            let tree = shared_chain(&record, levels);
            let references: usize = tree.iter().map(|p| p.children.len()).sum();
            let (bad, visits) = walk_tree(&tree, 0);
            assert_eq!(bad, levels > 65, "{levels}");
            assert!(visits <= tree.len() + references, "{levels} levels: {visits} visits");
        }
        // The writer itself: 65 products, 128 occurrences.
        let text = products(&shared_chain(&record, 65), 0, &Header::default()).unwrap();
        assert_eq!(text.matches("NEXT_ASSEMBLY_USAGE_OCCURRENCE(").count(), 128);
        assert_eq!(products(&shared_chain(&record, 66), 0, &Header::default()), Err(ExportError::Recursive));
    }

    /// A product reached first near the root and again deeper counts its levels from the deeper
    /// place: a 30-level chain under the root, reached again through 34 more levels, makes 65
    /// levels (allowed); through 35, 66 (refused). A cycle is refused.
    #[test]
    fn a_shared_product_counts_its_levels_where_it_is_deepest() {
        let record = box_record();
        let tree = |m: usize| -> Vec<ExportProduct<'_>> {
            let mut list = vec![ExportProduct {
                part_number: String::new(),
                revision: String::new(),
                name: "Root".into(),
                bodies: vec![],
                children: vec![(1, IDENTITY, String::new()), (31, IDENTITY, String::new())],
            }];
            for i in 1..=30 {
                let children = if i == 30 { vec![] } else { vec![(i + 1, IDENTITY, String::new())] };
                list.push(ExportProduct {
                    part_number: String::new(),
                    revision: String::new(),
                    name: format!("X{i}"),
                    bodies: if i == 30 { vec![body("B", &record)] } else { vec![] },
                    children,
                });
            }
            for j in 0..m {
                let next = if j + 1 == m { 1 } else { 32 + j };
                list.push(ExportProduct {
                    part_number: String::new(),
                    revision: String::new(),
                    name: format!("Y{j}"),
                    bodies: vec![],
                    children: vec![(next, IDENTITY, String::new())],
                });
            }
            list
        };
        assert!(!recursive(&tree(34), 0));
        assert!(recursive(&tree(35), 0));
        let mut cycle = tree(3);
        if let Some(last) = cycle.get_mut(30) {
            last.children.push((31, IDENTITY, String::new()));
        }
        assert!(recursive(&cycle, 0));
    }

    /// A body whose record has no face writes no shape, so it is nothing to export.
    #[test]
    fn a_body_with_no_face_is_nothing_to_export() {
        let full = box_record();
        let empty = Brep { regions: vec![], shells: vec![], faces: vec![], edges: vec![], vertices: vec![], ..full.clone() };
        let header = Header::default();
        let err = bodies(vec![body("Empty", &empty)], &header).unwrap_err();
        assert_eq!(err, ExportError::Nothing);
        assert_eq!(err.to_string(), "nothing to export");
        assert!(bodies(vec![body("Empty", &empty), body("Box", &full)], &header).is_ok());
    }

    /// An unnamed occurrence of a blank-named product is named after the product as written,
    /// `Part:1`, not `:1`.
    #[test]
    fn an_unnamed_occurrence_of_a_blank_product_is_named_part() {
        let record = box_record();
        let list = [
            ExportProduct {
                part_number: String::new(),
                revision: String::new(),
                name: "Root".into(),
                bodies: vec![],
                children: vec![(1, IDENTITY, String::new())],
            },
            ExportProduct {
                part_number: String::new(),
                revision: String::new(),
                name: " ".into(),
                bodies: vec![body("B", &record)],
                children: vec![],
            },
        ];
        let text = products(&list, 0, &Header::default()).unwrap();
        assert!(text.contains("PRODUCT('','Part'"), "{text}");
        assert!(text.contains("NEXT_ASSEMBLY_USAGE_OCCURRENCE('Part:1','Part:1'"), "{text}");
    }

    /// A colour component or opacity that is not a number from 0 to 1 is refused (it was written
    /// as `0.` or out of range), and so is a face colour for a face the record does not have (it
    /// was dropped).
    #[test]
    fn bad_colours_and_faces_are_refused() {
        let record = box_record();
        let faces = record.faces.len();
        let ok = Colour { rgb: [0.0, 0.5, 1.0], opacity: 0.25, name: String::new() };
        let with = |color: Option<Colour>, face: Vec<(usize, Colour)>| {
            bodies(
                vec![ExportBody { name: "B".into(), record: &record, color, faces: face, layer: String::new(), material: None }],
                &Header::default(),
            )
        };
        assert!(with(Some(ok.clone()), vec![(faces - 1, ok.clone())]).is_ok());
        for bad in [[f32::NAN, 0.0, 0.0], [1.5, 0.0, 0.0], [0.0, -0.1, 0.0], [0.0, 0.0, f32::INFINITY]] {
            let c = Colour { rgb: bad, ..ok.clone() };
            assert_eq!(with(Some(c.clone()), vec![]), Err(ExportError::Colour { name: "B".into() }), "{bad:?}");
            assert_eq!(with(None, vec![(0, c)]), Err(ExportError::Colour { name: "B".into() }), "face {bad:?}");
        }
        for opacity in [f32::NAN, 2.0, -1.0] {
            assert_eq!(with(Some(Colour { opacity, ..ok.clone() }), vec![]), Err(ExportError::Colour { name: "B".into() }), "{opacity}");
        }
        assert_eq!(with(None, vec![(faces, ok.clone())]), Err(ExportError::Face { name: "B".into(), face: faces, faces }));
    }

    /// A see-through look states its transparency inside a rendering style, as the CAx-IF
    /// recommended practice for colours has it (#33772): `SURFACE_STYLE_TRANSPARENT` is a
    /// rendering-properties member, and a side style that lists it directly is dropped by readers
    /// that follow the schema. The record reader reads transparency only under a rendering style,
    /// so reading it back proves where the writer put it.
    #[test]
    fn see_through_transparency_is_written_inside_a_rendering_style() {
        let record = box_record();
        let glass = Colour { rgb: [0.1, 0.2, 0.6], opacity: 0.5, name: String::new() };
        let with_colour = |colour: Colour| {
            bodies(
                vec![ExportBody { name: "B".into(), record: &record, color: Some(colour), faces: Vec::new(), layer: String::new(), material: None }],
                &Header::default(),
            )
            .unwrap()
        };
        let text = with_colour(glass.clone());
        assert_eq!(text.matches("SURFACE_STYLE_TRANSPARENT(").count(), 1, "{text}");
        assert!(text.contains("SURFACE_STYLE_RENDERING_WITH_PROPERTIES(.NORMAL_SHADING.,"), "{text}");
        let ex = solidcore_record::step::p21::parse(&text).unwrap();
        let structure = solidcore_record::step::product::read(&ex).unwrap();
        let transparencies: Vec<f64> = structure.styles.iter().flat_map(|item| item.surface.iter()).filter_map(|style| style.transparency).collect();
        assert_eq!(transparencies, [0.5], "{:?}", structure.styles);
        // An opaque body writes neither a transparency nor a rendering style.
        let opaque = with_colour(Colour { opacity: 1.0, ..glass });
        assert!(!opaque.contains("SURFACE_STYLE_TRANSPARENT"), "{opaque}");
        assert!(!opaque.contains("SURFACE_STYLE_RENDERING_WITH_PROPERTIES"), "{opaque}");
    }

    /// The part is named after the file without its `.step` or `.stp`, in any case.
    #[test]
    fn the_part_name_drops_the_extension_in_any_case() {
        let record = box_record();
        for (file, part) in [
            ("a.step", "a"),
            ("PARTS.STEP", "PARTS"),
            ("b.Stp", "b"),
            ("c.step.STEP", "c"),
            ("d.step.stp", "d.step"),
            ("é.STP", "é"),
            ("step", "step"),
        ] {
            let text = bodies(vec![body("B", &record)], &Header { file_name: file.into(), ..Default::default() }).unwrap();
            assert!(text.contains(&format!("PRODUCT('',{}", string(part))), "{file}: {text}");
        }
    }

    /// Geometry with a number that is not finite is refused, not written as `0.`: a vertex
    /// (checked before anything is written) and a plane's origin (counted by the writer).
    #[test]
    fn geometry_that_is_not_finite_is_refused() {
        let good = box_record();
        let mut vertex = good.clone();
        if let Some(v) = vertex.vertices.first_mut() {
            v.point[1] = f64::NAN;
        }
        assert_eq!(bodies(vec![body("V", &vertex)], &Header::default()), Err(ExportError::NotFinite { name: "V".into() }));
        let mut plane = good.clone();
        let face = plane.faces.iter_mut().find(|f| matches!(f.surface, solidcore_record::brep::Surface::Plane { .. })).unwrap();
        if let solidcore_record::brep::Surface::Plane { origin, .. } = &mut face.surface {
            origin[2] = f64::INFINITY;
        }
        assert_eq!(bodies(vec![body("P", &plane)], &Header::default()), Err(ExportError::NotFinite { name: "P".into() }));
        assert!(bodies(vec![body("B", &good)], &Header::default()).is_ok());
        // The writer counts every one, in lists and typed values too.
        let mut w = Writer::new();
        w.add("A", &[Param::Real(1.0), Param::Real(f64::NAN), Param::List(vec![Param::Real(f64::NEG_INFINITY)])]);
        w.add_complex(&[("B", vec![Param::Typed("T".into(), vec![Param::Real(f64::INFINITY)])])]);
        assert_eq!(w.non_finite(), 3);
    }

    /// The round of a cylinder's rim (R 10, round 2.5), as the application's kernel builds it, is
    /// a round of an exact class (a revolution, a torus in all but its label) in the record, whose net a reader measures a little
    /// off (volume, bounding box). STEP gets the torus (major radius 7.5, minor 2.5) the net
    /// proves as, and the record is unchanged.
    #[test]
    fn a_cylinder_rims_round_is_written_as_its_torus() {
        use solidcore_ops::blend::{Blend, Corners, blend};
        use solidcore_record::brep::Surface;
        use solidcore_record::brep::blend::{BlendDefinition, ExactNetKindRecord};
        solidcore_ops::session::set_thread_fixes(solidcore::kernel::UpstreamFixes::NAMES.iter().copied()).unwrap();
        let mut found = None;
        for edge in 0..3 {
            let puck = solidcore_ops::make_cylinder([0.0; 3], 10.0, 8.0).unwrap();
            if blend(&puck, Blend::Round, &[edge], &[2.5], &[], Corners::Filled).is_ok() {
                found = Some(puck);
                break;
            }
        }
        let puck = found.unwrap();
        let (record, _) = puck.to_record().unwrap();
        let exact_torus = |f: &solidcore_record::brep::Face| match &f.surface {
            Surface::Blend { definition } => {
                matches!(&**definition, BlendDefinition::ExactRound(e) if e.radius == 2.5 && matches!(e.net_kind, ExactNetKindRecord::Torus | ExactNetKindRecord::Revolution))
            }
            _ => false,
        };
        let shown = || record.faces.iter().map(|f| format!("{:.80?}", f.surface)).collect::<Vec<_>>();
        assert_eq!(record.faces.iter().filter(|f| exact_torus(f)).count(), 1, "{:?}", shown());
        let text = solidcore_bodies(&[("Puck", &puck)], &Header::default()).unwrap();
        assert_eq!(text.matches("TOROIDAL_SURFACE(").count(), 1, "{text}");
        assert_eq!(text.matches("B_SPLINE_SURFACE").count(), 0, "{text}");
        let torus = text.split("TOROIDAL_SURFACE(").nth(1).and_then(|t| t.split(");").next()).unwrap_or_default();
        let radii: Vec<f64> = torus.split(',').skip(2).filter_map(|v| v.trim().parse().ok()).collect();
        assert!(matches!(radii.as_slice(), [major, minor] if (major - 7.5).abs() < 1e-9 && (minor - 2.5).abs() < 1e-9), "{torus}");
        assert_eq!(text.matches("CYLINDRICAL_SURFACE(").count(), 1, "{text}");
    }

    /// A circle touching its revolution axis makes a horn torus: its NURBS must keep its pole,
    /// even when the kernel proves the torus support. Only ring tori are promoted on export.
    #[test]
    fn a_horn_torus_keeps_its_spline_face() {
        use solidcore_ops::sweep::{Curve, revolve};
        use std::f64::consts::{FRAC_PI_2, TAU};

        solidcore_ops::session::set_thread_fixes(solidcore::kernel::UpstreamFixes::NAMES.iter().copied()).unwrap();
        let profile = [Curve::Arc { center: [5.0, 0.0, 0.0], axis: [0.0, -1.0, 0.0], reference: [1.0, 0.0, 0.0], radius: 5.0, start: 0.0, end: TAU }];
        let horn = revolve(&profile, [0.0; 3], [0.0, 0.0, 1.0], FRAC_PI_2, true).unwrap();
        let text = solidcore_bodies(&[("Horn", &horn)], &Header::default()).unwrap();
        assert!(!text.contains("TOROIDAL_SURFACE") && !text.contains("SURFACE_OF_REVOLUTION"), "{text}");
        assert_eq!(text.matches("(BOUNDED_SURFACE()B_SPLINE_SURFACE(").count(), 1, "{text}");
        assert_eq!(text.matches("ADVANCED_FACE(").count(), 3, "{text}");
    }

    /// A rounded rim whose round is bent off its torus by one control point is no quadric: its
    /// form proves as no kind, and the face stays the B-spline surface it is.
    #[test]
    fn a_free_form_round_stays_a_b_spline_surface() {
        use solidcore_ops::blend::{Blend, Corners, blend};
        use solidcore_record::brep::Surface;
        solidcore_ops::session::set_thread_fixes(solidcore::kernel::UpstreamFixes::NAMES.iter().copied()).unwrap();
        let mut found = None;
        for edge in 0..3 {
            let puck = solidcore_ops::make_cylinder([0.0; 3], 10.0, 8.0).unwrap();
            if blend(&puck, Blend::Round, &[edge], &[2.5], &[], Corners::Filled).is_ok() {
                found = Some(puck);
                break;
            }
        }
        let (mut record, _) = found.unwrap().to_record().unwrap();
        let mut bent = 0;
        for face in &mut record.faces {
            if !matches!(face.surface, Surface::Blend { .. }) {
                continue;
            }
            let Some(Surface::RationalSpline { u_knots, v_knots, mut homogeneous }) = face.nurbs.take() else { continue };
            if let Some(p) = homogeneous.get_mut(2).and_then(|row| row.get_mut(1)) {
                p[0] += 0.3;
            }
            face.surface = Surface::RationalSpline { u_knots, v_knots, homogeneous };
            bent += 1;
        }
        let shown = record.faces.iter().map(|f| format!("{:.50?} nurbs {}", f.surface, f.nurbs.is_some())).collect::<Vec<_>>();
        assert_eq!(bent, 1, "{shown:?}");
        let text = bodies(vec![body("Bent", &record)], &Header::default()).unwrap();
        // one rational B-spline surface (a complex entity naming its several parts), no torus
        assert_eq!(text.matches("(BOUNDED_SURFACE()B_SPLINE_SURFACE(").count(), 1, "{text}");
        assert_eq!(text.matches("TOROIDAL_SURFACE(").count(), 0, "{text}");
    }

    /// A part whose bodies share a material states it on its product definition, and one whose
    /// bodies differ states each on a shape aspect of that body's solid; both read back as written
    /// ([`crate::material::read`]). A body with no material writes no material property, and a
    /// density that is not above 0 is refused.
    #[test]
    fn materials_are_written_as_the_parts_or_each_bodys() {
        use crate::material::{Stated, Target, read};
        let record = box_record();
        let steel = Material { name: "Steel".into(), density: 7.85 };
        let made = |name: &str, m: Option<&Material>| ExportBody { material: m.cloned(), ..body(name, &record) };
        let solid = |ex: &p21::Exchange, name: &str| {
            ex.entities
                .iter()
                .find(|(_, e)| e.name() == "MANIFOLD_SOLID_BREP" && e.params().first().and_then(p21::Param::as_str) == Some(name))
                .map(|(id, _)| *id)
                .unwrap()
        };

        let text = bodies(vec![made("A", Some(&steel)), made("B", Some(&steel))], &Header::default()).unwrap();
        let ex = p21::parse(&text).unwrap();
        let definition = ex.entities.iter().find(|(_, e)| e.name() == "PRODUCT_DEFINITION").map(|(id, _)| *id).unwrap();
        assert_eq!(read(&ex), vec![Stated { target: Target::Definition(definition), name: Some("Steel".into()), density: Some(7.85) }]);
        assert!(text.contains("POSITIVE_RATIO_MEASURE(7.85)"), "{text}");
        assert!(!text.contains("SHAPE_ASPECT"), "{text}");

        let brass = Material { name: "Brass".into(), density: 8.5 };
        let text = bodies(vec![made("A", Some(&steel)), made("B", Some(&brass)), made("C", None)], &Header::default()).unwrap();
        let ex = p21::parse(&text).unwrap();
        let definition = ex.entities.iter().find(|(_, e)| e.name() == "PRODUCT_DEFINITION").map(|(id, _)| *id).unwrap();
        let stated = read(&ex);
        assert_eq!(
            stated,
            vec![
                Stated {
                    target: Target::Items { definition: Some(definition), items: vec![solid(&ex, "A")] },
                    name: Some("Steel".into()),
                    density: Some(7.85)
                },
                Stated {
                    target: Target::Items { definition: Some(definition), items: vec![solid(&ex, "B")] },
                    name: Some("Brass".into()),
                    density: Some(8.5)
                },
            ]
        );
        // One unit for both densities.
        assert_eq!(text.matches("DERIVED_UNIT(").count(), 1, "{text}");

        let plain = bodies(vec![body("A", &record)], &Header::default()).unwrap();
        assert!(!plain.contains("PROPERTY_DEFINITION") && !plain.contains("MASS_UNIT"), "{plain}");

        for density in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let bad = Material { name: "Bad".into(), density };
            assert_eq!(bodies(vec![made("A", Some(&bad))], &Header::default()), Err(ExportError::Material { name: "A".into() }), "{density}");
        }
    }

    /// #35269: a closed surface body (a closed shell whose enclosed region is marked void rather
    /// than solid) writes a `SHELL_BASED_SURFACE_MODEL` over a `CLOSED_SHELL` in a
    /// `MANIFOLD_SURFACE_SHAPE_REPRESENTATION` (never a `MANIFOLD_SOLID_BREP`), and reading that
    /// STEP text back gives a closed surface body (`sheet == true`, no material region).
    #[test]
    fn a_closed_surface_body_writes_a_closed_shell_surface_model_and_reads_back_as_a_surface() {
        let mut record = box_record();
        for region in record.regions.iter_mut().skip(1) {
            region.void = true;
        }
        assert!(record.material_regions().is_empty());

        let own_header = Header { preprocessor_version: PREPROCESSOR.into(), ..Default::default() };
        let text = bodies(vec![body("ShellBox", &record)], &own_header).unwrap();
        assert!(!text.contains("MANIFOLD_SOLID_BREP("), "closed surface must not write MANIFOLD_SOLID_BREP:\n{text}");
        assert!(text.contains("SHELL_BASED_SURFACE_MODEL('ShellBox',"), "missing SHELL_BASED_SURFACE_MODEL:\n{text}");
        assert!(text.contains("CLOSED_SHELL("), "closed surface must keep its CLOSED_SHELL:\n{text}");
        assert!(text.contains("MANIFOLD_SURFACE_SHAPE_REPRESENTATION("), "missing MANIFOLD_SURFACE_SHAPE_REPRESENTATION:\n{text}");
        assert!(!text.contains("OPEN_SHELL("), "closed surface must not downgrade to OPEN_SHELL:\n{text}");

        let ex = p21::parse(&text).unwrap();
        let model = ex.entities.iter().find(|(_, e)| e.name() == "SHELL_BASED_SURFACE_MODEL").map(|(id, _)| *id).expect("SHELL_BASED_SURFACE_MODEL");
        let context = crate::units::Context::default();
        let read = crate::topology::read_solid(&ex, model, context).unwrap();
        assert!(read.sheet, "reading a SHELL_BASED_SURFACE_MODEL over a CLOSED_SHELL must produce a sheet");
        assert!(
            read.brep.material_regions().is_empty(),
            "reading a closed-shell surface model must leave no material region: {:?}",
            read.brep.regions
        );
        assert_eq!(read.brep.faces.len(), record.faces.len());

        // A body containing both a closed void shell and an open shell emits two separate
        // SHELL_BASED_SURFACE_MODEL items (never mixing CLOSED_SHELL and OPEN_SHELL in one),
        // so both read back as surfaces rather than splitting the closed shell into a solid.
        let mut mixed = record.clone();
        let open_face = match &mixed.shells[0] {
            solidcore_record::brep::Shell::Faces { faces, .. } => faces[0],
            _ => panic!("expected face shell"),
        };
        let open_shell_idx = mixed.shells.len() as u32;
        mixed.shells.push(solidcore_record::brep::Shell::Faces { faces: vec![open_face], wires: Vec::new() });
        mixed.regions[0].shells.push(open_shell_idx);
        let mixed_text = bodies(vec![body("MixedSurface", &mixed)], &own_header).unwrap();
        assert!(!mixed_text.contains("MANIFOLD_SOLID_BREP("), "{mixed_text}");
        let mixed_ex = p21::parse(&mixed_text).unwrap();
        let models: Vec<u64> = mixed_ex.entities.iter().filter(|(_, e)| e.name() == "SHELL_BASED_SURFACE_MODEL").map(|(id, _)| *id).collect();
        assert_eq!(models.len(), 2, "open and closed shells must be separate surface models:\n{mixed_text}");
        for m in models {
            for item in crate::topology::items(&mixed_ex, m) {
                let s = crate::topology::read_solid(&mixed_ex, item, context).unwrap();
                assert!(s.sheet, "item #{item} of mixed surface model must remain a sheet");
                assert!(s.brep.material_regions().is_empty(), "item #{item} must have no material region");
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
