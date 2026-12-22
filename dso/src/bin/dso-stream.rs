//! Copy the local instrument's binary waveform stream to stdout (also suitable for ssh -T).
#[cfg(not(target_arch = "wasm32"))]
#[allow(dead_code)]
#[path = "../endpoint.rs"]
mod endpoint;

#[cfg(not(target_arch = "wasm32"))]
use std::{
    fs::File,
    io::{self, Write},
    os::{fd::AsFd, unix::net::UnixStream},
};

#[cfg(not(target_arch = "wasm32"))]
fn request(mut args: impl Iterator<Item = std::ffi::OsString>) -> io::Result<&'static [u8]> {
    Ok(match (args.next(), args.next()) {
        (None, None) => b"",
        (Some(flag), None) if flag == "--extended" => b"DSO2\n",
        (Some(flag), None) if flag == "--channels" => b"DSO2\nDSO3\n",
        (Some(flag), None) if flag == "--logic" => b"DSO2\nDSO3\nDSO4\n",
        (Some(flag), None) if flag == "--phase" => b"DSO2\nDSO3\nDSO5\n",
        (Some(flag), None) if flag == "--phase-logic" => b"DSO2\nDSO3\nDSO4\nDSO5\n",
        (Some(flag), None) if flag == "--settings" => b"DSO2\nDSO3\nDSO6\n",
        (Some(flag), None) if flag == "--analysis" => b"DSO2\nDSO3\nDSO5\nDSO7\n",
        (Some(flag), None) if flag == "--generator" => b"DSO2\nDSO3\nDSOB\n",
        (Some(flag), None) if flag == "--all" => b"DSO2\nDSO3\nDSO4\nDSO5\nDSO6\nDSO7\nDSO8\nDSOA\nDSOB\n",
        _ => return Err(io::Error::new(io::ErrorKind::InvalidInput, "usage: dso-stream [--extended | --channels | --logic | --phase | --phase-logic | --settings | --analysis | --generator | --all]")),
    })
}

#[cfg(target_arch = "wasm32")]
fn main() {
    eprintln!("dso-stream needs the instrument's local socket");
    std::process::exit(2);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> io::Result<()> {
    let request = request(std::env::args_os().skip(1))?;
    let path = endpoint::directory()?.join("stream.sock");
    let mut stream = UnixStream::connect(&path)
        .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
    stream.write_all(request)?;
    // Stdout's text line buffering can hold the tail of a binary frame until the next one.
    let mut output = File::from(io::stdout().as_fd().try_clone_to_owned()?);
    match io::copy(&mut stream, &mut output) {
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        other => other.map(|_| ()),
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generator_metadata_is_opt_in_and_follows_all_legacy_tokens() {
        let flags = |name: &str| request(std::iter::once(name.into())).unwrap();
        assert_eq!(flags("--generator"), b"DSO2\nDSO3\nDSOB\n");
        assert_eq!(flags("--all"), b"DSO2\nDSO3\nDSO4\nDSO5\nDSO6\nDSO7\nDSO8\nDSOA\nDSOB\n");
        assert_eq!(flags("--settings"), b"DSO2\nDSO3\nDSO6\n");
        assert_eq!(request(std::iter::empty()).unwrap(), b"");
    }
}
