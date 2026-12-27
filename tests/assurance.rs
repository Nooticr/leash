//! Assurance: a journal that shows when it was edited (chained, optionally
//! signed), a policy put to the journals of runs that already happened, and a
//! judge that scores a share of the runs that finished.

use leash::board::FileBoard;
use leash::chain;
use leash::host::{open_spec, Call, Host, ToolSpec, Turn, TurnRequest};
use leash::journal::Journal;
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

// ------------------------------------------------------------------ the program

fn program(policy: &str) -> String {
    format!(
        r#"
use roles {{ owner, clerk }}
use context {{ open }}

agent referee {{ provider: http url: "http://agent.invalid" }}

api shop {{
  url: "http://shop.invalid"
  tool refund(order: Text, cents: Int) -> Text  once post "/orders/{{order}}/refund"  "Refund an order, in cents."
}}

policy {{
{policy}
}}

workflow main(cents: Int) -> Text {{
  access {{ run: [owner, clerk]  decide: [owner] }}
  call refund(order: "A-1", cents: cents) -> done: Text
  return done
}}

workflow three(a: Int, b: Int, c: Int) -> Text {{
  access {{ run: [owner]  decide: [owner] }}
  call refund(order: "A-1", cents: a) -> x: Text
  call refund(order: "A-2", cents: b) -> y: Text
  call refund(order: "A-3", cents: c) -> z: Text
  return z
}}

workflow greet(name: Text) -> Text {{
  access {{ run: [owner] }}
  return "hello {{name}}"
}}
"#
    )
}

const RULES: &str = r#"
  rule refunds for shop.refund {
    auto       when cents <= 2000
    notify     when cents <= 10000
    ask owner  when cents <= 50000
    never      otherwise
    owner may change it up to auto when cents <= 20000
  }
"#;

/// A shop that answers "ok" and counts what reached it. It has no model.
#[derive(Clone, Default)]
struct Shop {
    sent: Arc<Mutex<Vec<Value>>>,
}

impl Host for Shop {
    fn turn(&mut self, _: &TurnRequest) -> Result<Turn, String> {
        Err("no model in this test".into())
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, full: &str, args: &Value) -> Result<Value, String> {
        self.sent
            .lock()
            .unwrap()
            .push(json!({"tool": full, "args": args}));
        Ok(json!("ok"))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

struct Place {
    dir: std::path::PathBuf,
    n: std::sync::atomic::AtomicUsize,
}

fn place(name: &str) -> Place {
    let dir = std::env::temp_dir().join(format!("leash-assurance-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("prog")).unwrap();
    std::fs::create_dir_all(dir.join("runs")).unwrap();
    Place {
        dir,
        n: Default::default(),
    }
}

impl Place {
    fn runs(&self) -> String {
        self.dir.join("runs").to_string_lossy().to_string()
    }
    fn prog(&self) -> String {
        self.dir.join("prog").to_string_lossy().to_string()
    }
    fn board(&self) -> FileBoard {
        FileBoard(self.dir.join("runs").join("board.json"))
    }
    fn journal(&self) -> String {
        let n = self.n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        self.dir
            .join("runs")
            .join(format!("r{n}.jsonl"))
            .to_string_lossy()
            .to_string()
    }
    fn write(&self, src: &str) -> Program {
        std::fs::write(self.dir.join("prog").join("main.leash"), src).unwrap();
        Program::load(&self.prog()).unwrap_or_else(|e| panic!("refused:\n{}", e.join("\n")))
    }
    fn play(&self, p: &Program, j: &str, wf: &str, inputs: Value, context: Value) -> Outcome {
        Engine::new(p, Shop::default())
            .journal(j)
            .board(self.board())
            .run(Some(wf), &inputs, &context, "owner")
            .unwrap_or_else(|e| panic!("{e}"))
            .outcome
    }
    fn refund(&self, p: &Program, cents: i64) -> String {
        let j = self.journal();
        self.play(
            p,
            &j,
            "main",
            json!({"cents": cents}),
            json!({"open": true}),
        );
        j
    }
}

fn leash(args: &[&str]) -> (i32, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .env_remove("LEASH_TOKEN")
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr),
    )
}

fn lines(j: &str) -> Vec<String> {
    std::fs::read_to_string(j)
        .unwrap()
        .lines()
        .map(String::from)
        .collect()
}

fn write_lines(j: &str, lines: &[String]) {
    std::fs::write(j, lines.join("\n") + "\n").unwrap();
}

fn events(j: &str) -> Vec<Value> {
    lines(j)
        .iter()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn verified(j: &str) -> chain::Verified {
    chain::verify_file(j, None).unwrap()
}

// ------------------------------------------------------------------ the chain

#[test]
fn every_line_of_a_run_is_chained_to_the_one_before_and_to_the_plan() {
    let at = place("chain");
    let p = at.write(&program(""));
    let j = at.refund(&p, 1500);
    let evs = events(&j);
    assert!(evs.len() >= 4);
    // The first line follows the plan's fingerprint; each next follows the
    // hash of the one before it.
    assert_eq!(evs[0]["prev"], chain::genesis(&p.plan));
    for w in evs.windows(2) {
        assert_eq!(w[1]["prev"], w[0]["h"]);
    }
    let v = verified(&j);
    assert!(v.intact(), "{:?}", v.broken);
    assert_eq!(v.chained, evs.len());
    assert_eq!(v.head.as_deref(), evs.last().unwrap()["h"].as_str());
    assert_eq!(v.unchained, 0);
    // A run played again from its journal adds nothing and breaks nothing.
    at.play(
        &p,
        &j,
        "main",
        json!({"cents": 1500}),
        json!({"open": true}),
    );
    assert!(verified(&j).intact());
}

#[test]
fn an_edited_removed_or_added_line_is_found_at_its_line() {
    let at = place("tamper");
    let p = at.write(&program(""));
    let j = at.refund(&p, 1500);
    let original = lines(&j);
    let n = original.len();
    assert!(n >= 5);

    // An edit: the arguments of a call changed after the fact.
    let mut edited = original.clone();
    let at_call = edited
        .iter()
        .position(|l| l.contains("\"kind\":\"tool.called\""))
        .unwrap();
    edited[at_call] = edited[at_call].replace("1500", "15");
    write_lines(&j, &edited);
    let b = verified(&j).broken.expect("an edit is found");
    assert_eq!(b.line, at_call + 1);
    assert!(b.why.contains("edited"), "{}", b.why);

    // A line removed.
    let mut cut = original.clone();
    cut.remove(2);
    write_lines(&j, &cut);
    let b = verified(&j).broken.expect("a removal is found");
    assert_eq!(b.line, 3);
    assert!(b.why.contains("does not follow"), "{}", b.why);

    // Two lines swapped.
    let mut swapped = original.clone();
    swapped.swap(2, 3);
    write_lines(&j, &swapped);
    assert_eq!(verified(&j).broken.unwrap().line, 3);

    // A line with no hash among lines that have one, and a forged line
    // with a hash of its own that follows nothing.
    let mut added = original.clone();
    added.insert(
        3,
        r#"{"ts":1,"plan":"x","addr":"1","path":"main","kind":"said","k":"k","data":{"text":"hi"}}"#
            .into(),
    );
    write_lines(&j, &added);
    let b = verified(&j).broken.unwrap();
    assert_eq!(b.line, 4);
    assert!(b.why.contains("no hash"), "{}", b.why);

    // The same, from the command line: the first line that does not hold,
    // and a failing exit under --verify only.
    write_lines(&j, &edited);
    let (code, out) = leash(&["audit", &at.prog(), &j, "--verify"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains(&format!("chain: BROKEN at line {}", at_call + 1)),
        "{out}"
    );
    let (_, plain) = leash(&["audit", &at.prog(), &j]);
    assert!(plain.contains("chain: BROKEN"), "{plain}");
    write_lines(&j, &original);
    let (code, out) = leash(&["audit", &at.prog(), &j, "--verify"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("chain: intact"), "{out}");
    // `--verify` is a switch: it does not swallow the word after it.
    let (code, out) = leash(&["audit", "--verify", &at.prog(), &j]);
    assert_eq!(code, 0, "{out}");
    let (code, out) = leash(&["audit", &at.prog(), &j, "--verify", "--format", "json"]);
    assert_eq!(code, 0, "{out}");
    let doc: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(doc["chain"]["status"], "intact");
    assert_eq!(doc["chain"]["chained"], n);
}

#[test]
fn a_journal_cut_short_at_its_end_is_told_by_the_head_kept_beside_it() {
    let at = place("cut");
    let p = at.write(&program(""));
    let j = at.refund(&p, 1500);
    let original = lines(&j);
    let n = original.len();
    let head_file = chain::head_file(std::path::Path::new(&j));
    let kept: Value = serde_json::from_str(&std::fs::read_to_string(&head_file).unwrap()).unwrap();
    assert_eq!(kept["head"], events(&j).last().unwrap()["h"], "{kept}");
    let (code, out) = leash(&["audit", &at.prog(), &j, "--verify"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("is its last line"), "{out}");

    // Its last two lines taken away: the chain holds, the head does not.
    write_lines(&j, &original[..n - 2]);
    assert!(verified(&j).intact(), "a chain alone cannot tell");
    let (code, out) = leash(&["audit", &at.prog(), &j]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("head: CUT SHORT"), "{out}");
    let (_, out) = leash(&["audit", &at.prog(), &j, "--format", "json"]);
    let doc: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(doc["head"]["found"], false, "{doc}");

    // A head written down elsewhere is given; the journal may go on past it.
    write_lines(&j, &original);
    let earlier = chain::hash_of(&original[n - 3]).unwrap();
    let (code, out) = leash(&["audit", &at.prog(), &j, "--head", &earlier]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("2 line(s) were written after it"), "{out}");
    let (code, out) = leash(&["audit", &at.prog(), &j, "--head", &"ab".repeat(32)]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("CUT SHORT") && out.contains("the head given"),
        "{out}"
    );

    // Deleted on purpose by the retention rules, its head goes with it.
    std::fs::remove_file(&head_file).unwrap();
    let (code, out) = leash(&["audit", &at.prog(), &j, "--verify"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("none kept beside it"), "{out}");
}

#[test]
fn a_signed_journal_keeps_a_signed_head_nobody_else_can_move_back() {
    let var = "LEASH_ASSURANCE_KEY_HEAD";
    let at = place("signed-head");
    let p = at.write(&program(&format!("  sign journals with {var}")));
    std::env::set_var(var, "22".repeat(32));
    let j = at.refund(&p, 1500);
    let original = lines(&j);
    let n = original.len();
    let (code, out) = leash(&["audit", &at.prog(), &j, "--verify"]);
    assert_eq!(code, 0, "{out}");
    // Cut back, and the head file moved back with it by someone without the
    // key: the head names a line the journal has, and is not the engine's.
    write_lines(&j, &original[..n - 2]);
    let head_file = chain::head_file(std::path::Path::new(&j));
    let mut kept: Value =
        serde_json::from_str(&std::fs::read_to_string(&head_file).unwrap()).unwrap();
    kept["head"] = json!(chain::hash_of(&original[n - 3]).unwrap());
    std::fs::write(&head_file, kept.to_string()).unwrap();
    let (code, out) = leash(&["audit", &at.prog(), &j]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("NOT THE ENGINE'S"), "{out}");
    // And one with no signature at all, beside a signed journal.
    kept.as_object_mut().unwrap().remove("sig");
    std::fs::write(&head_file, kept.to_string()).unwrap();
    let (code, out) = leash(&["audit", &at.prog(), &j]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("NOT THE ENGINE'S"), "{out}");
    std::env::remove_var(var);
}

#[test]
fn a_line_added_by_another_process_while_the_run_is_open_keeps_the_chain() {
    let at = place("writers");
    let p = at.write(&program(""));
    let j = at.journal();
    // Two writers on one file, as a player and an answer are: each chains to
    // what the file really ends on, not to what it wrote last itself.
    let mut a = Journal::open(Some(&j), &p.plan, false).unwrap();
    let mut b = Journal::open(Some(&j), &p.plan, false).unwrap();
    for i in 0..6u32 {
        let w = if i % 2 == 0 { &mut a } else { &mut b };
        w.emit("1", "main", "said", i, json!({"text": format!("line {i}")}));
    }
    let v = verified(&j);
    assert!(v.intact(), "{:?}", v.broken);
    assert_eq!(v.chained, 6);
}

#[test]
fn an_answer_added_to_a_waiting_run_is_chained() {
    let at = place("answer");
    let p = at.write(&program(RULES));
    let j = at.journal();
    // 30000 cents is a call a person of the role `owner` must say yes to.
    let out = at.play(
        &p,
        &j,
        "main",
        json!({"cents": 30000}),
        json!({"open": true}),
    );
    assert!(matches!(out, Outcome::Waiting), "{out:?}");
    let ask = leash::pending(&j).unwrap();
    let id = ask[0]["data"]["id"].as_str().unwrap().to_string();
    leash::answer(&j, &id, "approve", None, "owner").unwrap();
    assert!(verified(&j).intact());
    let out = at.play(
        &p,
        &j,
        "main",
        json!({"cents": 30000}),
        json!({"open": true}),
    );
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    let v = verified(&j);
    assert!(v.intact(), "{:?}", v.broken);
    let a = p.audit(&j).unwrap();
    assert!(a.problems.is_empty(), "{:?}", a.problems);
}

#[test]
fn a_line_cut_by_a_crash_does_not_break_the_chain() {
    let at = place("crash");
    let p = at.write(&program(RULES));
    let j = at.journal();
    let out = at.play(
        &p,
        &j,
        "main",
        json!({"cents": 30000}),
        json!({"open": true}),
    );
    assert!(matches!(out, Outcome::Waiting));
    let whole = std::fs::read_to_string(&j).unwrap();

    // A process killed in the middle of a line: half of one, no newline.
    let half = &lines(&j).last().unwrap().clone()[..60];
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(&j).unwrap();
        f.write_all(half.as_bytes()).unwrap();
    }
    let v = verified(&j);
    assert!(v.intact(), "the half line is not read: {:?}", v.broken);
    assert!(
        v.notes.iter().any(|n| n.contains("half written")),
        "{:?}",
        v.notes
    );

    // An answer comes in before anyone plays the run again: it starts on a
    // line of its own, after the half one, and is chained to the last whole line.
    let id = leash::pending(&j).unwrap()[0]["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    leash::answer(&j, &id, "approve", None, "owner").unwrap();
    let v = verified(&j);
    assert!(v.intact(), "{:?}", v.broken);
    assert_eq!(
        v.unread, 1,
        "the half line is counted, and is not part of the chain"
    );

    // Played again, the run goes on and ends; the chain holds all along.
    let out = at.play(
        &p,
        &j,
        "main",
        json!({"cents": 30000}),
        json!({"open": true}),
    );
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert!(verified(&j).intact());

    // The other way: the half line is cut off when the run is played again.
    let j2 = at.journal();
    std::fs::write(&j2, &whole).unwrap();
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(&j2).unwrap();
        f.write_all(half.as_bytes()).unwrap();
    }
    leash::answer(&j2, &id, "approve", None, "owner").ok();
    let j3 = at.journal();
    std::fs::write(&j3, &whole).unwrap();
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(&j3).unwrap();
        f.write_all(half.as_bytes()).unwrap();
    }
    // `play` takes the file and cuts what a crash left: no line of it stays.
    let jr = Journal::play(Some(&j3), &p.plan, false).unwrap();
    drop(jr);
    assert_eq!(std::fs::read_to_string(&j3).unwrap(), whole);
}

#[test]
fn a_journal_from_before_chaining_is_read_audited_and_said_to_be_unchained() {
    let at = place("legacy");
    let p = at.write(&program(RULES));
    let j = at.journal();
    at.play(
        &p,
        &j,
        "main",
        json!({"cents": 30000}),
        json!({"open": true}),
    );
    // The same journal as an older engine wrote it: no `prev`, no `h`.
    let old: Vec<String> = events(&j)
        .into_iter()
        .map(|mut e| {
            let o = e.as_object_mut().unwrap();
            o.remove("prev");
            o.remove("h");
            e.to_string()
        })
        .collect();
    write_lines(&j, &old);
    let v = verified(&j);
    assert!(v.unchained_whole(), "{v:?}");
    assert!(v.broken.is_none());
    // It audits as ever, and says so.
    let (code, out) = leash(&["audit", &at.prog(), &j]);
    assert_eq!(code, 2, "the run still waits: {out}");
    assert!(out.contains("chain: unchained"), "{out}");
    assert!(out.contains("not played yet"), "{out}");
    // Under --verify there is nothing to hold it to.
    let (code, out) = leash(&["audit", &at.prog(), &j, "--verify"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("unchained"), "{out}");

    // Played on, it is chained from there, over what came before.
    let id = leash::pending(&j).unwrap()[0]["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    leash::answer(&j, &id, "approve", None, "owner").unwrap();
    let out = at.play(
        &p,
        &j,
        "main",
        json!({"cents": 30000}),
        json!({"open": true}),
    );
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    let v = verified(&j);
    assert!(v.intact(), "{:?}", v.broken);
    assert_eq!(v.unchained, old.len());
    assert!(v.chained >= 3);
    // The lines before the chain are covered by its first: edit one, and it shows.
    let mut now = lines(&j);
    now[0] = now[0].replace("30000", "3000");
    write_lines(&j, &now);
    assert!(verified(&j).broken.is_some());
}

#[test]
fn a_signed_journal_shows_a_rewrite_that_a_chain_alone_cannot() {
    let var = "LEASH_ASSURANCE_KEY_SIGNED";
    let at = place("signed");
    let src = program(&format!("  sign journals with {var}"));
    let p = at.write(&src);

    // No key, no run: nothing is written unsigned.
    std::env::remove_var(var);
    let j = at.journal();
    let err = Engine::new(&p, Shop::default())
        .journal(&j)
        .run(
            Some("main"),
            &json!({"cents": 1}),
            &json!({"open": true}),
            "owner",
        )
        .expect_err("refused");
    assert!(err.contains(var), "{err}");
    let err = p
        .missing_keys()
        .expect("named as a key the machine must hold");
    assert!(err.contains(var), "{err}");
    std::env::set_var(var, "11".repeat(32));
    let public = chain::Signer::from_env(var).unwrap().public;

    let j = at.journal();
    at.play(
        &p,
        &j,
        "main",
        json!({"cents": 1500}),
        json!({"open": true}),
    );
    let first = events(&j)[0].clone();
    assert_eq!(first["data"]["signing"]["key_env"], var);
    assert_eq!(first["data"]["signing"]["public"], public);
    let key = chain::public_key(&public).unwrap();
    let v = chain::verify_file(&j, Some(&key)).unwrap();
    assert!(v.intact(), "{:?}", v.broken);
    assert!(v.signatures_checked());
    assert_eq!(v.checked, v.chained);
    // The key never reaches a journal.
    assert!(!std::fs::read_to_string(&j)
        .unwrap()
        .contains(&"11".repeat(32)));

    // From the command line: the key in the variable, or the public key given.
    let (code, out) = leash(&["audit", &at.prog(), &j, "--verify"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("verified (ed25519"), "{out}");
    let seen = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["audit", &at.prog(), &j, "--verify"])
        .env_remove(var)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&seen.stdout).to_string();
    assert_eq!(seen.status.code(), Some(1), "{out}");
    assert!(out.contains("NOT CHECKED"), "{out}");
    let seen = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["audit", &at.prog(), &j, "--verify", "--pubkey", &public])
        .env_remove(var)
        .output()
        .unwrap();
    assert_eq!(
        seen.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&seen.stdout)
    );

    // A whole journal rewritten and chained again, by someone with no key,
    // who also takes the line that says it is signed off the first line: the
    // chain holds, and nothing in the file shows the edit. The program says
    // journals are signed, and the key says who signed.
    let evs = lines(&j);
    let text = (evs.join("\n") + "\n").replace("\"cents\":1500", "\"cents\":15");
    let mut first: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    first["data"].as_object_mut().unwrap().remove("signing");
    let text = format!(
        "{first}\n{}",
        text.lines().skip(1).collect::<Vec<_>>().join("\n") + "\n"
    );
    let (forged, _) = chain::reseal(&text, None);
    std::fs::write(&j, &forged).unwrap();
    assert!(
        verified(&j).intact(),
        "a chain alone is no proof against a rewrite"
    );
    let b = chain::verify_file(&j, Some(&key)).unwrap().broken.unwrap();
    assert!(b.why.contains("not signed"), "{}", b.why);
    // Audited under the program, which says journals are signed, the key is
    // not even needed to see it.
    let seen = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["audit", &at.prog(), &j, "--verify"])
        .env_remove(var)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&seen.stdout).to_string();
    assert_eq!(seen.status.code(), Some(1), "{out}");
    assert!(out.contains("not signed"), "{out}");
    // And with a key of their own, the public key tells.
    std::env::set_var(var, "22".repeat(32));
    let other = chain::Signer::from_env(var).unwrap();
    let (forged, _) = chain::reseal(&forged, Some(&other));
    std::fs::write(&j, &forged).unwrap();
    let b = chain::verify_file(&j, Some(&key)).unwrap().broken.unwrap();
    assert_eq!(b.line, 1);
    assert!(b.why.contains("signature"), "{}", b.why);

    // A waiting run's answer is signed too, and refused where the key is not held.
    std::env::set_var(var, "11".repeat(32));
    let src = program(&format!("  sign journals with {var}\n{RULES}"));
    let p = at.write(&src);
    let j = at.journal();
    let out = at.play(
        &p,
        &j,
        "main",
        json!({"cents": 30000}),
        json!({"open": true}),
    );
    assert!(matches!(out, Outcome::Waiting));
    let id = leash::pending(&j).unwrap()[0]["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    std::env::set_var(var, "33".repeat(32));
    let err = leash::answer(&j, &id, "approve", None, "owner").unwrap_err();
    assert!(err.contains("another key"), "{err}");
    std::env::remove_var(var);
    let err = leash::answer(&j, &id, "approve", None, "owner").unwrap_err();
    assert!(err.contains(var), "{err}");
    std::env::set_var(var, "11".repeat(32));
    leash::answer(&j, &id, "approve", None, "owner").unwrap();
    let v = chain::verify_file(&j, Some(&key)).unwrap();
    assert!(v.intact() && v.signatures_checked(), "{:?}", v.broken);
}

#[test]
fn redaction_chains_the_journal_again_and_says_it_did() {
    let at = place("redact");
    let p = at.write(&program(""));
    let j = at.journal();
    let out = at.play(
        &p,
        &j,
        "greet",
        json!({"name": "ana@example.com"}),
        json!({"open": true}),
    );
    assert!(matches!(out, Outcome::Done(_)));
    let before = verified(&j);
    assert!(before.intact());
    let rules = leash::retention::Rules {
        redact: vec![(
            vec![leash::redact::Kind::Emails],
            std::time::Duration::from_secs(60),
        )],
        ..Default::default()
    };
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(3600);
    let r = leash::retention::sweep_at(std::path::Path::new(&at.runs()), &rules, false, later);
    assert_eq!(r.redacted.len(), 1, "{r:?}");
    let text = std::fs::read_to_string(&j).unwrap();
    assert!(!text.contains("ana@example.com"));
    let v = verified(&j);
    assert!(v.intact(), "{:?}", v.broken);
    // The first line says it was done, and what the journal ended on before.
    let first = events(&j)[0].clone();
    let said = &first["data"]["resealed"][0];
    assert_eq!(said["was"]["head"], json!(before.head));
    assert_eq!(said["by"], "redact");
    assert!(
        v.notes.iter().any(|n| n.contains("rewritten on purpose")),
        "{:?}",
        v.notes
    );
    // The run still ends on its own last line.
    assert_eq!(events(&j).pop().unwrap()["kind"], "run.done");
    // A run is audited as before.
    let a = p.audit(&j).unwrap();
    assert!(a.problems.is_empty(), "{:?}", a.problems);
}

#[test]
fn a_fork_is_a_journal_of_its_own_with_a_chain_of_its_own() {
    let at = place("fork");
    let p = at.write(&program(""));
    let j = at.refund(&p, 1500);
    let to = at
        .dir
        .join("runs")
        .join("fork.jsonl")
        .to_string_lossy()
        .to_string();
    let cut = events(&j)
        .iter()
        .position(|e| e["kind"] == "tool.called")
        .unwrap()
        + 1;
    let back = leash::travel::Back {
        at: Some(cut),
        ..Default::default()
    };
    leash::travel::fork(&p.file, &j, &to, &back, "owner").unwrap();
    let v = verified(&to);
    assert!(v.intact(), "{:?}", v.broken);
    let evs = events(&to);
    let forked = evs.last().unwrap();
    assert_eq!(forked["kind"], "run.forked");
    assert_eq!(forked["data"]["head"], events(&j)[cut - 1]["h"]);
    // And it plays on, chained.
    at.play(
        &p,
        &to,
        "main",
        json!({"cents": 1500}),
        json!({"open": true}),
    );
    assert!(verified(&to).intact());
}

// ------------------------------------------------------------ what a policy would do

fn fates(r: &leash::whatif::Report) -> Vec<(String, String)> {
    r.calls()
        .map(|c| {
            (
                c.then.fate.word().to_string(),
                c.now.fate.word().to_string(),
            )
        })
        .collect()
}

#[test]
fn a_stricter_policy_is_put_to_the_runs_that_already_happened() {
    let at = place("whatif");
    // Played under a policy with no rule: every call goes.
    let old = at.write(&program(""));
    let runs: Vec<String> = [1500, 8000, 30000, 70000]
        .iter()
        .map(|c| at.refund(&old, *c))
        .collect();
    let sent_before: Vec<String> = runs
        .iter()
        .map(|j| std::fs::read_to_string(j).unwrap())
        .collect();

    // The policy now proposed: the rule of the refunds.
    let new = at.write(&program(RULES));
    let paths = leash::whatif::journals(&at.runs());
    assert_eq!(paths.len(), 4);
    let r = leash::whatif::check(
        &new.file,
        "new",
        &new.plan,
        &paths,
        &leash::whatif::no_settings(),
        "as the code writes them",
    );
    let f = fates(&r);
    assert_eq!(
        f,
        vec![
            ("let through".to_string(), "let through".to_string()),
            ("let through".to_string(), "notified".to_string()),
            ("let through".to_string(), "asked".to_string()),
            ("let through".to_string(), "refused".to_string()),
        ]
    );
    assert_eq!(r.changed(), 3);
    let refused = r.calls().find(|c| c.now.fate.word() == "refused").unwrap();
    assert!(refused.now.why.contains("refunds"), "{}", refused.now.why);
    assert!(r.text().contains("let through  -> refused"), "{}", r.text());
    // Nothing was written: the journals are as they were.
    for (j, text) in runs.iter().zip(sent_before) {
        assert_eq!(std::fs::read_to_string(j).unwrap(), text);
    }

    // The owner has since set the rule: the board is read and held to the bounds.
    leash::autonomy::set(
        &new.file,
        &at.board(),
        "refunds",
        "auto",
        Some("cents <= 20000"),
        "owner",
        "a good month",
        "test",
    )
    .unwrap();
    let paths = leash::whatif::journals(&at.runs());
    let board = leash::whatif::board_of(&at.runs()).expect("a board beside the journals");
    let r = leash::whatif::check(
        &new.file,
        "new",
        &new.plan,
        &paths,
        &leash::whatif::settings_of(&board),
        "as set",
    );
    let f = fates(&r);
    assert_eq!(f[1].1, "let through", "8000 is now auto: {f:?}");
    assert_eq!(f[2].1, "asked", "30000 is past what was set: {f:?}");
    assert_eq!(
        f[3].1, "refused",
        "and 70000 stays what the code says: {f:?}"
    );
}

#[test]
fn limits_and_gates_are_weighed_in_the_order_the_run_made_its_calls() {
    let at = place("limits");
    let old = at.write(&program(""));
    let j = at.journal();
    at.play(
        &old,
        &j,
        "three",
        json!({"a": 3000, "b": 3000, "c": 3000}),
        json!({"open": false}),
    );
    let other = at.refund(&old, 100);
    // Two calls to the tool a run; and 5000 cents in all.
    let new = at.write(&program(
        "  limit tool_call shop.refund to 2\n  limit total shop.refund.cents to 5000\n  gate tool_call shop.refund { require open }",
    ));
    let r = leash::whatif::check(
        &new.file,
        "new",
        &new.plan,
        &leash::whatif::journals(&at.runs()),
        &leash::whatif::no_settings(),
        "code",
    );
    let by_run: Vec<Vec<(String, String)>> = r
        .runs
        .iter()
        .map(|run| {
            run.calls
                .iter()
                .map(|c| {
                    (
                        c.then.fate.word().to_string(),
                        c.now.fate.word().to_string(),
                    )
                })
                .collect()
        })
        .collect();
    // The gate reads the context the run was given: `open` was false there.
    // The other run had it true, and made one small call.
    assert!(by_run
        .iter()
        .any(|calls| calls.len() == 1 && calls[0].1 == "let through"));
    let three = r.runs.iter().find(|run| run.calls.len() == 3).unwrap();
    assert!(three.calls.iter().all(|c| c.now.fate.word() == "refused"));
    assert!(
        three.calls[0].now.why.contains("gate"),
        "{}",
        three.calls[0].now.why
    );
    let _ = other;

    // The same without the gate: the third call is over the limit of two,
    // and over the 5000 in all, the second.
    let new = at.write(&program(
        "  limit tool_call shop.refund to 2\n  limit total shop.refund.cents to 5000",
    ));
    let r = leash::whatif::check(
        &new.file,
        "new",
        &new.plan,
        &leash::whatif::journals(&at.runs()),
        &leash::whatif::no_settings(),
        "code",
    );
    let three = r.runs.iter().find(|run| run.calls.len() == 3).unwrap();
    let now: Vec<&str> = three.calls.iter().map(|c| c.now.fate.word()).collect();
    assert_eq!(now, vec!["let through", "refused", "refused"], "{three:?}");
    assert!(
        three.calls[1].now.why.contains("5000 in all"),
        "{}",
        three.calls[1].now.why
    );

    // With room for 9000, it is the count that stops the third.
    let new = at.write(&program(
        "  limit tool_call shop.refund to 2\n  limit total shop.refund.cents to 9000",
    ));
    let r = leash::whatif::check(
        &new.file,
        "new",
        &new.plan,
        &leash::whatif::journals(&at.runs()),
        &leash::whatif::no_settings(),
        "code",
    );
    let three = r.runs.iter().find(|run| run.calls.len() == 3).unwrap();
    let now: Vec<&str> = three.calls.iter().map(|c| c.now.fate.word()).collect();
    assert_eq!(now, vec!["let through", "let through", "refused"]);
    assert!(
        three.calls[2].now.why.contains("2 call(s)"),
        "{}",
        three.calls[2].now.why
    );
}

#[test]
fn a_call_a_person_was_asked_about_is_told_apart_from_one_that_went() {
    let at = place("approve");
    let asked = at.write(&program("  approve tool_call shop.refund by owner"));
    let yes = at.journal();
    let no = at.journal();
    for (j, answer) in [(&yes, "approve"), (&no, "reject")] {
        let out = at.play(
            &asked,
            j,
            "main",
            json!({"cents": 1500}),
            json!({"open": true}),
        );
        assert!(matches!(out, Outcome::Waiting));
        let id = leash::pending(j).unwrap()[0]["data"]["id"]
            .as_str()
            .unwrap()
            .to_string();
        leash::answer(j, &id, answer, None, "owner").unwrap();
        at.play(
            &asked,
            j,
            "main",
            json!({"cents": 1500}),
            json!({"open": true}),
        );
    }
    // Nobody is to be asked any more.
    let lenient = at.write(&program(""));
    let r = leash::whatif::check(
        &lenient.file,
        "lenient",
        &lenient.plan,
        &leash::whatif::journals(&at.runs()),
        &leash::whatif::no_settings(),
        "code",
    );
    let f = fates(&r);
    // The one approved went through; the one refused by a person is a call
    // that was never made, and would now simply go.
    assert!(
        f.contains(&("asked".to_string(), "let through".to_string())),
        "{f:?}"
    );
    assert_eq!(r.calls().count(), 2);
    let said = r.text();
    assert!(said.contains("approved"), "{said}");
    assert!(said.contains("reject"), "{said}");
    assert_eq!(r.changed(), 2);
}

#[test]
fn a_limit_on_the_whole_run_says_where_the_run_would_have_stopped() {
    let at = place("turns");
    let p = at.write(&program("  limit turns 2"));
    // A journal written by hand: a run that took four model turns and made
    // a call after each.
    let j = at.journal();
    let mut evs = vec![
        json!({"ts": 1, "plan": p.plan, "addr": "1", "path": "main", "kind": "run.started",
        "k": "1|run.started|0|0", "data": {"workflow": "main", "inputs": {"cents": 1}, "context": {"open": true}, "by": "owner", "id": "x", "board": {}, "notes": {}}}),
    ];
    for i in 0..4 {
        evs.push(
            json!({"ts": 2, "plan": p.plan, "addr": "1.1", "path": "main/pay", "kind": "agent.turn",
            "k": format!("1.1|agent.turn|{i}|0"), "data": {"turn": i, "calls": [], "text": ""}}),
        );
        evs.push(json!({"ts": 3, "plan": p.plan, "addr": "1.1", "path": "main/pay", "kind": "tool.called",
            "k": format!("1.1|tool.called|{i}|0"),
            "data": {"tool": "shop.refund", "args": {"order": "A", "cents": 100 + i}, "key": format!("key{i}aaaaaaaaaa")}}));
    }
    std::fs::write(
        &j,
        evs.iter().map(|e| e.to_string() + "\n").collect::<String>(),
    )
    .unwrap();
    let r = leash::whatif::check(
        &p.file,
        "p",
        &p.plan,
        &[std::path::PathBuf::from(&j)],
        &leash::whatif::no_settings(),
        "code",
    );
    assert_eq!(r.stopped(), 1);
    let run = &r.runs[0];
    let (at_event, why) = run.stopped.clone().unwrap();
    // The third model turn is the first it would not have taken.
    assert_eq!(at_event, 6);
    assert!(why.contains("2 model turn"), "{why}");
    let reached: Vec<bool> = run.calls.iter().map(|c| c.reached).collect();
    assert_eq!(reached, vec![true, true, false, false]);
    assert!(r.text().contains("would have stopped"), "{}", r.text());
}

#[test]
fn leash_policy_check_reads_journals_and_exits_one_when_a_call_would_change() {
    let at = place("policy-cli");
    let old = at.write(&program(""));
    at.refund(&old, 1500);
    at.refund(&old, 90000);
    at.write(&program(RULES));
    let (code, out) = leash(&["policy", "check", &at.prog(), "--against", &at.runs()]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("2 call(s) replayed: 1 the same, 1 changed"),
        "{out}"
    );
    assert!(out.contains("let through  -> refused"), "{out}");
    assert!(
        out.contains("rule `refunds`, arm `otherwise`: never") || out.contains("never"),
        "{out}"
    );
    let (code, out) = leash(&[
        "policy",
        "check",
        &at.prog(),
        "--against",
        &at.runs(),
        "--format",
        "json",
    ]);
    assert_eq!(code, 1, "{out}");
    let doc: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(doc["summary"]["calls"], 2);
    assert_eq!(doc["summary"]["changed"], 1);
    assert_eq!(doc["summary"]["moves"][0]["from"], "let through");
    assert_eq!(doc["summary"]["moves"][0]["to"], "refused");
    assert_eq!(doc["runs"].as_array().unwrap().len(), 2);
    // The policy it was played under changes nothing.
    at.write(&program(""));
    let (code, out) = leash(&["policy", "check", &at.prog(), "--against", &at.runs()]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("no call would be treated differently"),
        "{out}"
    );
    // `--against` is needed.
    let (code, out) = leash(&["policy", "check", &at.prog()]);
    assert_eq!(code, 1);
    assert!(out.contains("--against"), "{out}");
}

// ------------------------------------------------------------------ live scoring

fn live(extra: &str) -> String {
    format!(
        "{}\neval live \"tone\" sample 50% {{\n  workflow greet\n  judge referee\n  score \"polite\": \"The reply is polite\" at least 60%\n  score \"warm\": \"The reply is warm\"\n{extra}}}\n",
        program("")
    )
}

/// What a scripted judge says to a task and its output.
type Says = Box<dyn Fn(&str, &Value) -> Option<bool> + Send>;

/// A judge that says what it is told to, and records what it was asked. It
/// has no tool and no model of the program's: the only thing it can do is
/// judge.
struct Judge {
    asked: Arc<Mutex<Vec<(String, String)>>>,
    says: Says,
}

impl Host for Judge {
    fn turn(&mut self, _: &TurnRequest) -> Result<Turn, String> {
        Err("no model but the judge".into())
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, full: &str, _: &Value) -> Result<Value, String> {
        Err(format!("no tool but the judge: {full}"))
    }
    fn judge(
        &mut self,
        _: &leash::ast::AgentDecl,
        eval: &str,
        prompt: &str,
        run: &Value,
    ) -> Option<bool> {
        self.asked
            .lock()
            .unwrap()
            .push((eval.to_string(), prompt.to_string()));
        (self.says)(prompt, run)
    }
    fn judge_tokens(&mut self) -> (u64, u64) {
        (10, 2)
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn eval_live_is_read_by_the_compiler() {
    assert!(
        Program::parse(&live("")).is_ok(),
        "{:?}",
        Program::parse(&live("")).err()
    );
    let refused = |src: String, why: &str| match Program::parse(&src) {
        Ok(_) => panic!("accepted, but should be refused for {why:?}"),
        Err(e) => assert!(
            e.iter().any(|m| m.contains(why)),
            "refused, but not for {why:?}:\n{}",
            e.join("\n")
        ),
    };
    refused(
        live("").replace("judge referee", "judge nobody"),
        "no agent `nobody`",
    );
    refused(
        live("").replace("  workflow greet\n  judge", "  workflow nothing\n  judge"),
        "no workflow `nothing`",
    );
    refused(live("").replace("sample 50%", "sample 0%"), "above 0%");
    refused(live("").replace("sample 50%", "sample 150%"), "above 0%");
    refused(live("").replace("sample 50%", "sample"), "takes a share");
    refused(live("").replace("  judge referee\n", ""), "no `judge`");
    refused(live("  score \"warm\": \"again\"\n"), "given twice");
    refused(
        live("").replace("  score \"polite\": \"The reply is polite\" at least 60%\n  score \"warm\": \"The reply is warm\"\n", ""),
        "scores nothing",
    );
    refused(
        live("")
            + &live("")
                .split("eval live")
                .nth(1)
                .map(|e| format!("eval live{e}"))
                .unwrap(),
        "declared twice",
    );
}

#[test]
fn the_share_is_settled_by_the_run_id_alone() {
    let ids: Vec<String> = (0..2000).map(|i| format!("run-{i}")).collect();
    let pick = |eval: &str, pct: f64| -> Vec<&String> {
        ids.iter()
            .filter(|id| leash::scoring::sampled(eval, id, pct))
            .collect()
    };
    // The same runs, however often and in whatever order it is asked.
    assert_eq!(pick("tone", 10.0), pick("tone", 10.0));
    let mut backwards: Vec<&String> = ids
        .iter()
        .rev()
        .filter(|id| leash::scoring::sampled("tone", id, 10.0))
        .collect();
    backwards.reverse();
    assert_eq!(backwards, pick("tone", 10.0));
    // About a tenth, and every one of them is in a larger share.
    let ten = pick("tone", 10.0).len();
    assert!((120..=280).contains(&ten), "{ten}");
    assert!(pick("tone", 10.0)
        .iter()
        .all(|id| leash::scoring::sampled("tone", id, 25.0)));
    assert_eq!(pick("tone", 100.0).len(), ids.len());
    // Another eval reads other runs.
    assert_ne!(pick("tone", 10.0), pick("accuracy", 10.0));
}

#[test]
fn a_judge_scores_the_share_and_is_the_only_model_called() {
    let at = place("live");
    let p = at.write(&live(""));
    // Forty runs that finished, a quarter of them rude.
    let mut runs = vec![];
    for i in 0..40 {
        let j = at.journal();
        let name = if i % 4 == 0 {
            format!("rude{i}")
        } else {
            format!("Ana{i}")
        };
        let out = at.play(
            &p,
            &j,
            "greet",
            json!({"name": name}),
            json!({"open": true}),
        );
        assert!(matches!(out, Outcome::Done(_)));
        runs.push(j);
    }
    // One that failed and one that is not over are not judged.
    let waiting = at.journal();
    {
        let q = at.write(&program(RULES));
        let out = at.play(
            &q,
            &waiting,
            "main",
            json!({"cents": 30000}),
            json!({"open": true}),
        );
        assert!(matches!(out, Outcome::Waiting));
    }
    let p = at.write(&live(""));
    let before: Vec<String> = runs
        .iter()
        .map(|j| std::fs::read_to_string(j).unwrap())
        .collect();

    let ids: Vec<String> = runs
        .iter()
        .map(|j| leash::scoring::run_id(&events(j)[0]))
        .collect();
    let chosen: Vec<usize> = (0..runs.len())
        .filter(|i| leash::scoring::sampled("tone", &ids[*i], 50.0))
        .collect();
    assert!(
        !chosen.is_empty() && chosen.len() < runs.len(),
        "{}",
        chosen.len()
    );

    let asked = Arc::new(Mutex::new(vec![]));
    let mut judge = Judge {
        asked: asked.clone(),
        says: Box::new(|criterion, run| {
            let result = run["result"].as_str().unwrap_or("");
            match criterion {
                "The reply is polite" => Some(!result.contains("rude")),
                // The judge has no opinion about warmth.
                _ => None,
            }
        }),
    };
    let done =
        leash::scoring::sweep(&p, std::path::Path::new(&at.runs()), &mut judge, None).unwrap();
    assert_eq!(done.scored.len(), chosen.len());
    // Two questions a run, to nobody else.
    assert_eq!(asked.lock().unwrap().len(), chosen.len() * 2);
    let shown: Vec<_> = asked.lock().unwrap().clone();
    assert!(shown.iter().all(|(eval, _)| eval == "tone"));

    // The runs are as they were: read, never written.
    for (j, text) in runs.iter().zip(&before) {
        assert_eq!(&std::fs::read_to_string(j).unwrap(), text);
    }
    // The judge has a journal of its own for each run: its turns, what they
    // cost, and each verdict; chained like any journal.
    let dir = leash::scoring::folder(std::path::Path::new(&at.runs()), "tone");
    let kept: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .collect();
    assert_eq!(kept.len(), chosen.len());
    let one = events(&kept[0].path().to_string_lossy());
    assert!(one
        .iter()
        .any(|e| e["kind"] == "agent.turn" && e["data"]["judge"] == true));
    assert_eq!(
        one.iter().filter(|e| e["kind"] == "score.recorded").count(),
        2
    );
    assert_eq!(one.last().unwrap()["kind"], "score.done");
    assert!(verified(&kept[0].path().to_string_lossy()).intact());

    // Read back.
    let r = leash::scoring::report(&p, std::path::Path::new(&at.runs()));
    let tone = &r["evals"][0];
    assert_eq!(tone["runs"]["finished"], 40);
    assert_eq!(tone["runs"]["sampled"], chosen.len());
    assert_eq!(tone["runs"]["scored"], chosen.len());
    assert_eq!(tone["runs"]["waiting"], 0);
    let rude = chosen.iter().filter(|i| *i % 4 == 0).count();
    let polite = &tone["scores"][0];
    assert_eq!(polite["scored"], chosen.len());
    assert_eq!(polite["passed"], chosen.len() - rude);
    // No answer is not a no.
    let warm = &tone["scores"][1];
    assert_eq!(warm["scored"], 0);
    assert_eq!(warm["no_verdict"], chosen.len());
    assert!(warm["rate"].is_null());
    assert_eq!(tone["cost"]["judge_turns"], chosen.len() * 2);
    assert_eq!(tone["cost"]["input_tokens"], chosen.len() * 2 * 10);
    let rate = (chosen.len() - rude) as f64 / chosen.len() as f64;
    assert_eq!(polite["met"], rate * 100.0 + 1e-9 >= 60.0);

    // Asked again, the judge is not: a run scored is not scored twice.
    let done =
        leash::scoring::sweep(&p, std::path::Path::new(&at.runs()), &mut judge, None).unwrap();
    assert!(done.scored.is_empty());
    assert_eq!(done.already, chosen.len());
    assert_eq!(asked.lock().unwrap().len(), chosen.len() * 2);

    // A run that finishes later is read by the next sweep, if it is in the share.
    let mut found = 0;
    for i in 100..140 {
        let j = at.journal();
        at.play(
            &p,
            &j,
            "greet",
            json!({"name": format!("Bo{i}")}),
            json!({"open": true}),
        );
        found +=
            leash::scoring::sampled("tone", &leash::scoring::run_id(&events(&j)[0]), 50.0) as usize;
    }
    let done = leash::scoring::sweep(
        &p,
        std::path::Path::new(&at.runs()),
        &mut judge,
        Some("tone"),
    )
    .unwrap();
    assert_eq!(done.scored.len(), found);
    assert!(leash::scoring::sweep(
        &p,
        std::path::Path::new(&at.runs()),
        &mut judge,
        Some("nope")
    )
    .is_err());
}

#[test]
fn leash_scores_says_what_was_found_and_exits_one_when_a_score_is_under_its_share() {
    let at = place("scores-cli");
    // Every run rude: the judge says no to "polite" for all.
    let p = at.write(&live(""));
    for i in 0..24 {
        let j = at.journal();
        at.play(
            &p,
            &j,
            "greet",
            json!({"name": format!("rude{i}")}),
            json!({"open": true}),
        );
    }
    let mut judge = Judge {
        asked: Default::default(),
        says: Box::new(|criterion, run| {
            let rude = run["result"].as_str().unwrap_or("").contains("rude");
            Some(criterion != "The reply is polite" || !rude)
        }),
    };
    let done =
        leash::scoring::sweep(&p, std::path::Path::new(&at.runs()), &mut judge, None).unwrap();
    assert!(!done.scored.is_empty());
    let (code, out) = leash(&["scores", &at.prog(), "--runs", &at.runs()]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("eval live \"tone\" (greet): 50%"), "{out}");
    assert!(out.contains("NOT HELD"), "{out}");
    assert!(out.contains("\"warm\""), "{out}");
    assert!(out.contains("missed: \"polite\""), "{out}");
    let (code, out) = leash(&[
        "scores",
        &at.prog(),
        "--runs",
        &at.runs(),
        "--format",
        "json",
    ]);
    assert_eq!(code, 1, "{out}");
    let doc: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(doc["met"], false);
    assert_eq!(doc["evals"][0]["scores"][0]["passed"], 0);
    assert_eq!(
        doc["evals"][0]["scores"][1]["passed"],
        doc["evals"][0]["runs"]["scored"]
    );
    // A program with no `eval live` says so.
    at.write(&program(""));
    let (code, out) = leash(&["scores", &at.prog(), "--runs", &at.runs()]);
    assert_eq!(code, 0);
    assert!(out.contains("no `eval live`"), "{out}");
}

#[test]
fn a_signed_program_signs_the_judges_journals_too() {
    let var = "LEASH_ASSURANCE_KEY_JUDGE";
    std::env::set_var(var, "44".repeat(32));
    let at = place("live-signed");
    let p = at.write(&(live("") + &format!("policy {{\n  sign journals with {var}\n}}\n")));
    let j = at.journal();
    at.play(
        &p,
        &j,
        "greet",
        json!({"name": "Ana"}),
        json!({"open": true}),
    );
    let mut judge = Judge {
        asked: Default::default(),
        says: Box::new(|_, _| Some(true)),
    };
    let mut n = 0;
    // Enough runs that some are in the share.
    while n < 60 {
        let j = at.journal();
        at.play(
            &p,
            &j,
            "greet",
            json!({"name": format!("Ana{n}")}),
            json!({"open": true}),
        );
        n += 1;
    }
    let done =
        leash::scoring::sweep(&p, std::path::Path::new(&at.runs()), &mut judge, None).unwrap();
    assert!(!done.scored.is_empty());
    let dir = leash::scoring::folder(std::path::Path::new(&at.runs()), "tone");
    let key = chain::public_key(&chain::Signer::from_env(var).unwrap().public).unwrap();
    for f in std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
    {
        let v = chain::verify_file(&f.path().to_string_lossy(), Some(&key)).unwrap();
        assert!(v.intact() && v.signatures_checked(), "{:?}", v.broken);
    }
}

/// A journal written by hand, as the engine writes one: what a replay reads.
fn hand_journal(path: &str, id: &str, events: &[(&str, &str, &str, u64, Value)]) {
    let mut out = format!(
        "{}\n",
        json!({"ts": events.first().map(|e| e.3).unwrap_or(0), "plan": "p", "addr": "1", "path": "main",
            "kind": "run.started", "data": {"workflow": "main", "inputs": {}, "context": {}, "by": "owner", "id": id}})
    );
    for (kind, addr, path, ts, data) in events {
        out.push_str(&format!(
            "{}\n",
            json!({"ts": ts, "plan": "p", "addr": addr, "path": path, "kind": kind, "data": data})
        ));
    }
    std::fs::write(path, out).unwrap();
}

const DAY_PROGRAM: &str = r#"
use roles { owner }

agent writer {
  provider: http
  url: "http://agent.invalid"
  price { input: "1.00" output: "1.00" currency: USD }
}

policy {
  limit money "1.00" USD per day
}

workflow main() -> Text {
  agent: writer
  access { run: [owner]  decide: [owner] }
  note: Text = task draft {
    goal: "Write a note"
    autonomy: ask
    ensure note.words <= 50
  }
  return note
}
"#;

/// `limit money … per day` is replayed over every run given, day by day: the run whose turn
/// comes after the day's money is spent would have stopped there, whichever journal it is in.
/// And a task's `autonomy` is put to what the run did: asked then, or let through.
#[test]
fn a_day_of_money_and_the_autonomy_of_tasks_are_replayed() {
    let at = place("daily");
    let new = at.write(DAY_PROGRAM);
    let day = 1_772_442_000_000u64; // 2026-03-02T09:00:00Z
    let turn = |ts: u64, micros: i64| {
        (
            "agent.turn",
            "1.1",
            "main/draft",
            ts,
            json!({"agent": "writer", "money": {"currency": "USD", "micros": micros}}),
        )
    };
    let started = |ts: u64| {
        (
            "task.started",
            "1.1",
            "main/draft",
            ts,
            json!({"attempt": 1}),
        )
    };
    // r1 spends 0.60 at 09:00, r2 0.50 at 09:10 (1.10 in all), r1 again at 09:20: over.
    let (r1, r2, r3) = (at.journal(), at.journal(), at.journal());
    hand_journal(
        &r1,
        "a",
        &[
            started(day),
            turn(day, 600_000),
            turn(day + 1_200_000, 100_000),
        ],
    );
    hand_journal(
        &r2,
        "b",
        &[started(day + 600_000), turn(day + 600_000, 500_000)],
    );
    // The next day the count begins again.
    hand_journal(
        &r3,
        "c",
        &[started(day + 86_400_000), turn(day + 86_400_000, 500_000)],
    );
    let r = leash::whatif::check(
        &new.file,
        "new",
        &new.plan,
        &leash::whatif::journals(&at.runs()),
        &leash::whatif::no_settings(),
        "code",
    );
    let stopped: Vec<(String, Option<usize>)> = r
        .runs
        .iter()
        .map(|run| (run.id.clone(), run.stopped.as_ref().map(|(at, _)| *at)))
        .collect();
    assert_eq!(
        stopped,
        vec![
            ("a".to_string(), Some(4)),
            ("b".to_string(), None),
            ("c".to_string(), None)
        ],
        "{}",
        r.text()
    );
    assert!(
        r.runs[0].stopped.as_ref().unwrap().1.contains("per day"),
        "{:?}",
        r.runs[0].stopped
    );
    // Each task ran without a question; now it would be asked first.
    let tasks: Vec<(&str, &str)> = r
        .tasks()
        .map(|c| (c.then.fate.word(), c.now.fate.word()))
        .collect();
    assert_eq!(tasks, vec![("let through", "asked"); 3], "{}", r.text());
    assert!(r.tasks().all(|c| c.now.why.contains("task `draft`")));
    assert_eq!(r.changed(), 3);
    let text = r.text();
    assert!(
        text.contains("3 task(s) replayed: 0 the same, 3 changed"),
        "{text}"
    );
    assert!(text.contains("task main/draft"), "{text}");
    assert_eq!(r.json()["runs"][0]["tasks"][0]["task"], "main/draft");
    // A task the program no longer has is not guessed.
    let gone = at.journal();
    hand_journal(
        &gone,
        "d",
        &[(
            "task.started",
            "1.1",
            "main/old",
            day,
            json!({"attempt": 1}),
        )],
    );
    let r = leash::whatif::check(
        &new.file,
        "new",
        &new.plan,
        &[std::path::PathBuf::from(&gone)],
        &leash::whatif::no_settings(),
        "code",
    );
    let t = r.tasks().next().unwrap();
    assert!(
        t.now
            .unknown
            .as_deref()
            .is_some_and(|u| u.contains("main/old")),
        "{t:?}"
    );
}
