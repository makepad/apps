
    use super::*;

    #[test]
    fn scopes_nest_and_end() {
        assert!(current().is_none() && !is_cancelled());
        let (outer, inner) = (CancelToken::new(), CancelToken::new());
        within(&outer, || {
            assert!(!is_cancelled());
            within(&inner, || {
                outer.cancel();
                assert!(is_cancelled(), "the inner scope stops with the outer token");
                outer.reset();
                inner.cancel();
                assert!(is_cancelled());
            });
            assert!(
                !is_cancelled(),
                "the inner token does not stop the outer scope"
            );
        });
        assert!(current().is_none());
    }

    

    #[test]
    fn a_panic_ends_the_scope() {
        let token = CancelToken::new();
        let r = std::panic::catch_unwind(|| within(&token, || panic!("inside")));
        assert!(r.is_err());
        assert!(current().is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
