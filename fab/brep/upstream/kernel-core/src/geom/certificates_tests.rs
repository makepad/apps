
    use super::*;

    fn cert(value: f64, rigor: Rigor) -> Certificate {
        Certificate { value, rigor }
    }

    /// A stated answer never stands for a proof; a proof stands for a statement, and replaces it.
    #[test]
    fn an_answer_is_reused_only_at_its_rigor_or_lower() {
        let mut s = Certificates::default();
        s.keep(7, cert(1.0, Rigor::Stated));
        assert_eq!(s.get(7, Rigor::Stated), Some(1.0));
        assert_eq!(s.get(7, Rigor::Proved), None);
        s.keep(7, cert(2.0, Rigor::Proved));
        assert_eq!(s.get(7, Rigor::Proved), Some(2.0));
        assert_eq!(s.get(7, Rigor::Stated), Some(2.0));
        // a statement never replaces a proof
        s.keep(7, cert(3.0, Rigor::Stated));
        assert_eq!(s.get(7, Rigor::Stated), Some(2.0));
    }

    /// Answers written out by one build are read back only by the same build.
    #[test]
    fn answers_are_adopted_only_from_the_same_build() {
        let mut a = Certificates::default();
        a.keep(1, cert(0.5, Rigor::Proved));
        a.keep(2, cert(0.25, Rigor::Stated));
        let written: Vec<_> = a.entries().collect();
        let mut other = Certificates::default();
        other.adopt(written.iter().copied(), false);
        assert!(other.is_empty());
        let mut same = Certificates::default();
        same.adopt(written, true);
        assert_eq!(same.get(1, Rigor::Proved), Some(0.5));
        assert_eq!(same.get(2, Rigor::Proved), None);
    }

    /// A proof runs once per key; a failed proof is not kept and runs again.
    #[test]
    fn a_proof_runs_once_and_a_failure_is_not_kept() {
        let k = Kernel::default();
        let key = key(&k, Proof::OffsetNet, false, |d| {
            d.f64(1.5);
            Some(())
        });
        assert!(key.is_some());
        let mut runs = 0;
        for _ in 0..3 {
            let v = proved_once(&k, key, Rigor::Proved, || {
                runs += 1;
                Ok(0.125)
            })
            .unwrap();
            assert_eq!(v, 0.125);
        }
        assert_eq!(runs, 1);
        let other = super::key(&k, Proof::OffsetNet, false, |d| {
            d.f64(2.5);
            Some(())
        });
        let mut fails = 0;
        for _ in 0..2 {
            let r = proved_once(&k, other, Rigor::Proved, || {
                fails += 1;
                Err(crate::error::SolidError::invalid_input("test", "refused"))
            });
            assert!(r.is_err());
        }
        assert_eq!(fails, 2);
        assert_eq!(lock(&k).counts(), (2, 1));
    }

    /// Two proofs of the same numbers never share an answer.
    #[test]
    fn the_proof_kind_is_part_of_the_key() {
        let k = Kernel::default();
        let w = |d: &mut Digest| {
            d.f64(1.0);
            Some(())
        };
        assert_ne!(
            key(&k, Proof::OffsetNet, false, w),
            key(&k, Proof::ProceduralBlend, false, w)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
