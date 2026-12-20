//! MakepadOS: processes are the hosted Relax domains.
//!
//! The resident JIT host answers two read-only calls with compact JSON,
//! [`MakepadOsSnapshotWire`] and [`MakepadOsDomainThreadsWire`] (version
//! [`WIRE_VERSION`]; unknown keys are ignored):
//!
//! ```text
//! mkp_sys_snapshot(out_buf, out_cap) -> bytes written | -ENOSPC | -EINVAL | -ENODEV
//! mkp_sys_domain_threads(domain_id, out_buf, out_cap) -> the same
//! ```
//!
//! The wire types, the two-tick rate reducer and the UI models compile on
//! every host so they are testable anywhere; only the `extern "C"` calls are
//! `cfg(makepad_os)`. Elsewhere `TASK_SNAPSHOT_FILE=<path>` replays a
//! snapshot file, read again on every sample.
//!
//! Process mapping: pid 1 is the kernel and its host, pid 1000 is the window
//! manager (domain 0), pid `1000 + id` is the child domain `id`.

use std::collections::HashMap;
use std::sync::Arc;

use makepad_strict_json::{parse, Value};
#[cfg(test)]
use makepad_strict_json::{obj, s};

use super::{
    bounded, cpu_pct_from_time, not_collected, now_ms, Detail, DiskInfo, IdentityDetail, MemInfo,
    MemoryDetail, NetInfo, ProcDetail, ProcExtra, ProcInfo, ProcKey, ProcMeta, ProcState, Reading,
    Snapshot, SystemBackend, ThreadInfo, ThreadState, Want, MAX_NAME_LEN,
};

pub const WIRE_VERSION: u64 = 1;
pub const KERNEL_PID: u32 = 1;
pub const WM_PID: u32 = 1000;

/// The pid of a domain; domain 0 is the window manager.
pub fn domain_pid(domain: u32) -> u32 {
    WM_PID.saturating_add(domain)
}

/// The domain behind a pid, `None` for the kernel and foreign pids.
pub fn pid_domain(pid: u32) -> Option<u32> {
    pid.checked_sub(WM_PID)
}

/// The kernel/host and the window manager are never signalled.
pub fn is_protected_pid(pid: u32) -> bool {
    pid == KERNEL_PID || pid == WM_PID
}

// ---- wire schema ----

/// The values of `PalCoreStat` / `PalThreadStat` (see `makepad-os-abi`).
pub mod pal {
    pub const CORE_CLASS_LITTLE: u8 = 1;
    #[cfg(test)]
    pub const CORE_CLASS_BIG: u8 = 2;
    pub const CORE_CLASS_HARD_RT: u8 = 3;
    pub const ARCH_X86_64: u8 = 0;
    pub const ARCH_ARM64_RK3399: u8 = 1;
    pub const ARCH_ARM64_APPLE: u8 = 2;
    pub const THREAD_RUNNING: u8 = 0;
    pub const THREAD_RUNNABLE: u8 = 1;
    pub const THREAD_BLOCKED: u8 = 2;
    pub const THREAD_EXITING: u8 = 3;
}

/// `PalSysTelemetry` plus the store's free space; `None` is a sensor the
/// board does not have.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SysWire {
    pub cpu_count: u32,
    pub uptime_ns: u64,
    pub total_ram_bytes: u64,
    pub free_ram_bytes: u64,
    pub store_read_bytes: u64,
    pub store_write_bytes: u64,
    pub store_read_ops: u64,
    pub store_write_ops: u64,
    pub net_rx_bytes: u64,
    pub net_tx_bytes: u64,
    pub pkg_temp_mc: Option<i32>,
    pub fan_rpm: Option<u32>,
    pub gpu_busy_pct_x10: Option<u32>,
    pub store_free_bytes: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CoreWire {
    pub core_id: u32,
    pub phys_core_id: u32,
    pub core_class: u8,
    pub online: bool,
    pub arch_tag: u8,
    pub freq_mhz: u32,
    pub temp_mc: Option<i32>,
    pub busy_ns: u64,
    pub idle_ns: u64,
    pub ctx_switches: u64,
    pub current_tid: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThreadWire {
    pub tid: u64,
    pub cpu_ns: u64,
    pub stack_committed_bytes: u64,
    pub core_id: Option<u32>,
    pub state: u8,
    pub core_class: u8,
    pub is_rt: bool,
    pub prio: u8,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DomainWire {
    pub id: u32,
    pub package: String,
    pub parent: Option<u32>,
    /// `compiling` | `running` | `crashed` | `exited` | `stopped`
    pub state: String,
    /// The compile phase or the crash message.
    pub state_detail: String,
    pub threads: u32,
    pub thread_tids: Vec<u64>,
    pub thread_names: Vec<String>,
    pub arena_in_use: u64,
    pub arena_committed: u64,
    pub arena_reserved: u64,
    pub arena_small: u64,
    pub arena_live: u64,
    pub arena_large: u64,
    pub static_committed: u64,
    pub first_frame_ms: Option<f64>,
    pub resolve_ms: f64,
    pub load_ms: f64,
    pub crates: u32,
    pub reused: u32,
    pub loaded: u32,
    /// When the domain was started, ms since boot: the process incarnation.
    pub started_ms: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HudWire {
    pub fps: Option<u16>,
    pub p95_ms_x10: Option<u32>,
    pub ui_on_big: bool,
    pub ui_core_id: Option<u32>,
    pub jit_enabled: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct JitWire {
    pub compiled_fns: u64,
    pub o2_done: u64,
    pub o3_done: u64,
    pub o3b_done: u64,
    pub o3b_eligible: u64,
    pub ahead_o3: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PrewarmWire {
    pub state: String,
    pub app: String,
    pub done: u64,
    pub total: u64,
    pub paused: bool,
    /// `foreground_startup` | `user_paused` | `ui_busy` | `memory_pressure` | `storage_headroom`
    pub pause_reason: Option<String>,
    pub apps_ready: u64,
    pub apps_total: u64,
    pub queued: Vec<String>,
    pub completed: Vec<String>,
}

/// What `mkp_sys_snapshot` writes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MakepadOsSnapshotWire {
    pub sys: SysWire,
    pub cores: Vec<CoreWire>,
    pub threads: Vec<ThreadWire>,
    pub domains: Vec<DomainWire>,
    pub hud: HudWire,
    pub jit: JitWire,
    pub prewarm: Option<PrewarmWire>,
}

/// What `mkp_sys_domain_threads` writes: one domain and its threads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MakepadOsDomainThreadsWire {
    pub domain: DomainWire,
    pub threads: Vec<ThreadWire>,
}

fn num(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn small<T: TryFrom<u64> + Default>(value: &Value, key: &str) -> T {
    T::try_from(num(value, key)).unwrap_or_default()
}

fn optional<T: TryFrom<i64>>(value: &Value, key: &str) -> Option<T> {
    value.get(key).and_then(Value::as_i64).and_then(|v| T::try_from(v).ok())
}

fn float(value: &Value, key: &str) -> Option<f64> {
    match value.get(key) {
        Some(Value::F64(v)) => Some(*v),
        Some(Value::Int(v)) => Some(*v as f64),
        _ => None,
    }
}

fn text(value: &Value, key: &str) -> String {
    bounded(value.get(key).and_then(Value::as_str).unwrap_or("").to_string(), MAX_NAME_LEN)
}

fn flag(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value.get(key).and_then(Value::as_arr).unwrap_or(&[])
}

fn strings(value: &Value, key: &str) -> Vec<String> {
    list(value, key).iter().filter_map(Value::as_str).map(str::to_string).collect()
}

#[cfg(test)]
fn int(v: u64) -> Value {
    Value::Int(i64::try_from(v).unwrap_or(i64::MAX))
}

#[cfg(test)]
fn some_int(v: Option<i64>) -> Value {
    v.map_or(Value::Null, Value::Int)
}

#[cfg(test)]
fn arr(items: impl Iterator<Item = Value>) -> Value {
    Value::Arr(items.collect())
}

/// Parse and check the envelope both calls share.
fn envelope(bytes: &[u8]) -> Result<Value, String> {
    let root = parse(bytes).map_err(|e| format!("bad telemetry JSON: {e}"))?;
    match root.get("v").and_then(Value::as_u64) {
        Some(WIRE_VERSION) => Ok(root),
        v => Err(format!("telemetry version {v:?}, this Task reads {WIRE_VERSION}")),
    }
}

impl SysWire {
    fn parse(v: &Value) -> Self {
        Self {
            cpu_count: small(v, "cpu_count"),
            uptime_ns: num(v, "uptime_ns"),
            total_ram_bytes: num(v, "total_ram_bytes"),
            free_ram_bytes: num(v, "free_ram_bytes"),
            store_read_bytes: num(v, "store_read_bytes"),
            store_write_bytes: num(v, "store_write_bytes"),
            store_read_ops: num(v, "store_read_ops"),
            store_write_ops: num(v, "store_write_ops"),
            net_rx_bytes: num(v, "net_rx_bytes"),
            net_tx_bytes: num(v, "net_tx_bytes"),
            pkg_temp_mc: optional(v, "pkg_temp_mc"),
            fan_rpm: optional(v, "fan_rpm"),
            gpu_busy_pct_x10: optional(v, "gpu_busy_pct_x10"),
            store_free_bytes: optional(v, "store_free_bytes"),
        }
    }

    #[cfg(test)]
    fn to_value(&self) -> Value {
        obj(vec![
            ("cpu_count", int(self.cpu_count.into())),
            ("uptime_ns", int(self.uptime_ns)),
            ("total_ram_bytes", int(self.total_ram_bytes)),
            ("free_ram_bytes", int(self.free_ram_bytes)),
            ("store_read_bytes", int(self.store_read_bytes)),
            ("store_write_bytes", int(self.store_write_bytes)),
            ("store_read_ops", int(self.store_read_ops)),
            ("store_write_ops", int(self.store_write_ops)),
            ("net_rx_bytes", int(self.net_rx_bytes)),
            ("net_tx_bytes", int(self.net_tx_bytes)),
            ("pkg_temp_mc", some_int(self.pkg_temp_mc.map(i64::from))),
            ("fan_rpm", some_int(self.fan_rpm.map(i64::from))),
            ("gpu_busy_pct_x10", some_int(self.gpu_busy_pct_x10.map(i64::from))),
            ("store_free_bytes", self.store_free_bytes.map_or(Value::Null, int)),
        ])
    }
}

impl CoreWire {
    fn parse(v: &Value) -> Self {
        Self {
            core_id: small(v, "core_id"),
            phys_core_id: small(v, "phys_core_id"),
            core_class: small(v, "core_class"),
            online: flag(v, "online"),
            arch_tag: small(v, "arch_tag"),
            freq_mhz: small(v, "freq_mhz"),
            temp_mc: optional(v, "temp_mc"),
            busy_ns: num(v, "busy_ns"),
            idle_ns: num(v, "idle_ns"),
            ctx_switches: num(v, "ctx_switches"),
            current_tid: num(v, "current_tid"),
        }
    }

    #[cfg(test)]
    fn to_value(&self) -> Value {
        obj(vec![
            ("core_id", int(self.core_id.into())),
            ("phys_core_id", int(self.phys_core_id.into())),
            ("core_class", int(self.core_class.into())),
            ("online", Value::Bool(self.online)),
            ("arch_tag", int(self.arch_tag.into())),
            ("freq_mhz", int(self.freq_mhz.into())),
            ("temp_mc", some_int(self.temp_mc.map(i64::from))),
            ("busy_ns", int(self.busy_ns)),
            ("idle_ns", int(self.idle_ns)),
            ("ctx_switches", int(self.ctx_switches)),
            ("current_tid", int(self.current_tid)),
        ])
    }
}

impl ThreadWire {
    fn parse(v: &Value) -> Self {
        Self {
            tid: num(v, "tid"),
            cpu_ns: num(v, "cpu_ns"),
            stack_committed_bytes: num(v, "stack_committed_bytes"),
            core_id: optional(v, "core_id"),
            state: small(v, "state"),
            core_class: small(v, "core_class"),
            is_rt: flag(v, "is_rt"),
            prio: small(v, "prio"),
            name: text(v, "name"),
        }
    }

    #[cfg(test)]
    fn to_value(&self) -> Value {
        obj(vec![
            ("tid", int(self.tid)),
            ("cpu_ns", int(self.cpu_ns)),
            ("stack_committed_bytes", int(self.stack_committed_bytes)),
            ("core_id", some_int(self.core_id.map(i64::from))),
            ("state", int(self.state.into())),
            ("core_class", int(self.core_class.into())),
            ("is_rt", Value::Bool(self.is_rt)),
            ("prio", int(self.prio.into())),
            ("name", s(self.name.clone())),
        ])
    }
}

impl DomainWire {
    fn parse(v: &Value) -> Self {
        Self {
            id: small(v, "id"),
            package: text(v, "package"),
            parent: optional(v, "parent"),
            state: text(v, "state"),
            state_detail: text(v, "state_detail"),
            threads: small(v, "threads"),
            thread_tids: list(v, "thread_tids").iter().filter_map(Value::as_u64).collect(),
            thread_names: strings(v, "thread_names"),
            arena_in_use: num(v, "arena_in_use"),
            arena_committed: num(v, "arena_committed"),
            arena_reserved: num(v, "arena_reserved"),
            arena_small: num(v, "arena_small"),
            arena_live: num(v, "arena_live"),
            arena_large: num(v, "arena_large"),
            static_committed: num(v, "static_committed"),
            first_frame_ms: float(v, "first_frame_ms"),
            resolve_ms: float(v, "resolve_ms").unwrap_or(0.0),
            load_ms: float(v, "load_ms").unwrap_or(0.0),
            crates: small(v, "crates"),
            reused: small(v, "reused"),
            loaded: small(v, "loaded"),
            started_ms: num(v, "started_ms"),
        }
    }

    #[cfg(test)]
    fn to_value(&self) -> Value {
        obj(vec![
            ("id", int(self.id.into())),
            ("package", s(self.package.clone())),
            ("parent", some_int(self.parent.map(i64::from))),
            ("state", s(self.state.clone())),
            ("state_detail", s(self.state_detail.clone())),
            ("threads", int(self.threads.into())),
            ("thread_tids", arr(self.thread_tids.iter().map(|t| int(*t)))),
            ("thread_names", arr(self.thread_names.iter().map(|n| s(n.clone())))),
            ("arena_in_use", int(self.arena_in_use)),
            ("arena_committed", int(self.arena_committed)),
            ("arena_reserved", int(self.arena_reserved)),
            ("arena_small", int(self.arena_small)),
            ("arena_live", int(self.arena_live)),
            ("arena_large", int(self.arena_large)),
            ("static_committed", int(self.static_committed)),
            ("first_frame_ms", self.first_frame_ms.map_or(Value::Null, Value::F64)),
            ("resolve_ms", Value::F64(self.resolve_ms)),
            ("load_ms", Value::F64(self.load_ms)),
            ("crates", int(self.crates.into())),
            ("reused", int(self.reused.into())),
            ("loaded", int(self.loaded.into())),
            ("started_ms", int(self.started_ms)),
        ])
    }
}

impl MakepadOsSnapshotWire {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let root = envelope(bytes)?;
        let sys = root.get("sys").ok_or("telemetry without `sys`")?;
        let empty = Value::Null;
        let hud = root.get("hud").unwrap_or(&empty);
        let jit = root.get("jit").unwrap_or(&empty);
        Ok(Self {
            sys: SysWire::parse(sys),
            cores: list(&root, "cores").iter().map(CoreWire::parse).collect(),
            threads: list(&root, "threads").iter().map(ThreadWire::parse).collect(),
            domains: list(&root, "domains").iter().map(DomainWire::parse).collect(),
            hud: HudWire {
                fps: optional(hud, "fps"),
                p95_ms_x10: optional(hud, "p95_ms_x10"),
                ui_on_big: flag(hud, "ui_on_big"),
                ui_core_id: optional(hud, "ui_core_id"),
                jit_enabled: flag(hud, "jit_enabled"),
            },
            jit: JitWire {
                compiled_fns: num(jit, "compiled_fns"),
                o2_done: num(jit, "o2_done"),
                o3_done: num(jit, "o3_done"),
                o3b_done: num(jit, "o3b_done"),
                o3b_eligible: num(jit, "o3b_eligible"),
                ahead_o3: num(jit, "ahead_o3"),
            },
            prewarm: root.get("prewarm").filter(|p| !p.is_null()).map(|p| PrewarmWire {
                state: text(p, "state"),
                app: text(p, "app"),
                done: num(p, "done"),
                total: num(p, "total"),
                paused: flag(p, "paused"),
                pause_reason: p.get("pause_reason").and_then(Value::as_str).map(str::to_string),
                apps_ready: num(p, "apps_ready"),
                apps_total: num(p, "apps_total"),
                queued: strings(p, "queued"),
                completed: strings(p, "completed"),
            }),
        })
    }

    #[cfg(test)]
    pub fn to_json(&self) -> String {
        let prewarm = self.prewarm.as_ref().map_or(Value::Null, |p| {
            obj(vec![
                ("state", s(p.state.clone())),
                ("app", s(p.app.clone())),
                ("done", int(p.done)),
                ("total", int(p.total)),
                ("paused", Value::Bool(p.paused)),
                ("pause_reason", p.pause_reason.clone().map_or(Value::Null, Value::Str)),
                ("apps_ready", int(p.apps_ready)),
                ("apps_total", int(p.apps_total)),
                ("queued", arr(p.queued.iter().map(|q| s(q.clone())))),
                ("completed", arr(p.completed.iter().map(|q| s(q.clone())))),
            ])
        });
        obj(vec![
            ("v", int(WIRE_VERSION)),
            ("sys", self.sys.to_value()),
            ("cores", arr(self.cores.iter().map(CoreWire::to_value))),
            ("threads", arr(self.threads.iter().map(ThreadWire::to_value))),
            ("domains", arr(self.domains.iter().map(DomainWire::to_value))),
            (
                "hud",
                obj(vec![
                    ("fps", some_int(self.hud.fps.map(i64::from))),
                    ("p95_ms_x10", some_int(self.hud.p95_ms_x10.map(i64::from))),
                    ("ui_on_big", Value::Bool(self.hud.ui_on_big)),
                    ("ui_core_id", some_int(self.hud.ui_core_id.map(i64::from))),
                    ("jit_enabled", Value::Bool(self.hud.jit_enabled)),
                ]),
            ),
            (
                "jit",
                obj(vec![
                    ("compiled_fns", int(self.jit.compiled_fns)),
                    ("o2_done", int(self.jit.o2_done)),
                    ("o3_done", int(self.jit.o3_done)),
                    ("o3b_done", int(self.jit.o3b_done)),
                    ("o3b_eligible", int(self.jit.o3b_eligible)),
                    ("ahead_o3", int(self.jit.ahead_o3)),
                ]),
            ),
            ("prewarm", prewarm),
        ])
        .to_json()
    }
}

impl MakepadOsDomainThreadsWire {
    /// Only the host call answers with this.
    #[cfg(any(test, makepad_os))]
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let root = envelope(bytes)?;
        let domain = root.get("domain").ok_or("telemetry without `domain`")?;
        Ok(Self { domain: DomainWire::parse(domain), threads: list(&root, "threads").iter().map(ThreadWire::parse).collect() })
    }

    #[cfg(test)]
    pub fn to_json(&self) -> String {
        obj(vec![("v", int(WIRE_VERSION)), ("domain", self.domain.to_value()), ("threads", arr(self.threads.iter().map(ThreadWire::to_value)))]).to_json()
    }
}

// ---- what the UI draws ----

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CoreDetail {
    pub core_id: u32,
    /// `A53` | `A72` | `E` | `P` | `x86` | `RT`
    pub label: &'static str,
    pub busy_pct: f64,
    pub freq_mhz: u32,
    pub temp_mc: Option<i32>,
    pub online: bool,
}

pub fn core_label(arch_tag: u8, core_class: u8) -> &'static str {
    let little = core_class == pal::CORE_CLASS_LITTLE;
    match (arch_tag, core_class) {
        (_, pal::CORE_CLASS_HARD_RT) => "RT",
        (pal::ARCH_X86_64, _) => "x86",
        (pal::ARCH_ARM64_RK3399, _) => if little { "A53" } else { "A72" },
        (pal::ARCH_ARM64_APPLE, _) => if little { "E" } else { "P" },
        _ => if little { "little" } else { "big" },
    }
}

impl MakepadOsTelemetry {
    /// The package sensor, else the hottest core.
    pub fn temperature_mc(&self) -> Option<i32> {
        self.pkg_temp_mc.or_else(|| self.cores.iter().filter_map(|c| c.temp_mc).max())
    }

    /// Runs of neighbouring cores of one cluster: `(label, first, count)`.
    pub fn clusters(&self) -> Vec<(&'static str, usize, usize)> {
        let mut out: Vec<(&'static str, usize, usize)> = Vec::new();
        for (index, core) in self.cores.iter().enumerate() {
            match out.last_mut() {
                Some(run) if run.0 == core.label => run.2 += 1,
                _ => out.push((core.label, index, 1)),
            }
        }
        out
    }

    /// The fastest clock of each cluster, `E 2.06 GHz · P 3.23 GHz`; empty
    /// where no clock is reported.
    pub fn clocks(&self) -> String {
        let mut fastest: Vec<(&'static str, u32)> = Vec::new();
        for core in self.cores.iter().filter(|c| c.freq_mhz > 0) {
            match fastest.iter_mut().find(|f| f.0 == core.label) {
                Some(f) => f.1 = f.1.max(core.freq_mhz),
                None => fastest.push((core.label, core.freq_mhz)),
            }
        }
        fastest.iter().map(|(label, mhz)| format!("{label} {:.2} GHz", f64::from(*mhz) / 1e3)).collect::<Vec<_>>().join(" · ")
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct JitTelemetry {
    pub compiled_fns: u64,
    pub o2_done: u64,
    pub o3_done: u64,
    pub o3b_done: u64,
    pub o3b_eligible: u64,
    pub prewarm_state: Option<String>,
    pub prewarm_app: String,
    pub prewarm_done: u64,
    pub prewarm_total: u64,
    pub prewarm_paused: bool,
    pub prewarm_pause_reason: Option<String>,
    pub apps_ready: u64,
    pub apps_total: u64,
}

/// The MakepadOS side of a [`Snapshot`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MakepadOsTelemetry {
    pub cores: Vec<CoreDetail>,
    pub pkg_temp_mc: Option<i32>,
    pub fan_rpm: Option<u32>,
    pub store_free_bytes: Option<u64>,
    pub gpu_fps: Option<u16>,
    pub gpu_p95_ms: Option<f32>,
    pub jit: JitTelemetry,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrewarmAction {
    Pause,
    Resume,
}

impl PrewarmAction {
    /// The custom message the window manager handles.
    pub fn message(self) -> &'static str {
        match self {
            PrewarmAction::Pause => r#"{"prewarm_o3":{"action":"pause"}}"#,
            PrewarmAction::Resume => r#"{"prewarm_o3":{"action":"resume"}}"#,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PrewarmAction::Pause => "Pause O3",
            PrewarmAction::Resume => "Resume O3",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrewarmStrip {
    pub text: String,
    /// `None` when there is no prewarm service to control.
    pub action: Option<PrewarmAction>,
}

fn short_count(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1}k", n as f64 / 1e3),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}

pub fn prewarm_strip(jit: &JitTelemetry) -> PrewarmStrip {
    let mut text = format!("JIT: {} fns", short_count(jit.compiled_fns));
    if jit.prewarm_state.is_none() {
        return PrewarmStrip { text, action: None };
    }
    text.push_str(&format!(" · O3 {}/{}", jit.prewarm_done, jit.prewarm_total));
    if !jit.prewarm_app.is_empty() {
        text.push_str(&format!(" ({})", jit.prewarm_app));
    }
    if jit.apps_total > 0 {
        text.push_str(&format!(" · apps {}/{}", jit.apps_ready, jit.apps_total));
    }
    let reason = jit.prewarm_pause_reason.as_deref();
    if jit.prewarm_paused {
        let why = match reason {
            Some("user_paused") | None => "paused",
            Some("foreground_startup") => "waiting for an app to start",
            Some("ui_busy") => "waiting for the UI",
            Some("memory_pressure") => "waiting for memory",
            Some("storage_headroom") => "waiting for store space",
            Some(_) => "waiting",
        };
        text.push_str(&format!(" · {why}"));
    }
    // Only the user's own pause is one to lift; the automatic ones clear themselves.
    let user_paused = jit.prewarm_paused && matches!(reason, Some("user_paused") | None);
    PrewarmStrip { text, action: Some(if user_paused { PrewarmAction::Resume } else { PrewarmAction::Pause }) }
}

/// The `WmRequest` envelopes for hosted domains. The window manager answers a
/// stop with `{"task_action_reply":{"ok":..,"domain":..,"error":..}}`.
pub fn focus_domain_message(domain: u32) -> String {
    format!(r#"{{"wm":{{"FocusDomain":{{"domain":{domain}}}}}}}"#)
}

pub fn stop_domain_message(domain: u32, force: bool) -> String {
    format!(r#"{{"wm":{{"StopDomain":{{"domain":{domain},"force":{force}}}}}}}"#)
}

/// The error text of a `task_action_reply` or `prewarm_o3_reply` that failed.
pub fn reply_error(json: &str) -> Option<String> {
    if !json.contains("_reply\"") {
        return None;
    }
    let root = parse(json.as_bytes()).ok()?;
    let reply = root.get("task_action_reply").or_else(|| root.get("prewarm_o3_reply"))?;
    if reply.get("ok").and_then(Value::as_bool) != Some(false) {
        return None;
    }
    Some(bounded(reply.get("error").and_then(Value::as_str).unwrap_or("the window manager refused").to_string(), MAX_NAME_LEN))
}

// ---- rates between two ticks ----

struct Previous {
    uptime_ns: u64,
    cores: HashMap<u32, (u64, u64)>,
    threads: HashMap<u64, u64>,
    store: (u64, u64),
    net: (u64, u64),
}

/// Turns cumulative wire counters into a [`Snapshot`]. Rates are measured on
/// the kernel's clock (`uptime_ns`); the first tick has none.
#[derive(Default)]
pub struct Reducer {
    previous: Option<Previous>,
    boot_epoch_ms: Option<u64>,
    metas: HashMap<ProcKey, Arc<ProcMeta>>,
    /// Percent of one core per thread over the last interval.
    thread_pct: HashMap<u64, f64>,
}

/// The pid owning each listed thread: its domain, else the kernel for hard
/// real-time threads and the window manager for the rest.
fn thread_owners(wire: &MakepadOsSnapshotWire) -> HashMap<u64, u32> {
    let mut owners: HashMap<u64, u32> = wire
        .threads
        .iter()
        .map(|t| (t.tid, if t.is_rt || t.core_class == pal::CORE_CLASS_HARD_RT { KERNEL_PID } else { WM_PID }))
        .collect();
    for domain in &wire.domains {
        for tid in &domain.thread_tids {
            if let Some(owner) = owners.get_mut(tid) {
                *owner = domain_pid(domain.id);
            }
        }
    }
    owners
}

fn domain_state(domain: &DomainWire, running: bool) -> ProcState {
    match domain.state.as_str() {
        "running" if running => ProcState::Running,
        "running" => ProcState::Sleeping,
        "compiling" => ProcState::Waiting,
        "crashed" | "exited" => ProcState::Zombie,
        "stopped" => ProcState::Stopped,
        _ => ProcState::Unknown,
    }
}

impl Reducer {
    pub fn reduce(&mut self, wire: &MakepadOsSnapshotWire, now_ms: u64) -> Snapshot {
        let sys = &wire.sys;
        // Fixed once, so a process keeps its identity from tick to tick.
        let boot_ms = *self.boot_epoch_ms.get_or_insert_with(|| now_ms.saturating_sub(sys.uptime_ns / 1_000_000).max(1));
        let previous = self.previous.take().filter(|p| sys.uptime_ns > p.uptime_ns);
        let elapsed = previous.as_ref().map_or(0, |p| sys.uptime_ns - p.uptime_ns);

        let mut cores = Vec::with_capacity(wire.cores.len());
        let mut cpu_cores = Vec::with_capacity(wire.cores.len());
        let (mut online_sum, mut online) = (0.0, 0u32);
        for core in &wire.cores {
            let busy_pct = previous.as_ref().and_then(|p| p.cores.get(&core.core_id)).map_or(0.0, |&(busy, idle)| {
                let span = core.busy_ns.saturating_sub(busy) + core.idle_ns.saturating_sub(idle);
                cpu_pct_from_time(core.busy_ns, busy, span).min(100.0)
            });
            if core.online {
                online_sum += busy_pct;
                online += 1;
            }
            cpu_cores.push(busy_pct);
            cores.push(CoreDetail { core_id: core.core_id, label: core_label(core.arch_tag, core.core_class), busy_pct, freq_mhz: core.freq_mhz, temp_mc: core.temp_mc, online: core.online });
        }

        let owners = thread_owners(wire);
        self.thread_pct.clear();
        // Per pid: CPU%, CPU time, threads, running threads.
        let mut usage: HashMap<u32, (f64, u64, u32, u32)> = HashMap::new();
        for thread in &wire.threads {
            // A thread new since the last tick spent all its time within it.
            let pct = previous.as_ref().map_or(0.0, |p| {
                let before = p.threads.get(&thread.tid).copied().unwrap_or(0);
                cpu_pct_from_time(thread.cpu_ns, before, elapsed).min(100.0)
            });
            self.thread_pct.insert(thread.tid, pct);
            let entry = usage.entry(owners[&thread.tid]).or_default();
            entry.0 += pct;
            entry.1 = entry.1.saturating_add(thread.cpu_ns);
            entry.2 += 1;
            entry.3 += u32::from(thread.state == pal::THREAD_RUNNING);
        }

        let domain_rss = |d: &DomainWire| d.arena_committed.saturating_add(d.static_committed);
        let used = sys.total_ram_bytes.saturating_sub(sys.free_ram_bytes);
        let wm = wire.domains.iter().find(|d| d.id == 0);
        let in_domains: u64 = wire.domains.iter().map(domain_rss).sum();
        let mut processes = Vec::with_capacity(wire.domains.len() + 2);
        let mut push = |reducer: &mut Reducer, meta: ProcMeta, rss: u64, state: Option<ProcState>, threads: u32| {
            let (cpu_pct, cpu_ns, listed, running) = usage.get(&meta.key.pid).copied().unwrap_or_default();
            let state = state.unwrap_or(if running > 0 { ProcState::Running } else { ProcState::Sleeping });
            processes.push(ProcInfo {
                meta: reducer.intern(meta),
                cpu_pct,
                mem_rss: rss,
                cpu_time_ns: Some(cpu_ns),
                state,
                threads: if listed > 0 { listed } else { threads },
                extra: ProcExtra { running_threads: Some(running), ..ProcExtra::default() },
            });
        };
        let system = |pid: u32, ppid: u32, user: &str, name: &str, cmdline: &str| ProcMeta {
            key: ProcKey { pid, start: boot_ms },
            ppid,
            user: user.to_string(),
            name: name.to_string(),
            cmdline: cmdline.to_string(),
            started_secs: boot_ms / 1000,
            is_app: false,
        };
        push(self, system(KERNEL_PID, 0, "kernel", "kernel", "MakepadOS kernel and host (memory outside every domain)"), used.saturating_sub(in_domains), None, 0);
        push(self, system(WM_PID, KERNEL_PID, "wm", "makepad-wm", "window manager (domain 0)"), wm.map_or(0, domain_rss), None, wm.map_or(0, |d| d.threads));
        for domain in wire.domains.iter().filter(|d| d.id != 0) {
            let pid = domain_pid(domain.id);
            let start = boot_ms.saturating_add(domain.started_ms);
            let running = usage.get(&pid).is_some_and(|u| u.3 > 0);
            let meta = ProcMeta {
                key: ProcKey { pid, start },
                ppid: domain_pid(domain.parent.unwrap_or(0)),
                user: "app".to_string(),
                name: domain.package.clone(),
                cmdline: format!("{} (domain {})", domain.package, domain.id),
                started_secs: start / 1000,
                is_app: true,
            };
            push(self, meta, domain_rss(domain), Some(domain_state(domain, running)), domain.threads);
        }
        self.metas.retain(|key, _| processes.iter().any(|p| p.meta.key == *key));

        let rate = |now: u64, before: Option<u64>| match before {
            Some(before) if elapsed > 0 => now.saturating_sub(before) as f64 * 1e9 / elapsed as f64,
            _ => 0.0,
        };
        let net = NetInfo {
            rx_total: sys.net_rx_bytes,
            tx_total: sys.net_tx_bytes,
            rx_per_second: rate(sys.net_rx_bytes, previous.as_ref().map(|p| p.net.0)),
            tx_per_second: rate(sys.net_tx_bytes, previous.as_ref().map(|p| p.net.1)),
        };
        let disk = DiskInfo {
            read_total: sys.store_read_bytes,
            write_total: sys.store_write_bytes,
            read_per_second: rate(sys.store_read_bytes, previous.as_ref().map(|p| p.store.0)),
            write_per_second: rate(sys.store_write_bytes, previous.as_ref().map(|p| p.store.1)),
        };
        self.previous = Some(Previous {
            uptime_ns: sys.uptime_ns,
            cores: wire.cores.iter().map(|c| (c.core_id, (c.busy_ns, c.idle_ns))).collect(),
            threads: wire.threads.iter().map(|t| (t.tid, t.cpu_ns)).collect(),
            store: (sys.store_read_bytes, sys.store_write_bytes),
            net: (sys.net_rx_bytes, sys.net_tx_bytes),
        });

        let prewarm = wire.prewarm.as_ref();
        let telemetry = MakepadOsTelemetry {
            cores,
            pkg_temp_mc: sys.pkg_temp_mc,
            fan_rpm: sys.fan_rpm,
            store_free_bytes: sys.store_free_bytes,
            gpu_fps: wire.hud.fps,
            gpu_p95_ms: wire.hud.p95_ms_x10.map(|v| v as f32 / 10.0),
            jit: JitTelemetry {
                compiled_fns: wire.jit.compiled_fns,
                o2_done: wire.jit.o2_done,
                o3_done: wire.jit.o3_done,
                o3b_done: wire.jit.o3b_done,
                o3b_eligible: wire.jit.o3b_eligible,
                prewarm_state: prewarm.map(|p| p.state.clone()),
                prewarm_app: prewarm.map_or_else(String::new, |p| p.app.clone()),
                prewarm_done: prewarm.map_or(0, |p| p.done),
                prewarm_total: prewarm.map_or(0, |p| p.total),
                prewarm_paused: prewarm.is_some_and(|p| p.paused),
                prewarm_pause_reason: prewarm.and_then(|p| p.pause_reason.clone()),
                apps_ready: prewarm.map_or(0, |p| p.apps_ready),
                apps_total: prewarm.map_or(0, |p| p.apps_total),
            },
        };
        Snapshot {
            cpu_total: if online > 0 { online_sum / f64::from(online) } else { 0.0 },
            cpu_cores,
            mem: MemInfo { total: sys.total_ram_bytes, used, available: sys.free_ram_bytes, free: sys.free_ram_bytes, ..MemInfo::default() },
            net,
            disk: Reading::Value(disk),
            gpu_pct: sys.gpu_busy_pct_x10.map_or(Reading::Unavailable("this GPU reports no busy counter"), |v| Reading::Value(f64::from(v) / 10.0)),
            power_watts: Reading::Unavailable("power is not measured"),
            processes,
            load_avg: [0.0; 3],
            uptime_seconds: sys.uptime_ns / 1_000_000_000,
            backend: "makepados",
            makepados: Some(Arc::new(telemetry)),
        }
    }

    fn intern(&mut self, meta: ProcMeta) -> Arc<ProcMeta> {
        match self.metas.get(&meta.key) {
            Some(known) if **known == meta => known.clone(),
            _ => {
                let shared = Arc::new(meta);
                self.metas.insert(shared.key, shared.clone());
                shared
            }
        }
    }

    fn thread_info(&self, thread: &ThreadWire, cores: &[CoreWire]) -> ThreadInfo {
        let core = thread.core_id.and_then(|id| cores.iter().find(|c| c.core_id == id));
        let name = match core {
            Some(core) => format!("{} · {}({})", thread.name, core_label(core.arch_tag, core.core_class), core.core_id),
            None => thread.name.clone(),
        };
        ThreadInfo {
            id: thread.tid,
            name,
            state: match thread.state {
                pal::THREAD_RUNNING | pal::THREAD_RUNNABLE => ThreadState::Running,
                pal::THREAD_BLOCKED => ThreadState::Waiting,
                pal::THREAD_EXITING => ThreadState::Halted,
                _ => ThreadState::Unknown,
            },
            cpu_pct: self.thread_pct.get(&thread.tid).copied(),
            cpu_time_ns: Some(thread.cpu_ns),
        }
    }

    /// The inspector's view of one process from the last snapshot, with the
    /// domain's freshly read record when there is one.
    pub fn detail(&self, key: ProcKey, want: Want, wire: &MakepadOsSnapshotWire, fresh: Option<MakepadOsDomainThreadsWire>, time_ms: u64) -> ProcDetail {
        if !self.metas.contains_key(&key) {
            return ProcDetail::gone(key, time_ms);
        }
        let (domain, threads) = match fresh {
            Some(fresh) => (Some(fresh.domain), fresh.threads),
            None => {
                let owners = thread_owners(wire);
                let threads = wire.threads.iter().filter(|t| owners[&t.tid] == key.pid).cloned().collect();
                (pid_domain(key.pid).and_then(|id| wire.domains.iter().find(|d| d.id == id)).cloned(), threads)
            }
        };
        let infos: Vec<ThreadInfo> = threads.iter().map(|t| self.thread_info(t, &wire.cores)).collect();
        let status = match &domain {
            Some(d) => {
                let mut status = format!("{} · domain {}", d.state, d.id);
                if !d.state_detail.is_empty() {
                    status.push_str(&format!(" · {}", d.state_detail));
                }
                if let Some(ms) = d.first_frame_ms {
                    status.push_str(&format!(" · first frame {ms:.0} ms"));
                }
                status.push_str(&format!(" · {} crates ({} shared, {} loaded)", d.crates, d.reused, d.loaded));
                status
            }
            None if key.pid == KERNEL_PID => "kernel and host".to_string(),
            None => "window manager (domain 0)".to_string(),
        };
        let identity = IdentityDetail {
            path: domain.as_ref().map_or_else(String::new, |d| d.package.clone()),
            status,
            cpu_time_ns: Some(threads.iter().map(|t| t.cpu_ns).sum()),
            threads: threads.len() as u32,
            running_threads: threads.iter().filter(|t| t.state == pal::THREAD_RUNNING).count() as u32,
        };
        let memory = match &domain {
            Some(d) => Detail::Ready(MemoryDetail {
                regions: None,
                arena: Some(super::ArenaDetail {
                    in_use: d.arena_in_use,
                    committed: d.arena_committed,
                    reserved: d.arena_reserved,
                    small: d.arena_small,
                    live: d.arena_live,
                    large: d.arena_large,
                    statics: d.static_committed,
                }),
            }),
            None => Detail::Unavailable("no domain arena: memory outside the domains".to_string()),
        };
        ProcDetail {
            key,
            time_ms,
            identity: Detail::Ready(identity),
            memory,
            threads: if want.threads { Detail::Ready(infos) } else { not_collected() },
            files: Detail::Unavailable("MakepadOS domains have no descriptor list".to_string()),
            ports: Detail::Unavailable("MakepadOS has no per-domain port list".to_string()),
            libraries: want.libraries.then(|| Detail::Unavailable("domains share one JIT code image".to_string())),
            measures: Vec::new(),
            threads_complete: want.threads,
            files_complete: false,
        }
    }
}

// ---- the backend ----

#[cfg(makepad_os)]
mod host {
    extern "C" {
        fn mkp_sys_snapshot(out_buf: *mut u8, out_cap: usize) -> i64;
        fn mkp_sys_domain_threads(domain_id: u32, out_buf: *mut u8, out_cap: usize) -> i64;
    }

    const ENOSPC: i64 = 28;

    /// Call with a buffer that grows until the answer fits.
    fn read(buffer: &mut Vec<u8>, call: impl Fn(*mut u8, usize) -> i64) -> Result<&[u8], String> {
        if buffer.is_empty() {
            buffer.resize(64 * 1024, 0);
        }
        loop {
            let written = call(buffer.as_mut_ptr(), buffer.len());
            if written == -ENOSPC {
                let size = buffer.len().checked_mul(2).ok_or("telemetry answer does not fit in memory")?;
                buffer.try_reserve(size - buffer.len()).map_err(|_| "no memory for the telemetry answer")?;
                buffer.resize(size, 0);
                continue;
            }
            let length = usize::try_from(written).map_err(|_| format!("telemetry call failed: error {}", -written))?;
            return buffer.get(..length).ok_or_else(|| "telemetry call overran its buffer".to_string());
        }
    }

    pub fn snapshot(buffer: &mut Vec<u8>) -> Result<&[u8], String> {
        // SAFETY: the host writes at most `cap` bytes into the live buffer.
        read(buffer, |out, cap| unsafe { mkp_sys_snapshot(out, cap) })
    }

    pub fn domain_threads(domain: u32, buffer: &mut Vec<u8>) -> Result<&[u8], String> {
        // SAFETY: the host writes at most `cap` bytes into the live buffer.
        read(buffer, |out, cap| unsafe { mkp_sys_domain_threads(domain, out, cap) })
    }
}

/// Where the JSON comes from.
pub enum Source {
    #[cfg(makepad_os)]
    Host,
    File(std::path::PathBuf),
}

pub struct MakepadOsBackend {
    source: Source,
    buffer: Vec<u8>,
    wire: MakepadOsSnapshotWire,
    /// The snapshot `wire` reduced to, repeated while the answer stands still
    /// (a replayed file between two writes).
    last: Option<Snapshot>,
    reducer: Reducer,
    stop: Option<(u32, bool)>,
    failed: bool,
}

impl MakepadOsBackend {
    pub fn new(source: Source) -> Self {
        Self { source, buffer: Vec::new(), wire: MakepadOsSnapshotWire::default(), last: None, reducer: Reducer::default(), stop: None, failed: false }
    }

    fn read_snapshot(&mut self) -> Result<MakepadOsSnapshotWire, String> {
        match &self.source {
            #[cfg(makepad_os)]
            Source::Host => MakepadOsSnapshotWire::parse(host::snapshot(&mut self.buffer)?),
            Source::File(path) => {
                self.buffer = std::fs::read(path).map_err(|e| format!("snapshot file: {e}"))?;
                MakepadOsSnapshotWire::parse(&self.buffer)
            }
        }
    }

    fn read_domain(&mut self, _domain: u32) -> Option<MakepadOsDomainThreadsWire> {
        match self.source {
            #[cfg(makepad_os)]
            Source::Host => host::domain_threads(_domain, &mut self.buffer).and_then(MakepadOsDomainThreadsWire::parse).ok(),
            // A replayed file has only the snapshot.
            Source::File(_) => None,
        }
    }
}

impl SystemBackend for MakepadOsBackend {
    fn name(&self) -> &'static str {
        "makepados"
    }

    fn sample(&mut self) -> Snapshot {
        match self.read_snapshot() {
            Ok(wire) => {
                self.failed = false;
                match &self.last {
                    Some(last) if wire == self.wire => last.clone(),
                    _ => {
                        self.wire = wire;
                        let snapshot = self.reducer.reduce(&self.wire, now_ms());
                        self.last = Some(snapshot.clone());
                        snapshot
                    }
                }
            }
            Err(error) => {
                if !std::mem::replace(&mut self.failed, true) {
                    makepad_widgets::log!("task: {error}");
                }
                Snapshot { backend: "makepados: no telemetry", ..Snapshot::default() }
            }
        }
    }

    fn detail(&mut self, key: ProcKey, want: Want) -> ProcDetail {
        // Only child domains: the window manager's and the kernel's threads
        // are sorted out of the whole list.
        let fresh = match pid_domain(key.pid) {
            Some(domain) if domain != 0 => self.read_domain(domain),
            _ => None,
        };
        self.reducer.detail(key, want, &self.wire, fresh, now_ms())
    }

    fn signal_verified(&mut self, key: ProcKey, force: bool) -> Result<(), String> {
        let domain = match pid_domain(key.pid) {
            Some(domain) if !is_protected_pid(key.pid) => domain,
            _ => return Err(format!("PID {} is protected and will not be stopped", key.pid)),
        };
        if !self.reducer.metas.contains_key(&key) {
            return Err(format!("domain {domain} has already ended"));
        }
        self.stop = Some((domain, force));
        Ok(())
    }

    fn is_alive(&mut self, key: ProcKey) -> Option<bool> {
        (!self.failed).then(|| self.reducer.metas.contains_key(&key))
    }

    fn take_stop_request(&mut self) -> Option<(u32, bool)> {
        self.stop.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: u64 = 1_000_000_000;
    const MB: u64 = 1_000_000;

    fn core(core_id: u32, arch_tag: u8, core_class: u8) -> CoreWire {
        CoreWire { core_id, phys_core_id: core_id, core_class, online: true, arch_tag, freq_mhz: 1800, ..CoreWire::default() }
    }

    fn thread(tid: u64, core_id: u32, name: &str) -> ThreadWire {
        ThreadWire { tid, core_id: Some(core_id), name: name.to_string(), state: pal::THREAD_BLOCKED, ..ThreadWire::default() }
    }

    /// A machine with these cores, a WM thread, a two-thread app and its child.
    fn machine(cores: Vec<CoreWire>) -> MakepadOsSnapshotWire {
        MakepadOsSnapshotWire {
            sys: SysWire {
                cpu_count: cores.len() as u32,
                uptime_ns: 100 * SECOND,
                total_ram_bytes: 4_000 * MB,
                free_ram_bytes: 3_000 * MB,
                store_free_bytes: Some(500 * MB),
                ..SysWire::default()
            },
            cores,
            threads: vec![thread(1, 0, "ui"), thread(2, 1, "main"), thread(3, 1, "worker"), thread(4, 0, "main"), ThreadWire { is_rt: true, ..thread(5, 0, "audio") }],
            domains: vec![
                DomainWire { id: 3, package: "browser".into(), state: "running".into(), thread_tids: vec![2, 3], arena_in_use: 60 * MB, arena_committed: 100 * MB, arena_small: 10 * MB, arena_live: 40 * MB, arena_large: 10 * MB, static_committed: 20 * MB, first_frame_ms: Some(812.4), crates: 41, reused: 30, loaded: 11, started_ms: 5_000, ..DomainWire::default() },
                DomainWire { id: 7, package: "viewer".into(), parent: Some(3), state: "compiling".into(), thread_tids: vec![4], started_ms: 9_000, ..DomainWire::default() },
            ],
            hud: HudWire { fps: Some(60), p95_ms_x10: Some(123), ..HudWire::default() },
            jit: JitWire { compiled_fns: 4_200, ..JitWire::default() },
            prewarm: Some(PrewarmWire { state: "running".into(), app: "browser".into(), done: 14, total: 22, ..PrewarmWire::default() }),
        }
    }

    /// One second later: core `n` was busy `busy[n]` percent of it, thread
    /// `n+1` ran `ran[n]` percent of one core.
    fn second_tick(mut wire: MakepadOsSnapshotWire, busy: &[u64], ran: &[u64]) -> MakepadOsSnapshotWire {
        wire.sys.uptime_ns += SECOND;
        for (core, pct) in wire.cores.iter_mut().zip(busy) {
            core.busy_ns += SECOND / 100 * pct;
            core.idle_ns += SECOND / 100 * (100 - pct);
        }
        for (thread, pct) in wire.threads.iter_mut().zip(ran) {
            thread.cpu_ns += SECOND / 100 * pct;
        }
        wire
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    fn two_ticks(cores: Vec<CoreWire>, busy: &[u64], ran: &[u64]) -> (Reducer, MakepadOsSnapshotWire, Snapshot) {
        let first = machine(cores);
        let second = second_tick(first.clone(), busy, ran);
        let mut reducer = Reducer::default();
        reducer.reduce(&first, 1_000_000);
        let snapshot = reducer.reduce(&second, 1_001_003);
        (reducer, second, snapshot)
    }

    fn process(snapshot: &Snapshot, pid: u32) -> &ProcInfo {
        snapshot.processes.iter().find(|p| p.meta.key.pid == pid).unwrap()
    }

    #[test]
    fn wire_round_trips_and_checks_its_version() {
        let mut wire = machine(vec![core(0, pal::ARCH_X86_64, pal::CORE_CLASS_BIG)]);
        wire.sys.pkg_temp_mc = Some(-1_500);
        wire.domains[0].thread_names = vec!["a \"quoted\" name".into()];
        assert_eq!(MakepadOsSnapshotWire::parse(wire.to_json().as_bytes()), Ok(wire.clone()));
        let one = MakepadOsDomainThreadsWire { domain: wire.domains[0].clone(), threads: wire.threads.clone() };
        assert_eq!(MakepadOsDomainThreadsWire::parse(one.to_json().as_bytes()), Ok(one));
        assert!(MakepadOsSnapshotWire::parse(br#"{"v":2,"sys":{}}"#).is_err());
        assert!(MakepadOsSnapshotWire::parse(br#"{"v":1}"#).is_err());
        assert!(MakepadOsSnapshotWire::parse(b"{").is_err());
        let minimal = MakepadOsSnapshotWire::parse(br#"{"v":1,"sys":{"new_key":3},"prewarm":null}"#).unwrap();
        assert_eq!((minimal.sys.pkg_temp_mc, minimal.prewarm), (None, None));
    }

    #[test]
    fn x86_cores_and_domains_get_exact_rates() {
        let cores = vec![core(0, pal::ARCH_X86_64, pal::CORE_CLASS_BIG), core(1, pal::ARCH_X86_64, pal::CORE_CLASS_BIG)];
        let (_, _, snapshot) = two_ticks(cores, &[80, 40], &[10, 30, 20, 5, 2]);
        assert_eq!(snapshot.cpu_cores, vec![80.0, 40.0]);
        assert!(close(snapshot.cpu_total, 60.0));
        let telemetry = snapshot.makepados.as_ref().unwrap();
        assert!(telemetry.cores.iter().all(|c| c.label == "x86"));
        assert!(close(process(&snapshot, 1003).cpu_pct, 50.0));
        assert!(close(process(&snapshot, 1007).cpu_pct, 5.0));
        assert!(close(process(&snapshot, WM_PID).cpu_pct, 10.0));
        assert!(close(process(&snapshot, KERNEL_PID).cpu_pct, 2.0));
        assert_eq!((process(&snapshot, 1003).mem_rss, process(&snapshot, 1003).threads), (120 * MB, 2));
        assert_eq!(process(&snapshot, KERNEL_PID).mem_rss, 1_000 * MB - 120 * MB);
        assert_eq!((process(&snapshot, 1007).meta.ppid, process(&snapshot, 1003).meta.ppid), (1003, WM_PID));
        assert_eq!(process(&snapshot, 1007).state, ProcState::Waiting);
        assert!(process(&snapshot, 1003).meta.is_app && !process(&snapshot, WM_PID).meta.is_app);
    }

    #[test]
    fn store_and_network_rates_follow_the_kernel_clock() {
        let first = machine(vec![core(0, pal::ARCH_X86_64, 0)]);
        let mut second = second_tick(first.clone(), &[0], &[]);
        second.sys.uptime_ns += SECOND;
        second.sys.store_read_bytes = 8 * MB;
        second.sys.store_write_bytes = 2 * MB;
        second.sys.net_rx_bytes = 4 * MB;
        let mut reducer = Reducer::default();
        let start = reducer.reduce(&first, 1_000_000);
        assert_eq!(start.disk.value().unwrap().read_per_second, 0.0);
        let snapshot = reducer.reduce(&second, 1_002_000);
        let disk = snapshot.disk.value().unwrap();
        assert!(close(disk.read_per_second, 4e6) && close(disk.write_per_second, 1e6));
        assert!(close(snapshot.net.rx_per_second, 2e6));
        // Identity holds across ticks and the meta is shared.
        assert!(Arc::ptr_eq(&process(&start, 1003).meta, &process(&snapshot, 1003).meta));
        // A restarted kernel clock is a gap, not a spike.
        assert_eq!(reducer.reduce(&first, 1_003_000).disk.value().unwrap().read_per_second, 0.0);
    }

    #[test]
    fn apple_and_rk3399_clusters_are_labelled() {
        let apple = vec![core(0, pal::ARCH_ARM64_APPLE, pal::CORE_CLASS_LITTLE), core(1, pal::ARCH_ARM64_APPLE, pal::CORE_CLASS_BIG), core(2, pal::ARCH_ARM64_APPLE, pal::CORE_CLASS_HARD_RT)];
        let (_, _, snapshot) = two_ticks(apple, &[10, 90, 100], &[]);
        let labels: Vec<_> = snapshot.makepados.as_ref().unwrap().cores.iter().map(|c| (c.label, c.busy_pct.round())).collect();
        assert_eq!(labels, vec![("E", 10.0), ("P", 90.0), ("RT", 100.0)]);
        let telemetry = snapshot.makepados.as_ref().unwrap();
        assert_eq!(telemetry.clusters(), vec![("E", 0, 1), ("P", 1, 1), ("RT", 2, 1)]);
        assert_eq!(telemetry.clocks(), "E 1.80 GHz · P 1.80 GHz · RT 1.80 GHz");
        assert_eq!(telemetry.temperature_mc(), None);

        let mut rk = vec![core(0, pal::ARCH_ARM64_RK3399, pal::CORE_CLASS_LITTLE), core(1, pal::ARCH_ARM64_RK3399, pal::CORE_CLASS_BIG), core(2, pal::ARCH_ARM64_RK3399, pal::CORE_CLASS_BIG)];
        rk[2].online = false;
        let (_, _, snapshot) = two_ticks(rk, &[20, 60, 0], &[]);
        let telemetry = snapshot.makepados.as_ref().unwrap();
        assert_eq!(telemetry.cores.iter().map(|c| c.label).collect::<Vec<_>>(), vec!["A53", "A72", "A72"]);
        assert!(close(snapshot.cpu_total, 40.0), "an offline core is left out of the total");
    }

    #[test]
    fn missing_sensors_stay_unavailable() {
        let mut wire = machine(vec![core(0, pal::ARCH_ARM64_RK3399, pal::CORE_CLASS_LITTLE)]);
        wire.hud = HudWire::default();
        wire.sys.store_free_bytes = None;
        let snapshot = Reducer::default().reduce(&wire, 1_000_000);
        let telemetry = snapshot.makepados.as_ref().unwrap();
        assert_eq!((telemetry.pkg_temp_mc, telemetry.fan_rpm, telemetry.gpu_fps, telemetry.gpu_p95_ms), (None, None, None, None));
        assert_eq!((telemetry.store_free_bytes, telemetry.cores[0].temp_mc), (None, None));
        assert!(matches!(snapshot.gpu_pct, Reading::Unavailable(_)));
        assert!(matches!(snapshot.power_watts, Reading::Unavailable(_)));
    }

    #[test]
    fn inspector_detail_has_arena_and_threads() {
        let cores = vec![core(0, pal::ARCH_ARM64_RK3399, pal::CORE_CLASS_LITTLE), core(1, pal::ARCH_ARM64_RK3399, pal::CORE_CLASS_BIG)];
        let (reducer, wire, snapshot) = two_ticks(cores, &[50, 50], &[0, 30, 20]);
        let key = process(&snapshot, 1003).meta.key;
        let detail = reducer.detail(key, Want { threads: true, ..Want::default() }, &wire, None, 7);
        let Detail::Ready(identity) = detail.identity else { panic!("no identity") };
        assert_eq!((identity.path.as_str(), identity.threads), ("browser", 2));
        assert_eq!(identity.status, "running · domain 3 · first frame 812 ms · 41 crates (30 shared, 11 loaded)");
        let Detail::Ready(memory) = detail.memory else { panic!("no memory") };
        let arena = memory.arena.unwrap();
        assert_eq!((arena.small, arena.live, arena.large, arena.statics), (10 * MB, 40 * MB, 10 * MB, 20 * MB));
        let Detail::Ready(threads) = detail.threads else { panic!("no threads") };
        assert_eq!(threads[0].name, "main · A72(1)");
        assert!(close(threads[0].cpu_pct.unwrap(), 30.0) && close(threads[1].cpu_pct.unwrap(), 20.0));
        let gone = reducer.detail(ProcKey { pid: 1003, start: 1 }, Want::default(), &wire, None, 7);
        assert!(matches!(gone.identity, Detail::Unavailable(_)));
    }

    #[test]
    fn kernel_and_window_manager_are_never_stopped() {
        let mut backend = MakepadOsBackend::new(Source::File(Default::default()));
        let wire = machine(vec![core(0, pal::ARCH_X86_64, 0)]);
        let snapshot = backend.reducer.reduce(&wire, 1_000_000);
        for pid in [KERNEL_PID, WM_PID] {
            assert!(is_protected_pid(pid));
            assert!(backend.signal_verified(process(&snapshot, pid).meta.key, true).is_err());
        }
        assert_eq!(backend.take_stop_request(), None);
        let app = process(&snapshot, 1003).meta.key;
        assert!(!is_protected_pid(app.pid));
        assert_eq!(backend.signal_verified(app, true), Ok(()));
        assert_eq!((backend.take_stop_request(), backend.take_stop_request()), (Some((3, true)), None));
        assert!(backend.signal_verified(ProcKey { pid: 1003, start: 1 }, false).is_err());
    }

    #[test]
    fn prewarm_strip_and_window_manager_messages() {
        let mut jit = machine(Vec::new());
        jit.prewarm.as_mut().unwrap().apps_total = 0;
        let mut jit = Reducer::default().reduce(&jit, 1).makepados.unwrap().jit.clone();
        let strip = prewarm_strip(&jit);
        assert_eq!((strip.text.as_str(), strip.action), ("JIT: 4.2k fns · O3 14/22 (browser)", Some(PrewarmAction::Pause)));
        jit.prewarm_paused = true;
        jit.prewarm_pause_reason = Some("user_paused".into());
        assert_eq!(prewarm_strip(&jit).action, Some(PrewarmAction::Resume));
        jit.prewarm_pause_reason = Some("ui_busy".into());
        let strip = prewarm_strip(&jit);
        assert!(strip.text.ends_with("waiting for the UI") && strip.action == Some(PrewarmAction::Pause));
        jit.prewarm_state = None;
        assert_eq!(prewarm_strip(&jit).action, None);

        assert_eq!(PrewarmAction::Resume.message(), r#"{"prewarm_o3":{"action":"resume"}}"#);
        assert_eq!(focus_domain_message(3), r#"{"wm":{"FocusDomain":{"domain":3}}}"#);
        assert_eq!(stop_domain_message(3, false), r#"{"wm":{"StopDomain":{"domain":3,"force":false}}}"#);
        assert_eq!(reply_error(r#"{"task_action_reply":{"ok":false,"domain":3,"error":"busy"}}"#).as_deref(), Some("busy"));
        assert_eq!(reply_error(r#"{"prewarm_o3_reply":{"ok":true,"data":{}}}"#), None);
    }
}
