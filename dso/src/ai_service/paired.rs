//! The existing dso-ai.py pairing record: authenticate the certificate before
//! sending the bearer. Dial only the instrument identified by the acquisition.
use super::Op;
use makepad_network::{socket_stream::SocketStream, tls};
use makepad_strict_json::{parse, Value};
use std::{env, fs, io::{BufRead, BufReader, Read, Write}, net::{IpAddr,ToSocketAddrs}, path::PathBuf,
    sync::atomic::{AtomicBool,Ordering}, time::Duration};

type Error = (u16, String);
const LIMIT: usize = 1024 * 1024;
const PORT: u16 = crate::api_pair::PORT;

fn config() -> Option<PathBuf> {
    env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(||env::var_os("HOME").map(|v|PathBuf::from(v).join(".config")))
        .map(|root|root.join("makepad-dso/ai.json"))
}
/// What a pairing record may send: 64 digits of a token, 32 of a manual access key, or the
/// scope's security phrase. None of them can end the header line.
fn bearer(key: &str) -> Option<String> {
    if matches!(key.len(),32|64) && key.bytes().all(|b|b.is_ascii_hexdigit()) { return Some(key.into()); }
    makepad_os_core::ota_phrase::normalize_ota_phrase(key).map(|phrase|phrase.as_str().into())
}
fn unavailable(e: impl ToString) -> Error { (503, e.to_string()) }

pub(super) fn request(ip: IpAddr, op: &Op, cancelled: &AtomicBool) -> Result<String, Error> {
    let missing = || (403,"Pair this computer with the connected scope using dso-ai.py pair before controlling the instrument.".to_owned());
    let f = fs::File::open(config().ok_or_else(missing)?).map_err(|_|missing())?;
    let mut record = Vec::new();
    f.take(8193).read_to_end(&mut record).map_err(unavailable)?;
    if record.len() > 8192 { return Err(missing()); }
    let record = parse(&record).map_err(|_|missing())?;
    let field = |key|record.get(key).and_then(Value::as_str).ok_or_else(missing);
    let host=field("host")?; let pin=field("pin")?; let key=field("key")?;
    let key=bearer(key).ok_or_else(missing)?;
    if pin.len()!=64 || !pin.bytes().all(|b|b.is_ascii_hexdigit()) { return Err(missing()); }
    if !(host, PORT).to_socket_addrs().map_err(unavailable)?.any(|addr| addr.ip()==ip) {
        return Err((403,"The connected acquisition and the saved scope pairing name different instruments".into()));
    }
    // Resolve only to establish identity with the acquisition; connect by that
    // exact IP, even if the hostname changes between the check and handshake.
    let host = ip.to_string();
    let (mut stream, cert) = SocketStream::connect_capture(&host, &PORT.to_string()).map_err(unavailable)?;
    let seen = tls::to_hex(&tls::fingerprint(&cert));
    if !tls::constant_time_eq(seen.as_bytes(), pin.to_ascii_lowercase().as_bytes()) {
        return Err((403,"The scope TLS certificate differs from the paired certificate".into()));
    }
    let (path, body, content_type) = match op {
        Op::Status(_) => ("/v1/status".to_owned(), None, "application/json"),
        Op::Call {method,args} => (format!("/v1/call/{method}"),Some(Value::Arr(args.clone()).to_json()),"application/json"),
        Op::Eval(source) => ("/v1/eval".into(),Some(source.clone()),"text/plain; charset=utf-8"),
        _ => return Err((400,"Invalid paired request".into())),
    };
    if cancelled.load(Ordering::Acquire) { return Err((408,"Instrument call cancelled".into())); }
    let timeout=Some(Duration::from_secs(12));
    stream.set_read_timeout(timeout).map_err(unavailable)?;
    stream.set_write_timeout(timeout).map_err(unavailable)?;
    let verb=if body.is_some() {"POST"} else {"GET"};
    let body=body.unwrap_or_default();
    write!(stream,"{verb} {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {key}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",std::net::SocketAddr::new(ip,PORT),body.len()).map_err(unavailable)?;
    stream.write_all(body.as_bytes()).map_err(unavailable)?;
    stream.flush().map_err(unavailable)?;
    response(stream)
}

fn response(input: impl Read) -> Result<String, Error> {
    let mut source=BufReader::new(input);
    let bad = || unavailable("Invalid response from paired instrument");
    let mut header=Vec::new();
    let mut remaining=8192;
    let mut length=None;
    let mut code=None;
    loop {
        header.clear();
        let read=source.by_ref().take(remaining as u64).read_until(b'\n', &mut header).map_err(unavailable)?;
        if read==0 || read>=remaining || !header.ends_with(b"\r\n") {return Err(bad());}
        remaining-=read;
        let line=std::str::from_utf8(&header[..read-2]).map_err(|_|bad())?;
        if code.is_none() {
            let mut fields=line.split_whitespace();
            if !matches!(fields.next(),Some("HTTP/1.1"|"HTTP/1.0")) {return Err(bad());}
            code=Some(fields.next().and_then(|s|s.parse::<u16>().ok()).ok_or_else(bad)?);
        } else if line.is_empty() { break; }
        else {
            let (name,value)=line.split_once(':').ok_or_else(bad)?;
            if name.eq_ignore_ascii_case("Transfer-Encoding") {return Err(bad());}
            if name.eq_ignore_ascii_case("Content-Length") {
                if length.is_some(){return Err(bad());}
                length=Some(value.trim().parse::<usize>().map_err(|_|bad())?);
            }
        }
    }
    let n=length.ok_or_else(bad)?;
    if n>LIMIT {return Err((422,"Response exceeds 1 MiB. Select a smaller instrument result.".into()));}
    let mut body=vec![0;n]; source.read_exact(&mut body).map_err(unavailable)?;
    let code=code.ok_or_else(bad)?;
    if code==200 {String::from_utf8(body).map_err(|_|bad())}
    else {
        let why=parse(&body).ok().and_then(|v|v.get("error")?.as_str().map(str::to_owned))
            .unwrap_or_else(||format!("Instrument returned HTTP {code}"));
        Err((code,why))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_pairing_record_holds_digits_or_the_phrase() {
        for key in ["a".repeat(32),"0B".repeat(32)] { assert_eq!(bearer(&key),Some(key)); }
        assert_eq!(bearer("Abacus ability above\r\nabsorb zoology zucchini").as_deref(),Some("abacus-ability-above-absorb-zoology-zucchini"));
        for key in ["","abacus",&"a".repeat(33),&format!("{}\r\nX: 1","a".repeat(58))] { assert_eq!(bearer(key),None); }
    }
    #[test]
    fn reads_exact_paired_replies_and_preserves_denied_access() {
        assert_eq!(response(&b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\ntrue"[..]).unwrap(),"true");
        let err=response(&b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 19\r\n\r\n{\"error\":\"revoked\"}"[..]).unwrap_err();
        assert_eq!(err,(401,"revoked".into()));
        assert!(response(&b"HTTP/1.1 200 OK\r\nContent-Length: 4000000\r\n\r\n"[..]).is_err());
    }
}
