//! What the writers of the book found surprising in the language itself,
//! each held here as it now is: the parser, the types, the methods of the
//! language and the values they give.

use leash::Program;

fn program(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")))
}

fn refused(src: &str, why: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(e) => assert!(e.iter().any(|m| m.contains(why)), "{e:?}"),
    }
}

/// Plays a program from a folder of its own: its exit code and what it said.
fn run(name: &str, src: &str) -> (Option<i32>, String) {
    let dir = std::env::temp_dir().join(format!("leash-fixes-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), src).unwrap();
    let o = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["run", ".", "--quiet", "yes"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    (
        o.status.code(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        ),
    )
}

/// What a program says, each `say` on its line; it must finish.
fn said(name: &str, src: &str) -> String {
    let (code, out) = run(name, src);
    assert_eq!(code, Some(0), "{out}");
    out
}

#[test]
fn a_word_of_the_language_names_nothing() {
    refused(
        "main {\n  let if = 1\n  say \"{if}\"\n}",
        "`if` is a reserved word",
    );
    refused(
        "main {\n  let true = 5\n  say \"{true}\"\n}",
        "`true` is a reserved word",
    );
    refused(
        "main {\n  let return = 3\n  say \"x\"\n}",
        "`return` is a reserved word",
    );
    refused(
        "fn if(n: Int) -> Int = n\nmain {\n  say \"x\"\n}",
        "`if` is a reserved word",
    );
    refused(
        "main(none: Text = \"a\") {\n  say \"x\"\n}",
        "`none` is a reserved word",
    );
    refused(
        "main {\n  for say in [1] {\n    say \"x\"\n  }\n}",
        "`say` is a reserved word",
    );
    // A word that says something only where a declaration stands is a name.
    program("main {\n  let rule = \"r\"\n  let policy = \"p\"\n  say \"{rule}{policy}\"\n}");
    // A workflow is named where no step begins.
    program("workflow ask(q: Text) -> Text {\n  return q\n}\nmain {\n  run ask(q: \"x\") -> a\n  say a\n}");
}

#[test]
fn a_tab_is_an_escape() {
    assert!(said("tab", "main {\n  say \"a\\tb\"\n}").contains("a\tb"));
    assert!(said(
        "return",
        "main {\n  say \"a\\r\\nb\".lines.len\n  say \"{\"a\\rb\".len}\"\n}"
    )
    .contains('3'));
    refused(
        "main {\n  say \"a\\qb\"\n}",
        "unknown escape in string (use \\n, \\t, \\r",
    );
}

#[test]
fn a_number_written_with_its_sign_is_one_value() {
    let out = said("abs", "main {\n  let n = 4\n  say \"{-5.abs} {-n.abs}\"\n}");
    assert!(out.contains("5 -4"), "{out}");
}

#[test]
fn say_takes_a_value_that_begins_with_a_text() {
    let out = said(
        "say",
        "main {\n  let b = \"q\"\n  say \"x\".upper\n  say \"a\" + b\n  say \"plain {b}\"\n}",
    );
    assert!(
        out.contains("X\n") && out.contains("aq\n") && out.contains("plain q"),
        "{out}"
    );
}

#[test]
fn a_method_that_takes_nothing_is_written_with_brackets_or_without() {
    let out = said(
        "brackets",
        "main {\n  let s = \"a b\"\n  say \"{s.len()} {s.words()} {s.upper()} {s.trim()} {s.lines().len} {[3, 1].sort()} {[2].first() ?? 0}\"\n}",
    );
    assert!(out.contains("3 2 A B a b 1 [1,3] 2"), "{out}");
    // A method that does not exist says what there is.
    refused(
        "main {\n  let s = \"a\"\n  say \"{s.frobnicate()}\"\n}",
        "a text has len, words, upper",
    );
}

#[test]
fn a_method_that_cannot_be_worked_out_stops_the_run_written_either_way() {
    for src in [
        "main {\n  say \"{\"x\".weekday}\"\n}",
        "main {\n  say \"{\"x\".weekday()}\"\n}",
    ] {
        let (code, out) = run("weekday", src);
        assert_ne!(code, Some(0), "{out}");
        assert!(out.contains("not a date"), "{out}");
    }
}

#[test]
fn first_last_and_int_may_be_none_and_sum_is_a_number() {
    // `T?`: held like any value that may be none.
    refused(
        "main {\n  let xs: List<Text> = []\n  say \"{xs.first.len}\"\n}",
        "`.len` is read of a Text?, which may be none",
    );
    refused(
        "main {\n  let xs: List<Int> = [1]\n  say \"{xs.last + 1}\"\n}",
        "the left of `+` may be none",
    );
    let out = said(
        "maybe",
        "main {\n  let xs: List<Text> = []\n  let ns: List<Int> = []\n  say \"{xs.first ?? \"nobody\"} {xs.last?.len ?? 0} {\"ab\".int ?? 7} {\"12\".int ?? 0} {ns.sum} {[\"a\"].at(1)}\"\n}",
    );
    assert!(out.contains("nobody 0 7 12 0 a"), "{out}");
    // A sum is never none: `??` after it has nothing to stand in for.
    refused(
        "main {\n  let ns: List<Int> = [1]\n  say \"{ns.sum ?? 0}\"\n}",
        "the left of `ns.sum ??` is an Int, which is never none",
    );
}

#[test]
fn sort_is_for_numbers_and_texts() {
    refused(
        "main {\n  say \"{[true, false].sort}\"\n}",
        "`.sort` puts numbers or texts in order, and this is a list of Bool",
    );
    refused(
        "type T { n: Int }\nmain {\n  let ts = [T { n: 2 }, T { n: 1 }]\n  say \"{ts.sort}\"\n}",
        "say by what with `.sort_by(x => ...)`",
    );
    program("type T { n: Int }\nmain {\n  let ts = [T { n: 2 }, T { n: 1 }]\n  say \"{ts.sort_by(t => t.n)}\"\n}");
}

#[test]
fn a_label_is_read_whole() {
    let out = said(
        "labelled",
        "main {\n  let mail = \"Received by: Ana\\nReceivedAt: 5\\nReceived: 2027-03-09\"\n  say \"{mail.labelled(\"Received\") ?? \"none\"} {labelled(\"Received by: Ana\", \"Received\") ?? \"none\"}\"\n}",
    );
    assert!(out.contains("2027-03-09 none"), "{out}");
}

#[test]
fn or_stands_in_for_what_exists_says_is_not_there() {
    let out = said(
        "or",
        "main {\n  let l: List<Int> = []\n  say \"{\"\".or(\"e\")} {l.or([1])} {[2].or([1])}\"\n}",
    );
    assert!(out.contains("e [1] [2]"), "{out}");
}

#[test]
fn values_of_two_kinds_are_not_added_or_listed_together() {
    refused(
        "main {\n  say \"{3 + \"a\"}\"\n}",
        "`+` cannot add an Int and a Text",
    );
    refused(
        "main {\n  let xs = [1, \"a\"]\n  say \"{xs}\"\n}",
        "a list holds one kind of value",
    );
    // Texts join; a number is written into a text.
    program("main {\n  let n = 3\n  say \"a\" + \"{n}\"\n}");
}

#[test]
fn a_record_written_with_no_type_has_the_fields_it_was_given() {
    refused(
        "main {\n  let r = { name: \"x\", n: 2 }\n  say \"{r.size}\"\n}",
        "this record has no field `size` (it has: name, n)",
    );
    let out = said("loose", "main {\n  let r = { name: \"x\", n: 2 }\n  let s = { ...r, n: 3 }\n  say \"{r.name} {s.n + 1}\"\n}");
    assert!(out.contains("x 4"), "{out}");
}

#[test]
fn what_is_said_of_a_shape_is_told_to_the_model() {
    let p = program(
        "/// what came of the letter\nenum Outcome {\n  /// it went out\n  Sent(\n    /// the address\n    to: Text\n  )\n  Skipped /// nobody to send it to\n}\nmain {\n  say \"x\"\n}",
    );
    let s = leash::expr::schema(&leash::ast::Type::Named("Outcome".into()), &p.file);
    let shapes = s["anyOf"].as_array().expect("shapes");
    assert_eq!(shapes[0]["description"], "it went out", "{s}");
    assert_eq!(
        shapes[0]["properties"]["to"]["description"], "the address",
        "{s}"
    );
    assert_eq!(shapes[1]["description"], "nobody to send it to", "{s}");
}

const VERDICT: &str = "enum Verdict {\n  Answer(reply: Text)\n  Refund(amount: Int, order: Text?)\n  Escalate(to: Text)\n}\n";

#[test]
fn a_match_that_leaves_a_shape_out_is_said_where_it_is_written() {
    refused(
        &format!("{VERDICT}fn label(v: Verdict) -> Text {{\n  let x = 1\n  match v {{\n    Answer(r) => r\n    Refund(a, _) => \"{{a}}\"\n  }}\n}}\nmain {{\n  say label(Answer(\"hi\"))\n}}\n"),
        "line 8: this `match` on a Verdict leaves out `Escalate`",
    );
}

#[test]
fn a_part_an_arm_above_took_as_none_is_there() {
    let out = said(
        "narrow",
        &format!("{VERDICT}fn label(v: Verdict) -> Text = match v {{\n  Refund(a, order: none) => \"refund {{a}}\"\n  Refund(a, order) => \"refund {{a}} of {{order.upper}}\"\n  _ => \"other\"\n}}\nfn pair(p: (Text?, Int)) -> Text = match p {{\n  (none, n) => \"{{n}}\"\n  (t, n) => \"{{t.upper}} {{n}}\"\n}}\nmain {{\n  say label(Refund(3, order: \"x\"))\n  say pair((\"a\", 2))\n}}\n"),
    );
    assert!(
        out.contains("refund 3 of X") && out.contains("A 2"),
        "{out}"
    );
    // An arm with an `if` may not have taken it.
    refused(
        &format!("{VERDICT}fn label(v: Verdict) -> Text = match v {{\n  Refund(a, order: none) if a > 2 => \"big\"\n  Refund(a, order) => \"{{order.upper}}\"\n  _ => \"other\"\n}}\nmain {{\n  say label(Refund(3, order: \"x\"))\n}}\n"),
        "`.upper` is read of a Text?",
    );
}

/// Plays `leash <command> .` in a folder of its own holding these files.
fn leash(name: &str, command: &str, files: &[(&str, &str)]) -> (Option<i32>, String) {
    let dir = std::env::temp_dir().join(format!("leash-fixes-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (path, text) in files {
        std::fs::write(dir.join(path), text).unwrap();
    }
    let o = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args([command, "."])
        .current_dir(&dir)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    (
        o.status.code(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        ),
    )
}

#[test]
fn an_approval_is_not_a_condition() {
    refused(
        "use roles { owner }\nmain {\n  ask owner -> ok: Approval { label: \"Send it?\" }\n  if ok {\n    say \"sent\"\n  } else {\n    say \"held\"\n  }\n}",
        "a rejection fails the `ask`, and what then happens is said by `on fail`",
    );
}

#[test]
fn an_agent_is_named_alone_in_a_test_too() {
    let src = "agent junior { provider: local  model: hub::text::qwen_0_5b }\nagent senior { provider: local  model: hub::text::qwen3_4b }\n\nworkflow pick(size: Int) -> Agent {\n  let chosen = if size > 1000 { senior } else { junior }\n  return chosen\n}\n\ntest \"bare\" {\n  run pick(size: 2000)\n  expect result == senior\n}\n";
    let (code, out) = leash("bare-agent", "test", &[("main.leash", src)]);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("1 test(s), 0 failed"), "{out}");
}

#[test]
fn a_task_run_by_name_has_the_defaults_of_any_task() {
    // The program's only agent does it, and the engine's own `on fail`
    // holds: three attempts, then the run fails.
    let src = "agent writer { provider: local  model: hub::text::qwen_0_5b }\n\ntask draft(topic: Text) -> note: Text {\n  goal: \"Write a note on {topic}\"\n  ensure note.contains(topic) else \"names the topic\"\n}\n\nmain(topic: Text = \"tea\") {\n  run draft(topic) -> note\n  return note\n}\n\ntest \"drafts\" {\n  run main(topic: \"tea\")\n  task draft returns \"about tea\"\n  expect done\n}\n\ntest \"fails\" {\n  run main(topic: \"tea\")\n  task draft returns \"nothing\"\n  expect failed\n}\n";
    let (code, out) = leash("run-task", "test", &[("main.leash", src)]);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("2 test(s), 0 failed"), "{out}");
    // With two agents and none named, someone must be.
    let two = src.replace(
        "agent writer {",
        "agent other { provider: local  model: hub::text::qwen_0_5b }\nagent writer {",
    );
    refused(&two, "`run draft`: the task has no agent");
}

#[test]
fn what_the_compiler_says_says_what_to_write() {
    refused(
        "agent junior { provider: anthropic model: \"m\" key: \"K\" }\nmain {\n  say \"x\"\n}",
        "written without quotes (`key: K`)",
    );
    refused(
        "agent junior { provider: anthropic model: \"m\" key: K }\nagent expert { provider: anthropic model: \"m\" key: K }\nmain(product: Text = \"x\") {\n  task hook -> h: Text {\n    by:   junior\n    goal: \"A line about {product}\"\n    best of 9 by expert \"the strongest\"\n    ensure h.words <= 12\n  }\n  return h\n}",
        "`best of 9`: a task makes 2 to 8 candidates",
    );
    match Program::parse(
        "use roles { owner }\nuse tools { calc }\npolicy {\n  approve tool_call calc by ghost\n}\nmain {\n  say \"x\"\n}",
    ) {
        Ok(_) => panic!("a role nobody declared is accepted"),
        Err(e) => assert_eq!(
            e.iter().filter(|m| m.contains("role `ghost` is not declared")).count(),
            1,
            "{e:?}"
        ),
    }
    let (code, out) = leash(
        "template",
        "check",
        &[
            ("main.leash", "import \"brief.md\" as brief(ticket: Text, team: Text)\nmain {\n  say brief(\"t\", \"x\")\n}\n"),
            ("brief.md", "Hello {ticket} from {team} and {mood}\n"),
        ],
    );
    assert_ne!(code, Some(0), "{out}");
    assert!(
        out.contains("reads `{mood}`, and is given only `ticket`, `team`"),
        "{out}"
    );
}

#[test]
fn the_first_of_a_list_of_agents_does_the_task_or_stops_the_run() {
    let src = "use roles { owner }\nagent junior { provider: local  model: hub::text::qwen_0_5b  on fail { notify owner \"x\"  abort } }\n\nworkflow go(all: List<Agent>) -> Text {\n  task t -> out: Text {\n    by: all.first\n    goal: \"g\"\n    ensure out.exists\n  }\n  return out\n}\n\ntest \"some\" {\n  run go(all: [junior])\n  task t returns \"x\"\n  expect done\n}\ntest \"none\" {\n  run go(all: [])\n  expect failed\n}\n";
    let (code, out) = leash("first-agent", "test", &[("main.leash", src)]);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("2 test(s), 0 failed"), "{out}");
}

/// `if move == Closing { ... }` asks which shape it is: the braces are the
/// block's. Where a record is meant, the block comes after it.
#[test]
fn a_shape_may_stand_right_before_a_block() {
    let src = r#"
enum Move { Go(n: Int)  Closing  Lost }
type Pair { a: Int, b: Int }
fn told(m: Move) -> Text { if m == Closing { "closed" } else if m != Lost { "open" } else { "lost" } }
main(n: Int = 1) -> Text {
  let m: Move = if n == 1 { Closing } else { Go(n) }
  let a = 1
  let b = 2
  let p = Pair { a, b }
  let same = p == Pair { a, b }
  if p == Pair { a, b } { say "the same" }
  if p == Pair { a: 1, b: 2 } && m != Lost { say "again" }
  if m == Closing { return "closed {same}" }
  let all = repeat up to 3 until last == Closing {
    let last: Move = if round == 2 { Closing } else { Lost }
    if last == Closing { yield 1  break }
    if last != Lost { }
    yield 0
  }
  return "{told(Lost)} {told(m)} {all}"
}
test "closed" { run main(n: 1)  expect result == "closed true"  expect said "the same"  expect said "again" }
test "open" { run main(n: 2)  expect result == "lost open 1" }
"#;
    let p = leash::Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in p.test() {
        assert_eq!(r.failures, Vec::<String>::new(), "{}", r.name);
    }
}
