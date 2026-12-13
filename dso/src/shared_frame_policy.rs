//! A draw submitted before private settings closed can finish after a newer UI event.
pub fn allowed_after(public_after: &mut Option<u64>, public_scene: bool, submitted: u64, completed: u64) -> u64 {
    if !public_scene { *public_after = None; return 0; }
    let min = *public_after.get_or_insert_with(|| submitted.saturating_add(1));
    if completed >= min { min } else { 0 }
}

pub fn release(packet: &[u8;16], expected: impl FnOnce(usize) -> Option<u64>) -> Option<usize> {
    if &packet[..4] != b"FREE" { return None; }
    let slot = u32::from_le_bytes(packet[4..8].try_into().unwrap()) as usize;
    let sequence = u64::from_le_bytes(packet[8..].try_into().unwrap());
    (sequence != 0 && expected(slot) == Some(sequence)).then_some(slot)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_scene_drops_the_previous_serial_and_waits_for_a_new_public_presentation() {
        let mut state = None;
        assert_eq!(allowed_after(&mut state,true,6,4),0);
        assert_eq!(allowed_after(&mut state,true,8,7),7);
        assert_eq!(allowed_after(&mut state,false,8,7),0);
        assert_eq!(allowed_after(&mut state,true,12,8),0);
        assert_eq!(allowed_after(&mut state,true,14,12),0);
        assert_eq!(allowed_after(&mut state,true,15,13),13);
    }
    #[test]
    fn acknowledgments_are_bound_to_both_slot_and_sequence() {
        let mut p = *b"FREE\x01\0\0\0\x09\0\0\0\0\0\0\0";
        let hold = |i| [None,Some(9),None].get(i).copied().flatten();
        assert_eq!(release(&p, hold), Some(1));
        p[4]=2; assert_eq!(release(&p, hold),None);
        p[4]=255; assert_eq!(release(&p, hold),None);
        p[4]=1; p[8]=8; assert_eq!(release(&p, hold),None);
        p[8]=9; p[0]=b'X'; assert_eq!(release(&p, hold),None);
    }
}
