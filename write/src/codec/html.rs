//! Semantic HTML is the editable file format. Only recognized styles are imported.
//! In particular, scripts, event handlers and arbitrary CSS never reach output.
use crate::doc::*;
use makepad_html::{parse_html, HtmlWalker};
use makepad_live_id::{live_id, InternLiveId, LiveId};
use std::fmt::Write;

pub(super) fn safe_url(value: &str) -> Option<&str> {
    let value = value.trim();
    if value.chars().any(char::is_control) {
        return None;
    }
    let first = value.split(['/', '?', '#']).next()?;
    if let Some((scheme, _)) = first.split_once(':') {
        if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https" | "mailto" | "tel") {
            return None;
        }
    }
    Some(value)
}

fn escape(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\r' => out.push_str("&#13;"),
            _ => out.push(ch),
        }
    }
}

fn align_name(align: TextAlign) -> &'static str {
    match align {
        TextAlign::Left => "left",
        TextAlign::Right => "right",
        TextAlign::Center => "center",
        TextAlign::Justify => "justify",
    }
}

pub(super) fn span_css(style: &RunStyle) -> String {
    let mut css = String::new();
    match style.font_family {
        FontFamily::Serif => css.push_str("font-family:serif;"),
        FontFamily::Mono => css.push_str("font-family:monospace;"),
        FontFamily::Sans => {}
    }
    if let Some(size) = style.font_size_pt {
        let _ = write!(css, "font-size:{size}pt;");
    }
    if let Some(ink) = style.color {
        let _ = write!(css, "color:#{ink:08x};");
    }
    if let Some(highlight) = style.highlight {
        let _ = write!(css, "background-color:#{highlight:08x};");
    }
    css
}

fn write_runs(out: &mut String, runs: &[Run]) {
    for run in runs {
        let style = &run.style;
        let link = style.link.as_deref().and_then(safe_url);
        if let Some(url) = link {
            out.push_str("<a href=\"");
            escape(out, url);
            out.push_str("\">");
        }
        let css = span_css(style);
        if !css.is_empty() {
            let _ = write!(out, "<span style=\"{css}\">");
        }
        let marks = [
            (style.bold, "strong"), (style.italic, "em"), (style.underline, "u"),
            (style.strike, "s"), (style.code, "code"),
        ];
        for (on, tag) in marks {
            if on {
                let _ = write!(out, "<{tag}>");
            }
        }
        escape(out, &run.text);
        for (on, tag) in marks.into_iter().rev() {
            if on {
                let _ = write!(out, "</{tag}>");
            }
        }
        if !css.is_empty() {
            out.push_str("</span>");
        }
        if link.is_some() {
            out.push_str("</a>");
        }
    }
}

fn write_row(out: &mut String, row: &[TableCell], tag: &str) {
    out.push_str("<tr>");
    for cell in row {
        let _ = write!(out, "<{tag} style=\"text-align:{}\">", align_name(cell.align));
        write_runs(out, &cell.runs);
        let _ = write!(out, "</{tag}>");
    }
    out.push_str("</tr>");
}

const PRE_WRAP: &str = "p,h1,h2,h3,h4,li,blockquote,figcaption,td,th{white-space:pre-wrap}";

pub(super) fn write_figure(out: &mut String, image: &ImageBlock, align: TextAlign) {
    let _ = write!(out, "<figure style=\"text-align:{}\"><img src=\"", align_name(align));
    escape(out, safe_url(&image.src).unwrap_or_default());
    out.push_str("\" alt=\"");
    escape(out, &image.alt);
    let _ = write!(out, "\" data-frac=\"{}\" style=\"width:{}%\">",
        image.width_frac, image.width_frac * 100.0);
    if !image.caption.is_empty() {
        out.push_str("<figcaption>");
        write_runs(out, &image.caption);
        out.push_str("</figcaption>");
    }
    out.push_str("</figure>\n");
}

pub fn encode(doc: &WriteDoc) -> String {
    let mut out = String::from("<!doctype html>\n<html><head><meta charset=\"utf-8\"><title>Write</title><style>");
    out.push_str(PRE_WRAP);
    out.push_str("table{border-collapse:collapse}td,th{border:1px solid #ccc;padding:.4em}</style></head>\n");
    let page = &doc.page;
    let _ = writeln!(out, "<body data-page=\"{} {} {} {} {} {} {}\">",
        page.page_mode, page.width_pt, page.height_pt, page.margin_left_pt,
        page.margin_right_pt, page.margin_top_pt, page.margin_bottom_pt);
    let mut list = None;
    for block in &doc.blocks {
        let group = match &block.kind {
            BlockKind::BulletList { .. } | BlockKind::Checklist { .. } => Some("ul"),
            BlockKind::NumberedList { .. } => Some("ol"),
            _ => None,
        };
        if list != group {
            if let Some(tag) = list {
                let _ = writeln!(out, "</{tag}>");
            }
            if let Some(tag) = group {
                let _ = write!(out, "<{tag}>");
            }
            list = group;
        }
        let tag = match &block.kind {
            BlockKind::Paragraph => "p",
            BlockKind::Heading(n) => ["h1", "h2", "h3", "h4"][(*n).clamp(1, 4) as usize - 1],
            BlockKind::BulletList { .. } | BlockKind::Checklist { .. }
            | BlockKind::NumberedList { .. } => "li",
            BlockKind::CodeBlock { .. } => "pre",
            BlockKind::Blockquote => "blockquote",
            BlockKind::HorizontalRule => "hr",
            BlockKind::Image(image) => {
                write_figure(&mut out, image, block.align);
                continue;
            }
            BlockKind::Table(_) => "table",
        };
        let _ = write!(out, "<{tag} style=\"text-align:{}\"", align_name(block.align));
        match &block.kind {
            BlockKind::CodeBlock { lang } => {
                out.push_str(" data-lang=\"");
                escape(&mut out, lang);
                out.push('"');
            }
            BlockKind::BulletList { indent } | BlockKind::NumberedList { indent }
            | BlockKind::Checklist { indent, .. } => {
                let _ = write!(out, " data-indent=\"{indent}\"");
                if let BlockKind::Checklist { checked, .. } = &block.kind {
                    let _ = write!(out, " data-checked=\"{checked}\"");
                }
            }
            _ => {}
        }
        out.push('>');
        match &block.kind {
            BlockKind::HorizontalRule => {
                out.push('\n');
                continue;
            }
            BlockKind::Table(table) => {
                if !table.col_widths_frac.is_empty() {
                    out.push_str("<colgroup>");
                    for width in &table.col_widths_frac {
                        let _ = write!(out, "<col data-frac=\"{width}\" style=\"width:{}%\">", width * 100.0);
                    }
                    out.push_str("</colgroup>");
                }
                if !table.headers.is_empty() {
                    out.push_str("<thead>");
                    write_row(&mut out, &table.headers, "th");
                    out.push_str("</thead>");
                }
                out.push_str("<tbody>");
                for row in &table.rows {
                    write_row(&mut out, row, "td");
                }
                out.push_str("</tbody>");
            }
            _ => {
                if let BlockKind::Checklist { checked, .. } = &block.kind {
                    out.push_str(if *checked { "<input type=\"checkbox\" disabled checked>" }
                        else { "<input type=\"checkbox\" disabled>" });
                }
                if tag == "pre" && block.runs.first().is_some_and(|r| r.text.starts_with('\n')) {
                    // HTML removes a single leading LF from a pre element.
                    out.push('\n');
                }
                write_runs(&mut out, &block.runs);
            }
        }
        let _ = writeln!(out, "</{tag}>");
    }
    if let Some(tag) = list {
        let _ = writeln!(out, "</{tag}>");
    }
    out.push_str("</body></html>\n");
    out
}

fn color(value: &str) -> Option<u32> {
    let hex = value.strip_prefix('#')?;
    let n = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        3 | 4 => {
            let n = if hex.len() == 3 { n << 4 | 15 } else { n };
            Some(((n & 0xf000) << 12 | (n & 0xf00) << 8 | (n & 0xf0) << 4 | n & 15) * 17)
        }
        6 => Some(n << 8 | 255),
        8 => Some(n),
        _ => None,
    }
}

fn css_property<'a>(node: &HtmlWalker<'a>, name: &str) -> Option<&'a str> {
    node.find_attr_lc(live_id!(style))?.split(';').rev().find_map(|property| {
        let (key, value) = property.split_once(':')?;
        key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

fn alignment(node: &HtmlWalker<'_>) -> TextAlign {
    match css_property(node, "text-align").or_else(|| node.find_attr_lc(live_id!(align))) {
        Some("center") => TextAlign::Center,
        Some("right") => TextAlign::Right,
        Some("justify") => TextAlign::Justify,
        _ => TextAlign::Left,
    }
}

fn fraction(node: &HtmlWalker<'_>) -> Option<f32> {
    node.find_attr_lc(live_id!(data-frac)).and_then(|s| s.parse::<f32>().ok())
        .or_else(|| Some(css_property(node, "width")?.strip_suffix('%')?.parse::<f32>().ok()? / 100.0))
        .filter(|value| value.is_finite() && *value > 0.0 && *value <= 1.0)
}

fn page_setup(value: &str) -> Option<PageSetup> {
    let mut parts = value.split_ascii_whitespace();
    let page_mode = parts.next()?.parse().ok()?;
    let mut dimension = || parts.next()?.parse::<f32>().ok().filter(|v| v.is_finite() && *v >= 0.0);
    let page = PageSetup {
        page_mode, width_pt: dimension()?, height_pt: dimension()?,
        margin_left_pt: dimension()?, margin_right_pt: dimension()?,
        margin_top_pt: dimension()?, margin_bottom_pt: dimension()?,
    };
    (page.margin_left_pt + page.margin_right_pt < page.width_pt
        && page.margin_top_pt + page.margin_bottom_pt < page.height_pt).then_some(page)
}

pub(super) fn inline_style(node: &HtmlWalker<'_>, style: &mut RunStyle) {
    match node.open_tag_lc() {
        Some(live_id!(strong) | live_id!(b)) => style.bold = true,
        Some(live_id!(em) | live_id!(i)) => style.italic = true,
        Some(live_id!(u)) => style.underline = true,
        Some(live_id!(s) | live_id!(strike) | live_id!(del)) => style.strike = true,
        Some(live_id!(code)) => style.code = true,
        Some(live_id!(mark)) => style.highlight = Some(0xffff00ff),
        Some(live_id!(a)) => style.link = node.find_attr_lc(live_id!(href)).and_then(safe_url).map(String::from),
        _ => {}
    }
    let Some(css) = node.find_attr_lc(live_id!(style)) else { return };
    for part in css.split(';') {
        let Some((key, raw)) = part.split_once(':') else { continue };
        let value = raw.trim().to_ascii_lowercase();
        match key.trim().to_ascii_lowercase().as_str() {
            "font-family" => {
                style.font_family = if value.contains("mono") || value.contains("courier") {
                    FontFamily::Mono
                } else if (value.contains("serif") && !value.contains("sans"))
                    || value.contains("times") || value.contains("georgia") {
                    FontFamily::Serif
                } else {
                    FontFamily::Sans
                };
            }
            "font-size" => {
                style.font_size_pt = value.strip_suffix("pt").and_then(|s| s.trim().parse::<f32>().ok())
                    .filter(|size| size.is_finite() && *size > 0.0);
            }
            "font-weight" => style.bold = value == "bold" || value.parse::<u16>().is_ok_and(|v| v >= 600),
            "font-style" => style.italic = matches!(value.as_str(), "italic" | "oblique"),
            "text-decoration" => {
                style.underline = value.contains("underline");
                style.strike = value.contains("line-through");
            }
            "color" => style.color = color(&value),
            "background" | "background-color" => style.highlight = color(&value),
            _ => {}
        }
    }
}

fn read_image(node: &HtmlWalker<'_>) -> ImageBlock {
    ImageBlock {
        src: node.find_attr_lc(live_id!(src)).and_then(safe_url).unwrap_or_default().into(),
        alt: node.find_attr_lc(live_id!(alt)).unwrap_or_default().into(),
        width_frac: fraction(node).unwrap_or(1.0).max(0.15),
        caption: Vec::new(),
    }
}

/// A table cell, a figure caption and an ordinary block all contain inline runs.
/// The parser already computed element ends, including implicit HTML closures.
fn read_runs(mut node: HtmlWalker<'_>, end: usize, mut style: RunStyle) -> Vec<Run> {
    let mut stack = Vec::new();
    let mut runs = Vec::new();
    while node.index() < end {
        while let Some((until, _)) = stack.last() {
            if *until > node.index() {
                break;
            }
            if let Some((_, previous)) = stack.pop() {
                style = previous;
            }
        }
        let text = match node.open_tag_lc() {
            Some(live_id!(style) | live_id!(script) | live_id!(template)) => {
                node.index = node.end_index().unwrap_or(end);
                continue;
            }
            Some(live_id!(br)) => Some("\n"),
            Some(live_id!(img)) => node.find_attr_lc(live_id!(alt)),
            Some(_) => {
                stack.push((node.end_index().unwrap_or(end), style.clone()));
                inline_style(&node, &mut style);
                None
            }
            None => node.text(),
        };
        if let Some(text) = text.filter(|s| !s.is_empty()) {
            runs.push(Run { text: text.into(), style: style.clone() });
        }
        node.walk();
    }
    runs
}

fn read_table(mut node: HtmlWalker<'_>, end: usize) -> TableData {
    let mut table = TableData::default();
    while node.index() < end {
        match node.open_tag_lc() {
            Some(live_id!(col)) => {
                if let Some(width) = fraction(&node) {
                    table.col_widths_frac.push(width);
                }
            }
            Some(live_id!(tr)) => {
                let mut row = Vec::new();
                let mut header = false;
                let row_end = node.end_index().unwrap_or(end);
                node.walk();
                while node.index() < row_end {
                    if let Some(tag @ (live_id!(th) | live_id!(td))) = node.open_tag_lc() {
                        header |= tag == live_id!(th);
                        let mut style = RunStyle::default();
                        inline_style(&node, &mut style);
                        let cell_end = node.end_index().unwrap_or(row_end);
                        row.push(TableCell {
                            align: alignment(&node),
                            runs: read_runs(node.at(node.index() + 1), cell_end, style),
                        });
                        node.index = cell_end;
                    } else {
                        node.walk();
                    }
                }
                if header && table.headers.is_empty() && table.rows.is_empty() {
                    table.headers = row;
                } else {
                    table.rows.push(row);
                }
                continue;
            }
            _ => {}
        }
        node.walk();
    }
    table
}

pub fn decode(input: &str) -> WriteDoc {
    // The tokenizer preserves space inside code, but does not evaluate CSS.
    // The wrapper gives our pre-wrapped blocks the same whitespace treatment.
    let native = input.contains(PRE_WRAP);
    let framed;
    let source = if native {
        framed = format!("<code>{input}</code>");
        framed.as_str()
    } else {
        input
    };
    let parsed = parse_html(source, &mut None, InternLiveId::No);
    let mut node = parsed.new_walker();
    let mut page = PageSetup::default();
    let mut blocks = Vec::new();
    let mut lists = Vec::new();
    let mut quote_end = 0;
    while !node.done() {
        while lists.last().is_some_and(|&(_, end)| node.index() >= end) {
            lists.pop();
        }
        let end = node.end_index().unwrap_or(parsed.nodes.len());
        let next = node.index() + 1;
        let mut block = Block::default();
        match node.open_tag_lc() {
            Some(live_id!(head) | live_id!(script) | live_id!(style) | live_id!(template)) => {
                node.index = end;
                continue;
            }
            Some(live_id!(body)) => {
                if let Some(setup) = node.find_attr_lc(live_id!(data-page)).and_then(page_setup) {
                    page = setup;
                }
            }
            Some(tag @ (live_id!(ul) | live_id!(ol))) => lists.push((tag, end)),
            Some(live_id!(blockquote)) => {
                quote_end = end;
                // Quoted paragraphs are separate blocks, plain quoted text is one.
                let mut child = node.at(node.index());
                child.walk();
                while child.index() < end && child.text_is_all_ws() {
                    child.walk();
                }
                if !matches!(child.open_tag_lc(), Some(live_id!(p) | live_id!(blockquote))) {
                    block.kind = BlockKind::Blockquote;
                    block.align = alignment(&node);
                    block.runs = read_runs(node.at(next), end, RunStyle::default());
                    blocks.push(block);
                    node.index = end;
                    continue;
                }
            }
            Some(live_id!(table)) => {
                block.kind = BlockKind::Table(read_table(node.at(next), end));
                block.align = alignment(&node);
                blocks.push(block);
                node.index = end;
                continue;
            }
            Some(live_id!(figure)) => {
                let mut image = ImageBlock::default();
                block.align = alignment(&node);
                node.walk();
                while node.index() < end {
                    match node.open_tag_lc() {
                        Some(live_id!(img)) => image = read_image(&node),
                        Some(live_id!(figcaption)) => {
                            let until = node.end_index().unwrap_or(end);
                            image.caption = read_runs(node.at(node.index() + 1), until, RunStyle::default());
                            node.index = until;
                            continue;
                        }
                        _ => {}
                    }
                    node.walk();
                }
                block.kind = BlockKind::Image(image);
                blocks.push(block);
                continue;
            }
            Some(live_id!(img)) => {
                block.kind = BlockKind::Image(read_image(&node));
                blocks.push(block);
            }
            Some(live_id!(hr)) => {
                block.kind = BlockKind::HorizontalRule;
                block.align = alignment(&node);
                blocks.push(block);
            }
            Some(tag @ (live_id!(p) | live_id!(li) | live_id!(pre) | live_id!(h1)
                | live_id!(h2) | live_id!(h3) | live_id!(h4) | live_id!(h5) | live_id!(h6))) => {
                block.kind = match tag {
                    live_id!(h1) => BlockKind::Heading(1),
                    live_id!(h2) => BlockKind::Heading(2),
                    live_id!(h3) => BlockKind::Heading(3),
                    live_id!(h4) | live_id!(h5) | live_id!(h6) => BlockKind::Heading(4),
                    live_id!(pre) => BlockKind::CodeBlock {
                        lang: node.find_attr_lc(live_id!(data-lang)).unwrap_or_default().into(),
                    },
                    live_id!(li) => {
                        let indent = node.find_attr_lc(live_id!(data-indent)).and_then(|v| v.parse().ok())
                            .unwrap_or(lists.len().saturating_sub(1).min(u8::MAX as usize) as u8);
                        if let Some(value) = node.find_attr_lc(live_id!(data-checked)) {
                            BlockKind::Checklist { checked: value == "true", indent }
                        } else if matches!(lists.last(), Some(&(live_id!(ol), _))) {
                            BlockKind::NumberedList { indent }
                        } else {
                            BlockKind::BulletList { indent }
                        }
                    }
                    _ if node.index() < quote_end => BlockKind::Blockquote,
                    _ => BlockKind::Paragraph,
                };
                block.align = alignment(&node);
                let mut style = RunStyle::default();
                inline_style(&node, &mut style);
                let mut start = next;
                if tag == live_id!(li) || tag == live_id!(p) {
                    let mut child = node.at(next);
                    while child.index() < end {
                        match child.open_tag_lc() {
                            Some(live_id!(ul) | live_id!(ol)) => break,
                            Some(live_id!(script) | live_id!(style) | live_id!(template)) => {
                                child.index = child.end_index().unwrap_or(end);
                                continue;
                            }
                            Some(live_id!(input)) if child.find_attr_lc(live_id!(type)) == Some("checkbox") => {
                                if let BlockKind::BulletList { indent } = block.kind {
                                    block.kind = BlockKind::Checklist {
                                        checked: child.find_attr_lc(live_id!(checked)).is_some(), indent,
                                    };
                                }
                            }
                            Some(live_id!(img)) => {
                                block.runs = read_runs(node.at(start), child.index(), style.clone());
                                if !block.runs.is_empty() {
                                    blocks.push(block.clone());
                                }
                                blocks.push(Block { kind: BlockKind::Image(read_image(&child)),
                                    align: block.align, ..Block::default() });
                                start = child.end_index().unwrap_or(end);
                            }
                            _ => {}
                        }
                        child.walk();
                    }
                    block.runs = read_runs(node.at(start), child.index(), style);
                    if start == next || !block.runs.is_empty() {
                        blocks.push(block);
                    }
                    node.index = child.index();
                    continue;
                }
                block.runs = read_runs(node.at(start), end, style);
                blocks.push(block);
                node.index = end;
                continue;
            }
            None if !node.text_is_all_ws() => {
                if let Some(text) = node.text().filter(|s| !s.is_empty()) {
                    blocks.push(Block::paragraph(text));
                }
            }
            _ => {}
        }
        node.walk();
    }
    let mut doc = WriteDoc::from_blocks(blocks);
    doc.page = page;
    doc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_format_restores_styles_geometry_tables_and_images() {
        let run = Run {
            text: "  Héllo\t<&>\n🪶".into(),
            style: RunStyle {
                bold: true, italic: true, underline: true, strike: true, code: true,
                font_family: FontFamily::Serif, font_size_pt: Some(19.5),
                color: Some(0x012345ff), highlight: Some(0xffcc00aa),
                link: Some("https://example.org/?a=b&c=d".into()),
            },
        };
        let cell = TableCell { align: TextAlign::Right, runs: vec![run.clone()] };
        let mut blocks = Vec::new();
        for kind in [
            BlockKind::Heading(3), BlockKind::Paragraph, BlockKind::BulletList { indent: 2 },
            BlockKind::Checklist { checked: true, indent: 1 }, BlockKind::NumberedList { indent: 0 },
            BlockKind::Blockquote, BlockKind::CodeBlock { lang: "rust".into() },
        ] {
            blocks.push(Block { kind, align: TextAlign::Justify,
                runs: vec![Run::plain("  one  two\n"), run.clone(), Run::plain(" end ")],
                ..Block::default() });
        }
        blocks.push(Block { kind: BlockKind::HorizontalRule, ..Block::default() });
        blocks.push(Block { kind: BlockKind::Table(TableData {
            headers: vec![cell.clone()], rows: vec![vec![cell]], col_widths_frac: vec![1.0],
        }), ..Block::default() });
        blocks.push(Block { kind: BlockKind::Image(ImageBlock {
            src: "photos/a & b.png".into(), alt: "A \"photo\"".into(), width_frac: 0.62,
            caption: vec![run],
        }), align: TextAlign::Center, ..Block::default() });
        let mut doc = WriteDoc::from_blocks(blocks);
        doc.page.page_mode = false;
        doc.page.margin_left_pt = 32.25;
        let html = encode(&doc);
        assert!(html.contains("<strong><em><u><s><code>"));
        assert!(html.contains("a &amp; b.png"));
        let loaded = decode(&html);
        assert_eq!(loaded.page, doc.page);
        assert_eq!(loaded.blocks, doc.blocks);
    }

    #[test]
    fn ignores_active_content_and_retains_safe_pasted_styles() {
        let doc = decode(r#"<p><a href="java&#115;cript:evil()">word</a><script>hidden</script><span style="color:#abc;position:fixed">!</span></p>"#);
        assert_eq!(doc.blocks[0].text(), "word!");
        assert_eq!(doc.blocks[0].runs[1].style.color, Some(0xaabbccff));
        assert!(doc.blocks[0].runs[0].style.link.is_none());
        assert!(!encode(&doc).contains("position"));
    }
}
