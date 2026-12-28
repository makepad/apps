//! Unrouted board connections as hairlines in the pane's main pass, after the holes.
//!
//! `sync` compares connectivity by Arc identity and held items by value. Only a change scans
//! the lines: O(lines + held items) to split and publish them as up to three retained lists: the
//! fixed lines, the lines with one held end and the lines with both held. Unchanged inputs cost
//! O(held items) to compare. The drag's offset is a uniform of the moving lists (`seg_by`), so
//! drawing only updates the retained lists' uniforms, whatever the offset does.
//!
//! Held pad ends follow the cursor in the same frame: each is drawn at its committed place plus
//! the drag's delta, whichever board (committed or a preview) the connectivity came from, so a
//! preview's connectivity changes which lines exist but never where a held end is drawn.
//!
//! Every other pad or via end is drawn where the board on screen (the picture's) has it, not
//! where the connectivity's board had it: an edit's connectivity and its picture arrive from
//! different workers, and a moved part and its lines must move in the same frame. A new picture
//! re-syncs: O(lines).

use std::{collections::HashSet, sync::Arc};

use fab_elec_board::{Anchor, Board, ConnItem, Connectivity, ItemKind, RatLine};
use fab_elec_core::{ItemId, P};
use makepad_widgets_core::makepad_platform::retained_instances::{
    InstanceSegment, RetainedInstances,
};
use makepad_widgets_core::{id, log, Cx2d, DrawVars, LiveId};

use super::{
    inst::{self, Common, StrokeInst, StrokeTemplate},
    lists::{BoardTextures, BoardUniforms, StreamList},
};

#[derive(Default)]
pub struct RatsDraw {
    conn: Option<Arc<Connectivity>>,
    board: Option<Arc<Board>>,
    held: Vec<ItemId>,
    fixed: Option<StreamList>,
    /// Lines whose first end (`seg.xy`) is held.
    one_held: Option<StreamList>,
    /// Lines with both ends held.
    both_held: Option<StreamList>,
}

impl RatsDraw {
    pub fn new() -> RatsDraw {
        RatsDraw::default()
    }

    /// Use this connectivity, the board on screen and these held items; `committed` gives a held
    /// pad end's committed place. The same Arcs and item values change nothing; changed inputs
    /// split the lines into fixed and moving in O(lines + held items).
    pub fn sync(
        &mut self, conn: Option<&Arc<Connectivity>>, board: Option<&Arc<Board>>, held: &[ItemId],
        committed: &dyn Fn(ConnItem) -> Option<P>, t: &StrokeTemplate,
    ) {
        fn same<T>(a: Option<&Arc<T>>, b: Option<&Arc<T>>) -> bool {
            match (a, b) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
        }
        if same(self.conn.as_ref(), conn) && same(self.board.as_ref(), board) && self.held == held {
            return;
        }
        self.conn = conn.cloned();
        self.board = board.cloned();
        self.held.clear();
        self.held.extend_from_slice(held);
        self.fixed = None;
        self.one_held = None;
        self.both_held = None;

        let Some(conn) = conn else { return };
        let held: HashSet<ItemId> = held.iter().copied().collect();
        let moves = |end| match end {
            ConnItem::Pad { placed, .. } => held.contains(&placed),
            ConnItem::Via(via) => held.contains(&via),
            _ => false,
        };
        let (mut fixed, mut one_held, mut both_held) = (Vec::new(), Vec::new(), Vec::new());
        for line in &conn.ratsnest {
            let held = [moves(line.a), moves(line.b)];
            let (pa, pb) = line_ends(line, board.map(|b| &**b), held, committed);
            match held {
                [false, false] => append_line(&mut fixed, pa, pb, t),
                [true, false] => append_line(&mut one_held, pa, pb, t),
                [false, true] => append_line(&mut one_held, pb, pa, t),
                [true, true] => append_line(&mut both_held, pa, pb, t),
            }
        }
        self.fixed = list(fixed, t);
        self.one_held = list(one_held, t);
        self.both_held = list(both_held, t);
    }

    /// Draw the lines from their retained lists, held pad ends at their committed place plus `by`
    /// (nm, world). O(uniforms).
    pub fn draw(
        &mut self, cx: &mut Cx2d, stroke: &mut DrawVars, base: &BoardUniforms, ink: [f32; 4], by: P,
    ) {
        let u = BoardUniforms {
            layer_ink: ink,
            layer_alpha: 1.0,
            hover_item: -1.0,
            item_states_on: 0.0,
            pane_states_on: 0.0,
            ..*base
        };
        let tex = BoardTextures::default();
        let [x, y] = inst::pt(by);
        for (list, seg_by) in [
            (&mut self.fixed, [0.0; 4]),
            (&mut self.one_held, [x, y, 0.0, 0.0]),
            (&mut self.both_held, [x, y, x, y]),
        ] {
            if let Some(list) = list.as_mut() {
                list.draw_with(cx, stroke, &tex, &u, &[(id!(seg_by), &seg_by)]);
            }
        }
    }

    /// Lines drawn (fixed + moving), for the pane's stats.
    pub fn lines(&self) -> usize {
        self.conn.as_ref().map_or(0, |conn| conn.ratsnest.len())
    }
}

/// Where `line`'s ends are drawn: a held end (`held`) at its committed place, any other pad or via
/// end where `board` (the one on screen) has it, the rest (or an end `board` lacks) at the point
/// the connectivity stored. O(1) per end.
fn line_ends(line: &RatLine, board: Option<&Board>, held: [bool; 2], committed: &dyn Fn(ConnItem) -> Option<P>) -> (P, P) {
    let end = |item: ConnItem, stored: P, held: bool| {
        if held {
            committed(item)
        } else {
            board.and_then(|board| on_board(board, item))
        }
        .unwrap_or(stored)
    };
    (end(line.a, line.pa, held[0]), end(line.b, line.pb, held[1]))
}

/// A pad or via end's place on `board`; None for other ends or an item `board` lacks.
fn on_board(board: &Board, item: ConnItem) -> Option<P> {
    match item {
        ConnItem::Pad { placed, pad } => board.anchor_pos(Anchor::Pad { placed, pad }),
        ConnItem::Via(via) => match board.locate(via)? {
            (ItemKind::Via, i) => Some(board.vias[i].at),
            _ => None,
        },
        _ => None,
    }
}

/// The ratsnest and placement displacements share this one-device-pixel stroke (thin_alpha = 1).
pub(super) fn append_line(data: &mut Vec<f32>, pa: P, pb: P, t: &StrokeTemplate) {
    let [ax, ay] = inst::pt(pa);
    let [bx, by] = inst::pt(pb);
    t.append(data, &StrokeInst {
        c: Common::rest(-1.0),
        seg: [ax, ay, bx, by],
        sag: 0.0,
        width: 0.0,
        along0: 0.0,
    });
}

pub(super) fn list(data: Vec<f32>, t: &StrokeTemplate) -> Option<StreamList> {
    if data.is_empty() {
        return None;
    }
    match RetainedInstances::from_segments(t.slots(), vec![InstanceSegment::new(data.into())]) {
        Ok(publication) => Some(StreamList::new(publication)),
        Err(e) => {
            log!("fab.board: a hairline stream is not drawn: {e}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fab_elec_core::{NetId, PadIx};

    /// A part an edit moved: its lines' ends are where the picture on screen has it, so the part
    /// and its lines move in the same frame whichever of the connectivity or the picture comes
    /// first; a held end stays at its committed place; ends that are not pads or vias keep the
    /// connectivity's point.
    #[test]
    fn line_ends_follow_the_board_on_screen() {
        let design = fab_elec_fixtures::ledctl();
        let board = design.units.iter().find_map(|unit| unit.board.as_deref()).expect("ledctl has a board");
        let part = board.placed[0].id;
        let pad = ConnItem::Pad { placed: part, pad: PadIx(0) };
        let stored = board.anchor_pos(Anchor::Pad { placed: part, pad: PadIx(0) }).expect("the part's first pad");
        let track_point = P::new(1, 2);
        let line = RatLine { net: NetId(0), a: pad, b: ConnItem::Track { item: board.tracks[0].id, seg: 0 }, pa: stored, pb: track_point };
        let mut moved = board.clone();
        moved.placed[0].at = moved.placed[0].at.add(P::new(1_000_000, 0));
        let shown = moved.anchor_pos(Anchor::Pad { placed: part, pad: PadIx(0) }).unwrap();
        assert_ne!(shown, stored, "the edit moved the pad");
        let none = |_: ConnItem| None;
        assert_eq!(line_ends(&line, None, [false, false], &none), (stored, track_point), "with no picture yet, the connectivity's points");
        assert_eq!(line_ends(&line, Some(board), [false, false], &none), (stored, track_point), "the picture of the old board keeps the line at the old place");
        assert_eq!(line_ends(&line, Some(&moved), [false, false], &none), (shown, track_point), "the picture of the moved part takes the pad end along; a track end keeps its point");
        let committed = |_: ConnItem| Some(P::new(7, 7));
        assert_eq!(line_ends(&line, Some(&moved), [true, false], &committed).0, P::new(7, 7), "a held end is at its committed place, whatever the picture shows");
        if let Some(via) = board.vias.first() {
            let line = RatLine { b: ConnItem::Via(via.id), pb: via.at, ..line };
            let mut moved = board.clone();
            moved.vias[0].at = via.at.add(P::new(0, 500_000));
            assert_eq!(line_ends(&line, Some(&moved), [false, false], &none).1, moved.vias[0].at, "a via end is where the picture has the via");
        }
    }

    /// A drag moves the held ends by a uniform: as the pointer moves, no line is rebuilt or
    /// recorded again and nothing is allocated.
    #[test]
    fn a_drag_offset_moves_the_held_ends_in_their_retained_lists() {
        use makepad_widgets_core::*;
        let design = fab_elec_fixtures::ledctl();
        let board = design.units.iter().find_map(|unit| unit.board.clone()).expect("ledctl has a board");
        let pad = |i: usize| ConnItem::Pad { placed: board.placed[i].id, pad: PadIx(0) };
        let track = ConnItem::Track { item: board.tracks[0].id, seg: 0 };
        let (at_a, at_b) = (P::mm(1.0, 2.0), P::mm(5.0, 2.0));
        let line = |a, b| RatLine { net: NetId(0), a, b, pa: at_a, pb: at_b };
        // held to free, free to held, held to held, free to free
        let ratsnest = vec![line(pad(0), track), line(track, pad(0)), line(pad(0), pad(0)), line(track, track)];
        let conn = Arc::new(Connectivity { ratsnest, ..Default::default() });
        let held = [board.placed[0].id];
        let committed = |_: ConnItem| Some(P::mm(9.0, 9.0));

        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut stroke = cx.with_vm(|vm| {
            makepad_widgets_core::script_mod_with(vm, Default::default(), &[]);
            crate::live::script_mod(vm);
            crate::canvas::draw::script_mod(vm);
            super::super::draw::script_mod(vm);
            super::super::draw::DrawBoardStroke::script_new_with_default(vm)
        });
        let t = StrokeTemplate::capture(&mut cx, &mut stroke.draw_vars).expect("the stroke shader compiles");
        let mut rats = RatsDraw::new();
        rats.sync(Some(&conn), None, &held, &committed, &t);
        let rows = |list: &Option<StreamList>| list.as_ref().unwrap().publication().segments()[0].data().len() / t.slots();
        assert_eq!([rows(&rats.fixed), rows(&rats.one_held), rows(&rats.both_held)], [1, 2, 1]);
        let mut ends = Vec::new();
        append_line(&mut ends, P::mm(9.0, 9.0), at_b, &t);
        append_line(&mut ends, P::mm(9.0, 9.0), at_a, &t);
        assert_eq!(rats.one_held.as_ref().unwrap().publication().segments()[0].data(), ends, "the held end comes first");

        let pass = DrawPass::new(&mut cx);
        let mut list = DrawList2d::new(&mut cx);
        let mut frame = |cx: &mut Cx, rats: &mut RatsDraw, by: P| {
            let size = dvec2(100.0, 100.0);
            pass.set_size(cx, size);
            let event = DrawEvent::default();
            let mut draw = CxDraw::new(cx, &event);
            let mut frame = Cx2d::new(&mut draw);
            frame.begin_pass(&pass, Some(1.0));
            list.begin_always(&mut frame);
            frame.begin_root_turtle(size, Layout::flow_down());
            let n = crate::test_alloc::measured(|| {
                rats.sync(Some(&conn), None, &held, &committed, &t);
                rats.draw(&mut frame, &mut stroke.draw_vars, &BoardUniforms::default(), [1.0; 4], by);
            });
            frame.end_pass_sized_turtle();
            list.end(&mut frame);
            frame.end_pass(&pass);
            n
        };
        let ids = |rats: &RatsDraw| [&rats.fixed, &rats.one_held, &rats.both_held].map(|l| l.as_ref().unwrap().publication().id());
        let first = ids(&rats);
        assert!(frame(&mut cx, &mut rats, P::mm(0.0, 0.0)) > 0, "the first frame records the lists");
        frame(&mut cx, &mut rats, P::mm(1.0, 0.0));
        for step in 2..6 {
            assert_eq!(frame(&mut cx, &mut rats, P::mm(step as f64, 1.0)), 0, "allocations as the pointer moves");
        }
        assert_eq!(ids(&rats), first, "the lists that were published once");
    }
}
