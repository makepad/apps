use crate::doc::{Block, BlockKind, WriteDoc};

pub fn decode(input: &str) -> WriteDoc {
    let utf8 = input.strip_prefix('\u{feff}').unwrap_or(input);
    let lines = utf8.replace("\r\n", "\n").replace('\r', "\n");
    WriteDoc::from_blocks(lines.split('\n').map(Block::paragraph).collect())
}

pub fn encode(doc: &WriteDoc) -> String {
    let mut out = String::new();
    for (index, block) in doc.blocks.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        match &block.kind {
            BlockKind::HorizontalRule => out.push_str("---"),
            BlockKind::Image(image) if image.caption.is_empty() => out.push_str(&image.alt),
            BlockKind::Image(_) | BlockKind::Table(_) => out.push_str(&block.text()),
            _ => {
                for run in &block.runs {
                    out.push_str(&run.text);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_blank_paragraphs_and_final_newline() {
        let doc = decode("\u{feff}café\r\n\r\n漢字\t🖋\r");
        assert_eq!(doc.blocks.len(), 4);
        assert_eq!(encode(&doc), "café\n\n漢字\t🖋\n");
        assert_eq!(encode(&decode("")), "");
    }
}
