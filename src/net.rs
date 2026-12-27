//! What the engine holds true of every address it speaks to.
//!
//! - **Where a request goes is read the way a server reads it.** The host of
//!   `http://127.0.0.1@evil.example/` is `evil.example`: the part before the
//!   `@` is a name and a password, not a place. Reading it the other way
//!   would send the request round the proxy, as if it were this machine's.
//! - **A key travels over a channel that protects it.** A request that
//!   carries one goes to `https://`, or to this machine; to a plain
//!   `http://` address of another machine only when the person who runs the
//!   program says so (`LEASH_PLAIN_HTTP=allow`: a private network that has
//!   no certificates, a container beside its service).
//! - **A key is sent where it was addressed.** A redirect is never followed
//!   by a request that carries one: the service that answered does not get
//!   to say where the key goes next.
//! - **An address is shown without what is secret in it**: a name and a
//!   password before the `@`, the query of a link.

/// The host of an address, as a server would read it: without its scheme,
/// its name and password, its port, its brackets, or what follows it. In
/// lower case.
pub fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    let host = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    host.to_ascii_lowercase()
}

/// Whether the address is one of this machine's own.
pub fn is_local(url: &str) -> bool {
    let host = host_of(url);
    host == "localhost"
        || host.ends_with(".localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Where a name is. `localhost`, and every name that ends with `.localhost`,
/// is this machine and is asked of nobody: a request to one is let go in the
/// clear, and no answer from the network may send it elsewhere.
pub(crate) fn look_up(host: &str, port: u16) -> std::io::Result<Vec<std::net::SocketAddr>> {
    use std::net::{Ipv4Addr, Ipv6Addr, ToSocketAddrs};
    let low = host.to_ascii_lowercase();
    if low.ends_with(".localhost") {
        return Ok(vec![
            (Ipv4Addr::LOCALHOST, port).into(),
            (Ipv6Addr::LOCALHOST, port).into(),
        ]);
    }
    Ok((host, port).to_socket_addrs()?.collect())
}

/// The proxy requests go through, as the environment names one. A variable
/// that is set and empty names none.
fn proxy() -> Option<(String, &'static str)> {
    let all = [
        "ALL_PROXY",
        "all_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
    ];
    all.into_iter().find_map(|v| {
        let said = std::env::var(v).ok()?;
        let said = said.trim();
        (!said.is_empty()).then(|| (said.to_string(), v))
    })
}

/// Whether `NO_PROXY` says that this address is reached without the proxy:
/// a host and all below it (`corp.example`, `.corp.example`), one port of it
/// (`corp.example:8443`), a range of addresses (`10.0.0.0/8`), or `*`.
fn spared(said: &str, url: &str) -> bool {
    let (host, port) = (host_of(url), crate::egress::port_of(url));
    let ip = host.parse::<std::net::IpAddr>().ok();
    said.split([',', ' ', '\t']).any(|one| {
        let one = one.trim().to_ascii_lowercase();
        if one.is_empty() {
            return false;
        }
        if one == "*" || one.trim_matches(['[', ']']) == host {
            return true;
        }
        if let (Some(ip), Some((net, bits))) = (ip, one.split_once('/')) {
            return match (net.parse(), bits.parse::<u32>()) {
                (Ok(net), Ok(bits)) => within(ip, net, bits),
                _ => false,
            };
        }
        let one = one.strip_prefix('*').unwrap_or(&one);
        let (name, only) = match one.rsplit_once(':') {
            Some((n, p)) if p.parse::<u16>().is_ok() => (n, p.parse::<u16>().ok()),
            _ => (one, None),
        };
        let name = name.trim_start_matches('.');
        let of = host == name || host.strip_suffix(name).is_some_and(|h| h.ends_with('.'));
        !name.is_empty() && of && only.is_none_or(|p| p == port)
    })
}

fn within(ip: std::net::IpAddr, net: std::net::IpAddr, bits: u32) -> bool {
    use std::net::IpAddr::{V4, V6};
    match (ip, net) {
        (V4(a), V4(b)) if bits <= 32 => {
            let off = 32 - bits;
            u32::from(a).checked_shr(off) == u32::from(b).checked_shr(off)
        }
        (V6(a), V6(b)) if bits <= 128 => {
            let off = 128 - bits;
            u128::from(a).checked_shr(off) == u128::from(b).checked_shr(off)
        }
        _ => false,
    }
}

/// Whether a request to this address goes through a proxy, and the variable
/// that names it. This machine's own addresses are reached directly: no
/// proxy can.
pub fn by_proxy(url: &str) -> Option<&'static str> {
    let (_, var) = proxy()?;
    let no = ["NO_PROXY", "no_proxy"].map(|v| std::env::var(v).unwrap_or_default());
    (!is_local(url) && !no.iter().any(|n| spared(n, url))).then_some(var)
}

/// The same, of a `host:port` as a client asks for it.
pub(crate) fn found(name: &str) -> std::io::Result<Vec<std::net::SocketAddr>> {
    match name.rsplit_once(':').map(|(h, p)| (h, p.parse())) {
        Some((host, Ok(port))) if !host.starts_with('[') => look_up(host, port),
        _ => Ok(std::net::ToSocketAddrs::to_socket_addrs(name)?.collect()),
    }
}

/// A client that goes through the proxy, where there is one.
pub fn proxied(client: ureq::AgentBuilder) -> ureq::AgentBuilder {
    match proxy().and_then(|(at, _)| ureq::Proxy::new(at).ok()) {
        Some(p) => client.proxy(p),
        None => client,
    }
}

/// A client for this address: through the proxy, if that is its way.
pub fn on_its_way(client: ureq::AgentBuilder, url: &str) -> ureq::AgentBuilder {
    match by_proxy(url) {
        Some(_) => proxied(client),
        None => client,
    }
}

/// Said beside a request that did not get through: by which way it went.
pub fn way(url: &str) -> String {
    match by_proxy(url) {
        Some(var) => format!(" (it went through the proxy that `{var}` names; `NO_PROXY` names the hosts that are reached without it)"),
        None => String::new(),
    }
}

fn scheme_of(url: &str) -> String {
    url.split_once("://")
        .map(|(s, _)| s.to_ascii_lowercase())
        .unwrap_or_default()
}

/// Whether plain `http://` may carry a key to another machine: only when
/// the person who runs the program has said so.
pub fn plain_http_allowed() -> bool {
    std::env::var("LEASH_PLAIN_HTTP").is_ok_and(|v| v.trim().eq_ignore_ascii_case("allow"))
}

/// Refuses to send a request that would put a key on the wire in the clear,
/// or one that is not http at all.
pub fn guard(url: &str, carries_a_key: bool) -> Result<(), String> {
    match scheme_of(url).as_str() {
        "https" => Ok(()),
        "http" => {
            if carries_a_key && !is_local(url) && !plain_http_allowed() {
                Err(format!(
                    "{}: a key is never sent over plain http to another machine; use an https:// address. (On a private network that has no certificates, `LEASH_PLAIN_HTTP=allow` says it is meant.)",
                    hide(url)
                ))
            } else {
                Ok(())
            }
        }
        other => Err(format!(
            "{}: `{}` is not an address the engine speaks to (http or https)",
            hide(url),
            if other.is_empty() { "no scheme" } else { other }
        )),
    }
}

/// Whether a variable of that name holds what is told to nobody.
pub fn names_a_secret(var: &str) -> bool {
    let var = var.to_ascii_uppercase();
    ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD"]
        .iter()
        .any(|w| var.ends_with(w))
}

/// What of an address that a program writes out is a key: the password in
/// `https://ana:word@shop.example`, or `?api_key=word`.
pub fn key_in(url: &str) -> Option<String> {
    let of = url::Url::parse(url).ok()?;
    // (Of a database it is said in its own words: where its rows are is the
    // whole of its connection string.)
    if matches!(of.scheme(), "postgres" | "postgresql" | "mysql" | "mariadb") {
        return None;
    }
    if of
        .password()
        .is_some_and(|p| !p.is_empty() && !p.contains('{'))
    {
        return Some(format!("{} holds a password", hide(url)));
    }
    let names = |k: &str| {
        let k = k.to_ascii_lowercase().replace('-', "_");
        matches!(
            k.as_str(),
            "key" | "api_key" | "apikey" | "token" | "secret" | "password" | "passwd" | "sig"
        ) || k.ends_with("access_token")
            || k.ends_with("client_secret")
            || k.ends_with("_api_key")
    };
    let its = |(k, v): &(std::borrow::Cow<str>, std::borrow::Cow<str>)| {
        names(k) && !v.is_empty() && !v.contains('{') && !v.contains("%7B")
    };
    let (k, _) = of.query_pairs().find(its)?;
    Some(format!("{} holds a key (`{k}`)", hide(url)))
}

/// Whether a request's headers carry a key.
pub fn carries_a_key(headers: &[(&str, String)]) -> bool {
    headers.iter().any(|(k, _)| {
        let k = k.to_ascii_lowercase();
        k == "authorization"
            || k == "x-api-key"
            || k == "api-key"
            || k.ends_with("-key")
            || k.ends_with("-token")
            || k.ends_with("-secret")
    })
}

/// The answer to a request that was told to follow no redirect, when it is
/// one: what the person is told.
pub fn redirected(url: &str, r: &ureq::Response) -> Option<String> {
    if !(300..400).contains(&r.status()) || r.status() == 304 {
        return None;
    }
    Some(format!(
        "HTTP {} from {}, which sends the request on to {}: a redirect is not followed, so that a key goes only where the program addressed it. Write the address it points to",
        r.status(),
        hide(url),
        hide(r.header("location").unwrap_or("somewhere else"))
    ))
}

/// The addresses that variables of the machine hold, and whose path is not
/// for a message: some services have their callers' key in it (a bot's
/// address, a hook's, a hosted tool server's).
static HELD: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

/// The address a variable holds: what follows its host is not written from
/// now on, unless it is as plain as `/v1` or `/api/v2`.
pub fn held(url: &str) {
    let base = url.trim().trim_end_matches('/');
    let Some((_, rest)) = base.split_once("://") else {
        return;
    };
    let plain = |part: &str| {
        part.len() <= 8
            && part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_.".contains(&b))
    };
    let path = rest.split(['?', '#']).next().unwrap_or("");
    if path.split('/').skip(1).all(plain) {
        return;
    }
    let mut all = HELD.write().unwrap_or_else(|e| e.into_inner());
    if !all.iter().any(|b| b == base) {
        all.push(base.to_string());
    }
}

/// An address as it may be written in a message, a journal or a report: no
/// name and password, no query (its values are what a link keeps secret), and
/// no path that a variable holds.
pub fn hide(url: &str) -> String {
    let all = HELD.read().unwrap_or_else(|e| e.into_inner());
    let base = (all.iter())
        .filter(|b| {
            url.strip_prefix(b.as_str())
                .is_some_and(|r| r.is_empty() || r.starts_with(['/', '?', '#']))
        })
        .max_by_key(|b| b.len());
    if let Some(base) = base {
        let host = base.find("://").map_or(0, |i| i + 3);
        let end = base[host..]
            .find(['/', '?', '#'])
            .map_or(base.len(), |i| host + i);
        let rest = hide_parts(&url[base.len()..]);
        return format!("{}/…{rest}", hide_parts(&base[..end]));
    }
    hide_parts(url)
}

fn hide_parts(url: &str) -> String {
    let (scheme, rest) = match url.split_once("://") {
        Some((s, r)) => (format!("{s}://"), r),
        None => (String::new(), url),
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let (path, rest) = match tail.find(['?', '#']) {
        Some(i) => (&tail[..i], &tail[i..]),
        None => (tail, ""),
    };
    let query = if rest.starts_with('?') { "?…" } else { "" };
    format!("{scheme}{authority}{path}{query}")
}

/// A text with every address in it shown by `hide`.
pub fn hide_in(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = ["https://", "http://"]
        .iter()
        .filter_map(|p| rest.find(p))
        .min()
    {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | '`'))
            .unwrap_or(tail.len());
        // The colon, comma or full stop that follows an address in a
        // sentence is the sentence's.
        let end = tail[..end].trim_end_matches([':', ',', '.', ';']).len();
        out.push_str(&hide(&tail[..end]));
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// Whether an address begins with a scheme: `docs:`, `file:`, `https:`.
pub fn has_a_scheme(address: &str) -> bool {
    let scheme = address.split_once(':').map_or("", |(s, _)| s);
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.');
    scheme.starts_with(|c: char| c.is_ascii_alphabetic()) && scheme.chars().all(plain)
}

/// Whether a piece of text put in a path is a way to climb out of it: `.` and
/// `..` are dot segments that a server (or the proxy before it) folds into
/// the path, whatever percent signs surround them.
pub fn climbs(segment: &str) -> bool {
    let s = segment.trim();
    s == "." || s == ".." || s.eq_ignore_ascii_case("%2e") || s.eq_ignore_ascii_case("%2e%2e")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_that_a_variable_holds_is_not_written() {
        held("https://api.bot.example/bot123:AbC/");
        held("https://hooks.example/services/T01/B02/xyzxyzxyz");
        held("https://models.example/api/v1");
        let shown = [
            (
                "https://api.bot.example/bot123:AbC/sendMessage?chat=7",
                "https://api.bot.example/…/sendMessage?…",
            ),
            (
                "https://api.bot.example/bot123:AbC",
                "https://api.bot.example/…",
            ),
            // Another address of the same service, that no variable holds.
            (
                "https://api.bot.example/status",
                "https://api.bot.example/status",
            ),
            (
                "https://hooks.example/services/T01/B02/xyzxyzxyz",
                "https://hooks.example/…",
            ),
            (
                "https://models.example/api/v1/chat",
                "https://models.example/api/v1/chat",
            ),
        ];
        for (url, as_shown) in shown {
            assert_eq!(hide(url), as_shown);
        }
        assert_eq!(
            hide_in("POST https://api.bot.example/bot123:AbC/sendMessage: 400"),
            "POST https://api.bot.example/…/sendMessage: 400"
        );
    }

    #[test]
    fn the_host_is_read_as_a_server_reads_it() {
        assert_eq!(
            host_of("https://api.example.com/v1/x?y=1"),
            "api.example.com"
        );
        assert_eq!(host_of("http://127.0.0.1:8080/v1"), "127.0.0.1");
        assert_eq!(
            host_of("http://127.0.0.1:80@evil.example/x"),
            "evil.example"
        );
        assert_eq!(host_of("http://user:pw@Host.Example:9/"), "host.example");
        assert_eq!(host_of("http://[::1]:7700/x"), "::1");
        assert_eq!(host_of("https://evil.example#@127.0.0.1/"), "evil.example");
        assert_eq!(host_of("https://evil.example?@127.0.0.1/"), "evil.example");
        assert!(is_local("http://localhost:1/x"));
        assert!(is_local("http://127.0.0.1@localhost/x"));
        assert!(is_local("http://[::1]/x"));
        assert!(!is_local("http://127.0.0.1:80@evil.example/x"));
        assert!(!is_local("http://localhost.evil.example/x"));
    }

    #[test]
    fn a_key_does_not_travel_in_the_clear_to_another_machine() {
        assert!(guard("https://api.example.com/v1", true).is_ok());
        assert!(guard("http://127.0.0.1:8080/v1", true).is_ok());
        assert!(guard("http://localhost/v1", true).is_ok());
        assert!(guard("http://api.example.com/v1", false).is_ok());
        let why = guard("http://api.example.com/v1?token=abc", true).unwrap_err();
        assert!(why.contains("plain http") && !why.contains("abc"), "{why}");
        assert!(guard("http://127.0.0.1@evil.example/", true).is_err());
        assert!(guard("file:///etc/passwd", false).is_err());
        assert!(guard("gopher://x/", false).is_err());
        assert!(carries_a_key(&[("authorization", "Bearer x".into())]));
        assert!(carries_a_key(&[("X-Api-Key", "x".into())]));
        assert!(carries_a_key(&[("x-service-token", "x".into())]));
        assert!(!carries_a_key(&[("accept", "application/json".into())]));
    }

    #[test]
    fn an_address_is_shown_without_what_is_secret_in_it() {
        assert_eq!(
            hide("https://bob:hunter2@api.example.com/v1/x?token=abc&y=2#frag"),
            "https://api.example.com/v1/x?…"
        );
        assert_eq!(
            hide("https://api.example.com/v1"),
            "https://api.example.com/v1"
        );
        assert_eq!(
            hide_in(
                "HTTP 401 from GET https://a:b@h.example/p?k=1: nope (see https://h.example/x?z=1)"
            ),
            "HTTP 401 from GET https://h.example/p?…: nope (see https://h.example/x?…)"
        );
        assert_eq!(hide_in("no address here"), "no address here");
    }

    #[test]
    fn a_dot_segment_is_a_way_out_of_the_path() {
        assert!(climbs("..") && climbs(".") && climbs("%2E%2e"));
        assert!(!climbs("a.b") && !climbs("...") && !climbs("..x"));
    }

    #[test]
    fn what_no_proxy_names_is_reached_without_one() {
        let all = "localhost, .corp.example,*.svc.cluster.local,db.example:8443,10.0.0.0/8,fd00::/8 192.0.2.7";
        for (url, yes) in [
            ("https://corp.example/v1", true),
            ("https://api.corp.example/v1", true),
            ("https://notcorp.example/v1", false),
            ("https://a.svc.cluster.local", true),
            ("https://db.example:8443/x", true),
            ("https://db.example/x", false),
            ("http://10.20.30.40:9000/x", true),
            ("http://11.20.30.40/x", false),
            ("http://[fd12::1]/x", true),
            ("http://[fe80::1]/x", false),
            ("http://192.0.2.7/x", true),
            ("https://bob@corp.example@evil.example/", false),
        ] {
            assert_eq!(spared(all, url), yes, "{url}");
        }
        assert!(spared("*", "https://api.example.com"));
        assert!(!spared("", "https://api.example.com"));
        assert!(!spared(" , .", "https://api.example.com"));
        assert!(spared("0.0.0.0/0", "http://8.8.8.8/") && !spared("0.0.0.0/33", "http://8.8.8.8/"));
    }
}
