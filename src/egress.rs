//! Where the engine may speak to (SPEC §3, *Where the engine may go*).
//!
//! ```text
//! policy {
//!   egress allow [api.crm.example, "*.shop.example"]   // the hosts, and no others
//!   egress deny private                                // loopback, link-local, RFC 1918
//! }
//! policy for support { egress allow [api.crm.example] }  // narrower, for one agent
//! ```
//!
//! What is covered is every address the engine would send a request to for
//! the program: the `url` of a set of tools (an `api`, an MCP server), of a
//! set of handlers, of an agent, and each argument a tool's contract types
//! `Url`. The list says which hosts; `deny private` says which addresses,
//! and is checked on the address the name resolves to, which is pinned for
//! the call: the connection goes to the address that was checked, so a name
//! that answers differently a moment later gains nothing.
//!
//! The compiler reads the literal addresses; the engine reads the rest as a
//! call is made. A refusal is `tool.denied` with the reason `egress`, and it
//! fails the task as a shut gate does.

use crate::ast::*;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

/// What holds for a call: every `egress` line that speaks for it. A host
/// must be on every list (an agent's list narrows the program's), and no
/// address may be private when any line says so.
#[derive(Debug, Clone, Default)]
pub struct Rules {
    /// The lists of hosts, with the line each was written on and whose it is.
    lists: Vec<(Vec<String>, usize, Option<String>)>,
    pub deny_private: bool,
}

/// Whether the program says anything of egress.
pub fn said(f: &File) -> bool {
    !f.egress.is_empty()
}

/// The lines that hold for a call by an agent (or by none: the engine's own
/// `call` and `check`): the program's, and those of the agent and the agents
/// it starts from.
pub fn rules(f: &File, agent: Option<&str>) -> Rules {
    let mut r = Rules::default();
    for l in &f.egress {
        let covers = match (&l.agent, agent) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(_), Some(by)) => crate::policy_scope::covers(f, &l.agent, by),
        };
        if !covers {
            continue;
        }
        if l.deny_private {
            r.deny_private = true;
        } else {
            r.lists.push((l.allow.clone(), l.line, l.agent.clone()));
        }
    }
    r
}

/// The program's sandbox, as it holds for what this agent runs in it.
pub fn sandbox_for(f: &File, agent: Option<&str>) -> Option<crate::ast::Sandbox> {
    let mut s = f.sandbox.clone()?;
    if !s.network.is_empty() {
        s.egress = rules(f, agent);
    }
    Some(s)
}

/// Whether a pattern of an `egress allow` list names a host: an exact name,
/// or `*.example.com` for every host below `example.com` (not the name
/// itself), or `*` for any.
///
/// `http://` before it says that the host may be spoken to in the clear too.
pub fn host_matches(pattern: &str, host: &str) -> bool {
    let (p, h) = (
        bare(pattern).trim_matches(['[', ']']).to_ascii_lowercase(),
        host.to_ascii_lowercase(),
    );
    if p == "*" {
        return true;
    }
    match p.strip_prefix("*.") {
        Some(rest) => h.len() > rest.len() + 1 && h.ends_with(&format!(".{rest}")),
        None => p == h,
    }
}

// ---- a part of a service ----

/// How much of an address is known when it is asked about.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Known {
    /// It is the address of a request.
    Whole,
    /// Requests go to it and below it: the `url` of an agent, of a server.
    Base,
    /// It is how the addresses of the requests begin.
    Start,
}

/// `"https://api.crm.example/orders/"`: an entry that names a part of a
/// service, by its scheme, host, port and the beginning of its path. An
/// entry that is a host alone names all that the host has.
#[derive(Debug)]
struct Part {
    scheme: String,
    host: String,
    port: Option<u16>,
    path: String,
}

/// Whether an entry of a list names an address, and not a host alone.
pub(crate) fn is_address(pattern: &str) -> bool {
    pattern.starts_with("https://")
        || pattern
            .strip_prefix("http://")
            .is_some_and(more_than_a_host)
}

/// Whether a port or a path comes after the host.
fn more_than_a_host(p: &str) -> bool {
    let after = p.strip_prefix('[').and_then(|p| p.split_once(']'));
    let after = after.map_or(p, |(_, rest)| rest);
    after.contains(['/', ':', '?', '#', '@'])
}

/// The host of an entry, whichever it is: `*.shop.example`.
pub(crate) fn place(pattern: &str) -> &str {
    let rest = pattern.strip_prefix("https://").unwrap_or(bare(pattern));
    let rest = rest.split(['/', '?', '#']).next().unwrap_or("");
    match rest.find(']').filter(|_| rest.starts_with('[')) {
        Some(end) => &rest[..=end],
        None if is_address(pattern) => rest.split(':').next().unwrap_or(""),
        None => rest,
    }
}

impl Part {
    fn of(pattern: &str) -> Option<Part> {
        let (scheme, rest) = pattern.split_once("://")?;
        // A `*` is no part of an address: another name stands in its place.
        let any = place(pattern).to_ascii_lowercase();
        let at = match any.starts_with('*') {
            true => format!("{scheme}://any.example{}", &rest[any.len()..]),
            false => pattern.to_string(),
        };
        let at = url::Url::parse(&at).ok()?;
        Some(Part {
            scheme: scheme.to_string(),
            host: any,
            port: at.port_or_known_default(),
            path: at.path().to_string(),
        })
    }

    /// Whether an address is of this part. It is read as a server reads it:
    /// `/orders/../customers`, with its dots and slashes written out or as
    /// `%2e` and `%2f`, however often, is not below `/orders/`.
    fn holds(&self, url: &str, known: Known) -> bool {
        let Ok(at) = url::Url::parse(url.trim()) else {
            return false;
        };
        let host = at.host_str().unwrap_or("").trim_matches(['[', ']']);
        if at.scheme() != self.scheme
            || at.port_or_known_default() != self.port
            || host != crate::net::host_of(url)
            || !host_matches(&self.host, host)
        {
            return false;
        }
        let mine = segments(&self.path);
        let mut path = at.path().to_string();
        for _ in 0..8 {
            let its = segments(&path);
            let slash = segments(&format!("{path}/"));
            let below = match known {
                Known::Whole => below(&mine, &its),
                Known::Base => below(&mine, &its) || below(&mine, &slash),
                Known::Start => below(&mine, &its) || self.path.starts_with(&path),
            };
            if !below {
                return false;
            }
            let next = settled(&unescaped(&path).replace('\\', "/"));
            if next == path {
                return true;
            }
            path = next;
        }
        false
    }
}

/// The parts of a path between its slashes, as they are read.
fn segments(path: &str) -> Vec<String> {
    path.split('/').skip(1).map(unescaped).collect()
}

/// `/orders/` has all that comes after its last slash; `/orders` has itself
/// and what is below it, and not `/orders-of-others`.
fn below(mine: &[String], its: &[String]) -> bool {
    let named = match mine.last() {
        Some(last) if last.is_empty() => &mine[..mine.len() - 1],
        _ => return its.len() >= mine.len() && its[..mine.len()] == *mine,
    };
    its.len() > named.len() && its[..named.len()] == *named
}

/// A path without its `.` and `..`, which some servers know with something
/// after a `;` too.
fn settled(path: &str) -> String {
    let mut out: Vec<&str> = vec![];
    let mut all = path.split('/').skip(1).peekable();
    while let Some(s) = all.next() {
        let last = all.peek().is_none();
        match s.split(';').next().unwrap_or("") {
            ".." => {
                out.pop();
                if last {
                    out.push("");
                }
            }
            "." => {
                if last {
                    out.push("");
                }
            }
            _ => out.push(s),
        }
    }
    format!("/{}", out.join("/"))
}

/// A text with its `%2f` read, once.
fn unescaped(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        let two = b.get(i + 1..i + 3).filter(|_| b[i] == b'%');
        match two.and_then(|t| Some(hex(t[0])? * 16 + hex(t[1])?)) {
            Some(c) => {
                out.push(c as u8);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether an entry of a list lets an address be asked: its host, or the
/// part of a service that the entry names.
pub(crate) fn lets(pattern: &str, url: &str) -> bool {
    lets_as_known(pattern, url, Known::Whole)
}

fn lets_as_known(pattern: &str, url: &str, known: Known) -> bool {
    match is_address(pattern) {
        true => Part::of(pattern).is_some_and(|p| p.holds(url, known)),
        false => host_matches(pattern, &crate::net::host_of(url)),
    }
}

/// A pattern without the `http://` that may stand before it.
pub(crate) fn bare(pattern: &str) -> &str {
    pattern.strip_prefix("http://").unwrap_or(pattern)
}

/// What an entry of an `egress allow` list must look like: a host, or the
/// address of a part of a service.
pub fn entry_problem(p: &str) -> Option<String> {
    if !is_address(p) {
        return pattern_problem(p);
    }
    let rest = p.split_once("://").map_or("", |(_, rest)| rest);
    if rest.contains(['?', '#', '@', ' ']) {
        return Some(format!(
            "`{p}` is more than the beginning of an address: write its scheme, host, port and path (`https://api.crm.example/orders/`), with no name, password or query"
        ));
    }
    if let Some(why) = pattern_problem(place(p)) {
        return Some(format!("`{p}`: {why}"));
    }
    match Part::of(p) {
        None => Some(format!("`{p}` is no address")),
        Some(at) if segments(&at.path) != segments(&unescaped(&at.path)) => Some(format!(
            "`{p}`: write its path without `%2F`, `%5C` or `%25`"
        )),
        Some(at) => {
            let path = rest.find('/').map_or("/", |i| &rest[i..]);
            (settled(path) != path).then(|| format!("`{p}`: write the path itself, `{}`", at.path))
        }
    }
}

/// What a host of a list must look like, where only a host can be told.
pub fn pattern_problem(p: &str) -> Option<String> {
    if let Some(host) = p.strip_prefix("https://") {
        return Some(format!(
            "`{p}`: write the host alone, `{}`",
            host.split(['/', ':']).next().unwrap_or("")
        ));
    }
    let p = bare(p);
    if p.is_empty() {
        return Some("an empty host".into());
    }
    if p.contains("://") || p.contains('/') || p.contains('@') || p.contains(' ') {
        return Some(format!(
            "`{p}` is not a host: write the name alone (`api.crm.example`). A part of a service is written with its scheme: `https://api.crm.example/orders/`"
        ));
    }
    if p.contains(':') && !p.starts_with('[') {
        return Some(format!(
            "`{p}` has a port: a host is named by its name alone, or with its scheme and port, `https://{p}/`"
        ));
    }
    if p.contains('*') && p != "*" && !(p.starts_with("*.") && !p[2..].contains('*')) {
        return Some(format!(
            "`{p}`: a `*` stands for a whole name at the start (`*.shop.example`)"
        ));
    }
    None
}

/// Whether an address is one of a machine's own or its network's: loopback,
/// unspecified, link-local, private (RFC 1918, unique local), shared
/// (carrier-grade NAT) and multicast.
pub fn is_private_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => private_v4(v),
        IpAddr::V6(v) => {
            if let Some(m) = v.to_ipv4_mapped() {
                return private_v4(m);
            }
            let s = v.segments();
            // NAT64 (64:ff9b::/96) carries an IPv4 address in its last 32 bits.
            if s[0] == 0x64 && s[1] == 0xff9b && s[2..6].iter().all(|x| *x == 0) {
                let b = v.octets();
                return private_v4(Ipv4Addr::new(b[12], b[13], b[14], b[15]));
            }
            v.is_loopback()
                || v.is_unspecified()
                || v.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00 // unique local fc00::/7
                || (s[0] & 0xffc0) == 0xfe80 // link-local fe80::/10
        }
    }
}

fn private_v4(v: Ipv4Addr) -> bool {
    let o = v.octets();
    v.is_loopback()
        || v.is_private()
        || v.is_link_local()
        || v.is_unspecified()
        || v.is_broadcast()
        || v.is_multicast()
        || o[0] == 0
        || (o[0] == 100 && (64..128).contains(&o[1])) // 100.64.0.0/10
}

/// Why a host, by its name alone, is a private place; `None` when it is not
/// one or only a lookup can say.
pub fn private_host(host: &str) -> Option<String> {
    let h = host.trim_matches(['[', ']']).to_ascii_lowercase();
    if h == "localhost" || h.ends_with(".localhost") {
        return Some(format!("`{host}` is this machine"));
    }
    if let Ok(ip) = h.parse::<IpAddr>() {
        return is_private_ip(ip).then(|| format!("`{host}` is a private address"));
    }
    // `2130706433` and `0x7f.1` are read by a resolver as 127.0.0.1: an
    // address written as a number is never taken for a name.
    let numberish = !h.is_empty()
        && (h.chars().all(|c| c.is_ascii_digit() || c == '.')
            || h.starts_with("0x")
            || h.split('.').all(|p| p.starts_with("0x")));
    numberish.then(|| format!("`{host}` is an address written as a number: write the name"))
}

impl Rules {
    pub fn is_empty(&self) -> bool {
        self.lists.is_empty() && !self.deny_private
    }

    /// Whether there is an `egress allow` list and every one names the host:
    /// by the name itself (`exact`), or by any pattern but `*`.
    pub fn names_host(&self, host: &str, exact: bool) -> bool {
        let host = host.trim_matches(['[', ']']).to_ascii_lowercase();
        !self.lists.is_empty()
            && self.lists.iter().all(|(list, _, _)| {
                list.iter().any(|p| {
                    let p = place(p).trim_matches(['[', ']']).to_ascii_lowercase();
                    p != "*"
                        && if exact {
                            p == host
                        } else {
                            host_matches(&p, &host)
                        }
                })
            })
    }

    /// Whether every `egress allow` list lets the host be spoken to over plain
    /// http: it names the host, or says `http://` of a pattern that covers it
    /// (`"http://*"`, of any).
    pub fn allows_plain(&self, host: &str) -> bool {
        self.names_host(host, false) || self.says_plain(host)
    }

    /// Whether every list says `http://` of the host, or of all.
    pub fn says_plain(&self, host: &str) -> bool {
        let said = |p: &String| p.starts_with("http://") && host_matches(place(p), host);
        !self.lists.is_empty() && self.lists.iter().all(|(list, ..)| list.iter().any(said))
    }

    /// Why a host may not be spoken to, by its name alone: what is asked of
    /// it cannot be told (a program of the sandbox speaks to it, over https).
    /// An entry that names a part of a service lets none of it, but all of
    /// it where its path is `/`.
    pub fn refuses_host(&self, host: &str) -> Option<String> {
        let host = host.to_ascii_lowercase();
        let all = format!("https://{host}/");
        let lets = |p: &str| match is_address(p) {
            true => lets_as_known(p, &all, Known::Whole),
            false => host_matches(p, &host),
        };
        self.refuses(&host, &format!("`{host}`"), &lets)
    }

    fn refuses(&self, host: &str, shown: &str, lets: &dyn Fn(&str) -> bool) -> Option<String> {
        for (list, line, scope) in &self.lists {
            if !list.iter().any(|p| lets(p)) {
                return Some(format!(
                    "{shown} is not in `egress allow [{}]`{} (line {})",
                    list.join(", "),
                    scope
                        .as_deref()
                        .map(|a| format!(" of the policy for {a}"))
                        .unwrap_or_default(),
                    line % crate::FILE_SPAN
                ));
            }
        }
        if self.deny_private {
            if let Some(why) = private_host(host) {
                return Some(format!("{why}, and the policy says `egress deny private`"));
            }
        }
        None
    }

    /// Why an address may not be spoken to: that of a request.
    pub fn refuses_url(&self, url: &str) -> Option<String> {
        self.refuses_known(url, Known::Whole)
    }

    /// Whether every list lets an address be, whoever goes there.
    pub fn lets(&self, url: &str) -> bool {
        let one = |(list, ..): &(Vec<String>, _, _)| list.iter().any(|p| lets(p, url));
        self.lists.iter().all(one)
    }

    /// The same of an address that requests go to and below.
    pub fn refuses_below(&self, url: &str) -> Option<String> {
        self.refuses_known(url, Known::Base)
    }

    fn refuses_known(&self, url: &str, known: Known) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        let host = crate::net::host_of(url);
        if host.is_empty() {
            return Some(format!("{} has no host to check", crate::net::hide(url)));
        }
        // Where the host itself is let, it is the path that is not.
        let there = self.lists.iter().any(|(list, ..)| {
            let same = |p: &String| is_address(p) && host_matches(place(p), &host);
            list.iter().any(same)
        });
        let shown = match there {
            true => format!("`{}`", crate::net::hide(url)),
            false => format!("`{host}`"),
        };
        self.refuses(&host, &shown, &|p| lets_as_known(p, url, known))
    }
}

/// The addresses a name resolves to, for the port the address names. A name
/// that resolves to any private address is refused whole: a server that
/// answers with a public address and a private one is not trusted to say
/// which the connection goes to.
pub fn resolve_public(url: &str) -> Result<Vec<SocketAddr>, String> {
    let host = crate::net::host_of(url);
    let port = port_of(url);
    let addrs =
        crate::net::look_up(&host, port).map_err(|e| format!("`{host}` does not resolve: {e}"))?;
    if addrs.is_empty() {
        return Err(format!("`{host}` resolves to no address"));
    }
    if let Some(bad) = addrs.iter().find(|a| is_private_ip(a.ip())) {
        return Err(format!(
            "`{host}` resolves to {}, a private address, and the policy says `egress deny private`",
            bad.ip()
        ));
    }
    Ok(addrs)
}

/// The port of an address, by its scheme when it names none.
pub fn port_of(url: &str) -> u16 {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or("");
    let port = match authority.strip_prefix('[') {
        Some(v6) => v6.split_once("]:").map(|(_, p)| p),
        None => authority.rsplit_once(':').map(|(_, p)| p),
    };
    port.and_then(|p| p.parse().ok()).unwrap_or_else(|| {
        if url.to_ascii_lowercase().starts_with("http://") {
            80
        } else {
            443
        }
    })
}

// ---- pinning ----

thread_local! {
    static PINS: RefCell<HashMap<String, Vec<SocketAddr>>> = RefCell::new(HashMap::new());
}

/// While it lives, the requests this thread makes to the address go to the
/// addresses that were checked (`pinned`), whatever the name resolves to
/// next. Dropped, the pin is gone.
pub struct Pin(Vec<String>);

impl Pin {
    /// Both, for a call that goes to two places.
    pub fn and(mut self, mut other: Pin) -> Pin {
        self.0.append(&mut other.0);
        self
    }
}

impl Drop for Pin {
    fn drop(&mut self) {
        PINS.with(|p| {
            for at in &self.0 {
                p.borrow_mut().remove(at);
            }
        });
    }
}

fn netloc(url: &str) -> String {
    format!("{}:{}", crate::net::host_of(url), port_of(url))
}

pub fn pin(url: &str, addrs: Vec<SocketAddr>) -> Pin {
    let key = netloc(url);
    PINS.with(|p| p.borrow_mut().insert(key.clone(), addrs));
    Pin(vec![key])
}

/// The addresses the call being made to this address is pinned to.
pub fn pinned(url: &str) -> Option<Vec<SocketAddr>> {
    PINS.with(|p| p.borrow().get(&netloc(url)).cloned())
}

/// Whether a proxy stands between this machine and that address: a request
/// then goes to the proxy, which resolves the name, and cannot be pinned.
pub fn proxied(url: &str) -> bool {
    crate::net::by_proxy(url).is_some()
}

// ---- what the program speaks to ----

/// Somewhere the program sends requests, and who sends them.
#[derive(Debug, Clone)]
pub struct Dest {
    /// `tools crm`, `handlers app`, `agent writer`.
    pub what: String,
    /// The address as written, or as the variable holds it now.
    pub url: String,
    /// It is written in the file (the compiler reads it), not in a variable.
    pub literal: bool,
    /// The variable, when the address is in one.
    pub var: Option<String>,
    pub agent: Option<String>,
    pub line: usize,
}

/// Where a sign-in is, with the variable that says so: a file of Google's
/// says it itself.
fn signs_in_at(o: &crate::ast::OAuth) -> Option<(String, Option<String>)> {
    match &o.file {
        Some(k) if k.per_tenant => None,
        Some(k) => Some((crate::identity::google_at(&k.var)?, Some(k.var.clone()))),
        None => Some((o.at().now()?, o.at().var().map(String::from))),
    }
}

/// Every address the program names for its tools, handlers and agents.
pub fn destinations(f: &File) -> Vec<Dest> {
    let mut out = vec![];
    for (kind, set) in f
        .tools
        .iter()
        .map(|e| ("tools", e))
        .chain(f.handler_sets.iter().map(|e| ("handlers", e)))
    {
        if set.builtin || set.cli || set.hub {
            continue;
        }
        let (url, literal) = match (&set.url, &set.url_var) {
            (Some(u), _) => (u.clone(), true),
            (None, Some(v)) => match std::env::var(v) {
                Ok(u) if !u.trim().is_empty() => (u, false),
                _ => continue,
            },
            _ => continue,
        };
        out.push(Dest {
            what: format!("{kind} {}", set.name),
            url,
            literal,
            var: set.url_var.clone(),
            agent: None,
            line: set.line,
        });
    }
    for (e, o) in f.tools.iter().filter_map(|e| Some((e, e.oauth.as_ref()?))) {
        // Where a server leads is held to the rules when it has said so.
        let more = o.revoke.iter().chain(&o.register).chain(&o.renew);
        let more = more.filter_map(|at| Some((at.now()?, at.var().map(String::from))));
        let first = signs_in_at(o).filter(|_| !o.discovers);
        for (url, var) in first.into_iter().chain(more) {
            out.push(Dest {
                what: format!("tools {} (its sign-in)", e.name),
                url,
                literal: var.is_none(),
                var,
                agent: None,
                line: o.line,
            });
        }
    }
    // Where the callers of an endpoint sign in: its keys are read there.
    let doors = f.workflows.iter().flat_map(|w| {
        w.body
            .exposes
            .iter()
            .chain(w.body.routes.iter().map(|r| &r.door))
    });
    for (e, s) in doors.filter_map(|e| Some((e, e.signed_in.as_ref()?))) {
        if let Some(url) = s.issuer.now() {
            out.push(Dest {
                what: format!("endpoint {} (where its callers sign in)", e.path),
                url,
                literal: s.issuer.var().is_none(),
                var: s.issuer.var().map(String::from),
                agent: None,
                line: s.line,
            });
        }
        let at = s.introspect.as_ref().and_then(|i| i.at.as_ref());
        if let Some((at, url)) = at.and_then(|at| Some((at, at.now()?))) {
            out.push(Dest {
                what: format!("endpoint {} (where it asks about a token)", e.path),
                url,
                literal: at.var().is_none(),
                var: at.var().map(String::from),
                agent: None,
                line: s.line,
            });
        }
    }
    // What the code of the engine's sandbox may speak to.
    for s in f.sandbox.iter().filter(|_| crate::code::offered(f)) {
        for host in &s.network {
            out.push(Dest {
                what: "code in the sandbox (`network`)".into(),
                url: format!("https://{}", crate::way_out::host_of(host)),
                literal: true,
                var: None,
                agent: None,
                line: s.line,
            });
        }
    }
    // Where the program's signals go.
    for (a, o) in (f.agents.iter()).filter_map(|a| Some((a, a.door.as_ref()?.oauth.as_ref()?))) {
        let Some((url, var)) = signs_in_at(o) else {
            continue;
        };
        out.push(Dest {
            what: format!("agent {}, its sign-in", a.name),
            url,
            literal: var.is_none(),
            var,
            agent: None,
            line: o.line,
        });
    }
    for d in &f.events {
        let (url, literal) = match (&d.url, &d.url_var) {
            (Some(u), _) => (u.clone(), true),
            (None, Some(v)) => match std::env::var(v) {
                Ok(u) if !u.trim().is_empty() => (u, false),
                _ => continue,
            },
            _ => continue,
        };
        out.push(Dest {
            what: format!("events {}", d.name),
            url,
            literal,
            var: d.url_var.clone(),
            agent: None,
            line: d.line,
        });
        let oauth = d.door.iter().filter_map(|e| e.oauth.as_ref());
        for (url, var) in oauth.filter_map(signs_in_at) {
            out.push(Dest {
                what: format!("events {}, its sign-in", d.name),
                url,
                literal: var.is_none(),
                var,
                agent: None,
                line: d.line,
            });
        }
        let (url, literal) = match (&d.registry, &d.registry_var) {
            (Some(u), _) => (u.clone(), true),
            (None, Some(v)) => match std::env::var(v) {
                Ok(u) if !u.trim().is_empty() => (u, false),
                _ => continue,
            },
            _ => continue,
        };
        out.push(Dest {
            what: format!("events {}, its `registry`", d.name),
            url,
            literal,
            var: d.registry_var.clone(),
            agent: None,
            line: d.line,
        });
    }
    // The search service of `leash.web_search`.
    for s in f.screens.iter().filter(|s| s.which == "web_search") {
        let (url, literal) = match (&s.url, &s.url_var) {
            (Some(u), _) => (u.clone(), true),
            (None, Some(v)) => match std::env::var(v) {
                Ok(u) if !u.trim().is_empty() => (u, false),
                _ => continue,
            },
            _ => continue,
        };
        out.push(Dest {
            what: "web_search".into(),
            url,
            literal,
            var: s.url_var.clone(),
            agent: None,
            line: s.line,
        });
    }
    for a in &f.agents {
        // The engine starts a `local` model's server itself, on this
        // machine: nothing is sent anywhere.
        if a.provider == "local" {
            continue;
        }
        let (url, literal) = match (&a.url, &a.url_var) {
            (Some(u), _) => (u.clone(), true),
            (None, Some(v)) => match std::env::var(v) {
                Ok(u) if !u.trim().is_empty() => (u, false),
                _ => continue,
            },
            _ => continue,
        };
        out.push(Dest {
            what: format!("agent {}", a.name),
            url,
            literal,
            var: a.url_var.clone(),
            agent: Some(a.name.clone()),
            line: a.line,
        });
    }
    out
}

/// The address a tool is reached at: its set's.
pub fn tool_url(f: &File, full: &str) -> Option<String> {
    let set = full.split('.').next()?;
    let e = f.tools.iter().find(|e| e.name == set)?;
    if e.builtin || e.cli || e.hub {
        return None;
    }
    match (&e.url, &e.url_var) {
        (Some(u), _) => Some(u.clone()),
        (None, Some(v)) => std::env::var(v).ok().filter(|u| !u.trim().is_empty()),
        _ => None,
    }
}

/// The same, with the parts of it that this call fills in.
pub fn tool_url_for(f: &File, full: &str, args: &Value) -> Option<String> {
    let url = tool_url(f, full)?;
    let set = full.split('.').next()?;
    let e = f.tools.iter().find(|e| e.name == set)?;
    let whole = crate::hosts::whole(&url).is_some();
    let at = crate::hosts::shown(e, url, full, args);
    // An address that is none, or at none of its `hosts`: the call fails by
    // itself, before it goes anywhere.
    (!whole || crate::hosts::whole(&at).is_none()).then_some(at)
}

/// The tool of an `api` that is one request, with a path of its own.
fn request<'f>(f: &'f File, full: &str) -> Option<(&'f Endpoint, &'f ApiTool)> {
    let (set, name) = full.split_once('.')?;
    let e = f.tools.iter().find(|e| e.name == set)?;
    let plain = !e.db && e.a2a.is_none() && e.proto.is_none();
    let t = e.apis.iter().filter(|_| plain).find(|t| t.name == name)?;
    Some((e, t))
}

/// The address of a set with the path of one of its tools after it.
fn with_path(url: &str, path: &str) -> String {
    let base = url.split('?').next().unwrap_or(url).trim_end_matches('/');
    let path = path.split('?').next().unwrap_or(path);
    format!("{base}{path}")
}

/// Why the rules let a call not go: to the address it asks where that is
/// told, and to its set's otherwise.
fn call_refusal(r: &Rules, f: &File, full: &str, args: &Value) -> Option<(String, String)> {
    let url = tool_url_for(f, full, args)?;
    let Some((_, tool)) = request(f, full) else {
        return r.refuses_below(&url).map(|why| (url, why));
    };
    // `post "{to}"`: the address is one of its inputs (`url_args`).
    if tool.addressed_by().is_some() {
        return None;
    }
    let (at, known) = match crate::live::path_of(tool, args) {
        Ok(path) => (with_path(&url, &path), Known::Whole),
        // The call fails by itself, before it goes anywhere.
        Err(_) => (with_path(&url, start(&tool.path)), Known::Start),
    };
    r.refuses_known(&at, known).map(|why| (at, why))
}

/// A path up to what a call fills in.
fn start(path: &str) -> &str {
    path.split('{').next().unwrap_or("")
}

/// Why the compiler can tell that no call of a tool may go: of its address
/// as far as it is written.
fn written_refusal(r: &Rules, url: &str, tool: &ApiTool) -> Option<String> {
    if tool.addressed_by().is_some() {
        return None;
    }
    let at = with_path(url, start(&tool.path));
    match tool.path.contains('{') {
        true => r.refuses_known(&at, Known::Start),
        false => r.refuses_known(&at, Known::Whole),
    }
}

/// The other addresses a tool's set has the engine speak to, and what for:
/// where it signs in, where a shop's keys are read.
pub fn side_urls(f: &File, full: &str, args: &Value) -> Vec<(&'static str, String)> {
    let set = full.split('.').next().unwrap_or("");
    let Some(e) = f.tools.iter().find(|e| e.name == set) else {
        return vec![];
    };
    let signs_in = crate::hosts::signs_in_at(e, full, args);
    let signs_in = signs_in.into_iter().map(|at| ("signs in", at));
    let keys = e
        .mandate
        .iter()
        .map(|m| ("reads the shop's keys", m.shop.clone()));
    signs_in.chain(keys).collect()
}

/// The address a handler is reached at.
pub fn handler_url(f: &File, name: &str) -> Option<String> {
    let e = f
        .handler_sets
        .iter()
        .find(|e| e.name == name || e.names.iter().any(|n| n == name))?;
    match (&e.url, &e.url_var) {
        (Some(u), _) => Some(u.clone()),
        (None, Some(v)) => std::env::var(v).ok().filter(|u| !u.trim().is_empty()),
        _ => None,
    }
}

/// The address an agent's model is reached at, when the program names one.
pub fn agent_url(a: &AgentDecl) -> Option<String> {
    if a.provider == "local" {
        return None;
    }
    match (&a.url, &a.url_var) {
        (Some(u), _) => Some(u.clone()),
        (None, Some(v)) => std::env::var(v).ok().filter(|u| !u.trim().is_empty()),
        _ => None,
    }
}

/// The values of the arguments a tool's contract types `Url`: where a call
/// would send the engine besides the tool's own address.
pub fn url_args(f: &File, full: &str, args: &Value) -> Vec<(String, String)> {
    let mut out = vec![];
    let Some(c) = f.contract(full) else {
        return out;
    };
    for (name, ty) in &c.inputs {
        if matches!(ty.solid(), Type::Url) {
            if let Some(v) = args.get(name).and_then(Value::as_str) {
                out.push((name.clone(), v.to_string()));
            }
        }
    }
    out
}

/// What the egress policy says of a call to a tool by an agent: the tool's
/// own address and each `Url` argument, by name alone (no lookup). `None`:
/// it may go.
pub fn tool_refusal(f: &File, agent: Option<&str>, full: &str, args: &Value) -> Option<String> {
    if !said(f) {
        return None;
    }
    let r = rules(f, agent);
    if r.is_empty() {
        return None;
    }
    if let Some((url, why)) = call_refusal(&r, f, full, args) {
        return Some(format!("`{full}` is at {}: {why}", crate::net::hide(&url)));
    }
    for (does, url) in side_urls(f, full, args) {
        if let Some(why) = r.refuses_below(&url) {
            return Some(format!(
                "`{full}` {does} at {}: {why}",
                crate::net::hide(&url)
            ));
        }
    }
    for (name, url) in url_args(f, full, args) {
        if let Some(why) = r.refuses_url(&url) {
            return Some(format!(
                "`{full}`: its `{name}` is {}: {why}",
                crate::net::hide(&url)
            ));
        }
    }
    None
}

/// The same, for a tool offered to an agent, as far as the compiler can
/// tell: its literal address.
pub fn offered_refusal(f: &File, agent: &str, full: &str) -> Option<String> {
    if !said(f) {
        return None;
    }
    let r = rules(f, Some(agent));
    let set = full.split('.').next()?;
    let e = f.tools.iter().find(|e| e.name == set)?;
    let url = e.url.as_deref()?;
    if crate::hosts::may_be_let(f, url) {
        return None;
    }
    let why = match request(f, full) {
        Some((_, tool)) => written_refusal(&r, url, tool),
        None => r.refuses_below(url),
    };
    why.map(|why| format!("`{full}` is at {}: {why}", crate::net::hide(url)))
}

/// Why what the program sends to a place it names may not go there. Of a set
/// of requests each tool is asked about: one that can never be called is a
/// mistake, as a host that no list has.
fn dest_refusal(r: &Rules, f: &File, d: &Dest) -> Option<String> {
    let set = d.what.strip_prefix("tools ");
    let set = set.and_then(|name| f.tools.iter().find(|e| e.name == name));
    let tools = set.iter().flat_map(|e| &e.apis);
    let mut tools = tools
        .filter(|t| request(f, &format!("{}.{}", set.map_or("", |e| &e.name), t.name)).is_some());
    let Some(first) = tools.next() else {
        return r.refuses_below(&d.url);
    };
    let refused = |t: &ApiTool| written_refusal(r, &d.url, t);
    [first].into_iter().chain(tools).find_map(refused)
}

/// What the compiler refuses: lines that name no such agent or a host that
/// is no host, and the literal addresses of the program that its own policy
/// does not let it speak to.
pub fn check(f: &File) -> Vec<(usize, String)> {
    let mut out = vec![];
    for l in &f.egress {
        if let Some(a) = &l.agent {
            if f.agent(a).is_none() {
                out.push((
                    l.line,
                    format!(
                        "`egress` in the policy for `{a}`: agent `{a}` is not declared{}",
                        crate::check::near(a, f.agents.iter().map(|x| x.name.as_str()))
                    ),
                ));
            }
        }
        for p in &l.allow {
            if let Some(why) = entry_problem(p) {
                out.push((l.line, format!("`egress allow`: {why}")));
            }
        }
    }
    if !said(f) {
        return out;
    }
    let program = rules(f, None);
    for d in destinations(f).into_iter().filter(|d| d.literal) {
        // An agent is spoken to under its own policy as well.
        let r = match &d.agent {
            Some(a) => rules(f, Some(a)),
            None => program.clone(),
        };
        let some = crate::hosts::may_be_let(f, &d.url);
        if let Some(why) = dest_refusal(&r, f, &d).filter(|_| !some) {
            out.push((
                d.line,
                format!(
                    "{} is at {}: {why}. Name the host in the policy's `egress allow`, or change the address",
                    d.what,
                    crate::net::hide(&d.url)
                ),
            ));
        }
    }
    out
}

/// What `leash doctor` says of where the program speaks to.
pub fn report(f: &File) -> Vec<String> {
    let mut out = vec![];
    let dests = destinations(f);
    let policy = said(f);
    if !policy && dests.is_empty() {
        return out;
    }
    if policy {
        for l in &f.egress {
            let who = l
                .agent
                .as_deref()
                .map(|a| format!(" (policy for {a})"))
                .unwrap_or_default();
            if l.deny_private {
                out.push(format!("egress deny private{who}"));
            } else {
                out.push(format!("egress allow [{}]{who}", l.allow.join(", ")));
            }
        }
    }
    for d in &dests {
        let host = crate::net::host_of(&d.url);
        let r = rules(f, d.agent.as_deref());
        let state = if !policy {
            String::new()
        } else {
            match dest_refusal(&r, f, d) {
                Some(_) if crate::hosts::may_be_let(f, &d.url) => {
                    "  held to it at each call".to_string()
                }
                None => "  allowed".to_string(),
                Some(why) => format!("  REFUSED: {why}"),
            }
        };
        let mut sets = f.tools.iter().filter(|e| e.url.as_ref() == Some(&d.url));
        let shown = match (&d.var, sets.find_map(crate::hosts::at_one_of)) {
            (Some(v), _) => format!("{host} (${v})"),
            (None, Some(at)) => at,
            (None, None) => host,
        };
        out.push(format!("host {:<34} {}{state}", shown, d.what));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_names_a_host_or_all_below_a_name() {
        assert!(host_matches("api.crm.example", "API.crm.example"));
        assert!(host_matches("*.shop.example", "a.shop.example"));
        assert!(host_matches("*.shop.example", "a.b.shop.example"));
        assert!(!host_matches("*.shop.example", "shop.example"));
        assert!(!host_matches("*.shop.example", "evilshop.example"));
        assert!(!host_matches("api.crm.example", "api.crm.example.evil.net"));
        assert!(host_matches("*", "anything.example"));
    }

    #[test]
    fn private_addresses_are_seen_whatever_their_form() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "0.0.0.0",
            "100.64.0.1",
            "::1",
            "fe80::1",
            "fc00::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "64:ff9b::7f00:1",
        ] {
            assert!(is_private_ip(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "8.8.8.8",
            "1.1.1.1",
            "172.32.0.1",
            "2606:4700::1111",
            "100.128.0.1",
        ] {
            assert!(!is_private_ip(ip.parse().unwrap()), "{ip}");
        }
        assert!(private_host("localhost").is_some());
        assert!(private_host("db.localhost").is_some());
        assert!(private_host("2130706433").is_some());
        assert!(private_host("0x7f.0.0.1").is_some());
        assert!(private_host("[::1]").is_some());
        assert!(private_host("api.crm.example").is_none());
    }

    #[test]
    fn a_host_must_be_on_every_list() {
        let r = Rules {
            lists: vec![
                (vec!["*.shop.example".into(), "kb.example".into()], 1, None),
                (vec!["kb.example".into()], 2, Some("care".into())),
            ],
            deny_private: true,
        };
        assert!(r.refuses_url("https://kb.example/x").is_none());
        let why = r.refuses_url("https://a.shop.example/x").unwrap();
        assert!(why.contains("policy for care"), "{why}");
        assert!(r
            .refuses_url("https://evil.example/")
            .unwrap()
            .contains("egress allow"));
        let only_private = Rules {
            deny_private: true,
            ..Default::default()
        };
        assert!(only_private.refuses_url("http://127.0.0.1:9/").is_some());
        assert!(only_private
            .refuses_url("http://127.0.0.1@evil.example/")
            .is_none());
        assert!(only_private
            .refuses_url("http://169.254.169.254/latest")
            .is_some());
    }

    #[test]
    fn a_name_that_is_a_machines_own_is_refused_whole_and_a_pin_lasts_the_call() {
        let why = resolve_public("http://127.0.0.1:9/x").unwrap_err();
        assert!(why.contains("private"), "{why}");
        let why = resolve_public("http://localhost:9/x").unwrap_err();
        assert!(why.contains("private"), "{why}");
        let addrs: Vec<SocketAddr> = vec!["93.184.216.34:443".parse().unwrap()];
        assert!(pinned("https://a.example/x").is_none());
        {
            let _pin = pin("https://a.example/x", addrs.clone());
            assert_eq!(pinned("https://a.example/y?z=1"), Some(addrs));
            assert!(pinned("https://b.example/x").is_none());
        }
        assert!(pinned("https://a.example/x").is_none());
    }

    #[test]
    fn ports_follow_the_scheme() {
        assert_eq!(port_of("https://a.example/x"), 443);
        assert_eq!(port_of("http://a.example/x"), 80);
        assert_eq!(port_of("http://a.example:8080/x"), 8080);
        assert_eq!(port_of("http://[::1]:9000/"), 9000);
    }

    #[test]
    fn a_pattern_that_is_no_host_is_said() {
        assert!(pattern_problem("api.crm.example").is_none());
        assert!(pattern_problem("*.shop.example").is_none());
        assert!(pattern_problem("https://a.example").is_some());
        assert!(pattern_problem("a.example/x").is_some());
        assert!(pattern_problem("a.example:80").is_some());
        assert!(pattern_problem("a*.example").is_some());
        for good in [
            "https://a.example",
            "https://a.example/orders/",
            "http://127.0.0.1:8080/orders",
            "https://*.shop.example:8443/v1/",
            "http://[::1]:9000/",
            "http://a.example",
            "http://*",
        ] {
            assert_eq!(entry_problem(good), None, "{good}");
        }
        for bad in [
            "a.example/x",
            "a.example:80",
            "https://a.example/x?y=1",
            "https://me@a.example/",
            "https://a.example/x/../y/",
            "https://a.example/x%2Fy/",
            "https://a*.example/",
            "https://",
            "ftp://a.example/",
        ] {
            assert!(entry_problem(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn an_entry_names_a_part_of_a_service() {
        let of = "https://shop.example/orders/";
        for within in [
            "https://shop.example/orders/",
            "https://shop.example/orders/1",
            "https://SHOP.example:443/orders/1/lines?all=yes#x",
            "https://shop.example/x/../orders/1",
            "https://shop.example/orders/a%2Fb",
            "https://shop.example/orders/50%25",
            "https://shop.example/%6Frders/1",
            "https://shop.example/orders/a/../b",
        ] {
            assert!(lets(of, within), "{within}");
        }
        for without in [
            "https://shop.example/orders",
            "https://shop.example/orders-of-others/1",
            "https://shop.example/customers/1",
            "https://shop.example/",
            "http://shop.example/orders/1",
            "https://shop.example:8443/orders/1",
            "https://a.shop.example/orders/1",
            "https://shop.example.evil.example/orders/1",
            "https://shop.example@evil.example/orders/1",
            "https://evil.example/https://shop.example/orders/1",
            "https://shop.example/orders/../customers/1",
            "https://shop.example/orders/%2e%2e/customers/1",
            "https://shop.example/orders/%252e%252e/customers/1",
            "https://shop.example/orders/..%2Fcustomers/1",
            "https://shop.example/orders/..%252Fcustomers/1",
            "https://shop.example/orders/..\\customers/1",
            "https://shop.example/orders/..%5Ccustomers/1",
            "https://shop.example/orders/..;/customers/1",
            "https://shop.example/orders/..;a=b/customers/1",
            "https://shop.example/orders%2F1",
            "https://shop.example/Orders/1",
            "orders/1",
        ] {
            assert!(!lets(of, without), "{without}");
        }
        // Without its last slash it is that address too, and what is below.
        let of = "https://*.shop.example:8443/orders";
        assert!(lets(of, "https://a.shop.example:8443/orders"));
        assert!(lets(of, "https://a.shop.example:8443/orders/1"));
        assert!(!lets(of, "https://a.shop.example:8443/orders-of-others"));
        assert!(!lets(of, "https://shop.example:8443/orders"));
        // The whole of a service, over https alone.
        assert!(lets("https://shop.example", "https://shop.example/x/y"));
        assert!(!lets("https://shop.example", "http://shop.example/x/y"));
        assert!(lets("http://[::1]:9000/a/", "http://[::1]:9000/a/b"));
    }

    #[test]
    fn a_part_is_let_as_far_as_its_address_is_known() {
        let r = Rules {
            lists: vec![(vec!["https://shop.example/v1/orders/".into()], 1, None)],
            deny_private: false,
        };
        let start = |u: &str| r.refuses_known(u, Known::Start).is_none();
        assert!(start("https://shop.example/v1/"));
        assert!(start("https://shop.example/v1/orders/"));
        assert!(!start("https://shop.example/v1/customers/"));
        assert!(!start("https://other.example/v1/"));
        // What is asked below an address must all be let.
        assert!(r.refuses_below("https://shop.example/v1").is_some());
        assert!(r.refuses_below("https://shop.example/v1/orders").is_none());
        // Of a host alone nobody can tell which part is asked for.
        assert!(r.refuses_host("shop.example").is_some());
        assert!(r.names_host("shop.example", true));
        let why = r.refuses_url("https://shop.example/v1/customers/1");
        assert!(why
            .unwrap()
            .starts_with("`https://shop.example/v1/customers/1` is not in"));
        let why = r.refuses_url("https://evil.example/v1/orders/1");
        assert!(why.unwrap().starts_with("`evil.example` is not in"));
    }
}
