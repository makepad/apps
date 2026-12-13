//! One fresh LCD scanout through the running DSO's owner-only Makepad endpoint.
use makepad_micro_serde::{DeJson, JsonValue};
use makepad_remote::{
    frame::{kind, write_frame},
    hello::{self, Hello},
};
use makepad_zune_png::{
    makepad_zune_core::{bytestream::ZCursor, options::DecoderOptions},
    PngDecoder,
};
use std::{
    fs,
    io::{self, Read},
    os::unix::{fs::DirBuilderExt, net::UnixStream},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const MAX_PNG: usize = 4 * 1024 * 1024;
const MAX_REPORT: usize = 16 * 1024;
const DIMENSIONS: (usize, usize) = (1024, 600);
const TIMEOUT: Duration = Duration::from_secs(10);

fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
fn peer(socket: &UnixStream) -> io::Result<(u32, u32)> {
    use std::os::fd::AsRawFd;
    unsafe extern "C" {
        fn getsockopt(fd: i32, level: i32, name: i32, data: *mut u32, len: *mut u32) -> i32;
    }
    let mut cred = [0u32; 3];
    let mut len = 12u32;
    // Linux SOL_SOCKET / SO_PEERCRED returns struct ucred { pid, uid, gid }.
    if unsafe { getsockopt(socket.as_raw_fd(), 1, 17, cred.as_mut_ptr(), &mut len) } != 0 {
        return Err(io::Error::last_os_error());
    }
    if len != 12 || cred[0] == 0 {
        return Err(invalid("Missing runtime peer credentials"));
    }
    Ok((cred[0], cred[1]))
}

struct RequestDir(PathBuf);
impl RequestDir {
    fn new(base: &Path) -> io::Result<Self> {
        let mut random = [0u8; 8];
        fs::File::open("/dev/urandom")?.read_exact(&mut random)?;
        let path = base.join(format!("shot-{:016x}", u64::from_ne_bytes(random)));
        fs::DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }
}
impl Drop for RequestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
fn connect_owner() -> io::Result<(makepad_remote::carrier::Carrier, UnixStream, u32)> {
    use makepad_remote::carrier::unix;
    use std::os::unix::fs::MetadataExt;
    let dir = super::endpoint::directory()?;
    // Opening the private control socket without a command identifies its owner
    // through the kernel. Release it immediately so other controls can proceed.
    let owner =
        peer(&UnixStream::connect(dir.join("control.sock")).map_err(|e| {
            io::Error::other(format!("Running DSO control socket unavailable: {e}"))
        })?)?;
    if owner.1 != fs::metadata(dir)?.uid() {
        return Err(invalid("DSO control peer has the wrong owner"));
    }
    let (remote, _) = unix::paths(owner.0);
    let (carrier, socket) = unix::dial(&remote)
        .map_err(|e| io::Error::other(format!("DSO inspection socket unavailable: {e}")))?;
    if peer(&socket)? != owner {
        return Err(invalid(
            "Inspection and DSO control sockets have different owners",
        ));
    }
    Ok((carrier, socket, owner.0))
}
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
pub(super) fn run() -> io::Result<()> {
    use std::{io::Write, sync::mpsc, thread};
    // A full Unix listener backlog can stall connect before a socket deadline
    // can be installed. Create the request directory only after both connects.
    let (tx, rx) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("screenshot-connect".into())
        .spawn(move || {
            let _ = tx.send(connect_owner());
        })?;
    let (carrier, socket, pid) = rx.recv_timeout(Duration::from_secs(2)).map_err(|_| {
        io::Error::new(
            io::ErrorKind::TimedOut,
            "Timed out connecting to the running DSO",
        )
    })??;
    let base = makepad_remote::carrier::unix::own_socket_dir()?;
    let bytes = capture(&base, carrier, socket, pid)?;
    io::stdout().lock().write_all(&bytes)
}

fn capture(
    base: &Path,
    mut carrier: makepad_remote::carrier::Carrier,
    socket: UnixStream,
    pid: u32,
) -> io::Result<Vec<u8>> {
    let dir = RequestDir::new(base)?;
    let path = dir.0.join("panel.png");
    let path_text = path
        .to_str()
        .filter(|s| {
            s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"/._-".contains(&c))
        })
        .ok_or_else(|| invalid("Invalid private capture directory"))?;
    let deadline = Instant::now() + TIMEOUT;
    carrier.reader.deadline = Some(deadline);
    socket.set_read_timeout(Some(Duration::from_millis(250)))?;
    socket.set_write_timeout(Some(Duration::from_secs(1)))?;
    let me = Hello {
        major: hello::PROTO_MAJOR,
        minor: hello::PROTO_MINOR,
        role: "client".into(),
        name: "dso-screenshot".into(),
        link_id: format!("capture-{}", std::process::id()),
        ..Default::default()
    };
    let remote = hello::client_handshake(&mut carrier.reader, &mut *carrier.writer, &me)
        .map_err(|e| io::Error::other(format!("DSO inspection handshake failed: {e:?}")))?;
    if remote.serving_pid != 0 && remote.serving_pid != pid {
        return Err(invalid("Inspection process changed during capture"));
    }
    write_frame(&mut *carrier.writer, 1, kind::OPEN, 0, b"cmd\n")?;
    let mut opened = false;
    let mut report = Vec::new();
    for _ in 0..128 {
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Timed out waiting for LCD scanout",
            ));
        }
        let frame = carrier.reader.next()?;
        match (frame.chan, frame.kind) {
            (ch, kind::PING) => {
                write_frame(&mut *carrier.writer, ch, kind::PONG, 0, &frame.payload)?
            }
            (1, kind::OK) if !opened => {
                opened = true;
                write_frame(
                    &mut *carrier.writer,
                    1,
                    kind::DATA,
                    0,
                    format!("cap scanout png={path_text} timeout=6000\n").as_bytes(),
                )?;
            }
            (1, kind::DATA) if opened => {
                if report.len() + frame.payload.len() > MAX_REPORT {
                    return Err(invalid("Oversized scanout report"));
                }
                report.extend_from_slice(&frame.payload);
                if report.ends_with(b"\n")
                    && report
                        .split(|c| *c == b'\n')
                        .any(|l| l.starts_with(b"{\"end\":"))
                {
                    verify_report(
                        std::str::from_utf8(&report).map_err(io::Error::other)?,
                        path_text,
                    )?;
                    let mut data = Vec::new();
                    let file = fs::File::open(&path)?;
                    let meta = file.metadata()?;
                    if !meta.is_file() || meta.len() > MAX_PNG as u64 {
                        return Err(invalid("Invalid native scanout file"));
                    }
                    file.take(MAX_PNG as u64 + 1).read_to_end(&mut data)?;
                    verify_png(&data)?;
                    return Ok(data);
                }
            }
            (1, kind::CLOSE) => {
                return Err(invalid("Native scanout channel closed before completion"))
            }
            _ => {}
        }
    }
    Err(invalid("Incomplete scanout report"))
}

fn verify_report(report: &str, path: &str) -> io::Result<()> {
    let (mut live, mut display, mut file, mut end) = (false, false, false, false);
    for line in report.lines() {
        if line.starts_with('{') {
            let meta = JsonValue::deserialize_json(line)
                .map_err(|_| invalid("Malformed scanout status"))?;
            if let Some(reason) = meta.get("err").and_then(|v| v.as_str()) {
                return Err(io::Error::other(format!("Native scanout: {reason}")));
            }
            if meta.get("measured").and_then(|v| v.as_str()) == Some("cap scanout") {
                live = meta.get("source").and_then(|v| v.as_str()) == Some("live");
            }
            if let Some(command) = meta.get("end") {
                end = command.as_str() == Some("cap");
            }
        } else if line.starts_with("scanout ") {
            let mut parts = line.split_ascii_whitespace().skip(1);
            display = parts.next().is_some_and(|s| s.ends_with("-DSI-1"))
                && parts.next() == Some("1024x600");
        } else if let Some(p) = line.strip_prefix("scanout: ") {
            file = p == path;
        }
    }
    if live && display && file && end {
        Ok(())
    } else {
        Err(invalid(
            "Missing a fresh 1024×600 Rigol LCD scanout for this request",
        ))
    }
}

fn verify_png(data: &[u8]) -> io::Result<()> {
    // Bound the dimensions before the decoder allocates. The native scanout is RGBA8.
    if data.len() < 45
        || data.len() > MAX_PNG
        || !data.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
        || data[16..20] != (DIMENSIONS.0 as u32).to_be_bytes()
        || data[20..24] != (DIMENSIONS.1 as u32).to_be_bytes()
        || data[24..29] != [8, 6, 0, 0, 0]
        || !data.ends_with(b"\0\0\0\0IEND\xaeB\x60\x82")
    {
        return Err(invalid("Invalid or incomplete 1024×600 native PNG"));
    }
    let opts = DecoderOptions::new_safe()
        .set_max_width(DIMENSIONS.0)
        .set_max_height(DIMENSIONS.1)
        .set_strict_mode(true);
    let mut decoder = PngDecoder::new_with_options(ZCursor::new(data), opts);
    let pixels = decoder
        .decode_raw()
        .map_err(|e| io::Error::other(format!("Invalid scanout PNG: {e:?}")))?;
    if decoder.dimensions() != Some(DIMENSIONS) || pixels.len() != DIMENSIONS.0 * DIMENSIONS.1 * 4 {
        return Err(invalid("Incomplete scanout pixels"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_remote::{carrier::Carrier, frame::FrameReader};
    use makepad_zune_png::{
        makepad_zune_core::{bit_depth::BitDepth, colorspace::ColorSpace, options::EncoderOptions},
        PngEncoder,
    };
    fn picture() -> Vec<u8> {
        let (w, h) = DIMENSIONS;
        let pixels = (0..w * h)
            .flat_map(|p| [37, (p % 251) as u8, (p / w) as u8, 255])
            .collect::<Vec<_>>();
        let mut out = Vec::new();
        let options = EncoderOptions::default()
            .set_width(w)
            .set_height(h)
            .set_colorspace(ColorSpace::RGBA)
            .set_depth(BitDepth::Eight);
        PngEncoder::new(&pixels, options).encode(&mut out).unwrap();
        out
    }
    fn report(path: &str) -> String {
        format!("{{\"measured\":\"cap scanout\",\"source\":\"live\"}}\nscanout card0-DSI-1 1024x600 B8G8R8A8_UNORM: 1:1 blit\nscanout: {path}\n{{\"end\":\"cap\",\"ms\":19}}\n")
    }
    #[test]
    fn native_report_and_png_require_matching_output_request_and_complete_pixels() {
        let path = "/tmp/example.png";
        let good = report(path);
        verify_report(&good, path).unwrap();
        for bad in [
            good.replace("DSI-1", "HDMI-1"),
            good.replace("live", "replay"),
            good.replace(path, "/tmp/other.png"),
            good.replace("\"end\":\"cap\"", "\"end\":\"grab\""),
            good.replace("scanout:", "{\"err\":\"no present\"}\nscanout:"),
        ] {
            assert!(verify_report(&bad, path).is_err());
        }
        let mut png = picture();
        verify_png(&png).unwrap();
        assert!(verify_png(&png[..png.len() - 1]).is_err());
        let i = png.windows(4).position(|w| w == b"IDAT").unwrap() + 8;
        png[i] ^= 1;
        assert!(verify_png(&png).is_err());
    }
    #[test]
    fn isolated_scanout_returns_only_its_fresh_display_and_cleans_both_capture_files() {
        let root = RequestDir::new(Path::new("/tmp")).unwrap();
        let img = picture();
        let expect = img.clone();
        let (socket, other) = UnixStream::pair().unwrap();
        let mut read = FrameReader::new(Box::new(other.try_clone().unwrap()));
        let mut write = other;
        let server = std::thread::spawn(move || {
            let hello = Hello {
                major: 1,
                role: "endpoint".into(),
                serving_pid: 11,
                ..Default::default()
            };
            hello::server_handshake(&mut read, &mut write, &hello).unwrap();
            let open = read.next().unwrap();
            assert_eq!((open.kind, open.payload), (kind::OPEN, b"cmd\n".to_vec()));
            write_frame(&mut write, 1, kind::OK, 0, b"cmd/1").unwrap();
            let request = read.next().unwrap();
            let text = std::str::from_utf8(&request.payload).unwrap();
            let path = text
                .strip_prefix("cap scanout png=")
                .unwrap()
                .strip_suffix(" timeout=6000\n")
                .unwrap();
            fs::write(path, &img).unwrap();
            fs::write(
                Path::new(path).with_extension("frame.png"),
                b"desktop comparison",
            )
            .unwrap();
            let lines = report(path);
            let (a, b) = lines.as_bytes().split_at(37);
            write_frame(&mut write, 0, kind::PING, 0, &[0; 8]).unwrap();
            assert_eq!(read.next().unwrap().kind, kind::PONG);
            write_frame(&mut write, 1, kind::DATA, 0, a).unwrap();
            write_frame(&mut write, 1, kind::DATA, 0, b).unwrap();
        });
        let carrier = Carrier {
            reader: FrameReader::new(Box::new(socket.try_clone().unwrap())),
            writer: Box::new(socket.try_clone().unwrap()),
            shutdown: Box::new(|| {}),
        };
        let png = capture(&root.0, carrier, socket, 11).unwrap();
        server.join().unwrap();
        assert_eq!(png, expect);
        assert!(fs::read_dir(&root.0).unwrap().next().is_none());
    }
}
