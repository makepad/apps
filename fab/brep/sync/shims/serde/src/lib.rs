//! Derive-only serde vocabulary for the synced kernel's in-memory records.
use makepad_micro_proc_macro::{
    error_span,
    proc_macro::{Delimiter, Group, Literal, TokenStream, TokenTree},
};

#[proc_macro_derive(Serialize, attributes(serde))]
pub fn serialize(input: TokenStream) -> TokenStream {
    check_attributes(input).err().unwrap_or_default()
}

#[proc_macro_derive(Deserialize, attributes(serde))]
pub fn deserialize(input: TokenStream) -> TokenStream {
    check_attributes(input).err().unwrap_or_default()
}

fn check_attributes(input: TokenStream) -> Result<(), TokenStream> {
    let mut tokens = input.into_iter().peekable();
    while let Some(token) = tokens.next() {
        match token {
            TokenTree::Punct(p) if p.as_char() == '#' => {
                if let Some(TokenTree::Group(g)) = tokens.peek() {
                    if g.delimiter() == Delimiter::Bracket {
                        check_attribute(g)?;
                        tokens.next();
                    }
                }
            }
            TokenTree::Group(g) => check_attributes(g.stream())?,
            _ => {}
        }
    }
    Ok(())
}

fn check_attribute(attribute: &Group) -> Result<(), TokenStream> {
    let mut tokens = attribute.stream().into_iter();
    if !matches!(tokens.next(), Some(TokenTree::Ident(name)) if name.to_string() == "serde") {
        return Ok(());
    }
    let args = match (tokens.next(), tokens.next()) {
        (Some(TokenTree::Group(g)), None) if g.delimiter() == Delimiter::Parenthesis => g,
        _ => return Err(error_span("expected #[serde(...)]", attribute.span())),
    };
    let mut args = args.stream().into_iter().peekable();
    loop {
        let name = match args.next() {
            Some(TokenTree::Ident(name)) => name,
            _ => return Err(error_span("expected a serde helper name", attribute.span())),
        };
        let key = name.to_string();
        let diagnostic = |message: &str| error_span(&format!("serde helper `{key}` {message}"), name.span());
        match key.as_str() {
            "deny_unknown_fields" | "default" => {}
            "rename_all" | "tag" | "content" | "skip_serializing_if" | "rename" | "from" | "into" => {
                if !matches!(args.next(), Some(TokenTree::Punct(p)) if p.as_char() == '=')
                    || !matches!(args.next(), Some(TokenTree::Literal(lit)) if is_string(&lit))
                {
                    return Err(diagnostic("requires a string literal value"));
                }
            }
            _ => return Err(diagnostic("is outside the solidsync inventory")),
        }
        match args.next() {
            None => return Ok(()),
            Some(TokenTree::Punct(p)) if p.as_char() == ',' => {
                if args.peek().is_none() {
                    return Ok(());
                }
            }
            _ => return Err(diagnostic("has an unsupported argument shape")),
        }
    }
}

fn is_string(literal: &Literal) -> bool {
    let spelling = literal.to_string();
    if spelling.starts_with('"') {
        return spelling.ends_with('"');
    }
    let Some(raw) = spelling.strip_prefix('r') else {
        return false;
    };
    let hashes = raw.len() - raw.trim_start_matches('#').len();
    raw[hashes..].starts_with('"')
        && raw.strip_suffix(&raw[..hashes]).is_some_and(|s| s.ends_with('"'))
}
