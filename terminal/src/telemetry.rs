//! The UI requests samples only while the instruments are visible. A slow
//! host coalesces ticks in the one-slot mailbox, never stalls the UI.
use makepad_widgets::makepad_platform::thread::SignalToUI;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::Arc;

#[derive(Default, Debug)]
pub(crate) struct Process {
    pub pid: u32,
    pub parent: u32,
    pub name: String,
    pub state: String,
    pub cpu: Option<f32>,
    pub memory: u64,
}

#[derive(Default)]
pub(crate) struct Snapshot {
    pub cpu: Option<f32>,
    pub cores: Vec<f32>,
    pub total: u64,
    pub used: u64,
    pub processes: Vec<Process>,
    pub cwd: Option<(u32, std::path::PathBuf)>,
}

impl Snapshot {
    /// Depth-first shell subtree, followed by the remaining CPU leaders.
    pub fn rows(&self, shell: u32) -> Vec<(usize, usize)> {
        let mut children = HashMap::<u32, Vec<usize>>::new();
        let mut stack = Vec::new();
        for (i, p) in self.processes.iter().enumerate().rev() {
            if shell != 0 && p.pid == shell {
                stack.push((i, 1));
            }
            children.entry(p.parent).or_default().push(i);
        }
        let mut seen = HashSet::new();
        let mut rows = Vec::with_capacity(self.processes.len());
        while let Some((i, depth)) = stack.pop() {
            if seen.insert(i) {
                rows.push((i, depth));
                if let Some(kids) = children.get(&self.processes[i].pid) {
                    stack.extend(kids.iter().map(|&i| (i, depth + 1)));
                }
            }
        }
        rows.extend((0..self.processes.len()).filter(|i| !seen.contains(i)).map(|i| (i, 0)));
        rows
    }
}

pub(crate) struct Sampler {
    requests: SyncSender<Option<u32>>,
    pub samples: Receiver<Arc<Snapshot>>,
}

impl Sampler {
    pub fn new() -> std::io::Result<Self> {
        let (requests, rx) = mpsc::sync_channel(1);
        let (tx, samples) = mpsc::sync_channel(1);
        std::thread::Builder::new().name("terminal-sampler".into()).spawn(move || {
            let mut source = Source::default();
            while let Ok(shell) = rx.recv() {
                let mut sample = source.read().unwrap_or_default();
                if let Some(pid) = shell {
                    sample.cwd = shell_cwd(pid).map(|path| (pid, path));
                }
                sample.processes.sort_unstable_by(|a, b| {
                    b.cpu.partial_cmp(&a.cpu).unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| b.memory.cmp(&a.memory)).then_with(|| a.pid.cmp(&b.pid))
                });
                match tx.try_send(Arc::new(sample)) {
                    Ok(()) => SignalToUI::set_ui_signal(),
                    Err(mpsc::TrySendError::Full(_)) => {}
                    Err(mpsc::TrySendError::Disconnected(_)) => break,
                }
            }
        })?;
        Ok(Self { requests, samples })
    }

    pub fn request(&self, shell: Option<u32>) {
        let _ = self.requests.try_send(shell);
    }
}

fn shell_cwd(pid: u32) -> Option<std::path::PathBuf> {
    #[cfg(all(target_os = "linux", not(makepad_os)))]
    { std::fs::read_link(format!("/proc/{pid}/cwd")).ok() }
    #[cfg(all(target_os = "macos", not(makepad_os)))]
    {
        let result = std::process::Command::new("/usr/sbin/lsof")
            .args(["-a", "-p", &pid.to_string(), "-d", "cwd", "-Fn"]).output().ok()?;
        let text = std::str::from_utf8(&result.stdout).ok()?;
        text.lines().find_map(|s| s.strip_prefix('n')).filter(|s| s.starts_with('/')).map(Into::into)
    }
    #[cfg(not(any(all(target_os = "linux", not(makepad_os)), all(target_os = "macos", not(makepad_os)))))]
    { let _ = pid; None }
}

#[derive(Default)]
struct Source {
    #[cfg(any(makepad_os, target_os = "linux", target_os = "macos", windows, test))]
    ticks: HashMap<u64, (u64, u64)>,
    #[cfg(any(makepad_os, target_os = "linux", test))]
    jobs: HashMap<(u64, u64), u64>,
    #[cfg(any(makepad_os, test))]
    uptime: u64,
    #[cfg(makepad_os)]
    buffer: Vec<u8>,
}

impl Source {
    #[cfg(any(makepad_os, target_os = "linux", target_os = "macos", windows, test))]
    fn delta(&mut self, id: u64, total: u64, idle: u64) -> Option<(f32, u64)> {
        let (old, rest) = self.ticks.insert(id, (total, idle))?;
        let span = total.checked_sub(old)?;
        let busy = span.checked_sub(idle.checked_sub(rest)?)?;
        (span > 0).then(|| (100.0 * busy as f32 / span as f32, span))
    }

    #[cfg(all(target_os = "linux", not(makepad_os)))]
    fn read(&mut self) -> Option<Snapshot> {
        use std::fs;
        extern "C" { fn getpagesize() -> i32; }
        // SAFETY: libc's page-size query takes no pointers.
        let page = unsafe { getpagesize() } as u64;
        let mut out = Snapshot::default();
        let stats = fs::read_to_string("/proc/stat").ok()?;
        let mut elapsed = 0;
        let mut count = 0;
        for row in stats.lines().take_while(|r| r.starts_with("cpu")) {
            let mut fields = row.split_whitespace();
            let label = fields.next()?;
            let id = if label == "cpu" { 0 } else { 1 + label[3..].parse::<u64>().ok()? };
            let mut total = 0;
            let mut idle = 0;
            // guest and guest_nice are already included in user and nice.
            for (i, field) in fields.take(8).enumerate() {
                let n = field.parse::<u64>().ok()?;
                total += n;
                if i == 3 || i == 4 { idle += n; }
            }
            if id != 0 { count += 1; }
            if let Some((pct, span)) = self.delta(id, total, idle) {
                if id == 0 { out.cpu = Some(pct); elapsed = span; }
                else { out.cores.push(pct); }
            }
        }
        let mem = fs::read_to_string("/proc/meminfo").ok()?;
        let kb = |key| mem.lines().find(|line| line.starts_with(key))?
            .split_whitespace().nth(1)?.parse::<u64>().ok();
        out.total = kb("MemTotal:")? * 1024;
        out.used = out.total.saturating_sub(kb("MemAvailable:")? * 1024);
        let old = std::mem::take(&mut self.jobs);
        for entry in fs::read_dir("/proc").ok()?.flatten() {
            let Some(pid) = entry.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
            let Ok(stat) = fs::read_to_string(entry.path().join("stat")) else { continue };
            let Some((p, start, ticks)) = linux_process(pid, &stat, page) else { continue };
            let key = (pid as u64, start);
            self.jobs.insert(key, ticks);
            let cpu = old.get(&key).filter(|_| elapsed > 0)
                .map(|&n| ticks.saturating_sub(n) as f32 * count as f32 * 100.0 / elapsed as f32);
            out.processes.push(Process { cpu, ..p });
        }
        Some(out)
    }

    #[cfg(all(target_os = "macos", not(makepad_os)))]
    fn read(&mut self) -> Option<Snapshot> {
        fn command(program: &str, args: &[&str]) -> Option<String> {
            let result = std::process::Command::new(program).args(args).env("LC_ALL", "C").output().ok()?;
            result.status.success().then(|| String::from_utf8_lossy(&result.stdout).into_owned())
        }
        let mut out = Snapshot::default();
        let hw = command("/usr/sbin/sysctl", &["-n", "hw.memsize", "hw.pagesize"])?;
        let mut hw = hw.split_whitespace();
        out.total = hw.next()?.parse().ok()?;
        let page: u64 = hw.next()?.parse().ok()?;
        let vm = command("/usr/bin/vm_stat", &[])?;
        let pages = |key| vm.lines().find(|l| l.starts_with(key))?
            .split_whitespace().last()?.trim_end_matches('.').parse::<u64>().ok();
        out.used = out.total.saturating_sub((pages("Pages free:")? + pages("Pages speculative:")?) * page);
        let ps = command("/bin/ps", &["-axo", "pid=,ppid=,%cpu=,rss=,state=,comm="])?;
        out.processes.extend(ps.lines().filter_map(mac_process));
        // Per-core Mach tick deltas include time spent outside user processes.
        extern "C" {
            fn mach_host_self() -> u32;
            fn mach_port_deallocate(task: u32, name: u32) -> i32;
            fn host_processor_info(host: u32, flavor: i32, cores: *mut u32, info: *mut *mut i32, len: *mut u32) -> i32;
            fn vm_deallocate(task: u32, start: usize, bytes: usize) -> i32;
            static mach_task_self_: u32;
        }
        let (mut count, mut length, mut info) = (0, 0, std::ptr::null_mut());
        // SAFETY: Mach fills three out-parameters for PROCESSOR_CPU_LOAD_INFO.
        // Balance the host send right even when the query fails.
        let rc = unsafe {
            let host = mach_host_self();
            let rc = host_processor_info(host, 2, &mut count, &mut info, &mut length);
            mach_port_deallocate(mach_task_self_, host);
            rc
        };
        if rc == 0 && !info.is_null() {
            // SAFETY: on success the returned mapping spans length integer_t words.
            let words = unsafe { std::slice::from_raw_parts(info, length as usize) };
            for (id, ticks) in words.chunks_exact(4).take(count as usize).enumerate() {
                let total = ticks.iter().map(|&v| v as u32 as u64).sum();
                if let Some((pct, _)) = self.delta(id as u64, total, ticks[2] as u32 as u64) {
                    out.cores.push(pct);
                }
            }
            // SAFETY: release that mapping once, after its final borrow.
            unsafe { vm_deallocate(mach_task_self_, info as usize, std::mem::size_of_val(words)); }
            if !out.cores.is_empty() {
                out.cpu = Some(out.cores.iter().sum::<f32>() / out.cores.len() as f32);
            }
        }
        Some(out)
    }

    #[cfg(all(windows, not(makepad_os)))]
    fn read(&mut self) -> Option<Snapshot> {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetSystemTimes(idle: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
            fn GlobalMemoryStatusEx(info: *mut u64) -> i32;
        }
        let (mut idle, mut kernel, mut user) = (0, 0, 0);
        let mut info = [0u64; 8];
        info[0] = 64;
        // SAFETY: FILETIME occupies 8 bytes. MEMORYSTATUSEX is two DWORDs
        // followed by seven DWORDLONGs, with dwLength initialized above.
        unsafe {
            if GetSystemTimes(&mut idle, &mut kernel, &mut user) == 0
                || GlobalMemoryStatusEx(info.as_mut_ptr()) == 0 { return None; }
        }
        Some(Snapshot {
            cpu: self.delta(0, kernel + user, idle).map(|p| p.0),
            total: info[1], used: info[1].saturating_sub(info[2]), ..Snapshot::default()
        })
    }

    #[cfg(not(any(makepad_os, target_os = "linux", target_os = "macos", windows)))]
    fn read(&mut self) -> Option<Snapshot> { None }

    #[cfg(makepad_os)]
    fn read(&mut self) -> Option<Snapshot> {
        extern "C" { fn mkp_sys_snapshot(out_buf: *mut u8, out_cap: usize) -> i64; }
        if self.buffer.is_empty() { self.buffer.resize(65536, 0); }
        loop {
            // SAFETY: the resident host writes up to the supplied capacity.
            let n = unsafe { mkp_sys_snapshot(self.buffer.as_mut_ptr(), self.buffer.len()) };
            if n == -28 {
                let len = self.buffer.len();
                self.buffer.try_reserve(len).ok()?;
                self.buffer.resize(len.checked_mul(2)?, 0);
                continue;
            }
            let root = makepad_strict_json::parse(self.buffer.get(..usize::try_from(n).ok()?)?).ok()?;
            return self.domains(&root);
        }
    }

    #[cfg(any(makepad_os, test))]
    fn domains(&mut self, root: &makepad_strict_json::Value) -> Option<Snapshot> {
        use makepad_strict_json::Value;
        fn number(v: &Value, k: &str) -> Option<u64> { v.get(k)?.as_u64() }
        fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
            v.get(k).and_then(Value::as_arr).unwrap_or(&[])
        }
        if number(root, "v")? != 1 { return None; }
        let sys = root.get("sys")?;
        let uptime = number(sys, "uptime_ns")?;
        let elapsed = uptime.saturating_sub(self.uptime);
        if uptime < self.uptime { self.ticks.clear(); self.jobs.clear(); }
        self.uptime = uptime;
        let mut out = Snapshot::default();
        out.total = number(sys, "total_ram_bytes")?;
        out.used = out.total.saturating_sub(number(sys, "free_ram_bytes")?);
        for core in list(root, "cores") {
            if core.get("online").and_then(Value::as_bool) != Some(true) { continue; }
            let idle = number(core, "idle_ns")?;
            if let Some((pct, _)) = self.delta(number(core, "core_id")?, number(core, "busy_ns")? + idle, idle) {
                out.cores.push(pct);
            }
        }
        if !out.cores.is_empty() {
            out.cpu = Some(out.cores.iter().sum::<f32>() / out.cores.len() as f32);
        }
        let previous = std::mem::take(&mut self.jobs);
        let mut times = HashMap::new();
        for t in list(root, "threads") {
            let tid = number(t, "tid")?;
            let ns = number(t, "cpu_ns")?;
            self.jobs.insert((tid, 0), ns);
            if let Some(old) = previous.get(&(tid, 0)) {
                times.insert(tid, ns.saturating_sub(*old));
            }
        }
        for d in list(root, "domains") {
            let mut times = list(d, "thread_tids").iter().filter_map(Value::as_u64)
                .filter_map(|id| times.get(&id)).peekable();
            let cpu = (elapsed > 0 && times.peek().is_some())
                .then(|| times.sum::<u64>() as f32 * 100.0 / elapsed as f32);
            out.processes.push(Process {
                pid: 1000 + number(d, "id")? as u32,
                parent: 1000 + number(d, "parent").unwrap_or(0) as u32,
                name: d.get("package")?.as_str()?.to_owned(),
                state: d.get("state")?.as_str()?.to_owned(), cpu,
                memory: number(d, "arena_committed").unwrap_or(0) + number(d, "static_committed").unwrap_or(0),
            });
        }
        Some(out)
    }
}

#[cfg(any(all(target_os = "linux", not(makepad_os)), test))]
fn linux_process(pid: u32, stat: &str, page: u64) -> Option<(Process, u64, u64)> {
    let (head, rest) = stat.rsplit_once(')')?;
    let name = head.split_once('(')?.1.to_string();
    let mut fields = rest.split_whitespace();
    let state = fields.next()?.to_string();
    let parent = fields.next()?.parse().ok()?;
    let user = fields.nth(9)?.parse::<u64>().ok()?;
    let ticks = user + fields.next()?.parse::<u64>().ok()?;
    let start = fields.nth(6)?.parse().ok()?;
    let memory = fields.nth(1)?.parse::<u64>().ok()? * page;
    Some((Process { pid, parent, name, state, memory, cpu: None }, start, ticks))
}

#[cfg(any(all(target_os = "macos", not(makepad_os)), test))]
fn mac_process(line: &str) -> Option<Process> {
    let mut fields = line.split_whitespace();
    let pid = fields.next()?.parse().ok()?;
    let parent = fields.next()?.parse().ok()?;
    let cpu = fields.next()?.parse().ok();
    let memory = fields.next()?.parse::<u64>().ok()? * 1024;
    let state = fields.next()?.to_string();
    let path = fields.collect::<Vec<_>>().join(" ");
    let name = path.rsplit('/').next()?.to_string();
    Some(Process { pid, parent, name, state, cpu, memory })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_rows_and_tree() {
        let mac = mac_process("12 10 2.4 512 S+ /bin/helper app").unwrap();
        assert_eq!((mac.name.as_str(), mac.memory), ("helper app", 524288));
        let (job, start, ticks) = linux_process(10,
            "10 (shell ) job) R 1 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24", 4096).unwrap();
        assert_eq!((job.name.as_str(), job.parent, start, ticks, job.memory), ("shell ) job", 1, 22, 29, 98304));
        let sample = Snapshot { processes: vec![mac, job, Process::default()], ..Snapshot::default() };
        assert_eq!(sample.rows(10), vec![(1, 1), (0, 2), (2, 0)]);
    }

    #[test]
    fn resident_deltas_exclude_offline_cores() {
        let mut source = Source::default();
        let read = |stamp, busy, idle, ns| makepad_strict_json::parse(format!(r#"{{
            "v":1,"sys":{{"total_ram_bytes":90,"free_ram_bytes":20,"uptime_ns":{stamp}}},
            "cores":[{{"online":true,"core_id":0,"busy_ns":{busy},"idle_ns":{idle}}},{{"online":false}}],
            "threads":[{{"tid":1,"cpu_ns":{ns}}}],
            "domains":[{{"id":3,"package":"editor","state":"running","thread_tids":[1],"arena_committed":9}}]
        }}"#).as_bytes()).unwrap();
        let first = source.domains(&read(100, 25, 75, 4)).unwrap();
        assert!(first.cpu.is_none());
        let next = source.domains(&read(200, 80, 120, 25)).unwrap();
        assert_eq!((next.cpu, next.used, next.cores.len()), (Some(55.0), 70, 1));
        assert_eq!((next.processes[0].pid, next.processes[0].cpu), (1003, Some(21.0)));
    }
}
