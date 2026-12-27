//! A name and a password, for a service that asks for those (`basic { user:
//! SHOP_USER  password: SHOP_PASSWORD }`, `digest { ... }`, SPEC §3), and the
//! private keys that a sign-in signs its own statements with.
//!
//! `basic` sends both, as RFC 7617 writes them, with every request. `digest`
//! (RFC 7616) sends neither: the service gives a number, and is sent the
//! hash of the number, the name, the password and the request. The number is
//! kept and counted on, so that one request in many is asked twice.

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as B64};
use base64::Engine as _;
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{EcdsaKeyPair, RsaKeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};
use serde_json::{json, Value};
use sha2::Digest as _;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// What `basic` sends in `Authorization`.
pub fn basic(user: &str, password: &str) -> Result<String, String> {
    if user.contains(':') {
        return Err(
            "a name that is sent as `basic` has no `:` in it: the password begins there".into(),
        );
    }
    Ok(format!(
        "Basic {}",
        STANDARD.encode(format!("{user}:{password}"))
    ))
}

/// What a service asked to be answered with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asked {
    realm: String,
    nonce: String,
    opaque: Option<String>,
    algorithm: Option<String>,
    /// `auth`, or `auth-int` where it takes no other; none of an old service.
    qop: Option<&'static str>,
}

/// The parts of a `WWW-Authenticate` line, by name: `realm="a, b", qop=auth`.
pub(crate) fn parts(mut s: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    while let Some((name, rest)) = s.split_once('=') {
        let name = name.trim_matches([' ', ',', '\t']).to_lowercase();
        let rest = rest.trim_start();
        let (value, left) = match rest.strip_prefix('"') {
            Some(quoted) => {
                let (mut v, mut end, mut escaped) = (String::new(), quoted.len(), false);
                for (i, c) in quoted.char_indices() {
                    match c {
                        _ if escaped => {
                            v.push(c);
                            escaped = false;
                        }
                        '\\' => escaped = true,
                        '"' => {
                            end = i + 1;
                            break;
                        }
                        c => v.push(c),
                    }
                }
                (v, &quoted[end..])
            }
            None => {
                let end = rest.find(',').unwrap_or(rest.len());
                (rest[..end].trim().to_string(), &rest[end..])
            }
        };
        out.push((name, value));
        s = left;
    }
    out
}

impl Asked {
    /// The strongest that this engine can answer, of the lines a service sent
    /// with its 401.
    pub fn of(lines: &[&str]) -> Option<Asked> {
        let read = |line: &&str| -> Option<Asked> {
            let (scheme, rest) = line.trim().split_once(' ')?;
            if !scheme.eq_ignore_ascii_case("digest") {
                return None;
            }
            let all = parts(rest);
            let get = |n: &str| all.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
            let qop = get("qop").map(|q| {
                let has = |w: &str| q.split(',').any(|x| x.trim().eq_ignore_ascii_case(w));
                (has("auth"), has("auth-int"))
            });
            Some(Asked {
                realm: get("realm").unwrap_or_default(),
                nonce: get("nonce")?,
                opaque: get("opaque"),
                algorithm: get("algorithm"),
                qop: match qop {
                    None => None,
                    Some((true, _)) => Some("auth"),
                    Some((_, true)) => Some("auth-int"),
                    Some(_) => return None,
                },
            })
        };
        let mut all: Vec<(u8, Asked)> = lines
            .iter()
            .filter_map(read)
            .filter_map(|a| Some((a.rank()?, a)))
            .collect();
        all.sort_by_key(|(rank, _)| std::cmp::Reverse(*rank));
        all.into_iter().next().map(|(_, a)| a)
    }

    fn rank(&self) -> Option<u8> {
        match self.kind().as_str() {
            "sha-256" => Some(2),
            "md5" => Some(1),
            _ => None,
        }
    }

    fn kind(&self) -> String {
        let a = self.algorithm.as_deref().unwrap_or("md5").to_lowercase();
        a.trim_end_matches("-sess").to_string()
    }

    fn hash(&self, s: &[u8]) -> String {
        let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
        match self.kind().as_str() {
            "sha-256" => hex(&sha2::Sha256::digest(s)),
            _ => hex(&md5::Md5::digest(s)),
        }
    }

    /// The answer, for the `nth` request with this number.
    #[allow(clippy::too_many_arguments)]
    pub fn answer(
        &self,
        user: &str,
        password: &str,
        method: &str,
        target: &str,
        body: &[u8],
        nth: u64,
        own: &str,
    ) -> String {
        let h = |s: String| self.hash(s.as_bytes());
        let mut who = h(format!("{user}:{}:{password}", self.realm));
        let sess = self.algorithm.as_deref().map(str::to_lowercase);
        if sess.is_some_and(|a| a.ends_with("-sess")) {
            who = h(format!("{who}:{}:{own}", self.nonce));
        }
        let what = match self.qop {
            Some("auth-int") => h(format!("{method}:{target}:{}", self.hash(body))),
            _ => h(format!("{method}:{target}")),
        };
        let count = format!("{nth:08x}");
        let response = match self.qop {
            Some(q) => h(format!("{who}:{}:{count}:{own}:{q}:{what}", self.nonce)),
            None => h(format!("{who}:{}:{what}", self.nonce)),
        };
        let quoted = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        let mut out = format!(
            "Digest username=\"{}\", realm=\"{}\", nonce=\"{}\", uri=\"{target}\", response=\"{response}\"",
            quoted(user), quoted(&self.realm), quoted(&self.nonce)
        );
        if let Some(a) = &self.algorithm {
            out += &format!(", algorithm={a}");
        }
        if let Some(o) = &self.opaque {
            out += &format!(", opaque=\"{}\"", quoted(o));
        }
        if let Some(q) = self.qop {
            out += &format!(", qop={q}, nc={count}, cnonce=\"{own}\"");
        }
        out
    }
}

/// The number each service gave last, by the service and the name it was
/// given to, and how many requests went with it.
fn given() -> &'static Mutex<HashMap<String, (Asked, u64)>> {
    static ALL: OnceLock<Mutex<HashMap<String, (Asked, u64)>>> = OnceLock::new();
    ALL.get_or_init(Default::default)
}

/// A number to go on with, and which request with it this is.
pub fn held(service: &str) -> Option<(Asked, u64)> {
    let mut all = given().lock().unwrap_or_else(|e| e.into_inner());
    let (asked, n) = all.get_mut(service)?;
    *n += 1;
    Some((asked.clone(), *n))
}

/// The service gave another.
pub fn hold(service: &str, asked: Asked) {
    let mut all = given().lock().unwrap_or_else(|e| e.into_inner());
    all.insert(service.to_string(), (asked, 0));
}

/// A number of our own, that nobody can guess.
pub fn own_number() -> String {
    let mut b = [0u8; 16];
    let _ = SystemRandom::new().fill(&mut b);
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// A private key that a sign-in is made with.
pub enum Key {
    Ec(EcdsaKeyPair),
    Rsa(RsaKeyPair),
    /// A secret that both sides hold (`secret_in: signature`).
    Shared(Vec<u8>),
}

impl Key {
    /// The key of a variable, as openssl or the service writes it: PEM
    /// (`PRIVATE KEY`, `RSA PRIVATE KEY`), of RSA or of the curve P-256.
    pub fn read(text: &str, var: &str) -> Result<Key, String> {
        let no = || {
            format!("{var} is no private key a sign-in is signed with: one of RSA (2048 bits or more) or of the curve P-256, in PEM (`-----BEGIN PRIVATE KEY-----`), or the path of the file that holds it")
        };
        // On one line in some places a variable is written, with `\n`.
        let text = text.trim().replace("\\n", "\n");
        let body: String = text
            .lines()
            .filter(|l| !l.trim_start().starts_with("-----"))
            .flat_map(|l| l.chars().filter(|c| !c.is_whitespace()))
            .collect();
        let der = STANDARD.decode(body).map_err(|_| no())?;
        let rng = SystemRandom::new();
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &der, &rng)
            .map(Key::Ec)
            .or_else(|_| RsaKeyPair::from_pkcs8(&der).map(Key::Rsa))
            .or_else(|_| RsaKeyPair::from_der(&der).map(Key::Rsa))
            .map_err(|_| no())
    }

    /// The signature of this text by a key of RSA (PKCS #1, SHA-256).
    pub fn over(&self, text: &[u8]) -> Result<Vec<u8>, String> {
        let Key::Rsa(k) = self else {
            return Err("the key is of another kind than RSA".into());
        };
        let mut out = vec![0; k.public().modulus_len()];
        let rng = SystemRandom::new();
        k.sign(&ring::signature::RSA_PKCS1_SHA256, &rng, text, &mut out)
            .map_err(|_| "the request could not be signed".to_string())?;
        Ok(out)
    }

    /// `claims` as a signed statement (a JWT).
    pub fn sign(&self, kid: Option<&str>, claims: &Value) -> Result<String, String> {
        let alg = match self {
            Key::Ec(_) => "ES256",
            Key::Rsa(_) => "RS256",
            Key::Shared(_) => "HS256",
        };
        let mut head = json!({"alg": alg, "typ": "JWT"});
        if let Some(k) = kid {
            head["kid"] = json!(k);
        }
        let what = format!(
            "{}.{}",
            B64.encode(head.to_string()),
            B64.encode(claims.to_string())
        );
        let rng = SystemRandom::new();
        let no = |_| "the sign-in could not be signed".to_string();
        let sig = match self {
            Key::Ec(k) => k.sign(&rng, what.as_bytes()).map_err(no)?.as_ref().to_vec(),
            Key::Rsa(_) => self.over(what.as_bytes())?,
            Key::Shared(k) => {
                let k = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, k);
                ring::hmac::sign(&k, what.as_bytes()).as_ref().to_vec()
            }
        };
        Ok(format!("{what}.{}", B64.encode(sig)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example of RFC 7616, 3.9.1, with both of its algorithms.
    #[test]
    fn a_digest_is_what_the_standard_says() {
        let line = |alg: &str| {
            format!("Digest realm=\"http-auth@example.org\", qop=\"auth, auth-int\", algorithm={alg}, nonce=\"7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v\", opaque=\"FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS\"")
        };
        let own = "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ";
        for (alg, response) in [
            ("MD5", "8ca523f5e9506fed4657c9700eebdbec"),
            (
                "SHA-256",
                "753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1",
            ),
        ] {
            let said = line(alg);
            let a = Asked::of(&["Basic realm=\"x\"", &said]).unwrap();
            let r = a.answer(
                "Mufasa",
                "Circle of Life",
                "GET",
                "/dir/index.html",
                b"",
                1,
                own,
            );
            assert!(r.contains(&format!("response=\"{response}\"")), "{r}");
            assert!(r.contains("qop=auth, nc=00000001"), "{r}");
        }
        let (weak, strong) = (line("MD5"), line("SHA-256"));
        let a = Asked::of(&[&weak, &strong]).unwrap();
        assert_eq!(a.algorithm.as_deref(), Some("SHA-256"));
        assert_eq!(
            Asked::of(&["Digest realm=\"a\", algorithm=SHA-512-256, nonce=\"n\""]),
            None
        );
        // An old service, that asks for no more than RFC 2069 did.
        let a = Asked::of(&[
            "Digest realm=\"testrealm@host.com\", nonce=\"dcd98b7102dd2f0e8b11d0f600bfb0c093\"",
        ])
        .unwrap();
        let r = a.answer(
            "Mufasa",
            "CircleOfLife",
            "GET",
            "/dir/index.html",
            b"",
            1,
            "x",
        );
        assert!(
            r.contains("response=\"1949323746fe6a43ef61f9606e7febea\""),
            "{r}"
        );
    }

    #[test]
    fn a_line_is_read_whatever_is_in_its_quotes() {
        let a = Asked::of(&["DIGEST nonce=\"a, b=\\\"c\\\"\" ,  realm=\"\", qop=auth"]).unwrap();
        assert_eq!((a.nonce.as_str(), a.qop), ("a, b=\"c\"", Some("auth")));
        assert_eq!(Asked::of(&["Digest", "Digest realm=\"x\"", ""]), None);
        assert_eq!(
            Asked::of(&["Digest nonce=\"unclosed"]).unwrap().nonce,
            "unclosed"
        );
    }
}
