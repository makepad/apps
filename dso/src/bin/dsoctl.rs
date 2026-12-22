//! Feed Splash on stdin, or pass one expression. The socket belongs to the logged-in user.
#[cfg(not(target_arch = "wasm32"))]
#[allow(dead_code)]
#[path = "../endpoint.rs"]
mod endpoint;
#[cfg(any(all(target_os = "linux", target_arch = "aarch64"), test))]
#[path = "dsoctl/continuity.rs"]
mod continuity;
#[cfg(any(all(target_os = "linux", target_arch = "aarch64"), test))]
#[path = "dsoctl/scanout.rs"]
mod scanout;
#[cfg(any(all(target_os = "linux", target_arch = "aarch64"), test))]
#[cfg_attr(not(all(target_os = "linux", target_arch = "aarch64")), allow(dead_code))]
#[path = "dsoctl/viewer.rs"]
mod viewer;
#[cfg(not(target_arch = "wasm32"))]
#[path = "dsoctl/guide.rs"]
mod guide;
#[cfg(not(target_arch = "wasm32"))]
use std::{io::{self, Read, Write}, net::Shutdown, os::unix::net::UnixStream};

#[cfg(not(target_arch = "wasm32"))]
#[allow(dead_code)]
#[path = "../network_admin.rs"]
mod network_admin;
#[cfg(not(target_arch = "wasm32"))]
#[path = "../network_admin/host.rs"]
mod network_host;

#[cfg(not(target_arch = "wasm32"))]
#[allow(dead_code)]
#[path = "../api_pair.rs"]
mod api_pair;

#[cfg(target_arch = "wasm32")]
fn main() {
    eprintln!("dsoctl needs the instrument's local socket");
    std::process::exit(2);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().skip(1).eq(["--ai-pair"]) {
        println!("{}", api_pair::pair(&api_pair::directory())?);
        return Ok(());
    }
    if std::env::args().skip(1).eq(["--ai-revoke"]) {
        api_pair::revoke_all(&api_pair::directory())?;
        return Ok(());
    }
    if std::env::args().skip(1).eq(["--network-admin-version"]) {
        println!("makepad-dso-network-v1");
        return Ok(());
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    if std::env::args().skip(1).eq(["--internal-viewer-control"]) {
        if !std::path::Path::new("/oos/makepad-dso/node.enabled").is_file() { return Err("worker disabled".into()); }
        return viewer::serve().map_err(Into::into);
    }
    if std::env::args().skip(1).eq(["--internal-network-admin"]) {
        #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
        if std::path::Path::new("/oos/makepad-dso/node.enabled").is_file() {
            // A worker failure must never delay the instrument or its network control.
            let mount = include_str!("../../tools/rigol-node-mount.sh");
            let start = include_str!("../../tools/rigol-node-start.sh");
            let window = include_str!("../../tools/rigol-window-mount.sh");
            let launcher = include_str!("../../tools/rigol-dso-window.sh");
            std::thread::spawn(|| {
                if let Err(e) = viewer::serve() { eprintln!("DSO desktop controls: {e}"); }
            });
            let bootstrap = format!("(\n{mount}\n) && {{\n(\n{window}\n) <<'DSO_LAUNCH' &\n{launcher}DSO_LAUNCH\n{start}\n}}");
            if let Err(e) = std::process::Command::new("/bin/sh")
                .env("DSO_NETWORK_PID", std::process::id().to_string())
                .args(["-c", &bootstrap])
                .stdin(std::process::Stdio::null()).spawn() {
                eprintln!("Rigol worker startup: {e}");
            }
        }
        return network_host::serve().map_err(Into::into);
    }
    if std::env::args().nth(1).as_deref() == Some("--internal-continuity-pulse") {
        #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
        return Ok(continuity::run()?);
        #[cfg(not(all(target_os = "linux", target_arch = "aarch64")))]
        return Err("Continuity sound requires the on-scope PWM device".into());
    }
    if std::env::args().nth(1).as_deref() == Some("--screenshot") {
        if std::env::args().nth(2).is_some() {
            return Err("usage: dso screenshot".into());
        }
        #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
        return scanout::run().map_err(Into::into);
        #[cfg(not(all(target_os = "linux", target_arch = "aarch64")))]
        return Err("Native scanout is available on the Rigol. Run dso screenshot in its shell.".into());
    }
    if std::env::args().skip(1).eq(["--boot-profile-version"]) {
        println!("makepad-dso-startup-v1");
        return Ok(());
    }
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let mut source = match guide::command(&args)? {
        guide::Command::Print(text) => return Ok(io::stdout().lock().write_all(text.as_bytes())?),
        guide::Command::Restore => guide::SHIPPING_PANEL.to_owned(),
        guide::Command::Eval(words) => words.join(" "),
    };
    if source.is_empty() {
        io::stdin().take(endpoint::MAX_SOURCE as u64 + 1).read_to_string(&mut source)?;
    }
    if source.is_empty() || source.len() > endpoint::MAX_SOURCE { return Err("provide up to 256 KiB of Splash source".into()); }
    let mut stream = UnixStream::connect(endpoint::directory()?.join("control.sock"))?;
    stream.set_read_timeout(Some(endpoint::CONTROL_REPLY_TIMEOUT))?;
    stream.write_all(source.as_bytes())?;
    stream.shutdown(Shutdown::Write)?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    if let Some(value) = response.strip_prefix("OK\n") { print!("{value}"); Ok(()) }
    else { Err(response.trim_start_matches("ERR\n").trim().to_owned().into()) }
}
