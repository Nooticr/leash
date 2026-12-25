//! The one way out of the sandbox: `sandbox { network: ["pypi.org"] }`.
//!
//! The code still has no network: it runs in a network namespace of its own,
//! where there is nothing but its own loopback. On that loopback stands one
//! door, a proxy, and it is the engine that answers there: the listening
//! socket is made by the child in its namespace, before the code starts, and
//! handed to the engine. `pip`, `npm`, `git` and `curl` find it by the
//! variables they all read (`HTTPS_PROXY`).
//!
//! The engine opens a connection only to a host the program names, on the
//! ports 80 and 443 or the one it says, held to the policy's `egress` like
//! any request of its own, and never to an address of this machine or its
//! network unless the policy names that host. It holds *where* the code
//! speaks; it does not read what is said there.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use crate::egress::Rules;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The port of the door, in a namespace where nothing else is.
pub const PORT: u16 = 3128;
/// The connections open at once, and the longest a head may be.
const MOST: usize = 64;
const HEAD: usize = 64 * 1024;
const CONNECT: Duration = Duration::from_secs(20);

/// The variables that name certificates of the machine's: behind a proxy
/// that signs with its own, nothing is trusted without them.
const TRUST: [&str; 8] = [
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    "REQUESTS_CA_BUNDLE",
    "CURL_CA_BUNDLE",
    "PIP_CERT",
    "GIT_SSL_CAINFO",
    "CARGO_HTTP_CAINFO",
];

/// Where the code may go, and what became of it.
#[derive(Clone, Default)]
pub struct Way {
    /// As written: `pypi.org`, `*.npmjs.org`, `git.internal:8443`.
    pub hosts: Vec<String>,
    pub rules: Rules,
    /// A test reaches nothing.
    pub test: bool,
    told: Arc<Mutex<Told>>,
}

#[derive(Default)]
struct Told {
    reached: Vec<String>,
    refused: Vec<String>,
}

/// `git.internal:8443` as its host and its port.
fn split(said: &str) -> (&str, Option<u16>) {
    match said.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') || h.ends_with(']') => match p.parse() {
            Ok(p) => (h, Some(p)),
            Err(_) => (said, None),
        },
        _ => (said, None),
    }
}

/// What is wrong with a host of `network`, if anything.
pub fn problem(said: &str) -> Option<String> {
    let (host, port) = split(said);
    if host == "*" {
        return Some("`*` is every host there is: name the ones the code needs (`\"pypi.org\"`, `\"files.pythonhosted.org\"`)".into());
    }
    if port == Some(0) || said.starts_with("http://") {
        return Some(format!(
            "`{said}`: write the host alone, or with a port (`\"git.internal:8443\"`)"
        ));
    }
    crate::egress::pattern_problem(host)
}

/// The host of an entry, without its port: for the policy.
pub fn host_of(said: &str) -> &str {
    split(said).0
}

impl Way {
    pub fn new(hosts: &[String], rules: Rules, test: bool) -> Way {
        Way {
            hosts: hosts.to_vec(),
            rules,
            test,
            ..Default::default()
        }
    }

    /// What the code is given so that its programs find the door.
    pub fn variables(&self) -> Vec<(String, String)> {
        let at = format!("http://127.0.0.1:{PORT}");
        let mut vars: Vec<(String, String)> = [
            "HTTPS_PROXY",
            "https_proxy",
            "HTTP_PROXY",
            "http_proxy",
            "ALL_PROXY",
            "all_proxy",
        ]
        .iter()
        .map(|v| (v.to_string(), at.clone()))
        .collect();
        for v in ["NO_PROXY", "no_proxy"] {
            vars.push((v.into(), "localhost,127.0.0.1,::1".into()));
        }
        if let Some(options) = node_options() {
            vars.push(("NODE_USE_ENV_PROXY".into(), "1".into()));
            vars.push(("NODE_OPTIONS".into(), options.into()));
        }
        for v in TRUST {
            if let Ok(file) = std::env::var(v) {
                if !file.is_empty() {
                    vars.push((v.into(), file));
                }
            }
        }
        vars
    }

    /// What the code reads besides: the certificates it trusts, and the names
    /// of its own loopback.
    pub fn reads(&self) -> Vec<std::path::PathBuf> {
        let system = [
            "/etc/hosts",
            "/etc/ssl",
            "/etc/pki",
            "/etc/ca-certificates",
            "/etc/ca-certificates.conf",
        ];
        let trusted = TRUST.iter().filter_map(|v| std::env::var(v).ok());
        system
            .iter()
            .map(|p| p.to_string())
            .chain(trusted)
            .filter(|p| !p.is_empty())
            .map(Into::into)
            .collect()
    }

    /// The hosts it spoke to, once it has ended.
    pub fn reached(&self) -> Vec<String> {
        self.told.lock().unwrap().reached.clone()
    }

    /// Said after a failure: which hosts were refused, and why.
    pub fn note(&self) -> String {
        let refused = self.told.lock().unwrap().refused.clone();
        match refused.is_empty() {
            true => String::new(),
            false => format!("\n(the network: {})", refused.join("; ")),
        }
    }

    /// Why this host may not be spoken to, by its name alone.
    fn refuses(&self, host: &str, port: u16) -> Option<String> {
        if self.test {
            return Some(format!("a test reaches no network, not `{host}` either"));
        }
        let named = self.hosts.iter().any(|h| {
            let (h, p) = split(h);
            crate::egress::host_matches(h.trim_matches(['[', ']']), host)
                && p.map_or(port == 443 || port == 80, |p| p == port)
        });
        if !named {
            let shown = match port {
                443 | 80 => host.to_string(),
                p => format!("{host}:{p}"),
            };
            return Some(format!(
                "`{shown}` is not one of `sandbox {{ network: [{}] }}`",
                self.hosts.join(", ")
            ));
        }
        self.rules.refuses_host(host)
    }

    fn open(&self, host: &str, port: u16, plain: bool) -> Result<Out, String> {
        let host = host.trim_matches(['[', ']']).to_ascii_lowercase();
        if let Some(why) = self.refuses(&host, port) {
            return Err(why);
        }
        let named = self.rules.names_host(&host, true) && !self.rules.deny_private;
        let upstream = proxy_of(plain)?;
        let addrs: Vec<SocketAddr> = match (host.as_str(), port).to_socket_addrs() {
            Ok(a) => a.collect(),
            // Behind a proxy, a name this machine cannot look up is the proxy's.
            Err(_) if upstream.is_some() => vec![],
            Err(e) => return Err(format!("`{host}` does not resolve: {e}")),
        };
        let private = addrs.iter().find(|a| crate::egress::is_private_ip(a.ip()));
        if let (Some(bad), false) = (private, named) {
            return Err(format!(
                "`{host}` is {}, an address of this machine or its network: the code reaches it only if the policy's `egress allow` names the host too",
                bad.ip()
            ));
        }
        if let (Some(up), None) = (upstream, private) {
            return up.to(&host, port, plain);
        }
        let mut why = format!("`{host}` resolves to no address");
        for a in addrs {
            match TcpStream::connect_timeout(&a, CONNECT) {
                Ok(s) => return Ok(Out::Direct(s)),
                Err(e) => why = format!("`{host}` does not answer: {e}"),
            }
        }
        Err(why)
    }

    /// Answers at the door until `stop`. The threads end with their
    /// connections, and these with the code.
    pub fn serve(&self, door: TcpListener, stop: Arc<AtomicBool>) {
        let way = self.clone();
        std::thread::spawn(move || {
            let _ = door.set_nonblocking(true);
            let open = Arc::new(AtomicUsize::new(0));
            while !stop.load(Ordering::Relaxed) {
                match door.accept() {
                    Ok((s, _)) if open.load(Ordering::Relaxed) < MOST => {
                        let _ = s.set_nonblocking(false);
                        let (way, open) = (way.clone(), open.clone());
                        open.fetch_add(1, Ordering::Relaxed);
                        std::thread::spawn(move || {
                            way.answer(s);
                            open.fetch_sub(1, Ordering::Relaxed);
                        });
                    }
                    Ok(_) => {}
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
    }

    fn answer(&self, mut from: TcpStream) {
        let _ = from.set_read_timeout(Some(Duration::from_secs(60)));
        let Some((head, rest)) = head_of(&mut from) else {
            return;
        };
        let said = String::from_utf8_lossy(&head).into_owned();
        let mut lines = said.split("\r\n");
        let first = lines.next().unwrap_or("");
        let mut words = first.split(' ');
        let (method, target) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
        let tunnel = method == "CONNECT";
        let place = match tunnel {
            true => Some((target, "")),
            false => target.strip_prefix("http://").map(|t| {
                let cut = t.find(['/', '?']).unwrap_or(t.len());
                t.split_at(cut)
            }),
        };
        let Some((authority, path)) = place else {
            let why = "this is the way out of a sandbox: a proxy, spoken to as one";
            return refuse(from, 400, why);
        };
        let authority = authority.rsplit('@').next().unwrap_or("");
        let (host, port) = split(authority);
        let port = port.unwrap_or(if tunnel { 443 } else { 80 });
        let shown = host.trim_matches(['[', ']']).to_ascii_lowercase();
        let out = match self.open(host, port, !tunnel) {
            Ok(out) => out,
            Err(why) => {
                let mut told = self.told.lock().unwrap();
                if !told.refused.contains(&why) && told.refused.len() < 20 {
                    told.refused.push(why.clone());
                }
                drop(told);
                return refuse(from, 403, &why);
            }
        };
        {
            let mut told = self.told.lock().unwrap();
            if !told.reached.contains(&shown) && told.reached.len() < 100 {
                told.reached.push(shown.clone());
            }
        }
        let (mut to, first_line) = match out {
            Out::Direct(s) => {
                let path = match path {
                    "" => "/".to_string(),
                    p if p.starts_with('?') => format!("/{p}"),
                    p => p.to_string(),
                };
                (s, format!("{method} {path} HTTP/1.1\r\n"))
            }
            Out::Proxy(s, auth) => (s, format!("{method} {target} HTTP/1.1\r\n{auth}")),
        };
        if tunnel {
            if from
                .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .is_err()
            {
                return;
            }
        } else {
            // One request to a connection: the next may be for another host.
            let mut head = first_line;
            for l in lines.filter(|l| !l.is_empty()) {
                let name = l.split(':').next().unwrap_or("").trim();
                let ours = ["connection", "proxy-connection", "proxy-authorization"];
                if !ours.iter().any(|o| name.eq_ignore_ascii_case(o)) {
                    head.push_str(l);
                    head.push_str("\r\n");
                }
            }
            head.push_str("Connection: close\r\n\r\n");
            if to.write_all(head.as_bytes()).is_err() {
                return refuse(from, 502, "the connection was cut");
            }
        }
        if to.write_all(&rest).is_ok() {
            both_ways(from, to);
        }
    }
}

enum Out {
    Direct(TcpStream),
    /// Through the proxy of this machine, and what it is told of who asks.
    Proxy(TcpStream, String),
}

/// The proxy between this machine and the network, if there is one.
pub(crate) struct Upstream {
    at: String,
    auth: String,
}

pub(crate) fn proxy_of(plain: bool) -> Result<Option<Upstream>, String> {
    let names: [&str; 4] = match plain {
        true => ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"],
        false => ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"],
    };
    let set = names.iter().find_map(|v| {
        let x = std::env::var(v).ok()?;
        (!x.trim().is_empty()).then(|| x.trim().to_string())
    });
    let Some(url) = set else { return Ok(None) };
    let rest = match url.split_once("://") {
        Some(("http", rest)) => rest,
        None => url.as_str(),
        Some((scheme, _)) => {
            return Err(format!(
                "this machine's proxy is spoken to by `{scheme}://`, which the sandbox's way out does not do"
            ))
        }
    };
    let rest = rest.trim_end_matches('/');
    let (who, at) = match rest.rsplit_once('@') {
        Some((who, at)) => (Some(who), at),
        None => (None, rest),
    };
    let auth = who.map_or(String::new(), |who| {
        use base64::Engine;
        let who = base64::engine::general_purpose::STANDARD.encode(unescaped(who));
        format!("Proxy-Authorization: Basic {who}\r\n")
    });
    let at = match split(at).1 {
        Some(_) => at.to_string(),
        None => format!("{at}:80"),
    };
    Ok(Some(Upstream { at, auth }))
}

/// `%40` as it is meant.
fn unescaped(s: &str) -> Vec<u8> {
    let (b, mut out, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() {
        let hex = (b[i] == b'%')
            .then(|| b.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    out
}

impl Upstream {
    /// Where the proxy is, and what asks it for a way to a host.
    pub(crate) fn asks(&self, host: &str, port: u16) -> (String, String) {
        let host = match host.contains(':') {
            true => format!("[{host}]"),
            false => host.to_string(),
        };
        let ask = format!(
            "CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n{}\r\n",
            self.auth
        );
        (self.at.clone(), ask)
    }

    fn to(self, host: &str, port: u16, plain: bool) -> Result<Out, String> {
        let no = |e: String| format!("this machine's proxy does not lead to `{host}`: {e}");
        let addrs = self.at.to_socket_addrs().map_err(|e| no(e.to_string()))?;
        let mut last = String::from("it has no address");
        let mut to = None;
        for a in addrs {
            match TcpStream::connect_timeout(&a, CONNECT) {
                Ok(s) => {
                    to = Some(s);
                    break;
                }
                Err(e) => last = e.to_string(),
            }
        }
        let mut to = to.ok_or_else(|| no(last))?;
        if plain {
            return Ok(Out::Proxy(to, self.auth));
        }
        let (_, ask) = self.asks(host, port);
        to.write_all(ask.as_bytes())
            .map_err(|e| no(e.to_string()))?;
        let _ = to.set_read_timeout(Some(Duration::from_secs(60)));
        // Nothing follows its head before we speak: the client begins TLS.
        let (head, _) = head_of(&mut to).ok_or_else(|| no("it cut the connection".into()))?;
        let head = String::from_utf8_lossy(&head).into_owned();
        let status = head.lines().next().unwrap_or("").to_string();
        if status.split(' ').nth(1).is_none_or(|c| !c.starts_with('2')) {
            return Err(no(crate::redact::text(&status)));
        }
        Ok(Out::Direct(to))
    }
}

/// The head of a message, and what was read past it.
fn head_of(s: &mut TcpStream) -> Option<(Vec<u8>, Vec<u8>)> {
    let (mut got, mut chunk) = (vec![], [0u8; 4096]);
    loop {
        if let Some(i) = got.windows(4).position(|w| w == b"\r\n\r\n") {
            let rest = got.split_off(i + 4);
            got.truncate(i);
            return Some((got, rest));
        }
        if got.len() > HEAD {
            return None;
        }
        match s.read(&mut chunk) {
            Ok(0) | Err(_) => return None,
            Ok(n) => got.extend_from_slice(&chunk[..n]),
        }
    }
}

fn refuse(mut to: TcpStream, status: u16, why: &str) {
    let word = if status == 400 {
        "Bad Request"
    } else {
        "Refused"
    };
    let body = format!("leash: {why}\n");
    let _ = write!(
        to,
        "HTTP/1.1 {status} {word}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = to.shutdown(Shutdown::Write);
}

/// What one says goes to the other, until both have ended.
fn both_ways(a: TcpStream, b: TcpStream) {
    let _ = a.set_read_timeout(None);
    let _ = b.set_read_timeout(None);
    let (Ok(mut a2), Ok(mut b2)) = (a.try_clone(), b.try_clone()) else {
        return;
    };
    let up = std::thread::spawn(move || {
        let _ = std::io::copy(&mut a2, &mut b2);
        let _ = b2.shutdown(Shutdown::Write);
        // The code is gone: nobody reads the rest.
        let _ = a2.shutdown(Shutdown::Read);
    });
    let (mut a, mut b) = (a, b);
    let _ = std::io::copy(&mut b, &mut a);
    let _ = a.shutdown(Shutdown::Both);
    let _ = b.shutdown(Shutdown::Both);
    let _ = up.join();
}

/// What makes `fetch` of Node go through a proxy: a Node that knows it, told
/// to keep to little memory when it does. None where Node is older or is not
/// there: `npm` finds the way by itself, and `fetch` does not.
fn node_options() -> Option<&'static str> {
    const SAID: &str = "--disable-wasm-trap-handler --disable-warning=UNDICI-EHPA";
    static KNOWN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    KNOWN
        .get_or_init(|| {
            std::process::Command::new("node")
                .args(["-e", "0"])
                .env("NODE_OPTIONS", SAID)
                .env("NODE_USE_ENV_PROXY", "1")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        })
        .then_some(SAID)
}

/// The two ends the listening socket goes through: the child's, the engine's.
#[cfg(target_os = "linux")]
pub fn pair() -> Result<(std::os::fd::OwnedFd, std::os::fd::OwnedFd), String> {
    use std::os::fd::{FromRawFd, OwnedFd};
    let mut two = [0i32; 2];
    let kind = libc::SOCK_DGRAM | libc::SOCK_CLOEXEC;
    if unsafe { libc::socketpair(libc::AF_UNIX, kind, 0, two.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(unsafe { (OwnedFd::from_raw_fd(two[0]), OwnedFd::from_raw_fd(two[1])) })
}

/// In the child, in its own network namespace and before the code: its
/// loopback is put up. Only system calls: it stands between fork and exec.
#[cfg(target_os = "linux")]
pub unsafe fn loopback_up() {
    let s = libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0);
    if s < 0 {
        return;
    }
    let mut req: libc::ifreq = std::mem::zeroed();
    req.ifr_name[0] = b'l' as libc::c_char;
    req.ifr_name[1] = b'o' as libc::c_char;
    req.ifr_ifru.ifru_flags = (libc::IFF_UP | libc::IFF_RUNNING) as libc::c_short;
    libc::ioctl(s, libc::SIOCSIFFLAGS as _, &req);
    libc::close(s);
}

/// The space for one descriptor in a message between two processes.
#[cfg(target_os = "linux")]
#[repr(C, align(8))]
struct Carried([u8; 64]);

/// In the child too: the door is made on its loopback, and handed over.
#[cfg(target_os = "linux")]
pub unsafe fn hand_over(to: i32) -> std::io::Result<()> {
    let wrong = || Err(std::io::Error::last_os_error());
    let s = libc::socket(libc::AF_INET, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
    if s < 0 {
        return wrong();
    }
    let mut at: libc::sockaddr_in = std::mem::zeroed();
    at.sin_family = libc::AF_INET as libc::sa_family_t;
    at.sin_port = PORT.to_be();
    at.sin_addr.s_addr = u32::from_ne_bytes([127, 0, 0, 1]);
    let size = std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
    if libc::bind(s, (&at as *const libc::sockaddr_in).cast(), size) != 0
        || libc::listen(s, 128) != 0
    {
        return wrong();
    }
    let mut byte = [0u8; 1];
    let mut part = libc::iovec {
        iov_base: byte.as_mut_ptr().cast(),
        iov_len: 1,
    };
    let mut room = Carried([0; 64]);
    let mut msg: libc::msghdr = std::mem::zeroed();
    msg.msg_iov = &mut part;
    msg.msg_iovlen = 1;
    msg.msg_control = room.0.as_mut_ptr().cast();
    msg.msg_controllen = libc::CMSG_SPACE(4) as _;
    let c = libc::CMSG_FIRSTHDR(&msg);
    (*c).cmsg_level = libc::SOL_SOCKET;
    (*c).cmsg_type = libc::SCM_RIGHTS;
    (*c).cmsg_len = libc::CMSG_LEN(4) as _;
    std::ptr::write_unaligned(libc::CMSG_DATA(c).cast::<i32>(), s);
    if libc::sendmsg(to, &msg, 0) != 1 {
        return wrong();
    }
    libc::close(s);
    Ok(())
}

/// The door, as the child handed it over.
#[cfg(target_os = "linux")]
pub fn door(from: std::os::fd::OwnedFd) -> Result<TcpListener, String> {
    use std::os::fd::{AsRawFd, FromRawFd};
    unsafe {
        let mut byte = [0u8; 1];
        let mut part = libc::iovec {
            iov_base: byte.as_mut_ptr().cast(),
            iov_len: 1,
        };
        let mut room = Carried([0; 64]);
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut part;
        msg.msg_iovlen = 1;
        msg.msg_control = room.0.as_mut_ptr().cast();
        msg.msg_controllen = room.0.len() as _;
        let flags = libc::MSG_CMSG_CLOEXEC | libc::MSG_DONTWAIT;
        if libc::recvmsg(from.as_raw_fd(), &mut msg, flags) != 1 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let c = libc::CMSG_FIRSTHDR(&msg);
        if c.is_null() || (*c).cmsg_type != libc::SCM_RIGHTS {
            return Err("it came without the door".into());
        }
        let fd = std::ptr::read_unaligned(libc::CMSG_DATA(c).cast::<i32>());
        Ok(TcpListener::from_raw_fd(fd))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_leads_to_the_hosts_named_and_no_other() {
        let hosts = ["pypi.org", "*.npmjs.org", "git.internal:8443"].map(String::from);
        let way = Way::new(&hosts, Rules::default(), false);
        for (host, port) in [
            ("pypi.org", 443),
            ("pypi.org", 80),
            ("registry.npmjs.org", 443),
            ("git.internal", 8443),
        ] {
            assert_eq!(way.refuses(host, port), None, "{host}:{port}");
        }
        for (host, port) in [
            ("evil.example", 443),
            ("npmjs.org", 443),
            ("pypi.org", 22),
            ("pypi.org.evil.example", 443),
            ("git.internal", 443),
        ] {
            assert!(way.refuses(host, port).is_some(), "{host}:{port}");
        }
        let way = Way::new(&hosts, Rules::default(), true);
        assert!(way.refuses("pypi.org", 443).unwrap().contains("a test"));
    }

    #[test]
    fn a_host_is_named_by_its_name() {
        assert_eq!(problem("pypi.org"), None);
        assert_eq!(problem("*.npmjs.org"), None);
        assert_eq!(problem("git.internal:8443"), None);
        for wrong in [
            "*",
            "https://pypi.org",
            "http://pypi.org",
            "pypi.org/simple",
            "",
            "a:0",
        ] {
            assert!(problem(wrong).is_some(), "{wrong}");
        }
    }

    #[test]
    fn who_asks_of_a_proxy_is_read_as_it_is_meant() {
        assert_eq!(unescaped("a%40b:c%"), b"a@b:c%");
    }
}
