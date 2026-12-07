
    use super::*;

    #[test]
    fn a_read_keeps_the_stamp_and_a_mutable_access_moves_it() {
        let mut v = Stamped::new(vec![1, 2], &Origin::new());
        let before = v.stamp();
        assert_eq!(v.len(), 2);
        assert_eq!(v.stamp(), before);
        v.push(3);
        assert_ne!(v.stamp(), before);
        let after = v.stamp();
        // a mutable access that changes nothing still counts
        let _ = v.first_mut();
        assert_ne!(v.stamp(), after);
    }

    #[test]
    fn values_of_other_origins_never_share_a_stamp() {
        let (one, other) = (Origin::new(), Origin::new());
        assert_ne!(one, other);
        assert_eq!(one, one.clone());
        let mut a = Stamped::new(0_u32, &one);
        let mut c = Stamped::new(0_u32, &other);
        assert_ne!(a.stamp(), c.stamp());
        // a value put in place of another, even with as many writes, is told apart
        *a = 1;
        *c = 1;
        assert_ne!(a.stamp(), c.stamp());
        let a_stamp = a.stamp();
        core::mem::swap(&mut a, &mut c);
        assert_ne!(a.stamp(), a_stamp);
        // a reading keeps its origin alive, so a later origin cannot take its address
        drop((a, c, one));
        assert_ne!(Stamped::new(1_u32, &Origin::new()).stamp(), a_stamp);
    }

    #[test]
    fn debug_shows_the_value_alone() {
        assert_eq!(
            format!("{:?}", Stamped::new(vec![1], &Origin::new())),
            "[1]"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
