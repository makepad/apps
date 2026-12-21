//! Native DevHub commands. The session worker owns the control connection for
//! one invocation. A lane names a checkout on the master, never an msh path.

use super::{literal_words, Reply};
use makepad_devhub_client::{ask, proto};
use makepad_msh_core::{Block, CancelToken, MshValue, SplashFrontEnd};
use makepad_remote::app as remote;
use makepad_strict_json::{self as json, obj, s, Value};
use std::{sync::Arc, time::Duration};

const HELP: &str = "\
devhub nodes | ls [host]
devhub test <lane> <pkg> [--live] [test flags]
devhub check <lane> <pkg> [--cost small|medium|large] [--needs k=v,...]
devhub live start <app> --lane <lane> [--cost size] [--needs k=v,...] [-- args...]
devhub live list [--all] | get <id> | look|act|wait|sync|stop <id> ... --lane <lane>
devhub live act <id> click|move|mouse|drag|scroll|key|type|text|ui|resize|close|quit|tweak|status|windows|tools|log|stacks|grab|gseq|gq ... --lane <lane>
Use devhub live look <id> --lane <lane> for an inline frame. The master saves grab, gseq and gq captures.
devhub job list [--all] | wait <id...> [--any] | result <id> [--tail] | cancel|release <id...>
devhub job submit --lane <lane> [--cost size] -- makepad check|test <pkg> [flags]
devhub land rc-<lane> [apps=rc-<lane>] | status [all|branch] | wait <id|branch> | rule | paused
The master uses its own lane worktree. DEVHUB_LANE supplies a missing --lane.
Interrupting a wait leaves submitted work on the master.\n";

type Ask<'a> = dyn FnMut(Option<&str>, &str, &str) -> Result<Vec<String>, String> + 'a;

struct Hub<'a> {
    ask: &'a mut Ask<'a>,
    agent: &'a str,
    lane: Option<&'a str>,
    cancel: &'a CancelToken,
}

pub fn run(source: &str, cancel: &CancelToken, engine: Option<&dyn SplashFrontEnd>) -> Option<Arc<Block>> {
    let head = source.trim_start().split(|c: char| c.is_whitespace() || "|;&<>".contains(c)).next()?;
    if head != "devhub" { return None; }
    let agent = std::env::var_os("DEVHUB_AGENT").unwrap_or_else(|| "msh".into());
    let lane = std::env::var("DEVHUB_LANE").ok();
    // Connect lazily. Help and malformed commands work with no master.
    let mut link = None;
    let mut call = |target: Option<&str>, service: &str, line: &str| {
        if link.is_none() { link = Some(ask::control()?); }
        let client = link.as_ref().unwrap();
        if target.is_none() && !ask::has(client, service) {
            return Err(format!("the master does not offer the {service} service"));
        }
        ask::ask_cancel(client, target, service, line, &|| cancel.cancelled())
    };
    let mut hub = Hub { ask: &mut call, agent: agent.to_str().unwrap_or_default(), lane: lane.as_deref(), cancel };
    Some(hub.submit(source, engine))
}

fn output(text: impl Into<String>) -> Reply {
    let text: String = text.into();
    Reply::value(MshValue::text(text))
}

fn field<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

fn list(value: &Value) -> Result<&[Value], String> {
    value.as_arr().ok_or_else(|| "expected a list from the master".into())
}

fn lines(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_arr).unwrap_or_default().iter()
        .filter_map(Value::as_str).map(|line| format!("{line}\n")).collect()
}

fn strings(words: &[&str]) -> Value {
    Value::Arr(words.iter().map(|w| s(*w)).collect())
}

fn numbered(id: &str, prefix: char) -> bool {
    id.strip_prefix(prefix).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

impl Hub<'_> {
    fn submit(&mut self, source: &str, engine: Option<&dyn SplashFrontEnd>) -> Arc<Block> {
        let result = literal_words(source, engine).and_then(|words| {
            if words.iter().any(|w| w.contains(['\n', '\r', '\0'])) {
                return Err("a command argument must be a single line".into());
            }
            let words: Vec<_> = words.iter().skip(1).map(String::as_str).collect();
            match words.as_slice() {
                [] | ["help" | "--help" | "-h"] => Ok(output(HELP)),
                ["nodes"] => self.nodes(),
                ["ls", rest @ ..] if rest.len() <= 1 => self.ls(rest.first().copied()),
                ["test", lane, pkg, ..] if proto::valid_name(lane) && proto::valid_package(pkg) => self.checkout(&words),
                ["check", pkg, flags @ ..] if flags.first().is_none_or(|f| f.starts_with('-')) => {
                    self.start(Launch::Check, pkg, None, flags)
                }
                ["check", lane, pkg, flags @ ..] => self.start(Launch::Check, pkg, Some(lane), flags),
                ["live", rest @ ..] => self.live(rest),
                ["job", rest @ ..] => self.job(rest),
                ["land", rest @ ..] => self.land(rest),
                _ => Err(HELP.into()),
            }
        });
        Reply::block("devhub", self.cancel, result)
    }

    fn request(&mut self, target: Option<&str>, service: &str, line: &str) -> Result<Vec<Value>, String> {
        if self.cancel.cancelled() { return Err("interrupted".into()); }
        let result = (self.ask)(target, service, line);
        if self.cancel.cancelled() {
            return Err("stopped waiting. Work already accepted by the master continues.".into());
        }
        result?.into_iter().map(|line| {
            let v = json::parse_depth(line.as_bytes(), 16).map_err(|why| format!("{service}: invalid reply ({why})"))?;
            // A down host has a diagnostic of its own. Other hosts can still answer.
            if !(service == "hosts" && v.get("host").is_some()) {
                if let Some(err) = v.get("err") {
                    return Err(err.as_str().unwrap_or("invalid master error").to_owned());
                }
            }
            Ok(v)
        }).collect()
    }

    fn one(&mut self, service: &str, line: &str) -> Result<Value, String> {
        let mut rows = self.request(None, service, line)?;
        if rows.len() != 1 { return Err(format!("{service}: expected one reply, received {}", rows.len())); }
        Ok(rows.pop().unwrap())
    }

    fn agent(&self) -> Result<Value, String> {
        if !proto::valid_name(self.agent) { return Err("invalid DEVHUB_AGENT name".into()); }
        Ok(s(self.agent))
    }

    /// The canonical test and hand-in both need the master's checkout and gates.
    fn checkout(&mut self, args: &[&str]) -> Result<Reply, String> {
        let req = obj(vec![("agent", self.agent()?), ("args", strings(args))]);
        let v = self.one("checkout", &req.to_json())?;
        let status = v.get("exit").and_then(Value::as_i64).and_then(|n| i32::try_from(n).ok())
            .ok_or("checkout: missing exit code")?;
        let text = v.get("output").and_then(Value::as_str).ok_or("checkout: missing output")?;
        Ok(Reply { status, ..output(text) })
    }

    fn nodes(&mut self) -> Result<Reply, String> {
        let mut text = String::new();
        for row in self.request(None, "nodes", "nodes master")? {
            let get = |key| field(&row, key);
            if !get("master").is_empty() {
                text += &format!("{}  master  {}\n", get("master"), get("hub"));
                for key in ["network", "unsupervised"] {
                    if !get(key).is_empty() { text += &format!("  {}\n", get(key)); }
                }
            } else if !get("node").is_empty() {
                let count = |key| row.get(key).and_then(Value::as_u64).unwrap_or(0);
                text += &format!("{}  {}  {}  {}  {} leases, {} waiting\n", get("node"), get("role"),
                    get("state"), get("caps_line"), count("leases"), count("waiting"));
            } else {
                return Err("nodes: missing node name".into());
            }
        }
        if text.is_empty() { return Err("nodes: no master reply".into()); }
        Ok(output(text))
    }

    fn ls(&mut self, only: Option<&str>) -> Result<Reply, String> {
        if only.is_some_and(|name| !proto::valid_name(name)) { return Err("invalid host name".into()); }
        let mut text = String::new();
        let master = self.request(None, "ps", "ps")?;
        let name = master.first().map(|v| field(v, "machine")).filter(|m| !m.is_empty()).ok_or("ps: no machine")?;
        if only.is_none_or(|host| name == host) {
            text += &processes(name, &master)?;
            if only.is_some() { return Ok(output(text)); }
        }
        for host in self.request(None, "hosts", "hosts")? {
            let name = field(&host, "host");
            if field(&host, "via") != "fleet" || only.is_some_and(|h| name != h) { continue; }
            if !proto::valid_name(name) { return Err("hosts: invalid fleet name".into()); }
            match self.request(Some(name), "ps", "ps").and_then(|rows| processes(name, &rows)) {
                Ok(list) => text += &list,
                Err(why) if only.is_some() || self.cancel.cancelled() => return Err(why),
                Err(why) => text += &format!("{name}  unavailable: {why}\n"),
            }
        }
        if text.is_empty() { return Err(format!("unknown fleet host {}", only.unwrap_or(""))); }
        Ok(output(text))
    }

    fn lane(&self, explicit: Option<&str>) -> Result<String, String> {
        let lane = explicit.or(self.lane).filter(|name| proto::valid_name(name))
            .ok_or("name a master worktree with --lane <lane> or DEVHUB_LANE")?;
        Ok(proto::lane_name(lane))
    }

    fn worktree(&mut self, lane: &str) -> Result<String, String> {
        let lanes = self.one("lane", "lane list")?;
        let mut found = list(&lanes)?.iter().filter(|row| field(row, "name") == lane);
        let row = found.next().ok_or_else(|| format!("no active checkout for lane {lane} on the master"))?;
        let path = field(row, "path");
        // A POSIX master's path stays absolute on a Windows client too.
        if found.next().is_some() || !(path.starts_with('/') || std::path::Path::new(path).is_absolute()) {
            return Err(format!("the master did not identify a unique checkout for lane {lane}"));
        }
        Ok(path.to_owned())
    }

    fn start<'a>(&mut self, mode: Launch, pkg: &str, mut lane: Option<&'a str>, flags: &[&'a str]) -> Result<Reply, String> {
        if !proto::valid_package(pkg) { return Err("invalid package name".into()); }
        let mut needs = std::collections::BTreeMap::new();
        let mut node = None;
        let mut cost = None;
        let mut priority = None;
        let mut args = Vec::new();
        let mut flags = flags.iter().copied();
        while let Some(flag) = flags.next() {
            let mut value = || flags.next().filter(|v| !v.is_empty() && !v.starts_with('-'))
                .ok_or_else(|| format!("{flag} needs a value"));
            match flag {
                "--lane" if lane.is_none() => lane = Some(value()?),
                "--cost" if cost.is_none() => {
                    let c = value()?;
                    if !matches!(c, "small" | "medium" | "large") { return Err("--cost is small, medium or large".into()); }
                    cost = Some(c);
                }
                "--priority" if priority.is_none() => {
                    let p = value()?;
                    if !matches!(p, "interactive" | "background") { return Err("invalid --priority".into()); }
                    priority = Some(p);
                }
                "--needs" => for pair in value()?.split(',') {
                    let (key, val) = pair.split_once('=').filter(|(k, v)| !k.is_empty() && !v.is_empty() &&
                        !k.contains(char::is_whitespace) && !v.contains(char::is_whitespace)).ok_or("--needs takes k=v,...")?;
                    if needs.insert(key, val).is_some_and(|was| was != val) {
                        return Err(format!("--needs {key} takes one value"));
                    }
                },
                "--node" if node.is_none() => {
                    let name = value()?;
                    if !proto::valid_name(name) { return Err("invalid node name".into()); }
                    node = Some(name);
                }
                "--lib" | "--no-default-features" | "--all-features" if mode != Launch::Live => args.push(flag),
                "--all-targets" if mode == Launch::Check => args.push(flag),
                "--features" if mode != Launch::Live => args.extend([flag, value()?]),
                "--bin" if mode != Launch::Check => args.extend([flag, value()?]),
                "--test" if mode == Launch::Test => args.extend([flag, value()?]),
                "--" if mode != Launch::Check => {
                    args.push("--");
                    args.extend(flags);
                    break;
                }
                _ => return Err(format!("unsupported or repeated option {flag}")),
            }
        }
        let lane = self.lane(lane)?;
        let needs = needs.into_iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(",");
        let mut fields = vec![
            ("agent", self.agent()?), ("lane", s(&lane)), ("cost", s(cost.unwrap_or_default())),
            ("needs", s(needs)), ("node", s(node.unwrap_or_default())),
            ("priority", s(priority.unwrap_or(if mode == Launch::Live { "interactive" } else { "background" }))),
        ];
        let checkout = self.worktree(&lane)?;
        if mode == Launch::Live {
            fields.extend([("app", s(pkg)), ("repo_dir", s(checkout)), ("test_args", strings(&args))]);
            let v = self.one("live", &format!("live start {}", obj(fields).to_json()))?;
            return live_status(&v, false);
        }
        let mut cmd = vec!["makepad", if mode == Launch::Check { "check" } else { "test" }, pkg];
        if mode == Launch::Test { cmd.extend(["--profile", "release-checks"]); }
        cmd.extend(args);
        fields.extend([
            ("kind", s(if mode == Launch::Check { "build" } else { "test" })),
            ("cmd", strings(&cmd)), ("lane_from", s("msh")),
        ]);
        let req = obj(vec![
            ("request_id", s(proto::request_id())), ("tree", s(checkout)), ("jobs", Value::Arr(vec![obj(fields)])),
        ]);
        let v = self.one("job", &format!("job submit {}", req.to_json()))?;
        let id = v.get("jobs").and_then(Value::as_arr).and_then(|ids| ids.first())
            .and_then(Value::as_str).filter(|id| numbered(id, 'J')).ok_or("job submit: missing queued id")?;
        Ok(output(format!("{}{id} queued for {lane} at {}\ndevhub job wait {id}\n", lines(&v, "notes"), field(&v, "rev"))))
    }

    fn live(&mut self, args: &[&str]) -> Result<Reply, String> {
        let (verb, id, rest) = match args {
            ["start", app, flags @ ..] => return self.start(Launch::Live, app, None, flags),
            [] | ["list" | "ls"] | ["list" | "ls", "--all"] => {
                let v = self.one("live", if args.contains(&"--all") { "live list all" } else { "live list" })?;
                let mut text = String::new();
                for row in list(&v)? { text += &live_summary(row)?; }
                return Ok(output(if text.is_empty() { "no live sessions\n".into() } else { text }));
            }
            [id] | ["get", id] if numbered(id, 'W') => return live_status(&self.one("live", &format!("live get {id}"))?, false),
            [verb, id, rest @ ..] if numbered(id, 'W') => (*verb, *id, rest),
            _ => return Err(HELP.into()),
        };
        let mut rest = rest.to_vec();
        let explicit = if let Some(i) = rest.iter().position(|w| *w == "--lane") {
            let lane = *rest.get(i + 1).ok_or("--lane needs a name")?;
            rest.drain(i..=i + 1);
            if rest.contains(&"--lane") { return Err("--lane takes one name".into()); }
            Some(lane)
        } else { None };
        let lane = self.lane(explicit)?;
        let verb = if verb == "stop" { "release" } else { verb };
        match (verb, rest.as_slice()) {
            ("sync" | "again" | "release", []) | ("look", []) => {}
            ("look", [secs]) if seconds(secs) => {}
            ("wait", ["patched" | "verdict" | "settled" | "frame", tail @ ..])
                if tail.is_empty() || tail.len() == 1 && seconds(tail[0]) => {}
            ("act", args) => return self.act(&lane, id, args),
            _ => return Err("unsupported live operation or invalid arguments".into()),
        }
        if verb == "look" { rest.push("--image"); }
        let line = format!("live --as {lane} {verb} {id} {}", rest.join(" "));
        let v = self.one("live", line.trim_end())?;
        match verb {
            "look" => {
                if let Some(data) = v.get("png") {
                    let encoded = data.as_str().ok_or("live look: missing image data")?;
                    let bytes = makepad_base64::base64_decode(encoded.as_bytes()).map_err(|_| "live look: invalid image data")?;
                    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") { return Err("live look: expected a PNG".into()); }
                    let mut reply = Reply::value(makepad_msh_core::image(None, bytes.into())?);
                    for line in lines(&v, "lines").lines().filter(|l| l.starts_with("STALE:") || l.starts_with("unverified:")) {
                        reply.note.push_str(line);
                        reply.note.push('\n');
                    }
                    return Ok(reply);
                }
                // A master predating inline frames returns its own path.
                let path = field(&v, "path");
                if path.is_empty() { return Err("live look: no frame path".into()); }
                Ok(output(format!("{}frame on the master: {path}\n", lines(&v, "lines"))))
            }
            "sync" if v.get("queued").is_some() => {
                let n = v.get("queued").and_then(Value::as_u64).ok_or("live sync: missing file count")?;
                Ok(output(format!("{id} queued {n} file(s)\n")))
            }
            _ => {
                let verdict = verb == "wait" && rest.first() == Some(&"verdict") ||
                    matches!(verb, "sync" | "again") && v.get("test").and_then(Value::as_bool) == Some(true);
                live_status(&v, verdict)
            }
        }
    }

    fn act(&mut self, lane: &str, id: &str, args: &[&str]) -> Result<Reply, String> {
        let mut argv: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        match args {
            ["state", ..] => argv[0] = "status".into(),
            ["type", text] if !text.contains('=') => argv = vec!["text".into(), format!("t={text}")],
            ["type", ..] => argv[0] = "text".into(),
            ["scroll", ..] => {
                argv[0] = "mouse".into();
                argv.push("k=scroll".into());
            }
            ["status" | "windows" | "tools" | "log" | "stacks" | "click" |
                "move" | "mouse" | "drag" | "key" | "text" | "ui" | "resize" | "close" | "quit" | "tweak" |
                "grab" | "gseq" | "gq", ..] => {}
            [verb, ..] => return Err(format!("live act: unsupported action {verb}")),
            [] => return Err("live act needs an action".into()),
        }
        // A JSON request reserves 'cmd' for its verb. The remote encoder
        // gives the Command-key modifier its alternative spelling, 'logo'.
        let capture = remote::client_side(&argv);
        let body = if capture {
            if argv.iter().any(|a| a.contains(char::is_whitespace)) {
                return Err("live act: capture options must be single words".into());
            }
            argv.join(" ")
        } else if matches!(argv[0].as_str(), "key" | "mouse" | "click" | "drag" | "move" | "ui" | "text")
            && argv.iter().any(|a| a.trim_start_matches("--").starts_with("cmd=")) {
            let (words, kv) = remote::split_args(&argv);
            remote::request_line(&words, &kv)
        } else {
            remote::typed_line(&argv)
        };
        let reply = self.one("live", &format!("live --as {lane} act {id} {body}"))?;
        let rows = reply.get("lines").and_then(Value::as_arr).ok_or("live act: missing output")?;
        let mut text = String::new();
        if capture { text.push_str("Capture on the master\n"); }
        for row in rows {
            let line = row.as_str().ok_or("live act: invalid output")?;
            // The master relays the cmd service's error records in its lines.
            if line.starts_with("{\"err\":") {
                let record = json::parse(line.as_bytes()).map_err(|_| "live act: invalid error record")?;
                return Err(record.get("err").and_then(Value::as_str).unwrap_or("live act: invalid error record").into());
            }
            text.push_str(line);
            text.push('\n');
        }
        Ok(output(text))
    }

    fn job(&mut self, args: &[&str]) -> Result<Reply, String> {
        match args {
            ["submit", rest @ ..] => {
                let Some(split) = rest.iter().position(|w| *w == "--") else { return Err(HELP.into()); };
                let ["makepad", verb @ ("check" | "test"), pkg, flags @ ..] = &rest[split + 1..] else {
                    return Err("job submit accepts makepad check or makepad test".into());
                };
                let mode = if *verb == "check" { Launch::Check } else { Launch::Test };
                self.start(mode, pkg, None, &[&rest[..split], flags].concat())
            }
            [] | ["list"] | ["list", "--all"] => {
                let v = self.one("job", if args.contains(&"--all") { "job list all" } else { "job list" })?;
                let mut text = String::new();
                for job in list(&v)? { text += &job_summary(job)?; }
                Ok(output(if text.is_empty() { "no jobs\n".into() } else { text }))
            }
            ["result", id, tail @ ..] if matches!(tail, [] | ["--tail"]) && numbered(id, 'L') => {
                let v = self.one("job", &format!("job lease-log {id}"))?;
                let mut text = log(&v, !tail.is_empty());
                text += &format!("log on the master: {}\n", field(&v, "path"));
                Ok(Reply { status: 1, ..output(text) })
            }
            ["result", id, tail @ ..] if matches!(tail, [] | ["--tail"]) && numbered(id, 'J') => {
                let v = self.one("job", &format!("job get {id}"))?;
                let [job] = list(&v)? else { return Err(format!("job result: no reply for {id}")); };
                if field(job, "id") != *id { return Err(format!("job result: wrong job for {id}")); }
                let text = job_summary(job)? + &log(job, !tail.is_empty());
                Ok(Reply { status: i32::from(field(job, "state") != "ok"), ..output(text) })
            }
            ["wait", rest @ ..] => {
                let any = rest.contains(&"--any");
                let ids: Vec<_> = rest.iter().copied().filter(|id| *id != "--any").collect();
                if ids.is_empty() || !ids.iter().all(|id| numbered(id, 'J')) { return Err("expected job id(s)".into()); }
                let names = ids.join(" ");
                self.one("job", &format!("job waiting {names}"))?;
                let line = format!("job wait {}{names}", if any { "--any " } else { "" });
                loop {
                    // The master waits on the job store and may wake on a nonterminal change.
                    let v = self.one("job", &line)?;
                    let jobs = list(&v)?;
                    if jobs.len() != ids.len() || jobs.iter().zip(&ids).any(|(j, id)| field(j, "id") != *id) {
                        return Err("job wait: reply does not match the requested jobs".into());
                    }
                    let mut text = String::new();
                    let mut done = 0;
                    let mut status = 0;
                    for job in jobs {
                        let head = job_summary(job)?;
                        let state = field(job, "state");
                        if matches!(state, "queued" | "leasing" | "running" | "paused") { continue; }
                        if !matches!(state, "ok" | "failed" | "panicked" | "cancelled" | "skipped" | "lost" | "jit-error") {
                            return Err(format!("job wait: unknown state {state}"));
                        }
                        done += 1;
                        status |= i32::from(state != "ok");
                        text += &head;
                        text += &log(job, false);
                    }
                    if done == ids.len() || any && done > 0 { return Ok(Reply { status, ..output(text) }); }
                }
            }
            [verb @ ("cancel" | "release"), ids @ ..] if !ids.is_empty() && ids.iter().all(|id| numbered(id, 'J')) => {
                let v = self.one("job", &format!("job {verb} {}", ids.join(" ")))?;
                let mut text = String::new();
                for job in list(&v)? { text += &job_summary(job)?; }
                if text.is_empty() { return Err(format!("job {verb}: missing acknowledgement")); }
                Ok(output(text))
            }
            _ => Err(HELP.into()),
        }
    }

    fn land(&mut self, args: &[&str]) -> Result<Reply, String> {
        match args {
            [] | ["status"] | ["status", _] => {
                let line = match args {
                    ["status", target] if atom(target) => format!("status {target}"),
                    ["status", _] => return Err("expected a landing branch or all".into()),
                    _ => "status".into(),
                };
                let rows = self.request(None, "land", &line)?;
                let mut text = String::new();
                for row in rows { text += &landing(&row)?; }
                Ok(output(if text.is_empty() { "nothing queued\n".into() } else { text }))
            }
            ["wait", target] if atom(target) => {
                let mut line = format!("wait {target}");
                loop {
                    let v = self.one("land", &line)?;
                    let text = landing(&v)?;
                    match field(&v, "state") {
                        "landed" => return Ok(output(text)),
                        "failed" | "conflict" => return Ok(Reply { status: 1, ..output(text) }),
                        "queued" | "checking" | "waiting" => {}
                        _ => return Err("land wait: unknown state".into()),
                    }
                    // A second submission of the branch cannot redirect this wait.
                    line = format!("wait {} change", number(&v, "id"));
                }
            }
            ["paused"] => {
                let v = self.one("land", "paused")?;
                let why = v.get("paused").and_then(Value::as_str).ok_or("land: missing pause status")?;
                Ok(output(if why.is_empty() { "landing runs\n".into() } else { format!("landing paused: {why}\n") }))
            }
            ["rule"] => {
                let v = self.one("land", "rule")?;
                let rule = v.get("rule").and_then(Value::as_str).ok_or("land: missing rule status")?;
                Ok(output(format!("land rule {rule} {}\n", field(&v, "why"))))
            }
            ["rule", ..] => Err("change the landing rule at the master's terminal".into()),
            [branch, nested @ ..] if branch.strip_prefix("rc-").is_some_and(proto::valid_name) &&
                (nested.is_empty() || nested.len() == 1 && nested[0].strip_prefix("apps=") == Some(*branch)) => {
                self.checkout(&[&["land"][..], args].concat())
            }
            _ => Err("land rc-<lane> [apps=rc-<lane>] or land status|wait|paused|rule".into()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Launch { Check, Test, Live }

fn atom(s: &str) -> bool {
    !s.is_empty() && !s.starts_with('-') && !s.contains(char::is_whitespace)
}

fn seconds(s: &str) -> bool {
    s.parse::<u64>().is_ok_and(|seconds| std::time::Instant::now().checked_add(Duration::from_secs(seconds)).is_some())
}

fn number(v: &Value, key: &str) -> u64 {
    v.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn summary(row: &Value, fields: &[&str]) -> String {
    fields.iter().map(|key| field(row, key)).filter(|v| !v.is_empty()).collect::<Vec<_>>().join("  ") + "\n"
}

fn processes(name: &str, rows: &[Value]) -> Result<String, String> {
    let Some((machine, runs)) = rows.split_first() else { return Err(format!("{name}: no process list")); };
    if field(machine, "machine").is_empty() { return Err(format!("{name}: expected a machine record")); }
    let mut text = format!("{}  {}  {} CPUs  {}/{} MB free  {} JITs\n", name, field(machine, "os"),
        number(machine, "cpus"), number(machine, "mem_avail_mb"), number(machine, "mem_total_mb"), number(machine, "jits"));
    for run in runs {
        text += &format!("  {}  {}", number(run, "pid"), summary(run, &["app", "state", "lease", "session"]));
    }
    Ok(text)
}

fn job_summary(job: &Value) -> Result<String, String> {
    let id = field(job, "id");
    if !numbered(id, 'J') || field(job, "state").is_empty() { return Err("invalid job reply".into()); }
    if field(job, "state") == "unknown" { return Err(format!("no job {id}")); }
    Ok(summary(job, &["id", "state", "kind", "lane", "node", "lease", "note"]))
}

fn log(job: &Value, tail: bool) -> String {
    let mut text = lines(job, "errors");
    if tail || text.is_empty() { text += &lines(job, "tail"); }
    text
}

fn landing(v: &Value) -> Result<String, String> {
    let id = number(v, "id");
    if id == 0 || field(v, "state").is_empty() { return Err("invalid hand-in reply".into()); }
    Ok(format!("#{id}  {}{}", summary(v, &["branch", "cbranch", "state", "landed", "held", "job"]), lines(v, "detail")))
}

fn live_summary(v: &Value) -> Result<String, String> {
    if !numbered(field(v, "id"), 'W') || field(v, "state").is_empty() { return Err("invalid live reply".into()); }
    Ok(summary(v, &["id", "state", "app", "lane", "node", "held", "note"]))
}

fn live_status(v: &Value, verdict: bool) -> Result<Reply, String> {
    let mut text = live_summary(v)?;
    let mut status = i32::from(verdict || matches!(field(v, "state"), "failed" | "panicked"));
    if let Some(patch) = v.get("patch").filter(|p| !p.is_null()) {
        text += &summary(patch, &["outcome", "reason"]);
        if let Some(tests) = patch.get("tests").filter(|t| !t.is_null()) {
            text += &format!("{} ran, {} failed, {} skipped\n", number(tests, "ran"), number(tests, "failed"), number(tests, "skipped"));
            text += &lines(tests, "failures");
            if verdict {
                // A stale result on a stopped session cannot answer this wait.
                let current = field(v, "state") == "running" || field(patch, "outcome") == "recovered";
                let ran = number(tests, "ran") > 0 || number(tests, "skipped") > 0;
                let passed = tests.get("failed").and_then(Value::as_u64) == Some(0);
                status = i32::from(!current || !ran || !passed);
            } else if number(tests, "failed") != 0 {
                status = 1;
            }
        }
        match field(patch, "outcome") {
            "jit_error" => status = 3,
            "none" | "failed" | "compile_error" | "refused" => status = 2,
            _ => {}
        }
        if status != 0 { text += field(patch, "output"); }
    }
    if !field(v, "held").is_empty() { status = 1; }
    if number(v, "unshipped") > 0 { text += "Saved files await live sync and are absent from this verdict.\n"; }
    Ok(Reply { status, ..output(text) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invoke(source: &str, ask: &mut impl FnMut(Option<&str>, &str, &str) -> Result<Vec<String>, String>) -> Arc<Block> {
        Hub { ask, agent: "msh", lane: None, cancel: &CancelToken::new() }.submit(source, None)
    }

    fn text(block: &Block) -> String {
        block.value().unwrap().scalar_text().unwrap()
    }

    #[test]
    fn nodes_and_processes_use_master_then_routed_fleet_services() {
        let nodes = invoke("devhub nodes", &mut |target, service, line| {
            assert_eq!((target, service, line), (None, "nodes", "nodes master"));
            Ok(vec![r#"{"master":"control","hub":"ready"}"#.into(),
                r#"{"node":"worker","role":"test","caps_line":"linux","state":"up","leases":1,"waiting":2}"#.into()])
        });
        assert_eq!(nodes.status, 0);
        assert!(text(&nodes).contains("1 leases, 2 waiting"));
        let ls = invoke("devhub ls", &mut |target, service, line| {
            assert_eq!(service, line);
            Ok(match (target, service) {
                (None, "ps") => vec![r#"{"machine":"control","os":"linux"}"#.into()],
                (None, "hosts") => vec![r#"{"host":"worker","via":"fleet"}"#.into(),
                    r#"{"host":"skipped","via":"ssh"}"#.into()],
                (Some("worker"), "ps") => vec![r#"{"machine":"worker","os":"makepados","jits":1}"#.into(),
                    r#"{"pid":7,"app":"demo","state":"running"}"#.into()],
                _ => panic!("unexpected route"),
            })
        });
        assert_eq!(ls.status, 0);
        assert!(text(&ls).contains("control") && text(&ls).contains("7  demo  running"));
    }

    #[test]
    fn canonical_checkout_commands_preserve_argv_and_exit_code() {
        let test = invoke("devhub test lane demo --live --lib --cost small -- 'two words'", &mut |target, service, line| {
            assert_eq!((target, service), (None, "checkout"));
            let body = json::parse(line.as_bytes()).unwrap();
            assert_eq!(field(&body, "agent"), "msh");
            assert_eq!(body.get("args"), Some(&strings(&["test", "lane", "demo", "--live", "--lib", "--cost", "small", "--", "two words"])));
            Ok(vec![r#"{"exit":3,"output":"JIT error\n"}"#.into()])
        });
        assert_eq!((test.status, text(&test)), (3, "JIT error\n".to_string()));
        let refused = invoke("devhub land rc-lane apps=rc-lane", &mut |_, service, line| {
            assert_eq!(service, "checkout");
            let body = json::parse(line.as_bytes()).unwrap();
            assert_eq!(body.get("args"), Some(&strings(&["land", "rc-lane", "apps=rc-lane"])));
            Ok(vec![r#"{"err":"precheck refused"}"#.into()])
        });
        assert_ne!(refused.status, 0);
        assert!(refused.err.contains("precheck refused"));
    }

    #[test]
    fn jobs_and_apps_use_the_registered_checkout_and_fixed_argv() {
        for (command, live) in [
            ("devhub check lane demo --lib --cost small --needs os=linux", false),
            ("devhub check demo --lane lane --lib --cost small --needs os=linux", false),
            ("devhub job submit --lane lane --cost small --needs os=linux -- makepad check demo --lib", false),
            ("devhub live start demo --lane lane --cost small --needs os=linux -- 'two words'", true),
        ] {
            let mut found = false;
            let block = invoke(command, &mut |target, service, line| {
                assert!(target.is_none());
                if (service, line) == ("lane", "lane list") {
                    assert!(!found);
                    found = true;
                    return Ok(vec![r#"[{"name":"lane","path":"/source tree"}]"#.into()]);
                }
                assert!(found);
                let body = if live {
                    assert_eq!(service, "live");
                    json::parse(line.strip_prefix("live start ").unwrap().as_bytes()).unwrap()
                } else {
                    assert_eq!(service, "job");
                    json::parse(line.strip_prefix("job submit ").unwrap().as_bytes()).unwrap()
                };
                let request = if live {
                    assert_eq!(field(&body, "repo_dir"), "/source tree");
                    assert_eq!(body.get("test_args"), Some(&strings(&["--", "two words"])));
                    &body
                } else {
                    assert_eq!(field(&body, "tree"), "/source tree");
                    assert!(!field(&body, "request_id").is_empty());
                    let job = &list(body.get("jobs").unwrap()).unwrap()[0];
                    assert_eq!(job.get("cmd"), Some(&strings(&["makepad", "check", "demo", "--lib"])));
                    job
                };
                assert_eq!(field(request, "lane"), "lane");
                assert_eq!(field(request, "agent"), "msh");
                assert_eq!(field(request, "cost"), "small");
                assert_eq!(field(request, "needs"), "os=linux");
                Ok(vec![if live { r#"{"id":"W8","state":"starting","app":"demo"}"#.into() }
                    else { r#"{"jobs":["J9"],"rev":"work@abc"}"#.into() }])
            });
            assert_eq!(block.status, 0, "{}", block.err);
            assert!(text(&block).contains(if live { "W8" } else { "J9 queued" }));
        }
        let missing = invoke("devhub check absent demo", &mut |_, service, _| {
            assert_eq!(service, "lane");
            Ok(vec!["[]".into()])
        });
        assert_ne!(missing.status, 0);
        assert!(missing.err.contains("no active checkout"));
    }

    #[test]
    fn live_look_returns_a_local_image_and_preserves_stale_frame_warnings() {
        let png = makepad_ai_services::pictures::encode_rgba_png(2, 1, &[240, 32, 0, 255, 0, 0, 0, 0]).unwrap();
        let data = String::from_utf8(makepad_base64::base64_encode(&png, &makepad_base64::BASE64_STANDARD)).unwrap();
        let look = |data: &str| invoke("devhub live look W3 --lane lane", &mut |_, service, line| {
            assert_eq!(service, "live");
            assert_eq!(line, "live --as lane look W3 --image");
            Ok(vec![obj(vec![("png", s(data)), ("lines", strings(&["STALE: edits waiting"]))]).to_json()])
        });
        let result = look(&data);
        assert!(result.succeeded(), "{}", result.err);
        assert!(result.err.contains("STALE: edits waiting"));
        let MshValue::Artifact(desc) = result.value().unwrap() else { panic!("no frame") };
        let makepad_msh_core::ArtifactDesc::Image { bytes: Some(raw), path: None, width: 2, height: 1, format: "png" }
            = desc.as_ref() else { panic!("not the captured PNG") };
        assert_eq!(raw.as_ref(), png);
        for bad in ["?", "bm90IFBORw==", "iVBORw0KGgo="] {
            assert_ne!(look(bad).status, 0);
        }
    }

    #[test]
    fn owner_and_live_action_go_together() {
        for (command, expected, reply, shown) in [
            ("act W8 click x=3 y=9", "act W8 click x=3 y=9", r#"{"lines":["clicked"]}"#, "clicked"),
            ("act W8 scroll dy=4", "act W8 mouse dy=4 k=scroll", r#"{"lines":["ok"]}"#, "ok"),
            ("act W8 mouse k=scroll dx=2", "act W8 mouse k=scroll dx=2", r#"{"lines":["ok"]}"#, "ok"),
            ("act W8 state", "act W8 status", r#"{"lines":["ready"]}"#, "ready"),
            ("look W8 30", "look W8 30 --image", r#"{"path":"frame.png","lines":["unverified: old"]}"#, "unverified: old"),
            ("sync W8", "sync W8", r#"{"id":"W8","queued":3}"#, "3 file(s)"),
            ("stop W8", "release W8", r#"{"id":"W8","state":"released"}"#, "released"),
        ] {
            let block = invoke(&format!("devhub live {command} --lane lane"), &mut |_, service, line| {
                assert_eq!(service, "live");
                assert_eq!(line, format!("live --as lane {expected}"));
                Ok(vec![reply.into()])
            });
            assert_eq!(block.status, 0, "{}", block.err);
            assert!(text(&block).contains(shown));
        }
    }

    #[test]
    fn live_act_preserves_quoted_remote_inputs() {
        for (command, verb) in [
            ("key 't=two words' cmd=1", "key"),
            ("type 'two words'", "text"),
            ("text 't=two words'", "text"),
            ("ui type 'q=Save as' 't=two words'", "ui"),
        ] {
            let block = invoke(&format!("devhub live act W8 {command} --lane lane"), &mut |target, service, line| {
                assert_eq!((target, service), (None, "live"));
                let req = makepad_remote::Req::parse(line.strip_prefix("live --as lane act W8 ").unwrap());
                assert_eq!(req.cmd, verb);
                assert_eq!(req.get("t"), Some("two words"));
                if verb == "ui" {
                    assert_eq!(req.pos, ["type"]);
                    assert_eq!(req.get("q"), Some("Save as"));
                } else {
                    assert!(req.pos.is_empty());
                }
                if verb == "key" { assert_eq!(req.get("logo"), Some("1")); }
                Ok(vec![r#"{"lines":["ok"]}"#.into()])
            });
            assert!(block.succeeded(), "{}", block.err);
        }
    }

    #[test]
    fn live_act_keeps_finite_captures_and_surfaces_remote_errors() {
        for action in ["grab", "gseq n=2", "gq", "tweak grab", "tweak final"] {
            let command = format!("devhub live act W8 {action} --lane lane");
            let block = invoke(&command, &mut |_, service, line| {
                assert_eq!(service, "live");
                assert_eq!(line, format!("live --as lane act W8 {action}"));
                Ok(vec![obj(vec![("lines", strings(&["frame.png"]))]).to_json()])
            });
            assert!(block.succeeded(), "{}", block.err);
            assert!(text(&block).contains("Capture on the master"));
            assert!(text(&block).contains("frame.png"));
        }
        let block = invoke("devhub live act W8 ui type q=prompt t=hello --lane lane", &mut |_, _, _| {
            Ok(vec![obj(vec![("lines", strings(&[r#"{"err":"no matching node"}"#]))]).to_json()])
        });
        assert_ne!(block.status, 0);
        assert!(block.err.contains("no matching node"));
    }

    #[test]
    fn a_test_wait_needs_a_current_verdict_even_if_the_link_succeeded() {
        for (state, outcome, ran, skipped, status) in [
            ("running", "patched", 2, 0, 0), ("running", "patched", 0, 1, 0),
            ("running", "patched", 0, 0, 1), ("ended", "patched", 2, 0, 1),
            ("running", "jit_error", 0, 0, 3),
        ] {
            let block = invoke("devhub live wait W8 verdict --lane lane", &mut |_, service, line| {
                assert_eq!((service, line), ("live", "live --as lane wait W8 verdict"));
                let tests = obj(vec![("ran", Value::Int(ran)), ("skipped", Value::Int(skipped)), ("failed", Value::Int(0))]);
                let patch = obj(vec![("outcome", s(outcome)), ("tests", tests)]);
                Ok(vec![obj(vec![("id", s("W8")), ("state", s(state)), ("patch", patch)]).to_json()])
            });
            assert_eq!(block.status, status);
        }
    }

    #[test]
    fn job_wait_survives_an_early_wake_and_reports_a_failed_job() {
        let mut replies = [
            ("job waiting J1 J2", "{}"),
            ("job wait J1 J2", r#"[{"id":"J1","state":"ok"},{"id":"J2","state":"running"}]"#),
            ("job wait J1 J2", r#"[{"id":"J1","state":"ok"},{"id":"J2","state":"failed","errors":["bad edit"]}]"#),
        ].into_iter();
        let block = invoke("devhub job wait J1 J2", &mut |_, service, line| {
            let (want, reply) = replies.next().unwrap();
            assert_eq!((service, line), ("job", want));
            Ok(vec![reply.into()])
        });
        assert!(replies.next().is_none());
        assert_eq!(block.status, 1);
        assert!(text(&block).contains("bad edit"));
        let unknown = invoke("devhub job result J3", &mut |_, service, line| {
            assert_eq!((service, line), ("job", "job get J3"));
            Ok(vec![r#"[{"id":"J3","state":"unknown"}]"#.into()])
        });
        assert_ne!(unknown.status, 0);
        assert!(unknown.err.contains("no job J3"));
    }

    #[test]
    fn land_wait_subscribes_to_the_first_selected_hand_in() {
        let mut answers = [
            ("wait rc-lane", r#"{"id":7,"state":"checking","branch":"rc-lane"}"#),
            ("wait 7 change", r#"{"id":7,"state":"landed","branch":"rc-lane"}"#),
        ].into_iter();
        let block = invoke("devhub land wait rc-lane", &mut |_, service, line| {
            let (expected, answer) = answers.next().unwrap();
            assert_eq!((service, line), ("land", expected));
            Ok(vec![answer.into()])
        });
        assert!(block.succeeded());
        assert!(text(&block).contains("landed"));
        assert!(answers.next().is_none());
    }

    #[test]
    fn land_wait_is_read_only_and_conflicts_fail() {
        let block = invoke("devhub land wait rc-lane", &mut |_, service, line| {
            assert_eq!((service, line), ("land", "wait rc-lane"));
            Ok(vec![r#"{"id":7,"state":"conflict","branch":"rc-lane","detail":["merge required"]}"#.into()])
        });
        assert_eq!(block.status, 1);
        assert!(text(&block).contains("merge required"));
    }

    #[test]
    fn malformed_replies_and_local_refusals_never_turn_into_success() {
        for command in [
            "devhub nodes | lines", "devhub ls && ls", "devhub job result $id",
            "devhub land rule off", "devhub land add rc-lane", "devhub land rc-lane apps=rc-other",
            "devhub job submit --lane lane -- sh -c 'echo no'", "devhub check ../lane demo",
            "devhub live stop W1", "devhub live act W1 eval x --lane lane", "devhub job cancel 'J1 J2'",
        ] {
            let block = invoke(command, &mut |_, _, _| panic!("unexpected request for {command}"));
            assert_ne!(block.status, 0, "{command}");
        }
        for response in ["not JSON", "{}", r#"{"exit":0}"#] {
            let block = invoke("devhub test lane demo", &mut |_, _, _| Ok(vec![response.into()]));
            assert_ne!(block.status, 0);
        }
        let token = CancelToken::new();
        let mut call = |_: Option<&str>, _: &str, _: &str| {
            token.cancel();
            Err("interrupted".to_owned())
        };
        let block = Hub { ask: &mut call, agent: "msh", lane: None, cancel: &token }.submit("devhub job wait J1", None);
        assert_eq!(block.status, 130);
        assert!(block.err.contains("continues"));
        assert!(run("ls", &token, None).is_none());
    }
}
