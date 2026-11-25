//! Writing an effect document's dials, colours and wipe back into its text.
//! The gallery's SAVE rewrites only the `dials: [...]` block, the four
//! colour lines or the `wipe:` line's value and keeps every other byte, the
//! document's line ending included, so a saved document differs from the
//! one on disk only where the operator changed something.

use super::doc::{dials_block_end, DialDecl};

/// The colour keys every effect document names, in the order they are
/// written: bg (clear, fog, backdrop), a (primary), b (secondary), c
/// (highlight).
const COLOR_KEYS: [&str; 4] = ["color_bg:", "color_a:", "color_b:", "color_c:"];

/// The line ending a document uses: `"\r\n"` when its first line ends so,
/// else `"\n"`.
pub fn line_ending(source: &str) -> &'static str {
    match source.find('\n') {
        Some(end) if source[..end].ends_with('\r') => "\r\n",
        _ => "\n",
    }
}

/// `source` with its `dials: [...]` block, from the line that starts with
/// `dials:` through the matching `]`, written from `dials` in the long form,
/// one entry a line four spaces in from the `dials:` line; `None` when the
/// document has no block. The block ends where [`dials_from_text`] stops
/// reading it ([`dials_block_end`], the one scan both use), so a `]` inside
/// a string or an entry does not end it.
///
/// [`dials_from_text`]: super::doc::dials_from_text
pub fn rewrite_dials(source: &str, dials: &[DialDecl]) -> Option<String> {
    let eol = line_ending(source);
    let (start, line) = lines_at(source).find(|(_, line)| line.trim_start().starts_with("dials:"))?;
    let indent = indent_of(line);
    let open = start + source[start..].find('[')?;
    let close = dials_block_end(source, open)?;
    let entries: Vec<String> = dials.iter().map(|dial| format!("{indent}    {{name: \"{}\", bind: \"p{}\", default: {}}}", dial.label, dial.index, number(dial.default))).collect();
    let block = if entries.is_empty() {
        format!("{indent}dials: []")
    } else {
        format!("{indent}dials: [{eol}{}{eol}{indent}]", entries.join(&format!(",{eol}")))
    };
    Some(format!("{}{block}{}", &source[..start], &source[close + 1..]))
}

/// `source` with its four colour lines written from `colors` (hex from the
/// rgb bytes, alpha dropped) in the order `color_bg:`, `color_a:`,
/// `color_b:`, `color_c:`. They go where the first line that starts with a
/// colour key was, with its indent, and every other such line is removed
/// without leaving a doubled blank line behind; a trailing `// comment` on
/// any of those lines moves to the end of the last line written, in
/// document order. A document with no colour line gets the four after its
/// `category:` line, or after `engine:` when there is no category, and one
/// with neither comes back unchanged.
pub fn rewrite_colors(source: &str, colors: [[f32; 4]; 4]) -> String {
    let eol = line_ending(source);
    let starts = |line: &str, key: &str| line.trim_start().starts_with(key);
    let is_color = |line: &str| COLOR_KEYS.iter().any(|key| starts(line, key));
    let blank = |line: &str| line.trim().is_empty();
    let lines: Vec<&str> = source.split_inclusive('\n').collect();
    let first = lines.iter().position(|line| is_color(line));
    let anchor = first.or_else(|| lines.iter().position(|line| starts(line, "category:"))).or_else(|| lines.iter().position(|line| starts(line, "engine:")));
    let Some(anchor) = anchor else { return source.to_string() };
    let indent = indent_of(lines[anchor]);
    let comments: Vec<&str> = lines.iter().filter(|line| is_color(line)).filter_map(|line| line.find("//").map(|at| line[at..].trim_end())).collect();
    let mut written = COLOR_KEYS.iter().zip(colors.iter()).map(|(key, color)| format!("{indent}{key} #x{}", hex(color))).collect::<Vec<_>>().join(eol);
    if !comments.is_empty() {
        written.push(' ');
        written.push_str(&comments.join(" "));
    }
    written.push_str(eol);
    let mut out = String::with_capacity(source.len() + written.len());
    // `after_blank`: the last line kept was blank; `after_removal`: colour
    // lines were dropped since, so a blank line next would double it.
    let (mut after_blank, mut after_removal) = (false, false);
    for (at, line) in lines.iter().enumerate() {
        if is_color(line) {
            if Some(at) == first {
                out.push_str(&written);
                after_blank = false;
            } else {
                after_removal = true;
            }
            continue;
        }
        if after_removal && after_blank && blank(line) {
            after_removal = false;
            continue;
        }
        out.push_str(line);
        after_blank = blank(line);
        after_removal = false;
        if first.is_none() && at == anchor {
            if !line.ends_with('\n') {
                out.push_str(eol);
            }
            out.push_str(&written);
            after_blank = false;
        }
    }
    out
}

/// The first line of `source` that starts with `wipe:` after its indent,
/// and the byte where it starts. A `// wipe:` comment is not one.
fn wipe_line(source: &str) -> Option<(usize, &str)> {
    lines_at(source).find(|(_, line)| line.trim_start().starts_with("wipe:"))
}

/// Whether `source` has a `wipe:` line for [`rewrite_wipe`] to write: a
/// document that names its gradient wipe, or leaves the name empty for none.
pub fn has_wipe_line(source: &str) -> bool {
    wipe_line(source).is_some()
}

/// `source` with the value on its `wipe:` line written as the string `name`
/// (empty for none; a `"` or `\` in it escaped). The line keeps its indent,
/// whatever followed the old value (a `// comment`) and its line ending,
/// and every other line is kept; `None` when the document has no such line
/// ([`has_wipe_line`]).
pub fn rewrite_wipe(source: &str, name: &str) -> Option<String> {
    let (start, line) = wipe_line(source)?;
    let body = line.trim_end_matches(['\r', '\n']);
    let key = body.len() - body.trim_start().len() + "wipe:".len();
    let value = body[key..].trim_start();
    // The old value ends after its closing quote; one without quotes ends
    // where a comment or the line's trailing space starts.
    let len = match value.strip_prefix('"') {
        Some(text) => 1 + quoted_len(text),
        None => value[..value.find("//").unwrap_or(value.len())].trim_end().len(),
    };
    let escaped = name.replace('\\', "\\\\").replace('"', "\\\"");
    Some(format!("{}{} \"{escaped}\"{}{}{}", &source[..start], &body[..key], &value[len..], &line[body.len()..], &source[start + line.len()..]))
}

/// The bytes of a string's text after its opening `"`, through its closing
/// one, a backslash taking the character after it along (`\"` does not
/// close it); all of `text` when the string does not close on the line.
fn quoted_len(text: &str) -> usize {
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '"' => return at + 1,
            _ => {}
        }
    }
    text.len()
}

/// Every line of `source` with its line ending, and the byte where it starts.
fn lines_at(source: &str) -> impl Iterator<Item = (usize, &str)> {
    source.split_inclusive('\n').scan(0, |at, line| {
        let start = *at;
        *at += line.len();
        Some((start, line))
    })
}

/// The whitespace a line starts with.
fn indent_of(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

/// A dial default as the documents write it: `0.5`, `0.25`, `1.0`.
fn number(value: f32) -> String {
    let text = value.to_string();
    if text.contains('.') { text } else { text + ".0" }
}

/// `#x` hex digits of a colour's rgb bytes, alpha dropped.
fn hex(color: &[f32; 4]) -> String {
    color[..3].iter().map(|v| format!("{:02x}", (v.clamp(0.0, 1.0) * 255.0).round() as u8)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::doc::dials_from_text;

    #[test]
    fn rewrite_dials_keeps_every_other_byte_and_the_crlf() {
        let src = "// A\r\n{\r\n    name: \"X\"\r\n    dials: [\r\n        {name: \"A\", bind: \"p0\", default: 0.5},\r\n        {name: \"B\", bind: \"p1\", default: 0.2}\r\n    ]\r\n    post: []\r\n}\r\n";
        let dials = vec![DialDecl { label: "B".into(), index: 1, default: 0.9 }, DialDecl { label: "A".into(), index: 0, default: 0.5 }];
        let out = rewrite_dials(src, &dials).unwrap();
        assert_eq!(out, "// A\r\n{\r\n    name: \"X\"\r\n    dials: [\r\n        {name: \"B\", bind: \"p1\", default: 0.9},\r\n        {name: \"A\", bind: \"p0\", default: 0.5}\r\n    ]\r\n    post: []\r\n}\r\n");
        assert_eq!(dials_from_text(&out).unwrap(), dials);
    }

    #[test]
    fn rewrite_colors_replaces_or_inserts_the_four_lines() {
        let src = "{\n    name: \"X\"\n    category: \"generative\"\n    dials: [\"A\"]\n\n    color_bg: #x000000   color_a: #x111111\n\n    post: []\n}\n";
        let out = rewrite_colors(src, [[0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]]);
        assert_eq!(out, "{\n    name: \"X\"\n    category: \"generative\"\n    dials: [\"A\"]\n\n    color_bg: #x000000\n    color_a: #xff0000\n    color_b: #x00ff00\n    color_c: #x0000ff\n\n    post: []\n}\n");
    }

    #[test]
    fn rewrite_colors_keeps_the_trailing_comments_on_the_last_line() {
        let src = "{\r\n    category: \"generative\"\r\n\r\n    color_bg: #x070608\r\n    color_a: #x8a93a6      // cold steel\r\n    color_b: #xff7a2a      // forge ember\r\n    color_c: #xfff3d8      // white-hot glint\r\n\r\n    cam_orbit: 0.10\r\n}\r\n";
        let colors = [[0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]];
        let out = rewrite_colors(src, colors);
        assert_eq!(out, "{\r\n    category: \"generative\"\r\n\r\n    color_bg: #x000000\r\n    color_a: #xff0000\r\n    color_b: #x00ff00\r\n    color_c: #x0000ff // cold steel // forge ember // white-hot glint\r\n\r\n    cam_orbit: 0.10\r\n}\r\n");
        assert_eq!(rewrite_colors(&out, colors), out);
    }

    #[test]
    fn rewrite_colors_inserts_after_the_category_line_when_there_is_no_colour_line() {
        let src = "{\n    name: \"X\"\n    engine: \"screen\"\n    category: \"transform\"\n    dials: []\n}\n";
        let out = rewrite_colors(src, [[0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]]);
        assert_eq!(out, "{\n    name: \"X\"\n    engine: \"screen\"\n    category: \"transform\"\n    color_bg: #x000000\n    color_a: #xff0000\n    color_b: #x00ff00\n    color_c: #x0000ff\n    dials: []\n}\n");
    }

    #[test]
    fn rewrite_colors_leaves_no_doubled_blank_line_where_a_colour_line_went() {
        let src = "{\n    engine: \"x\"\n    color_bg: #x111111\n\n    count: 1\n\n    color_a: #x222222\n    color_b: #x333333\n\n    post: []\n}\n";
        let out = rewrite_colors(src, [[0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]]);
        assert_eq!(out, "{\n    engine: \"x\"\n    color_bg: #x000000\n    color_a: #xff0000\n    color_b: #x00ff00\n    color_c: #x0000ff\n\n    count: 1\n\n    post: []\n}\n");
    }

    #[test]
    fn a_bracket_inside_a_string_does_not_end_the_dials_block() {
        let src = "{\n    dials: [\n        {name: \"A]\", bind: \"p0\", default: 0.5}\n    ]\n    post: []\n}\n";
        let dials = vec![DialDecl { label: "Z".into(), index: 0, default: 0.25 }];
        let out = rewrite_dials(src, &dials).unwrap();
        assert_eq!(out, "{\n    dials: [\n        {name: \"Z\", bind: \"p0\", default: 0.25}\n    ]\n    post: []\n}\n");
    }

    #[test]
    fn a_document_without_a_dials_block_is_none() {
        assert_eq!(rewrite_dials("{\r\n    name: \"X\"\r\n}\r\n", &[]), None);
    }

    #[test]
    fn rewrite_colors_writes_after_the_engine_line_without_a_category() {
        let src = "{\r\n    engine: \"screen\"\r\n    mode: \"x\"\r\n}\r\n";
        let out = rewrite_colors(src, [[0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 0.0], [0.5, 0.5, 0.5, 1.0], [1.0, 0.5, 0.0, 1.0]]);
        assert_eq!(out, "{\r\n    engine: \"screen\"\r\n    color_bg: #x000000\r\n    color_a: #xffffff\r\n    color_b: #x808080\r\n    color_c: #xff8000\r\n    mode: \"x\"\r\n}\r\n");
    }

    /// SAVE writes the wipe picked into the `wipe:` line's string, the
    /// line's indent, comment and CRLF kept, and back to empty for none.
    #[test]
    fn rewrite_wipe_writes_the_name_and_keeps_the_rest() {
        let src = "{\r\n    time_ring: 4\r\n    wipe: \"\"\r\n\r\n    dials: []\r\n}\r\n";
        assert!(has_wipe_line(src));
        let out = rewrite_wipe(src, "clockwork").unwrap();
        assert_eq!(out, "{\r\n    time_ring: 4\r\n    wipe: \"clockwork\"\r\n\r\n    dials: []\r\n}\r\n");
        assert_eq!(rewrite_wipe(&out, "").unwrap(), src);
        // A comment after the value stays; a quote in the name is escaped.
        let src = "{\n    wipe: \"polka\"   // the dots\n}\n";
        assert_eq!(rewrite_wipe(src, "a \"b\"").unwrap(), "{\n    wipe: \"a \\\"b\\\"\"   // the dots\n}\n");
        // An escaped quote does not end the old value; a value without
        // quotes ends at its comment; a file without a final line ending
        // keeps none.
        assert_eq!(rewrite_wipe("{\n    wipe: \"x\\\"y\" // c\n}\n", "z").unwrap(), "{\n    wipe: \"z\" // c\n}\n");
        assert_eq!(rewrite_wipe("{\n    wipe: nil // c\n}\n", "z").unwrap(), "{\n    wipe: \"z\" // c\n}\n");
        assert_eq!(rewrite_wipe("{ x: 1\nwipe:\"a\"", "b").unwrap(), "{ x: 1\nwipe: \"b\"");
    }

    /// A document without a `wipe:` line has no place for a wipe: a comment
    /// that mentions the key is not one.
    #[test]
    fn a_document_without_a_wipe_line_is_none() {
        let src = "{\n    name: \"X\"\n    // wipe: \"polka\"\n    dials: []\n}\n";
        assert!(!has_wipe_line(src));
        assert_eq!(rewrite_wipe(src, "polka"), None);
    }

    #[test]
    fn line_ending_follows_the_first_line() {
        assert_eq!(line_ending("{\r\n}\n"), "\r\n");
        assert_eq!(line_ending("{\n}\r\n"), "\n");
        assert_eq!(line_ending("{}"), "\n");
    }
}
