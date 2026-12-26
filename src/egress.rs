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
        bare(pattern).to_ascii_lowercase(),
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

/// A pattern without the `http://` that may stand before it.
pub(crate) fn bare(pattern: &str) -> &str {
    pattern.strip_prefix("http://").unwrap_or(pattern)
}

/// What a pattern of an `egress allow` list must look like.
pub fn pattern_problem(p: &str) -> Option<String> {
    if let Some(host) = p.strip_prefix("https://") {
        return Some(format!(
            "`{p}`: a host is asked over https unless `http://` stands before it: write `{host}` alone"
        ));
    }
    let p = bare(p);
    if p.is_empty() {
        return Some("an empty host".into());
    }
    if p.contains("://") || p.contains('/') || p.contains('@') || p.contains(' ') {
        return Some(format!(
            "`{p}` is not a host: write the name alone (`api.crm.example`), without scheme, path or name and password"
        ));
    }
    if p.contains(':') && !p.starts_with('[') {
        return Some(format!(
            "`{p}` has a port: a host is named by its name alone"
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
                    let p = bare(p).trim_matches(['[', ']']).to_ascii_lowercase();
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
        let said = |p: &String| p.starts_with("http://") && host_matches(p, host);
        !self.lists.is_empty() && self.lists.iter().all(|(list, ..)| list.iter().any(said))
    }

    /// Why a host may not be spoken to, by its name alone.
    pub fn refuses_host(&self, host: &str) -> Option<String> {
        let host = host.to_ascii_lowercase();
        for (list, line, scope) in &self.lists {
            if !list.iter().any(|p| host_matches(p, &host)) {
                return Some(format!(
                    "`{host}` is not in `egress allow [{}]`{} (line {})",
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
            if let Some(why) = private_host(&host) {
                return Some(format!("{why}, and the policy says `egress deny private`"));
            }
        }
        None
    }

    /// Why an address may not be spoken to, by its host.
    pub fn refuses_url(&self, url: &str) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        let host = crate::net::host_of(url);
        if host.is_empty() {
            return Some(format!("{} has no host to check", crate::net::hide(url)));
        }
        self.refuses_host(&host)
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
        for at in [o.at()].into_iter().chain(&o.revoke) {
            let Some(url) = at.now() else { continue };
            out.push(Dest {
                what: format!("tools {} (its sign-in)", e.name),
                url,
                literal: at.var().is_none(),
                var: at.var().map(String::from),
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
        for at in oauth.map(|o| o.at()) {
            let Some(url) = at.now() else { continue };
            out.push(Dest {
                what: format!("events {}, its sign-in", d.name),
                url,
                literal: at.var().is_none(),
                var: at.var().map(str::to_string),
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
    Some(crate::hosts::shown(e, url, full, args))
}

/// The other addresses a tool's set has the engine speak to, and what for:
/// where it signs in, where a shop's keys are read.
pub fn side_urls(f: &File, full: &str) -> Vec<(&'static str, String)> {
    let set = full.split('.').next().unwrap_or("");
    let Some(e) = f.tools.iter().find(|e| e.name == set) else {
        return vec![];
    };
    let signs_in = e
        .oauth
        .iter()
        .filter_map(|o| Some(("signs in", o.at().now()?)));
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
    if let Some(url) = tool_url_for(f, full, args) {
        if let Some(why) = r.refuses_url(&url) {
            return Some(format!("`{full}` is at {}: {why}", crate::net::hide(&url)));
        }
    }
    for (does, url) in side_urls(f, full) {
        if let Some(why) = r.refuses_url(&url) {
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
    r.refuses_url(url)
        .map(|why| format!("`{full}` is at {}: {why}", crate::net::hide(url)))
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
            if let Some(why) = pattern_problem(p) {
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
        if let Some(why) = r.refuses_url(&d.url).filter(|_| !some) {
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
            match r.refuses_url(&d.url) {
                Some(_) if crate::hosts::may_be_let(f, &d.url) => {
                    "  held to it at each call".to_string()
                }
                None => "  allowed".to_string(),
                Some(why) => format!("  REFUSED: {why}"),
            }
        };
        let shown = match &d.var {
            Some(v) => format!("{host} (${v})"),
            None => host,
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
    }
}
