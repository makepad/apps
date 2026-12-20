//! Text remains selectable. Page images also paint rules, highlights and cell
//! edges, since the PDF writer paints this layer before its text runs.
use super::super::doc::*;
use makepad_pdf_write::*;
use std::path::Path;
use ttf_parser::Face;

const FACES: &[(&str, &[u8])] = &[
    ("IBMPlexSans-Text", include_bytes!("../../../../../widgets/resources/IBMPlexSans-Text.ttf")),
    ("IBMPlexSans-SemiBold", include_bytes!("../../../../../widgets/resources/IBMPlexSans-SemiBold.ttf")),
    ("IBMPlexSans-Italic", include_bytes!("../../../../../widgets/resources/IBMPlexSans-Italic.ttf")),
    ("IBMPlexSans-BoldItalic", include_bytes!("../../../../../widgets/resources/IBMPlexSans-BoldItalic.ttf")),
    ("LiberationMono", include_bytes!("../../../../../widgets/resources/LiberationMono-Regular.ttf")),
    ("PlayfairDisplay", include_bytes!("../../../../../widgets/sheets/resources/PlayfairDisplay-Variable.ttf")),
    ("PlayfairDisplay-Italic", include_bytes!("../../../../../widgets/sheets/resources/PlayfairDisplay-Italic-Variable.ttf")),
];

fn color(rgba: u32) -> [f32; 4] {
    rgba.to_be_bytes().map(|v| v as f32 / 255.0)
}

fn fill(page: &mut Page, rect: Rect, rgba: u32) {
    let a = rgba & 255;
    let rgb = rgba.to_be_bytes().map(|c| ((c as u32 * a + 255 * (255 - a)) / 255) as u8);
    let mut pixel = RgbImageEncoder::new(1, 1);
    pixel.write(&rgb[..3]);
    page.images.push(PageImage { rect, image: pixel.finish() });
}

struct Span<'a> {
    style: &'a RunStyle,
    font: FontId,
    size: f32,
    width: f32,
    glyphs: Vec<Glyph>,
}

#[derive(Default)]
struct Line<'a> {
    spans: Vec<Span<'a>>,
    width: f32,
    size: f32,
    wrapped: bool,
}

impl Line<'_> {
    fn height(&self) -> f32 { self.size.max(12.0) * 1.4 }

    fn draw(self, page: &mut Page, x: f32, top: f32, width: f32, align: TextAlign) {
        let slack = (width - self.width).max(0.0);
        let mut x = x + align.offset(slack);
        let gaps = self.spans.iter().flat_map(|s| &s.glyphs).filter(|g| g.text == " ").count();
        let gap = if align == TextAlign::Justify && self.wrapped && gaps > 0 {
            (slack / gaps as f32).min(self.size * 0.6)
        } else { 0.0 };
        let baseline = top + self.size;
        for mut span in self.spans {
            let mut extra = 0.0;
            for g in &mut span.glyphs {
                g.x += extra;
                if g.text == " " { extra += gap }
            }
            let w = span.width + extra;
            let rect = Rect { x, y: baseline - span.size, w, h: span.size * 1.25 };
            let s = span.style;
            let ink = s.color.unwrap_or(if s.link.is_some() { 0x1561bdff } else { 0x172338ff });
            if let Some(bg) = s.highlight { fill(page, rect, bg) }
            if s.underline || s.link.is_some() { fill(page, Rect { y: baseline + 1.5, h: 0.75, ..rect }, ink) }
            if s.strike { fill(page, Rect { y: baseline - span.size * 0.32, h: 0.75, ..rect }, ink) }
            if let Some(url) = &s.link {
                if url.starts_with("https://") || url.starts_with("http://") || url.starts_with("mailto:") {
                    page.links.push(Link { rect, target: LinkTarget::Uri(url.clone()) });
                }
            }
            page.text.push(TextRun {
                font: span.font, size: span.size, color: color(ink), origin: [x, baseline],
                clip: None, mode: TextMode::Fill, glyphs: span.glyphs, stretch: 1.0,
                tag: RunTag::None, replacement: Replacement::None,
            });
            x += w;
        }
    }
}

struct Layout {
    writer: PdfWriter,
    faces: Vec<(FontId, Face<'static>)>,
    page: Page,
    setup: PageSetup,
    y: f32,
}

fn empty(p: PageSetup) -> Page {
    Page { width: p.width_pt, height: p.height_pt, images: vec![], text: vec![], links: vec![] }
}

impl Layout {
    fn reserve(&mut self, h: f32) {
        if self.y > self.setup.margin_top_pt && self.y + h > self.setup.height_pt - self.setup.margin_bottom_pt {
            self.writer.add_page(std::mem::replace(&mut self.page, empty(self.setup)));
            self.y = self.setup.margin_top_pt;
        }
    }

    fn lines<'a>(&self, runs: &'a [Run], width: f32, base: f32, bold: bool, code: bool) -> Vec<Line<'a>> {
        let mut lines = Vec::new();
        let mut line = Line::default();
        for run in runs {
            let s = &run.style;
            let slot = if code || s.code || s.font_family == FontFamily::Mono { 4 }
                else if s.font_family == FontFamily::Serif { 5 + s.italic as usize }
                else { (bold || s.bold) as usize + 2 * s.italic as usize };
            let (font, face) = &self.faces[slot];
            let size = s.font_size_pt.unwrap_or(base);
            let measure = |ch| {
                let id = face.glyph_index(ch).unwrap_or(ttf_parser::GlyphId(0));
                let advance = face.glyph_hor_advance(id).unwrap_or(0);
                (id.0, advance, advance as f32 * size / face.units_per_em() as f32)
            };
            for word in run.text.split_inclusive(char::is_whitespace) {
                let word_width = word.trim_end().chars().map(|c| measure(c).2).sum::<f32>();
                if line.width > 0.0 && line.width + word_width > width {
                    line.wrapped = true;
                    lines.push(std::mem::take(&mut line));
                }
                for ch in word.chars() {
                    let (id, advance, w) = measure(ch);
                    if ch == '\n' || (line.width > 0.0 && line.width + w > width) {
                        line.wrapped = ch != '\n';
                        lines.push(std::mem::take(&mut line));
                        if ch.is_whitespace() { continue }
                    }
                    if line.spans.last().is_none_or(|span| !std::ptr::eq(span.style, s)) {
                        line.spans.push(Span { style: s, font: *font, size, width: 0.0, glyphs: vec![] });
                    }
                    let span = line.spans.last_mut().unwrap();
                    span.glyphs.push(Glyph { id, advance, x: span.width, y: 0.0, text: ch.to_string() });
                    span.width += w;
                    line.width += w;
                    line.size = line.size.max(size);
                }
            }
        }
        lines.push(line);
        lines
    }

    fn table(&mut self, table: &TableData, left: f32, width: f32) {
        for (row_index, row) in std::iter::once(&table.headers).chain(&table.rows).enumerate() {
            if row.is_empty() { continue }
            let mut x = left;
            let total: f32 = table.col_widths_frac.iter().sum();
            let mut cells: Vec<_> = row.iter().enumerate().map(|(i, cell)| {
                let frac = if table.col_widths_frac.len() == row.len() && total > 0.0 {
                    table.col_widths_frac[i] / total
                } else { 1.0 / row.len() as f32 };
                let w = width * frac;
                let lines = self.lines(&cell.runs, (w - 10.0).max(1.0), 11.0, row_index == 0, false);
                x += w;
                (x - w, w, cell.align, lines.into_iter())
            }).collect();
            while cells.iter().any(|c| c.3.len() != 0) {
                let h = cells.iter().filter_map(|c| c.3.as_slice().first()).map(Line::height).fold(0.0, f32::max) + 6.0;
                self.reserve(h);
                for (x, w, align, lines) in &mut cells {
                    let r = Rect { x: *x, y: self.y, w: *w, h };
                    fill(&mut self.page, r, 0xb9c6d6ff);
                    fill(&mut self.page, Rect { x: r.x + 0.5, y: r.y + 0.5, w: (r.w - 1.0).max(0.1), h: h - 1.0 },
                        if row_index == 0 { 0xecf2faff } else { 0xffffffff });
                    if let Some(line) = lines.next() { line.draw(&mut self.page, *x + 5.0, self.y + 3.0, *w - 10.0, *align) }
                }
                self.y += h;
            }
        }
    }

    fn image(&mut self, img: &ImageBlock, root: &Path, width: f32, align: TextAlign) -> Option<()> {
        let path = root.join(&img.src);
        if !super::image_path(&path) { return None }
        let bytes = makepad_widgets::makepad_draw::image_cache::read_image_file_within(root, &path).ok()?;
        let decoded = makepad_image_decode::decode(&path, &bytes).ok()?;
        let mut rgb = RgbImageEncoder::new(decoded.width as u32, decoded.height as u32);
        let mut row = vec![0; decoded.width * 3];
        for rgba in decoded.frames.first()?.chunks_exact(decoded.width * 4) {
            for (p, out) in rgba.chunks_exact(4).zip(row.chunks_exact_mut(3)) {
                for c in 0..3 {
                    out[c] = 255 - ((255 - p[c] as u16) * p[3] as u16 / 255) as u8;
                }
            }
            rgb.write(&row);
        }
        let aspect = decoded.height as f32 / decoded.width as f32;
        let w = (width * img.width_frac).min((self.setup.height_pt - self.setup.margin_top_pt - self.setup.margin_bottom_pt) / aspect);
        let h = w * aspect;
        self.reserve(h);
        let rect = Rect { x: self.setup.margin_left_pt + align.offset(width - w), y: self.y, w, h };
        self.page.images.push(PageImage { image: rgb.finish(), rect });
        self.y += h;
        Some(())
    }
}

pub fn encode(doc: &WriteDoc, title: &str, root: &Path) -> Vec<u8> {
    let mut writer = PdfWriter::new(DocInfo { title: title.into(), producer: "Makepad Write".into() });
    let faces = FACES.iter().map(|(name, data)| {
        let face = Face::parse(data, 0).expect("bundled typeface");
        let b = face.global_bounding_box();
        let font = writer.add_font(FontMetrics {
            postscript_name: name.to_string(), units_per_em: face.units_per_em(),
            ascent: face.ascender(), descent: face.descender(), cap_height: face.capital_height().unwrap_or(face.ascender()),
            bbox: [b.x_min, b.y_min, b.x_max, b.y_max],
        });
        (font, face)
    }).collect();
    let setup = doc.page;
    let mut layout = Layout { writer, faces, setup, page: empty(setup), y: setup.margin_top_pt };
    let mut outline = Vec::new();
    let left = setup.margin_left_pt;
    let width = (setup.width_pt - left - setup.margin_right_pt).max(1.0);
    let mut number = 0;
    for block in &doc.blocks {
        let mut base = 13.0;
        let mut runs = block.runs.as_slice();
        let mut prefixed;
        let mut indent = 0.0;
        if !matches!(block.kind, BlockKind::NumberedList { .. }) { number = 0 }
        match &block.kind {
            BlockKind::HorizontalRule => {
                layout.reserve(10.0);
                fill(&mut layout.page, Rect { x: left, y: layout.y, w: width, h: 1.0 }, 0x9aa9beff);
                layout.y += 10.0;
                continue;
            }
            BlockKind::Table(t) => {
                layout.table(t, left, width);
                layout.y += 8.0;
                continue;
            }
            BlockKind::Image(img) => {
                if layout.image(img, root, width, block.align).is_none() {
                    prefixed = vec![Run::plain(&format!("[{}]", img.alt))];
                    prefixed.extend_from_slice(&img.caption);
                    runs = &prefixed;
                } else { runs = &img.caption }
                base = 11.0;
            }
            BlockKind::Heading(n) => base = [26.0, 21.0, 18.0, 15.0][(*n).clamp(1, 4) as usize - 1],
            BlockKind::Blockquote => indent = 20.0,
            BlockKind::Checklist { indent: depth, .. } | BlockKind::BulletList { indent: depth } | BlockKind::NumberedList { indent: depth } => {
                indent = (*depth as f32 * 14.0).min(width * 0.7);
                let prefix = match block.kind {
                    BlockKind::Checklist { checked, .. } => if checked { "[x] " } else { "[ ] " }.to_owned(),
                    BlockKind::NumberedList { .. } => { number += 1; format!("{number}. ") }
                    _ => "• ".to_owned(),
                };
                prefixed = vec![Run::plain(&prefix)];
                prefixed.extend_from_slice(runs);
                runs = &prefixed;
            }
            _ => {}
        }
        let heading = matches!(block.kind, BlockKind::Heading(_));
        let code = matches!(block.kind, BlockKind::CodeBlock { .. });
        for (i, line) in layout.lines(runs, width - indent, base, heading, code).into_iter().enumerate() {
            let h = line.height();
            layout.reserve(h);
            if let BlockKind::Heading(level) = block.kind {
                if i == 0 {
                    outline.push(OutlineEntry { title: block.text(), level, page: layout.writer.page_count(), y: layout.y });
                }
            }
            line.draw(&mut layout.page, left + indent, layout.y, width - indent, block.align);
            layout.y += h;
        }
        layout.y += 6.0;
    }
    layout.writer.add_page(layout.page);
    layout.writer.set_outline(outline);
    for ((id, _), (_, data)) in layout.faces.iter().zip(FACES) {
        if !layout.writer.used_glyphs(*id).is_empty() {
            layout.writer.set_font_program(*id, data.to_vec());
        }
    }
    layout.writer.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selectable_paginated_pdf_with_links_and_bookmarks() {
        let mut heading = Block::paragraph("Outline");
        heading.kind = BlockKind::Heading(1);
        let mut body = Block::paragraph("Reference");
        body.runs[0].style.link = Some("https://example.org".into());
        let doc = WriteDoc::from_blocks(std::iter::once(heading).chain(vec![body; 48]).collect());
        let bytes = encode(&doc, "Document", Path::new("."));
        assert!(bytes.starts_with(b"%PDF-"));
        assert!(bytes.ends_with(b"%%EOF\n"));
        let mut pdf = makepad_pdf_parse::PdfDocument::parse(&bytes).unwrap();
        assert_eq!(pdf.page_count(), 2);
        let catalog = pdf.catalog().unwrap();
        let outline = pdf.resolve_ref(catalog.get_ref("Outlines").unwrap()).unwrap();
        assert_eq!(outline.as_dict().unwrap().get_int("Count"), Some(1));
        let page = pdf.page(0).unwrap();
        assert!(page.fonts.values().any(|f| f.to_unicode.is_some()));
        let pages = pdf.resolve_ref(catalog.get_ref("Pages").unwrap()).unwrap();
        let kid = &pages.as_dict().unwrap().get_array("Kids").unwrap()[0];
        let page = pdf.resolve(kid).unwrap();
        let links = page.as_dict().unwrap().get_array("Annots").unwrap();
        let link = pdf.resolve(&links[0]).unwrap();
        assert_eq!(link.as_dict().unwrap().get_dict("A").unwrap().get_str("URI"), Some(b"https://example.org".as_slice()));
    }
}
