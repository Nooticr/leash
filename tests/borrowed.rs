//! What Leash borrows from Rust: `fn`, `enum` and its shapes, a type that
//! may be none, and `if` and `match` that give a value. First what the
//! compiler refuses, then what a run does, then what only Rust can do:
//! resume a run in the middle of a `match`, read a program in folders,
//! describe an endpoint whose inputs are of the new types.

use leash::host::{open_spec, Call, Host, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};

const HEAD: &str = r#"
use roles { owner }
type Kind = "billing" | "bug" | "question"
type Lead { company: Text, note: Text?, size: Int }
enum Outcome { Sent(to: Text, at: Int)  Bounced(reason: Text, retry: Bool?)  Skipped }
"#;

/// Declarations, then the steps of a workflow that has a value of each kind.
fn program(decls: &str, body: &str) -> String {
    format!(
        "{HEAD}{decls}\nworkflow main(kind: Kind = \"bug\", n: Int = 3, note: Text? = none, o: Outcome = Skipped) -> Text {{\n  access {{ decide: [owner] }}\n{body}\n  let done = \"x\"\n  ensure done.exists\n  return done\n}}\n"
    )
}

fn refused(src: &str, why: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}",
            errs.join("\n")
        ),
    }
}

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn plays(src: &str) {
    let p = accepted(src);
    let reports = p.test();
    assert!(!reports.is_empty(), "no test block in:\n{src}");
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

// ---------------------------------------------------------------- compiler

/// What main holds of a written choice and of two kinds of choice is held
/// the same through an `if` or a `match` that gives a value, and through a
/// type that may be none.
#[test]
fn a_choice_is_held_through_a_value_and_through_what_may_be_none() {
    let tone = "type Tone = \"warm\" | \"cold\"\nfn tone(n: Int) -> Tone { \"warm\" }";
    let cases: &[(&str, &str, &str)] = &[
        (
            tone,
            "  let x = if n > 0 { kind } else { tone(n) }\n  let y: Kind = x",
            "the two branches of the `if` give a Kind and a Tone: two kinds of choice are never a Kind",
        ),
        (
            tone,
            "  let x = match n { 0 => kind, _ => tone(n) }\n  let y: Kind = x",
            "the arms of the `match` give a Kind and a Tone: two kinds of choice are never a Kind",
        ),
        (
            tone,
            "  let x = if n > 0 { let l = [kind, tone(n)]\n l } else { [kind] }\n  let y: List<Kind> = x",
            "the list holds a Kind and a Tone",
        ),
        ("", r#"  let k: Kind? = "zzz""#, r#""zzz" is not a Kind"#),
        ("", r#"  let k: List<Kind?> = ["zzz"]"#, r#""zzz" is not a Kind"#),
        ("", r#"  let k: List<Kind?> = ["zzz", none]"#, r#""zzz" is not a Kind"#),
        (
            "type Card { kind: Kind?, tags: List<Kind?> }",
            r#"  let c = Card { kind: "bug", tags: ["zzz", none] }"#,
            r#""zzz" is not a Kind"#,
        ),
    ];
    for (decls, body, why) in cases {
        refused(&program(decls, body), why);
    }
    // Two kinds of choice are a text, and fine where a text is wanted.
    accepted(&program(
        tone,
        "  let x = if n > 0 { kind } else { tone(n) }\n  let y: Text = x\n  let k: List<Kind?> = [\"bug\", none] + [kind]\n  let j: Kind? = \"bug\"",
    ));
}

#[test]
fn a_match_takes_every_value_once() {
    let cases: &[(&str, &str)] = &[
        (
            r#"  let w = match kind { "billing" => 1  "bug" => 2 }"#,
            "this `match` on a Kind leaves out \"question\"",
        ),
        (
            r#"  let w = match kind { "billing" => 1  "bug" => 2  "question" => 3  "other" => 4 }"#,
            "\"other\" is not a Kind",
        ),
        (
            r#"  let w = match kind { _ => 1  "bug" => 2 }"#,
            "this arm is never reached",
        ),
        (
            r#"  let w = match n > 1 { true => 1 }"#,
            "leaves out `false`",
        ),
        (
            r#"  let w = match n { 1 => "a"  2 => "b" }"#,
            "leaves out every other Int",
        ),
        (
            r#"  let w = match n { k if k > 1 => "a" }"#,
            "leaves out every other Int",
        ),
        (
            r#"  let w = match o { Sent(to, at) => to  Skipped => "s" }"#,
            "leaves out `Bounced`",
        ),
        (
            r#"  let w = match o { Sent(to) => to  _ => "s" }"#,
            "`Sent` of Outcome carries to, at",
        ),
        (
            r#"  let w = match o { Sent(to, at, more) => to  _ => "s" }"#,
            "`Sent` of Outcome carries to, at",
        ),
        (
            r#"  let w = match o { Sent(who: x) => x  _ => "s" }"#,
            "`Sent` carries no `who`",
        ),
        (
            r#"  let w = match o { Lost => "l"  _ => "s" }"#,
            "`Lost` is not a shape of any enum",
        ),
        (
            r#"  let w = match o { Sent(to, _) | Bounced(why, _) => "x"  Skipped => "s" }"#,
            "every side of a `|` gives the same names",
        ),
        (
            r#"  let w = match note { none => 1  t => "x" }"#,
            "the arms of the `match` give an Int and a Text",
        ),
        (
            r#"  let w = match note { t => 1  none => 2 }"#,
            "this arm is never reached",
        ),
        // As a step: the same rules, said of what was written.
        (
            r#"  x = match o { Sent(to, at) if at > 1 => { yield "a" } }"#,
            "the last arm of a `match` has no `if`",
        ),
        (
            r#"  x = match o { Sent(to, at) => { yield "a" }  Bounced(r, _) => { yield 2 }  Skipped => { yield "c" } }"#,
            "one arm of this `match` yields an Int, another a Text",
        ),
        (
            r#"  match o { Sent(to, at) => { say "a" } }"#,
            "leaves out `Bounced`, `Skipped`",
        ),
    ];
    for (body, why) in cases {
        refused(&program("", body), why);
    }
}

#[test]
fn an_if_that_gives_a_value_gives_one_either_way() {
    let cases: &[(&str, &str)] = &[
        (
            r#"  let w = if n > 1 { "a" }"#,
            "an `if` that gives a value has an `else`",
        ),
        (
            r#"  let w = if n > 1 { "a" } else { 2 }"#,
            "the two branches of the `if` give a Text and an Int",
        ),
        (
            r#"  let w = if n { "a" } else { "b" }"#,
            "the condition of the `if` is an Int",
        ),
        // A choice is still checked through the branches.
        (
            r#"  let w: Kind = if n > 1 { "bug" } else { "other" }"#,
            "\"other\"",
        ),
    ];
    for (body, why) in cases {
        refused(&program("", body), why);
    }
}

#[test]
fn what_may_be_none_is_not_read_as_if_it_were_there() {
    let cases: &[(&str, &str)] = &[
        (
            "  let w = note.len",
            "`.len` is read of a Text?, which may be none",
        ),
        ("  let w = note + \"x\"", "the left of `+` may be none"),
        (
            "  let w = n ?? 2",
            "the left of `n ??` is an Int, which is never none",
        ),
        (
            "  let w = n?.len",
            "`n?.` is asked of an Int, which is never none",
        ),
        (
            "  let w: Text = note",
            "`w` is said to be a Text, and is given a Text?",
        ),
        (
            "  let w = note == \"x\"",
            "`==` compares a Text?, which may be none",
        ),
        (
            "  let w = n == none",
            "`== none` is asked of an Int, which is never none",
        ),
        (
            "  let w = n > note?.len",
            "the right of `>` may be none (it is an Int?)",
        ),
    ];
    for (body, why) in cases {
        refused(&program("", body), why);
    }
    for (decl, why) in [
        (
            "type T { x: Int?? }",
            "a type is optional or it is not: one `?`",
        ),
        (
            "type T { x: Approval? }",
            "an Approval is a person's yes or no",
        ),
    ] {
        refused(&program(decl, ""), why);
    }
    // An input that may be none still says so: `= none`.
    refused(
        &program("fn f(a: Int?) -> Int = a ?? 0", "  let w = f()"),
        "`f` is not given `a`",
    );
    accepted(&program(
        "fn f(a: Int? = none) -> Int = a ?? 0",
        "  let w = f()",
    ));
}

#[test]
fn an_fn_is_checked_where_it_is_written_and_where_it_is_called() {
    let cases: &[(&str, &str, &str)] = &[
        (
            "fn f(a: Int) -> Text = a",
            "",
            "what fn `f` gives is an Int, where a Text is expected",
        ),
        (
            "fn f(a: Int) -> Int = b",
            "",
            "`b` is read before anything produces it",
        ),
        // It sees its inputs, and nothing of the workflow that calls it.
        (
            "fn f(a: Int) -> Int = n",
            "",
            "`n` is read before anything produces it",
        ),
        (
            "fn f(a: Int) -> Int = a\nfn f(b: Int) -> Int = b",
            "",
            "fn `f` is declared twice",
        ),
        (
            "fn f(a: Int, a: Int) -> Int = a",
            "",
            "fn `f` has two inputs named `a`",
        ),
        (
            "fn f(a: Int) -> Int { let b = a + 1  let b = 2  b }",
            "",
            "`b` is named twice between these braces",
        ),
        (
            "fn f(a: Int) -> Int { let a = 2  a }",
            "",
            "`a` is an input of fn `f`",
        ),
        (
            "fn Big(a: Int) -> Int = a",
            "",
            "an `fn` begins with a small letter",
        ),
        (
            "fn kind(a: Int) -> Int = a\nrule kind(a: Int) = a > 1",
            "",
            "a rule has that name already",
        ),
        (
            "fn main(a: Int) -> Int = a",
            "",
            "a workflow has that name already",
        ),
        (
            "fn Lead(a: Int) -> Int = a",
            "",
            "a type has that name already",
        ),
        (
            "fn f(a: Int) -> Int = a",
            "  let w = f()",
            "`f` is not given `a` (it takes a: Int)",
        ),
        (
            "fn f(a: Int) -> Int = a",
            "  let w = f(\"x\")",
            "`a`, given to `f`, is a Text, where an Int is expected",
        ),
        (
            "fn f(a: Int) -> Int = a",
            "  let w = f(1, 2)",
            "`f` takes 1 value(s) (a: Int), got 2",
        ),
        (
            "fn f(a: Int) -> Int = a",
            "  let w = f(b: 2)",
            "`f` takes no `b`",
        ),
        (
            "",
            "  let w = lost(1)",
            "no rule, `fn` or shape of an enum has that name",
        ),
        (
            "fn f(a: Int) -> Int = a",
            "  task t -> out: Text { goal: \"g\" by: f(1) ensure out.exists }",
            "`f` is an `fn`",
        ),
    ];
    for (decl, body, why) in cases {
        refused(&program(decl, body), why);
    }
}

#[test]
fn an_enum_is_one_of_its_shapes() {
    let cases: &[(&str, &str, &str)] = &[
        ("enum E { }", "", "enum `E` has no shape"),
        ("enum E { a }", "", "a shape begins with a capital letter"),
        ("enum E { A  A }", "", "enum `E` has two shapes named `A`"),
        (
            "enum E { Sent }",
            "",
            "`Sent` is a shape of `Outcome` and of `E`",
        ),
        ("enum E { A(x: Int, x: Int) }", "", "`A` carries `x` twice"),
        ("enum E { A(is: Int) }", "", "`A` cannot carry an `is`"),
        ("enum E { A(next: E) }", "", "type `E` contains itself"),
        ("enum E { Lead }", "", "a type has that name already"),
        (
            "rule Sent(a: Int) = a > 1",
            "",
            "a rule has that name already",
        ),
        ("", "  let w = Sent(\"a\")", "`Sent` is not given `at`"),
        (
            "",
            "  let w = Sent(\"a\", \"b\")",
            "`at`, given to `Sent`, is a Text, where an Int is expected",
        ),
        (
            "",
            "  let w = Sent(to: \"a\", when: 2)",
            "`Sent` takes no `when`",
        ),
        (
            "",
            "  let w = o.to",
            "an Outcome is one of several shapes (Sent, Bounced, Skipped): `match` it to read `to`",
        ),
        (
            "",
            "  let w: Outcome = Outcome { is: \"Sent\" }",
            "`Outcome` is an enum",
        ),
    ];
    for (decl, body, why) in cases {
        refused(&program(decl, body), why);
    }
}

#[test]
fn words_of_the_language_name_no_value() {
    // `match`, `none` and `fn` were once free to name a value, and `none`
    // then read as a text: they are refused, with what to do instead.
    // `enum` says something only where a declaration stands: still a name.
    for (body, why) in [
        (
            "  let match = 2",
            "`match` is a reserved word of the language",
        ),
        (
            "  let none = \"nobody\"",
            "`none` is a reserved word of the language",
        ),
        ("  let fn = 3", "`fn` is a reserved word of the language"),
    ] {
        refused(&program("", body), why);
    }
    accepted(&program("", "  let enum = \"x\"\n  ensure enum.exists"));
}

// ------------------------------------------------------------------- a run

#[test]
fn values_worked_out_with_fn_if_match_and_shapes() {
    plays(
        &(String::from(HEAD)
            + r#"
fn price(kind: Kind, count: Int = 1) -> Int {
  let each = match kind {
    "billing" => 10
    "bug" | "question" => 5
  }
  each * count
}

fn label(o: Outcome) -> Text {
  match o {
    Sent(to, at) if at > 10 => "late to {to}"
    Sent(to, _) => "to {to}"
    Bounced(reason: why) => "bounced: {why}"
    Skipped => "skipped"
  }
}

fn fact(n: Int) -> Int = if n <= 1 { 1 } else { n * fact(n - 1) }

fn size_word(l: Lead) -> Text {
  let note = l.note ?? "nothing said"
  if l.size > 100 { "big ({note})" } else if l.size > 10 { "middle ({note})" } else { "small ({note})" }
}

workflow main(kind: Kind = "bug", count: Int = 3, note: Text? = none) -> Text {
  access { decide: [owner] }
  let total = price(kind, count: count)
  let lead = Lead { company: "Nord", size: 40 }
  let out = Sent(to: "ana", at: 12)
  let words = [label(out), label(Bounced("full")), label(Skipped)]
  let upper = note?.upper
  let shown = upper ?? "no note"
  let tone = if total > 10 { "formal" } else { "warm" }
  verdict = match out {
    Sent(to, at) => {
      say "sent to {to} at {at}"
      yield "ok {to}"
    }
    Bounced(reason, _) => {
      yield "no: {reason}"
    }
    Skipped => {
      yield "nothing"
    }
  }
  match note {
    none => { say "no note given" }
    n => { say "note: {n.len} letters" }
  }
  let all = "{total} {size_word(lead)} {words} {shown} {tone} {fact(5)} {verdict} {out.is}"
  ensure all.exists
  return all
}

test "the lot" {
  run main() as owner
  expect done
  expect result == "15 middle (nothing said) [\"late to ana\",\"bounced: full\",\"skipped\"] no note formal 120 ok ana Sent"
}

test "a note" {
  run main(kind: "billing", count: 1, note: "hello") as owner
  expect done
  expect result.contains("HELLO warm")
}
"#),
    );
}

#[test]
fn a_task_hands_in_a_shape_or_leaves_out_what_may_be_none() {
    plays(
        r#"
use roles { owner }
agent a { provider: http url: "http://agent.invalid" on fail { retry 1 notify owner "gave up" abort } }

type Kind = "billing" | "bug"
enum Outcome { Sent(to: Text, at: Int)  Bounced(reason: Text, retry: Bool?)  Skipped }
type Report { outcome: Outcome, note: Text?, kinds: List<Kind> }

// Two `fn`s that call each other at the end of each: a loop with no way out,
// stopped by the policy's step limit (the default would take a minute).
policy { limit steps 200000 }
fn loop_a(n: Int) -> Int = loop_b(n)
fn loop_b(n: Int) -> Int = loop_a(n)
fn down(n: Int) -> Int = if n <= 0 { 0 } else { 1 + down(n - 1) }
fn words(o: Outcome) -> Text = match o { Sent(to, _) => "sent {to}"  Bounced(why, again) => "bounced {why} {again ?? false}"  Skipped => "skipped" }

workflow main(o: Outcome = Skipped, note: Text? = none, deep: Int = 5) -> Text {
  agent: a
  report: Report = task look {
    goal: "Report on {words(o)} {note}"
    ensure report.kinds.len > 0
  }
  verdict = match report.outcome {
    Sent(to, at) => {
      t: Text = task thank { goal: "Thank {to} at {at}"  ensure t.exists }
      yield "thanked {t}"
    }
    Bounced(reason, retry: none) => { yield "bounced once: {reason}" }
    Bounced(reason, again) => { yield "bounced {reason} {again}" }
    Skipped => { yield "nothing" }
  }
  let d = down(deep)
  let n = report.note?.len ?? 0
  ensure d == deep
  return "{verdict} / {words(report.outcome)} / {n} / {d}"
}

workflow endless() -> Int {
  access { decide: [owner] }
  let x = loop_a(1)
  ensure x > 0
  return x
}

test "an enum and an optional come back from a task" {
  run main() as owner
  task look returns { outcome: { is: "Sent", to: "ana", at: 3 }, kinds: ["bug"] }
  task thank returns "merci"
  expect done
  expect result == "thanked merci / sent ana / 0 / 5"
}

test "a shape the enum does not have is refused, then one it has is taken" {
  run main(o: Bounced("full"), note: "hi") as owner
  task look returns { outcome: { is: "Lost" }, kinds: ["bug"] }
    then returns { outcome: { is: "Bounced", reason: "full" }, note: "four", kinds: ["bug"] }
  expect done
  expect result == "bounced once: full / bounced full false / 4 / 5"
  expect event output.rejected in look
}

test "a part of a shape of the wrong type is refused" {
  run main() as owner
  task look returns { outcome: { is: "Sent", to: "ana", at: "noon" }, kinds: ["bug"] }
    then returns { outcome: { is: "Bounced", reason: "full", retry: true }, kinds: ["bug"] }
  expect done
  expect result == "bounced full true / bounced full true / 0 / 5"
  expect event output.rejected in look
}

test "an fn that never ends is stopped" {
  run endless() as owner
  expect failed
}

test "deep enough is fine" {
  run main(deep: 40) as owner
  task look returns { outcome: { is: "Skipped" }, kinds: ["billing"] }
  expect done
  expect result == "nothing / skipped / 0 / 40"
}
"#,
    );
}

#[test]
fn an_agent_an_fn_may_pick_answers_for_its_failures() {
    let with = |fail: &str| {
        format!(
            r#"
use roles {{ owner }}
type Kind = "billing" | "bug"
agent senior {{ provider: http url: "http://x.invalid" on fail {{ notify owner "x" abort }} }}
agent junior {{ provider: http url: "http://x.invalid" {fail} }}
fn pick(k: Kind) -> Agent {{ match k {{ "billing" => senior  _ => other(k) }} }}
fn other(k: Kind) -> Agent = if k == "bug" {{ junior }} else {{ pick(k) }}
workflow main(kind: Kind = "bug") -> Text {{
  access {{ decide: [owner] }}
  let who = pick(kind)
  task t -> r: Text {{ by: who goal: "g" ensure r.exists }}
  ensure r.exists
  return r
}}
test "the picked agent does it" {{
  run main() as owner
  task t returns "done"
  expect done
  expect event task.done in t
}}
"#
        )
    };
    // The two fns call each other: the agents either may give are found all
    // the same, and one of them has nobody to tell when it fails.
    refused(&with(""), "junior");
    plays(&with(r#"on fail { notify owner "y" abort }"#));
}

#[test]
fn a_text_inside_a_value_of_a_text() {
    plays(
        r#"
use roles { owner }
enum Out { Sent(to: Text)  Skipped }
fn show(o: Out) -> Text = match o { Sent(to) => "sent {to}"  Skipped => "-" }

workflow main(note: Text? = none, o: Out = Skipped, n: Int = 2) -> Text {
  access { decide: [owner] }
  let a = "note: {note ?? "none given"}"
  let b = "old way: {note ?? \"-\"}"
  let c = "{if n > 1 { "many {n}" } else { "one" }} and {show(Sent("ana {n}"))}"
  let d = "braces \{ok\} {match o { Sent(to) => "to {note ?? "}"}"  Skipped => "skip }" }}"
  let e = "{ "plain" } {"a\"b"}"
  ensure a.exists
  return "{a} | {b} | {c} | {d} | {e}"
}

test "texts inside values" {
  run main() as owner
  expect done
  expect result == "note: none given | old way: - | many 2 and sent ana 2 | braces \{ok\} skip } | plain a\"b"
}
"#,
    );
    // A brace left open is still said to be so.
    refused(
        "use roles { owner }\nworkflow main() -> Text {\n  access { decide: [owner] }\n  let a = \"open { here\"\n  ensure a.exists\n  return a\n}\n",
        "unclosed `{` in string",
    );
}

#[test]
fn past_an_if_that_asked_a_value_is_known_to_be_there() {
    plays(
        r#"
use roles { owner }
type Lead { company: Text, note: Text? }
fn shout(t: Text? = none) -> Text = if t != none { t.upper } else { "-" }
fn both(a: Text?, b: Int?) -> Text = if a == none || b == none { "missing" } else { "{a.len + b}" }

workflow main(note: Text? = none, size: Int? = none) -> Text {
  access { decide: [owner] }
  let lead = Lead { company: "Nord", note: note }
  let seen = lead.note
  if seen != none {
    say "note has {seen.len} letters"
  } else {
    say "no note"
  }
  if size == none {
    fail "no size ({shout(note)}, {both(note, size)})"
  }
  let twice = size * 2
  let how = if !(note == none) && twice > 2 { note.lower } else { "small" }
  ensure how.exists
  ensure note != none
  return "{twice} {how} {both(note, size)} {note.len}"
}

test "nothing given" {
  run main() as owner
  expect failed
}
test "both given" {
  run main(note: "Hey", size: 4) as owner
  expect done
  expect result == "8 hey 7 3"
}
"#,
    );
    // Only where the condition says so.
    for body in [
        "  if note == none { say \"x\" }\n  let w = note.len",
        "  if note != none || n > 1 { let w = note.len }",
        "  let w = if note == none { note.len } else { 1 }",
        "  if note != none { say \"a\" } else { let w = note.len }",
    ] {
        refused(
            &program("", body),
            "`.len` is read of a Text?, which may be none",
        );
    }
}

#[test]
fn a_field_that_was_asked_about_is_known_too() {
    plays(
        r#"
use roles { owner }
type Contact { email: Text? }
type Lead { company: Text, note: Text?, contact: Contact }
fn reach(l: Lead) -> Text = if l.contact.email != none { l.contact.email.lower } else { "nobody" }
rule said(t: Text?) = t != none && t.len > 1

workflow main(note: Text? = none, mail: Text? = none) -> Text {
  access { decide: [owner] }
  let lead = Lead { company: "Nord", note: note, contact: Contact { email: mail } }
  let size = if lead.note != none && lead.note.len > 2 { lead.note.len } else { 0 }
  let quiet = note == none || note.len < 2
  if lead.contact.email == none {
    fail "no way to reach {lead.company}"
  }
  let host = lead.contact.email.split("@").last.or("?")
  ensure lead.note != none
  let others = [Lead { company: "Sud", contact: Contact {} }]
  let notes = others.map(lead => lead.note ?? "-")
  return "{size} {host} {lead.note.upper} {reach(lead)} {notes} {quiet} {said(note)}"
}

test "all there" {
  run main(note: "hey", mail: "Ana@Nord.example") as owner
  expect done
  expect result == "3 Nord.example HEY ana@nord.example [\"-\"] false true"
}
test "no mail" {
  run main(note: "hey") as owner
  expect failed
}
"#,
    );
    // What was learnt of one name says nothing of another that hides it,
    // nor of another record, nor past the braces it was learnt in.
    let lead = "  let lead = Lead { company: \"a\", size: 1 }\n";
    for body in [
        "  let others = [lead]\n  if lead.note != none {\n    let lens = others.map(lead => lead.note.len)\n  }",
        "  if lead.note != none {\n    for lead in [lead] { let w = lead.note.len }\n  }",
        "  let other = Lead { company: \"b\", size: 1 }\n  if lead.note != none { let w = other.note.len }",
        "  if lead.note != none { say \"x\" }\n  let w = lead.note.len",
        "  let w = lead.note != none || lead.note.len > 2",
        "  let w = lead.note == none && lead.note.len > 2",
    ] {
        refused(
            &program("", &format!("{lead}{body}")),
            "`.len` is read of a Text?, which may be none",
        );
    }
}

#[test]
fn what_was_asked_of_a_value_that_is_called_is_known_too() {
    plays(
        r#"
use roles { owner }
type Lead { name: Text, note: Text? }
fn pick(leads: List<Lead>, n: Int) -> Lead? {
  if leads.len >= n { leads.at(n) } else { none }
}
fn shout(t: Text) -> Text = t.upper
fn best(leads: List<Lead>) -> Text? = pick(leads, 1)?.note
fn same(t: Text?) -> Text? = t

workflow main(leads: List<Lead>, i: Int = 1, word: Text? = "abc") -> Text {
  access { decide: [owner] }
  // Of a field of what a method gives.
  let a = if leads.at(2).note != none { leads.at(2).note.len } else { 0 }
  // Of what an fn gives, then of a field of it, in one question.
  let b = if pick(leads, i) != none && pick(leads, i).note != none { pick(leads, i).note.upper } else { "nobody" }
  // Of what is given by name, and of what is worked out to ask.
  let c = if pick(n: i + 1, leads: leads) != none { pick(n: i + 1, leads: leads).name } else { "-" }
  // Past an `ensure`, and past an `if` that leaves.
  ensure pick(leads, 1) != none
  let d = pick(leads, 1).name
  if leads.at(1).note == none {
    fail "no note"
  }
  let e = shout(leads.at(1).note)
  // Through a value with a name of its own.
  let f = if leads.filter(l => l.note != none && l.note.len > 2).at(1).note != none {
    leads.filter(l => l.note != none && l.note.len > 2).at(1).note.len
  } else {
    0
  }
  // The name it reads may be asked about after it, in the same question.
  let g = if best(leads) != none && i > 0 { best(leads).len } else { 0 }
  // A name it reads, asked about later: it is the same name, and what was
  // learnt of the value comes along.
  let h = if same(word) != none {
    if word != none { same(word).len + word.len } else { 0 }
  } else {
    0
  }
  // In a text, and in what an `ensure` goes on to ask.
  ensure best(leads) != none && best(leads).len > 1
  return "{a} {b} {c} {d} {e} {f} {g} {h} {best(leads).lower}"
}

test "asked once, read after" {
  run main(leads: [Lead { name: "Ana", note: "Hello" }, Lead { name: "Bo", note: "hi" }]) as owner
  expect done
  expect result == "2 HELLO Bo Ana HELLO 5 5 6 hello"
}
test "nobody there" {
  run main(leads: [Lead { name: "Ana" }]) as owner
  expect failed
}
"#,
    );
    let decls = "fn pick(leads: List<Lead>, n: Int) -> Lead? = if leads.len >= n { leads.at(n) } else { none }\n";
    let leads = "  let leads = [Lead { company: \"a\", size: 1 }]\n";
    for (body, why) in [
        // Asked of one value, read of another.
        (
            "  let w = if leads.at(1).note != none { leads.at(2).note.len } else { 0 }",
            "`.len` is read of a Text?",
        ),
        (
            "  let w = if pick(leads, 1) != none { pick(leads, 2).company } else { \"\" }",
            "`.company` is read of a Lead?",
        ),
        (
            "  let w = if pick(leads, n) != none { pick(leads, n + 1).company } else { \"\" }",
            "`.company` is read of a Lead?",
        ),
        // Only where the question says so, and not past its braces.
        (
            "  let w = if pick(leads, 1) == none { pick(leads, 1).company } else { \"\" }",
            "`.company` is read of a Lead?",
        ),
        (
            "  if pick(leads, 1) != none { say \"x\" }\n  let w = pick(leads, 1).company",
            "`.company` is read of a Lead?",
        ),
        // A name it reads, given again: it is no longer the value asked.
        (
            "  if pick(leads, n) != none {\n    for n in [1, 2] { let w = pick(leads, n).company }\n  }",
            "`.company` is read of a Lead?",
        ),
        (
            "  if leads.at(1).note != none {\n    let all = [leads].map(leads => leads.at(1).note.len)\n  }",
            "`.len` is read of a Text?",
        ),
        // A name of its own inside is its own: another name there is
        // another value.
        (
            "  if leads.filter(l => l.size > 1).at(1).note != none {\n    let w = leads.filter(x => x.size > 2).at(1).note.len\n  }",
            "`.len` is read of a Text?",
        ),
    ] {
        refused(&program(decls, &format!("{leads}{body}")), why);
    }
}

#[test]
fn a_shape_said_with_its_enum_and_arms_that_begin_below_zero() {
    plays(
        r#"
use roles { owner }
enum Outcome { Sent(to: Text, at: Int)  Skipped }
fn sign(n: Int) -> Text {
  match n {
    0 => "zero"
    -1 => "minus one"
    -2 | -3 => "a little below"
    -4 if n < 0 => "four below"
    k if k < 0 => "below"
    _ => "above"
  }
}
fn words(o: Outcome) -> Text = match o { Outcome::Sent(to, _) => "sent {to}"  Outcome::Skipped => "skipped" }

workflow main(n: Int = 5) -> Text {
  access { decide: [owner] }
  let a = Outcome::Sent(to: "ana", at: n - 1)
  let b = Outcome::Skipped
  let c = n - 1
  if c > 0 { say "positive" }
  ensure c == 4
  return "{sign(0)} {sign(-1)} {sign(-3)} {sign(-4)} {sign(-9)} {sign(2)} / {words(a)} {words(b)} {words(Sent("bo", 1))} {a.is}"
}

test "all" {
  run main() as owner
  expect done
  expect result == "zero minus one a little below four below below above / sent ana skipped sent bo Sent"
}
"#,
    );
    for (body, why) in [
        (
            "  let w = Outcome::Lost",
            "enum `Outcome` has no shape `Lost` (it has: Sent, Bounced, Skipped)",
        ),
        (
            "  let w = Outcome::Lost(1)",
            "enum `Outcome` has no shape `Lost`",
        ),
        ("  let w = Kind::Sent(\"a\", 1)", "`Kind` is not an enum"),
        (
            "  let w = match o { Outcome::Sent(to, at) => to  Sent(a, b) => a  _ => \"s\" }",
            "this arm is never reached",
        ),
        (
            "  let w = match o { Outcome::Sent(to, at) => to  Outcome::Skipped => \"s\" }",
            "leaves out `Bounced`",
        ),
    ] {
        refused(&program("", body), why);
    }
}

// ---------------------------------------------------------------- journals

/// Hands in the same value for every task.
struct Fixed(Value, usize);

impl Host for &mut Fixed {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        self.1 += 1;
        let out = req
            .tools
            .iter()
            .find(|t| t.name == "submit")
            .unwrap()
            .schema["required"][0]
            .as_str()
            .unwrap()
            .to_string();
        Ok(Turn {
            calls: vec![ToolCall {
                id: "s".into(),
                name: "submit".into(),
                args: json!({out: self.0.clone()}),
            }],
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, _: &str, _: &Value) -> Result<Value, String> {
        Ok(json!("page"))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        Some(true)
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-borrowed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    let _ = std::fs::remove_file(&p);
    let _ = std::fs::remove_dir_all(&p);
    p
}

const DESK: &str = r#"
use roles { owner }
agent a { provider: http url: "http://agent.invalid" on fail { retry 1 notify owner "gave up" abort } }
enum Outcome { Sent(to: Text, at: Int)  Skipped }

workflow main(o: Outcome = Skipped, note: Text? = none) -> Text {
  expose "/desk" as owner { open: yes }
  access { decide: [owner] }
  agent: a
  verdict = match o {
    Sent(to, at) if at > 5 => {
      ask owner -> go: Approval { label: "Send the thanks?"  show: to }
      t: Text = task thank { goal: "Thank {to} at {at}"  ensure t.exists }
      yield "thanked {to}: {t}"
    }
    Sent(to, _) => { yield "too early for {to}" }
    Skipped => { yield "nothing" }
  }
  ensure verdict.exists
  return "{verdict} ({note ?? "no note"})"
}
"#;

#[test]
fn a_run_waiting_inside_an_arm_goes_on_from_there() {
    let p = accepted(DESK);
    let j = scratch("arm.jsonl").to_string_lossy().to_string();
    let inputs = json!({"o": {"is": "Sent", "to": "ana", "at": 9}});
    let mut host = Fixed(json!("merci"), 0);
    let r = Engine::new(&p, &mut host)
        .journal(&j)
        .run(None, &inputs, &json!({}), "owner")
        .unwrap();
    assert!(matches!(r.outcome, Outcome::Waiting), "{:?}", r.outcome);
    assert_eq!(host.1, 0, "the task waits for the yes");
    let asks = leash::pending(&j).unwrap();
    assert_eq!(asks.len(), 1);
    let id = asks[0]["data"]["id"].as_str().unwrap().to_string();
    leash::answer(&j, &id, "approve", None, "owner").unwrap();

    // Another process, the same journal: the arm is the one it was in, and
    // what it took from the shape is there again.
    let p = accepted(DESK);
    let mut host = Fixed(json!("merci"), 0);
    let r = Engine::new(&p, &mut host)
        .journal(&j)
        .run(None, &inputs, &json!({}), "owner")
        .unwrap();
    assert!(
        matches!(r.outcome, Outcome::Done(ref v) if v == "thanked ana: merci (no note)"),
        "{:?}",
        r.outcome
    );
    assert_eq!(host.1, 1);
    let audit = p.audit(&j).unwrap();
    assert!(audit.problems.is_empty(), "{:?}", audit.problems);

    // Done: asked again, it plays nothing more.
    let mut host = Fixed(json!("other"), 0);
    let r = Engine::new(&p, &mut host)
        .journal(&j)
        .run(None, &inputs, &json!({}), "owner")
        .unwrap();
    assert!(matches!(r.outcome, Outcome::Done(_)));
    assert_eq!(host.1, 0);
}

#[test]
fn what_is_given_from_outside_is_held_to_the_types() {
    let p = accepted(DESK);
    for (inputs, want) in [
        (json!({}), Ok("nothing (no note)")),
        (json!({"note": null}), Ok("nothing (no note)")),
        (
            json!({"note": "hi", "o": {"is": "Skipped"}}),
            Ok("nothing (hi)"),
        ),
        (
            json!({"o": {"is": "Sent", "to": "ana", "at": 1}}),
            Ok("too early for ana (no note)"),
        ),
        (json!({"o": {"is": "Lost"}}), Err("input `o`")),
        (json!({"o": {"is": "Sent", "to": "ana"}}), Err("input `o`")),
        (json!({"o": "Skipped"}), Err("input `o`")),
        (json!({"note": 3}), Err("input `note`")),
    ] {
        let mut host = Fixed(json!("merci"), 0);
        let r = Engine::new(&p, &mut host)
            .run(None, &inputs, &json!({}), "owner")
            .unwrap();
        match (want, &r.outcome) {
            (Ok(text), Outcome::Done(v)) => assert_eq!(v, text, "{inputs}"),
            (Err(why), Outcome::Failed(m)) => assert!(m.contains(why), "{inputs}: {m}"),
            (_, other) => panic!("{inputs}: {other:?}"),
        }
    }
}

#[test]
fn an_endpoint_says_what_shapes_it_takes() {
    let p = accepted(DESK);
    let wf = p.workflow(None).unwrap();
    let schema = leash::endpoint::inputs_schema(&p.file, wf, &wf.body.exposes[0]);
    let shapes = schema["properties"]["o"]["anyOf"].as_array().unwrap();
    let names: Vec<&str> = shapes
        .iter()
        .map(|s| s["properties"]["is"]["enum"][0].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Sent", "Skipped"]);
    assert_eq!(shapes[0]["required"], json!(["is", "to", "at"]));
    // What may be none takes a text or nothing, and neither input is asked for.
    let note = schema["properties"]["note"].to_string();
    assert!(note.contains("string") && note.contains("null"), "{note}");
    assert!(
        schema.get("required").is_none_or(|r| r == &json!([])),
        "{schema}"
    );
}

// ----------------------------------------------------------------- folders

#[test]
fn an_enum_and_an_fn_are_reached_from_another_folder() {
    let dir = scratch("folders");
    std::fs::create_dir_all(dir.join("model")).unwrap();
    std::fs::create_dir_all(dir.join("flows")).unwrap();
    let shapes = r#"public enum Size { Big(size: Int)  Small }

public type Report { what: Size, note: Text? }

fn size() -> Int = 100

public fn describe(s: Size) -> Text {
  match s {
    Big(size) if size > 50 => "huge {size}"
    Big(size) => "big {size}"
    Small => "small"
  }
}

public fn top() -> Int = size()
"#;
    let flow = r#"public task weigh(n: Int) -> r: model::shapes::Report {
  goal: "Weigh {n}"
  ensure r.what.is.exists
}

public workflow tell(n: Int) -> Text {
  access { decide: [owner] }
  agent: here
  on fail { retry 1 notify owner "no" abort }
  run weigh(n) -> r
  let words = model::shapes::describe(r.what)
  ensure words.exists
  return "{words} {r.note ?? "-"} {model::shapes::top()}"
}
"#;
    let main = r#"use roles { owner }
agent here { provider: http url: "http://agent.invalid" }

main(n: Int = 3) -> Text {
  access { decide: [owner] }
  run flows::count::tell(n) -> said
  let direct = match model::shapes::Big(n) {
    model::shapes::Big(size) => "big {size}"
    model::shapes::Size::Small => "small"
  }
  ensure said.exists
  return "{said} / {direct}"
}

test "a shape handed in as it travels" {
  run main() as owner
  task flows::count::weigh returns { what: { is: "Big", size: 3 } }
  expect done
  expect result == "big 3 - 100 / big 3"
}

test "a shape by its name" {
  run main(n: 200) as owner
  task flows::count::weigh returns { what: model::shapes::Big(70), note: "n" }
  expect done
  expect result == "huge 70 n 100 / big 200"
}
"#;
    std::fs::write(dir.join("model/shapes.leash"), shapes).unwrap();
    std::fs::write(dir.join("flows/count.leash"), flow).unwrap();
    std::fs::write(dir.join("main.leash"), main).unwrap();
    let path = dir.to_string_lossy().to_string();
    let p = Program::load(&path).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in p.test() {
        assert!(
            r.failures.is_empty(),
            "{}: {}",
            r.name,
            r.failures.join("\n")
        );
    }

    // What is not `public` stays in its folder: an fn, and an enum with
    // its shapes.
    std::fs::write(
        dir.join("flows/count.leash"),
        flow.replace("model::shapes::top()", "model::shapes::size()"),
    )
    .unwrap();
    let errs = Program::load(&path)
        .err()
        .expect("a private fn was reached");
    assert!(
        errs.iter()
            .any(|e| e.contains("`model::shapes::size` is private to `model::shapes`")),
        "{}",
        errs.join("\n")
    );
    std::fs::write(dir.join("flows/count.leash"), flow).unwrap();
    std::fs::write(
        dir.join("model/shapes.leash"),
        shapes
            .replace("public enum", "enum")
            .replace("public type Report { what: Size, note: Text? }", ""),
    )
    .unwrap();
    let errs = Program::load(&path)
        .err()
        .expect("a private shape was reached");
    assert!(
        errs.iter()
            .any(|e| e.contains("is private to `model::shapes`")),
        "{}",
        errs.join("\n")
    );
}
