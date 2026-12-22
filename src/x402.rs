//! Paying for one request to a service that answers "402 Payment Required"
//! (`x402 { ... }` in a `tools` or `api` block, SPEC §3, *Paid by the call*).
//!
//! The service says what it asks, on which network and to whom. The engine
//! signs a transfer of exactly that, once, if it is in the one token and on
//! the one network the program named and no more than the `pay: Money` of the
//! call, which the policy, its limits and its approvals saw. It sends the
//! request again with the signature; the service has the transfer made.
//!
//! What is implemented is version 2 of the protocol, its `exact` scheme on
//! EVM networks with EIP-3009 (`transferWithAuthorization`): a token contract
//! takes a given nonce of a given wallet one time. The nonce is made of the
//! call's own key, so the same call sent again, by a retry or after a crash,
//! cannot be paid a second time, whatever the service does with it.

use crate::money::Money;
use k256::ecdsa::SigningKey;
use serde_json::{json, Value};
use sha3::{Digest as _, Keccak256};

/// The input of a tool that is for the engine, never sent: the most the call
/// may cost.
pub const PAY: &str = "pay";
/// How long a signature may be good for, whatever the service asks.
const MOST_SECONDS: u64 = 600;
/// The longest terms that are read.
const MOST_TERMS: usize = 64 * 1024;

/// What one call pays with: the program's `x402` block, the wallet's key, and
/// the most it may cost.
pub struct Purse {
    pub network: String,
    pub asset: String,
    pub decimals: u32,
    pub currency: String,
    pub wallet: String,
    pub most: Money,
}

/// A payment signed for a call.
pub struct Signed {
    /// The `PaymentPayload`, as the protocol has it.
    pub payload: Value,
    /// What the journal keeps of it. Neither the key nor the signature.
    pub record: Value,
}

/// The terms of a service, from the header of a 402.
pub fn from_header(header: &str) -> Option<Value> {
    use base64::Engine as _;
    if header.len() > MOST_TERMS {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(header.trim())
        .ok()?;
    serde_json::from_slice(&bytes).ok().filter(Value::is_object)
}

/// The same, as an MCP server gives them: in the answer of the tool, or
/// written out in its text.
pub fn from_result(result: &Value) -> Option<Value> {
    let are = |v: &Value| v["x402Version"].is_number() && v["accepts"].is_array();
    if result["isError"] != true {
        return None;
    }
    let shown = &result["structuredContent"];
    if are(shown) {
        return Some(shown.clone());
    }
    let text = result["content"][0]["text"].as_str()?;
    (text.len() <= MOST_TERMS)
        .then(|| serde_json::from_str(text).ok())
        .flatten()
        .filter(are)
}

/// A payload as it goes in a header.
pub fn to_header(payload: &Value) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(payload.to_string())
}

/// What a service that asks to be paid says, to a call that cannot pay.
pub fn asks(terms: &Value) -> String {
    let each: Vec<String> = terms["accepts"]
        .as_array()
        .into_iter()
        .flatten()
        .take(4)
        .map(|a| {
            format!(
                "{} of {} on {}",
                plain(&a["amount"]),
                plain(&a["asset"]),
                plain(&a["network"])
            )
        })
        .collect();
    format!("the service asks to be paid ({})", each.join(", or "))
}

/// A text of the service's, short and without what is not printed.
fn plain(v: &Value) -> String {
    v.as_str()
        .unwrap_or("?")
        .chars()
        .filter(|c| c.is_ascii_graphic())
        .take(80)
        .collect()
}

impl Purse {
    /// The most the call may cost, in the token's smallest unit.
    fn cap(&self) -> Result<u128, String> {
        if self.most.currency != self.currency {
            return Err(format!(
                "`pay` is {}, and this service is paid in {}: nothing was sent",
                self.most, self.currency
            ));
        }
        let of = crate::money::decimals(&self.currency).unwrap_or(2);
        let minor = u128::try_from(self.most.minor)
            .map_err(|_| format!("`pay` is {}, below zero: nothing was sent", self.most))?;
        10u128
            .checked_pow(self.decimals.saturating_sub(of))
            .and_then(|by| minor.checked_mul(by))
            .ok_or_else(|| format!("`pay` is {}, too much to count", self.most))
    }

    /// Whether the call can be made at all, before anything is sent.
    pub fn ready(&self) -> Result<(), String> {
        self.cap()?;
        signer(&self.wallet).map(|_| ())
    }

    /// An amount of the token, in the currency it stands for.
    fn worth(&self, atomic: u128) -> String {
        let s = format!("{atomic:0>w$}", w = self.decimals as usize + 1);
        let (whole, part) = s.split_at(s.len() - self.decimals as usize);
        let part = part.trim_end_matches('0');
        if part.is_empty() {
            format!("{whole} {}", self.currency)
        } else {
            format!("{whole}.{part} {}", self.currency)
        }
    }

    /// Signs what the service asks, if it is what the program allows. `key`
    /// names the call; `now` is in seconds.
    pub fn sign(&self, terms: &Value, key: &str, now: u64) -> Result<Signed, String> {
        let not = |why: String| format!("{}; nothing was paid: {why}", asks(terms));
        if terms["x402Version"] != 2 {
            return Err(not(format!(
                "it speaks version {} of the protocol, and the engine version 2",
                terms["x402Version"]
            )));
        }
        let ours = terms["accepts"].as_array().into_iter().flatten().find(|a| {
            let is =
                |k: &str, want: &str| a[k].as_str().is_some_and(|v| v.eq_ignore_ascii_case(want));
            let extra = |k: &str, want: &str| a["extra"][k].is_null() || a["extra"][k] == want;
            is("scheme", "exact")
                && is("network", &self.network)
                && is("asset", &self.asset)
                && extra("assetTransferMethod", "eip3009")
                && extra("paymentFlow", "authorization")
        });
        let Some(a) = ours else {
            return Err(not(format!(
                "the program pays with {} on {}, by a signed transfer, and nothing else",
                self.asset, self.network
            )));
        };
        let asked: u128 = a["amount"]
            .as_str()
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| not("its amount is not a number".into()))?;
        if asked > self.cap()? {
            return Err(not(format!(
                "that is {}, and this call may cost {} at most",
                self.worth(asked),
                self.most
            )));
        }
        let to = address(a["payTo"].as_str().unwrap_or(""))
            .ok_or_else(|| not("whom to pay is not an address".into()))?;
        let asset =
            address(&self.asset).ok_or_else(|| not("its token is not an address".into()))?;
        let (Some(name), Some(version)) =
            (a["extra"]["name"].as_str(), a["extra"]["version"].as_str())
        else {
            return Err(not(
                "it does not name its token (`extra.name`, `extra.version`)".into(),
            ));
        };
        let chain: u64 = self
            .network
            .strip_prefix("eip155:")
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| not(format!("{} is not a network it knows", self.network)))?;
        let signer = signer(&self.wallet)?;
        let from = wallet_address(&signer);
        let (after, before) = (
            now.saturating_sub(MOST_SECONDS),
            now + a["maxTimeoutSeconds"]
                .as_u64()
                .unwrap_or(60)
                .clamp(1, MOST_SECONDS),
        );
        let nonce = nonce(key, &from, &asset, chain)?;
        let digest = transfer_digest(
            name, version, chain, &asset, &from, &to, asked, after, before, &nonce,
        );
        let (sig, recovery) = signer.sign_prehash_recoverable(&digest);
        let mut signature = sig.to_bytes().to_vec();
        signature.push(27 + recovery.to_byte());
        let mut payload = json!({
            "x402Version": 2,
            "accepted": a,
            "payload": {
                "signature": hex(&signature),
                "authorization": {
                    "from": checksummed(&from),
                    "to": checksummed(&to),
                    "value": asked.to_string(),
                    "validAfter": after.to_string(),
                    "validBefore": before.to_string(),
                    "nonce": hex(&nonce),
                },
            },
        });
        for k in ["resource", "extensions"] {
            if terms[k].is_object() {
                payload[k] = terms[k].clone();
            }
        }
        Ok(Signed {
            payload,
            record: json!({
                "paid": self.worth(asked), "most": self.most.to_string(),
                "amount": asked.to_string(), "asset": checksummed(&asset), "network": self.network,
                "from": checksummed(&from), "to": checksummed(&to), "nonce": hex(&nonce),
                "state": "unknown",
            }),
        })
    }
}

/// What the service said became of a payment, added to its record.
pub fn settled(record: &mut Value, answer: Option<&Value>) {
    let Some(a) = answer else { return };
    let tx = plain(&a["transaction"]);
    if tx != "?" && !tx.is_empty() {
        record["transaction"] = json!(tx);
    }
    record["state"] = json!(match (&a["success"], a["errorReason"].as_str()) {
        (Value::Bool(true), _) => "settled",
        (_, Some("settlement_pending")) => "pending",
        _ => "refused",
    });
    if let Some(why) = a["errorReason"].as_str() {
        record["reason"] = json!(plain(&json!(why)));
    }
}

/// Why a payment that was sent was not taken.
pub fn refusal(answer: Option<&Value>, terms: Option<&Value>) -> String {
    let why = answer
        .and_then(|a| a["errorReason"].as_str())
        .or_else(|| terms.and_then(|t| t["error"].as_str()))
        .unwrap_or("it did not say why");
    let short: String = why.chars().filter(|c| !c.is_control()).take(200).collect();
    format!("the payment was not taken: {short}")
}

// ---- the signature ----

/// The one-time number of a transfer: the call's own.
fn nonce(key: &str, from: &[u8; 20], asset: &[u8; 20], chain: u64) -> Result<[u8; 32], String> {
    let mut n = [0u8; 32];
    if key.is_empty() {
        use ring::rand::SecureRandom as _;
        ring::rand::SystemRandom::new()
            .fill(&mut n)
            .map_err(|_| "no random number for the payment".to_string())?;
        return Ok(n);
    }
    use sha2::Digest as _;
    let mut h = sha2::Sha256::new();
    h.update(b"leash x402 payment\0");
    h.update(from);
    h.update(asset);
    h.update(chain.to_be_bytes());
    h.update(key.as_bytes());
    n.copy_from_slice(&h.finalize());
    Ok(n)
}

fn keccak(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Keccak256::new();
    for p in parts {
        h.update(p);
    }
    h.finalize().into()
}

/// A number, or an address, as a word of 32 bytes.
fn word(bytes: &[u8]) -> [u8; 32] {
    let mut w = [0u8; 32];
    w[32 - bytes.len()..].copy_from_slice(bytes);
    w
}

/// What is signed (EIP-712): a `TransferWithAuthorization` of EIP-3009, in
/// the domain of the token's contract.
#[allow(clippy::too_many_arguments)]
fn transfer_digest(
    name: &str,
    version: &str,
    chain: u64,
    asset: &[u8; 20],
    from: &[u8; 20],
    to: &[u8; 20],
    value: u128,
    after: u64,
    before: u64,
    nonce: &[u8; 32],
) -> [u8; 32] {
    let domain = keccak(&[
        &keccak(&[
            b"EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)",
        ]),
        &keccak(&[name.as_bytes()]),
        &keccak(&[version.as_bytes()]),
        &word(&chain.to_be_bytes()),
        &word(asset),
    ]);
    let transfer = keccak(&[
        &keccak(&[b"TransferWithAuthorization(address from,address to,uint256 value,uint256 validAfter,uint256 validBefore,bytes32 nonce)"]),
        &word(from),
        &word(to),
        &word(&value.to_be_bytes()),
        &word(&after.to_be_bytes()),
        &word(&before.to_be_bytes()),
        nonce,
    ]);
    keccak(&[b"\x19\x01", &domain, &transfer])
}

/// The wallet's key: 32 bytes in hexadecimal. What it holds is never shown.
fn signer(key: &str) -> Result<SigningKey, String> {
    bytes(key.trim())
        .and_then(|b| SigningKey::from_slice(&b).ok())
        .ok_or_else(|| {
            "the wallet's key is not one: it is 64 hexadecimal digits (`0x...`)".to_string()
        })
}

fn wallet_address(key: &SigningKey) -> [u8; 20] {
    let point = key.verifying_key().to_sec1_point(false);
    let h = keccak(&[&point.as_bytes()[1..]]);
    let mut a = [0u8; 20];
    a.copy_from_slice(&h[12..]);
    a
}

/// `0x` and 40 hexadecimal digits.
pub fn address(s: &str) -> Option<[u8; 20]> {
    bytes(s.strip_prefix("0x")?)?.try_into().ok()
}

fn bytes(s: &str) -> Option<Vec<u8>> {
    let s = s.strip_prefix("0x").unwrap_or(s);
    if !s.len().is_multiple_of(2) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

fn hex(b: &[u8]) -> String {
    let digits: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("0x{digits}")
}

/// An address with the capitals that check it (EIP-55).
fn checksummed(a: &[u8; 20]) -> String {
    let low = hex(a);
    let h = keccak(&[&low.as_bytes()[2..]]);
    low.char_indices()
        .map(|(i, c)| {
            let up = i >= 2 && (h[(i - 2) / 2] >> (if i % 2 == 0 { 4 } else { 0 })) & 0xf >= 8;
            if up {
                c.to_ascii_uppercase()
            } else {
                c
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The key of the example of EIP-155, which everyone knows: never a wallet.
    const KNOWN: &str = "0x4646464646464646464646464646464646464646464646464646464646464646";
    const USDC: &str = "0x036CbD53842c5426634e7929541eC2318f3dCF7e";

    fn purse(most: i64) -> Purse {
        Purse {
            network: "eip155:84532".into(),
            asset: USDC.into(),
            decimals: 6,
            currency: "USD".into(),
            wallet: KNOWN.into(),
            most: Money::new(most, "USD").unwrap(),
        }
    }

    fn terms(amount: &str) -> Value {
        json!({"x402Version": 2, "resource": {"url": "https://a.example/x"}, "accepts": [
            {"scheme": "exact", "network": "solana:x", "amount": "1", "asset": "x", "payTo": "y"},
            {"scheme": "exact", "network": "eip155:84532", "amount": amount, "asset": USDC.to_lowercase(),
             "payTo": "0x209693Bc6afc0C5328bA36FaF03C514EF312287C", "maxTimeoutSeconds": 60,
             "extra": {"name": "USDC", "version": "2"}}]})
    }

    #[test]
    fn an_address_is_the_one_everyone_has_for_the_key() {
        let a = wallet_address(&signer(KNOWN).unwrap());
        assert_eq!(
            checksummed(&a),
            "0x9d8A62f656a8d1615C1294fd71e9CFb3E4855A4F"
        );
        assert_eq!(
            address(USDC).map(|a| checksummed(&a)).as_deref(),
            Some(USDC)
        );
        // The type of a transfer, as the token's contract publishes it.
        assert_eq!(
            hex(&keccak(&[b"TransferWithAuthorization(address from,address to,uint256 value,uint256 validAfter,uint256 validBefore,bytes32 nonce)"])),
            "0x7c7c6cdb67a18743f49ec6fa9b35f50d52ed05cbed4cc592e13b44501c1a2267"
        );
    }

    #[test]
    fn what_is_signed_is_what_was_asked_and_no_more_than_allowed() {
        let s = purse(1)
            .sign(&terms("10000"), "run/a", 1_740_672_089)
            .unwrap();
        let auth = &s.payload["payload"]["authorization"];
        assert_eq!(auth["value"], "10000");
        assert_eq!(auth["to"], "0x209693Bc6afc0C5328bA36FaF03C514EF312287C");
        assert_eq!(auth["validBefore"], "1740672149");
        assert_eq!(s.record["paid"], "0.01 USD");
        assert!(!s
            .record
            .to_string()
            .contains(s.payload["payload"]["signature"].as_str().unwrap()));
        let why = purse(1).sign(&terms("10001"), "run/a", 1).err().unwrap();
        assert!(
            why.contains("that is 0.010001 USD, and this call may cost 0.01 USD at most"),
            "{why}"
        );
        // The same call has the same number, and another call another.
        let again = purse(1)
            .sign(&terms("9999"), "run/a", 1_740_672_300)
            .unwrap();
        let other = purse(1)
            .sign(&terms("10000"), "run/b", 1_740_672_089)
            .unwrap();
        let nonce = |s: &Signed| s.record["nonce"].clone();
        assert_eq!(nonce(&s), nonce(&again));
        assert_ne!(nonce(&s), nonce(&other));
    }

    #[test]
    fn what_the_program_did_not_name_is_not_paid() {
        let but = |at: &str, v: Value| {
            let mut t = terms("10000");
            *t.pointer_mut(at).unwrap() = v;
            t
        };
        for t in [
            but("/x402Version", json!(1)),
            but("/accepts/1/scheme", json!("upto")),
            but("/accepts/1/network", json!("eip155:1")),
            but(
                "/accepts/1/asset",
                json!("0x209693Bc6afc0C5328bA36FaF03C514EF312287C"),
            ),
            but(
                "/accepts/1/extra",
                json!({"name": "USDC", "version": "2", "assetTransferMethod": "permit2"}),
            ),
            but(
                "/accepts/1/extra",
                json!({"name": "USDC", "version": "2", "paymentFlow": "upfront"}),
            ),
            but("/accepts/1/extra", json!({})),
            but("/accepts/1/amount", json!("-1")),
            but("/accepts/1/amount", json!(10000)),
            but(
                "/accepts/1/amount",
                json!("999999999999999999999999999999999999999999"),
            ),
            but("/accepts/1/payTo", json!("merchant")),
            but("/accepts", json!([])),
        ] {
            let why = purse(100)
                .sign(&t, "k", 1)
                .err()
                .unwrap_or_else(|| panic!("{t}"));
            assert!(why.contains("nothing was paid"), "{why}");
        }
        let mut euros = purse(1);
        euros.most = Money::new(100, "EUR").unwrap();
        assert!(euros.ready().is_err());
        euros.most = Money::new(-1, "USD").unwrap();
        assert!(euros.ready().is_err());
        euros.most = Money::new(1, "USD").unwrap();
        euros.wallet = "0x1234secret".into();
        let why = euros.ready().unwrap_err();
        assert!(!why.contains("1234secret"), "{why}");
    }
}
