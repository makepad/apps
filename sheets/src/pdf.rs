//! The active sheet as a paginated vector PDF, for export and printing.
//!
//! The page holds the used range of the sheet. Its first row is the header
//! row. Cell text is the grid's display text, never a formula. Pages run
//! down the rows, then across the column tiles.
//!
//! The PDF writer paints images before text and has no paths, so rules and
//! fills are stretched one-pixel images and the text stays selectable.
#![forbid(unsafe_code)]

use crate::formula::Value;
use crate::sheet::{Pos, Sheet};
use makepad_pdf_write::*;
use std::ops::Range;
use ttf_parser::Face;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaperSize {
    #[default]
    A4,
    Letter,
}

impl PaperSize {
    /// Portrait width and height in points.
    fn portrait(self) -> (f32, f32) {
        match self {
            Self::A4 => (595.276, 841.89),
            Self::Letter => (612.0, 792.0),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Orientation {
    /// Landscape when the columns do not fit across a portrait page.
    #[default]
    Auto,
    Portrait,
    Landscape,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetPdfOptions {
    pub paper: PaperSize,
    pub orientation: Orientation,
    pub show_gridlines: bool,
    pub repeat_header_row: bool,
    /// Scale the columns down to one page width. A sheet too wide to stay
    /// readable that way is tiled at the smallest scale instead.
    pub fit_columns: bool,
    /// The page heading; the sheet name when `None`.
    pub title: Option<String>,
}

impl Default for SheetPdfOptions {
    fn default() -> Self {
        Self {
            paper: PaperSize::A4,
            orientation: Orientation::Auto,
            show_gridlines: true,
            repeat_header_row: true,
            fit_columns: true,
            title: None,
        }
    }
}

const MARGIN: f32 = 36.0;
/// Room above and below the grid for the heading and the footer.
const HEADER: f32 = 24.0;
const FOOTER: f32 = 20.0;
const TEXT_SIZE: f32 = 9.0;
const ROW_HEIGHT: f32 = 15.0;
const PADDING: f32 = 3.0;
const MIN_COL: f32 = 40.0;
const MAX_COL: f32 = 220.0;
const MIN_SCALE: f32 = 0.5;
const RULE: f32 = 0.5;

const INK: [f32; 4] = [0.08, 0.09, 0.11, 1.0];
const MUTED: [f32; 4] = [0.40, 0.42, 0.46, 1.0];
const RULE_RGB: [u8; 3] = [0xc4, 0xc9, 0xd1];
const HEADER_RGB: [u8; 3] = [0xec, 0xef, 0xf4];

const REGULAR: usize = 0;
const BOLD: usize = 1;

/// Indexed by `bold + 2 * italic`.
const FACES: [(&str, &[u8]); 4] = [
    ("IBMPlexSans-Text", include_bytes!("../../../../widgets/resources/IBMPlexSans-Text.ttf")),
    ("IBMPlexSans-SemiBold", include_bytes!("../../../../widgets/resources/IBMPlexSans-SemiBold.ttf")),
    ("IBMPlexSans-Italic", include_bytes!("../../../../widgets/resources/IBMPlexSans-Italic.ttf")),
    ("IBMPlexSans-BoldItalic", include_bytes!("../../../../widgets/resources/IBMPlexSans-BoldItalic.ttf")),
];

struct Typeface {
    id: FontId,
    face: Face<'static>,
}

impl Typeface {
    fn glyph(&self, ch: char, size: f32) -> (u16, u16, f32) {
        let id = self.face.glyph_index(ch).unwrap_or(ttf_parser::GlyphId(0));
        let advance = self.face.glyph_hor_advance(id).unwrap_or(0);
        (id.0, advance, advance as f32 * size / self.face.units_per_em() as f32)
    }

    fn width(&self, text: &str, size: f32) -> f32 {
        text.chars().map(|ch| self.glyph(printable(ch), size).2).sum()
    }

    /// The glyphs of `text` and their width, cut with an ellipsis to fit `room`.
    fn set(&self, text: &str, size: f32, room: f32) -> (Vec<Glyph>, f32) {
        let mut glyphs: Vec<Glyph> = Vec::new();
        let mut width = 0.0;
        let ellipsis = self.glyph('…', size);
        // Where the ellipsis would go: the last prefix that leaves it room.
        let mut cut = (0, 0.0);
        for ch in text.chars().map(printable) {
            let (id, advance, w) = self.glyph(ch, size);
            if width + w > room + 0.01 {
                glyphs.truncate(cut.0);
                width = cut.1;
                if ellipsis.2 <= room {
                    glyphs.push(Glyph { id: ellipsis.0, advance: ellipsis.1, x: width, y: 0.0, text: "…".into() });
                    width += ellipsis.2;
                }
                break;
            }
            glyphs.push(Glyph { id, advance, x: width, y: 0.0, text: ch.to_string() });
            width += w;
            if width + ellipsis.2 <= room {
                cut = (glyphs.len(), width);
            }
        }
        (glyphs, width)
    }
}

/// A cell prints on one line.
fn printable(ch: char) -> char {
    if ch.is_control() { ' ' } else { ch }
}

struct Cell {
    text: String,
    face: usize,
    /// 0 left, 0.5 centred, 1 right.
    align: f32,
}

fn cell(sheet: &Sheet, pos: Pos, header: bool) -> Option<Cell> {
    let text = sheet.display(pos);
    if text.is_empty() {
        return None;
    }
    let format = sheet.format(pos);
    let is_num = matches!(sheet.value(pos), Value::Num(_));
    Some(Cell {
        text,
        face: (header || format.bold) as usize + 2 * format.italic as usize,
        align: format.align.factor(is_num) as f32,
    })
}

fn fill(page: &mut Page, rect: Rect, rgb: [u8; 3]) {
    let mut pixel = RgbImageEncoder::new(1, 1);
    pixel.write(&rgb);
    page.images.push(PageImage { rect, image: pixel.finish() });
}

fn text_run(font: FontId, size: f32, color: [f32; 4], origin: [f32; 2], clip: Option<Rect>, glyphs: Vec<Glyph>) -> TextRun {
    TextRun {
        font,
        size,
        color,
        origin,
        clip,
        mode: TextMode::Fill,
        glyphs,
        stretch: 1.0,
        tag: RunTag::None,
        replacement: Replacement::None,
    }
}

/// Columns, as indices into `widths`, grouped into page-wide tiles.
fn tiles(widths: &[f32], room: f32) -> Vec<Range<usize>> {
    let mut tiles = Vec::new();
    let (mut start, mut used) = (0, 0.0);
    for (i, &w) in widths.iter().enumerate() {
        if i > start && used + w > room + 0.01 {
            tiles.push(start..i);
            (start, used) = (i, 0.0);
        }
        used += w;
    }
    tiles.push(start..widths.len());
    tiles
}

/// Renders `sheet` to a PDF. An empty sheet gives one page with its heading.
pub fn export(sheet: &Sheet, options: &SheetPdfOptions) -> Result<Vec<u8>, String> {
    let title = options.title.as_deref().unwrap_or(&sheet.name);
    let mut writer = PdfWriter::new(DocInfo { title: title.into(), producer: "Makepad Sheets".into() });
    let faces = FACES
        .iter()
        .map(|(name, data)| {
            let face = Face::parse(data, 0).map_err(|e| format!("{name}: {e}"))?;
            let b = face.global_bounding_box();
            let id = writer.add_font(FontMetrics {
                postscript_name: name.to_string(),
                units_per_em: face.units_per_em(),
                ascent: face.ascender(),
                descent: face.descender(),
                cap_height: face.capital_height().unwrap_or(face.ascender()),
                bbox: [b.x_min, b.y_min, b.x_max, b.y_max],
            });
            Ok(Typeface { id, face })
        })
        .collect::<Result<Vec<_>, String>>()?;

    let used = sheet.used_range();
    let ((top, left), (bottom, right)) = used.unwrap_or_default();
    let (rows, columns) = match used {
        Some(_) => (bottom - top + 1, right - left + 1),
        None => (0, 0),
    };

    let mut widths = vec![MIN_COL; columns];
    for (pos, _) in sheet.cells_iter() {
        if let Some(cell) = cell(sheet, pos, pos.0 == top) {
            let width = faces[cell.face].width(&cell.text, TEXT_SIZE) + 2.0 * PADDING;
            // Formatting alone does not extend the used range.
            if let Some(slot) = pos.1.checked_sub(left).and_then(|i| widths.get_mut(i)) {
                *slot = slot.max(width.min(MAX_COL));
            }
        }
    }

    let total: f32 = widths.iter().sum();
    let (short, long) = options.paper.portrait();
    let landscape = match options.orientation {
        Orientation::Auto => total > short - 2.0 * MARGIN,
        Orientation::Portrait => false,
        Orientation::Landscape => true,
    };
    let (page_width, page_height) = if landscape { (long, short) } else { (short, long) };
    let room = page_width - 2.0 * MARGIN;
    let scale = if options.fit_columns && total > room { (room / total).max(MIN_SCALE) } else { 1.0 };
    widths.iter_mut().for_each(|w| *w *= scale);
    let size = TEXT_SIZE * scale;
    let row_height = ROW_HEIGHT * scale;
    let padding = PADDING * scale;

    let grid_top = MARGIN + HEADER;
    let rows_per_page = (((page_height - grid_top - MARGIN - FOOTER) / row_height) as usize).max(2);
    let repeat = options.repeat_header_row && rows > 1;
    // With a repeated header, row 0 sits on every page and the rest flow.
    let (first, per_page) = if repeat { (1, rows_per_page - 1) } else { (0, rows_per_page) };
    let row_pages = (rows - first).div_ceil(per_page).max(1);
    let tiles = tiles(&widths, room);
    let page_count = row_pages * tiles.len();

    let mut number = 0;
    for tile in &tiles {
        for row_page in 0..row_pages {
            number += 1;
            let mut page = Page { width: page_width, height: page_height, images: vec![], text: vec![], links: vec![] };

            let (glyphs, _) = faces[BOLD].set(title, 12.0, room);
            page.text.push(text_run(faces[BOLD].id, 12.0, INK, [MARGIN, MARGIN + 11.0], None, glyphs));
            let footer_y = page_height - MARGIN;
            let label = format!("Page {number} of {page_count}");
            let (glyphs, label_width) = faces[REGULAR].set(&label, 8.0, room);
            page.text.push(text_run(faces[REGULAR].id, 8.0, MUTED, [page_width - MARGIN - label_width, footer_y], None, glyphs));
            let (glyphs, _) = faces[REGULAR].set(&sheet.name, 8.0, (room - label_width - 12.0).max(0.0));
            page.text.push(text_run(faces[REGULAR].id, 8.0, MUTED, [MARGIN, footer_y], None, glyphs));

            let start = first + row_page * per_page;
            let shown: Vec<usize> = (0..first).chain(start..rows.min(start + per_page)).collect();
            let tile_width: f32 = widths[tile.clone()].iter().sum();
            let height = shown.len() as f32 * row_height;
            if shown.first() == Some(&0) {
                fill(&mut page, Rect { x: MARGIN, y: grid_top, w: tile_width, h: row_height }, HEADER_RGB);
            }
            if options.show_gridlines && !shown.is_empty() {
                for line in 0..=shown.len() {
                    let y = grid_top + line as f32 * row_height - RULE / 2.0;
                    fill(&mut page, Rect { x: MARGIN, y, w: tile_width, h: RULE }, RULE_RGB);
                }
                let mut x = MARGIN;
                for w in std::iter::once(0.0).chain(widths[tile.clone()].iter().copied()) {
                    x += w;
                    fill(&mut page, Rect { x: x - RULE / 2.0, y: grid_top, w: RULE, h: height }, RULE_RGB);
                }
            }

            for (line, &row) in shown.iter().enumerate() {
                let y = grid_top + line as f32 * row_height;
                let mut x = MARGIN;
                for column in tile.clone() {
                    let w = widths[column];
                    if let Some(cell) = cell(sheet, (top + row, left + column), row == 0) {
                        let face = &faces[cell.face];
                        let inner = (w - 2.0 * padding).max(0.0);
                        let (glyphs, text_width) = face.set(&cell.text, size, inner);
                        let origin = [x + padding + (inner - text_width).max(0.0) * cell.align, y + row_height * 0.5 + size * 0.36];
                        page.text.push(text_run(face.id, size, INK, origin, Some(Rect { x, y, w, h: row_height }), glyphs));
                    }
                    x += w;
                }
            }
            writer.add_page(page);
        }
    }

    for (face, (_, data)) in faces.iter().zip(FACES) {
        if !writer.used_glyphs(face.id).is_empty() {
            writer.set_font_program(face.id, data.to_vec());
        }
    }
    Ok(writer.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheet::{NumFormat, Workbook};
    use makepad_pdf_parse::{parse_content_stream, PdfDocument, PdfOp, TextArrayItem};
    use std::collections::HashMap;

    struct Text {
        text: String,
        x: f64,
    }

    struct PageText {
        size: (f64, f64),
        runs: Vec<Text>,
    }

    impl PageText {
        fn has(&self, text: &str) -> bool {
            self.runs.iter().any(|run| run.text == text)
        }

        fn x(&self, text: &str) -> f64 {
            self.runs.iter().find(|run| run.text == text).expect(text).x
        }
    }

    /// Reads every page back through the parser and its ToUnicode maps.
    fn read(bytes: &[u8]) -> Vec<PageText> {
        let mut pdf = PdfDocument::parse(bytes).unwrap();
        (0..pdf.page_count())
            .map(|index| {
                let page = pdf.page(index).unwrap();
                let size = (page.media_box[2], page.media_box[3]);
                let mut runs: Vec<Text> = Vec::new();
                let mut map: Option<&HashMap<u32, String>> = None;
                for op in parse_content_stream(&page.content_data).unwrap() {
                    match op {
                        PdfOp::BeginText => runs.push(Text { text: String::new(), x: f64::NAN }),
                        PdfOp::SetFont(name, _) => {
                            map = page.fonts[&name].to_unicode.as_ref().map(|m| &m.mappings);
                        }
                        PdfOp::SetTextMatrix(m) => {
                            let run = runs.last_mut().unwrap();
                            if run.x.is_nan() {
                                run.x = m[4];
                            }
                        }
                        PdfOp::ShowTextArray(items) => {
                            for item in items {
                                let TextArrayItem::Text(codes) = item else { continue };
                                for code in codes.chunks_exact(2) {
                                    let id = u16::from_be_bytes([code[0], code[1]]) as u32;
                                    runs.last_mut().unwrap().text.push_str(&map.unwrap()[&id]);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                PageText { size, runs }
            })
            .collect()
    }

    fn assert_size(page: &PageText, width: f64, height: f64) {
        assert!((page.size.0 - width).abs() < 0.01 && (page.size.1 - height).abs() < 0.01, "{:?}", page.size);
    }

    fn book(rows: usize, columns: usize, text: impl Fn(usize, usize) -> String) -> Workbook {
        let mut book = Workbook::default();
        let cells: Vec<Vec<String>> = (0..rows).map(|r| (0..columns).map(|c| text(r, c)).collect()).collect();
        book.paste_block((0, 0), &cells);
        book
    }

    #[test]
    fn an_empty_sheet_is_one_titled_page_of_the_chosen_paper() {
        let sheet = Sheet::new("Blank");
        for (paper, width, height) in [(PaperSize::A4, 595.276, 841.89), (PaperSize::Letter, 612.0, 792.0)] {
            let pages = read(&export(&sheet, &SheetPdfOptions { paper, ..Default::default() }).unwrap());
            assert_eq!(pages.len(), 1);
            assert_size(&pages[0], width, height);
            assert!(pages[0].has("Blank") && pages[0].has("Page 1 of 1"));
        }
    }

    #[test]
    fn a_tall_table_repeats_its_header_and_numbers_its_pages() {
        let book = book(120, 2, |r, c| if r == 0 { ["Item", "Count"][c].into() } else { format!("{}", r * 10 + c) });
        let pages = read(&export(book.sheet(), &SheetPdfOptions::default()).unwrap());
        assert!(pages.len() >= 3, "{}", pages.len());
        for (i, page) in pages.iter().enumerate() {
            assert!(page.has("Item") && page.has("Count"), "page {i}");
            assert!(page.has(&format!("Page {} of {}", i + 1, pages.len())), "page {i}");
        }
        // Every data row prints exactly once.
        for r in 1..120 {
            let text = format!("{}", r * 10);
            assert_eq!(pages.iter().filter(|p| p.has(&text)).count(), 1, "row {r}");
        }

        let options = SheetPdfOptions { repeat_header_row: false, ..Default::default() };
        let pages = read(&export(book.sheet(), &options).unwrap());
        assert_eq!(pages.iter().filter(|p| p.has("Item")).count(), 1);
    }

    #[test]
    fn wide_sheets_turn_landscape_then_scale_or_tile() {
        let wide = book(2, 14, |r, c| if r == 0 { format!("Column {c}") } else { format!("{c}") });
        let pages = read(&export(wide.sheet(), &SheetPdfOptions::default()).unwrap());
        assert_eq!(pages.len(), 1);
        assert_size(&pages[0], 841.89, 595.276);
        assert!(pages[0].has("Column 0") && pages[0].has("Column 13"));
        let narrow = book(2, 3, |_, c| format!("{c}"));
        let pages = read(&export(narrow.sheet(), &SheetPdfOptions::default()).unwrap());
        assert_size(&pages[0], 595.276, 841.89);

        let options = SheetPdfOptions { orientation: Orientation::Portrait, fit_columns: false, ..Default::default() };
        let tiled = read(&export(wide.sheet(), &options).unwrap());
        assert_eq!(tiled.len(), 2);
        assert!(tiled[0].has("Column 0") && !tiled[0].has("Column 13"));
        assert!(tiled[1].has("Column 13") && tiled[1].has("Page 2 of 2"));

        // Too wide to stay readable on one page: tiled even when fitting.
        let huge = book(1, 60, |_, c| format!("Column {c}"));
        let pages = read(&export(huge.sheet(), &SheetPdfOptions::default()).unwrap());
        assert!(pages.len() > 1);
        assert!(pages.iter().flat_map(|p| &p.runs).all(|run| run.x >= 35.99 && run.x < 841.89 - 36.0));
    }

    #[test]
    fn cells_print_their_display_values_aligned_escaped_and_cut() {
        let mut book = Workbook::default();
        book.set_input((0, 0), "Label (a) \\ b");
        book.set_input((0, 1), "Amount of money");
        book.set_input((1, 0), "Zürich — Ω €");
        book.set_input((1, 1), "1234.5");
        book.set_input((2, 0), "line\nbreak");
        book.set_input((2, 1), "=B2*2");
        book.set_input((3, 0), &"very long ".repeat(60));
        book.set_format(&[(1, 1), (2, 1)], |f| f.num = NumFormat::CurrencyUsd);
        let options = SheetPdfOptions { title: Some("Q1 (draft) \\ 1".into()), ..Default::default() };
        let pages = read(&export(book.sheet(), &options).unwrap());
        assert_eq!(pages.len(), 1);
        let page = &pages[0];
        for text in ["Q1 (draft) \\ 1", "Label (a) \\ b", "Zürich — Ω €", "$1,234.50", "$2,469.00", "line break", "Sheet1"] {
            assert!(page.has(text), "{text}");
        }
        assert!(page.runs.iter().all(|run| !run.text.contains("=B2")));
        // Numbers hug the right edge of their column, text the left.
        assert!(page.x("$1,234.50") > page.x("Amount of money"));
        assert_eq!(page.x("Zürich — Ω €"), page.x("line break"));
        let cut = page.runs.iter().find(|run| run.text.starts_with("very long")).unwrap();
        assert!(cut.text.ends_with('…') && cut.text.len() < 100, "{}", cut.text);
    }
}
