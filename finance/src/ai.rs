//! Finance on the AI bus: bounded reads of the ledger on screen.
//!
//! The manifest is shared by the module's executor (`module.rs`) and the
//! standalone window's service port, both answered against
//! [`crate::view::Finance`] at call time. The ledger holds no security
//! prices, so there is no quote tool: a position is an account's balance.

use crate::model::Ledger;
use crate::money::format_money;
use makepad_ai_services::wire::{Risk, ServiceCall, ServiceManifest, ToolDef, ToolResult, MAX_DATA_BYTES};
use makepad_civil_time::Day;
use makepad_strict_json::{self as json, Value};

pub fn manifest() -> ServiceManifest {
    ServiceManifest::new(
        "finance",
        "Finance",
        "The household ledger on screen. Read net worth, the current range's money in and out, account balances, and which screen and account filter are showing.",
    )
    .with_tool(ToolDef::new(
        "state",
        "Net worth, this range's income/expense/net, and the screen and account filter currently showing.",
        r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "positions",
        "Every open account with its kind and current balance. No market prices are stored.",
        r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        Risk::Read,
    ))
}

/// Run one call. `summary` is kept lazy: only `state` needs it.
pub fn answer(call: &ServiceCall, ledger: &Ledger, today: Day, summary: impl FnOnce() -> String) -> ToolResult {
    if !matches!(json::parse(call.args.as_bytes()), Ok(Value::Obj(fields)) if fields.is_empty()) {
        return ToolResult::refused(&call.call_id, "this tool takes no arguments");
    }
    match call.tool.as_str() {
        "state" => {
            let text = summary();
            let data = json::obj(vec![
                ("summary", json::s(&text)),
                ("net_worth", json::s(format_money(ledger.net_worth_on(today), ledger.base_currency))),
                ("accounts", Value::Int(ledger.accounts.len() as i64)),
            ])
            .to_json();
            ToolResult::ok(&call.call_id, text, "").with_data(data)
        }
        "positions" => positions(call, ledger, today),
        other => ToolResult::refused(&call.call_id, format!("finance has no tool named `{other}`")),
    }
}

fn positions(call: &ServiceCall, ledger: &Ledger, today: Day) -> ToolResult {
    let open: Vec<_> = ledger.accounts.iter().filter(|a| !a.closed).collect();
    let mut rows = Vec::new();
    let mut bytes = 0;
    for account in &open {
        let row = json::obj(vec![
            ("name", json::s(&account.name)),
            ("kind", json::s(account.kind.as_str())),
            ("currency", json::s(account.currency.code)),
            ("balance", json::s(format_money(ledger.balance_on(account.id, today), account.currency))),
            ("in_net_worth", Value::Bool(!account.off_budget)),
        ]);
        bytes += row.to_json().len() + 1;
        if bytes + 128 > MAX_DATA_BYTES {
            break;
        }
        rows.push(row);
    }
    let data = json::obj(vec![
        ("total", Value::Int(open.len() as i64)),
        ("truncated", Value::Bool(rows.len() < open.len())),
        ("accounts", Value::Arr(rows)),
    ])
    .to_json();
    ToolResult::ok(&call.call_id, data.clone(), "").with_data(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(tool: &str, args: &str) -> ServiceCall {
        ServiceCall {
            call_id: "c1".to_string(),
            tool: tool.to_string(),
            args: args.to_string(),
            caller: None,
            origin: makepad_ai_services::CallOrigin::Conversation,
        }
    }

    #[test]
    fn the_manifest_declares_read_tools_only() {
        let m = manifest();
        m.validate().unwrap();
        assert_eq!(m.id, "finance");
        let tools: Vec<_> = m.tools.iter().map(|t| (t.name.as_str(), t.risk)).collect();
        assert_eq!(tools, [("state", Risk::Read), ("positions", Risk::Read)]);
    }

    #[test]
    fn positions_list_accounts_and_bad_calls_are_refused() {
        let today = makepad_civil_time::from_ymd(2026, 9, 9);
        let ledger = crate::seed::generate(1, today);
        let listed = answer(&call("positions", "{}"), &ledger, today, || unreachable!());
        assert!(listed.outcome.is_ok());
        let data = json::parse(listed.data.as_bytes()).unwrap();
        let rows = data.get("accounts").and_then(Value::as_arr).unwrap();
        assert!(!rows.is_empty() && rows.len() <= ledger.accounts.len());
        let state = answer(&call("state", "{}"), &ledger, today, || "Overview".into());
        assert_eq!(state.text, "Overview");
        for (tool, args) in [("delete_everything", "{}"), ("state", r#"{"x":1}"#), ("positions", "[]")] {
            assert!(!answer(&call(tool, args), &ledger, today, || unreachable!()).outcome.is_ok(), "{tool} {args}");
        }
    }
}
