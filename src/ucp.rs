//! Buying from a shop that speaks the Universal Commerce Protocol, over MCP
//! (`ucp: "https://…/profile.json"` in a `tools` block, SPEC §3).
//!
//! The protocol's calls are MCP tool calls whose arguments also carry `meta`:
//! who is buying (the address of a profile the shop reads) and, for a call
//! that must not be done twice, a key. Neither is the program's to write nor
//! a model's to see: the engine adds them. What is paid is held to the amount
//! the program, its policy and its approvals saw: the shop is asked what the
//! checkout comes to just before it is completed.

use crate::money::Money;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

/// The call that places the order, and takes the money.
pub const COMPLETE: &str = "complete_checkout";
/// The call that says how a checkout stands.
pub const GET: &str = "get_checkout";
/// The input of `complete_checkout` that is for the engine, never sent: what
/// the buyer agreed to pay.
pub const TOTAL: &str = "total";

/// A call's arguments as the protocol has them: without what is null (its
/// schemas know no null), with `meta` added. The key is a UUID, always the
/// same one for the same call of a run.
pub fn stamped(args: &Value, profile: &str, key: &str) -> Value {
    let mut meta = json!({"ucp-agent": {"profile": profile}});
    if !key.is_empty() {
        meta["idempotency-key"] = json!(uuid_of(key));
    }
    let mut out = Map::new();
    out.insert("meta".into(), meta);
    if let Value::Object(m) = without_nulls(args) {
        out.extend(m);
    }
    Value::Object(out)
}

fn without_nulls(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, v)| (k.clone(), without_nulls(v)))
                .collect(),
        ),
        Value::Array(xs) => Value::Array(xs.iter().map(without_nulls).collect()),
        other => other.clone(),
    }
}

/// A UUID made of a text: the same text gives the same one (version 8 of
/// RFC 9562, whose bits are the maker's own).
pub fn uuid_of(text: &str) -> String {
    let h = Sha256::digest(text.as_bytes());
    let mut b = [0u8; 16];
    b.copy_from_slice(&h[..16]);
    b[6] = (b[6] & 0x0f) | 0x80;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

/// What the shop said, when it answered that it could not do what was asked:
/// an answer of the protocol that holds no checkout.
pub fn refused(answer: &Value) -> Option<String> {
    (answer["ucp"]["status"] == "error").then(|| format!("the shop refused: {}", said(answer)))
}

/// The messages of an answer, those that report an error first.
fn said(answer: &Value) -> String {
    let all: Vec<&Value> = answer["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .collect();
    let errors: Vec<&Value> = all
        .iter()
        .copied()
        .filter(|m| m["type"] == "error")
        .collect();
    let told: Vec<String> = if errors.is_empty() { all } else { errors }
        .iter()
        .filter_map(|m| {
            let words = m["content"].as_str().unwrap_or("");
            match m["code"].as_str() {
                Some(c) if words.is_empty() => Some(c.to_string()),
                Some(c) => Some(format!("{words} ({c})")),
                None if words.is_empty() => None,
                None => Some(words.to_string()),
            }
        })
        .collect();
    if told.is_empty() {
        "it did not say why".into()
    } else {
        told.join("; ")
    }
}

/// How a checkout stands, before it is completed.
#[derive(Debug, PartialEq)]
pub enum Ready {
    /// It comes to what was agreed: it may be completed.
    Pay,
    /// It was completed already, by an earlier sending of this call whose
    /// answer was lost: what the shop says of it is the answer.
    Placed,
}

/// Whether a checkout may be completed for `agreed`.
pub fn ready(checkout: &Value, agreed: &Money) -> Result<Ready, String> {
    let status = checkout["status"].as_str().unwrap_or("");
    match status {
        "completed" | "complete_in_progress" => return Ok(Ready::Placed),
        "ready_for_complete" => {}
        "requires_escalation" => {
            let to = checkout["continue_url"].as_str().unwrap_or("");
            return Err(format!(
                "nothing was paid: the shop needs the buyer in person: {}{}",
                said(checkout),
                if to.is_empty() {
                    String::new()
                } else {
                    format!(", at {to}")
                }
            ));
        }
        other => {
            return Err(format!(
                "nothing was paid: the checkout is `{other}`, not `ready_for_complete`: {}",
                said(checkout)
            ))
        }
    }
    let asked = total(checkout)?;
    if asked != *agreed {
        return Err(format!(
            "nothing was paid: the shop asks {asked}, and what was agreed is {agreed}"
        ));
    }
    Ok(Ready::Pay)
}

/// What a checkout comes to: its one entry of type `total`, a count of the
/// currency's smallest unit.
pub fn total(checkout: &Value) -> Result<Money, String> {
    let mut totals = checkout["totals"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["type"] == "total");
    match (totals.next(), totals.next()) {
        (Some(t), None) => match (t["amount"].as_i64(), checkout["currency"].as_str()) {
            (Some(n), Some(c)) => Money::new(n, c),
            _ => Err("the shop's total is no amount in a currency: nothing was paid".into()),
        },
        (None, _) => Err("the shop gave no total: nothing was paid".into()),
        _ => Err("the shop gave more than one total: nothing was paid".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checkout(status: &str, amount: i64) -> Value {
        json!({"status": status, "currency": "EUR",
            "totals": [{"type": "subtotal", "amount": 1000}, {"type": "total", "amount": amount}],
            "messages": [{"type": "info", "content": "hello"},
                         {"type": "error", "code": "missing", "content": "no address"}],
            "continue_url": "https://shop.example/c/1"})
    }

    #[test]
    fn a_call_carries_who_buys_and_its_key() {
        let args = json!({"id": "c1", "checkout": {"buyer": null, "line_items": [{"id": null, "quantity": 1}]}});
        let v = stamped(&args, "https://me.example/p.json", "run-1/pay");
        assert_eq!(
            v["meta"]["ucp-agent"]["profile"],
            "https://me.example/p.json"
        );
        assert_eq!(v["checkout"], json!({"line_items": [{"quantity": 1}]}));
        assert_eq!(v["meta"]["idempotency-key"], json!(uuid_of("run-1/pay")));
        assert!(stamped(&args, "p", "")["meta"]
            .get("idempotency-key")
            .is_none());
        let id = uuid_of("run-1/pay");
        assert_ne!(id, uuid_of("run-2/pay"));
        assert_eq!((id.len(), &id[14..15]), (36, "8"));
        assert!("89ab".contains(&id[19..20]));
    }

    #[test]
    fn only_what_was_agreed_is_paid() {
        let agreed = Money::new(1250, "EUR").unwrap();
        assert_eq!(
            ready(&checkout("ready_for_complete", 1250), &agreed),
            Ok(Ready::Pay)
        );
        assert_eq!(
            ready(&checkout("completed", 1250), &agreed),
            Ok(Ready::Placed)
        );
        for (c, says) in [
            (
                checkout("ready_for_complete", 1251),
                "asks 12.51 EUR, and what was agreed is 12.50 EUR",
            ),
            (checkout("incomplete", 1250), "no address (missing)"),
            (
                checkout("requires_escalation", 1250),
                "at https://shop.example/c/1",
            ),
            (
                json!({"status": "ready_for_complete", "currency": "EUR", "totals": []}),
                "no total",
            ),
        ] {
            let why = ready(&c, &agreed).unwrap_err();
            assert!(
                why.contains(says) && why.contains("nothing was paid"),
                "{why}"
            );
        }
        let dollars = Money::new(1250, "USD").unwrap();
        assert!(ready(&checkout("ready_for_complete", 1250), &dollars).is_err());
    }
}
