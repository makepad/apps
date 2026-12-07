
    use super::*;
    use crate::error::{SM_ERR_INVALID_INPUT, SM_ERR_OUT_OF_MEMORY};
    use crate::geom::attribute::{AttributeStore, ObjectKey};
    use crate::geom::object::ObjectRef;
    use crate::topology::topology::NotifyRecords;
    use crate::EntityRef;

    fn code(r: &Result<impl Sized>) -> Option<i32> {
        match r {
            Err(e) => e.upstream_status(),
            Ok(_) => None,
        }
    }

    fn key_of(e: EntityRef) -> ObjectRef {
        let (type_code, i) = match e {
            EntityRef::Brep(x) => (16011, x.index()),
            EntityRef::Face(x) => (16002, x.index()),
            EntityRef::Edge(x) => (16016, x.index()),
            EntityRef::Vertex(x) => (16021, x.index()),
            _ => (16000, 0),
        };
        ObjectRef {
            type_code,
            key: ObjectKey(((type_code as u64) << 32) | u64::from(i)),
        }
    }

    fn empty_part() -> Part {
        Part {
            curves: Vec::new(),
            surfaces: Vec::new(),
            boolean_tree_nodes: Vec::new(),
            breps: Vec::new(),
        }
    }

    #[test]
    fn null_inputs_are_invalid_input() {
        let mut k = Kernel::default();
        let mut attributes = AttributeStore::default();
        let mut records = NotifyRecords::new();
        let mut env = TopologyEnv {
            all_attributes: &[],
            attributes: &mut attributes,
            key_of: &key_of,
            records: &mut records,
            next_key: 1 << 50,
        };
        let r = read_brep_from_file(&mut k, None, true, false, &mut env);
        assert_eq!(code(&r), Some(SM_ERR_INVALID_INPUT));
        assert_eq!(
            code(&turn_to_nurbs(&mut k, None)),
            Some(SM_ERR_INVALID_INPUT)
        );

        let mut store = AttributeStore::default();
        let mut part_records = NotifyRecords::new();
        let part_key = |_: usize, e: EntityRef| key_of(e);
        let mut part_env = PartEnv {
            attributes: &mut store,
            key_of: &part_key,
            records: &mut part_records,
            next_key: 1 << 60,
        };
        let mut out = empty_part();
        let r = read_part_from_file(&mut k, None, true, &mut out, &mut part_env);
        assert_eq!(code(&r), Some(SM_ERR_INVALID_INPUT));

        // a non-empty output array is refused before the read
        out.boolean_tree_nodes.push(7);
        let r = read_part_from_file(&mut k, Some(Vec::new()), true, &mut out, &mut part_env);
        assert_eq!(code(&r), Some(SM_ERR_INVALID_INPUT));
        assert_eq!(out.boolean_tree_nodes, vec![7]);
        out.boolean_tree_nodes.clear();
        out.breps.push(Brep::new());
        let r = read_part_from_file(&mut k, Some(Vec::new()), true, &mut out, &mut part_env);
        assert_eq!(code(&r), Some(SM_ERR_INVALID_INPUT));
        assert_eq!(out.breps.len(), 1);
    }

    #[test]
    fn output_slots_grow_by_none_and_refuse_big_sizes() {
        let mut curves: Vec<Option<u32>> = vec![Some(1), Some(2)];
        add_curve_output_slots(&mut curves, 0).unwrap();
        assert_eq!(curves, vec![Some(1), Some(2)]);
        add_curve_output_slots(&mut curves, 3).unwrap();
        assert_eq!(curves, vec![Some(1), Some(2), None, None, None]);
        let r = add_curve_output_slots(&mut curves, BIG_ULONG - 5);
        assert_eq!(code(&r), Some(SM_ERR_OUT_OF_MEMORY));
        let r = add_curve_output_slots(&mut curves, u64::MAX);
        assert_eq!(code(&r), Some(SM_ERR_OUT_OF_MEMORY));
        assert_eq!(curves.len(), 5);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
