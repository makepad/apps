//! Which pages may be shown. A model, or a page that sends the browser elsewhere, gets public addresses
//! of the web only; what somebody typed into the address bar may also be on the local network.
//!
//! [`reach`] holds the browser to that, whatever a page asks it for. Here it is checked before one is
//! opened at all, also where a model's address leads to when its name is resolved.
use makepad_widgets::makepad_platform::web_reach::{self, WebAddress, WebLoad, WebReach};
use std::net::IpAddr;

/// Finds the addresses that a name leads to, for that port. It may take seconds.
pub type Resolve<'a> = &'a dyn Fn(&str, u16) -> std::io::Result<Vec<IpAddr>>;

/// As the operating system does it.
pub const RESOLVE: Resolve<'static> = &web_reach::resolve;

const NEAR: &str = "this address is on this computer or its local network; only public pages can be shown";

/// Whether a model may show this page, by its address alone: the reason if not.
pub fn check_public(url: &str) -> Result<(), String> {
    if WebAddress::read(url)?.is_public() { Ok(()) } else { Err(NEAR.into()) }
}

/// Whether the name in a public address leads to public hosts only.
pub fn check_resolved(url: &str, resolve: Resolve) -> Result<(), String> {
    check_public(url)?;
    let Some((host, port)) = WebReach::Public.host_to_resolve(url) else { return Ok(()) };
    match WebReach::Public.allows_resolved(&host, port, resolve) {
        Ok(true) => Ok(()),
        Ok(false) => Err(NEAR.into()),
        Err(_) => Err(format!("there is no page: nothing is known of {host}")),
    }
}

/// What somebody typed, as an address to open. A name alone means its page over https.
pub fn read_typed(text: &str) -> Result<String, String> {
    let text = text.trim();
    let has_scheme = text.split_once("://").is_some_and(|(scheme, _)| scheme.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')));
    if has_scheme {
        return WebAddress::read(text).map(|_| text.into());
    }
    // `javascript:`, `data:` and the like are no host with a port.
    let host = text.split(['/', '?', '#']).next().unwrap_or_default();
    if !host.starts_with('[') && host.split_once(':').is_some_and(|(_, port)| port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit())) {
        return Err("only https:// and http:// pages can be shown".into());
    }
    let url = format!("https://{text}");
    WebAddress::read(&url).map(|_| url)
}

/// Where the browser may go from a page that was opened with `opened`. Where that address was typed, its
/// own server may be private; nothing else that is private may be reached from there.
pub fn reach(opened: &str, typed: bool) -> WebReach {
    if typed { WebReach::PublicAnd { origin: opened.into() } } else { WebReach::Public }
}

/// Whether that page may go on to `url`.
pub fn may_follow(opened: &str, typed: bool, url: &str) -> bool {
    reach(opened, typed).allows(url, WebLoad::Page)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn on(ip: u32) -> String {
        format!("http://{}/", Ipv4Addr::from(ip))
    }

    #[test]
    fn a_model_shows_public_pages_only() {
        for good in ["https://example.com", "https://example.com/", "http://example.com:8080/a?b=c#d", "HTTPS://Example.COM/x", "https://sub.example.co.uk./", "https://xn--bcher-kva.example/", "https://example.com/?to=http://localhost/", "https://93.184.215.14/", "https://[2606:4700:4700::1111]/"] {
            assert_eq!(check_public(good), Ok(()), "{good}");
        }
        for bad in [
            "file:///etc/passwd", "javascript:alert(1)", "JavaScript:alert(1)", "data:text/html,<h1>x</h1>", "about:blank", "blob:https://example.com/1", "ftp://example.com/", "view-source:https://example.com",
            "", "example.com", "https:example.com", "https:/example.com", "https://", "https:///etc/passwd", "https://.", "https://a..b/", "//example.com",
            "http://localhost", "http://localhost:8080/", "http://LOCALHOST./", "http://a.localhost/", "http://localhost.localdomain/", "http://a.localdomain/", "http://localhost.example.com/", "http://ip6-localhost/", "http://a.invalid/", "http://printer.local/", "http://router.lan", "http://intranet/", "http://nas.home.arpa/", "http://metadata.google.internal/",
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
        assert!(check_public(&format!("https://example.com/{}", "a".repeat(2048))).is_err());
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
        // Only the server that was typed: what else answers on that computer is another one.
        assert!(may_follow(near, true, "http://localhost:8010/b") && may_follow(near, true, public));
        assert!(!may_follow(near, true, "http://localhost:9000/") && !may_follow(near, true, "https://localhost:8010/"));
        let app = "http://127.0.0.1:3000/";
        assert!(may_follow(app, true, "http://127.0.0.1:3000/x") && !may_follow(app, true, "http://127.0.0.1:8124/"));
        assert!(!may_follow(near, true, "http://printer.local/") && !may_follow(near, false, near));
    }

    #[test]
    fn a_public_name_that_leads_to_a_private_host_is_none() {
        let leads = |ips: &'static [&'static str]| move |host: &str, port: u16| {
            assert_eq!((host, port), ("rebind.example.com", 443));
            Ok(ips.iter().map(|ip| ip.parse().unwrap()).collect())
        };
        let url = "https://rebind.example.com/a";
        assert_eq!(check_resolved(url, &leads(&["93.184.215.14", "2606:4700:4700::1111"])), Ok(()));
        for ips in [&["127.0.0.1"] as &[&str], &["169.254.169.254"], &["0.0.0.0"], &["::1"], &["fd00::1"], &["fe80::1"], &["93.184.215.14", "127.0.0.1"], &[]] {
            assert!(check_resolved(url, &leads(ips)).is_err(), "{ips:?}");
        }
        for block in [[10, 77, 0, 1], [172, 16, 77, 1], [192, 168, 77, 1]] {
            assert!(check_resolved(url, &|_, _| Ok(vec![Ipv4Addr::from(block).into()])).is_err(), "{block:?}");
        }
        assert!(check_resolved(url, &|_, _| Err(std::io::ErrorKind::NotFound.into())).unwrap_err().contains("rebind.example.com"));
        // Nothing is asked for an address that is none.
        for bad in ["http://localhost.localdomain/", "http://127.0.0.1/", "file:///etc/passwd"] {
            assert!(check_resolved(bad, &|_, _| panic!("resolved")).is_err(), "{bad}");
        }
    }
}
