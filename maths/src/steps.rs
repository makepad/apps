//! A book one step at a time: every heading of the second level starts one.

use makepad_maths_core::doc::{BlockKind, Document};
use std::ops::Range;

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub title: String,
    /// Which of the document's blocks belong to it.
    pub blocks: Range<usize>,
}

/// The steps of a document, at least one. Words before the first heading open the first step; formulas there make a step
/// of their own.
pub fn partition(document: &Document) -> Vec<Step> {
    let blocks: Vec<_> = document.blocks().map(|b| b.1).collect();
    let title = |level: u8, among: Range<usize>| blocks[among].iter().find_map(|b| match &b.kind {
        BlockKind::Heading { level: l, title } if *l == level => Some(heading(&b.text[title.clone()])),
        _ => None,
    });
    let mut starts: Vec<usize> = blocks.iter().enumerate().filter(|(_, b)| matches!(b.kind, BlockKind::Heading { level: 2, .. })).map(|b| b.0).collect();
    let first = starts.first().copied().unwrap_or(blocks.len());
    let words = blocks[..first].iter().all(|b| matches!(b.kind, BlockKind::Heading { .. } | BlockKind::Prose { .. }));
    if starts.is_empty() || !words {
        starts.insert(0, 0);
    } else {
        starts[0] = 0;
    }
    starts.iter().enumerate().map(|(i, from)| {
        let blocks = *from..starts.get(i + 1).copied().unwrap_or(blocks.len());
        let own = if *from == 0 && !words { None } else { title(2, blocks.clone()) };
        Step { title: own.or_else(|| title(1, blocks.clone())).filter(|t| !t.is_empty()).unwrap_or_else(|| format!("Step {}", i + 1)), blocks }
    }).collect()
}

/// A heading for a list: without its number, as the list has its own, and as plain words.
pub fn heading(title: &str) -> String {
    unnumbered(&plain(title)).to_string()
}

/// Without `Step 2:`, `3.` or `Stage 1 · Ch 2:` in front.
fn unnumbered(title: &str) -> &str {
    let number = |w: &str| w.chars().any(|c| c.is_ascii_digit()) && w.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ')');
    let roman = |w: &str| !w.is_empty() && w.chars().all(|c| "IVXLC".contains(c));
    let kind = |w: &str| ["step", "chapter", "ch", "ch.", "stage", "part", "vol", "vol.", "volume", "lesson"].contains(&w.to_lowercase().as_str());
    if let Some((front, rest)) = title.split_once(':') {
        let words: Vec<&str> = front.split_whitespace().filter(|w| !["·", "-", "—"].contains(w)).collect();
        if words.len() >= 2 && words.len() % 2 == 0 && words.chunks(2).all(|w| kind(w[0]) && (number(w[1]) || roman(w[1]))) && !rest.trim().is_empty() {
            return rest.trim();
        }
    }
    match title.split_once(' ') {
        Some((n, rest)) if number(n) && n.ends_with(['.', ')']) => rest.trim(),
        _ => title.trim(),
    }
}

/// TeX and Markdown as the plain words they come closest to.
pub fn plain(text: &str) -> String {
    const NAMES: [(&str, &str); 38] = [
        ("alpha", "α"), ("beta", "β"), ("gamma", "γ"), ("Gamma", "Γ"), ("delta", "δ"), ("Delta", "Δ"), ("epsilon", "ε"), ("varepsilon", "ε"), ("zeta", "ζ"), ("eta", "η"),
        ("theta", "θ"), ("Theta", "Θ"), ("kappa", "κ"), ("lambda", "λ"), ("Lambda", "Λ"), ("mu", "μ"), ("nu", "ν"), ("xi", "ξ"), ("pi", "π"), ("rho", "ρ"),
        ("sigma", "σ"), ("Sigma", "Σ"), ("tau", "τ"), ("phi", "φ"), ("varphi", "φ"), ("chi", "χ"), ("psi", "ψ"), ("omega", "ω"), ("Omega", "Ω"), ("infty", "∞"),
        ("to", "→"), ("times", "×"), ("cdot", "·"), ("nabla", "∇"), ("partial", "∂"), ("sum", "∑"), ("int", "∫"), ("ne", "≠"),
    ];
    let mut out = String::new();
    let mut math = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '$' => math = !math,
            '`' | '*' => {}
            '{' | '}' if math => {}
            '\\' if math => {
                let mut name = String::new();
                while let Some(c) = chars.next_if(|c| c.is_ascii_alphabetic()) {
                    name.push(c);
                }
                if name.is_empty() {
                    // A thin space or a brace.
                    if chars.next().is_some_and(|c| ", ;:".contains(c)) {
                        out.push(' ');
                    }
                } else if let Some(n) = NAMES.iter().find(|n| n.0 == name) {
                    out.push_str(n.1);
                } else if matches!(name.as_str(), "frac" | "tfrac" | "dfrac") {
                    // Its two halves are braces, or a sign each.
                    let mut half = || {
                        chars.next_if(|c| *c == ' ');
                        match chars.next() {
                            Some('{') => chars.by_ref().take_while(|c| *c != '}').collect::<String>(),
                            c => c.into_iter().collect(),
                        }
                    };
                    let (above, below) = (half(), half());
                    out.push_str(&format!("{}/{}", plain(&format!("${above}")), plain(&format!("${below}"))));
                } else if !["left", "right", "mathbb", "mathrm", "operatorname", "text", "mathbf"].contains(&name.as_str()) {
                    out.push_str(&name);
                }
            }
            _ => out.push(c),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(source: &str) -> Vec<(String, Range<usize>)> {
        partition(&Document::parse(source)).into_iter().map(|s| (s.title, s.blocks)).collect()
    }

    #[test]
    fn second_headings_start_steps() {
        let named = |title: &str, blocks| (title.to_string(), blocks);
        assert_eq!(steps("# Book\n\nWords.\n\n## Step 1: One\n\na = 1\n\n### Aside\n\n## 2. Two $\\sigma$\n\n  a\n"), [named("One", 0..5), named("Two σ", 5..7)]);
        assert_eq!(steps("# Book\n\n  1 + 1\n\n## One\n\n  2\n"), [named("Book", 0..2), named("One", 2..4)]);
        assert_eq!(steps("# Book\n\nWords\n\n  1\n"), [named("Book", 0..3)]);
        assert_eq!((steps(""), steps("  1\n")), (vec![named("Step 1", 0..0)], vec![named("Step 1", 0..1)]));
        for show in &crate::showcases::SHOWCASES {
            let document = Document::parse(show.source);
            let steps = partition(&document);
            assert!(steps[0].blocks.start == 0 && steps.last().unwrap().blocks.end == document.blocks().len() && steps.windows(2).all(|s| s[0].blocks.end == s[1].blocks.start), "{}", show.title);
        }
        assert_eq!(steps(crate::showcases::SHOWCASES[0].source).len(), 6);
    }

    #[test]
    fn titles_become_words() {
        for (title, words) in [
            ("Vol I · Ch 3: Eigenvalues & Dynamics", "Eigenvalues & Dynamics"),
            ("Stage 0 · Ch 1: Why $e^{i\\theta}$ Rotates", "Why e^iθ Rotates"),
            ("Step 2: Curvature ($K>0$)", "Curvature (K>0)"),
            ("Primes: a love story", "Primes: a love story"),
            ("Off $\\tfrac12$ and $\\frac{\\pi}{2}$", "Off 1/2 and π/2"),
            ("3 bodies", "3 bodies"),
            ("The `Plot` of $\\operatorname{Re}\\, z \\to \\infty$", "The Plot of Re z → ∞"),
        ] {
            assert_eq!(heading(title), words);
        }
    }
}
