//! A journal that shows when it was edited.
//!
//! Every line a run writes carries `prev`, the hash of the line before it,
//! and `h`, the hash of the line itself (SHA-256 over the line's text up to
//! and not including `h` and `sig`). The first line's `prev` is made from the
//! plan's fingerprint, so a journal cannot be moved under another program
//! without the chain saying so. A line edited, removed, inserted or put in
//! another place breaks the chain at that line, and `leash audit --verify`
//! says which.
//!
//! With `sign journals with NAME` in the policy, each line also carries `sig`:
//! an Ed25519 signature of its hash, made with the key in the variable NAME.
//! A chain alone shows an edit to anyone who checks it; it cannot show a whole
//! journal rewritten and chained again. A signature can, to whoever holds the
//! public key. Nothing here keeps a journal from being cut short at its end:
//! that is what the head hash, written down somewhere else, is for.
//!
//! Journals written before chaining have no hashes. They are read as ever and
//! audited as ever, and said to be unchained.

use ring::signature::{Ed25519KeyPair, KeyPair, UnparsedPublicKey, ED25519};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// What every hash of the chain starts from.
const DOMAIN: &str = "leash-journal-v1";

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

fn sha(parts: &[&[u8]]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
    }
    hex(&h.finalize())
}

/// Where the chain of a journal begins: from its plan.
pub fn genesis(plan: &str) -> String {
    sha(&[DOMAIN.as_bytes(), b":", plan.as_bytes()])
}

/// Where the chain begins in a journal that had lines before lines were
/// chained: from those lines, which are then covered too. `seen` is the
/// running hash of them, see [`Legacy`].
pub fn after_legacy(digest: &str) -> String {
    sha(&[DOMAIN.as_bytes(), b":legacy:", digest.as_bytes()])
}

/// The lines of a journal that has no hash yet, as they are read: what the
/// first chained line must follow, if there are any.
#[derive(Default, Clone)]
pub struct Legacy {
    hasher: Option<Sha256>,
    pub lines: usize,
}

impl Legacy {
    pub fn add(&mut self, line: &str) {
        let h = self.hasher.get_or_insert_with(Sha256::new);
        h.update(line.as_bytes());
        h.update(b"\n");
        self.lines += 1;
    }
    /// What the first chained line follows, once the lines are all in.
    pub fn seed(&self, plan: &str) -> String {
        match &self.hasher {
            Some(h) => after_legacy(&hex(&h.clone().finalize())),
            None => genesis(plan),
        }
    }
}

/// The key that signs lines: Ed25519, from a 32-byte seed written as 64
/// hexadecimal characters in a variable of the machine.
pub struct Signer {
    pair: Ed25519KeyPair,
    pub var: String,
    pub public: String,
}

impl Signer {
    pub fn from_env(var: &str) -> Result<Signer, String> {
        let text = std::env::var(var)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .ok_or(format!(
                "the policy signs journals with the key in the variable {var}, and it is not set \
                 (a 32-byte seed as 64 hex characters: `openssl rand -hex 32`)"
            ))?;
        let seed = unhex(text.trim()).filter(|s| s.len() == 32).ok_or(format!(
            "the variable {var} is not a signing key: it must hold 64 hex characters \
             (`openssl rand -hex 32`)"
        ))?;
        let pair = Ed25519KeyPair::from_seed_unchecked(&seed)
            .map_err(|_| format!("the variable {var} is not a usable Ed25519 key"))?;
        let public = hex(pair.public_key().as_ref());
        Ok(Signer {
            pair,
            var: var.to_string(),
            public,
        })
    }

    fn sign(&self, h: &str) -> String {
        hex(self.pair.sign(&message(h)).as_ref())
    }

    /// What a journal says of how it is signed, on its first line.
    pub fn declared(&self) -> Value {
        json!({"alg": "ed25519", "key_env": self.var, "public": self.public})
    }
}

fn message(h: &str) -> Vec<u8> {
    format!("{DOMAIN}:{h}").into_bytes()
}

/// A public key as the person verifying holds it: 64 hex characters.
pub fn public_key(text: &str) -> Result<Vec<u8>, String> {
    unhex(text.trim())
        .filter(|k| k.len() == 32)
        .ok_or("a public key is 64 hex characters".to_string())
}

/// A line of text as the chain sees it: its body (what is hashed), its hash,
/// and its signature if it has one.
struct Parts<'a> {
    body: String,
    h: &'a str,
    sig: Option<&'a str>,
}

/// Splits `{...,"h":"<64 hex>"}` or `{...,"h":"<64 hex>","sig":"<128 hex>"}`.
/// What is left of the line with `h` and `sig` taken out is the body, the
/// text that was hashed: byte for byte what the writer had.
fn split(line: &str) -> Option<Parts<'_>> {
    let inner = line.strip_suffix('}')?;
    let (inner, sig) = match inner.rfind(",\"sig\":\"") {
        Some(i) if inner.len() == i + 8 + 128 + 1 && inner.ends_with('"') => {
            (&inner[..i], Some(&inner[i + 8..i + 8 + 128]))
        }
        _ => (inner, None),
    };
    let i = inner.rfind(",\"h\":\"")?;
    if inner.len() != i + 6 + 64 + 1 || !inner.ends_with('"') {
        return None;
    }
    let h = &inner[i + 6..i + 6 + 64];
    if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    if sig.is_some_and(|s| !s.bytes().all(|b| b.is_ascii_hexdigit())) {
        return None;
    }
    Some(Parts {
        body: format!("{}}}", &inner[..i]),
        h,
        sig,
    })
}

/// The hash a line carries, if it carries one.
pub fn hash_of(line: &str) -> Option<String> {
    split(line).map(|p| p.h.to_string())
}

/// Writes a line: the event (an object, without `h`, `sig`), following
/// `prev`. Gives the text to append and the hash the next line follows.
/// `ev` has `prev`, `h` and `sig` set on return, as a reader would see it.
pub fn seal(ev: &mut Value, prev: &str, signer: Option<&Signer>) -> (String, String) {
    ev["prev"] = json!(prev);
    let body = ev.to_string();
    let h = sha(&[body.as_bytes()]);
    let mut line = body[..body.len() - 1].to_string();
    line.push_str(&format!(",\"h\":\"{h}\""));
    ev["h"] = json!(h);
    if let Some(s) = signer {
        let sig = s.sign(&h);
        line.push_str(&format!(",\"sig\":\"{sig}\""));
        ev["sig"] = json!(sig);
    }
    line.push('}');
    (line, h)
}

/// A journal's text written again, every line chained from the first, as one
/// that is changed on purpose (a fork, a redaction) must be. Lines that are
/// not events are left out. The hash the new chain ends on comes with it.
pub fn reseal(text: &str, signer: Option<&Signer>) -> (String, Option<String>) {
    let mut out = String::new();
    let mut prev: Option<String> = None;
    for line in text.lines() {
        let Ok(mut ev) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if !ev.is_object() || !ev["kind"].is_string() {
            continue;
        }
        if let Some(o) = ev.as_object_mut() {
            for k in ["prev", "h", "sig"] {
                o.remove(k);
            }
        }
        let before = prev
            .take()
            .unwrap_or_else(|| genesis(ev["plan"].as_str().unwrap_or("")));
        let (text, h) = seal(&mut ev, &before, signer);
        out.push_str(&text);
        out.push('\n');
        prev = Some(h);
    }
    (out, prev)
}

// ---- the head, kept apart from the journal ----

/// Where the head of a journal is kept: `.heads/<file>.head` in its folder.
pub fn head_file(journal: &std::path::Path) -> std::path::PathBuf {
    let name = journal
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    journal
        .parent()
        .unwrap_or(std::path::Path::new("."))
        .join(".heads")
        .join(format!("{name}.head"))
}

fn head_message(name: &str, h: &str) -> Vec<u8> {
    format!("{DOMAIN}:head:{name}:{h}").into_bytes()
}

/// Keeps the hash a journal ends on, beside it, signed with its key where
/// it is signed: what shows the journal cut back behind it later, which its
/// chain alone cannot. Written whole or not at all.
pub fn keep_head(journal: &str, h: &str, signer: Option<&Signer>) -> Result<(), String> {
    let path = std::path::Path::new(journal);
    let file = head_file(path);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut v = json!({"head": h, "kept": crate::inbox::now_ms()});
    if let Some(s) = signer {
        v["sig"] = json!(hex(s.pair.sign(&head_message(&name, h)).as_ref()));
        v["public"] = json!(s.public);
    }
    if let Some(dir) = file.parent() {
        crate::private::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let tmp = file.with_extension(format!("head.{}", std::process::id()));
    // Lost with the power, it is an older one, or none: the lines it stands
    // for are on the disk.
    crate::private::note(&tmp, v.to_string()).map_err(|e| format!("{}: {e}", tmp.display()))?;
    crate::durable::moved(&tmp, &file).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{}: {e}", file.display())
    })
}

/// What a head said to belong to a journal finds in it.
#[derive(Debug, Clone)]
pub struct HeadCheck {
    pub head: String,
    /// `kept` by the engine beside the journal, or `given` by the auditor.
    pub from: &'static str,
    /// Lines written after the line it names; `None`: no line has it.
    pub after: Option<usize>,
    /// The kept head's signature: checked and good, checked and bad, or
    /// not checked (none, or no key to check it against).
    pub sig: Option<bool>,
}

impl HeadCheck {
    /// The journal no longer reaches the head, or the head was not the
    /// engine's.
    pub fn fails(&self) -> bool {
        self.after.is_none() || self.sig == Some(false)
    }

    pub fn json(&self) -> Value {
        json!({"head": self.head, "from": self.from, "found": self.after.is_some(),
            "after": self.after, "signature": self.sig})
    }

    pub fn said(&self) -> String {
        let whose = if self.from == "kept" {
            "the head the engine kept beside it"
        } else {
            "the head given"
        };
        let short = &self.head[..12.min(self.head.len())];
        match (self.after, self.sig) {
            (_, Some(false)) => format!(
                "head: NOT THE ENGINE'S: {whose} ({short}) is not signed by the journal's key: it was written by someone else"
            ),
            (None, _) => format!(
                "head: CUT SHORT: no line of the journal has {whose} ({short}): lines were taken from its end, or it was written again"
            ),
            (Some(0), _) => format!("head: {whose} ({short}) is its last line"),
            (Some(n), _) => format!(
                "head: {whose} ({short}) is in it, and {n} line(s) were written after it"
            ),
        }
    }
}

/// Holds a journal's text to a head: one the engine kept beside the file
/// (`journal`), or one written down elsewhere and given (`given`). `key`
/// checks a kept head's signature.
pub fn check_head(
    text: &str,
    journal: &str,
    given: Option<&str>,
    key: Option<&[u8]>,
) -> Option<HeadCheck> {
    let path = std::path::Path::new(journal);
    let (head, from, sig) = match given {
        Some(h) => (h.trim().to_lowercase(), "given", None),
        None => {
            let kept: Value =
                serde_json::from_str(&std::fs::read_to_string(head_file(path)).ok()?).ok()?;
            let head = kept["head"].as_str()?.to_string();
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let sig = match (kept["sig"].as_str().and_then(unhex), key) {
                (Some(s), Some(k)) => Some(
                    UnparsedPublicKey::new(&ED25519, k)
                        .verify(&head_message(&name, &head), &s)
                        .is_ok(),
                ),
                // A journal that is signed and a kept head that is not.
                (None, Some(_)) if text.lines().take(1).any(|l| l.contains("\"sig\":\"")) => {
                    Some(false)
                }
                _ => None,
            };
            (head, "kept", sig)
        }
    };
    let hashes: Vec<String> = text.lines().filter_map(hash_of).collect();
    // A journal with no chain has no head to hold it to: that it is
    // unchained is said, and `--verify` fails it, on its own.
    if hashes.is_empty() && from == "kept" {
        return None;
    }
    let after = hashes
        .iter()
        .position(|h| *h == head)
        .map(|i| hashes.len() - 1 - i);
    Some(HeadCheck {
        head,
        from,
        after,
        sig,
    })
}

/// The hash the last chained line of a text carries.
pub fn last_hash(text: &str) -> Option<String> {
    text.lines().rev().find_map(hash_of)
}

/// The key a journal's text says it is signed with, read from its variable.
/// `Ok(None)` for a journal that is not signed.
pub fn signer_of(text: &str) -> Result<Option<Signer>, String> {
    let first = text.lines().find_map(|l| {
        serde_json::from_str::<Value>(l)
            .ok()
            .filter(|e| e["kind"].is_string())
    });
    let Some(var) = first.and_then(|e| e["data"]["signing"]["key_env"].as_str().map(String::from))
    else {
        return Ok(None);
    };
    crate::redact::register([var.clone()]);
    Signer::from_env(&var)
        .map(Some)
        .map_err(|e| format!("this journal is signed: {e}"))
}

/// A journal changed on purpose (the personal data a policy says to take out
/// of it): the new text, chained again from its first line. The first line
/// says it was done, by what, and the hash the journal had ended on before
/// (`resealed` in its data, covered by the chain as all of it is): whoever
/// kept that hash, or an older copy, can see what happened and why the chain
/// is not the one they had. A journal with no chain is left as it is written.
pub fn resealed(old: &str, new: &str, by: &str, detail: Value) -> Result<String, String> {
    let Some(was) = last_hash(old) else {
        return Ok(new.to_string());
    };
    let signer = signer_of(old)?;
    let events = new
        .lines()
        .filter(|l| {
            serde_json::from_str::<Value>(l).is_ok_and(|e| e.is_object() && e["kind"].is_string())
        })
        .count();
    let mut said = false;
    let mut text = String::new();
    for line in new.lines() {
        let first = (!said)
            .then(|| serde_json::from_str::<Value>(line).ok())
            .flatten()
            .filter(|e| e.is_object() && e["kind"].is_string());
        match first {
            Some(mut e) => {
                said = true;
                let at = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                if !e["data"].is_object() {
                    e["data"] = json!({});
                }
                if !e["data"]["resealed"].is_array() {
                    e["data"]["resealed"] = json!([]);
                }
                if let Some(list) = e["data"]["resealed"].as_array_mut() {
                    list.push(json!({
                        "at": at, "by": by, "detail": detail,
                        "was": {"head": was, "lines": events},
                    }));
                }
                text.push_str(&e.to_string());
            }
            None => text.push_str(line),
        }
        text.push('\n');
    }
    Ok(reseal(&text, signer.as_ref()).0)
}

/// What a read of the chain found.
#[derive(Debug, Clone, Default)]
pub struct Verified {
    /// Lines that are events.
    pub lines: usize,
    /// Of those, with a hash.
    pub chained: usize,
    /// Events before the first hashed one: written before journals were chained.
    pub unchained: usize,
    /// Lines that are not events: what a crash cut.
    pub unread: usize,
    /// Lines carrying a signature, and how many were checked against a key.
    pub signed: usize,
    pub checked: usize,
    /// The program's policy says journals are signed.
    pub required: bool,
    /// The hash of the last chained line.
    pub head: Option<String>,
    /// How the journal says it is signed: (variable, public key).
    pub declared: Option<(String, String)>,
    /// The public key signatures were checked against, as hex.
    pub key: Option<String>,
    /// The first line that does not hold: (line of the file, event number
    /// from 1, what it says, why).
    pub broken: Option<Broken>,
    /// What the read has to say that is not a break.
    pub notes: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Broken {
    pub line: usize,
    pub event: usize,
    pub what: String,
    pub why: String,
}

impl Verified {
    /// `unchained`: nothing in it is hashed, it is from before chaining.
    pub fn unchained_whole(&self) -> bool {
        self.chained == 0 && self.unchained > 0
    }
    /// Whether every line is chained and none is broken.
    pub fn intact(&self) -> bool {
        self.broken.is_none() && self.chained > 0
    }
    /// A journal that says it is signed, or has a line that is.
    pub fn signed_journal(&self) -> bool {
        self.declared.is_some() || self.signed > 0 || self.required
    }
    /// Every line of it was checked against a key.
    pub fn signatures_checked(&self) -> bool {
        self.key.is_some() && self.chained > 0 && self.checked == self.chained
    }

    pub fn json(&self) -> Value {
        let status = if let Some(b) = &self.broken {
            json!({"status": "broken", "line": b.line, "event": b.event, "what": b.what, "why": b.why})
        } else if self.unchained_whole() {
            json!({"status": "unchained"})
        } else if self.chained == 0 {
            json!({"status": "empty"})
        } else {
            json!({"status": "intact"})
        };
        let mut v = status;
        v["lines"] = json!(self.lines);
        v["chained"] = json!(self.chained);
        v["unchained"] = json!(self.unchained);
        v["unread"] = json!(self.unread);
        v["head"] = json!(self.head);
        v["signed"] = json!(self.signed);
        v["signatures_checked"] = json!(self.checked);
        v["declared_key"] = json!(self
            .declared
            .as_ref()
            .map(|d| json!({"var": d.0, "public": d.1})));
        v["key"] = json!(self.key);
        v["notes"] = json!(self.notes);
        v
    }

    /// The lines `leash audit` prints.
    pub fn said(&self) -> Vec<String> {
        let mut out = vec![];
        if let Some(b) = &self.broken {
            out.push(format!(
                "chain: BROKEN at line {} (event {}, {}): {}",
                b.line, b.event, b.what, b.why
            ));
            if b.line > 1 {
                out.push(format!(
                    "  the {} event(s) before it hold; nothing from it on can be trusted",
                    b.event.saturating_sub(1)
                ));
            }
        } else if self.unchained_whole() {
            out.push(format!(
                "chain: unchained: {} line(s) written before journals were chained; they are read as they are, and nothing in them can be checked",
                self.unchained
            ));
        } else if self.chained == 0 {
            out.push("chain: nothing written yet".to_string());
        } else {
            let from = if self.unchained > 0 {
                format!(
                    ", from line {} (the {} before it were written before journals were chained)",
                    self.unchained + 1,
                    self.unchained
                )
            } else {
                String::new()
            };
            out.push(format!(
                "chain: intact, {} line(s) chained{from}; head {}",
                self.chained,
                self.head.as_deref().unwrap_or("")
            ));
        }
        if self.unread > 0 {
            out.push(format!(
                "  {} line(s) are not events (a crash cut them); they are not part of the chain",
                self.unread
            ));
        }
        if self.signed > 0 || self.declared.is_some() || self.required {
            match (&self.key, self.declared.as_ref()) {
                (Some(k), _) if self.checked == self.signed && self.signed > 0 => out.push(format!(
                    "signatures: {} of {} verified (ed25519, key {k})",
                    self.checked, self.chained
                )),
                (Some(k), _) => out.push(format!(
                    "signatures: {} of {} chained line(s) signed, {} verified against key {k}",
                    self.signed, self.chained, self.checked
                )),
                (None, Some(_)) if self.broken.is_some() => {}
                (None, Some((var, public))) => out.push(format!(
                    "signatures: NOT CHECKED: this journal is signed (ed25519, key {public}); set {var} to the key, or give --pubkey {public}"
                )),
                (None, None) => out.push(format!(
                    "signatures: NOT CHECKED: {} line(s) are signed; set the policy's key variable, or give --pubkey",
                    self.signed
                )),
            }
        }
        for n in &self.notes {
            out.push(format!("  {n}"));
        }
        out
    }
}

/// Reads a journal's text against its chain. `key` is the public key signed
/// lines are held to: the one the person verifying trusts.
pub fn verify(text: &str, key: Option<&[u8]>) -> Verified {
    verify_as(text, key, false)
}

/// The same, for a journal that must be signed (the policy of the program it
/// was played on says so): a line with no signature is a break, whatever the
/// first line says of how the journal is signed.
pub fn verify_as(text: &str, key: Option<&[u8]>, required: bool) -> Verified {
    let mut v = Verified {
        key: key.map(hex),
        required,
        ..Default::default()
    };
    let public = key.map(|k| UnparsedPublicKey::new(&ED25519, k.to_vec()));
    let mut legacy = Legacy::default();
    let mut prev: Option<String> = None;
    let mut seen: Vec<String> = vec![];
    let complete = text.rfind('\n').map(|i| i + 1).unwrap_or(0);
    if complete < text.len() {
        v.notes.push(
            "the last line is half written (a crash cut it): it was never recorded, and is not read"
                .to_string(),
        );
    }
    for (line_no, line) in (1..).zip(text[..complete].lines()) {
        if line.trim().is_empty() {
            continue;
        }
        let Some(ev) = serde_json::from_str::<Value>(line)
            .ok()
            .filter(|e| e.is_object() && e["kind"].is_string())
        else {
            v.unread += 1;
            continue;
        };
        v.lines += 1;
        let what = format!(
            "{} {}",
            ev["kind"].as_str().unwrap_or(""),
            ev["addr"].as_str().unwrap_or("")
        )
        .trim()
        .to_string();
        if v.lines == 1 {
            for r in ev["data"]["resealed"].as_array().into_iter().flatten() {
                v.notes.push(format!(
                    "rewritten on purpose ({}): the journal ended on {} before",
                    r["by"].as_str().unwrap_or(""),
                    r["was"]["head"].as_str().unwrap_or("?")
                ));
            }
            if let Some(s) = ev["data"]["signing"].as_object() {
                v.declared = Some((
                    s.get("key_env")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    s.get("public")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                ));
            }
        }
        let broken = |why: String| Broken {
            line: line_no,
            event: v.lines,
            what: what.clone(),
            why,
        };
        let Some(p) = split(line) else {
            if prev.is_some() {
                v.broken = Some(broken(
                    "it has no hash, after lines that have: it was not written by the engine, or its hash was cut off".into(),
                ));
                return v;
            }
            v.unchained += 1;
            legacy.add(line);
            continue;
        };
        let expect = match &prev {
            Some(p) => p.clone(),
            None => legacy.seed(ev["plan"].as_str().unwrap_or("")),
        };
        let own = sha(&[p.body.as_bytes()]);
        if own != p.h {
            v.broken = Some(broken(
                "its hash does not match what it says: the line was edited".into(),
            ));
            return v;
        }
        let said = serde_json::from_str::<Value>(&p.body)
            .ok()
            .and_then(|b| b["prev"].as_str().map(String::from))
            .unwrap_or_default();
        if said != expect {
            let why = if prev.is_none() && v.unchained == 0 {
                "the first line does not start from this plan: it was taken from another journal or changed"
            } else if seen.contains(&said) {
                "it follows a line that is not the one before it: lines were put in another order or repeated"
            } else {
                "it does not follow the line before it: a line was removed, inserted or changed there"
            };
            v.broken = Some(broken(why.into()));
            return v;
        }
        v.chained += 1;
        match (p.sig, &public) {
            (Some(sig), Some(pk)) => {
                v.signed += 1;
                let ok = unhex(sig).is_some_and(|s| pk.verify(&message(p.h), &s).is_ok());
                if !ok {
                    v.broken = Some(broken(
                        "its signature does not verify against the key: the line was not signed by it, or was changed".into(),
                    ));
                    return v;
                }
                v.checked += 1;
            }
            (Some(_), None) => v.signed += 1,
            (None, _) => {
                // A journal that says it is signed has every line signed;
                // one checked against a key too.
                if v.declared.is_some() || public.is_some() || required {
                    v.broken = Some(broken(
                        "it is not signed, in a journal that is: it was not written with the key"
                            .into(),
                    ));
                    return v;
                }
            }
        }
        seen.push(p.h.to_string());
        prev = Some(p.h.to_string());
        v.head = prev.clone();
    }
    v
}

/// The same for a journal on disk.
pub fn verify_file(path: &str, key: Option<&[u8]>) -> Result<Verified, String> {
    let text = crate::journal::text(path).map_err(|e| format!("{path}: {e}"))?;
    Ok(verify(&text, key))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn journal(n: usize, signer: Option<&Signer>) -> String {
        let mut out = String::new();
        let mut prev = genesis("plan");
        for i in 0..n {
            let mut ev = json!({"ts": i, "plan": "plan", "addr": "1", "path": "main",
                "kind": "said", "k": format!("1|said|0|{i}"), "data": {"text": format!("line {i}")}});
            let (line, h) = seal(&mut ev, &prev, signer);
            out.push_str(&line);
            out.push('\n');
            prev = h;
        }
        out
    }

    #[test]
    fn an_intact_chain_verifies() {
        let v = verify(&journal(5, None), None);
        assert!(v.intact(), "{:?}", v.broken);
        assert_eq!(v.chained, 5);
    }

    #[test]
    fn an_edit_is_found_at_its_line() {
        let text = journal(5, None).replace("line 2", "line X");
        let v = verify(&text, None);
        assert_eq!(v.broken.unwrap().line, 3);
    }

    #[test]
    fn a_removed_line_is_found() {
        let text: Vec<&str> = journal(5, None).leak().lines().collect();
        let cut = [text[0], text[1], text[3], text[4]].join("\n") + "\n";
        assert_eq!(verify(&cut, None).broken.unwrap().line, 3);
    }

    #[test]
    fn legacy_lines_are_said_to_be_unchained() {
        let v = verify("{\"kind\":\"said\",\"plan\":\"p\",\"data\":{}}\n", None);
        assert!(v.unchained_whole());
    }
}
