//! `tls bank { hosts: ["api.bank.example"]  cert: BANK_CERT  key: BANK_KEY
//! ca: "certs/bank-ca.pem" }`: what a connection to these hosts shows of
//! itself, and whose word it takes for theirs.
//!
//! A bank, an insurer or a public service often lets in only who shows a
//! certificate of its own (mutual TLS), and a company often signs the
//! certificates of its own servers. Both are said once, by the host, and hold
//! for everything the program sends there: the calls of an `api`, a tool
//! server, a model, a broker, the request for a token.
//!
//! The private key is never part of the program: it is named by the variable
//! that holds it, or that holds the path of its file.

use crate::ast::File;
use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Default)]
pub struct TlsDecl {
    pub name: String,
    /// `api.bank.example`, `*.internal.example`.
    pub hosts: Vec<String>,
    /// The certificate this program shows, with those it was signed by.
    pub cert: Option<Kept>,
    /// The NAME of the variable that holds its private key.
    pub key: Option<String>,
    /// Who signs the certificates of these hosts, in place of the
    /// authorities the machine knows.
    pub ca: Option<Kept>,
    pub line: usize,
}

/// Where a certificate is.
#[derive(Debug, Clone, PartialEq)]
pub enum Kept {
    /// A file of the program's folder.
    File(String),
    /// A variable: it holds the certificate itself, or the path of its file.
    Var(String),
}

impl Kept {
    fn name(&self) -> &str {
        match self {
            Kept::File(n) | Kept::Var(n) => n,
        }
    }

    fn var(&self) -> Option<&str> {
        match self {
            Kept::Var(v) => Some(v),
            Kept::File(_) => None,
        }
    }
}

impl TlsDecl {
    /// The variables it names, each with what it holds.
    pub fn vars(&self) -> Vec<(&'static str, &str)> {
        let cert = self.cert.as_ref().and_then(Kept::var);
        let ca = self.ca.as_ref().and_then(Kept::var);
        [
            ("its certificate", cert),
            ("the key of its certificate", self.key.as_deref()),
            ("who signs there", ca),
        ]
        .into_iter()
        .filter_map(|(what, var)| Some((what, var?)))
        .collect()
    }

    fn holds(&self, host: &str) -> bool {
        self.hosts
            .iter()
            .any(|p| crate::egress::host_matches(p, host))
    }

    /// How near its hosts are to this one: the name itself, then the longest
    /// ending.
    fn near(&self, host: &str) -> usize {
        let of = |p: &String| match p.strip_prefix("*.") {
            Some(rest) if crate::egress::host_matches(p, host) => rest.len(),
            None if crate::egress::host_matches(p, host) => usize::MAX,
            _ => 0,
        };
        self.hosts.iter().map(of).max().unwrap_or(0)
    }
}

/// What the program says of its connections, ready to be used.
#[derive(Clone, Default)]
pub struct Certs {
    all: Arc<Vec<TlsDecl>>,
    root: Option<PathBuf>,
    made: Arc<Mutex<HashMap<usize, Made>>>,
}

/// The paths of what a block holds.
pub(crate) struct Files {
    pub ca: Option<PathBuf>,
    /// The certificate that is shown, and its private key.
    pub own: Option<(PathBuf, PathBuf)>,
}

/// What was made of a block, and of which texts: a certificate that is
/// renewed while a server runs is read again.
struct Made {
    of: [Option<String>; 3],
    config: Arc<rustls::ClientConfig>,
    client: Option<ureq::Agent>,
}

impl Certs {
    pub fn of(file: &File) -> Certs {
        Certs {
            all: Arc::new(file.tls.clone()),
            root: file.root.clone(),
            made: Default::default(),
        }
    }

    /// The block that holds for a host: the one that says it most exactly.
    fn at(&self, host: &str) -> Option<usize> {
        let host = host.trim_matches(['[', ']']);
        (0..self.all.len())
            .filter(|i| self.all[*i].holds(host))
            .max_by_key(|i| self.all[*i].near(host))
    }

    fn text(&self, d: &TlsDecl, k: &Kept) -> Result<String, String> {
        read(k, self.root.as_deref()).map_err(|m| format!("tls `{}`: {m}", d.name))
    }

    fn texts(&self, d: &TlsDecl) -> Result<[Option<String>; 3], String> {
        let key = d.key.clone().map(Kept::Var);
        let one = |k: &Option<Kept>| k.as_ref().map(|k| self.text(d, k)).transpose();
        Ok([one(&d.cert)?, one(&key)?, one(&d.ca)?])
    }

    /// The TLS of a connection to this host, where the program says how.
    /// `safe`: whether the connection is one that TLS makes.
    pub fn config(
        &self,
        host: &str,
        safe: bool,
    ) -> Result<Option<Arc<rustls::ClientConfig>>, String> {
        let Some(i) = self.at(host) else {
            return Ok(None);
        };
        match safe {
            true => self.kept(i, |m| m.config.clone()).map(Some),
            false => Err(self.bare(i, host)),
        }
    }

    fn kept<T>(&self, i: usize, with: impl FnOnce(&mut Made) -> T) -> Result<T, String> {
        let d = &self.all[i];
        let of = self.texts(d)?;
        let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
        if made.get(&i).is_none_or(|m| m.of != of) {
            let config = Arc::new(config(d, &of)?);
            let client = None;
            made.insert(i, Made { of, config, client });
        }
        Ok(with(made.get_mut(&i).expect("it was just made")))
    }

    /// The same as files, for a driver that reads no other.
    pub(crate) fn files(&self, host: &str) -> Result<Option<Files>, String> {
        let Some(i) = self.at(host) else {
            return Ok(None);
        };
        let d = &self.all[i];
        // What is wrong with them is said before the driver reads them.
        self.kept(i, |_| ())?;
        let from = |p: &str| {
            let root = self.root.as_deref();
            root.map_or_else(|| PathBuf::from(p), |r| r.join(p))
        };
        let one = |k: &Kept| {
            match k {
            Kept::File(p) => Ok(from(p)),
            Kept::Var(v) => match std::env::var(v) {
                Ok(t) if !t.contains("-----BEGIN") => Ok(from(t.trim())),
                _ => Err(format!(
                    "tls `{}`: for MySQL, `{v}` holds the path of a file, and not what is in it: its driver reads files alone",
                    d.name
                )),
            },
        }
        };
        let key = d.key.clone().map(Kept::Var);
        let own = d.cert.as_ref().zip(key.as_ref());
        Ok(Some(Files {
            ca: d.ca.as_ref().map(one).transpose()?,
            own: own
                .map(|(c, k)| Ok::<_, String>((one(c)?, one(k)?)))
                .transpose()?,
        }))
    }

    /// Why nothing goes to this place as it stands: its host is one that TLS
    /// is said of, and it is spoken to without.
    fn bare(&self, i: usize, place: &str) -> String {
        format!(
            "{}: `tls {}` says how a connection to this host is made safe, and this one is not (`https://` is): nothing was sent",
            crate::net::hide(place),
            self.all[i].name
        )
    }

    fn plain(&self, i: usize, url: &str) -> Result<(), String> {
        match url.to_ascii_lowercase().starts_with("https://") {
            true => Ok(()),
            false => Err(self.bare(i, url)),
        }
    }

    /// A client for this address, with what it shows and whom it believes.
    pub fn client(
        &self,
        url: &str,
        client: ureq::AgentBuilder,
    ) -> Result<ureq::AgentBuilder, String> {
        let Some(i) = self.at(&crate::net::host_of(url)) else {
            return Ok(client);
        };
        self.plain(i, url)?;
        Ok(client.tls_config(self.kept(i, |m| m.config.clone())?))
    }

    /// The client of a host the program says it of, made once, so that one
    /// connection serves several calls.
    pub fn agent(
        &self,
        url: &str,
        client: impl FnOnce() -> ureq::AgentBuilder,
    ) -> Result<Option<ureq::Agent>, String> {
        let Some(i) = self.at(&crate::net::host_of(url)) else {
            return Ok(None);
        };
        self.plain(i, url)?;
        self.kept(i, |m| {
            let made = || client().tls_config(m.config.clone()).build();
            match &m.client {
                Some(c) => c.clone(),
                None => {
                    let c = made();
                    m.client = Some(c.clone());
                    c
                }
            }
        })
        .map(Some)
    }
}

/// A certificate or a key, as text.
fn read(k: &Kept, root: Option<&std::path::Path>) -> Result<String, String> {
    let name = k.name();
    let open = |path: &std::path::Path| {
        std::fs::read_to_string(path).map_err(|e| format!("`{name}`: the file it names: {e}"))
    };
    let from = |p: &str| root.map_or_else(|| PathBuf::from(p), |r| r.join(p));
    match k {
        Kept::File(p) => {
            std::fs::read_to_string(from(p)).map_err(|e| format!("the file `{p}`: {e}"))
        }
        Kept::Var(v) => match std::env::var(v) {
            Ok(t) if t.contains("-----BEGIN") => Ok(t.replace("\\n", "\n")),
            Ok(p) if !p.trim().is_empty() => open(&from(p.trim())),
            _ => Err(format!("`{v}` is not set")),
        },
    }
}

fn certs(text: &str) -> Result<Vec<CertificateDer<'static>>, String> {
    let all = CertificateDer::pem_slice_iter(text.as_bytes())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    match all.is_empty() {
        true => Err("no certificate is in it (`-----BEGIN CERTIFICATE-----`)".into()),
        false => Ok(all),
    }
}

fn authorities(text: &str) -> Result<rustls::RootCertStore, String> {
    let mut roots = rustls::RootCertStore::empty();
    match roots.add_parsable_certificates(certs(text)?).0 {
        0 => Err("no certificate in it is one that can sign others".into()),
        _ => Ok(roots),
    }
}

fn config(d: &TlsDecl, of: &[Option<String>; 3]) -> Result<rustls::ClientConfig, String> {
    let said = |k: &Option<Kept>, m: String| {
        let name = k.as_ref().map_or("", Kept::name);
        format!("tls `{}`: `{name}`: {m}", d.name)
    };
    let [cert, key, ca] = of;
    let builder = match ca {
        None => crate::natsauth::known()?,
        Some(t) => crate::natsauth::believing(authorities(t).map_err(|m| said(&d.ca, m))?)?,
    };
    let (Some(cert), Some(key)) = (cert, key) else {
        return Ok(builder.with_no_client_auth());
    };
    let its = d.key.clone().map(Kept::Var);
    let chain = certs(cert).map_err(|m| said(&d.cert, m))?;
    shown(builder, chain, key.as_bytes()).map_err(|m| said(&its, m))
}

/// A connection that shows this certificate, with its private key.
pub(crate) fn shown(
    builder: rustls::ConfigBuilder<rustls::ClientConfig, rustls::client::WantsClientCert>,
    chain: Vec<CertificateDer<'static>>,
    key: &[u8],
) -> Result<rustls::ClientConfig, String> {
    let key = PrivateKeyDer::from_pem_slice(key).map_err(|_| {
        "no private key is in it (`-----BEGIN PRIVATE KEY-----`, without a password)"
    })?;
    builder
        .with_client_auth_cert(chain, key)
        .map_err(|e| match e {
            rustls::Error::InconsistentKeys(_) => "it is not the key of that certificate".into(),
            e => e.to_string(),
        })
}

/// Why this is no host a block can be of.
fn no_host(p: &str) -> Option<&'static str> {
    if p.contains("://") || p.contains('/') {
        return Some("write the host alone, without `https://` and without a path");
    }
    let name = p.strip_prefix("*.").unwrap_or(p);
    if name.contains('*') {
        return Some("a host is written out, or is what ends in one (`*.bank.example`): a certificate is not shown to everybody");
    }
    let six = name.trim_matches(['[', ']']);
    if six.parse::<std::net::Ipv6Addr>().is_ok() {
        return None;
    }
    if name.contains(':') {
        return Some("write the host without its port: it holds for each of them");
    }
    let fit = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == '_';
    let wide = p.starts_with("*.") && !name.contains('.');
    match name.is_empty() || !name.chars().all(fit) || name.starts_with('.') || wide {
        true => Some("it is no name of a host (`api.bank.example`, `*.bank.example`)"),
        false => None,
    }
}

/// What is wrong with the blocks of a program, each at its line.
pub fn problems(f: &File) -> Vec<(usize, String)> {
    let mut out = vec![];
    let mut names: HashMap<&str, usize> = HashMap::new();
    let mut hosts: HashMap<String, &str> = HashMap::new();
    let (all, whole) = spoken_to(f);
    for d in &f.tls {
        let mut err = |m: String| out.push((d.line, format!("tls `{}`: {m}", d.name)));
        if names.insert(&d.name, d.line).is_some() {
            err("declared twice".into());
        }
        if d.hosts.is_empty() {
            err("it says which hosts it is for: `hosts: [\"api.bank.example\"]`".into());
        }
        if d.cert.is_none() && d.key.is_none() && d.ca.is_none() {
            err("it holds the certificate this program shows (`cert: BANK_CERT  key: BANK_KEY`), who signs those of the hosts (`ca: \"certs/bank-ca.pem\"`), or both".into());
        }
        match (&d.cert, &d.key) {
            (Some(_), None) => err("a certificate is shown with its private key: `key: BANK_KEY`, the variable that holds it, or the path of its file".into()),
            (None, Some(k)) => err(format!("`key: {k}` is the private key of a certificate: `cert:` says which")),
            _ => {}
        }
        for p in &d.hosts {
            if let Some(why) = no_host(p) {
                err(format!("`{p}`: {why}"));
            } else if let Some(other) = hosts.insert(p.to_ascii_lowercase(), &d.name) {
                err(match other == d.name {
                    true => format!("`{p}` is in its `hosts` twice"),
                    false => format!("`{p}` is also a host of `tls {other}`: one of them says how it is spoken to"),
                });
            } else if whole && !all.iter().any(|h| crate::egress::host_matches(p, h)) {
                let near = crate::check::near(p, all.iter().map(String::as_str));
                err(format!("nothing in this program is at `{p}`{near}"));
            }
        }
        for (word, k) in [("cert", &d.cert), ("ca", &d.ca)] {
            let (Some(Kept::File(p)), Some(root)) = (k, &f.root) else {
                continue;
            };
            let text = read(&Kept::File(p.clone()), Some(root));
            let bad = match text {
                Err(m) => Some(m),
                Ok(t) => certs(&t).err().map(|m| format!("the file `{p}`: {m}")),
            };
            if let Some(m) = bad {
                err(format!("`{word}`: {m}"));
            }
        }
    }
    for d in crate::egress::destinations(f).iter().filter(|d| d.literal) {
        let host = crate::net::host_of(&d.url);
        let Some(t) = f.tls.iter().find(|t| t.holds(&host)) else {
            continue;
        };
        if d.url.starts_with("http://") {
            out.push((d.line, format!("{} is at `{}`, a host of `tls {}`, over `http://`: nothing is encrypted there, and no certificate is shown or read. Use `https://`", d.what, crate::net::hide(&d.url), t.name)));
        }
    }
    out
}

/// The hosts the program's addresses are at, and whether those are all: none
/// is kept in a variable, or comes with a call.
fn spoken_to(f: &File) -> (Vec<String>, bool) {
    let all = crate::egress::destinations(f);
    let sets = || f.tools.iter().chain(&f.handler_sets);
    let doors = sets().filter_map(|e| e.oauth.as_ref());
    let doors = doors.chain(f.doors().filter_map(|e| e.oauth.as_ref()));
    let elsewhere = all.iter().any(|d| !d.literal)
        || sets().any(|e| e.url_var.is_some() || !e.hosts.is_empty() || (e.db && e.url.is_none()))
        || f.agents.iter().any(|a| a.url_var.is_some())
        || f.events
            .iter()
            .any(|d| d.url_var.is_some() || d.registry_var.is_some())
        || f.screens.iter().any(|s| s.url_var.is_some())
        || doors
            .clone()
            .any(|o| o.discovers || o.of_a_cloud() || !o.address_vars().is_empty())
        || (doors.clone()).any(|o| o.written().any(|u| u.contains('{')));
    let mut hosts: Vec<String> = all.iter().map(|d| crate::net::host_of(&d.url)).collect();
    hosts.extend((f.screens.iter().filter_map(|s| s.url.as_deref())).map(crate::net::host_of));
    // A model with no `url` is at its provider's.
    hosts.extend(["api.anthropic.com", "api.openai.com"].map(String::from));
    hosts.sort();
    hosts.dedup();
    (hosts, !elsewhere)
}
