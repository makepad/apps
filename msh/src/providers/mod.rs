//! What msh runs beside its own built-ins.

pub mod devhub;
pub mod guest;
pub mod mpfs;

use makepad_msh_core::{
    lexer::{self, Kind},
    Block, BlockId, CancelToken, MshValue, PartKind, RunId, SplashFrontEnd, StreamStats, TableBatch, View,
};
use std::sync::Arc;

/// A provider handles the entire line. No expansion, redirects or downstream stages.
fn literal_words(source: &str, engine: Option<&dyn SplashFrontEnd>) -> Result<Vec<String>, String> {
    let tokens = lexer::lex(source.trim(), engine).map_err(|diag| diag.message)?;
    tokens.into_iter().map(|token| {
        let Kind::Word(word) = token.kind else {
            return Err("this command cannot be piped, chained or redirected".into());
        };
        word.parts.into_iter().map(|part| match part.kind {
            PartKind::Literal(text) => Ok(text),
            PartKind::Ref(_) | PartKind::Island(_) => Err("quote `$` with single quotes: it is not expanded here".into()),
        }).collect()
    }).collect()
}

/// What a command shows, and its exit status.
struct Reply {
    status: i32,
    value: Option<MshValue>,
    view: View,
    note: String,
}

impl Reply {
    fn value(value: MshValue) -> Self {
        Self { status: 0, value: Some(value), view: View::Auto, note: String::new() }
    }

    fn table(batch: TableBatch) -> Self {
        Self { view: View::Table, ..Self::value(MshValue::Table(Arc::new(batch))) }
    }

    fn block(head: &str, cancel: &CancelToken, result: Result<Self, String>) -> Arc<Block> {
        let reply = result.unwrap_or_else(|error| Self {
            status: if cancel.cancelled() { 130 } else { 1 },
            value: None,
            view: View::Auto,
            note: format!("{head}: {error}\n"),
        });
        // Serial 0: the session does not know this block, so it has no `$N`.
        Arc::new(Block {
            run: RunId { block: BlockId { session: 0, serial: 0 }, gen: 1 },
            status: reply.status,
            sealed: true,
            no_match: false,
            pages: reply.value.into_iter().collect(),
            err: reply.note,
            receipts: Vec::new(),
            requests: Vec::new(),
            view: reply.view,
            stats: StreamStats::default(),
        })
    }
}
