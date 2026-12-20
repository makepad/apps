use super::html;
use crate::doc::*;
use makepad_html::parse_html;
use makepad_live_id::{live_id, InternLiveId, LiveId};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::fmt::Write;
use std::mem::take;

fn finish(blocks: &mut Vec<Block>, block: &mut Block) {
    if !block.runs.is_empty() || block.kind != BlockKind::Paragraph {
        blocks.push(take(block));
    }
}

fn append(block: &mut Block, style: &RunStyle, text: &str) {
    if !text.is_empty() {
        block.runs.push(Run { text: text.into(), style: style.clone() });
    }
}

fn inline_tag(raw: &str, block: &mut Block, style: &mut RunStyle, stack: &mut Vec<(LiveId, RunStyle)>) {
    let doc = parse_html(raw, &mut None, InternLiveId::No);
    let mut node = doc.new_walker();
    while !node.done() {
        if let Some(tag) = node.open_tag_lc() {
            if tag == live_id!(br) {
                append(block, style, "\n");
            } else if matches!(tag, live_id!(span) | live_id!(u) | live_id!(b) | live_id!(strong)
                | live_id!(em) | live_id!(i) | live_id!(mark) | live_id!(code) | live_id!(s)
                | live_id!(del) | live_id!(a)) {
                stack.push((tag, style.clone()));
                html::inline_style(&node, style);
            }
        } else if let Some(tag) = node.close_tag_lc() {
            if stack.last().is_some_and(|(open, _)| tag == *open) {
                if let Some((_, previous)) = stack.pop() {
                    *style = previous;
                }
            }
        }
        node.walk();
    }
}

pub fn decode(input: &str) -> WriteDoc {
    let options = Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH;
    let mut blocks = Vec::new();
    let mut block = Block::default();
    let mut style = RunStyle::default();
    let mut styles = Vec::new();
    let mut spans = Vec::new();
    let mut lists = Vec::new();
    let mut quote_depth = 0usize;
    let mut image: Option<ImageBlock> = None;
    let mut columns = Vec::new();
    let mut table = TableData::default();
    let mut row = Vec::new();
    let mut html_block = String::new();
    for event in Parser::new_ext(input, options) {
        if let Some(picture) = image.as_mut() {
            match &event {
                Event::Text(text) | Event::Code(text) => picture.alt.push_str(text),
                Event::SoftBreak | Event::HardBreak => picture.alt.push(' '),
                Event::End(TagEnd::Image) => {}
                _ => continue,
            }
            if !matches!(event, Event::End(TagEnd::Image)) {
                continue;
            }
        }
        match event {
            Event::Start(Tag::BlockQuote(_)) => quote_depth += 1,
            Event::End(TagEnd::BlockQuote(_)) => quote_depth = quote_depth.saturating_sub(1),
            Event::Start(Tag::Paragraph) => {
                if quote_depth > 0 && lists.is_empty() {
                    block.kind = BlockKind::Blockquote;
                }
            }
            Event::Start(Tag::Heading { level, .. }) => block.kind = BlockKind::Heading((level as u8).min(4)),
            Event::Start(Tag::CodeBlock(info)) => {
                block.kind = BlockKind::CodeBlock { lang: match info {
                    CodeBlockKind::Fenced(lang) => lang.into_string(),
                    CodeBlockKind::Indented => String::new(),
                }};
            }
            Event::End(TagEnd::CodeBlock) => {
                // A fence needs one structural newline before the closing marker.
                if let Some(last) = block.runs.last_mut() {
                    if last.text.ends_with('\n') {
                        last.text.pop();
                    }
                }
                finish(&mut blocks, &mut block);
            }
            Event::Start(Tag::List(start)) => {
                finish(&mut blocks, &mut block);
                lists.push(start.is_some());
            }
            Event::End(TagEnd::List(_)) => { lists.pop(); }
            Event::Start(Tag::Item) => {
                let indent = lists.len().saturating_sub(1).min(u8::MAX as usize) as u8;
                block.kind = if lists.last() == Some(&true) {
                    BlockKind::NumberedList { indent }
                } else {
                    BlockKind::BulletList { indent }
                };
            }
            Event::TaskListMarker(checked) => {
                let indent = lists.len().saturating_sub(1).min(u8::MAX as usize) as u8;
                block.kind = BlockKind::Checklist { checked, indent };
            }
            Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::Heading(_)) => {
                finish(&mut blocks, &mut block);
                spans.clear();
                style = RunStyle::default();
            }
            Event::Rule => blocks.push(Block { kind: BlockKind::HorizontalRule, ..Block::default() }),
            Event::Start(Tag::Table(alignments)) => columns = alignments,
            Event::End(TagEnd::TableCell) => {
                let align = match columns.get(row.len()) {
                    Some(Alignment::Center) => TextAlign::Center,
                    Some(Alignment::Right) => TextAlign::Right,
                    _ => TextAlign::Left,
                };
                row.push(TableCell { align, runs: take(&mut block.runs) });
                spans.clear();
                style = RunStyle::default();
            }
            Event::End(TagEnd::TableHead) => table.headers = take(&mut row),
            Event::End(TagEnd::TableRow) => table.rows.push(take(&mut row)),
            Event::End(TagEnd::Table) => {
                blocks.push(Block { kind: BlockKind::Table(take(&mut table)), ..Block::default() });
                columns.clear();
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                image = Some(ImageBlock { src: html::safe_url(&dest_url).unwrap_or_default().into(),
                    ..ImageBlock::default() });
            }
            Event::End(TagEnd::Image) => {
                if let Some(picture) = image.take() {
                    if !columns.is_empty() || picture.src.is_empty() {
                        append(&mut block, &style, &picture.alt);
                    } else {
                        finish(&mut blocks, &mut block);
                        blocks.push(Block { kind: BlockKind::Image(picture), ..Block::default() });
                    }
                }
            }
            Event::Start(tag @ (Tag::Strong | Tag::Emphasis | Tag::Strikethrough | Tag::Link { .. })) => {
                styles.push(style.clone());
                match tag {
                    Tag::Strong => style.bold = true,
                    Tag::Emphasis => style.italic = true,
                    Tag::Strikethrough => style.strike = true,
                    Tag::Link { dest_url, .. } => style.link = html::safe_url(&dest_url).map(String::from),
                    _ => {}
                }
            }
            Event::End(TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough | TagEnd::Link) => {
                style = styles.pop().unwrap_or_default();
            }
            Event::Text(text) => append(&mut block, &style, &text),
            Event::Code(text) => append(&mut block, &RunStyle { code: true, ..style.clone() }, &text),
            Event::SoftBreak | Event::HardBreak => append(&mut block, &style, "\n"),
            Event::InlineHtml(raw) => inline_tag(&raw, &mut block, &mut style, &mut spans),
            Event::Html(raw) => html_block.push_str(&raw),
            Event::End(TagEnd::HtmlBlock) => {
                finish(&mut blocks, &mut block);
                blocks.extend(html::decode(&html_block).blocks);
                html_block.clear();
            }
            _ => {}
        }
    }
    finish(&mut blocks, &mut block);
    WriteDoc::from_blocks(blocks)
}

fn escape(out: &mut String, text: &str) {
    let mut digits = true;
    for (i, ch) in text.char_indices() {
        if ch == '\n' {
            out.push_str("<br>");
        } else {
            if matches!(ch, '\\' | '*' | '_' | '~' | '`' | '[' | ']' | '<' | '>' | '&' | '|')
                || (i == 0 && matches!(ch, '#' | '-' | '+' | '!'))
                || (digits && i > 0 && matches!(ch, '.' | ')')) {
                out.push('\\');
            }
            out.push(ch);
        }
        digits &= ch.is_ascii_digit();
    }
}

fn target(out: &mut String, url: &str) {
    out.push_str("](<");
    for ch in url.chars() {
        if matches!(ch, '<' | '>' | '\\' | '&' | '|') {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push_str(">)");
}

fn fence(text: &str, minimum: usize) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    "`".repeat(minimum.max(longest + 1))
}

fn write_runs(out: &mut String, runs: &[Run], cell: bool) {
    for run in runs {
        let style = &run.style;
        let css = html::span_css(style);
        let link = style.link.as_deref().and_then(html::safe_url);
        if link.is_some() {
            out.push('[');
        }
        if !css.is_empty() {
            let _ = write!(out, "<span style=\"{css}\">");
        }
        let edge_space = run.text.starts_with(char::is_whitespace) || run.text.ends_with(char::is_whitespace);
        let marks = [
            (style.underline, "<u>", "</u>"),
            (style.bold, if edge_space { "<strong>" } else { "**" }, if edge_space { "</strong>" } else { "**" }),
            (style.italic, if edge_space { "<em>" } else { "*" }, if edge_space { "</em>" } else { "*" }),
            (style.strike, if edge_space { "<s>" } else { "~~" }, if edge_space { "</s>" } else { "~~" }),
        ];
        for (on, start, _) in marks {
            if on {
                out.push_str(start);
            }
        }
        if style.code {
            let ticks = fence(&run.text, 1);
            let pad = run.text.starts_with('`') || run.text.ends_with('`')
                || (run.text.starts_with(' ') && run.text.ends_with(' ') && !run.text.trim().is_empty());
            out.push_str(&ticks);
            if pad { out.push(' '); }
            if cell && run.text.contains('|') {
                out.push_str(&run.text.replace('|', "\\|"));
            } else {
                out.push_str(&run.text);
            }
            if pad { out.push(' '); }
            out.push_str(&ticks);
        } else {
            escape(out, &run.text);
        }
        for (on, _, end) in marks.into_iter().rev() {
            if on {
                out.push_str(end);
            }
        }
        if !css.is_empty() {
            out.push_str("</span>");
        }
        if let Some(url) = link {
            target(out, url);
        }
    }
}

fn write_row(out: &mut String, cells: &[TableCell]) {
    out.push('|');
    for cell in cells {
        out.push(' ');
        write_runs(out, &cell.runs, true);
        out.push_str(" |");
    }
    out.push('\n');
}

pub fn encode(doc: &WriteDoc) -> String {
    let mut out = String::new();
    let mut in_list = false;
    for block in &doc.blocks {
        let list = matches!(block.kind, BlockKind::BulletList { .. } | BlockKind::NumberedList { .. }
            | BlockKind::Checklist { .. });
        if !out.is_empty() && !(list && in_list) {
            out.push('\n');
        }
        in_list = list;
        match &block.kind {
            BlockKind::Paragraph if block.runs.is_empty() => out.push_str("<p></p>"),
            BlockKind::Paragraph => {}
            BlockKind::Heading(level) => {
                out.push_str(&"#".repeat((*level).clamp(1, 4) as usize));
                out.push(' ');
            }
            BlockKind::Blockquote => out.push_str("> "),
            BlockKind::BulletList { indent } | BlockKind::NumberedList { indent }
            | BlockKind::Checklist { indent, .. } => {
                out.push_str(&"   ".repeat(usize::from(*indent)));
                out.push_str(match &block.kind {
                    BlockKind::NumberedList { .. } => "1. ",
                    BlockKind::Checklist { checked: true, .. } => "- [x] ",
                    BlockKind::Checklist { checked: false, .. } => "- [ ] ",
                    _ => "- ",
                });
            }
            BlockKind::CodeBlock { lang } => {
                let code = block.text();
                let ticks = fence(&code, 3);
                let lang = lang.replace(['\n', '\r', '`'], "");
                let _ = writeln!(out, "{ticks}{lang}\n{code}\n{ticks}");
                continue;
            }
            BlockKind::HorizontalRule => out.push_str("---"),
            BlockKind::Image(image) => {
                if image.width_frac != 1.0 || !image.caption.is_empty() || block.align != TextAlign::Left {
                    html::write_figure(&mut out, image, block.align);
                    continue;
                }
                if let Some(src) = html::safe_url(&image.src) {
                    out.push_str("![");
                    escape(&mut out, &image.alt);
                    target(&mut out, src);
                } else {
                    escape(&mut out, &image.alt);
                }
            }
            BlockKind::Table(table) => {
                let mut rows = table.rows.iter();
                let header = if table.headers.is_empty() {
                    let Some(first) = rows.next() else { continue };
                    first
                } else {
                    &table.headers
                };
                write_row(&mut out, header);
                out.push('|');
                for cell in header {
                    out.push_str(match cell.align {
                        TextAlign::Center => " :---: |",
                        TextAlign::Right => " ---: |",
                        _ => " --- |",
                    });
                }
                out.push('\n');
                for row in rows {
                    write_row(&mut out, row);
                }
                continue;
            }
        }
        write_runs(&mut out, &block.runs, false);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gfm_lists_tables_fences_links_and_images() {
        let input = r#"# Notes

- [x] **done**
- [ ] ~~todo~~

> [A link](https://example.org)

| Item | Cost |
| :--- | ---: |
| *Pen* | 2 |

````rust
let marker = "```";
````

![Map](assets/map.png)
"#;
        let doc = decode(input);
        assert_eq!(doc.blocks.len(), 7);
        assert!(matches!(doc.blocks[1].kind, BlockKind::Checklist { checked: true, .. }));
        assert!(doc.blocks[1].runs[0].style.bold);
        assert!(doc.blocks[2].runs[0].style.strike);
        assert_eq!(doc.blocks[3].kind, BlockKind::Blockquote);
        assert_eq!(doc.blocks[3].runs[0].style.link.as_deref(), Some("https://example.org"));
        let BlockKind::Table(t) = &doc.blocks[4].kind else { panic!("table expected") };
        assert_eq!(t.headers[1].align, TextAlign::Right);
        assert!(t.rows[0][0].runs[0].style.italic);
        assert_eq!(doc.blocks[5].text(), r#"let marker = "```";"#);
        assert!(matches!(doc.blocks[6].kind, BlockKind::Image(_)));
        assert_eq!(decode(&encode(&doc)).blocks, doc.blocks);
    }

    #[test]
    fn resized_picture_keeps_width_and_caption() {
        let doc = WriteDoc::from_blocks(vec![Block {
            kind: BlockKind::Image(ImageBlock {
                src: "pictures/cover.png".into(), alt: "Ink & paper".into(),
                width_frac: 0.6, caption: vec![Run::plain("The cover")],
            }),
            align: TextAlign::Center, ..Block::default()
        }]);
        assert_eq!(decode(&encode(&doc)).blocks, doc.blocks);
    }

    #[test]
    fn styled_fallback_keeps_text_literal_and_filters_unsafe_urls() {
        let doc = decode(r#"<span style="font-family:serif;font-size:17pt;color:#321;background-color:#eeff9988"><u>x</u></span> [word](javascript:bad)"#);
        let style = &doc.blocks[0].runs[0].style;
        assert!(style.underline);
        assert_eq!(style.highlight, Some(0xeeff9988));
        assert_eq!(style.font_family, FontFamily::Serif);
        let saved = encode(&doc);
        assert!(!saved.contains("javascript:"));
        assert_eq!(decode(&saved).blocks, doc.blocks);
        let literal = WriteDoc::from_blocks(vec![Block::paragraph("# no *format* <script> [link]()")]);
        assert_eq!(decode(&encode(&literal)).blocks, literal.blocks);
    }
}
