//! Signed proof that a person agreed to a purchase (`mandate { ... }` in a
//! `tools` block that is a shop, SPEC §3, *Proof that the buyer agreed*): the
//! mandates of the Agent Payments Protocol, version 0.2, as the shops of the
//! Universal Commerce Protocol take them.
//!
//! Three parties sign. The shop signs what it sells and for how much: that
//! is checked here on each checkout it answers. The person says yes, to a
//! question the engine puts and the journal keeps. The engine then signs, with
//! the key of whoever runs the program, that this person agreed to this
//! checkout. A shop trusts that key to be used on a person's yes and nothing
//! else, so nothing else makes it sign: no rule that lets a call go alone, no
//! model, no answer that did not come.
//!
//! What is implemented is a person who is there (a closed mandate), under the
//! protocol's *trusted agent provider*. Mandates given ahead of time, for an
//! agent to use alone within bounds (open mandates), are not.

use crate::money::Money;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as B64};
use base64::Engine as _;
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{self as rs, EcdsaKeyPair, KeyPair as _};
use serde_json::{json, Map, Value};
use sha2::{Digest as _, Sha256};

/// The input of `complete_checkout` that is for the engine and for whoever
/// approves, never sent: what is bought, as the shop described it.
pub const TERMS: &str = "terms";
/// How long a mandate may be used: it is sent at once.
const GOOD_FOR: u64 = 3600;
/// What says that a credential is one of these, made by an agent's provider.
const PROVIDED: &str = "io.github.nooticr.leash.agent_mandate.1";

/// Whether calls to this tool are signed for.
pub fn covers(file: &crate::ast::File, full: &str) -> bool {
    let Some((set, name)) = full.split_once('.') else {
        return false;
    };
    file.tools.iter().any(|e| {
        e.name == set && e.mandate.is_some() && e.remote_name(name) == crate::ucp::COMPLETE
    })
}

/// What a yes is a yes to: the tool and every one of its inputs. Written
/// beside the question, and looked for when it comes to signing.
pub fn call_digest(full: &str, args: &Value) -> String {
    let mut h = Sha256::new();
    h.update(b"leash mandate\0");
    h.update(full.as_bytes());
    h.update([0]);
    h.update(jcs(args).as_bytes());
    hex(&h.finalize())
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn hash(text: &str) -> String {
    B64.encode(Sha256::digest(text.as_bytes()))
}

// ---- canonical JSON (RFC 8785) ----

/// A value written the one way everyone who signs or checks it writes it.
pub fn jcs(v: &Value) -> String {
    let mut out = String::new();
    write_jcs(v, &mut out);
    out
}

fn write_jcs(v: &Value, out: &mut String) {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            // By UTF-16 code units, which is not the order of the bytes.
            keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            out.push('{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::from(k.as_str()).to_string());
                out.push(':');
                write_jcs(&m[k], out);
            }
            out.push('}');
        }
        Value::Array(xs) => {
            out.push('[');
            for (i, x) in xs.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_jcs(x, out);
            }
            out.push(']');
        }
        Value::Number(n) => out.push_str(&number(n)),
        other => out.push_str(&other.to_string()),
    }
}

/// A number as JavaScript writes it, every one being a double there.
fn number(n: &serde_json::Number) -> String {
    const EXACT: i64 = 1 << 53;
    if let Some(i) = n.as_i64().filter(|i| (-EXACT..=EXACT).contains(i)) {
        return i.to_string();
    }
    let f = n.as_f64().unwrap_or(0.0);
    if f == 0.0 {
        return "0".into();
    }
    // The fewest digits that say this double, and where its point is.
    let short = format!("{:e}", f.abs());
    let (digits, exp) = short.split_once('e').unwrap_or((&short, "0"));
    let digits: String = digits.chars().filter(|c| *c != '.').collect();
    let (k, point) = (digits.len() as i32, exp.parse::<i32>().unwrap_or(0) + 1);
    let body = if (k..=21).contains(&point) {
        format!("{digits}{}", "0".repeat((point - k) as usize))
    } else if (1..=21).contains(&point) {
        format!(
            "{}.{}",
            &digits[..point as usize],
            &digits[point as usize..]
        )
    } else if (-5..=0).contains(&point) {
        format!("0.{}{digits}", "0".repeat(-point as usize))
    } else {
        let e = point - 1;
        let sign = if e < 0 { '-' } else { '+' };
        let tail = if k == 1 {
            String::new()
        } else {
            format!(".{}", &digits[1..])
        };
        format!("{}{tail}e{sign}{}", &digits[..1], e.abs())
    };
    if f < 0.0 {
        format!("-{body}")
    } else {
        body
    }
}

// ---- the shop's signature ----

/// Why a checkout is not taken for the shop's.
#[derive(Debug, PartialEq)]
pub enum Unsigned {
    /// Signed with a key its profile does not list, as far as was read.
    NoKey(String),
    Bad(String),
}

impl Unsigned {
    pub fn why(self) -> String {
        match self {
            Unsigned::NoKey(kid) => {
                format!("it is signed with the key `{kid}`, which its profile does not list")
            }
            Unsigned::Bad(m) => m,
        }
    }
}

/// The keys a shop signs with, from its profile (`keys`; `signing_keys`
/// before the version of August 2026).
pub fn keys_of(profile: &Value) -> Vec<Value> {
    ["keys", "signing_keys"]
        .iter()
        .filter_map(|k| profile[*k].as_array())
        .flatten()
        .cloned()
        .collect()
}

/// Checks that a checkout is signed by its shop, and gives it back as the
/// token (JWT) of the shop's that a mandate names: header, what was signed,
/// signature.
pub fn signed_checkout(checkout: &Value, keys: &[Value]) -> Result<String, Unsigned> {
    let bad = |m: &str| Unsigned::Bad(m.to_string());
    let Some(jws) = checkout["ap2"]["merchant_authorization"].as_str() else {
        return Err(bad(
            "it is not signed (`ap2.merchant_authorization` is missing): the shop may not take mandates, or its profile and yours do not both say so",
        ));
    };
    let parts: Vec<&str> = jws.split('.').collect();
    let [head, "", sig] = parts[..] else {
        return Err(bad(
            "its signature is not a detached one (`header..signature`)",
        ));
    };
    let header: Value = B64
        .decode(head)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or_else(|| bad("the header of its signature is not JSON"))?;
    if !header["crit"].is_null() {
        return Err(bad(
            "its signature asks for something that is not known here (`crit`)",
        ));
    }
    let (alg, crv, size): (&dyn rs::VerificationAlgorithm, _, _) = match header["alg"].as_str() {
        Some("ES256") => (&rs::ECDSA_P256_SHA256_FIXED, "P-256", 32),
        Some("ES384") => (&rs::ECDSA_P384_SHA384_FIXED, "P-384", 48),
        _ => {
            return Err(bad(
                "its signature is neither ES256 nor ES384, the ones that are checked here",
            ))
        }
    };
    let kid = header["kid"].as_str().unwrap_or("");
    let key = keys
        .iter()
        .find(|k| !kid.is_empty() && k["kid"] == kid)
        .ok_or_else(|| Unsigned::NoKey(kid.to_string()))?;
    let coordinate = |k: &str| {
        key[k]
            .as_str()
            .and_then(|s| B64.decode(s).ok())
            .filter(|b| b.len() == size)
    };
    let (Some(x), Some(y), true) = (coordinate("x"), coordinate("y"), key["crv"] == crv) else {
        return Err(bad("the key it is signed with is not of the kind it says"));
    };
    let mut plain = checkout.clone();
    if let Some(m) = plain.as_object_mut() {
        m.shift_remove("ap2");
    }
    let payload = B64.encode(jcs(&plain));
    let sig_bytes = B64
        .decode(sig)
        .map_err(|_| bad("its signature is not base64url"))?;
    let point = [&[4u8][..], &x, &y].concat();
    rs::UnparsedPublicKey::new(alg, point)
        .verify(format!("{head}.{payload}").as_bytes(), &sig_bytes)
        .map_err(|_| bad("its signature is not the shop's, or what it says was changed"))?;
    Ok(format!("{head}.{payload}.{sig}"))
}

/// Whether what a person was shown is what the shop signed: each thing shown
/// is in the checkout, the same. The checkout may say more. `None`: it is.
pub fn differs(shown: &Value, signed: &Value, at: &str) -> Option<String> {
    let inside = |k: &str| {
        if at.is_empty() {
            k.to_string()
        } else {
            format!("{at}.{k}")
        }
    };
    match (shown, signed) {
        (Value::Null, _) => None,
        (Value::Object(a), Value::Object(b)) => a.iter().find_map(|(k, v)| {
            let there = b.get(k).unwrap_or(&Value::Null);
            differs(v, there, &inside(k))
        }),
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                return Some(format!(
                    "`{at}` has {} in the checkout, and {} were shown",
                    b.len(),
                    a.len()
                ));
            }
            a.iter()
                .zip(b)
                .enumerate()
                .find_map(|(i, (x, y))| differs(x, y, &format!("{at}[{i}]")))
        }
        (Value::Number(a), Value::Number(b)) if number(a) == number(b) => None,
        (a, b) if a == b => None,
        _ => Some(format!("`{at}` is not in the checkout as it was shown")),
    }
}

// ---- the mandates ----

/// Who signs: the key, its name in the buyer's profile, and that profile.
pub struct Signer {
    pair: EcdsaKeyPair,
    kid: String,
    issuer: String,
}

/// Who is paid, as the program names it.
pub struct Payee {
    pub name: String,
    /// The shop's profile, whose host stands for it.
    pub shop: String,
}

/// What a person agreed to, signed.
pub struct Proof {
    pub checkout_mandate: String,
    /// The instruments of the call, the one that pays given its mandate.
    pub payment_mandate: Option<String>,
    pub args: Value,
    /// What the journal keeps: who said yes, and the hashes that tie the
    /// mandates to it. Neither the key nor the mandates.
    pub record: Value,
}

impl Signer {
    /// The key of a variable: a private key of the curve P-256, as openssl
    /// writes it (PKCS#8, in PEM) or as a JWK.
    pub fn read(text: &str, var: &str, kid: &str, issuer: &str) -> Result<Signer, String> {
        let no = || {
            format!("{var} is no private key a mandate is signed with: one of the curve P-256, as `openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256` writes it, or as a JWK")
        };
        let alg = &rs::ECDSA_P256_SHA256_FIXED_SIGNING;
        let rng = SystemRandom::new();
        let text = text.trim();
        let pair = if text.starts_with('{') {
            let k: Value = serde_json::from_str(text).map_err(|_| no())?;
            let part = |n: &str| k[n].as_str().and_then(|s| B64.decode(s).ok());
            let (Some(d), Some(x), Some(y)) = (part("d"), part("x"), part("y")) else {
                return Err(no());
            };
            let point = [&[4u8][..], &x, &y].concat();
            EcdsaKeyPair::from_private_key_and_public_key(alg, &d, &point, &rng)
        } else {
            // On one line in some places a variable is written, with `\n`.
            let body: String = text
                .replace("\\n", "\n")
                .lines()
                .filter(|l| !l.starts_with("-----"))
                .flat_map(|l| l.chars().filter(|c| !c.is_whitespace()).collect::<Vec<_>>())
                .collect();
            let der = STANDARD.decode(body).map_err(|_| no())?;
            EcdsaKeyPair::from_pkcs8(alg, &der, &rng)
        }
        .map_err(|_| no())?;
        Ok(Signer {
            pair,
            kid: kid.to_string(),
            issuer: issuer.to_string(),
        })
    }

    /// The public half, as the buyer's profile lists it.
    pub fn public(&self) -> Value {
        let p = self.pair.public_key().as_ref();
        json!({"kid": self.kid, "kty": "EC", "crv": "P-256", "x": B64.encode(&p[1..33]), "y": B64.encode(&p[33..65]),
            "use": "sig", "alg": "ES256"})
    }

    /// A credential (SD-JWT) that holds a mandate as its one disclosure,
    /// after `inner`, the disclosures the mandate itself names.
    fn credential(
        &self,
        mandate: Value,
        inner: Vec<String>,
        now: u64,
        rng: &dyn SecureRandom,
    ) -> Result<String, String> {
        let outer = disclosure(vec![mandate], rng)?;
        let head = json!({"alg": "ES256", "typ": "dc+sd-jwt", "kid": self.kid});
        let body = json!({"iss": self.issuer, "vct": PROVIDED, "iat": now, "exp": now + GOOD_FOR,
            "_sd_alg": "sha-256", "delegate_payload": [{"...": hash(&outer)}]});
        let input = format!(
            "{}.{}",
            B64.encode(head.to_string()),
            B64.encode(body.to_string())
        );
        let sig = self
            .pair
            .sign(&SystemRandom::new(), input.as_bytes())
            .map_err(|_| "the mandate could not be signed".to_string())?;
        let mut out = format!("{input}.{}~{outer}~", B64.encode(sig.as_ref()));
        for d in inner {
            out.push_str(&d);
            out.push('~');
        }
        Ok(out)
    }
}

/// A disclosure of an SD-JWT: a salt nobody can guess, then what it says.
fn disclosure(says: Vec<Value>, rng: &dyn SecureRandom) -> Result<String, String> {
    let mut salt = [0u8; 16];
    rng.fill(&mut salt)
        .map_err(|_| "no randomness to sign a mandate with".to_string())?;
    let mut all = vec![json!(B64.encode(salt))];
    all.extend(says);
    Ok(B64.encode(Value::Array(all).to_string()))
}

/// Signs that `yes` (who said it, and when) agreed to pay `total` for a
/// checkout, whose token is `jwt`. `args` are those of the call, and come
/// back with the mandates where the shop reads them.
pub fn prove(
    signer: &Signer,
    payee: &Payee,
    (checkout, jwt): (&Value, &str),
    total: &Money,
    args: &Value,
    yes: &Value,
    now: u64,
) -> Result<Proof, String> {
    if yes.as_array().is_none_or(Vec::is_empty) {
        return Err(NOBODY.into());
    }
    let rng = SystemRandom::new();
    let checkout_hash = hash(jwt);
    let inner = vec![
        // The protocol's own claim, then the whole checkout as shops of UCP
        // look for it, the shop's signature in it.
        disclosure(vec![json!("checkout_jwt"), json!(jwt)], &rng)?,
        disclosure(vec![json!("checkout"), checkout.clone()], &rng)?,
    ];
    let digests: Vec<String> = inner.iter().map(|d| hash(d)).collect();
    let checkout_mandate = signer.credential(
        json!({"vct": "mandate.checkout.1", "checkout_hash": checkout_hash, "iat": now, "exp": now + GOOD_FOR, "_sd": digests}),
        inner,
        now,
        &rng,
    )?;
    let mut args = args.clone();
    let mut payment_mandate = None;
    let paying = args["checkout"]["payment"]["instruments"]
        .as_array_mut()
        .map(|xs| {
            xs.iter_mut()
                .filter(|i| i["credential"].is_object() && i["credential"]["token"].is_null())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if paying.len() > 1 {
        return Err("nothing was paid: more than one instrument has no `token`, and a mandate is for the one that pays".into());
    }
    for i in paying {
        let host = crate::net::host_of(&payee.shop);
        let mut with = json!({"id": i["id"], "type": i["type"]});
        if let Some(d) = i["display"]["description"].as_str() {
            with["description"] = json!(d);
        }
        let mandate = signer.credential(
            json!({"vct": "mandate.payment.1", "transaction_id": checkout_hash,
                "payee": {"id": host, "name": payee.name, "website": format!("https://{host}")},
                "payment_amount": {"amount": total.minor, "currency": total.currency},
                "payment_instrument": with, "iat": now, "exp": now + GOOD_FOR}),
            vec![],
            now,
            &rng,
        )?;
        i["credential"]["token"] = json!(mandate);
        payment_mandate = Some(mandate);
    }
    if !args["checkout"].is_object() {
        args["checkout"] = Value::Object(Map::new());
    }
    args["checkout"]["ap2"] = json!({"checkout_mandate": checkout_mandate});
    let mut record = json!({"checkout": checkout["id"], "total": total.to_string(), "approved": yes, "key": signer.kid,
        "checkout_hash": checkout_hash, "checkout_mandate": hash(&checkout_mandate)});
    if let Some(p) = &payment_mandate {
        record["payment_mandate"] = json!(hash(p));
    }
    Ok(Proof {
        checkout_mandate,
        payment_mandate,
        args,
        record,
    })
}

/// What is said when it comes to signing and no person said yes.
pub const NOBODY: &str = "nothing was paid: a mandate says that a person agreed to this purchase, and nobody was asked about it, or the rule let it go alone. Have the policy ask each time (`approve tool_call shop.complete_checkout by buyer`)";

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> EcdsaKeyPair {
        let rng = SystemRandom::new();
        let alg = &rs::ECDSA_P256_SHA256_FIXED_SIGNING;
        let doc = EcdsaKeyPair::generate_pkcs8(alg, &rng).unwrap();
        EcdsaKeyPair::from_pkcs8(alg, doc.as_ref(), &rng).unwrap()
    }

    fn signer(kid: &str) -> Signer {
        Signer {
            pair: pair(),
            kid: kid.into(),
            issuer: "https://me.example/p.json".into(),
        }
    }

    /// Signs a checkout as a shop does.
    fn sign(shop: &Signer, mut c: Value) -> Value {
        let head = B64.encode(json!({"alg": "ES256", "kid": shop.kid}).to_string());
        let input = format!("{head}.{}", B64.encode(jcs(&c)));
        let sig = shop
            .pair
            .sign(&SystemRandom::new(), input.as_bytes())
            .unwrap();
        c["ap2"] =
            json!({"merchant_authorization": format!("{head}..{}", B64.encode(sig.as_ref()))});
        c
    }

    fn checkout() -> Value {
        json!({"id": "c1", "status": "ready_for_complete", "currency": "EUR",
            "line_items": [{"item": {"id": "g", "title": "Grinder", "price": 4500}, "quantity": 1}],
            "totals": [{"type": "total", "amount": 4990}]})
    }

    #[test]
    fn json_is_written_the_one_way_of_rfc_8785() {
        // The examples of the RFC, §3.2.2 to §3.2.4 and its appendix B.
        let v: Value = serde_json::from_str(
            r#"{"numbers":[333333333.33333329,1E30,4.50,2e-3,0.000000000000000000000000001],
                "string":"\u20ac$\u000F\u000aA'\u0042\u0022\u005c\\\"\/","literals":[null,true,false]}"#,
        )
        .unwrap();
        assert_eq!(
            jcs(&v),
            "{\"literals\":[null,true,false],\"numbers\":[333333333.3333333,1e+30,4.5,0.002,1e-27],\"string\":\"€$\\u000f\\nA'B\\\"\\\\\\\\\\\"/\"}"
        );
        let v: Value = serde_json::from_str(
            r#"{"\u20ac":"Euro Sign","\r":"Carriage Return","\ufb33":"Hebrew Letter Dalet With Dagesh","1":"One","\ud83d\ude00":"Emoji: Grinning Face","\u0080":"Control","\u00f6":"Latin Small Letter O With Diaeresis"}"#,
        )
        .unwrap();
        let order: Vec<usize> = [
            "Carriage", "One", "Control", "Latin", "Euro", "Emoji", "Hebrew",
        ]
        .iter()
        .map(|w| jcs(&v).find(w).unwrap())
        .collect();
        assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
        for (bits, says) in [
            (0x8000000000000000u64, "0"),
            (0x0000000000000001, "5e-324"),
            (0x7fefffffffffffff, "1.7976931348623157e+308"),
            (0x4340000000000000, "9007199254740992"),
            (0x4430000000000000, "295147905179352830000"),
            (0x44b52d02c7e14af5, "9.999999999999997e+22"),
            (0x44b52d02c7e14af6, "1e+23"),
            (0x444b1ae4d6e2ef4e, "999999999999999700000"),
            (0x444b1ae4d6e2ef50, "1e+21"),
            (0x3eb0c6f7a0b5ed8c, "9.999999999999997e-7"),
            (0x3eb0c6f7a0b5ed8d, "0.000001"),
            (0x41b3de4355555557, "333333333.33333343"),
            (0xbecbf647612f3696, "-0.0000033333333333333333"),
        ] {
            assert_eq!(jcs(&json!(f64::from_bits(bits))), says);
        }
    }

    #[test]
    fn a_checkout_is_the_shops_or_it_is_not_taken() {
        let shop = signer("shop-1");
        let keys = keys_of(&json!({"keys": [shop.public()]}));
        let c = sign(&shop, checkout());
        let jwt = signed_checkout(&c, &keys).unwrap();
        assert_eq!(jwt.split('.').count(), 3);
        // Its fields in another order, and more said beside the signature.
        let mut moved = json!({"totals": c["totals"], "ap2": c["ap2"]});
        for k in ["line_items", "currency", "status", "id"] {
            moved[k] = c[k].clone();
        }
        moved["ap2"]["later"] = json!(1);
        assert_eq!(signed_checkout(&moved, &keys), Ok(jwt));
        let bad = |c: &Value, keys: &[Value]| signed_checkout(c, keys).unwrap_err().why();
        let mut dearer = c.clone();
        dearer["totals"][0]["amount"] = json!(4991);
        assert!(bad(&dearer, &keys).contains("not the shop's, or what it says was changed"));
        let mut more = c.clone();
        more["note"] = json!("added");
        assert!(bad(&more, &keys).contains("was changed"));
        assert!(bad(&checkout(), &keys).contains("not signed"));
        assert!(bad(&c, &[signer("shop-1").public()]).contains("not the shop's"));
        assert_eq!(
            signed_checkout(&c, &[signer("other").public()]),
            Err(Unsigned::NoKey("shop-1".into()))
        );
        // A header that names no signature at all.
        let mut none = c.clone();
        let head = B64.encode(json!({"alg": "none", "kid": "shop-1"}).to_string());
        none["ap2"]["merchant_authorization"] = json!(format!("{head}..AA"));
        assert!(bad(&none, &keys).contains("neither ES256 nor ES384"));
    }

    #[test]
    fn what_was_shown_is_what_was_signed() {
        let c = checkout();
        assert_eq!(differs(&c, &c, ""), None);
        let some =
            json!({"line_items": [{"item": {"title": "Grinder", "note": null}, "quantity": 1.0}]});
        assert_eq!(differs(&some, &c, ""), None);
        for (shown, says) in [
            (
                json!({"line_items": [{"item": {"title": "Kettle"}}]}),
                "`line_items[0].item.title`",
            ),
            (json!({"line_items": []}), "has 1 in the checkout, and 0"),
            (json!({"gift": true}), "`gift`"),
        ] {
            let why = differs(&shown, &c, "").unwrap();
            assert!(why.contains(says), "{why}");
        }
    }

    #[test]
    fn nobody_signs_for_a_person_who_did_not_say_yes() {
        let (me, shop) = (signer("me-1"), signer("shop-1"));
        let c = sign(&shop, checkout());
        let jwt = signed_checkout(&c, &[shop.public()]).unwrap();
        let payee = Payee {
            name: "Shop Ltd".into(),
            shop: "https://shop.example/.well-known/ucp".into(),
        };
        let total = Money::new(4990, "EUR").unwrap();
        let args = json!({"id": "c1", "checkout": {"payment": {"instruments": [
            {"id": "i1", "type": "card", "credential": {"type": "AP2"}}]}}});
        let prove = |yes: &Value| prove(&me, &payee, (&c, &jwt), &total, &args, yes, 1000);
        assert_eq!(prove(&json!([])).err().as_deref(), Some(NOBODY));
        assert_eq!(prove(&Value::Null).err().as_deref(), Some(NOBODY));
        let p = prove(&json!([{"role": "buyer", "at": 900}])).unwrap();
        let mandate = p.payment_mandate.unwrap();
        assert_eq!(
            p.args["checkout"]["payment"]["instruments"][0]["credential"]["token"],
            mandate
        );
        assert_eq!(
            p.args["checkout"]["ap2"]["checkout_mandate"],
            p.checkout_mandate
        );
        assert!(!p.record.to_string().contains(&mandate[..40]));
    }

    #[test]
    fn a_key_that_is_none_says_what_is_wanted() {
        for t in [
            "",
            "secret",
            "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----",
            "{\"d\":1}",
        ] {
            let why = Signer::read(t, "M_KEY", "k", "p").err().unwrap();
            assert!(why.contains("M_KEY is no private key") && !why.contains("AAAA"));
        }
    }
}
