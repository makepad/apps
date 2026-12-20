//! Multi-selection over rows: click, Cmd+click, Shift+click and arrows.
//! Positions are on screen; what is stored are source row indices, so a
//! re-sort keeps the same files selected.

use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    rows: BTreeSet<usize>,
    anchor: Option<usize>,
    pub cursor: Option<usize>,
}

impl Selection {
    pub fn contains(&self, row: usize) -> bool {
        self.rows.contains(&row)
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// `order` maps screen positions to source rows.
    pub fn click(&mut self, order: &[usize], position: usize, toggle: bool, range: bool) {
        let Some(&row) = order.get(position) else { return };
        if range {
            let anchor = self.anchor.unwrap_or(position).min(order.len() - 1);
            if !toggle {
                self.rows.clear();
            }
            self.rows.extend(&order[anchor.min(position)..=anchor.max(position)]);
            self.anchor = Some(anchor);
        } else if toggle {
            if !self.rows.remove(&row) {
                self.rows.insert(row);
            }
            self.anchor = Some(position);
        } else {
            self.rows.clear();
            self.rows.insert(row);
            self.anchor = Some(position);
        }
        self.cursor = Some(position);
    }

    pub fn step(&mut self, order: &[usize], delta: isize, range: bool) {
        if order.is_empty() {
            return;
        }
        let next = match self.cursor {
            Some(at) => (at as isize + delta).clamp(0, order.len() as isize - 1) as usize,
            None => 0,
        };
        self.click(order, next, false, range);
    }

    /// Selected rows in the order they appear on screen.
    pub fn in_order(&self, order: &[usize]) -> Vec<usize> {
        order.iter().copied().filter(|row| self.rows.contains(row)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_toggle_range_and_arrows() {
        let order = [3, 1, 0, 2];
        let mut s = Selection::default();
        s.click(&order, 1, false, false);
        assert_eq!(s.in_order(&order), [1]);
        s.click(&order, 3, true, false);
        assert_eq!(s.in_order(&order), [1, 2]);
        s.click(&order, 3, true, false);
        assert_eq!(s.in_order(&order), [1]);
        s.click(&order, 0, false, false);
        s.click(&order, 2, false, true);
        assert_eq!(s.in_order(&order), [3, 1, 0]);
        s.step(&order, 5, false);
        assert_eq!((s.in_order(&order), s.cursor), (vec![2], Some(3)));
        s.step(&order, -1, true);
        assert_eq!(s.in_order(&order), [0, 2]);
    }
}
