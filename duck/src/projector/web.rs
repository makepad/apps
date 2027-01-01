//! Which pages may be shown. A model, or a page that sends the browser elsewhere, gets public addresses
//! of the web only; what somebody typed into the address bar may also be on the local network.
//!
//! This looks at the address alone. A public name that leads to a private address is not seen here.
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Names that are never public, with everything below them.
const PRIVATE_NAMES: [&str; 9] = ["localhost", "local", "internal", "intranet", "lan", "home", "corp", "home.arpa", "test"];
/// A longer address is no address that somebody means.
const LONGEST: usize = 2048;

/// An address in its parts, as far as they matter here.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Address {
    is_secure: bool,
    host: Host,
    port: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Host {
    Name(String),
    Ip(IpAddr),
}

/// Whether anybody on the internet can reach it.
fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_broadcast() || ip.is_documentation() || ip.is_multicast()
        || a == 0 || a >= 240
        // Shared by a provider's customers, for protocols, and for measuring.
        || a == 100 && b & 0xc0 == 64 || (a, b, c) == (192, 0, 0) || a == 198 && b & 0xfe == 18)
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    let [a, b, ..] = ip.segments();
    // Only this block is given out. In it: tunnels, which hide another address, and documentation.
    a & 0xe000 == 0x2000 && a != 0x2002 && !(a == 0x2001 && (b < 0x200 || b == 0xdb8)) && a & 0xfff0 != 0x3ff0
}

impl Address {
    fn read(url: &str) -> Result<Self, String> {
        if url.len() > LONGEST {
            return Err("the address is too long".into());
        }
        // Browsers drop or turn round some of these, so that they would read another address than this does.
        if url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
            return Err("the address has a space, a backslash or a hidden character in it".into());
        }
        let Some((scheme, rest)) = url.split_once(':') else { return Err("the address must begin with https:// or http://".into()) };
        let is_secure = scheme.eq_ignore_ascii_case("https");
        if !is_secure && !scheme.eq_ignore_ascii_case("http") {
            return Err(format!("only https:// and http:// pages can be shown, not {}:", scheme.chars().take(20).collect::<String>()));
        }
        let Some(rest) = rest.strip_prefix("//") else { return Err("the address must begin with https:// or http://".into()) };
        let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
        if authority.contains('@') {
            return Err("an address with a user name in it is not shown".into());
        }
        let (host, port) = match authority.strip_prefix('[') {
            Some(v6) => {
                let (ip, port) = v6.split_once(']').ok_or("the address has half a bracket")?;
                (Host::Ip(IpAddr::V6(ip.parse().map_err(|_| "the address is no IPv6 address")?)), port.strip_prefix(':').or(port.is_empty().then_some("")).ok_or("the address has no port that can be read")?)
            }
            None => {
                let (host, port) = authority.split_once(':').unwrap_or((authority, ""));
                (Host::read(host)?, port)
            }
        };
        let port = match port {
            "" if is_secure => 443,
            "" => 80,
            port => port.bytes().all(|b| b.is_ascii_digit()).then(|| port.parse().ok()).flatten().ok_or("the address has no port that can be read")?,
        };
        Ok(Self { is_secure, host, port })
    }

    fn is_public(&self) -> bool {
        match &self.host {
            Host::Ip(IpAddr::V4(ip)) => is_public_v4(*ip),
            Host::Ip(IpAddr::V6(ip)) => is_public_v6(*ip),
            Host::Name(name) => name.contains('.') && !PRIVATE_NAMES.iter().any(|private| name.strip_suffix(private).is_some_and(|before| before.is_empty() || before.ends_with('.'))),
        }
    }
}

impl Host {
    fn read(text: &str) -> Result<Self, String> {
        let name = text.strip_suffix('.').unwrap_or(text).to_ascii_lowercase();
        // Letters of other scripts are written in their ASCII form (xn--) where they are meant.
        if name.is_empty() || name.split('.').any(str::is_empty) || !name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_')) {
            return Err("the address has no host that can be read".into());
        }
        // A browser reads a last part that is a number as an IPv4 address, in some ways to write one that
        // look like none (2130706433, 0x7f.1). Only the plain way passes here.
        let last = name.rsplit('.').next().unwrap_or_default();
        if last.bytes().all(|b| b.is_ascii_digit()) || last.starts_with("0x") {
            return name.parse().map(|ip| Self::Ip(IpAddr::V4(ip))).map_err(|_| "the address is a number that is no plain IPv4 address".into());
        }
        Ok(Self::Name(name))
    }
}

/// Whether a model may show this page: the reason if not.
pub fn check_public(url: &str) -> Result<(), String> {
    if Address::read(url)?.is_public() { Ok(()) } else { Err("this address is on this computer or its local network; only public pages can be shown".into()) }
}

/// What somebody typed, as an address to open. A name alone means its page over https.
pub fn read_typed(text: &str) -> Result<String, String> {
    let text = text.trim();
    let has_scheme = text.split_once("://").is_some_and(|(scheme, _)| scheme.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')));
    if has_scheme {
        return Address::read(text).map(|_| text.into());
    }
    // `javascript:`, `data:` and the like are no host with a port.
    let host = text.split(['/', '?', '#']).next().unwrap_or_default();
    if !host.starts_with('[') && host.split_once(':').is_some_and(|(_, port)| port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit())) {
        return Err("only https:// and http:// pages can be shown".into());
    }
    let url = format!("https://{text}");
    Address::read(&url).map(|_| url)
}

/// Whether a page that was opened with `opened` may go on to `url`. Where that address was typed, its own
/// server may be private; nothing else that is private may be reached from there.
pub fn may_follow(opened: &str, typed: bool, url: &str) -> bool {
    if url == "about:blank" {
        return true;
    }
    let Ok(to) = Address::read(url) else { return false };
    to.is_public() || typed && Address::read(opened).is_ok_and(|from| from.host == to.host)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(ip: u32) -> String {
        format!("http://{}/", Ipv4Addr::from(ip))
    }

    #[test]
    fn a_model_shows_public_pages_only() {
        for good in ["https://example.com", "https://example.com/", "http://example.com:8080/a?b=c#d", "HTTPS://Example.COM/x", "https://sub.example.co.uk./", "https://xn--bcher-kva.example/", "https://example.com/?to=http://localhost/", "https://localhost.example.com/", "https://93.184.215.14/", "https://[2606:4700:4700::1111]/"] {
            assert_eq!(check_public(good), Ok(()), "{good}");
        }
        for bad in [
            "file:///etc/passwd", "javascript:alert(1)", "JavaScript:alert(1)", "data:text/html,<h1>x</h1>", "about:blank", "blob:https://example.com/1", "ftp://example.com/", "view-source:https://example.com",
            "", "example.com", "https:example.com", "https:/example.com", "https://", "https:///etc/passwd", "https://.", "https://a..b/", "//example.com",
            "http://localhost", "http://localhost:8080/", "http://LOCALHOST./", "http://a.localhost/", "http://printer.local/", "http://router.lan", "http://intranet/", "http://nas.home.arpa/", "http://metadata.google.internal/",
            "http://127.0.0.1/", "http://127.1/", "http://2130706433/", "http://0x7f000001/", "http://0x7f.0.0.1/", "http://0177.0.0.1/", "http://0/", "http://192.0.2.7/",
            "http://[::1]/", "http://[::]/", "http://[::ffff:127.0.0.1]/", "http://[fe80::1]/", "http://[fd00::1]/", "http://[2002:7f00:1::]/", "http://[2001:db8::1]/", "http://[64:ff9b::7f00:1]/", "http://[::1", "http://[::1]x/",
            "https://example.com@localhost/", "https://user:word@example.com/", "https://example.com\\@localhost/", " https://example.com", "https://exa\tmple.com/", "java\nscript:alert(1)", "https://example.com:99999/", "https://example.com:+80/", "https://127%2e0.0.1/", "https://ex\u{200b}ample.com/", "https://①②⑦.⓪.⓪.①/",
        ] {
            assert!(check_public(bad).is_err(), "{bad:?}");
        }
        // The private blocks from end to end, and what borders on them.
        for (first, bits) in [([10, 0], 8), ([172, 16], 12), ([192, 168], 16), ([169, 254], 16), ([100, 64], 10), ([198, 18], 15)] {
            let first = u32::from_be_bytes([first[0], first[1], 0, 0]);
            let last = first | u32::MAX >> bits;
            for (ip, public) in [(first - 1, true), (first, false), (first + 1, false), (last, false), (last + 1, true)] {
                assert_eq!(check_public(&on(ip)).is_ok(), public, "{}", Ipv4Addr::from(ip));
            }
        }
        for ip in [0, 1, 0xe000_0000, u32::MAX] {
            assert!(check_public(&on(ip)).is_err(), "{}", Ipv4Addr::from(ip));
        }
        assert!(check_public(&format!("https://example.com/{}", "a".repeat(LONGEST))).is_err());
    }

    #[test]
    fn what_is_typed_may_be_near_but_is_still_a_page() {
        for (typed, url) in [
            (" example.com ", "https://example.com"), ("example.com:8080/a", "https://example.com:8080/a"), ("http://localhost:8010/", "http://localhost:8010/"),
            ("localhost:8010", "https://localhost:8010"), ("https://example.com/?u=https://x.y", "https://example.com/?u=https://x.y"), ("[::1]:80", "https://[::1]:80"),
        ] {
            assert_eq!(read_typed(typed).as_deref(), Ok(url));
        }
        for bad in ["", "   ", "file:///etc/passwd", "javascript:alert(1)", "data:text/html,x", "about:blank", "javascript://example.com/%0aalert(1)", "how do ducks fly", "/etc/passwd", "?x"] {
            assert!(read_typed(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_page_leads_to_no_private_one() {
        let (public, near) = ("https://example.com/", "http://localhost:8010/a");
        assert!(may_follow(public, false, "https://example.org/x") && may_follow(public, false, "about:blank"));
        for bad in [near, "file:///etc/passwd", "data:text/html,x", "chrome://settings", "javascript:alert(1)"] {
            assert!(!may_follow(public, false, bad) && !may_follow(public, true, bad), "{bad}");
        }
        // Only the server that was typed, whatever its port.
        assert!(may_follow(near, true, "http://localhost:8010/b") && may_follow(near, true, "http://localhost:9000/") && may_follow(near, true, public));
        assert!(!may_follow(near, true, "http://printer.local/") && !may_follow(near, false, near));
    }
}
