
    use super::*;

    /// A code writes itself as `call · kind · operation`, with neither its class nor anything
    /// else; the class's name is its stable `snake_case` one.
    #[test]
    fn a_code_writes_call_kind_and_operation() {
        let code = FailureCode {
            call: "fillet",
            kind: ErrorKind::BreaksThrough.code(),
            operation: "blend::fillet_executive::run",
            class: ErrorClass::Refusal,
        };
        assert_eq!(
            code.to_string(),
            "fillet · 108 · blend::fillet_executive::run"
        );
        for (class, name) in [
            (ErrorClass::Refusal, "refusal"),
            (ErrorClass::Defect, "defect"),
            (ErrorClass::PortFailure, "port_failure"),
            (ErrorClass::Unclassed, "unclassed"),
        ] {
            assert_eq!(class.name(), name);
            assert_eq!(class.to_string(), name);
        }
        assert_eq!(FailureCode::OPS, 0);
        assert_eq!(
            FailureCode::CORNER_EDGES_NOT_COMPUTED,
            ErrorKind::CornerEdgesNotComputed.code()
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
