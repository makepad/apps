//! RTF exchanges formatted paragraphs and basic tables. Reader state is scoped
//! by groups. No objects, pictures, field instructions or embedded data run.
use crate::doc::*;
use std::collections::HashMap;
use std::fmt::Write;
use std::mem::take;

fn alignment(align: TextAlign) -> &'static str {
    match align {
        TextAlign::Left => "\\ql",
        TextAlign::Center => "\\qc",
        TextAlign::Right => "\\qr",
        TextAlign::Justify => "\\qj",
    }
}

fn write_text(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '{' | '}' | '\\' => { out.push('\\'); out.push(ch); }
            '\n' => out.push_str("\\line "),
            '\t' => out.push_str("\\tab "),
            ' '..='~' => out.push(ch),
            _ => {
                for &unit in ch.encode_utf16(&mut [0; 2]).iter() {
                    let _ = write!(out, "\\u{}?", unit as i16);
                }
            }
        }
    }
}

#[derive(Default)]
struct Writer {
    palette: HashMap<u32, usize>,
    colors: String,
    body: String,
}

impl Writer {
    fn color(&mut self, control: &str, rgba: Option<u32>) {
        let Some(color) = rgba else { return };
        let idx = if let Some(idx) = self.palette.get(&color) {
            *idx
        } else {
            let idx = self.palette.len() + 1;
            self.palette.insert(color, idx);
            let _ = write!(self.colors, "\\red{}\\green{}\\blue{};",
                color >> 24, (color >> 16) & 255, (color >> 8) & 255);
            idx
        };
        let _ = write!(self.body, "\\{control}{idx}");
    }

    fn runs(&mut self, runs: &[Run]) {
        for run in runs {
            let style = &run.style;
            self.body.push('{');
            if style.code {
                self.body.push_str("\\f2");
            } else {
                self.body.push_str(match style.font_family {
                    FontFamily::Sans => "\\f0",
                    FontFamily::Serif => "\\f1",
                    FontFamily::Mono => "\\f2",
                });
            }
            if style.bold { self.body.push_str("\\b"); }
            if style.italic { self.body.push_str("\\i"); }
            if style.underline { self.body.push_str("\\ul"); }
            if style.strike { self.body.push_str("\\strike"); }
            if let Some(size) = style.font_size_pt {
                let _ = write!(self.body, "\\fs{}", (size * 2.0).round() as i32);
            }
            self.color("cf", style.color);
            self.color("highlight", style.highlight);
            self.body.push(' ');
            write_text(&mut self.body, &run.text);
            self.body.push('}');
        }
    }

    fn table(&mut self, table: &TableData, width: f32) {
        for (i, row) in std::iter::once(&table.headers).chain(&table.rows).enumerate() {
            if row.is_empty() {
                continue;
            }
            self.body.push_str("\\trowd\\trgaph72");
            if i == 0 {
                self.body.push_str("\\trhdr");
            }
            let mut end = 0.0;
            for j in 0..row.len() {
                end += table.col_widths_frac.get(j).copied().unwrap_or(1.0 / row.len() as f32);
                let _ = write!(self.body, "\\cellx{}", (width * 20.0 * end).round() as i32);
            }
            for cell in row {
                let _ = write!(self.body, "\\pard\\plain\\intbl{}", alignment(cell.align));
                self.runs(&cell.runs);
                self.body.push_str("\\cell ");
            }
            self.body.push_str("\\row\n");
        }
    }
}

pub fn encode(doc: &WriteDoc) -> String {
    let mut writer = Writer::default();
    let mut number = 0;
    for block in &doc.blocks {
        if !matches!(block.kind, BlockKind::NumberedList { .. }) {
            number = 0;
        }
        if let BlockKind::Table(table) = &block.kind {
            writer.table(table, doc.page.width_pt - doc.page.margin_left_pt - doc.page.margin_right_pt);
            continue;
        }
        let _ = write!(writer.body, "\\pard\\plain{}", alignment(block.align));
        match &block.kind {
            BlockKind::Heading(n) => {
                let _ = write!(writer.body, "\\s{n}\\outlinelevel{}", n.saturating_sub(1));
            }
            BlockKind::BulletList { indent } | BlockKind::NumberedList { indent }
            | BlockKind::Checklist { indent, .. } => {
                let _ = write!(writer.body, "\\li{}\\fi-360 ", (u32::from(*indent) + 1) * 360);
                match block.kind {
                    BlockKind::BulletList { .. } => writer.body.push_str("\\bullet"),
                    BlockKind::NumberedList { .. } => {
                        number += 1;
                        let _ = write!(writer.body, "{number}.");
                    }
                    BlockKind::Checklist { checked, .. } => {
                        write_text(&mut writer.body, if checked { "☑" } else { "☐" });
                    }
                    _ => {}
                }
                writer.body.push_str("\\tab ");
            }
            BlockKind::Image(image) => {
                writer.body.push(' ');
                if image.caption.is_empty() {
                    write_text(&mut writer.body, &image.alt);
                } else {
                    writer.runs(&image.caption);
                }
            }
            BlockKind::HorizontalRule => writer.body.push_str("\\brdrb\\brdrs\\brdrw10"),
            BlockKind::Blockquote => writer.body.push_str("\\s5\\li720\\ri720"),
            BlockKind::CodeBlock { .. } => writer.body.push_str("\\s6"),
            _ => {}
        }
        writer.runs(&block.runs);
        writer.body.push_str("\\par\n");
    }
    let mut out = String::from("{\\rtf1\\ansi\\ansicpg1252\\deff0\\uc1\n");
    out.push_str("{\\fonttbl{\\f0\\fswiss Arial;}{\\f1\\froman Georgia;}{\\f2\\fmodern Courier New;}}\n");
    let _ = writeln!(out, "{{\\colortbl;{}}}", writer.colors);
    out.push_str("{\\stylesheet{\\s0\\fs26 Normal;}");
    for (i, size) in [52, 42, 36, 30].iter().enumerate() {
        let _ = write!(out, "{{\\s{}\\b\\fs{size} Heading {};}}", i + 1, i + 1);
    }
    out.push_str("{\\s5\\li720\\ri720 Quote;}{\\s6\\f2 Code;}}\n");
    out.push_str(&writer.body);
    out.push('}');
    out
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Destination {
    #[default]
    Body,
    FontTable,
    ColorTable,
    Skip,
}

#[derive(Clone)]
struct State {
    dest: Destination,
    style: RunStyle,
    font: i32,
    uc: usize,
}

impl Default for State {
    fn default() -> Self {
        Self { dest: Destination::Body, style: RunStyle::default(), font: 0, uc: 1 }
    }
}

#[derive(Default)]
struct Reader {
    state: State,
    stack: Vec<State>,
    fonts: HashMap<i32, FontFamily>,
    palette: Vec<Option<u32>>,
    rgb: Option<u32>,
    fallback: usize,
    high: Option<u16>,
    blocks: Vec<Block>,
    block: Block,
    indent: u8,
    row: Option<Vec<TableCell>>,
}

impl Reader {
    fn text(&mut self, ch: char) {
        if self.fallback > 0 {
            self.fallback -= 1;
            return;
        }
        match self.state.dest {
            Destination::ColorTable if ch == ';' => self.palette.push(self.rgb.take()),
            Destination::Body => {
                if self.high.take().is_some() {
                    self.text(char::REPLACEMENT_CHARACTER);
                }
                let runs = &mut self.block.runs;
                if let Some(last) = runs.last_mut() {
                    if last.style == self.state.style {
                        last.text.push(ch);
                        return;
                    }
                }
                runs.push(Run { text: ch.to_string(), style: self.state.style.clone() });
            }
            _ => {}
        }
    }

    fn unicode(&mut self, unit: u16) {
        self.fallback = 0;
        if let Some(high) = self.high.take() {
            if (0xdc00..=0xdfff).contains(&unit) {
                let cp = 0x10000 + ((u32::from(high) - 0xd800) << 10) + u32::from(unit) - 0xdc00;
                self.text(char::from_u32(cp).unwrap_or(char::REPLACEMENT_CHARACTER));
                self.fallback = self.state.uc;
                return;
            }
            self.text(char::REPLACEMENT_CHARACTER);
        }
        if (0xd800..=0xdbff).contains(&unit) {
            self.high = Some(unit);
        } else {
            self.text(char::from_u32(u32::from(unit)).unwrap_or(char::REPLACEMENT_CHARACTER));
        }
        self.fallback = self.state.uc;
    }

    fn paragraph(&mut self) {
        let mut block = take(&mut self.block);
        if let Some(first) = block.runs.first_mut() {
            if let Some((label, _)) = first.text.split_once('\t') {
                let indent = self.indent;
                let kind = match label {
                    "•" => Some(BlockKind::BulletList { indent }),
                    "☐" | "☑" => Some(BlockKind::Checklist { checked: label == "☑", indent }),
                    _ if label.strip_suffix('.').is_some_and(|s| s.parse::<u64>().is_ok()) => {
                        Some(BlockKind::NumberedList { indent })
                    }
                    _ => None,
                };
                if let Some(kind) = kind {
                    block.kind = kind;
                    let prefix = label.len() + 1;
                    first.text.drain(..prefix);
                }
            }
        }
        self.block.align = block.align;
        self.blocks.push(block);
    }

    fn cell(&mut self) {
        let block = take(&mut self.block);
        self.row.get_or_insert_with(Vec::new).push(TableCell { runs: block.runs, align: block.align });
    }

    fn end_row(&mut self) {
        if !self.block.runs.is_empty() {
            self.cell();
        }
        if let Some(row) = self.row.take() {
            if let Some(Block { kind: BlockKind::Table(t), .. }) = self.blocks.last_mut() {
                t.rows.push(row);
            } else {
                let table = TableData { headers: row, ..TableData::default() };
                self.blocks.push(Block { kind: BlockKind::Table(table), ..Block::default() });
            }
        }
    }

    fn control(&mut self, word: &str, arg: Option<i32>) {
        let n = arg.unwrap_or(1);
        if self.state.dest == Destination::Skip {
            return;
        }
        match word {
            "fonttbl" => self.state.dest = Destination::FontTable,
            "colortbl" => self.state.dest = Destination::ColorTable,
            "info" | "stylesheet" | "pict" | "object" | "objdata" | "header" | "footer"
            | "fldinst" | "listtable" | "listoverridetable" | "filetbl" | "generator"
            | "xmlnstbl" | "datastore" | "themedata" | "annotation" | "footnote" => {
                self.state.dest = Destination::Skip;
            }
            _ => {}
        }
        match self.state.dest {
            Destination::Skip => {}
            Destination::ColorTable => {
                let shift = match word {
                    "red" => 24, "green" => 16, "blue" => 8, _ => return,
                };
                *self.rgb.get_or_insert(255) |= (n.clamp(0, 255) as u32) << shift;
            }
            Destination::FontTable => {
                if word == "f" {
                    self.state.font = n;
                } else {
                    let family = match word {
                        "froman" => FontFamily::Serif,
                        "fmodern" => FontFamily::Mono,
                        "fswiss" | "fnil" => FontFamily::Sans,
                        _ => return,
                    };
                    self.fonts.insert(self.state.font, family);
                }
            }
            Destination::Body => match word {
                "plain" => self.state.style = RunStyle::default(),
                "pard" => {
                    self.block.align = TextAlign::Left;
                    self.block.kind = BlockKind::Paragraph;
                    self.indent = 0;
                }
                "b" => self.state.style.bold = n != 0,
                "i" => self.state.style.italic = n != 0,
                "ul" | "uldb" | "uld" => self.state.style.underline = n != 0,
                "ulnone" => self.state.style.underline = false,
                "strike" => self.state.style.strike = n != 0,
                "fs" if n > 0 => self.state.style.font_size_pt = Some(n as f32 * 0.5),
                "f" => self.state.style.font_family = self.fonts.get(&n).copied().unwrap_or_default(),
                "cf" => self.state.style.color = self.palette.get(n as usize).copied().flatten(),
                "highlight" | "cb" => self.state.style.highlight = self.palette.get(n as usize).copied().flatten(),
                "ql" => self.block.align = TextAlign::Left,
                "qc" => self.block.align = TextAlign::Center,
                "qr" => self.block.align = TextAlign::Right,
                "qj" => self.block.align = TextAlign::Justify,
                "li" => self.indent = (n / 360 - 1).clamp(0, 255) as u8,
                "outlinelevel" if (0..=3).contains(&n) => self.block.kind = BlockKind::Heading(n as u8 + 1),
                "s" if n == 5 => self.block.kind = BlockKind::Blockquote,
                "s" if n == 6 => self.block.kind = BlockKind::CodeBlock { lang: String::new() },
                "brdrb" => self.block.kind = BlockKind::HorizontalRule,
                "uc" => self.state.uc = n.max(0) as usize,
                "u" => self.unicode(n as u16),
                "bullet" => self.text('•'),
                "emdash" => self.text('—'),
                "endash" => self.text('–'),
                "lquote" => self.text('‘'),
                "rquote" => self.text('’'),
                "ldblquote" => self.text('“'),
                "rdblquote" => self.text('”'),
                "tab" => self.text('\t'),
                "line" => self.text('\n'),
                "par" if self.row.is_some() => self.text('\n'),
                "par" => self.paragraph(),
                "trowd" => {
                    if self.row.is_none() && !self.block.runs.is_empty() {
                        self.paragraph();
                    }
                    self.row.get_or_insert_with(Vec::new);
                }
                "cell" => self.cell(),
                "row" => self.end_row(),
                _ => {}
            }
        }
    }
}

fn windows_1252(byte: u8) -> char {
    match byte {
        0x80..=0x9f => "€�‚ƒ„…†‡ˆ‰Š‹Œ�Ž��‘’“”•–—˜™š›œ�žŸ".chars()
            .nth(usize::from(byte - 0x80)).unwrap_or(char::REPLACEMENT_CHARACTER),
        _ => char::from(byte),
    }
}

pub fn decode(input: &str) -> WriteDoc {
    decode_bytes(input.as_bytes())
}

/// Work with bytes until text is reached. A binary destination may contain
/// arbitrary bytes, including unbalanced braces and invalid UTF-8.
pub fn decode_bytes(input: &[u8]) -> WriteDoc {
    let mut reader = Reader::default();
    let mut data = input.strip_prefix(b"\xef\xbb\xbf").unwrap_or(input);
    while let Some((&ch, rest)) = data.split_first() {
        let current = data;
        data = rest;
        match ch {
            b'{' => {
                reader.fallback = 0;
                reader.stack.push(reader.state.clone());
            }
            b'}' => {
                reader.fallback = 0;
                reader.state = reader.stack.pop().unwrap_or_default();
            }
            b'\r' | b'\n' => {}
            b'\\' => {
                let Some((&symbol, tail)) = data.split_first() else { break };
                data = tail;
                match symbol {
                    b'\\' | b'{' | b'}' => reader.text(char::from(symbol)),
                    b'~' => reader.text('\u{a0}'),
                    b'_' => reader.text('\u{2011}'),
                    b'-' => reader.text('\u{ad}'),
                    b'*' => reader.state.dest = Destination::Skip,
                    b'\'' if data.len() >= 2 => {
                        let high = char::from(data[0]).to_digit(16);
                        let low = char::from(data[1]).to_digit(16);
                        if let (Some(a), Some(b)) = (high, low) {
                            reader.text(windows_1252((a * 16 + b) as u8));
                            data = &data[2..];
                        }
                    }
                    c if c.is_ascii_alphabetic() => {
                        let letters = data.iter().take_while(|c| c.is_ascii_alphabetic()).count();
                        let word = std::str::from_utf8(&rest[..letters + 1]).unwrap_or_default();
                        data = &data[letters..];
                        let negative = data.starts_with(b"-");
                        if negative { data = &data[1..]; }
                        let mut arg = None;
                        while let Some(digit) = data.first().copied().filter(u8::is_ascii_digit) {
                            let n = arg.unwrap_or(0i32).saturating_mul(10).saturating_add(i32::from(digit - b'0'));
                            arg = Some(n);
                            data = &data[1..];
                        }
                        if negative {
                            arg = arg.map(|n| -n);
                        }
                        data = data.strip_prefix(b" ").unwrap_or(data);
                        if word == "bin" {
                            let bytes = arg.unwrap_or(0).max(0) as usize;
                            data = data.get(bytes..).unwrap_or_default();
                        } else {
                            reader.control(word, arg);
                        }
                    }
                    _ => {}
                }
            }
            c if c.is_ascii() => reader.text(char::from(c)),
            _ => {
                let count = data.iter().take_while(|c| !c.is_ascii()).count();
                let bytes = &current[..count + 1];
                if let Ok(utf8) = std::str::from_utf8(bytes) {
                    for c in utf8.chars() { reader.text(c); }
                } else {
                    for &byte in bytes { reader.text(windows_1252(byte)); }
                }
                data = &data[count..];
            }
        }
    }
    if reader.high.take().is_some() {
        reader.fallback = 0;
        reader.text(char::REPLACEMENT_CHARACTER);
    }
    if reader.row.is_some() {
        reader.end_row();
    }
    if !reader.block.runs.is_empty() {
        reader.paragraph();
    }
    WriteDoc::from_blocks(reader.blocks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_scoped_controls_and_skips_non_text_destinations() {
        let doc = decode(r#"{\rtf1\ansi{\fonttbl{\f0\fswiss Arial;}{\f8\froman Times;}}
{\colortbl;\red17\green34\blue51;}{\*\unknown hidden{\b text}}{\pict\bin4 {}}!}
\pard\qc{\f8\fs25\b\ul\strike\cf1\highlight1 caf\'e9} ok\par
\pard\qr\uc2\u945xy\u946\'3f?\par}"#);
        assert_eq!(doc.blocks.len(), 2);
        let b = &doc.blocks[0];
        assert_eq!(b.align, TextAlign::Center);
        assert_eq!(b.text(), "café ok");
        let s = &b.runs[0].style;
        assert!(s.bold && s.underline && s.strike);
        assert_eq!(s.font_size_pt, Some(12.5));
        assert_eq!(s.font_family, FontFamily::Serif);
        assert_eq!(s.color, Some(0x112233ff));
        assert_eq!(s.highlight, s.color);
        assert_eq!(b.runs[1].style, RunStyle::default());
        assert_eq!(doc.blocks[1].text(), "αβ");
        assert_eq!(doc.blocks[1].align, TextAlign::Right);
    }

    #[test]
    fn arbitrary_binary_bytes_do_not_escape_skipped_groups() {
        let doc = decode_bytes(b"{\\rtf1{\\pict\\bin3 \xff}{}caf\xe9\\par}");
        assert_eq!(doc.blocks[0].text(), "café");
    }

    #[test]
    fn round_trip_unicode_lists_formatting_and_table() {
        let run = Run {
            text: "📚 {a} \\本\nend".into(),
            style: RunStyle {
                italic: true, font_family: FontFamily::Mono, font_size_pt: Some(14.5),
                highlight: Some(0x112233ff), color: Some(0x445566ff), ..RunStyle::default()
            },
        };
        let cell = TableCell { align: TextAlign::Center, runs: vec![run.clone()] };
        let doc = WriteDoc::from_blocks(vec![
            Block { kind: BlockKind::Heading(2), align: TextAlign::Justify,
                runs: vec![run.clone()], ..Block::default() },
            Block { kind: BlockKind::BulletList { indent: 2 }, ..Block::paragraph("bullet") },
            Block { kind: BlockKind::NumberedList { indent: 1 }, ..Block::paragraph("number") },
            Block { kind: BlockKind::Checklist { checked: false, indent: 0 },
                runs: vec![run], ..Block::default() },
            Block { kind: BlockKind::Table(TableData {
                headers: vec![cell.clone()], rows: vec![vec![cell]], ..TableData::default()
            }), ..Block::default() },
            Block::paragraph("after"),
        ]);
        let saved = encode(&doc);
        assert!(saved.starts_with("{\\rtf1\\ansi"));
        assert!(saved.contains("\\trowd"));
        assert!(saved.is_ascii());
        assert_eq!(decode(&saved).blocks, doc.blocks);
    }
}
