//! The Agent VM as the desktop assistant sees it: whether a VM runs, how it
//! is isolated and what waits in the diff gate, plus the window's own start,
//! stop, apply and discard buttons. Terminal output, file names and paths are
//! never part of an answer: the guest's text is untrusted.

use crate::controller::Phase;
use makepad_ai_services::wire::{Risk, ServiceCall, ServiceManifest, ToolDef, ToolResult};
use makepad_strict_json::{self as json, Value};

/// What the window knows when a call arrives.
#[derive(Clone, Debug)]
pub struct Facts {
    pub phase: Phase,
    /// `[READY]`, `[STOPPED]`, the isolation of a running guest, ...
    pub badge: String,
    pub resources: String,
    pub allowed_hosts: usize,
    /// (added, modified, deleted) of the last refreshed diff.
    pub diff: Option<(usize, usize, usize)>,
}

/// The button a confirmed call presses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Start,
    Stop,
    RefreshDiff,
    ApplyDiff,
    Discard,
}

pub fn manifest() -> ServiceManifest {
    let none = r#"{"type":"object","properties":{}}"#;
    let tool = |name: &str, description: &str, risk| ToolDef::new(name, description, none, risk);
    ServiceManifest::new("agent_vm", "Agent VM", "A coding agent in a hardware-isolated micro-VM with a firewall and a diff gate.")
        .with_tool(tool("state", "Whether the VM runs and how it is isolated.", Risk::Read))
        .with_tool(tool("vm_status", "The VM's resources, allowed hosts and the changes waiting in the diff gate.", Risk::Read))
        .with_tool(tool("refresh_diff", "Compare the sandbox with the workspace again.", Risk::Act))
        .with_tool(tool("start_vm", "Start the VM with the agent and workspace chosen in the window.", Risk::Request))
        .with_tool(tool("stop_vm", "Stop the running VM; the agent's work in progress ends.", Risk::Destructive))
        .with_tool(tool("apply_diff", "Write the changes of the last diff into the workspace.", Risk::Destructive))
        .with_tool(tool("discard_changes", "Throw away the changes waiting in the sandbox.", Risk::Destructive))
}

/// The line the assistant sees beside the window.
pub fn context_line(facts: &Facts) -> String {
    match facts.diff {
        Some((added, modified, deleted)) => {
            format!("Agent VM {}: {added} added, {modified} modified, {deleted} deleted waiting", facts.badge)
        }
        None => format!("Agent VM {}", facts.badge),
    }
}

/// The answer to `call`, and the button it presses.
pub fn answer(call: &ServiceCall, facts: &Facts) -> (ToolResult, Option<Action>) {
    let id = call.call_id.as_str();
    let data = |value: Value| {
        let text = value.to_json();
        (ToolResult::ok(id, text.clone(), "").with_data(text), None)
    };
    let act = |action, note: &str| (ToolResult::ok(id, note, ""), Some(action));
    let refused = |why: &str| (ToolResult::refused(id, why), None);
    let running = matches!(facts.phase, Phase::Starting | Phase::Running);
    let changes = facts.diff.is_some_and(|(a, m, d)| a + m + d > 0);
    match call.tool.as_str() {
        "state" => data(json::obj(vec![
            ("badge", json::s(facts.badge.clone())),
            ("running", Value::Bool(facts.phase == Phase::Running)),
        ])),
        "vm_status" => {
            let diff = facts.diff.map_or(Value::Null, |(a, m, d)| {
                json::obj(vec![("added", Value::Int(a as i64)), ("modified", Value::Int(m as i64)), ("deleted", Value::Int(d as i64))])
            });
            data(json::obj(vec![
                ("badge", json::s(facts.badge.clone())),
                ("resources", json::s(facts.resources.clone())),
                ("allowed_hosts", Value::Int(facts.allowed_hosts as i64)),
                ("waiting_changes", diff),
            ]))
        }
        "refresh_diff" => act(Action::RefreshDiff, "comparing the sandbox"),
        "start_vm" if running => refused("the VM is already running"),
        "start_vm" => act(Action::Start, "starting the VM; ask for state to see how it went"),
        "stop_vm" if !running => refused("no VM is running"),
        "stop_vm" => act(Action::Stop, "stopping the VM"),
        "apply_diff" if !changes => refused("there is no refreshed diff with changes to apply"),
        "apply_diff" => act(Action::ApplyDiff, "applying the changes"),
        "discard_changes" => act(Action::Discard, "discarding the changes"),
        other => (ToolResult::unavailable(id, format!("agent_vm has no tool called {other}")), None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(tool: &str) -> ServiceCall {
        ServiceCall { call_id: "c1".into(), tool: tool.into(), args: "{}".into(), caller: None, origin: makepad_ai_services::CallOrigin::Conversation }
    }

    #[test]
    fn manifest_guards_stop_apply_and_discard() {
        let manifest = manifest();
        manifest.validate().unwrap();
        assert_eq!(manifest.tool("state").unwrap().risk, Risk::Read);
        for name in ["stop_vm", "apply_diff", "discard_changes"] {
            assert_eq!(manifest.tool(name).unwrap().risk, Risk::Destructive);
        }
        assert_eq!(manifest.tool("start_vm").unwrap().risk, Risk::Request);
    }

    #[test]
    fn controls_follow_the_phase() {
        let mut facts = Facts { phase: Phase::Ready, badge: "[READY]".into(), resources: String::new(), allowed_hosts: 1, diff: None };
        assert_eq!(answer(&call("stop_vm"), &facts).1, None);
        assert_eq!(answer(&call("apply_diff"), &facts).1, None);
        assert_eq!(answer(&call("start_vm"), &facts).1, Some(Action::Start));
        facts.phase = Phase::Running;
        facts.diff = Some((1, 0, 0));
        assert_eq!(answer(&call("start_vm"), &facts).1, None);
        assert_eq!(answer(&call("stop_vm"), &facts).1, Some(Action::Stop));
        assert_eq!(answer(&call("apply_diff"), &facts).1, Some(Action::ApplyDiff));
        assert!(context_line(&facts).contains("1 added"));
    }
}
