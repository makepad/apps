//! Readouts are `Display` values, written into buffers that keep their storage: a picture drawn
//! again writes its texts where the last one's were.
use crate::math_channel::MathUnit;
use std::fmt::{self, Display, Write};

const HERTZ: &[(f64, &str)] = &[(1e9, "G"), (1e6, "M"), (1e3, "k"), (1., "")];

/// A value with its digits, metric prefix and unit; a dash when it is not finite.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Quantity<'a> {
    value: f64,
    precision: usize,
    unit: &'a str,
    /// The prefixes to choose from, largest first.
    scales: &'a [(f64, &'a str)],
}

impl<'a> Quantity<'a> {
    pub(crate) fn new(value: f64, precision: usize, unit: &'a str, scales: &'a [(f64, &'a str)]) -> Self {
        Self { value, precision, unit, scales }
    }

    /// A value in the unit of its channel or math trace.
    pub(crate) fn amount(value: f64, digits: usize, unit: MathUnit) -> Self {
        use MathUnit::*;
        let scales: &[(f64, &str)] = match unit {
            Volts | Amps | Watts | Joules => &[(1e3, "k"), (1., ""), (1e-3, "m"), (1e-6, "µ")],
            // A prefix on a square would be squared with it.
            VoltsSquared | AmpsSquared | Ratio | Mixed => &[(1., "")],
            _ => &[(1e9, "G"), (1e6, "M"), (1e3, "k"), (1., ""), (1e-3, "m"), (1e-6, "µ"), (1e-9, "n")],
        };
        Self::new(value, digits, unit.symbol(), scales)
    }

    pub(crate) fn seconds(value: f64, digits: usize) -> Self {
        Self::new(value, digits, "s", &[(1., ""), (1e-3, "m"), (1e-6, "µ"), (1e-9, "n")])
    }

    pub(crate) fn hertz(value: f64, digits: usize) -> Self { Self::new(value, digits, "Hz", HERTZ) }
}

impl Display for Quantity<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Self { value, precision, unit, scales } = *self;
        if !value.is_finite() { return f.write_str("—"); }
        let smallest = scales.last().unwrap();
        let prefix = if value.abs() < smallest.0 * 0.001 {
            f.write_str("0")?;
            ""
        } else {
            let &(scale, prefix) = scales.iter().find(|(scale, _)| value.abs() >= *scale).unwrap_or(smallest);
            let scaled = value / scale;
            let decimals = (precision as i32 - 1 - scaled.abs().log10().floor() as i32).clamp(0, 5) as usize;
            write!(f, "{scaled:.decimals$}")?;
            prefix
        };
        if prefix.is_empty() && unit.is_empty() { Ok(()) } else { write!(f, " {prefix}{unit}") }
    }
}

/// `text` with one space between its words.
pub(crate) fn words(text: &str) -> impl Display + '_ {
    fmt::from_fn(move |f| text.split_whitespace().enumerate().try_for_each(|(i, word)| {
        if i > 0 { f.write_char(' ')?; }
        f.write_str(word)
    }))
}

/// Writes `line` over what `text` holds.
pub(crate) fn rewrite(text: &mut String, line: impl Display) -> &str {
    text.clear();
    let _ = write!(text, "{line}");
    text
}

/// Cuts `text` to `max` characters, the last an ellipsis when some are left out.
pub(crate) fn fit(text: &mut String, max: usize) -> &str {
    if text.chars().nth(max).is_some() {
        let cut = text.char_indices().nth(max.saturating_sub(1)).map_or(0, |(at, _)| at);
        text.truncate(cut);
        text.push('…');
    }
    text
}

/// Lines of text in one buffer.
#[derive(Default)]
pub(crate) struct TextLines { text: String, ends: Vec<usize> }

impl TextLines {
    pub(crate) fn clear(&mut self) {
        self.text.clear();
        self.ends.clear();
    }

    /// Adds a line and returns its index.
    pub(crate) fn push(&mut self, line: impl Display) -> usize {
        let _ = write!(self.text, "{line}");
        self.ends.push(self.text.len());
        self.ends.len() - 1
    }

    pub(crate) fn len(&self) -> usize { self.ends.len() }

    pub(crate) fn get(&self, i: usize) -> &str {
        let start = if i == 0 { 0 } else { self.ends[i - 1] };
        &self.text[start..self.ends[i]]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantities_choose_their_prefix_and_leave_no_space_without_a_unit() {
        let shown = |q: Quantity| q.to_string();
        assert_eq!(shown(Quantity::amount(0.0125, 3, MathUnit::Volts)), "12.5 mV");
        assert_eq!(shown(Quantity::amount(-1234., 3, MathUnit::Volts)), "-1.23 kV");
        assert_eq!(shown(Quantity::amount(0., 3, MathUnit::Amps)), "0 A");
        assert_eq!(shown(Quantity::seconds(f64::NAN, 3)), "—");
        assert_eq!(shown(Quantity::hertz(50., 4)), "50.00 Hz");
        assert_eq!([0., 1.5].map(|v| shown(Quantity::new(v, 2, "", &[(1., "")]))), ["0", "1.5"]);
    }

    #[test]
    fn a_long_line_ends_in_an_ellipsis() {
        for (max, shown) in [(1, "…"), (3, "Δt…"), (4, "Δt µ"), (9, "Δt µ")] {
            assert_eq!(fit(&mut "Δt µ".to_owned(), max), shown);
        }
    }

    /// The texts of a picture, written again with other values, reuse the storage of the last ones.
    #[test]
    fn a_picture_written_again_allocates_nothing() {
        let (mut text, mut lines) = (String::new(), TextLines::default());
        let mut picture = |v: f64| crate::test_alloc::measured(|| {
            for div in -5..=5 { rewrite(&mut text, Quantity::seconds(v + f64::from(div) * 1e-6, 3)); }
            rewrite(&mut text, format_args!("{}   Awaiting", words("Initializing   FPGA...")));
            assert_eq!(fit(&mut text, 13), "Initializing…");
            lines.clear();
            for n in 1..=4 { lines.push(format_args!("CH{n}  {}/div", Quantity::amount(v * f64::from(n), 2, MathUnit::Volts))); }
            assert_eq!((lines.len(), lines.get(3).starts_with("CH4  ")), (4, true));
        });
        assert!(picture(1.234) > 0, "premise: the first picture makes the storage");
        assert_eq!(picture(4.321), 0);
    }
}
