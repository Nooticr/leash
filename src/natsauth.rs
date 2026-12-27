//! What `src/nats.rs` needs to speak to a server that is not on this machine:
//! TLS (the upgrade NATS does after its first `INFO`, with a CA of one's own
//! and a client certificate for mutual TLS), NKey and JWT credentials (the
//! server's nonce, signed with an ed25519 key), and the rule that a password
//! or token is never sent in clear text across a network.
//!
//! Everything here is set by environment variables, so that no secret is in a
//! process list or a shell history, and none is in a URL that gets printed:
//!
//! | variable | what |
//! |---|---|
//! | `LEASH_NATS_CA` | a PEM file: the CA that signed the server's certificate (alone trusted when set; otherwise the system's roots) |
//! | `LEASH_NATS_CERT`, `LEASH_NATS_KEY` | a PEM certificate chain and its private key: mutual TLS |
//! | `LEASH_NATS_NKEY` | a file holding an NKey seed (`SU...`) |
//! | `LEASH_NATS_CREDS` | a `.creds` file: a user JWT and its NKey seed |
//! | `LEASH_NATS_ALLOW_CLEARTEXT_AUTH` | `yes`: send a password or token without TLS to a host that is not this machine |
//!
//! There is no switch that turns certificate verification off.

use ring::signature::{Ed25519KeyPair, KeyPair};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName};
use serde_json::Value;
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Text encodings

const B32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

pub fn base32_encode(data: &[u8]) -> String {
    let mut out = String::new();
    let (mut acc, mut bits) = (0u32, 0u32);
    for &b in data {
        acc = (acc << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(B32[((acc >> bits) & 31) as usize] as char);
        }
        acc &= (1 << bits) - 1;
    }
    if bits > 0 {
        out.push(B32[((acc << (5 - bits)) & 31) as usize] as char);
    }
    out
}

pub fn base32_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = B32.iter().position(|&x| x == c)? as u32;
        acc = (acc << 5) | v;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Base64 with the URL alphabet and no padding, as NATS wants a signature.
pub fn base64url(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let n = match chunk.len() {
            3 => (chunk[0] as u32) << 16 | (chunk[1] as u32) << 8 | chunk[2] as u32,
            2 => (chunk[0] as u32) << 16 | (chunk[1] as u32) << 8,
            _ => (chunk[0] as u32) << 16,
        };
        let chars = chunk.len() + 1;
        for i in 0..chars {
            out.push(A[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

/// CRC-16/XMODEM, the checksum of an NKey.
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in data {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

// ---------------------------------------------------------------------------
// NKeys

const PREFIX_SEED: u8 = 18 << 3;
/// The prefix byte of a user's public key: `U`, the 20th letter, in the top five bits.
const KIND_USER: u8 = 20 << 3;

/// An NKey seed, taken apart: the ed25519 key it holds and what kind of key
/// it makes. The seed is never printed (`Debug` says so).
#[derive(Clone)]
pub struct NKey {
    pair: Arc<Ed25519KeyPair>,
    kind: u8,
}

impl std::fmt::Debug for NKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "NKey({})", self.public())
    }
}

impl NKey {
    /// `SUAM...`: base32 of two prefix bytes, the 32-byte seed and a CRC-16.
    pub fn from_seed(text: &str) -> Result<NKey, String> {
        let decoded = base32_decode(text.trim());
        if let Some(r) = decoded.as_ref().filter(|r| r.len() == 35) {
            if crc16(&r[..33]).to_le_bytes() == [r[33], r[34]] {
                return Err(
                    "this is an NKey, but a public key, not a seed (a seed starts with `S`)".into(),
                );
            }
        }
        let raw = decoded
            .filter(|r| r.len() == 36)
            .ok_or("not an NKey seed (a seed is 58 characters and starts with `S`)")?;
        let crc = u16::from_le_bytes([raw[34], raw[35]]);
        if crc16(&raw[..34]) != crc {
            return Err("not an NKey seed: its checksum is wrong (cut short or mistyped?)".into());
        }
        if raw[0] & 248 != PREFIX_SEED {
            return Err(
                "this is an NKey, but a public key, not a seed (a seed starts with `S`)".into(),
            );
        }
        let kind = ((raw[0] & 7) << 5) | ((raw[1] & 248) >> 3);
        let pair = Ed25519KeyPair::from_seed_unchecked(&raw[2..34])
            .map_err(|_| "not an NKey seed: the key is not an ed25519 key".to_string())?;
        Ok(NKey {
            pair: Arc::new(pair),
            kind,
        })
    }

    /// A seed made fresh, for a test: `(seed text, key)`.
    pub fn generate_user() -> (String, NKey) {
        let mut seed = [0u8; 32];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut seed)
            .expect("the system has randomness");
        let mut raw = vec![PREFIX_SEED | (KIND_USER >> 5), (KIND_USER & 31) << 3];
        raw.extend_from_slice(&seed);
        let c = crc16(&raw);
        raw.extend_from_slice(&c.to_le_bytes());
        let text = base32_encode(&raw);
        let key = NKey::from_seed(&text).expect("a seed just made");
        (text, key)
    }

    /// The public key, as the server knows the user: `UABC...`.
    pub fn public(&self) -> String {
        let mut raw = vec![self.kind];
        raw.extend_from_slice(self.pair.public_key().as_ref());
        let c = crc16(&raw);
        raw.extend_from_slice(&c.to_le_bytes());
        base32_encode(&raw)
    }

    /// The server's nonce, signed: what goes in `sig` of the CONNECT.
    pub fn sign(&self, nonce: &[u8]) -> String {
        base64url(self.pair.sign(nonce).as_ref())
    }

    pub fn raw_public(&self) -> Vec<u8> {
        self.pair.public_key().as_ref().to_vec()
    }
}

/// The JWT and the NKey of a `.creds` file.
pub fn parse_creds(text: &str) -> Result<(String, NKey), String> {
    let block = |what: &str| -> Option<String> {
        let mut lines = text.lines();
        while let Some(l) = lines.next() {
            if l.trim().starts_with("-----BEGIN") && l.contains(what) {
                return lines
                    .next()
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty());
            }
        }
        None
    };
    let jwt = block("JWT").ok_or("no `BEGIN NATS USER JWT` block")?;
    let seed = block("NKEY SEED").ok_or("no `BEGIN USER NKEY SEED` block")?;
    if jwt.split('.').count() != 3 {
        return Err("the JWT block is not a JWT".into());
    }
    Ok((
        jwt,
        NKey::from_seed(&seed).map_err(|e| format!("the seed: {e}"))?,
    ))
}

// ---------------------------------------------------------------------------
// The server's INFO, and what to do with it

/// What the server said of itself that decides how to go on.
#[derive(Debug, PartialEq)]
pub struct Info {
    pub tls_required: bool,
    pub tls_available: bool,
    pub nonce: Option<String>,
    pub auth_required: bool,
}

pub fn parse_info(v: &Value) -> Info {
    Info {
        tls_required: v["tls_required"] == true,
        tls_available: v["tls_available"] == true,
        nonce: v["nonce"].as_str().map(String::from),
        auth_required: v["auth_required"] == true,
    }
}

/// Whether to upgrade the connection to TLS. `wants_tls` is a `tls://` url.
/// A server that requires TLS gets it whatever the url said; a url that says
/// `tls://` is never served in clear text (that would be a downgrade by
/// whoever is between).
pub fn upgrade(wants_tls: bool, info: &Info, addr: &str) -> Result<bool, String> {
    if info.tls_required {
        return Ok(true);
    }
    if wants_tls {
        if info.tls_available {
            return Ok(true);
        }
        return Err(format!(
            "{addr}: asked for TLS (`tls://`), and the server does not offer it: refusing to go on in clear text (turn it on in the server with a `tls {{ ... }}` block, or use `nats://` on a private network)"
        ));
    }
    Ok(false)
}

/// What is sent to the server to say who this is.
#[derive(Clone, Debug)]
pub enum Auth {
    None,
    Token(String),
    User(String, String),
    NKey(NKey),
    Jwt(String, NKey),
}

impl Auth {
    /// A password or a token goes over the wire as it is; a signature does
    /// not reveal the key.
    pub fn sends_a_secret(&self) -> bool {
        matches!(self, Auth::Token(_) | Auth::User(..))
    }

    /// The words `leash doctor` says.
    pub fn kind(&self) -> &'static str {
        match self {
            Auth::None => "no credentials",
            Auth::Token(_) => "a token",
            Auth::User(..) => "a user and password",
            Auth::NKey(_) => "an NKey (the server's nonce signed with ed25519)",
            Auth::Jwt(..) => "a user JWT and its NKey (credentials file)",
        }
    }

    /// Adds the credentials to the CONNECT.
    pub fn apply(&self, connect: &mut Value, nonce: Option<&str>) -> Result<(), String> {
        let need_nonce = || {
            nonce
                .filter(|n| !n.is_empty())
                .ok_or("the server sent no nonce to sign: it is not set up for NKey or JWT users (check `authorization` in its configuration)")
        };
        match self {
            Auth::None => {}
            Auth::Token(t) => connect["auth_token"] = Value::from(t.as_str()),
            Auth::User(u, p) => {
                connect["user"] = Value::from(u.as_str());
                connect["pass"] = Value::from(p.as_str());
            }
            Auth::NKey(k) => {
                let n = need_nonce()?;
                connect["nkey"] = Value::from(k.public());
                connect["sig"] = Value::from(k.sign(n.as_bytes()));
            }
            Auth::Jwt(jwt, k) => {
                let n = need_nonce()?;
                connect["jwt"] = Value::from(jwt.as_str());
                connect["sig"] = Value::from(k.sign(n.as_bytes()));
            }
        }
        Ok(())
    }
}

/// Whether a host is this machine (where nothing crosses a network).
pub fn is_loopback(host: &str) -> bool {
    let h = host.trim_start_matches('[').trim_end_matches(']');
    if h.eq_ignore_ascii_case("localhost") {
        return true;
    }
    h.parse::<std::net::IpAddr>()
        .map(|ip| ip.is_loopback())
        .unwrap_or(false)
}

/// The host of `host:port` (an IPv6 address is in brackets).
pub fn host_of(addr: &str) -> &str {
    if let Some(rest) = addr.strip_prefix('[') {
        return rest.split(']').next().unwrap_or(rest);
    }
    addr.rsplit_once(':').map(|(h, _)| h).unwrap_or(addr)
}

/// The refusal of a secret in clear text to another machine, or `Ok`.
pub fn check_cleartext(
    auth: &Auth,
    tls: bool,
    host: &str,
    allow: bool,
    shown: &str,
) -> Result<(), String> {
    if tls || allow || !auth.sends_a_secret() || is_loopback(host) {
        return Ok(());
    }
    Err(format!(
        "{shown}: refusing to send {} to {host} without TLS: anyone on the way could read it. Use `tls://` (with `LEASH_NATS_CA` for a CA of your own), or an NKey (`LEASH_NATS_NKEY`); on a network you trust, `LEASH_NATS_ALLOW_CLEARTEXT_AUTH=yes` says so",
        auth.kind()
    ))
}

/// A text without the `user:password@` of any address in it.
pub fn scrub(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("://") {
        let (head, tail) = rest.split_at(i + 3);
        out.push_str(head);
        let end = tail
            .find(|c: char| c.is_whitespace() || c == '/' || c == '"' || c == '\'')
            .unwrap_or(tail.len());
        let authority = &tail[..end];
        match authority.rfind('@') {
            Some(at) => out.push_str(&authority[at + 1..]),
            None => out.push_str(authority),
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

// ---------------------------------------------------------------------------
// Options and TLS

/// Everything besides the address that says how to connect.
#[derive(Clone, Default)]
pub struct Options {
    pub ca: Option<std::path::PathBuf>,
    pub cert: Option<std::path::PathBuf>,
    pub key: Option<std::path::PathBuf>,
    pub nkey: Option<std::path::PathBuf>,
    pub creds: Option<std::path::PathBuf>,
    pub allow_cleartext_auth: bool,
}

impl Options {
    pub fn from_env() -> Options {
        let path = |n: &str| {
            std::env::var(n)
                .ok()
                .filter(|v| !v.is_empty())
                .map(std::path::PathBuf::from)
        };
        Options {
            ca: path("LEASH_NATS_CA"),
            cert: path("LEASH_NATS_CERT"),
            key: path("LEASH_NATS_KEY"),
            nkey: path("LEASH_NATS_NKEY"),
            creds: path("LEASH_NATS_CREDS"),
            allow_cleartext_auth: matches!(
                std::env::var("LEASH_NATS_ALLOW_CLEARTEXT_AUTH").as_deref(),
                Ok("yes" | "true" | "1")
            ),
        }
    }

    /// The credentials the files name, if any.
    pub fn file_auth(&self) -> Result<Auth, String> {
        match (&self.nkey, &self.creds) {
            (Some(_), Some(_)) => Err(
                "LEASH_NATS_NKEY and LEASH_NATS_CREDS are both set: a user has one of them".into(),
            ),
            (Some(p), None) => {
                let text = read_secret(p, "LEASH_NATS_NKEY")?;
                // A `.nk` file is the seed alone, perhaps with a newline.
                NKey::from_seed(&text)
                    .map(Auth::NKey)
                    .map_err(|e| format!("LEASH_NATS_NKEY {}: {e}", p.display()))
            }
            (None, Some(p)) => {
                let text = read_secret(p, "LEASH_NATS_CREDS")?;
                parse_creds(&text)
                    .map(|(j, k)| Auth::Jwt(j, k))
                    .map_err(|e| format!("LEASH_NATS_CREDS {}: {e}", p.display()))
            }
            (None, None) => Ok(Auth::None),
        }
    }

    /// Whether anything about TLS is configured.
    pub fn tls_configured(&self) -> bool {
        self.ca.is_some() || self.cert.is_some()
    }

    /// The TLS client configuration: the server is verified, always.
    pub fn tls_config(&self) -> Result<Arc<rustls::ClientConfig>, String> {
        let builder = match &self.ca {
            Some(p) => {
                let mut roots = rustls::RootCertStore::empty();
                let certs = certs_of(p, "LEASH_NATS_CA")?;
                let (added, _) = roots.add_parsable_certificates(certs);
                if added == 0 {
                    return Err(format!(
                        "LEASH_NATS_CA {}: no usable certificate in it",
                        p.display()
                    ));
                }
                believing(roots)?
            }
            None => known()?,
        };
        let config = match (&self.cert, &self.key) {
            (Some(c), Some(k)) => {
                let chain = certs_of(c, "LEASH_NATS_CERT")?;
                let key = PrivateKeyDer::from_pem_file(k)
                    .map_err(|e| format!("LEASH_NATS_KEY {}: {e}", k.display()))?;
                builder
                    .with_client_auth_cert(chain, key)
                    .map_err(|e| format!("LEASH_NATS_CERT/LEASH_NATS_KEY: {e}"))?
            }
            (None, None) => builder.with_no_client_auth(),
            _ => return Err("mutual TLS needs both LEASH_NATS_CERT and LEASH_NATS_KEY".into()),
        };
        Ok(Arc::new(config))
    }
}

/// A client that has yet to say what it shows of itself.
type Unshown = rustls::ConfigBuilder<rustls::ClientConfig, rustls::client::WantsClientCert>;

/// One that takes the word of the authorities this machine knows
/// (`SSL_CERT_FILE` names others).
pub(crate) fn known() -> Result<Unshown, String> {
    believing(roots())
}

/// The authorities the machine knows, or else those of the web.
pub(crate) fn roots() -> rustls::RootCertStore {
    let mut roots = rustls::RootCertStore::empty();
    let native = rustls_native_certs::load_native_certs().unwrap_or_default();
    roots.add_parsable_certificates(native);
    if roots.is_empty() {
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    }
    roots
}

#[allow(deprecated)] // the ring provider is the one `ureq` links
pub(crate) fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// One that takes the word of these alone.
pub(crate) fn believing(roots: rustls::RootCertStore) -> Result<Unshown, String> {
    Ok(rustls::ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("TLS: {e}"))?
        .with_root_certificates(roots))
}

/// One that asks this verifier, which also knows what was taken back.
pub(crate) fn verified(by: Arc<rustls::client::WebPkiServerVerifier>) -> Result<Unshown, String> {
    Ok(rustls::ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("TLS: {e}"))?
        .with_webpki_verifier(by))
}

fn certs_of(p: &std::path::Path, var: &str) -> Result<Vec<CertificateDer<'static>>, String> {
    CertificateDer::pem_file_iter(p)
        .map_err(|e| format!("{var} {}: {e}", p.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{var} {}: {e}", p.display()))
}

/// A file that holds a secret: read, and said if others on the machine can.
fn read_secret(p: &std::path::Path, var: &str) -> Result<String, String> {
    let text = std::fs::read_to_string(p).map_err(|e| format!("{var} {}: {e}", p.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(m) = std::fs::metadata(p) {
            if m.permissions().mode() & 0o077 != 0 {
                eprintln!(
                    "leash: nats: {} can be read by others on this machine (chmod 600 it)",
                    p.display()
                );
            }
        }
    }
    Ok(text)
}

pub fn server_name(host: &str) -> Result<ServerName<'static>, String> {
    let h = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_string();
    ServerName::try_from(h).map_err(|_| format!("`{host}` is not a name TLS can check"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_and_encodings() {
        // The CRC-16/XMODEM check value.
        assert_eq!(crc16(b"123456789"), 0x31C3);
        assert_eq!(base32_encode(b"foobar"), "MZXW6YTBOI");
        assert_eq!(base32_decode("MZXW6YTBOI").unwrap(), b"foobar");
        assert_eq!(base64url(&[0xfb, 0xff, 0xfe]), "-__-");
        assert_eq!(base64url(b"ab"), "YWI");
    }

    #[test]
    fn a_seed_round_trips_and_its_signature_verifies() {
        let (seed, key) = NKey::generate_user();
        assert_eq!(seed.len(), 58);
        assert!(seed.starts_with("SU"), "{seed}");
        let public = key.public();
        assert!(public.starts_with('U') && public.len() == 56, "{public}");
        let again = NKey::from_seed(&seed).unwrap();
        assert_eq!(again.public(), public);
        // The public key decodes to the key, with a good checksum.
        let raw = base32_decode(&public).unwrap();
        assert_eq!(crc16(&raw[..33]).to_le_bytes(), [raw[33], raw[34]]);
        // What the server does: verify the signature over its nonce.
        let sig = key.sign(b"nonce-from-the-server");
        let mut padded = sig.replace('-', "+").replace('_', "/");
        while padded.len() % 4 != 0 {
            padded.push('=');
        }
        let bytes = crate::nats::base64(&padded).unwrap();
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key.raw_public())
            .verify(b"nonce-from-the-server", &bytes)
            .unwrap();
        // A damaged seed, a public key, and rubbish are said apart.
        let mut bad = seed.clone();
        bad.replace_range(10..11, if &seed[10..11] == "A" { "B" } else { "A" });
        assert!(NKey::from_seed(&bad).unwrap_err().contains("checksum"));
        assert!(NKey::from_seed(&public).unwrap_err().contains("public key"));
        assert!(NKey::from_seed("hello").is_err());
        // Nothing prints the seed.
        assert!(!format!("{key:?}").contains(&seed));
    }

    #[test]
    fn a_creds_file_has_a_jwt_and_a_seed() {
        let (seed, key) = NKey::generate_user();
        let text = format!(
            "-----BEGIN NATS USER JWT-----\neyJ0eXAi.eyJqdGkiOi.c2ln\n------END NATS USER JWT------\n\n************************* IMPORTANT *************************\n    NKEY Seed printed below can be used to sign and prove identity.\n\n-----BEGIN USER NKEY SEED-----\n{seed}\n------END USER NKEY SEED------\n\n*************************************************************\n"
        );
        let (jwt, k) = parse_creds(&text).unwrap();
        assert_eq!(jwt, "eyJ0eXAi.eyJqdGkiOi.c2ln");
        assert_eq!(k.public(), key.public());
        assert!(parse_creds("-----BEGIN NATS USER JWT-----\nabc\n").is_err());
        assert!(parse_creds("nothing").unwrap_err().contains("JWT"));
        // CONNECT carries the jwt and a signature, and no seed.
        let a = Auth::Jwt(jwt, k);
        let mut c = serde_json::json!({});
        a.apply(&mut c, Some("abc")).unwrap();
        assert!(c["jwt"].is_string() && c["sig"].is_string());
        assert!(!c.to_string().contains(&seed));
        assert!(a
            .apply(&mut serde_json::json!({}), None)
            .unwrap_err()
            .contains("nonce"));
    }

    #[test]
    fn the_server_info_decides_the_upgrade() {
        let i = |j: &str| parse_info(&serde_json::from_str(j).unwrap());
        let plain = i(r#"{"server_id":"x","auth_required":true,"nonce":"n1"}"#);
        assert_eq!(plain.nonce.as_deref(), Some("n1"));
        assert!(plain.auth_required && !plain.tls_required);
        let req = i(r#"{"tls_required":true}"#);
        let avail = i(r#"{"tls_available":true}"#);
        assert_eq!(upgrade(false, &plain, "h:1"), Ok(false));
        assert_eq!(upgrade(true, &req, "h:1"), Ok(true));
        assert_eq!(upgrade(true, &avail, "h:1"), Ok(true));
        // nats:// to a server that requires TLS: upgraded all the same.
        assert_eq!(upgrade(false, &req, "h:1"), Ok(true));
        // tls:// to a server that offers none: refused, not downgraded.
        assert!(upgrade(true, &plain, "h:1")
            .unwrap_err()
            .contains("clear text"));
    }

    #[test]
    fn a_password_does_not_cross_a_network_in_clear_text() {
        let pw = Auth::User("u".into(), "p".into());
        let tok = Auth::Token("t".into());
        let (_, k) = NKey::generate_user();
        for host in ["localhost", "127.0.0.1", "[::1]", "127.1.2.3"] {
            assert!(
                check_cleartext(&pw, false, host_of(&format!("{host}:4222")), false, "x").is_ok(),
                "{host}"
            );
        }
        let e = check_cleartext(
            &pw,
            false,
            "nats.example.com",
            false,
            "nats://nats.example.com:4222",
        )
        .unwrap_err();
        assert!(
            e.contains("without TLS")
                && e.contains("LEASH_NATS_ALLOW_CLEARTEXT_AUTH")
                && !e.contains("p@")
        );
        assert!(check_cleartext(&tok, false, "10.0.0.5", false, "x").is_err());
        assert!(check_cleartext(&pw, true, "10.0.0.5", false, "x").is_ok());
        assert!(check_cleartext(&pw, false, "10.0.0.5", true, "x").is_ok());
        assert!(check_cleartext(&Auth::NKey(k), false, "10.0.0.5", false, "x").is_ok());
        assert!(check_cleartext(&Auth::None, false, "10.0.0.5", false, "x").is_ok());
        assert_eq!(host_of("[::1]:4222"), "::1");
        assert_eq!(host_of("h:4222"), "h");
    }

    #[test]
    fn credentials_in_an_address_are_scrubbed() {
        assert_eq!(
            scrub("could not reach nats://alice:s3cret@h1:4222,h2 (retry)"),
            "could not reach nats://h1:4222,h2 (retry)"
        );
        assert_eq!(
            scrub("tls://tok@h/x and nats://h2"),
            "tls://h/x and nats://h2"
        );
        assert_eq!(scrub("no address"), "no address");
    }

    #[test]
    fn tls_options_are_checked_before_any_connection() {
        let o = Options {
            cert: Some("/nonexistent/c.pem".into()),
            ..Options::default()
        };
        assert!(o.tls_config().unwrap_err().contains("both"));
        let o = Options {
            ca: Some("/nonexistent/ca.pem".into()),
            ..Options::default()
        };
        assert!(o.tls_config().unwrap_err().contains("LEASH_NATS_CA"));
        let both = Options {
            nkey: Some("a".into()),
            creds: Some("b".into()),
            ..Options::default()
        };
        assert!(both.file_auth().unwrap_err().contains("both"));
    }
}
