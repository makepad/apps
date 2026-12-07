//! Error formatting for the forms used in the synced kernel.
use makepad_micro_proc_macro::{
    error, error_span,
    proc_macro::{Delimiter, Ident, Span, TokenStream, TokenTree},
    TokenBuilder, TokenParser,
};

mod format;
use format::Format;

#[proc_macro_derive(Error, attributes(error, from, source, backtrace))]
pub fn derive_error(input: TokenStream) -> TokenStream {
    expand(input).unwrap_or_else(|diagnostic| diagnostic)
}

struct Case {
    pattern: TokenStream,
    bindings: Vec<Ident>,
    format: Format,
    source: Option<SourceField>,
}

enum SourceField {
    Source,
    From(TokenStream),
}

fn expand(input: TokenStream) -> Result<TokenStream, TokenStream> {
    let mut p = TokenParser::new(input);
    let outer = attributes(&mut p, None)?;
    visibility(&mut p);
    let is_enum = p.eat_ident("enum");
    if !is_enum && !p.eat_ident("struct") {
        return Err(error("Error requires a struct or enum"));
    }
    let name = identifier(&mut p)?;
    let parameter = if p.eat_punct_any('<') {
        let parameter = identifier(&mut p)?;
        p.expect_punct_any('>')?;
        Some(parameter)
    } else { None };
    if p.eat_ident("where") {
        return Err(error("where clauses on error types are unsupported"));
    }
    let mut cases = Vec::new();
    if is_enum {
        if outer.is_some() || !p.open_brace() {
            return Err(error("Error requires an #[error(...)] on each enum variant"));
        }
        while !p.eat_eot() {
            let format = attributes(&mut p, None)?;
            let variant = identifier(&mut p)?;
            cases.push(case(&mut p, Some(variant), format)?);
            if !p.is_eot() && !p.eat_punct_any(',') {
                return Err(error("unsupported error variant discriminant or suffix"));
            }
        }
    } else {
        cases.push(case(&mut p, None, outer)?);
        p.eat_punct_any(';');
    }
    if p.current.is_some() {
        return Err(error("unsupported error type suffix or where clause"));
    }

    let mut out = TokenBuilder::new();
    let formatter = Ident::new("__solidsync_formatter", Span::mixed_site());
    let generics = parameter.as_ref().map(|parameter| {
        let mut args = TokenBuilder::new();
        args.add("<").extend(parameter.clone().into()).add(">");
        args.end()
    });
    let mut target = TokenBuilder::new();
    target.extend(name.into()).stream(generics.clone());
    let target = target.end();
    out.add("impl").stream(generics.clone()).add("::core::fmt::Display for").stream(Some(target.clone()));
    if let Some(parameter) = &parameter {
        out.add("where").extend(parameter.clone().into()).add(": ::core::fmt::Display");
    }
    out.add("{ #[allow(unused_variables)] fn fmt(&self,").extend(formatter.clone().into())
        .add(": &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result { match self {");
    for case in &cases {
        out.stream(Some(case.pattern.clone())).add("=>");
        match &case.format {
            Format::Transparent => {
                out.add("::core::fmt::Display::fmt(").extend(case.bindings[0].clone().into())
                    .add(",").extend(formatter.clone().into()).add(")");
            }
            Format::Message(literal, args) => {
                out.add("::core::write!(").extend(formatter.clone().into()).add(",")
                    .extend(literal.clone().into())
                    .stream(Some(format::arguments(args.clone(), &case.bindings)?)).add(")");
            }
        }
        out.add(",");
    }
    out.add("} } } impl").stream(generics.clone()).add("::std::error::Error for").stream(Some(target.clone()));
    if parameter.is_some() {
        out.add("where Self: ::core::fmt::Debug + ::core::fmt::Display");
    }
    out.add("{");
    if cases.iter().any(|case| case.source.is_some() || matches!(case.format, Format::Transparent)) {
        out.add("#[allow(unused_variables)] fn source(&self) -> ::core::option::Option<&(dyn ::std::error::Error + 'static)> { match self {");
        for case in &cases {
            if matches!(case.format, Format::Transparent) {
                out.stream(Some(case.pattern.clone())).add("=> ::std::error::Error::source(")
                    .extend(case.bindings[0].clone().into()).add("),");
            } else if case.source.is_some() {
                out.stream(Some(case.pattern.clone())).add("=> ::core::option::Option::Some(")
                    .extend(case.bindings[0].clone().into()).add("),");
            }
        }
        if cases.iter().any(|case| case.source.is_none() && matches!(case.format, Format::Message(..))) {
            out.add("_ => ::core::option::Option::None,");
        }
        out.add("} }");
    }
    out.add("}");
    for case in &cases {
        if let Some(SourceField::From(ty)) = &case.source {
            out.add("impl").stream(generics.clone()).add("::core::convert::From<").stream(Some(ty.clone()))
                .add("> for").stream(Some(target.clone())).add("{ fn from(").extend(case.bindings[0].clone().into())
                .add(":").stream(Some(ty.clone())).add(") -> Self {").stream(Some(case.pattern.clone())).add("} }");
        }
    }
    Ok(out.end())
}

fn identifier(p: &mut TokenParser) -> Result<Ident, TokenStream> {
    match p.current.clone() {
        Some(TokenTree::Ident(id)) => {
            p.advance();
            Ok(id)
        }
        _ => Err(error("expected an error type, variant, or field name")),
    }
}

fn visibility(p: &mut TokenParser) {
    if p.eat_ident("pub") && p.is_paren() {
        p.advance();
    }
}

fn attributes(p: &mut TokenParser, mut field_source: Option<&mut Option<Ident>>) -> Result<Option<Format>, TokenStream> {
    let mut format = None;
    while p.eat_punct_any('#') {
        let Some(TokenTree::Group(group)) = p.current.take() else {
            return Err(error("expected an attribute"));
        };
        p.advance();
        let mut attr = group.stream().into_iter();
        let Some(TokenTree::Ident(name)) = attr.next() else { continue };
        match name.to_string().as_str() {
            "error" => match (attr.next(), attr.next()) {
                (Some(TokenTree::Group(args)), None)
                    if args.delimiter() == Delimiter::Parenthesis && format.is_none() => {
                    format = Some(Format::parse(args)?);
                }
                _ => return Err(error_span("expected a single #[error(...)]", name.span())),
            },
            "from" | "source" if field_source.is_some() => {
                let slot = field_source.as_deref_mut().unwrap();
                if slot.is_some() || attr.next().is_some() {
                    return Err(error_span("expected one #[from] or #[source] field attribute", name.span()));
                }
                *slot = Some(name);
            }
            "from" | "source" | "backtrace" => {
                return Err(error_span(&format!("unsupported #[{name}] error attribute"), name.span()));
            }
            _ => {}
        }
    }
    Ok(format)
}

fn case(p: &mut TokenParser, variant: Option<Ident>, format: Option<Format>) -> Result<Case, TokenStream> {
    let format = format.ok_or_else(|| error("missing #[error(...)] on error type or variant"))?;
    let mut pattern = TokenBuilder::new();
    pattern.add("Self");
    if let Some(variant) = variant {
        pattern.add("::").extend(variant.into());
    }
    let mut bindings = Vec::new();
    let mut source = None;
    if p.is_brace() || p.is_paren() {
        let delimiter = p.open_group().unwrap();
        pattern.push_group(delimiter);
        while !p.eat_eot() {
            let mut field_source = None;
            if attributes(p, Some(&mut field_source))?.is_some() {
                return Err(error("unsupported #[error] on a field"));
            }
            if let Some(attr) = &field_source {
                if delimiter != Delimiter::Parenthesis || !bindings.is_empty() {
                    return Err(error_span("source annotations require a single tuple field", attr.span()));
                }
                if matches!(format, Format::Transparent) && attr.to_string() == "source" {
                    return Err(error_span("transparent errors already forward their source", attr.span()));
                }
            }
            visibility(p);
            let binding = if delimiter == Delimiter::Brace {
                let field = identifier(p)?;
                if matches!(field.to_string().as_str(), "source" | "r#source") {
                    return Err(error_span("unsupported error field named source", field.span()));
                }
                p.expect_punct_any(':')?;
                field
            } else {
                Ident::new(&format!("_{}", bindings.len()), Span::call_site())
            };
            pattern.extend(binding.clone().into()).add(",");
            bindings.push(binding);
            // Only field boundaries matter. A comma inside a type argument is not a boundary.
            let mut depth = 0usize;
            let mut ty = TokenStream::new();
            while !p.is_eot() && (depth != 0 || !p.is_punct_any(',')) {
                if p.is_punct_any('<') {
                    depth += 1;
                } else if p.is_punct_any('>') {
                    depth = depth.saturating_sub(1);
                } else if p.is_punct_joint('-') {
                    if field_source.is_some() { ty.extend(p.current.clone()); }
                    p.advance();
                    if !p.is_punct_any('>') { continue; }
                }
                if field_source.is_some() { ty.extend(p.current.clone()); }
                p.advance();
            }
            if let Some(attr) = field_source {
                source = Some(if attr.to_string() == "from" { SourceField::From(ty) } else { SourceField::Source });
            }
            p.eat_punct_any(',');
        }
        pattern.pop_group(delimiter);
    }
    if matches!(format, Format::Transparent) && bindings.len() != 1 {
        return Err(error("#[error(transparent)] requires exactly one field"));
    }
    if source.is_some() && bindings.len() != 1 {
        return Err(error("source annotations require a single tuple field"));
    }
    Ok(Case { pattern: pattern.end(), bindings, format, source })
}
