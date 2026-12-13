//! Apply an instrument's saved power-on view before its first draw. Legacy
//! supervisors opt in through the private on-scope runtime. Desktop tests and
//! managed supervisors can pass explicit paths.
use std::{env, fs::File, io::{self, Read}, path::{Path, PathBuf}};

fn path(option: &str, filename: &str) -> Option<PathBuf> {
    if let Some(value) = env::var_os(option) {
        return (!value.is_empty()).then(|| value.into());
    }
    let local_boot = cfg!(target_os = "linux")
        && env::var("MAKEPAD").as_deref() == Ok("linux_direct")
        && env::var("MAKEPAD_DSO_ADDR").as_deref() == Ok("127.0.0.1:5555");
    local_boot.then(|| Path::new("/etc/makepad-dso").join(filename))
}

pub(super) fn scpi_path() -> Option<PathBuf> {
    if env::var_os("MAKEPAD_DSO_SCPI_APPLIED").as_deref() == Some(std::ffi::OsStr::new("1")) { return None; }
    path("MAKEPAD_DSO_STARTUP_SCPI","startup.scpi")
}

pub(crate) fn splash() -> io::Result<Option<String>> {
    let Some(p) = path("MAKEPAD_DSO_STARTUP_SPLASH","startup.splash") else { return Ok(None); };
    source(&p)
}

pub(super) fn source(p: &Path) -> io::Result<Option<String>> {
    let file = match File::open(p) {
        Ok(f) => f,
        Err(e) if e.kind()==io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut text=String::new();
    file.take(256*1024+1).read_to_string(&mut text)?;
    if text.len() > 256*1024 { return Err(io::Error::new(io::ErrorKind::InvalidData,"Oversized power-on profile")); }
    Ok(Some(text))
}

pub(super) fn apply_scpi(input: &mut std::io::BufReader<std::net::TcpStream>, p: &Path) -> io::Result<()> {
    use super::{invalid, Response};
    use std::io::Write;
    let Some(source) = source(p)? else { return Ok(()); };
    let groups: Vec<_> = source.lines().map(str::trim).filter(|s| !s.is_empty() && !s.starts_with('#')).collect();
    if groups.iter().any(|s| !s.is_ascii() || s.contains('?') || s.contains('\0')) {
        return Err(invalid("Expected ASCII SCPI setter groups in startup.scpi"));
    }
    for (n, group) in groups.iter().enumerate() {
        writeln!(input.get_mut(),"{};:SYST:ERR?;:TRIG:STAT?",group.trim_end_matches(';'))?;
        let mut reply=Response { input, scratch:Vec::new() };
        let error=reply.field(b';')?.to_owned();
        let status=reply.field(b'\n')?;
        if !error.starts_with("0,") || !matches!(status,"AUTO"|"TD"|"WAIT"|"STOP") {
            return Err(invalid(format!("Power-on SCPI group {}: {error} ({status})",n+1)));
        }
    }
    eprintln!("DSO applied {} power-on SCPI groups before acquisition",groups.len());
    Ok(())
}
