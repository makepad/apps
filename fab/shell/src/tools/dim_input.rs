//! Shared dynamic textual dimension input for interactive 3D primitive and 2D sketch creation.
//!
//! Pressing `Tab` during creation activates inline numeric entry positioned dynamically beside
//! the object's live geometry (`Width`, `Depth`, `Height`, `Radius`, `Angle`, `Sides`, etc.).
//! Subsequent `Tab` / `Shift+Tab` presses cycle between fields, typing updates the live 3D/2D
//! preview immediately (supporting simple arithmetic like `25/2` or `10+5`), `Up`/`Down` arrows
//! nudge the focused value, `Enter` commits with exact values, and `Escape` exits textual input.

use makepad_widgets_core::*;

/// One editable numeric dimension field shown dynamically beside a primitive or sketch object.
#[derive(Clone, Debug, PartialEq)]
pub struct DimField {
    pub label: &'static str,
    pub unit: &'static str,
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub integer: bool,
    pub text: String,
    pub edited: bool,
}

impl DimField {
    pub fn mm(label: &'static str, value: f64, min: f64, max: f64) -> Self {
        let v = round1(value.clamp(min, max));
        Self {
            label,
            unit: "mm",
            value: v,
            min,
            max,
            integer: false,
            text: format_value(v, false),
            edited: false,
        }
    }

    pub fn deg(label: &'static str, value: f64, min: f64, max: f64) -> Self {
        let v = round1(value.clamp(min, max));
        Self {
            label,
            unit: "°",
            value: v,
            min,
            max,
            integer: false,
            text: format_value(v, false),
            edited: false,
        }
    }

    pub fn count(label: &'static str, value: u32, min: u32, max: u32) -> Self {
        let v = (value.clamp(min, max)) as f64;
        Self {
            label,
            unit: "",
            value: v,
            min: min as f64,
            max: max as f64,
            integer: true,
            text: format_value(v, true),
            edited: false,
        }
    }

    /// True when the current text buffer is non-empty yet doesn't parse to a finite number.
    pub fn is_invalid(&self) -> bool {
        !self.text.trim().is_empty() && eval_expr(&self.text).is_none()
    }

    /// Re-parse `self.text` into `self.value` (clamped to `[min, max]`) if valid.
    pub fn sync_from_text(&mut self) -> bool {
        let Some(raw) = eval_expr(&self.text) else {
            return false;
        };
        let mut v = raw.clamp(self.min, self.max);
        if self.integer {
            v = v.round().clamp(self.min, self.max);
        }
        if (v - self.value).abs() > 1e-9 || !self.edited {
            self.value = v;
            self.edited = true;
            return true;
        }
        false
    }

    /// Commit any valid typed expression and normalize `self.text` to match `self.value`.
    pub fn normalize(&mut self) {
        let _ = self.sync_from_text();
        self.text = format_value(self.value, self.integer);
    }
}

/// Active multi-field textual dimension input session.
#[derive(Clone, Debug, PartialEq)]
pub struct DimInput {
    pub fields: Vec<DimField>,
    pub focus: usize,
    /// When true, the entire focused field text is selected so the first typed character replaces it.
    pub replace_on_type: bool,
}

impl DimInput {
    pub fn new(fields: Vec<DimField>) -> Self {
        Self {
            fields,
            focus: 0,
            replace_on_type: true,
        }
    }

    pub fn value(&self, index: usize) -> f64 {
        self.fields.get(index).map_or(0.0, |f| f.value)
    }

    pub fn any_edited(&self) -> bool {
        self.fields.iter().any(|f| f.edited)
    }

    /// Advance (`reverse == false`) or retreat (`reverse == true`) focus to the next field.
    pub fn focus_next(&mut self, reverse: bool) {
        if self.fields.is_empty() {
            return;
        }
        if let Some(cur) = self.fields.get_mut(self.focus) {
            cur.normalize();
        }
        let n = self.fields.len();
        self.focus = if reverse {
            (self.focus + n - 1) % n
        } else {
            (self.focus + 1) % n
        };
        self.replace_on_type = true;
    }

    /// Finalize all fields before committing the object.
    pub fn finalize(&mut self) {
        for f in &mut self.fields {
            f.normalize();
        }
    }

    /// Append valid numeric / arithmetic characters from OS text input into the focused field.
    /// Returns true if the buffer changed.
    pub fn push_str(&mut self, s: &str) -> bool {
        let Some(field) = self.fields.get_mut(self.focus) else { return false };
        let mut changed = false;
        for ch in s.chars() {
            let mapped = match ch {
                '0'..='9' => Some(ch),
                '.' | ',' if !field.integer => Some('.'),
                '-' if !field.integer => Some('-'),
                '+' | '*' | '/' | '(' | ')' => Some(ch),
                _ => None,
            };
            let Some(c) = mapped else { continue };
            if self.replace_on_type {
                field.text.clear();
                self.replace_on_type = false;
            }
            if field.text.len() < 24 {
                field.text.push(c);
                changed = true;
            }
        }
        if changed {
            field.edited = true;
            let _ = field.sync_from_text();
        }
        changed
    }

    /// Map a raw `KeyCode` + modifiers to a character for direct viewport key dispatch / tests.
    pub fn push_key(&mut self, key: KeyCode, mods: KeyModifiers) -> bool {
        if mods.control || mods.logo || mods.alt {
            return false;
        }
        let s: Option<&str> = match key {
            KeyCode::Key0 | KeyCode::Numpad0 if !mods.shift => Some("0"),
            KeyCode::Key1 | KeyCode::Numpad1 if !mods.shift => Some("1"),
            KeyCode::Key2 | KeyCode::Numpad2 if !mods.shift => Some("2"),
            KeyCode::Key3 | KeyCode::Numpad3 if !mods.shift => Some("3"),
            KeyCode::Key4 | KeyCode::Numpad4 if !mods.shift => Some("4"),
            KeyCode::Key5 | KeyCode::Numpad5 if !mods.shift => Some("5"),
            KeyCode::Key6 | KeyCode::Numpad6 if !mods.shift => Some("6"),
            KeyCode::Key7 | KeyCode::Numpad7 if !mods.shift => Some("7"),
            KeyCode::Key8 if mods.shift => Some("*"),
            KeyCode::Key8 | KeyCode::Numpad8 => Some("8"),
            KeyCode::Key9 if mods.shift => Some("("),
            KeyCode::Key9 | KeyCode::Numpad9 => Some("9"),
            KeyCode::Key0 if mods.shift => Some(")"),
            KeyCode::Period | KeyCode::NumpadDecimal | KeyCode::Comma if !mods.shift => Some("."),
            KeyCode::Minus | KeyCode::NumpadSubtract if !mods.shift => Some("-"),
            KeyCode::Equals if mods.shift => Some("+"),
            KeyCode::NumpadAdd => Some("+"),
            KeyCode::NumpadMultiply => Some("*"),
            KeyCode::Slash | KeyCode::NumpadDivide if !mods.shift => Some("/"),
            _ => None,
        };
        s.is_some_and(|ch| self.push_str(ch))
    }

    /// Select the entire focused field so the next typed character or Backspace replaces it.
    pub fn select_all(&mut self) -> bool {
        if self.fields.get(self.focus).is_none() {
            return false;
        }
        self.replace_on_type = true;
        true
    }

    /// Handle Backspace in the focused field.
    pub fn backspace(&mut self) -> bool {
        let Some(field) = self.fields.get_mut(self.focus) else { return false };
        if self.replace_on_type {
            field.text.clear();
            self.replace_on_type = false;
            field.edited = true;
            return true;
        }
        if field.text.pop().is_some() {
            field.edited = true;
            let _ = field.sync_from_text();
            return true;
        }
        false
    }

    /// Step the focused field up or down with arrow keys.
    pub fn nudge(&mut self, sign: f64, mods: KeyModifiers) -> bool {
        let Some(field) = self.fields.get_mut(self.focus) else { return false };
        let step = if field.integer {
            1.0
        } else if mods.shift {
            0.1
        } else if mods.alt {
            5.0
        } else {
            1.0
        };
        let next = (field.value + sign * step).clamp(field.min, field.max);
        let next = if field.integer { next.round() } else { round1(next) };
        field.value = next;
        field.text = format_value(next, field.integer);
        field.edited = true;
        self.replace_on_type = false;
        true
    }
}

/// Screen-space pill descriptor handed from primitive/sketch tools to `overlay.rs`.
#[derive(Clone, Debug)]
pub struct DimPill {
    pub anchor: DVec2,
    pub label: &'static str,
    pub text: String,
    pub unit: &'static str,
    pub active: bool,
    pub selected_all: bool,
    pub invalid: bool,
}

pub fn round1(v: f64) -> f64 {
    let r = (v * 10.0).round() / 10.0;
    if r.abs() < 1e-9 { 0.0 } else { r }
}

pub fn format_value(v: f64, integer: bool) -> String {
    if integer {
        format!("{}", v.round() as i64)
    } else {
        let r = round1(v);
        if (r - r.round()).abs() < 1e-6 {
            format!("{}", r.round() as i64)
        } else {
            format!("{r:.1}")
        }
    }
}

/// Evaluate a simple numeric or arithmetic expression (`25`, `12.5`, `50/2`, `10+4.5`, `(12+8)*2`).
pub fn eval_expr(input: &str) -> Option<f64> {
    let bytes: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .map(|b| if b == b',' { b'.' } else { b })
        .collect();
    if bytes.is_empty() {
        return None;
    }
    let mut pos = 0usize;
    let val = parse_add(&bytes, &mut pos)?;
    if pos == bytes.len() && val.is_finite() {
        Some(val)
    } else {
        None
    }
}

fn parse_add(b: &[u8], pos: &mut usize) -> Option<f64> {
    let mut lhs = parse_mul(b, pos)?;
    while *pos < b.len() {
        match b[*pos] {
            b'+' => {
                *pos += 1;
                lhs += parse_mul(b, pos)?;
            }
            b'-' => {
                *pos += 1;
                lhs -= parse_mul(b, pos)?;
            }
            _ => break,
        }
    }
    Some(lhs)
}

fn parse_mul(b: &[u8], pos: &mut usize) -> Option<f64> {
    let mut lhs = parse_unary(b, pos)?;
    while *pos < b.len() {
        match b[*pos] {
            b'*' => {
                *pos += 1;
                lhs *= parse_unary(b, pos)?;
            }
            b'/' => {
                *pos += 1;
                let rhs = parse_unary(b, pos)?;
                if rhs.abs() < 1e-12 {
                    return None;
                }
                lhs /= rhs;
            }
            _ => break,
        }
    }
    Some(lhs)
}

fn parse_unary(b: &[u8], pos: &mut usize) -> Option<f64> {
    if *pos < b.len() && b[*pos] == b'+' {
        *pos += 1;
        return parse_unary(b, pos);
    }
    if *pos < b.len() && b[*pos] == b'-' {
        *pos += 1;
        return Some(-parse_unary(b, pos)?);
    }
    parse_primary(b, pos)
}

fn parse_primary(b: &[u8], pos: &mut usize) -> Option<f64> {
    if *pos < b.len() && b[*pos] == b'(' {
        *pos += 1;
        let v = parse_add(b, pos)?;
        if *pos < b.len() && b[*pos] == b')' {
            *pos += 1;
            return Some(v);
        }
        return None;
    }
    let start = *pos;
    let mut has_digit = false;
    let mut has_dot = false;
    while *pos < b.len() {
        match b[*pos] {
            b'0'..=b'9' => {
                has_digit = true;
                *pos += 1;
            }
            b'.' if !has_dot => {
                has_dot = true;
                *pos += 1;
            }
            _ => break,
        }
    }
    if !has_digit {
        return None;
    }
    std::str::from_utf8(&b[start..*pos]).ok()?.parse::<f64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expr_parser_evaluates_numbers_and_arithmetic() {
        assert_eq!(eval_expr("25"), Some(25.0));
        assert_eq!(eval_expr("12.5"), Some(12.5));
        assert_eq!(eval_expr("12,5"), Some(12.5));
        assert_eq!(eval_expr("50/2"), Some(25.0));
        assert_eq!(eval_expr("10 + 4.5 * 2"), Some(19.0));
        assert_eq!(eval_expr("(10+5)/3"), Some(5.0));
        assert_eq!(eval_expr("-45"), Some(-45.0));
        assert_eq!(eval_expr(""), None);
        assert_eq!(eval_expr("10/0"), None);
        assert_eq!(eval_expr("10+"), None);
    }

    #[test]
    fn dim_input_tabs_replaces_and_nudges() {
        let mut d = DimInput::new(vec![
            DimField::mm("W", 20.0, 1.0, 400.0),
            DimField::mm("H", 15.0, 1.0, 400.0),
        ]);
        assert!(d.replace_on_type);
        assert!(d.push_str("35.5"));
        assert!(!d.replace_on_type);
        assert!((d.value(0) - 35.5).abs() < 1e-6);

        d.focus_next(false);
        assert_eq!(d.focus, 1);
        assert!(d.replace_on_type);
        assert!(d.push_str("50/2"));
        assert!((d.value(1) - 25.0).abs() < 1e-6);

        d.nudge(1.0, KeyModifiers::default());
        assert!((d.value(1) - 26.0).abs() < 1e-6);

        d.focus_next(true);
        assert_eq!(d.focus, 0);
        assert_eq!(d.fields[1].text, "26");
    }
}
