//! Inline 3D viewport text editing engine: handles direct typing, multi-line `Enter`,
//! `Cmd/Ctrl+Enter` commit, `Escape` cancel, UTF-8 caret/word/line navigation, range selection,
//! clipboard copy/cut/paste, local undo, and 3D ray-plane click/drag selection directly on 2D
//! sketch text and 3D extruded text without any separate floating input widget.

use crate::api::*;
use crate::tools::{session, sketch};
use makepad_widgets_core::*;

fn prev_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 {
        i -= 1;
        if s.is_char_boundary(i) {
            return i;
        }
    }
    0
}

fn next_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i < s.len() {
        i += 1;
        if s.is_char_boundary(i) {
            return i;
        }
    }
    s.len()
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn prev_word_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    // Skip whitespace / non-word separators first.
    while i > 0 {
        let p = prev_char_boundary(s, i);
        let ch = s[p..i].chars().next().unwrap_or(' ');
        if is_word_char(ch) {
            break;
        }
        i = p;
        if ch == '\n' {
            return i;
        }
    }
    while i > 0 {
        let p = prev_char_boundary(s, i);
        let ch = s[p..i].chars().next().unwrap_or(' ');
        if !is_word_char(ch) {
            break;
        }
        i = p;
    }
    i
}

fn next_word_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i < s.len() {
        let n = next_char_boundary(s, i);
        let ch = s[i..n].chars().next().unwrap_or(' ');
        if is_word_char(ch) {
            break;
        }
        i = n;
        if ch == '\n' {
            return i;
        }
    }
    while i < s.len() {
        let n = next_char_boundary(s, i);
        let ch = s[i..n].chars().next().unwrap_or(' ');
        if !is_word_char(ch) {
            break;
        }
        i = n;
    }
    i
}

pub fn line_range_at(s: &str, idx: usize) -> (usize, usize) {
    let clamped = idx.min(s.len());
    let start = s[..clamped].rfind('\n').map_or(0, |p| p + 1);
    let end = s[clamped..].find('\n').map_or(s.len(), |p| clamped + p);
    (start, end)
}

pub fn word_range_at(s: &str, idx: usize) -> (usize, usize) {
    let clamped = idx.min(s.len());
    if s.is_empty() {
        return (0, 0);
    }
    let probe = if clamped < s.len() { clamped } else { prev_char_boundary(s, clamped) };
    let ch = s[probe..].chars().next().unwrap_or(' ');
    if !is_word_char(ch) {
        let mut lo = probe;
        while lo > 0 {
            let p = prev_char_boundary(s, lo);
            let c = s[p..lo].chars().next().unwrap_or(' ');
            if is_word_char(c) || c == '\n' {
                break;
            }
            lo = p;
        }
        let mut hi = next_char_boundary(s, probe);
        while hi < s.len() {
            let n = next_char_boundary(s, hi);
            let c = s[hi..n].chars().next().unwrap_or(' ');
            if is_word_char(c) || c == '\n' {
                break;
            }
            hi = n;
        }
        return (lo, hi);
    }
    let mut lo = probe;
    while lo > 0 {
        let p = prev_char_boundary(s, lo);
        let c = s[p..lo].chars().next().unwrap_or(' ');
        if !is_word_char(c) {
            break;
        }
        lo = p;
    }
    let mut hi = next_char_boundary(s, probe);
    while hi < s.len() {
        let n = next_char_boundary(s, hi);
        let c = s[hi..n].chars().next().unwrap_or(' ');
        if !is_word_char(c) {
            break;
        }
        hi = n;
    }
    (lo, hi)
}

fn push_undo(te: &mut sketch::ActiveTextEdit) {
    let snap = (te.current.text.clone(), te.cursor, te.anchor);
    if te.undo_stack.last().is_some_and(|last| last.0 == snap.0) {
        return;
    }
    te.undo_stack.push(snap);
    if te.undo_stack.len() > 64 {
        te.undo_stack.remove(0);
    }
}

fn emit_live_preview(cx: &mut Cx, te: &sketch::ActiveTextEdit) {
    if !te.current.text.trim().is_empty() {
        let spline = sketch::text_spline(&te.base, te.current.clone());
        cx.action(PartAction::SketchPreview(Some(SketchLive {
            instance: te.key.0.clone(),
            splines: vec![spline],
            remake: None,
        })));
    }
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
}

/// Insert typed or pasted UTF-8 text into the active inline 3D text editor.
pub fn handle_text(cx: &mut Cx, raw: &str) -> bool {
    if !sketch::text_editing() || raw.is_empty() {
        return false;
    }
    // Normalize CRLF/CR pastes to '\n' and strip ASCII control chars other than '\n'.
    let mut clean = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                clean.push('\n');
            }
            '\n' => clean.push('\n'),
            '\t' => clean.push_str("  "),
            c if c.is_control() => {}
            c => clean.push(c),
        }
    }
    if clean.is_empty() {
        return true;
    }
    let snap = session::with(|s| {
        let te = s.sketch.text_edit.as_mut()?;
        push_undo(te);
        let lo = te.cursor.min(te.anchor).min(te.current.text.len());
        let hi = te.cursor.max(te.anchor).min(te.current.text.len());
        te.current.text.replace_range(lo..hi, &clean);
        let next = lo + clean.len();
        te.cursor = next;
        te.anchor = next;
        te.desired_x = None;
        te.blink_epoch = Cx::time_now();
        s.sketch.text_value = te.current.text.clone();
        Some(te.clone())
    });
    if let Some(te) = snap {
        emit_live_preview(cx, &te);
        return true;
    }
    false
}

/// Copy selected text from the active inline 3D text editor (returns `Some(selected)` when non-empty).
pub fn handle_copy() -> Option<String> {
    session::with(|s| {
        let te = s.sketch.text_edit.as_ref()?;
        let lo = te.cursor.min(te.anchor).min(te.current.text.len());
        let hi = te.cursor.max(te.anchor).min(te.current.text.len());
        (lo < hi).then(|| te.current.text[lo..hi].to_string())
    })
}

/// Cut selected text from the active inline 3D text editor.
pub fn handle_cut(cx: &mut Cx) -> Option<String> {
    let cut = session::with(|s| {
        let te = s.sketch.text_edit.as_mut()?;
        let lo = te.cursor.min(te.anchor).min(te.current.text.len());
        let hi = te.cursor.max(te.anchor).min(te.current.text.len());
        if lo >= hi {
            return None;
        }
        push_undo(te);
        let text = te.current.text[lo..hi].to_string();
        te.current.text.replace_range(lo..hi, "");
        te.cursor = lo;
        te.anchor = lo;
        te.desired_x = None;
        te.blink_epoch = Cx::time_now();
        s.sketch.text_value = te.current.text.clone();
        Some((text, te.clone()))
    });
    let (copied, te) = cut?;
    emit_live_preview(cx, &te);
    Some(copied)
}

/// Undo the last typing edit inside the active inline 3D text session.
pub fn handle_undo(cx: &mut Cx) -> bool {
    let undone = session::with(|s| {
        let te = s.sketch.text_edit.as_mut()?;
        let (prev_text, prev_cur, prev_anc) = te.undo_stack.pop()?;
        te.current.text = prev_text;
        te.cursor = prev_cur.min(te.current.text.len());
        te.anchor = prev_anc.min(te.current.text.len());
        te.desired_x = None;
        te.blink_epoch = Cx::time_now();
        s.sketch.text_value = te.current.text.clone();
        Some(te.clone())
    });
    if let Some(te) = undone {
        emit_live_preview(cx, &te);
        return true;
    }
    sketch::text_editing()
}

/// Handle `KeyDown` events while inline 3D text editing is active.
/// Bare character keys are swallowed (`true`) so viewport hotkeys never fire while OS IME
/// delivers composed characters via `Event::TextInput` → [`handle_text`].
pub fn handle_key(cx: &mut Cx, key: KeyCode, mods: KeyModifiers, _is_repeat: bool) -> bool {
    if !sketch::text_editing() {
        return false;
    }
    let primary = mods.is_primary();
    let word_mod = mods.alt || (mods.control && !mods.logo);

    match key {
        KeyCode::Escape => {
            sketch::finish_text_edit(cx, false);
            return true;
        }
        KeyCode::ReturnKey | KeyCode::NumpadEnter => {
            if primary {
                sketch::finish_text_edit(cx, true);
                return true;
            }
            return handle_text(cx, "\n");
        }
        KeyCode::KeyA if primary => {
            session::with(|s| {
                if let Some(te) = &mut s.sketch.text_edit {
                    te.anchor = 0;
                    te.cursor = te.current.text.len();
                    te.desired_x = None;
                    te.blink_epoch = Cx::time_now();
                }
            });
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            return true;
        }
        // Let OS/app clipboard pipeline process Copy / Cut / Paste without triggering viewport keys.
        KeyCode::KeyC | KeyCode::KeyX | KeyCode::KeyV if primary => {
            return false;
        }
        KeyCode::Backspace => {
            let snap = session::with(|s| {
                let te = s.sketch.text_edit.as_mut()?;
                let len = te.current.text.len();
                let lo = te.cursor.min(te.anchor).min(len);
                let hi = te.cursor.max(te.anchor).min(len);
                if lo < hi {
                    push_undo(te);
                    te.current.text.replace_range(lo..hi, "");
                    te.cursor = lo;
                    te.anchor = lo;
                } else if lo > 0 {
                    push_undo(te);
                    let target = if mods.logo {
                        let (ls, _) = line_range_at(&te.current.text, lo);
                        if ls == lo { prev_char_boundary(&te.current.text, lo) } else { ls }
                    } else if word_mod {
                        prev_word_boundary(&te.current.text, lo)
                    } else {
                        prev_char_boundary(&te.current.text, lo)
                    };
                    te.current.text.replace_range(target..lo, "");
                    te.cursor = target;
                    te.anchor = target;
                } else {
                    return None;
                }
                te.desired_x = None;
                te.blink_epoch = Cx::time_now();
                s.sketch.text_value = te.current.text.clone();
                Some(te.clone())
            });
            if let Some(te) = snap {
                emit_live_preview(cx, &te);
            }
            return true;
        }
        KeyCode::Delete => {
            let snap = session::with(|s| {
                let te = s.sketch.text_edit.as_mut()?;
                let len = te.current.text.len();
                let lo = te.cursor.min(te.anchor).min(len);
                let hi = te.cursor.max(te.anchor).min(len);
                if lo < hi {
                    push_undo(te);
                    te.current.text.replace_range(lo..hi, "");
                    te.cursor = lo;
                    te.anchor = lo;
                } else if hi < len {
                    push_undo(te);
                    let target = if word_mod {
                        next_word_boundary(&te.current.text, hi)
                    } else {
                        next_char_boundary(&te.current.text, hi)
                    };
                    te.current.text.replace_range(hi..target, "");
                    te.cursor = hi;
                    te.anchor = hi;
                } else {
                    return None;
                }
                te.desired_x = None;
                te.blink_epoch = Cx::time_now();
                s.sketch.text_value = te.current.text.clone();
                Some(te.clone())
            });
            if let Some(te) = snap {
                emit_live_preview(cx, &te);
            }
            return true;
        }
        KeyCode::ArrowLeft => {
            session::with(|s| {
                let Some(te) = &mut s.sketch.text_edit else { return };
                let len = te.current.text.len();
                let cur = te.cursor.min(len);
                let anc = te.anchor.min(len);
                let next = if !mods.shift && cur != anc && !mods.logo && !word_mod {
                    cur.min(anc)
                } else if mods.logo {
                    line_range_at(&te.current.text, cur).0
                } else if word_mod {
                    prev_word_boundary(&te.current.text, cur)
                } else {
                    prev_char_boundary(&te.current.text, cur)
                };
                te.cursor = next;
                if !mods.shift {
                    te.anchor = next;
                }
                te.desired_x = None;
                te.blink_epoch = Cx::time_now();
            });
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            return true;
        }
        KeyCode::ArrowRight => {
            session::with(|s| {
                let Some(te) = &mut s.sketch.text_edit else { return };
                let len = te.current.text.len();
                let cur = te.cursor.min(len);
                let anc = te.anchor.min(len);
                let next = if !mods.shift && cur != anc && !mods.logo && !word_mod {
                    cur.max(anc)
                } else if mods.logo {
                    line_range_at(&te.current.text, cur).1
                } else if word_mod {
                    next_word_boundary(&te.current.text, cur)
                } else {
                    next_char_boundary(&te.current.text, cur)
                };
                te.cursor = next;
                if !mods.shift {
                    te.anchor = next;
                }
                te.desired_x = None;
                te.blink_epoch = Cx::time_now();
            });
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            return true;
        }
        KeyCode::ArrowUp | KeyCode::ArrowDown => {
            let delta = if key == KeyCode::ArrowUp { -1 } else { 1 };
            session::with(|s| {
                let Some(te) = &mut s.sketch.text_edit else { return };
                let len = te.current.text.len();
                let cur = te.cursor.min(len);
                let (next, dx) = if mods.logo {
                    (if delta < 0 { 0 } else { len }, None)
                } else if let Some(layout) = te.current.layout() {
                    let (b, x) = layout.move_vertical(cur, delta, te.desired_x);
                    (b, Some(x))
                } else {
                    (if delta < 0 { 0 } else { len }, None)
                };
                te.cursor = next;
                if !mods.shift {
                    te.anchor = next;
                }
                te.desired_x = dx;
                te.blink_epoch = Cx::time_now();
            });
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            return true;
        }
        KeyCode::Home => {
            session::with(|s| {
                let Some(te) = &mut s.sketch.text_edit else { return };
                let next = if primary { 0 } else { line_range_at(&te.current.text, te.cursor).0 };
                te.cursor = next;
                if !mods.shift {
                    te.anchor = next;
                }
                te.desired_x = None;
                te.blink_epoch = Cx::time_now();
            });
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            return true;
        }
        KeyCode::End => {
            session::with(|s| {
                let Some(te) = &mut s.sketch.text_edit else { return };
                let next = if primary {
                    te.current.text.len()
                } else {
                    line_range_at(&te.current.text, te.cursor).1
                };
                te.cursor = next;
                if !mods.shift {
                    te.anchor = next;
                }
                te.desired_x = None;
                te.blink_epoch = Cx::time_now();
            });
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            return true;
        }
        KeyCode::Tab => {
            return handle_text(cx, "  ");
        }
        _ => {}
    }

    // Swallow all non-command keys (bare letters, numbers, space, punctuation) so viewport
    // shortcuts (`G`, `R`, `S`, `E`, `B`, `1`..`6`, etc.) never trigger while typing inline.
    if !mods.logo && !mods.control {
        return true;
    }
    false
}

/// Z-offset (mm along the sketch plane normal) where the inline 3D caret & click plane sit:
/// `0.0` for 2D sketch text, and the camera-facing cap face for 3D extruded text.
pub fn edit_plane_z_offset(state: &AppState, te: &sketch::ActiveTextEdit, pane: PaneId) -> f64 {
    if !te.from_3d {
        return 0.0;
    }
    let extrude_h = state
        .plate
        .sketch_solids
        .iter()
        .find_map(|(inst, _, make)| match make {
            SketchMake::Extrude { of, height, .. } if *inst == te.key.0 && *of == te.key.1 => Some(*height),
            _ => None,
        })
        .unwrap_or(0.0);
    if extrude_h.abs() < 1e-6 {
        return 0.0;
    }
    let cam = state.view.camera(pane);
    let fwd = cam.forward();
    let normal = te.base.plane.map_or([0.0, 0.0, 1.0], |pl| pl.normal);
    let dot = normal[0] * fwd.x as f64 + normal[1] * fwd.y as f64 + normal[2] * fwd.z as f64;
    // Camera looks along `fwd`; front side faces `-fwd`, so dot < 0 means +normal faces the camera.
    if dot <= 0.0 {
        extrude_h.max(0.0)
    } else {
        extrude_h.min(0.0)
    }
}

/// Project a viewport pointer position `pos` onto `te`'s local glyph-space `[gx, gy]` (mm).
pub fn pointer_to_local_glyph(
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    pos: DVec2,
    te: &sketch::ActiveTextEdit,
) -> Option<[f64; 2]> {
    let extra_h = edit_plane_z_offset(state, te, pane);
    let plane_pt = sketch::point_on_plane(state, rect, pos, te.base.plane, te.base.z + extra_h, pane)?;
    Some(te.current.unplace_pt(plane_pt))
}

/// True when `local_pt` falls within `te`'s layout bounds (expanded by a comfortable click margin).
pub fn local_hits_text(te: &sketch::ActiveTextEdit, local_pt: [f64; 2]) -> bool {
    let Some(layout) = te.current.layout() else { return false };
    let (lo, hi) = layout.bounds();
    let pad = (te.current.size * 0.45).clamp(2.5, 16.0);
    local_pt[0] >= lo[0] - pad
        && local_pt[0] <= hi[0] + pad
        && local_pt[1] >= lo[1] - pad
        && local_pt[1] <= hi[1] + pad
}

/// Handle a primary viewport click while inline 3D text editing is active.
/// Inside text -> place caret / word-select / line-select / begin drag selection.
/// Outside text -> commit & exit inline editing.
pub fn handle_pointer_down(
    cx: &mut Cx,
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    pos: DVec2,
    mods: KeyModifiers,
    tap_count: u32,
) -> Option<InputResponse> {
    let te = sketch::active_text_edit()?;
    let local = pointer_to_local_glyph(state, rect, pane, pos, &te);
    let hit = local.filter(|&p| local_hits_text(&te, p));
    let Some(local_pt) = hit else {
        sketch::finish_text_edit(cx, true);
        return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
    };
    let byte_off = te.current.layout().map_or(te.current.text.len(), |l| l.byte_offset_at(local_pt));
    session::with(|s| {
        let Some(te) = &mut s.sketch.text_edit else { return };
        if tap_count >= 3 {
            let (ls, le) = line_range_at(&te.current.text, byte_off);
            te.anchor = ls;
            te.cursor = le;
            te.dragging = false;
        } else if tap_count == 2 {
            let (ws, we) = word_range_at(&te.current.text, byte_off);
            te.anchor = ws;
            te.cursor = we;
            te.dragging = false;
        } else {
            te.cursor = byte_off;
            if !mods.shift {
                te.anchor = byte_off;
            }
            te.dragging = true;
        }
        te.desired_x = None;
        te.blink_epoch = Cx::time_now();
    });
    cx.set_key_focus(Area::Empty);
    crate::tools::sync_creation_ime(cx);
    crate::ui::redraw(cx, &[ids!(tool_overlay)]);
    Some(InputResponse { cursor: Some(MouseCursor::Text), ..InputResponse::consumed() })
}

/// Handle viewport pointer move while inline 3D text editing is active.
pub fn handle_pointer_move(
    cx: &mut Cx,
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    pos: DVec2,
) -> Option<InputResponse> {
    let te = sketch::active_text_edit()?;
    if te.dragging {
        if let Some(local_pt) = pointer_to_local_glyph(state, rect, pane, pos, &te) {
            let byte_off = te.current.layout().map_or(te.current.text.len(), |l| l.byte_offset_at(local_pt));
            session::with(|s| {
                if let Some(te) = &mut s.sketch.text_edit {
                    te.cursor = byte_off;
                    te.desired_x = None;
                    te.blink_epoch = Cx::time_now();
                }
            });
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
        }
        return Some(InputResponse { cursor: Some(MouseCursor::Text), ..InputResponse::consumed() });
    }
    if pointer_to_local_glyph(state, rect, pane, pos, &te).is_some_and(|p| local_hits_text(&te, p)) {
        return Some(InputResponse { cursor: Some(MouseCursor::Text), ..Default::default() });
    }
    None
}

/// Handle primary pointer release while inline 3D text editing is active.
pub fn handle_pointer_up() -> Option<InputResponse> {
    let was_dragging = session::with(|s| {
        let te = s.sketch.text_edit.as_mut()?;
        let d = te.dragging;
        te.dragging = false;
        Some(d)
    })?;
    was_dragging.then(|| InputResponse { cursor: Some(MouseCursor::Text), ..InputResponse::consumed() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ElementId;

    fn test_state_with_2d_and_3d_text() -> (AppState, SketchSpline, SketchSpline) {
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        state.tool = Tool::Select;

        let txt_2d = SketchText {
            text: "Hello\nWorld".into(),
            size: 16.0,
            center: [100.0, 90.0],
            turn: 0.0,
            ..Default::default()
        };
        let sp_2d = SketchSpline {
            instance: "sketch1".into(),
            name: "text1".into(),
            points: txt_2d.bounding_box_points(),
            z: 0.0,
            smooth: false,
            closed: true,
            handles: Vec::new(),
            shape: None,
            text: Some(txt_2d),
            plane: None,
            project: None,
        };
        let txt_3d = SketchText {
            text: "FAB".into(),
            size: 14.0,
            center: [150.0, 90.0],
            turn: 0.0,
            ..Default::default()
        };
        let sp_3d = SketchSpline {
            instance: "sketch1".into(),
            name: "text2".into(),
            points: txt_3d.bounding_box_points(),
            z: 0.0,
            smooth: false,
            closed: true,
            handles: Vec::new(),
            shape: None,
            text: Some(txt_3d),
            plane: None,
            project: None,
        };
        state.plate.sketches = vec![sp_2d.clone(), sp_3d.clone()];
        state.plate.sketch_solids.push((
            "sketch1".into(),
            "extrude1".into(),
            SketchMake::Extrude {
                of: "text2".into(),
                height: 6.0,
                top: 0.0,
                bottom: 0.0,
                top_chamfer: false,
                bottom_chamfer: false,
                taper: [1.0, 1.0],
                twist: 0.0,
            },
        ));
        state.plate.parts.push(PlatePart {
            element: Some(ElementId(7)),
            object: "sketch1/extrude1_done".into(),
            script: "sketch1".into(),
            name: "extrude1".into(),
            printed: true,
            ..Default::default()
        });
        (state, sp_2d, sp_3d)
    }

    #[test]
    fn inline_text_editing_typing_multiline_navigation_clipboard_undo_and_commit() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let (state, _, _) = test_state_with_2d_and_3d_text();
        let pane = PaneId::PLATE_ZERO;
        let plain = KeyModifiers::default();
        let cmd = KeyModifiers { logo: true, ..Default::default() };
        let shift = KeyModifiers { shift: true, ..Default::default() };

        // Start inline editing on 2D text: starts with all text selected.
        assert!(sketch::begin_text_edit(&mut cx, &state, ("sketch1".into(), "text1".into()), pane, false));
        assert!(sketch::text_editing());
        assert!(crate::tools::creation_text_active(), "inline text editing activates viewport IME/text capture");
        let te = sketch::active_text_edit().unwrap();
        assert_eq!((te.anchor, te.cursor), (0, "Hello\nWorld".len()));

        // Typing replaces selection immediately and emits live SketchPreview.
        let actions = cx.capture_actions(|cx| {
            assert!(handle_text(cx, "Maker"));
        });
        assert!(actions.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::SketchPreview(Some(live)))
                if live.splines[0].text.as_ref().map(|t| t.text.as_str()) == Some("Maker")
        )));

        // Return inserts a newline for multi-line editing, NOT commit.
        assert!(handle_key(&mut cx, KeyCode::ReturnKey, plain, false));
        assert!(sketch::text_editing());
        assert!(handle_text(&mut cx, "Pro"));
        assert_eq!(sketch::active_text_edit().unwrap().current.text, "Maker\nPro");

        // ArrowUp moves caret to line 1 while preserving X column.
        assert!(handle_key(&mut cx, KeyCode::ArrowUp, plain, false));
        let cur_up = sketch::active_text_edit().unwrap().cursor;
        assert!(cur_up <= "Maker".len(), "ArrowUp moved into first line: cursor={cur_up}");

        // Shift+End selects to end of first line, Copy reads it, Cut removes it, Undo restores it.
        assert!(handle_key(&mut cx, KeyCode::Home, plain, false));
        assert!(handle_key(&mut cx, KeyCode::End, shift, false));
        assert_eq!(handle_copy().as_deref(), Some("Maker"));
        assert_eq!(handle_cut(&mut cx).as_deref(), Some("Maker"));
        assert_eq!(sketch::active_text_edit().unwrap().current.text, "\nPro");
        assert!(handle_undo(&mut cx));
        assert_eq!(sketch::active_text_edit().unwrap().current.text, "Maker\nPro");

        // Cmd+Enter commits single SketchSet undo step and exits inline editing.
        let commit_actions = cx.capture_actions(|cx| {
            assert!(handle_key(cx, KeyCode::ReturnKey, cmd, false));
        });
        assert!(!sketch::text_editing());
        assert!(commit_actions.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::SketchSet { instance, splines })
                if instance == "sketch1"
                    && splines[0].text.as_ref().map(|t| t.text.as_str()) == Some("Maker\nPro")
        )));

        // Double-clicking 3D extruded text also enters inline editing and Escape reverts cleanly.
        assert!(sketch::begin_text_edit(&mut cx, &state, ("sketch1".into(), "text2".into()), pane, true));
        assert!(handle_text(&mut cx, "DISCARD"));
        let cancel_actions = cx.capture_actions(|cx| {
            assert!(handle_key(cx, KeyCode::Escape, plain, false));
        });
        assert!(!sketch::text_editing());
        assert!(cancel_actions.iter().any(|a| matches!(a.downcast_ref::<PartAction>(), Some(PartAction::SketchPreview(None)))));
        assert!(!cancel_actions.iter().any(|a| matches!(a.downcast_ref::<PartAction>(), Some(PartAction::SketchSet { .. }))));
    }

    #[test]
    fn typography_options_roundtrip_and_change_layout_metrics() {
        let mut t = SketchText {
            text: "AV\nTo".into(),
            size: 18.0,
            center: [50.0, 40.0],
            turn: 12.0,
            ..Default::default()
        };
        t.set_font_family("Helvetica Neue");
        t.spacing = 1.5;
        t.line_height = 2.0;
        t.set_align(0);
        t.kerning = true;
        t.uppercase = true;

        let encoded = t.to_text();
        assert!(encoded.starts_with("text2 "));
        let decoded = SketchText::from_text(&encoded).expect("text2 roundtrip");
        assert_eq!(decoded.text, t.text);
        assert_eq!(decoded.font, t.font);
        assert_eq!(decoded.style, t.style);
        assert_eq!(decoded.weight, t.weight);
        assert_eq!(decoded.italic, t.italic);
        assert_eq!(decoded.align, t.align);
        assert_eq!(decoded.kerning, t.kerning);
        assert_eq!(decoded.uppercase, t.uppercase);
        assert!((decoded.size - t.size).abs() < 1e-3);
        assert!((decoded.spacing - t.spacing).abs() < 1e-3);
        assert!((decoded.line_height - t.line_height).abs() < 1e-3);
        assert!((decoded.center[0] - t.center[0]).abs() < 1e-3);
        assert!((decoded.center[1] - t.center[1]).abs() < 1e-3);
        assert!((decoded.turn - t.turn).abs() < 1e-3);

        // Increasing tracking widens the layout; increasing line_height increases total_height.
        let l_tight = SketchText { spacing: 0.0, line_height: 1.2, ..t.clone() }.layout().unwrap();
        let l_wide = SketchText { spacing: 3.0, line_height: 2.2, ..t.clone() }.layout().unwrap();
        assert!(l_wide.widest > l_tight.widest + 2.0, "tracking widens text: {} vs {}", l_wide.widest, l_tight.widest);
        assert!(l_wide.total_height > l_tight.total_height + 10.0, "line height grows vertical span");

        // Optical kerning tightens "AV" compared to kerning off, and uppercase changes lowercase layout.
        let kern_base = SketchText { text: "AV".into(), size: 20.0, spacing: 0.0, uppercase: false, ..Default::default() };
        let l_kern_on = SketchText { kerning: true, ..kern_base.clone() }.layout().unwrap();
        let l_kern_off = SketchText { kerning: false, ..kern_base }.layout().unwrap();
        assert!(l_kern_on.widest < l_kern_off.widest, "optical kerning tightens AV: {} vs {}", l_kern_on.widest, l_kern_off.widest);

        let lc = SketchText { text: "ab".into(), size: 20.0, uppercase: false, ..Default::default() }.layout().unwrap();
        let uc = SketchText { text: "ab".into(), size: 20.0, uppercase: true, ..Default::default() }.layout().unwrap();
        assert!((uc.widest - lc.widest).abs() > 0.1, "uppercase changes layout width: {} vs {}", uc.widest, lc.widest);
    }
}
