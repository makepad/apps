//! Untrim against closed forms (moved from SolidCraft's untrim tests), on the corpus's bodies:
//! a 20 x 20 sheet with a round hole r 4 (`cov-untrim-sheet-hole-in-place`), the block
//! 20 x 20 x 10 with that hole through it (`cov-untrim-solid-top-face-copied-out`, its record face
//! 0 the top z = 10) and a quarter cylinder r 10, 20 high, with a window
//! (`cov-untrim-cylinder-sheet-hole-in-place`). In each record, face 0's outer loop has edges
//! 0-3 and its hole edge 4 (4-7 on the cylinder). The corpus's own cases are checked against the
//! rig's area and counts.
// The closed forms use pi; the tests compute them, not ops.
#![allow(clippy::disallowed_methods, clippy::unwrap_used, clippy::panic)]



use super::*;









































/// Where the kernel cannot grow the face's surface (`closed_whole` fails as a call upstream
/// would, `SM_ERR`), Full is refused and says why, pointing at the span; nothing grown is no
/// refusal; a stop is the kernel's own error, never that refusal.
#[test]
fn a_surface_full_cannot_grow_is_refused_with_why() {
    use solidcore::SolidError;
    let refused = grown_or_refused(Err(SolidError::sm_err("closed_whole"))).unwrap();
    let e = refused.err().unwrap();
    assert_eq!(e, Error::Unsupported(NOT_GROWN));
    assert_eq!(
        e.to_string(),
        "not supported yet: growing this face's surface to its full turn (outer: true restores its span)"
    );
    assert!(matches!(grown_or_refused(Ok(None)), Ok(Ok(None))));
    assert!(matches!(
        grown_or_refused(Err(SolidError::cancelled("closed_whole"))),
        Err(SolidError::Cancelled { .. })
    ));
}
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): S1, O1.
