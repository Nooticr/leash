//! `seal`, `unseal`, `sign` and `signed`: text that only those who hold a key
//! can read, and a mark that only they could have made (SPEC §4, *Sealed and
//! signed*).
//!
//! What they give is written as others write it, so that a program of another
//! language reads it with a library it has: sealed text is a JWE in its compact
//! form (RFC 7516) with a key both sides hold (`dir`, `A256GCM`); a mark is
//! HMAC-SHA256 in hexadecimal, or, where the variable holds a private key, a
//! signature of that key (Ed25519, ES256, RS256) in base64url.
//!
//! No key is ever a value of the program: a step names the variable, and here
//! alone it is read.

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as B64};
use base64::Engine as _;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::hmac;
use ring::rand::SystemRandom;
use ring::signature::{self as rs, KeyPair as _};
use serde_json::Value;

/// `{"alg":"dir","enc":"A256GCM"}`, as it stands before every sealed text.
const HEAD: &str = "eyJhbGciOiJkaXIiLCJlbmMiOiJBMjU2R0NNIn0";

/// A key: the variable it is in, which may be said, and what that holds, which
/// may not.
pub struct Held {
    pub var: String,
    pub text: String,
}

/// The 32 bytes a text is sealed with.
/// Whether it holds a key at all, said before anything is to be sealed.
pub fn is_key(k: &Held) -> Result<(), String> {
    bytes(k).map(|_| ())
}

fn bytes(k: &Held) -> Result<[u8; 32], String> {
    let said = k.text.trim();
    let hex = || {
        (said.len() == 64 && said.is_ascii()).then(|| {
            (0..32)
                .map(|i| u8::from_str_radix(&said[2 * i..2 * i + 2], 16).ok())
                .collect::<Option<Vec<u8>>>()
        })?
    };
    let b64 = || {
        let plain = said.trim_end_matches('=').replace('+', "-");
        B64.decode(plain.replace('/', "_")).ok()
    };
    (hex().or_else(b64))
        .and_then(|b| <[u8; 32]>::try_from(b).ok())
        .ok_or_else(|| {
            format!(
                "{} does not hold a key a text is sealed with: 32 bytes, in base64 or as 64 hexadecimal characters. `openssl rand -base64 32` makes one",
                k.var
            )
        })
}

fn cipher(key: &[u8; 32]) -> Result<LessSafeKey, String> {
    UnboundKey::new(&AES_256_GCM, key)
        .map(LessSafeKey::new)
        .map_err(|_| "the key cannot be used".to_string())
}

/// `text`, for nobody but who holds the key. `place` is where in which run it
/// is sealed: the number that must never be used twice with one key is worked
/// out from the key, the place and the text, so that no luck is needed, and a
/// step played again gives what it gave.
pub fn seal(text: &str, k: &Held, place: &str) -> Result<String, String> {
    let key = bytes(k)?;
    let own = hmac::sign(
        &hmac::Key::new(hmac::HMAC_SHA256, &key),
        b"leash seal: the number of a text",
    );
    let mut said = hmac::Context::with_key(&hmac::Key::new(hmac::HMAC_SHA256, own.as_ref()));
    said.update(&(place.len() as u64).to_be_bytes());
    said.update(place.as_bytes());
    said.update(text.as_bytes());
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&said.sign().as_ref()[..12]);
    let mut held = text.as_bytes().to_vec();
    let tag = cipher(&key)?
        .seal_in_place_separate_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(HEAD.as_bytes()),
            &mut held,
        )
        .map_err(|_| "the text could not be sealed".to_string())?;
    Ok(format!(
        "{HEAD}..{}.{}.{}",
        B64.encode(nonce),
        B64.encode(held),
        B64.encode(tag.as_ref())
    ))
}

/// What was sealed, with the first of the keys that opens it. None: it is no
/// sealed text, it was changed on its way, or it was sealed with another key;
/// which of them is not known.
pub fn unseal(sealed: &str, keys: &[Held]) -> Result<Option<String>, String> {
    let mut parts = sealed.trim().split('.');
    let mut next = || parts.next().unwrap_or("");
    let (head, wrapped, nonce, held, tag) = (next(), next(), next(), next(), next());
    let whole = parts.next().is_none() && wrapped.is_empty();
    let said: Option<Value> = (B64.decode(head).ok()).and_then(|b| serde_json::from_slice(&b).ok());
    // Another program may say more in its header (`typ`, `kid`), but not that
    // it is read another way.
    let ours = said.is_some_and(|h| {
        h["alg"] == "dir" && h["enc"] == "A256GCM" && h["zip"].is_null() && h["crit"].is_null()
    });
    let read = |s: &str| B64.decode(s).ok();
    let mut opened = None;
    for k in keys {
        // Each key is read, whether or not it is needed: one that is no key
        // is found on the first day, and not on the day it is changed.
        let key = cipher(&bytes(k)?)?;
        if opened.is_some() || !whole || !ours {
            continue;
        }
        let (Some(nonce), Some(mut text), Some(tag)) = (read(nonce), read(held), read(tag)) else {
            continue;
        };
        let Ok(nonce) = Nonce::try_assume_unique_for_key(&nonce) else {
            continue;
        };
        if tag.len() != 16 {
            continue;
        }
        text.extend(tag);
        opened = (key.open_in_place(nonce, Aad::from(head.as_bytes()), &mut text))
            .ok()
            .and_then(|t| String::from_utf8(t.to_vec()).ok());
    }
    Ok(opened)
}

/// What a mark is made with, or checked with.
enum Key {
    /// A secret both sides hold.
    Shared(hmac::Key),
    Ed(rs::Ed25519KeyPair),
    Ec(rs::EcdsaKeyPair),
    Rsa(rs::RsaKeyPair),
    /// The half that anyone may have, which checks and makes nothing.
    Public(&'static dyn rs::VerificationAlgorithm, Vec<u8>),
}

/// The next thing in a DER text: its tag, what is in it, and what follows.
fn der(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = b.split_first()?;
    let (&n, rest) = rest.split_first()?;
    let (len, rest) = match n {
        0..=0x7f => (n as usize, rest),
        0x81 | 0x82 => {
            let k = (n & 0x0f) as usize;
            let len = (rest.get(..k)?.iter()).fold(0, |a, b| (a << 8) | *b as usize);
            (len, &rest[k..])
        }
        _ => return None,
    };
    Some((tag, rest.get(..len)?, &rest[len..]))
}

/// The public half of a key, as openssl writes it (`BEGIN PUBLIC KEY`).
fn public(b: &[u8]) -> Option<Key> {
    let (0x30, whole, _) = der(b)? else {
        return None;
    };
    let (0x30, kind, rest) = der(whole)? else {
        return None;
    };
    let (3, bits, _) = der(rest)? else {
        return None;
    };
    let (&0, key) = bits.split_first()? else {
        return None;
    };
    let is = |oid: &[u8]| kind.windows(oid.len()).any(|w| w == oid);
    let alg: &'static dyn rs::VerificationAlgorithm = if is(&[0x2b, 0x65, 0x70]) {
        &rs::ED25519
    } else if is(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07]) {
        &rs::ECDSA_P256_SHA256_FIXED
    } else if is(&[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01]) {
        &rs::RSA_PKCS1_2048_8192_SHA256
    } else {
        return None;
    };
    Some(Key::Public(alg, key.to_vec()))
}

impl Key {
    fn read(k: &Held) -> Result<Key, String> {
        // On one line in some places a variable is written, with `\n`.
        let text = k.text.trim().replace("\\n", "\n");
        if !text.starts_with("-----BEGIN") {
            if text.is_empty() {
                return Err(format!("{} holds nothing", k.var));
            }
            // As services do that sign with a secret: the bytes of its text.
            let key = hmac::Key::new(hmac::HMAC_SHA256, k.text.trim().as_bytes());
            return Ok(Key::Shared(key));
        }
        let body: String = text
            .lines()
            .filter(|l| !l.trim_start().starts_with("-----"))
            .flat_map(|l| l.chars().filter(|c| !c.is_whitespace()))
            .collect();
        let rng = SystemRandom::new();
        (STANDARD.decode(body).ok())
            .and_then(|b| {
                rs::Ed25519KeyPair::from_pkcs8_maybe_unchecked(&b)
                    .map(Key::Ed)
                    .or_else(|_| {
                        let alg = &rs::ECDSA_P256_SHA256_FIXED_SIGNING;
                        rs::EcdsaKeyPair::from_pkcs8(alg, &b, &rng).map(Key::Ec)
                    })
                    .or_else(|_| rs::RsaKeyPair::from_pkcs8(&b).map(Key::Rsa))
                    .or_else(|_| rs::RsaKeyPair::from_der(&b).map(Key::Rsa))
                    .ok()
                    .or_else(|| public(&b))
            })
            .ok_or_else(|| {
                format!(
                    "{} holds a key in PEM that cannot be used: Ed25519, the curve P-256, or RSA of 2048 bits or more, as `openssl genpkey -algorithm ed25519` and `openssl pkey -pubout` write it (`BEGIN PRIVATE KEY`, `BEGIN PUBLIC KEY`)",
                    k.var
                )
            })
    }

    fn holds(&self, text: &[u8], mark: &str) -> bool {
        let by = |alg: &'static dyn rs::VerificationAlgorithm, key: &[u8]| {
            let mark = mark.trim_end_matches('=').replace('+', "-");
            let mark = B64.decode(mark.replace('/', "_")).unwrap_or_default();
            rs::UnparsedPublicKey::new(alg, key)
                .verify(text, &mark)
                .is_ok()
        };
        match self {
            Key::Shared(k) => {
                // `sha256=...`, as some services write it before.
                let mark = mark.strip_prefix("sha256=").unwrap_or(mark);
                let hex = (mark.len() == 64 && mark.is_ascii()).then(|| {
                    (0..32)
                        .map(|i| u8::from_str_radix(&mark[2 * i..2 * i + 2], 16).ok())
                        .collect::<Option<Vec<u8>>>()
                });
                let plain = mark.trim_end_matches('=').replace('+', "-");
                let tag = (hex.flatten()).or_else(|| B64.decode(plain.replace('/', "_")).ok());
                tag.is_some_and(|t| hmac::verify(k, text, &t).is_ok())
            }
            Key::Ed(k) => by(&rs::ED25519, k.public_key().as_ref()),
            Key::Ec(k) => by(&rs::ECDSA_P256_SHA256_FIXED, k.public_key().as_ref()),
            Key::Rsa(k) => by(&rs::RSA_PKCS1_2048_8192_SHA256, k.public_key().as_ref()),
            Key::Public(alg, key) => by(*alg, key),
        }
    }
}

/// The mark of `text`, which only who holds the key can make.
pub fn sign(text: &str, k: &Held) -> Result<String, String> {
    let rng = SystemRandom::new();
    let no = |_| "the text could not be signed".to_string();
    Ok(match Key::read(k)? {
        Key::Shared(key) => {
            let mark = hmac::sign(&key, text.as_bytes());
            mark.as_ref().iter().map(|b| format!("{b:02x}")).collect()
        }
        Key::Ed(key) => B64.encode(key.sign(text.as_bytes())),
        Key::Ec(key) => B64.encode(key.sign(&rng, text.as_bytes()).map_err(no)?),
        Key::Rsa(key) => {
            let mut out = vec![0; key.public().modulus_len()];
            key.sign(&rs::RSA_PKCS1_SHA256, &rng, text.as_bytes(), &mut out)
                .map_err(no)?;
            B64.encode(out)
        }
        Key::Public(..) => {
            return Err(format!(
                "{} holds the public half of a key, which checks a mark and makes none",
                k.var
            ))
        }
    })
}

/// Whether `mark` is the mark of `text`, by one of the keys.
pub fn signed(text: &str, mark: &str, keys: &[Held]) -> Result<bool, String> {
    let mut holds = false;
    for k in keys {
        holds |= Key::read(k)?.holds(text.as_bytes(), mark.trim());
    }
    Ok(holds)
}

/// The key a test has in a variable: it reads none of the machine's, and gives
/// the same everywhere.
pub fn of_a_test(var: &str) -> String {
    use sha2::Digest as _;
    let sum = sha2::Sha256::digest(format!("leash test: the key in {var}"));
    STANDARD.encode(sum)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(var: &str, text: &str) -> Held {
        Held {
            var: var.into(),
            text: text.into(),
        }
    }

    #[test]
    fn what_is_sealed_is_read_with_its_key_and_no_other() {
        let (a, b) = (held("A", &of_a_test("A")), held("B", &of_a_test("B")));
        let sealed = seal("à la carte", &a, "run 1.2").unwrap();
        assert!(sealed.starts_with(&format!("{HEAD}..")));
        assert_eq!(
            serde_json::from_slice::<Value>(&B64.decode(HEAD).unwrap()).unwrap(),
            serde_json::json!({"alg": "dir", "enc": "A256GCM"})
        );
        let opened = |s: &str, k: Vec<Held>| unseal(s, &k).unwrap();
        let again = || held("A", &of_a_test("A"));
        let other = || held("B", &of_a_test("B"));
        assert_eq!(opened(&sealed, vec![again()]).unwrap(), "à la carte");
        assert_eq!(opened(&sealed, vec![other()]), None);
        assert_eq!(
            opened(&sealed, vec![other(), again()]).unwrap(),
            "à la carte"
        );
        // Changed anywhere, it is not opened.
        for i in [2, HEAD.len() + 3, sealed.len() - 30, sealed.len() - 4] {
            let mut t = sealed.clone().into_bytes();
            t[i] = if t[i] == b'A' { b'B' } else { b'A' };
            let t = String::from_utf8(t).unwrap();
            assert_eq!(opened(&t, vec![again()]), None, "{i}");
        }
        for t in ["", "hello", "a.b.c", "a.b.c.d.e", "....", &sealed[1..]] {
            assert_eq!(opened(t, vec![again()]), None, "{t}");
        }
        // The same in the same place, another in another.
        assert_eq!(seal("à la carte", &a, "run 1.2").unwrap(), sealed);
        assert_ne!(seal("à la carte", &a, "run 1.3").unwrap(), sealed);
        assert_ne!(seal("à la carte", &b, "run 1.2").unwrap(), sealed);
        // What is no key is refused, and not said.
        for bad in ["secret-word", "", "00ff"] {
            let e = seal("x", &held("K", bad), "").unwrap_err();
            assert!(e.starts_with("K does not hold a key"), "{e}");
            assert!(bad.is_empty() || !e.contains(bad), "{e}");
        }
        let hex = "0f".repeat(32);
        let by_hex = seal("x", &held("K", &hex), "p").unwrap();
        let b64 = STANDARD.encode([0x0f; 32]);
        assert_eq!(by_hex, seal("x", &held("K", &b64), "p").unwrap());
    }

    /// Sealed by Node's `crypto`, with a header of its own.
    #[test]
    fn what_another_program_sealed_is_read() {
        let text = "eyJhbGciOiJkaXIiLCJlbmMiOiJBMjU2R0NNIiwia2lkIjoib25lIn0..aeOfqPteq7bHk9kZ.9CLRCUu4QSuEEAN67LZWuJ3uc9psJw.AgJxZsQte0sofBnKCWmtHg";
        let k = held("K", &"0f".repeat(32));
        assert_eq!(
            unseal(text, &[k]).unwrap().unwrap(),
            "from elsewhere, à toi"
        );
    }

    #[test]
    fn a_mark_is_the_one_services_make() {
        // RFC 4231, test case 2.
        let k = held("K", "Jefe");
        let text = "what do ya want for nothing?";
        let mark = "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843";
        assert_eq!(sign(text, &k).unwrap(), mark);
        let is = |mark: &str| signed(text, mark, &[held("K", "Jefe")]).unwrap();
        assert!(is(mark) && is(&mark.to_uppercase()) && is(&format!("sha256={mark}")));
        let raw: Vec<u8> = (0..32)
            .map(|i| u8::from_str_radix(&mark[2 * i..2 * i + 2], 16).unwrap())
            .collect();
        assert!(is(&STANDARD.encode(&raw)) && is(&B64.encode(&raw)));
        assert!(!is("") && !is(&mark[1..]) && !is(&mark.replace('5', "6")));
        assert!(!signed("other", mark, &[k]).unwrap());
    }

    /// The keys were made by openssl and the marks by Node's `crypto`; the
    /// private halves are nowhere.
    #[test]
    fn a_mark_another_program_made_is_checked_with_the_public_key() {
        for (public, mark) in [
            (
                include_str!("../tests/fixtures/seals/ed25519.pub"),
                "3ctnI1NiDdCq9ft7eAVwfSNBIIy92qjyVwnF0lUSm8pKUoRk027iJwpKc5hm4fFXxYQN3fuOw5lLaW9wCgA0Bg",
            ),
            (
                include_str!("../tests/fixtures/seals/p256.pub"),
                "mIDeZ6-NhSdqeY64_NVyQZ62Nlln4as9E8rta1my8bt85R6xpphEks3TbpeUs4LnEqCLXtOdRiiHUGLJQqUdJg",
            ),
            (
                include_str!("../tests/fixtures/seals/rsa.pub"),
                "kaiEbjCsCtJzvpoPN2oS8RtmeEhNDaABZwqyxV9HFRRYNx5lV5X-PAlr1l27GXGgb96hIhsU0NpJSzQNsKcp-0YLrFFLFiAE6YY86-o9ogu0VLmlR7KTYtFul0jSvwqSOBrmPED7QNFJSbBtl8oDieX3DSNaYHeEC-kT3Bj8BU9JPSSHVHeX3nSqWxs2wQLgaOx9EfYTVW5j90eVd_YezRD_usIJF7nbiNGHh-6gAVea7XeZAKWGv36Cywta0IpAZiMDQOqpfzYsi6F2RzIrGZZ3BMbzaCyYjBpCsMadKCXL0cOqu9RqbILmWaL_4dwhdO_9Rj6d3DqfnSiLB4pO1A",
            ),
        ] {
            assert!(signed("a letter", mark, &[held("K", public)]).unwrap());
            assert!(!signed("a lettre", mark, &[held("K", public)]).unwrap());
            assert!(!signed("a letter", &mark[4..], &[held("K", public)]).unwrap());
            let no = sign("a letter", &held("K", public)).unwrap_err();
            assert!(no.contains("checks a mark and makes none"), "{no}");
        }
    }

    #[test]
    fn a_private_key_signs() {
        let rng = SystemRandom::new();
        let pem = |der: &[u8]| {
            format!(
                "-----BEGIN PRIVATE KEY-----\\n{}\\n-----END PRIVATE KEY-----\\n",
                STANDARD.encode(der)
            )
        };
        let ed = rs::Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let alg = &rs::ECDSA_P256_SHA256_FIXED_SIGNING;
        let ec = rs::EcdsaKeyPair::generate_pkcs8(alg, &rng).unwrap();
        for private in [pem(ed.as_ref()), pem(ec.as_ref())] {
            let mark = sign("a letter", &held("K", &private)).unwrap();
            assert!(signed("a letter", &mark, &[held("K", &private)]).unwrap());
            assert!(!signed("a lettre", &mark, &[held("K", &private)]).unwrap());
        }
        let broken = held("K", "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END-----");
        assert!(sign("x", &broken).unwrap_err().contains("cannot be used"));
    }
}
