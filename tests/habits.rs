//! What someone who knows another language writes first: the compiler points
//! at the very characters, and answers with the form Leash has for the same
//! thing. Every form it answers with is held to the compiler here too.

use leash::analyze::{analyze, Severity};
use serde_json::json;

fn scratch(name: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir()
        .join(format!("leash-habits-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

/// The first error of a program of one file: its line, its columns, and what
/// is said.
fn first(name: &str, main: &str) -> (usize, usize, usize, String) {
    let dir = scratch(name);
    std::fs::write(dir.join("main.leash"), main).unwrap();
    let report = analyze(&dir.to_string_lossy());
    let d = report
        .diagnostics
        .into_iter()
        .find(|d| d.severity == Severity::Error)
        .unwrap_or_else(|| panic!("{name}: the compiler accepts\n{main}"));
    (d.line, d.column, d.end_column, d.message)
}

/// `marked` holds one `§...§`: what the error is about. The compiler says
/// `why` of it, there and nowhere else.
fn points(name: &str, marked: &str, why: &str) {
    let from = marked.find('§').expect("a mark");
    let to = marked.rfind('§').unwrap();
    let main = marked.replace('§', "");
    let line = marked[..from].matches('\n').count() + 1;
    let column = marked[..from].rsplit('\n').next().unwrap().chars().count() + 1;
    let long = marked[from + '§'.len_utf8()..to].chars().count().max(1);
    let (l, c, e, said) = first(name, &main);
    assert!(said.contains(why), "{name}: `{why}` is not in: {said}");
    assert_eq!(
        (l, c, e),
        (line, column, column + long),
        "{name}: where `{said}` points in\n{main}"
    );
}

/// The same inside a workflow with a few names to work with.
fn in_main(name: &str, step: &str, why: &str) {
    points(
        name,
        &format!("main(n: Int = 5, xs: List<Int> = [1, 2], late: Bool = false) {{\n  {step}\n  return \"ok\"\n}}\n"),
        why,
    );
}

#[test]
fn a_habit_of_another_language_is_answered_with_the_form_of_this_one() {
    for (name, step, why) in [
        (
            "note-push",
            "§note§ seen push n",
            "a note is written with `=`, `+=` or `-=`",
        ),
        ("note-less", "§note§ left *= 2", "`note left -= 1`"),
        (
            "take-jobs",
            "§take§ jobs limit 1 -> j",
            "`for job in jobs.ready limit 1 { ... }`",
        ),
        (
            "run-on-fail",
            "run other() -> x §on§ fail { retry 1 }",
            "stands in braces after it: `run other(...) -> x { on fail { skip } }`",
        ),
        (
            "run-dotted",
            "run bank§.§settle(1) -> x",
            "`bank::settle(...)`",
        ),
        (
            "call-on-fail",
            "call pay(id: 1) -> x: Int §on§ fail { retry 1 }",
            "`call pay(...) -> x: Int? { on fail { skip } }`",
        ),
        (
            "call-nothing-on-fail",
            "call pay(id: 1) §on§ fail { retry 1 }",
            "`call pay(...) { on fail { skip } }`",
        ),
        (
            "unwrap",
            "let m = xs.first§!§ + 1",
            "read with `x ?? other`, `x?.field`",
        ),
        (
            "while",
            "§while§ n > 0 { say \"x\" }",
            "there is no `while`: `repeat until",
        ),
        (
            "again",
            "let y = 1\n  §y§ = y + 1",
            "a name is made by `let y = ...`, once",
        ),
        (
            "a-word-as-a-name",
            "§case§ = 3",
            "a name is made by `let case = ...`, once",
        ),
        (
            "arrow-after-a-loop",
            "for x in [1, 2] §->§ all { yield x }",
            "named before it: `all = for x in xs { ... }`",
        ),
        (
            "arrow-after-a-block",
            "for x in [1, 2] { yield x } §->§ all",
            "named before it: `all = for x in xs { ... }`",
        ),
        ("plus-is", "§n§ += 1", "`n` keeps the value it was given"),
        ("minus-is", "§n§ -= 1", "`n` keeps the value it was given"),
        ("plus-plus", "§n§++", "`n` keeps the value it was given"),
        ("plus-plus-value", "let y = n+§+§", "there is no `++`"),
        ("mut", "§let§ mut y = 1", "there is no `let mut`"),
        ("var", "§var§ y = 1", "there is no `var`: `let name = ...`"),
        ("no-value", "§let§ y", "`let y = ...`"),
        ("print", "§print§(\"x\")", "`say \"...\"` writes a line"),
        ("say-call", "§say§(\"x\")", "`say` takes no brackets"),
        (
            "elif",
            "if late { say \"a\" } §elif§ n > 1 { say \"b\" }",
            "`elif` is written `else if`",
        ),
        ("switch", "§switch§ n { }", "`match kind"),
        ("try", "§try§ { say \"x\" }", "on fail { skip }`"),
        (
            "catch",
            "try { say \"x\" } §catch§ { say \"y\" }",
            "`work(paid).failure` is what failed",
        ),
        ("throw", "§throw§ \"x\"", "`fail \"why\"` ends the run"),
        ("assert", "§assert§ n > 0", "`ensure n > 0 else"),
        (
            "notify",
            "§notify§(\"x\")",
            "`notify owner \"The order is out\"`",
        ),
        ("retry", "§retry§ 2", "an action of an `on fail"),
        (
            "fn-inside",
            "§fn§ f(n: Int) -> Int { n }",
            "at the top of a file",
        ),
        (
            "def-inside",
            "§def§ f(n)",
            "an `fn` is declared at the top of a file",
        ),
        (
            "comma",
            "say \"a\"§,§\n  say \"b\"",
            "no `,` stands between two steps",
        ),
        ("a-value", "§\"hello\"§", "a value is not a step"),
        ("a-method", "§xs§.first", "a value is not a step"),
        (
            "and",
            "if n > 0 §and§ late { say \"x\" }",
            "joined by `&&`, not `and`",
        ),
        (
            "or",
            "if n > 0 §or§ late { say \"x\" }",
            "joined by `||`, not `or`",
        ),
        (
            "and-in-a-list",
            "let y = [late §and§ late]",
            "`and` is written `&&`",
        ),
        ("not", "if §not§ late { say \"x\" }", "`not` is written `!`"),
        (
            "not-call",
            "if §not§(late) { say \"x\" }",
            "`not` is written `!`",
        ),
        ("in", "if n §in§ xs { say \"x\" }", "`xs.contains(x)`"),
        (
            "in-a-range",
            "if n §in§ 3..9 { say \"x\" }",
            "`3 <= n && n <= 300`",
        ),
        (
            "and-in-a-task",
            "agent: helper\n  task t -> r: Text { goal: \"g\"  ensure r.words > 3 §and§ r.words < 9 }",
            "joined by `&&`, not `and`",
        ),
        ("is", "if n §is§ 3 { say \"x\" }", "compared with `==`"),
        ("equal", "if n §=§ 3 { say \"x\" }", "compared with `==`"),
        ("triple-equal", "if n ==§=§ 3 { say \"x\" }", "no third `=`"),
        ("colon", "if n > 3§:§\n    say \"x\"", "between braces"),
        ("then", "if n > 3 §then§ { say \"x\" }", "between braces"),
        (
            "chained",
            "let y = 0 < n §<§ 10",
            "one comparison at a time",
        ),
        ("ternary", "let y = late §?§ 1 : 2", "an `if` gives a value"),
        (
            "ternary-said",
            "return late §?§ 1 : 2",
            "an `if` gives a value",
        ),
        ("index", "let y = xs§[§0]", "`xs.at(1)`, counted from 1"),
        (
            "an index in what each item becomes",
            "let y = xs.map(x => x§[§0])",
            "`xs.at(1)`, counted from 1",
        ),
        (
            "an-arm-that-does",
            "let y = match n { 1 => §task§ draft by writer { goal: \"x\" }  _ => 2 }",
            "`\"billing\" => { run bill(q) -> said  yield said }`",
        ),
        (
            "by-whom",
            "task draft -> reply: Text §by§ writer { goal: \"x\" }",
            "`task draft -> reply: Text { by: writer  goal: \"...\" }`",
        ),
        (
            "log-a-text",
            "on fail { log §\"it failed\"§ }",
            "what a person is to read is `notify owner \"...\"`",
        ),
        ("range", "let y = 1§.§.5", "`range(1, 5)`"),
        (
            "range-in-a-loop",
            "for i in 0§.§.=n { say \"{i}\" }",
            "both included",
        ),
        ("power", "let y = n *§*§ 2", "a power is `n.pow(2)`"),
        ("a-time", "let y = §5m1h§", "a duration has its larger units first"),
        ("bars", "let y = xs.map(§|§x| x + 1)", "`x => ...`"),
        ("arrow", "let y = xs.map(x §->§ x + 1)", "written with `=>`"),
        (
            "fn-value",
            "let y = xs.map(§fn§(x) { x + 1 })",
            "`x => ...`",
        ),
        ("lambda", "let y = xs.map(§lambda§ x: x + 1)", "`x => ...`"),
        (
            "block-comment",
            "§/§* a note */",
            "a comment begins with `//`",
        ),
        (
            "block-comment-after",
            "let y = n /§*§ a note */",
            "a comment begins with `//`",
        ),
        ("semicolon", "let y = 1§;§", "a step ends with its line"),
        ("hash", "§#§ a note", "a comment begins with `//`"),
        (
            "one-quote",
            "say §'§hello'",
            "between straight double quotes",
        ),
        (
            "curled-quote",
            "say §“§hello”",
            "between straight double quotes",
        ),
        (
            "one-and",
            "if late §&§ late { say \"x\" }",
            "`&&`",
        ),
        ("caret", "let y = n §^§ 2", "a power is `n.pow(2)`"),
        ("dollar", "say §$§n", "read by its name alone"),
        (
            "lock",
            "§lock§ account { say \"x\" }",
            "put the steps in `hold account(id) { ... }`",
        ),
        (
            "acquire",
            "§acquire§(account)",
            "declare `lock account(id: Text)` at the top of a file",
        ),
        (
            "unlock",
            "§unlock§ account",
            "let go of where the block of its `hold` ends",
        ),
        ("uuid-step", "§uuid§() -> id", "`let id = uuid()`"),
        (
            "index-by-text",
            "let y = xs§[§\"a\"]",
            "a value of a map `m.get(\"key\")`, and what a JSON text holds",
        ),
        ("a-day-later", "let y = today §+§ 30d", "`today.later_by(2d)`"),
        (
            "repeat-for-ever",
            "repeat §{§ say \"x\" }",
            "`repeat until done { ... }`",
        ),
        (
            "repeat-times",
            "repeat §3§ times { say \"x\" }",
            "`for i in range(1, 3) { ... }`",
        ),
        (
            "repeat-while",
            "repeat §while§ n > 0 { say \"x\" }",
            "`repeat until done { ... }`",
        ),
        (
            "parallel-for",
            "let y = §parallel§ for x in xs { yield x }",
            "`let notes = for x in xs parallel 4 { ... yield ... }`",
        ),
        (
            "parallel-for-step",
            "§parallel§ for x in xs { say \"x\" }",
            "`let notes = for x in xs parallel 4 { ... yield ... }`",
        ),
        (
            "f-text",
            "say f§\"n is {n}\"§",
            "a text takes no letter before it",
        ),
        (
            "a-choice-written-inline",
            "§kind§: \"a\" | \"b\" = task route { goal: \"x\" }",
            "`type Kind = \"new\" | \"known\"`",
        ),
        (
            "a-typed-value",
            "§size§: Int = n + 1",
            "a value is named with `let`: `let size: Int = ...`",
        ),
        (
            "task-of-nothing",
            "task hello §{§ goal: \"x\" }",
            "`task draft -> reply: Text { goal: \"...\" }`",
        ),
        (
            "instructions",
            "task hello -> a: Text { §instructions§: \"x\" }",
            "the task's `goal: \"...\"`",
        ),
        (
            "task-agent",
            "task hello -> a: Text { goal: \"x\" §agent§: w }",
            "`by: writer`",
        ),
        (
            "task-model",
            "task hello -> a: Text { goal: \"x\" §model§: \"m\" }",
            "settings of an `agent`",
        ),
        (
            "task-schema",
            "task hello -> a: Text { goal: \"x\" §output_schema§: \"m\" }",
            "stands after its name",
        ),
        (
            "task-guardrail",
            "task hello -> a: Text { goal: \"x\" §guardrail§: \"m\" }",
            "`ensure reply.words < 80 else",
        ),
    ] {
        in_main(name, step, why);
    }
}

/// A record written with no type is held to the one it is given for, as one
/// that says its type is.
/// `{}` in place of a record that is not there is no such record: what may
/// hold anything, which gives no field by its name.
#[test]
fn an_empty_record_stands_in_for_one_as_json() {
    let main = "use roles { owner }\ntype Pet { id: Int, name: Text }\ntype Few { a: Text? }\nfn look(p: Pet?) -> Json { (p ?? {}).jq(r\".name\") ?? \"-\" }\nfn few(p: Few?) -> Text { (p ?? {}).a ?? \"none\" }\n\
        main() -> Text { return \"{look(none)} {look(Pet { id: 1, name: \\\"Rex\\\" })} {few(none)}\" }\ntest \"it\" { run main() as owner  expect result == \"- Rex none\" }\n";
    let p = leash::Program::parse(main).unwrap_or_else(|e| panic!("{e:?}"));
    let failed: Vec<_> = p.test().into_iter().flat_map(|r| r.failures).collect();
    assert!(failed.is_empty(), "{failed:?}");
    let bad = main.replace(".jq(r\".name\") ?? \"-\"", ".name");
    let why = leash::Program::parse(&bad)
        .err()
        .unwrap_or_default()
        .join("\n");
    assert!(why.contains("name"), "{why}");
}

#[test]
fn a_record_of_no_type_is_held_to_the_one_it_is_given_for() {
    const HEAD: &str = r##"use roles { owner }
type Kind = "a" | "b"
type Guest { name: Text, age: Int, kind: Kind?, note: Text? }
type Party { host: Guest, others: List<Guest> }
type Box<T> { value: T }
type Loose from r"""{"type": "object", "properties": {"n": {"type": "integer"}}, "required": ["n"]}"""
signal came: Guest
queue door: Guest by name
api desk { url: "https://desk.invalid"  tool put(g: Guest) -> Text post "/g" "Puts." }
fn greet(g: Guest) -> Text { g.name }
fn opened(b: Box<Guest>) -> Int { b.value.age }
workflow one(g: Guest) -> Text { return g.name }
workflow all(gs: List<Guest>) -> Int { return gs.len }
workflow by_name(gs: Map<Text, Guest>) -> Int { return gs.len }
workflow party(p: Party) -> Int { return p.others.len }
workflow open(l: Loose) -> Int { return l.n }
"##;
    let missing = "this Guest is missing: age";
    for (name, step, why) in [
        ("run", r#"run one(§{ name: "x" }§) -> a"#, missing),
        (
            "two",
            r#"run one(§{ kind: "a" }§) -> a"#,
            "this Guest is missing: name, age",
        ),
        (
            "list",
            r#"run all([{ name: "y", age: 1 }, §{ name: "x" }§]) -> a"#,
            missing,
        ),
        (
            "map",
            r#"run by_name({ "first": §{ name: "x" }§ }) -> a"#,
            missing,
        ),
        (
            "nested",
            r#"run party({ host: { name: "y", age: 1 }, others: [§{ name: "x" }§] }) -> a"#,
            missing,
        ),
        (
            "generic",
            r#"let a = opened({ value: §{ name: "x" }§ })"#,
            missing,
        ),
        ("emit", r#"emit came(§{ name: "x" }§)"#, missing),
        (
            "call",
            r#"call put(g: §{ name: "x" }§) -> t: Text"#,
            missing,
        ),
        ("fn", r#"let a = greet(§{ name: "x" }§)"#, missing),
        ("queue", r#"add door §{ name: "x" }§"#, missing),
        ("let", r#"let a: Guest = §{ name: "x" }§"#, missing),
        ("let-maybe", r#"let a: Guest? = §{ name: "x" }§"#, missing),
        (
            "in-another",
            r#"let a = Party { host: §{ name: "x" }§, others: [] }"#,
            missing,
        ),
        (
            "type",
            r#"run one({ name: "x", age: §"9"§ }) -> a"#,
            "`age` of Guest is a Text, where an Int is expected",
        ),
        (
            "extra",
            r#"run one({ name: "x", age: 9, nte: §"y"§ }) -> a"#,
            "Guest has no field `nte` (it has: name, age, kind, note)",
        ),
        (
            "choice",
            r#"run one({ name: "x", age: 9, kind: §"c"§ }) -> a"#,
            "\"c\" is not a Kind",
        ),
        (
            "schema",
            r#"run open(§{ m: 1 }§) -> a"#,
            "this Loose is missing: n",
        ),
    ] {
        let marked = format!("{HEAD}main() -> Text {{\n  {step}\n  return \"ok\"\n}}\n");
        points(name, &marked, why);
    }
    // One that a name stands for, too.
    let bound = "main() -> Text {\n  let g = { name: \"x\" }\n  run one(g) -> a\n  return a\n}\n";
    assert!(first("bound", &format!("{HEAD}{bound}"))
        .3
        .contains(missing));
    // What is right stays right: one more field behind a name, a text that
    // the run holds to a few, what a schema says nothing of.
    let main = r#"main(k: Text = "a") -> Text {
  let g = { name: "x", age: 1, more: 2 }
  run one(g) -> a
  let h: Guest = { name: "x", age: 1, kind: k }
  run one({ ...g, age: 3 }) -> b
  run open({ n: 1, m: 2 }) -> c
  let nobody: Guest? = none
  run all([]) -> d
  run by_name({}) -> e
  return "{a} {h.name} {b} {c} {d} {e} {nobody?.name ?? "-"}"
}
test "plays" { run main() as owner  expect result == "x x x 1 0 0 -" }
"#;
    let dir = scratch("right");
    std::fs::write(dir.join("main.leash"), format!("{HEAD}{main}")).unwrap();
    let p = leash::Program::load(&dir.join("main.leash").to_string_lossy())
        .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in p.test() {
        assert!(r.failures.is_empty(), "{}", r.failures.join("\n"));
    }
}

/// `return` and `yield` take a value, and what a step gives has a name first.
#[test]
fn what_a_step_gives_has_a_name_before_it_is_returned() {
    for (name, step, why) in [
        (
            "return-try",
            "return §try§ { yield 1 } on fail { abort }",
            "`done = try { ... } on fail { ... }`, then `return done`",
        ),
        (
            "return-within",
            "return §try§ within 2s { yield 1 } on fail { abort }",
            "`done = try { ... } on fail { ... }`, then `return done`",
        ),
        (
            "return-for",
            "return §for§ x in xs { yield x }",
            "`done = for x in xs { ... yield x }`, then `return done`",
        ),
        (
            "return-race",
            "return §race§ { yield 1 } or { yield 2 }",
            "`done = race { ... }`, then `return done`",
        ),
        (
            "return-ask",
            "return §ask§ owner -> x: Text { label: \"?\" }",
            "`ask owner -> said: Text { label: \"...\" }`, then `return said`",
        ),
        (
            "return-task",
            "return §task§ t -> x: Text { }",
            "`task write -> said: Text { ... }`, then `return said`",
        ),
        (
            "yield-call",
            "ys = for x in xs { yield §call§ look(id: x) }",
            "`call look(id: 1) -> said: Text`, then `yield said`",
        ),
        (
            "return-run",
            "return §run§ part(id: 1)",
            "`run part(id: 1) -> said`, then `return said`",
        ),
    ] {
        in_main(name, step, why);
    }
}

#[test]
fn a_file_that_declares_as_another_language_does_is_answered_too() {
    let main = "main { say \"x\" }\n";
    for (name, item, why) in [
        (
            "def",
            "§def§ f(n: Int) -> Int { n }",
            "`def` is written `fn`",
        ),
        (
            "function",
            "§function§ f(n) { n }",
            "`function` is written `fn`",
        ),
        ("class", "§class§ Lead { }", "`class` is written `type`"),
        ("const", "§const§ MOST = 30", "`fn most() -> Int { 30 }`"),
        (
            "from",
            "§from§ mail import send",
            "makes public is `tasks::email::send`",
        ),
        (
            "export",
            "§export§ fn f() -> Int { 1 }",
            "`export` is written `public`",
        ),
        (
            "does-a-text",
            "agent a { provider: http url: \"http://a.invalid\" does: §\"bills\"§ }",
            "what the agent is for is said in its `system: \"...\"`",
        ),
        (
            "a-step",
            "§say§ \"x\"",
            "`say` is a step, and stands in a workflow",
        ),
        (
            "a-slip",
            "§agnet§ a { }",
            "(did you mean `agent`?), found `agnet`",
        ),
        ("a-comment", "§/§* a note */", "a comment begins with `//`"),
        (
            "float",
            "fn f(n: §Float§) -> Int { 1 }",
            "a number that need not be whole is a `Number`",
        ),
        (
            "optional",
            "fn f(n: §Optional§<Int>) -> Int { 1 }",
            "has a `?` after its type",
        ),
        (
            "mutex",
            "§mutex§ account",
            "`mutex` is written `lock`: `lock account(id: Text)`",
        ),
        (
            "a-mutex",
            "type Desk { m: §Mutex§ }",
            "type `Mutex` is not declared: to do something one run at a time",
        ),
        (
            "a-set",
            "type Desk { m: §Set§<Text> }",
            "`List<Text>` and `xs.unique`",
        ),
        (
            "a-uuid",
            "type Desk { m: §Uuid§ }",
            "an id is a `Text`, made by a step of its own, `let id = uuid()`",
        ),
        (
            "a-channel",
            "type Desk { m: §Channel§ }",
            "with a `signal`, and leaves them work in a `queue`",
        ),
        (
            "a-counter",
            "type Desk { m: §AtomicInt§ }",
            "`note sent += 1` counts every one",
        ),
        (
            "a-list-after",
            "fn f(n: Int§[§]) -> Int { 1 }",
            "`List<Int>`",
        ),
        (
            "a-list-around",
            "fn f(n: §[§Int]) -> Int { 1 }",
            "`List<Int>`",
        ),
    ] {
        points(name, &format!("{item}\n{main}"), why);
    }
    for (theirs, ours) in [
        ("String", "Text"),
        ("str", "Text"),
        ("int", "Int"),
        ("Integer", "Int"),
        ("number", "Int"),
        ("Boolean", "Bool"),
        ("bool", "Bool"),
        ("Array<Int>", "List"),
        ("Dict<Text, Int>", "Map"),
        ("HashMap<Text, Int>", "Map"),
    ] {
        let bare = theirs.split('<').next().unwrap();
        let marked = theirs.replacen(bare, &format!("§{bare}§"), 1);
        points(
            &format!("type-{bare}"),
            &format!("fn f(n: {marked}) -> Int {{ 1 }}\n{main}"),
            &format!("type `{bare}` is not declared (did you mean `{ours}`?)"),
        );
    }
}

#[test]
fn a_value_or_a_method_by_its_name_elsewhere_is_named_as_it_is_here() {
    for (name, step, why) in [
        ("null", "let y: Text? = §null§", "(did you mean `none`?)"),
        ("nil", "let y: Text? = §nil§", "(did you mean `none`?)"),
        ("True", "let y = §True§", "(did you mean `true`?)"),
        (
            "len",
            "let y = §len§(xs)",
            "it is asked of the value, `x.len`",
        ),
        (
            "length",
            "let y = §length§(xs)",
            "it is asked of the value, `x.len`",
        ),
        ("str", "let y = §str§(n)", "written in a text as `\"{x}\"`"),
        (
            "upper",
            "let y = \"a\"§.toUpperCase§()",
            "(did you mean `upper`?)",
        ),
        ("push", "let y = xs§.push§(3)", "`xs + [x]`"),
        (
            "remove",
            "let y = xs§.remove§(3)",
            "`xs.filter(x => x != y)`",
        ),
        ("put", "let y = xs§.put§(\"a\", 3)", "`m.with(\"key\", v)`"),
        (
            "get-or",
            "let y = xs§.getOrDefault§(\"a\", 3)",
            "`m.get(\"key\") ?? 0`",
        ),
        (
            "index-of",
            "let y = xs§.indexOf§(3)",
            "`xs.position(x => x == y)`",
        ),
        ("tail", "let y = xs§.tail§", "`xs.skip(1)`"),
        ("char-at", "let y = \"abc\"§.charAt§(1)", "`t.slice(2, 1)`"),
        (
            "for-each",
            "let y = xs§.forEach§(x => x)",
            "`for x in xs { ... }`",
        ),
        (
            "reduce",
            "let y = xs§.reduce§(x => x)",
            "`xs.sum_by(x => x.cents)`",
        ),
        (
            "order-by",
            "let y = xs§.order_by§(x => x)",
            "`xs.sort_by(x => x.name)`",
        ),
        (
            "strftime",
            "let y = today§.strftime§(\"%d\")",
            "`day.formatted(\"DD/MM/YYYY\")`",
        ),
        (
            "is-before",
            "let y = today§.isBefore§(today)",
            "(did you mean `is_before`?)",
        ),
        (
            "parse-json",
            "let y = \"a\"§.parse_json§()",
            "`json_at(text, \"a.b\")`",
        ),
        ("root", "let y = n§.sqrt§()", "`n.to_number.sqrt`"),
        (
            "by-chance",
            "let y = xs§.shuffle§()",
            "`let x = random(xs)`",
        ),
        (
            "group",
            "let y = xs§.groupBy§(x => x)",
            "(did you mean `group_by`?)",
        ),
        (
            "distinct",
            "let y = xs§.distinct§()",
            "(did you mean `unique`?)",
        ),
        (
            "substring",
            "let y = \"abc\"§.substring§(1, 2)",
            "(did you mean `slice`?)",
        ),
        (
            "title",
            "let y = \"abc\"§.title§()",
            "(did you mean `capitalized`?)",
        ),
        (
            "month",
            "let y = today§.month§",
            "(did you mean `month_of`?)",
        ),
        (
            "some",
            "let y = xs§.some§(x => x > 1)",
            "(did you mean `any`?)",
        ),
        (
            "days-in-order",
            "let y = today §<§ \"2027-01-01\"",
            "`a.is_before(b)`",
        ),
        (
            "new-map",
            "let y = §HashMap§()",
            "a map is written `Map {}`",
        ),
        ("new-set", "let y = §set§(xs)", "`xs.unique`"),
        (
            "new-lock",
            "let y = §Mutex§()",
            "declare `lock account(id: Text)` at the top of a file",
        ),
        ("uuid4", "let y = §uuid4§()", "`let id = uuid()`"),
        ("uuid-path", "let y = §uuid::v4§()", "`let id = uuid()`"),
        (
            "uuid-inside",
            "say \"{§uuid§()}\"",
            "a step of its own, and what it gives is kept with the run: `let id = uuid()`",
        ),
    ] {
        in_main(name, step, why);
    }
    points(
        "an-agent-asked",
        "agent a { provider: http url: \"http://a.invalid\" }\nmain { let x = §a§.ask(\"hello\") say x }\n",
        "is an agent, and is not asked for `.ask(...)`: what a model does is a task",
    );
    // A name of the program's own that is a letter away comes first.
    points(
        "own-rule",
        "rule lens(n: Int) = n > 1\nmain { if §len§(3) { say \"x\" } }\n",
        "(did you mean `lens`?)",
    );
}

/// What the values of a type that is not declared can do is not known: one
/// error says so, not one for each place they are used.
#[test]
fn a_type_that_is_not_declared_is_said_once() {
    let src = "type Lead { score: Float }\nmain(lead: Lead, xs: List<Float>) {\n  let big = lead.score > 3\n  let more = lead.score + 1\n  let first = xs.at(1)\n  say \"{big} {more} {first}\"\n}\n";
    let dir = scratch("unknown-type");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), src).unwrap();
    let report = leash::analyze::refusal(&dir.to_string_lossy(), &[]);
    let said: Vec<(usize, &str)> = report
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| (d.line, d.message.as_str()))
        .collect();
    assert!(
        said.iter()
            .all(|(l, m)| *l < 3 && m.starts_with("type `Float` is not declared")),
        "{said:?}"
    );
    assert!(!said.is_empty());
}

#[test]
fn a_word_this_program_declares_is_what_the_program_says_it_is() {
    let agent = "agent a { provider: http url: \"http://agent.invalid\" }\n";
    points(
        "own-task",
        &format!("{agent}task log(x: Text) -> y: Text {{ goal: \"{{x}}\" }}\nmain {{\n  agent: a\n  §log§(\"x\")\n}}\n"),
        "`log(...)` is played by `run`: `run log(...) -> result`",
    );
    points(
        "own-fn",
        "fn twice(n: Int) -> Int { n * 2 }\nmain {\n  §twice§(3)\n}\n",
        "`let result = twice(...)`",
    );
    // Words of other languages that are not reserved in this one.
    let dir = scratch("own-words");
    std::fs::write(
        dir.join("main.leash"),
        "fn function(n: Int) -> Int { n }\nfn lambda(n: Int) -> Int { n }\nmain {\n  let print = function(1)\n  let log = lambda(print)\n  let null = [print log]\n  if function(2) > 1 { say \"{null} {log}\" }\n}\n",
    )
    .unwrap();
    let report = analyze(&dir.to_string_lossy());
    assert_eq!(
        report.count(Severity::Error),
        0,
        "{:?}",
        report
            .diagnostics
            .iter()
            .map(|d| &d.message)
            .collect::<Vec<_>>()
    );
    points(
        "nobodys",
        "main {\n  §welcome§(3)\n}\n",
        "`call welcome(...) -> result: Type` a tool",
    );
}

#[test]
fn a_bracket_left_open_is_what_is_pointed_at() {
    // The brace of the `if`, not that of `main`: the last `}` stands where
    // `main` begins.
    points(
        "a-brace",
        "main(n: Int = 1) {\n  if n == 1 §{§\n    say \"x\"\n}\n",
        "this `{` is never closed",
    );
    points(
        "the-last-brace",
        "main(n: Int = 1) §{§\n  if n == 1 {\n    say \"x\"\n  }\n",
        "this `{` is never closed",
    );
    points(
        "a-parenthesis",
        "main {\n  let x = §(§1 + 2 }\n",
        "this `(` is never closed (expected `)`, found `}`)",
    );
    points(
        "a-line-below",
        "main {\n  let x = (1 + 2\n  §say§ \"{x}\"\n}\n",
        "expected `)`, found `say` (the `(` of line 2 is still open)",
    );
    points(
        "a-call-below",
        "main {\n  let x = range(1, 2\n  §let§ y = 3\n}\n",
        "found `let` (the `(` of line 2 is still open)",
    );
    points(
        "one-too-many",
        "main {\n  let x = (1 + 2)§)§\n}\n",
        "this `)` closes nothing",
    );
    points(
        "a-brace-too-many",
        "main { say \"x\" }\n§}§\n",
        "this `}` closes nothing",
    );
    points(
        "after-the-end",
        "main {\n  say \"x\"\n}\n  §say§ \"y\"\n}\n",
        "a `}` above closed the workflow too soon",
    );
}

#[test]
fn a_line_left_unfinished_is_not_read_into_the_next_one() {
    points(
        "a-let",
        "main {\n  let x =\n  §say§ \"x\"\n}\n",
        "expected a value, found `say`",
    );
    points(
        "a-sum",
        "main {\n  let x = 1 +\n  §return§ \"x\"\n}\n",
        "expected a value, found `return`",
    );
    points(
        "two-lets",
        "main {\n  let x =\n  §let§ y = 1\n}\n",
        "expected a value, found `let`",
    );
}

#[test]
fn a_text_left_open_is_pointed_at_where_it_opens() {
    points(
        "a-quote",
        "main {\n  let x = §\"§abc\n  say \"{x}\"\n  say \"y\"\n}\n",
        "unterminated string: no `\"` closes this text on its line",
    );
    // What is odd further down is odd because of it.
    points(
        "odd-below",
        "main {\n  let x = §\"§abc\n  say \"don't\"\n}\n",
        "unterminated string",
    );
    points(
        "the-last-one",
        "main {\n  say §\"§abc\n}\n",
        "unterminated string",
    );
    points(
        "three-quotes",
        "main {\n  say §\"\"\"§abc\n}\n",
        "closed with three",
    );
    points(
        "an-escape",
        "main {\n  say \"a §\\d§ b\"\n}\n",
        "unknown escape",
    );
    // A text that does hold several lines is one, whatever is wrong below.
    points(
        "several-lines",
        "main {\n  let x = \"a\n b\"\n  let y = 1§;§\n}\n",
        "unexpected character `;`",
    );
}

#[test]
fn what_is_wrong_inside_a_text_is_pointed_at_in_the_text() {
    points(
        "a-value",
        "main(n: Int = 1) {\n  say \"é {n +§}§ and {n}\"\n}\n",
        "found the end of `{n +}`",
    );
    points(
        "a-character",
        "main(n: Int = 1) {\n  say \"{n} {n §;§ 2}\"\n}\n",
        "unexpected character `;`",
    );
    points(
        "a-habit",
        "main(n: Int = 1) {\n  say \"{n} {n > 1 §?§ 2 : 3}\"\n}\n",
        "an `if` gives a value",
    );
    points(
        "a-line-of-several",
        "main(n: Int = 1) {\n  say \"\"\"\n    one\n    two {n *§*§ 2}\n  \"\"\"\n}\n",
        "a power is `n.pow(2)`",
    );
    points(
        "a-text-in-a-text",
        "main(n: Int = 1) {\n  say \"a {\"b {n *§*§ 2}\"}\"\n}\n",
        "a power is `n.pow(2)`",
    );
}

/// Every form an answer gives, in programs the compiler accepts.
#[test]
fn every_form_the_compiler_answers_with_is_one_it_accepts() {
    let dir = scratch("forms");
    std::fs::create_dir_all(dir.join("tasks")).unwrap();
    std::fs::write(
        dir.join("tasks/email.leash"),
        "public fn send(n: Int) -> Int { n }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("main.leash"),
        r#"use roles { owner }
agent a { provider: http url: "http://agent.invalid" on fail { retry 2 notify owner "x" abort } }
agent writer { provider: http url: "http://agent.invalid" does: text system: "You write the notes of a shop." }
tools shop {
  url: "http://shop.invalid"
  tool ping(input: Int) -> Text "Says that it is there."
}
signal answered: Int
lock account(id: Text)
lock gpu at most 2
type Lead { name: Text, note: Text?, cents: Int }
impl Lead { fn label(self) -> Text { self.name } }
fn most() -> Int { 30 }
fn lead_of(name: Text) -> Lead { Lead { name, note: none, cents: 0 } }
fn twice(n: Int) -> Int { n * 2 }
task welcome(name: Text) -> note: Text { goal: "greet {name}" ensure note.words < 30 else "short" }
workflow count(n: Int) -> Int { return n }

main(n: Int = 5, xs: List<Int> = [1, 2], kind: Text = "a", late: Bool = false, m: Map<Text, Int>) {
  agent: a
  notes { sent: Int = 0 }
  let id = uuid()
  hold account(id) { let held_by = "{id}" }
  hold gpu { say held_by }
  note sent += 1
  let none_yet: Map<Text, Int> = Map {}
  let prices = Map { "nord": 1200 }
  let once: List<Int> = xs.unique
  for x in xs { say "{x}" }
  tries = repeat until n > 3 { yield n }
  match kind { "a" => { say "a" }, _ => { say "b" } }
  let next = n + 1
  notes = for x in xs parallel 4 { yield x }
  for i in range(1, 3) { say "{i}" }
  repeat until done { let done = n > 3 }
  repeat up to 5 until done { let done = n > 3 }
  let day = today
  let later = day.add_days(30)
  let moment = started
  let sooner = [moment.add_hours(-2), moment.add_minutes(30)].sort
  if day.days_until(later) > 0 && moment.minutes_until(started) > 0 { say "later" }
  let rate = json_at(kind, "a.b")
  let age = lead_of("x").note ?? "none"
  task draft -> reply: Text { by: writer tools: [ping] goal: "..." ensure reply.words < 80 else "under 80 words" }
  let when = if late { "soon" } else { "now" }
  if n > 9 { fail "nothing to send" } else if n > 8 { say "x" }
  ensure n > 0 else "n is over zero"
  let inside = 0 < n && n < 10 || !late
  let one = [xs.at(1), n.pow(2), most(), twice(n), tasks::email::send(n)] + [xs.len]
  let more = xs.map(x => x + 1)
  let held = xs.contains(n)
  let found = m.get("key")
  let less = xs.filter(x => x != n)
  let other = m.with("key", n).without("key").get("key") ?? 0
  let where_it_is = [kind.find("a"), xs.position(x => x == n)]
  let leads = [Lead { name: "x", note: none, cents: 3 }]
  let rest = leads.skip(1)
  let letters = kind.to_chars + [kind.slice(2, 1)]
  let comes_to = [leads.sum_by(x => x.cents), leads.count(x => x.cents > 0)]
  let most_of_them = leads.max_by(x => x.cents)
  let named = leads.map(x => x.name).join(", ")
  let in_order = [leads.sort_by(x => x.name), leads.sort_by(x => x.name).reverse]
  let shown = day.formatted("DD/MM/YYYY")
  let digits = [n.to_number.fixed(2), n.to_number.grouped(2)]
  let root = n.to_number.sqrt
  let sent_on = match kind { "billing" => { run count(n) -> said  yield said } _ => { yield 2 } }
  let up = kind.upper
  let nothing: Text? = none
  let lead = Lead { name: "x", note: none, cents: 0 }
  run welcome(kind) -> note
  run count(n) -> counted
  call ping(input: n) -> pong: Text
  emit answered(n)
  wait 5m
  wait for signal answered timeout 3d -> answer
  spawn count(n) -> child
  start count(n) -> job
  await job -> counted_too
  return "{note} {lead.label()}"
  on finalize { log done }
}
"#,
    )
    .unwrap();
    let report = analyze(&dir.to_string_lossy());
    let errors: Vec<_> = report
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| format!("{}:{}: {}", d.line, d.column, d.message))
        .collect();
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

/// `(did you mean ...)` is a fix an editor offers: here it puts the type
/// right in one move.
#[test]
fn an_editor_is_told_the_place_and_offered_the_fix() {
    let dir = scratch("editor");
    let main = "main(name: String = \"a\") {\n  say name\n}\n";
    std::fs::write(dir.join("main.leash"), main).unwrap();
    let uri = leash::lsp::uri_of(&dir.join("main.leash"));
    let ask = |id: u32, method: &str, params: serde_json::Value| {
        let body =
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string();
        format!("Content-Length: {}\r\n\r\n{body}", body.len())
    };
    let range = json!({"start": {"line": 0, "character": 11}, "end": {"line": 0, "character": 17}});
    let input = ask(1, "initialize", json!({"capabilities": {}}))
        + &ask(
            2,
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "text": main}}),
        )
        + &ask(
            3,
            "textDocument/codeAction",
            json!({"textDocument": {"uri": uri}, "range": range, "context": {"diagnostics": [
                {"range": range, "message": "type `String` is not declared (did you mean `Text`?)"}
            ]}}),
        )
        + &ask(4, "shutdown", json!(null))
        + &ask(5, "exit", json!(null));
    use std::io::Write;
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .arg("lsp")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let out = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.contains("type `String` is not declared (did you mean `Text`?)"),
        "{out}"
    );
    assert!(out.contains("\"newText\":\"Text\""), "{out}");
}

/// A workflow and a tool are steps, whichever way another language would
/// call them: with names, without, by the name of the tool's set.
#[test]
fn a_workflow_or_a_tool_called_as_a_function_is_answered_with_its_step() {
    let around = |step: &str| {
        format!(
            "api shop {{\n  url: \"http://x.example\"\n  tool look_up(order: Text) -> Text get \"/orders/{{order}}\" \"Read an order.\"\n}}\n\nworkflow greet(name: Text, loud: Bool = false) -> Text {{ return \"hi {{name}}\" }}\n\nworkflow main() -> Text {{\n  {step}\n  return a\n}}\n"
        )
    };
    let run = "`greet` is a workflow, and is started by a step of its own: `run greet(name: ..., loud: ...) -> result`, then `result`";
    let call = "`look_up` is a tool, and is called by a step of its own: `call look_up(order: ...) -> result: Text`, then `result`";
    for (name, step, why) in [
        ("wf-named", "let a = §greet§(name: \"Ana\")", run),
        ("wf-given", "let a = §greet§(\"Ana\")", run),
        ("tool-named", "let a = §look_up§(order: \"A-17\")", call),
        ("tool-given", "let a = §look_up§(\"A-17\")", call),
        (
            "call-of-a-set",
            "§call§ shop.look_up(order: \"A-17\") -> a: Text",
            "a step calls a tool by its own name: `call look_up(...)`. `shop.look_up` is how a policy speaks of it",
        ),
        (
            "call-in-a-set",
            "§call shop::look_up§(order: \"A-17\") -> a: Text",
            "a step calls a tool by its own name, `call look_up(...)`",
        ),
        (
            "typed-run",
            "run greet(name: \"Ana\") -> a§:§ Text",
            "`greet` says what type it gives: here its result has a name and no type, `-> a`",
        ),
    ] {
        points(name, &around(step), why);
    }
    // By the name of its set, the compiler says so and no more.
    let dir = scratch("tool-of-a-set");
    let main = around("let a = shop.look_up(\"A-17\")");
    std::fs::write(dir.join("main.leash"), main).unwrap();
    let said: Vec<String> = analyze(&dir.to_string_lossy())
        .diagnostics
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| d.message)
        .collect();
    assert_eq!(said, [call]);
    // And what it answers with is right.
    for (name, step) in [
        ("run-right", "run greet(name: \"Ana\", loud: true) -> a"),
        ("call-right", "call look_up(order: \"A-17\") -> a: Text"),
    ] {
        let dir = scratch(name);
        std::fs::write(dir.join("main.leash"), around(step)).unwrap();
        let errors: Vec<String> = analyze(&dir.to_string_lossy())
            .diagnostics
            .into_iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| d.message)
            .collect();
        assert_eq!(errors, Vec::<String>::new(), "{name}");
    }
}

/// What people wrote who had the book and no more.
#[test]
fn branches_and_waits_side_by_side() {
    let around =
        |body: &str| format!("signal go: Text\n\nmain() {{\n  {body}\n  return \"ok\"\n}}\n");
    for (name, body, why) in [
        (
            "wait-in-and",
            "parallel { say \"one\" } and { §wait for signal go§ -> g  say \"two\" }",
            "`wait for signal go timeout 3d -> g`",
        ),
        (
            "wait-first",
            "parallel { §wait for signal go§ where go == \"x\" -> g  say \"wait for signal go\" } and { say \"two\" }",
            "a wait for a signal has an end",
        ),
        (
            "wait-named",
            "parallel a { say \"wait for signal go\"  §wait for signal go§ -> g } and b { say \"two\" }",
            "with `stop a`",
        ),
        (
            "branches-inside",
            "parallel {\n    §money§ { say \"one\" }\n  }",
            "`parallel money { ... } and other { ... }`",
        ),
        (
            "branches-as-fields",
            "parallel {\n    §other§: { say \"one\" }\n  }",
            "`parallel other { ... } and third { ... }`",
        ),
        (
            "branches-after-a-step",
            "parallel {\n    if true { say \"one\" }\n    §money§ { say \"two\" }\n  }",
            "each branch of a `parallel` is in braces of its own",
        ),
        (
            "ways-with-names",
            "race {\n    §fast§ { say \"one\" }\n  }",
            "`race { ... } or { ... }`",
        ),
        (
            "no-branch",
            "parallel { for x in [1, 2] { §money§ { say \"one\" } } } and { say \"two\" }",
            "expected a step",
        ),
    ] {
        points(name, &around(body), why);
    }
    // The forms that are told of are ones it takes.
    for body in [
        "parallel money { say \"one\" } and other { say \"two\" }",
        "x = race { wait 1s  yield \"a\" } or { wait 2s  yield \"b\" }  say x",
    ] {
        let dir = scratch("branches-right");
        std::fs::write(dir.join("main.leash"), around(body)).unwrap();
        let report = analyze(&dir.to_string_lossy());
        let wrong = report
            .diagnostics
            .iter()
            .find(|d| d.severity == Severity::Error);
        assert!(wrong.is_none(), "{body}: {wrong:?}");
    }
}

#[test]
fn what_the_sixth_readers_wrote() {
    for (name, src, why) in [
        (
            "body-after-equals",
            "fn f(n: Int) -> Int = §{§ let m = n + 1  m }\nmain() { return \"{f(1)}\" }\n",
            "the body of `fn f` stands between braces with no `=` before them",
        ),
        (
            "typed-let-in-fn",
            "fn f(n: Int) -> Int {\n  §let§ m: Int = n + 1\n  m\n}\nmain() { return \"{f(1)}\" }\n",
            "a `let` has no type written, it has its value's: `let m = ...`",
        ),
    ] {
        points(name, src, why);
    }
    for (name, src, why) in [
        (
            "typed-race",
            "main() {\n  let x: Text = race { wait 1s  yield \"a\" } or { wait 2s  yield \"b\" }\n  return x\n}\n",
            "what `race` gives has no type written, it has that of what is handed out with `yield`: `x = race { ... }`",
        ),
        (
            "typed-loop",
            "main() {\n  x: List<Int> = for i in [1, 2] { yield i }\n  return \"{x.len}\"\n}\n",
            "what `for` gives has no type written",
        ),
        (
            "style-sheet",
            "main() { return \"<style>p { color: red; }</style>\" }\n",
            "a brace meant as itself is written `\\{`, and in a raw text",
        ),
        (
            "a-record-by-place",
            "type R { a: Int }\nmain(rs: List<R> = []) {\n  for (n, item) in rs { say \"{n}\" }\n  return \"x\"\n}\n",
            "`.0` reads a part of a tuple, and this is",
        ),
    ] {
        let said = first(name, src).3;
        assert!(said.contains(why), "{name}: `{why}` is not in: {said}");
    }
}

#[test]
fn what_the_ninth_readers_wrote() {
    for (name, src, why) in [
        (
            "a-setting-at-the-top",
            "§let§ FEEDS = [\"a\", \"b\"]\nmain() { for f in FEEDS { say f } }\n",
            "`fn feeds() -> List<Text> = ...`",
        ),
        (
            "a-named-signal",
            "§signal§ \"message.received\" { text: Text }\nmain() { return \"x\" }\n",
            "a signal is named by a word, and says what it carries: `signal message_received: Message`",
        ),
        (
            "a-workflows-time",
            "main() {\n  §timeout§: 12h\n  return \"x\"\n}\n",
            "`try within 30m { ... } on fail { abort }`",
        ),
        (
            "a-function-that-returns",
            "fn half(n: Int) -> Int { §return§ n / 2 }\nmain() { return \"{half(4)}\" }\n",
            "an `fn` gives the value it ends with, so write that value alone",
        ),
        (
            "a-function-that-returns-a-list",
            "fn pair(n: Int) -> List<Int> { §return§ [1, n] }\nmain() { return \"{pair(4).len}\" }\n",
            "an `fn` gives the value it ends with, so write that value alone",
        ),
        (
            "brackets-in-a-test",
            "main() -> List<Int> { return [1, 2] }\ntest \"x\" {\n  run main()\n  expect result§[§1] == 1\n}\n",
            "an item of a list is `xs.at(1)`",
        ),
    ] {
        points(name, src, why);
    }
    // A list in capitals, and brackets after `say`: both are read as written.
    for src in [
        "main(a: List<Text> = [\"x\"], b: List<Text> = []) { say (a + b).join(\", \")  return \"x\" }\n",
        "main(FEEDS: List<Text> = [\"x\"]) { for f in FEEDS { say f }  return \"x\" }\n",
    ] {
        if let Err(e) = leash::Program::parse(src) {
            panic!("{src}{}", e.join("\n"));
        }
    }
}

#[test]
fn what_the_eighteenth_readers_wrote() {
    for (name, src, why) in [
        (
            "a-wait-for-two-signals",
            "signal paid: Text\nsignal gone: Text\nmain() { wait for signal paid and gone timeout 2d -> x  §return§ \"x\" }\n",
            "each signal it waits for has a name, in the order they are named: `wait for signal paid and gone ... -> a, b`",
        ),
        (
            "a-wait-for-one-of-two-signals",
            "signal paid: Text\nsignal gone: Text\nmain() { wait for signal paid §or§ gone timeout 2d -> x  return \"x\" }\n",
            "the first of several signals is a `race`: `race { wait for signal paid -> a ... } or { wait for signal gone -> b ... }`; each of them as it comes, a `listen`",
        ),
        (
            "a-client-written-out",
            "api s { url: \"https://s.example\" oauth { token: \"https://s.example/t\" §client:§ \"my-app\" secret: S_SECRET }  tool x() -> Text reads get \"/x\" \"x\" }\nmain() { return \"x\" }\n",
            "`client:` names the environment variable that holds it, written without quotes (`client: MY_CLIENT`)",
        ),
        (
            "a-header-of-tool-servers",
            "§api§ s { url: \"https://s.example\" headers { \"MCP-Protocol-Version\": \"1\" }  tool x() -> Text reads get \"/x\" \"x\" }\nmain() { return \"x\" }\n",
            "such a server is a `tools name { url: ... }`",
        ),
        (
            "a-shape-that-is-marked",
            "enum Turn { Spoke(words: Text §untrusted§) }\nmain() { return \"x\" }\n",
            "with the mark on a field of the `type Message { words: Text untrusted }`",
        ),
        (
            "an-item-among-arguments",
            "fn tone(who: Text) -> Text = \"as {who}\"\nmain() { let xs = [\"Ana\"]  return tone(xs§[§0]) }\n",
            "an item of a list is `xs.at(1)`, counted from 1",
        ),
        (
            "a-limit-on-a-list",
            "main(n: Int = 2) { for i in [1, 2] §limit§ n { say \"{i}\" }  return \"x\" }\n",
            "of a list, the first are a list of their own: `for i in items.take(20)`",
        ),
        (
            "a-step-among-actions",
            "agent a { provider: http url: \"http://a.invalid\" }\nmain() -> Text { before task { §let§ x = 1 }  task t -> y: Text { by: a goal: \"g\" ensure y.len > 0 }  return y }\n",
            "`let` is a step, and here stand actions: `log`, `notify`",
        ),
        (
            "something-said-among-actions",
            "agent a { provider: http url: \"http://a.invalid\" }\nmain() -> Text { task t -> y: Text { by: a goal: \"g\" ensure y.len > 0  on fail { §say§ \"oh\"  skip } }  return y }\n",
            "`say` is a step, and here stand actions: a person is told with `notify owner \"...\"`",
        ),
    ] {
        points(name, src, why);
    }
    let (.., said) = first(
        "a-schema-at-an-address",
        "type T from \"https://s.example/t.json\"\nmain() { return \"x\" }\n",
    );
    assert!(
        said.contains("https://s.example/t.json is not fetched: `leash fetch` reads it"),
        "{said}"
    );
    let (.., said) = first(
        "a-name-in-a-try",
        "use roles { owner }\nmain() -> Text { try { ask owner -> found: Text { label: \"x\" } } on fail { skip }  return found }\n",
    );
    assert!(
        said.contains("`found` is given inside a `try`") && said.contains("`found = try {"),
        "{said}"
    );
}

/// What a feed holds is as much from outside as the feed.
#[test]
fn an_element_of_an_untrusted_document_is_untrusted() {
    let program = |to: &str| {
        format!(
            "use roles {{ owner }}\napi web {{ url: \"https://w.example\"  tool feed() -> Text untrusted reads get \"/feed\" \"A feed.\" }}\napi mail {{ url: \"https://m.example\"  tool send(to: Text) -> Text post \"/send\" \"Sends.\" }}\nagent a {{ provider: anthropic  model: \"claude-haiku-5-5\" }}\nmain() {{\n  call feed() -> f: Text\n  let to = {to}\n  task t -> x: Text {{ by: a  goal: \"Write to {{to}}\"  tools: [send]  ensure x != \"\" }}\n  return x\n}}\n"
        )
    };
    let said = |to: &str| {
        let dir = scratch("untrusted-elements");
        std::fs::write(dir.join("main.leash"), program(to)).unwrap();
        let report = analyze(&dir.to_string_lossy());
        (report.diagnostics.iter().map(|d| d.message.clone())).collect::<Vec<_>>()
    };
    let plain = said("\"ana\"");
    assert!(plain.iter().all(|m| !m.contains("untrusted")), "{plain:?}");
    for to in [
        "f",
        "f.element(\"to\") ?? \"\"",
        "f.attribute(\"a\", \"to\") ?? \"\"",
        "f.elements(\"to\").join(\", \")",
        "f.pieces(9, 2).join(\" \")",
    ] {
        let m = said(to);
        assert!(m.iter().any(|m| m.contains("untrusted")), "{to}: {m:?}");
    }
}

/// Why something failed may be the words of the service that failed: an item
/// set aside, a workflow run in it, and an `undo` are read so.
#[test]
fn the_reason_of_a_failure_is_from_outside_where_the_service_is() {
    let said = |steps: &str| {
        let dir = scratch("untrusted-reasons");
        let program = format!(
            "use roles {{ owner }}\napi web {{\n  url: \"https://w.example\"\n  tool feed(n: Int) -> Text untrusted get \"/feed/{{n}}\" \"A feed.\"\n  tool ours(n: Int) -> Text get \"/ours/{{n}}\" \"Ours.\"\n}}\napi mail {{ url: \"https://m.example\"  tool send(to: Text) -> Text post \"/send\" \"Sends.\" }}\nworkflow one(n: Int) -> Int {{\n  call feed(n: n) -> f: Text\n  if f.len > 9 {{ fail \"too long\" }}\n  return f.len\n}}\nmain() {{\n{steps}\n}}\n"
        );
        std::fs::write(dir.join("main.leash"), program).unwrap();
        let report = analyze(&dir.to_string_lossy());
        let errors = report.diagnostics.into_iter();
        let errors = errors.filter(|d| d.severity == Severity::Error);
        errors.map(|d| d.message).collect::<Vec<_>>()
    };
    let lost = "  for (n, why) in lost { call send(to: why) -> x: Text }\n  return \"{got.len}\"";
    for steps in [
        format!("  got = for n in [1, 2] isolated as lost {{ call feed(n: n) -> f: Text  yield f }}\n{lost}"),
        format!("  got = for n in [1, 2] isolated as lost {{ run one(n) -> f  yield f }}\n{lost}"),
        "  undo { call send(to: failure_reason) -> x: Text }\n  call feed(n: 1) -> f: Text\n  return \"{f.len}\"".into(),
        "  got = race isolated as lost { call feed(n: 1) -> f: Text  yield f.len } or { wait 5s  yield 2 }\n  for (n, why) in lost { call send(to: why) -> x: Text }\n  return \"{got}\"".into(),
    ] {
        let m = said(&steps);
        assert!(
            m.iter().any(|m| m.contains("which may be the words of the answer of `web.feed`")),
            "{steps}\n{m:?}"
        );
    }
    // What the program does not call untrusted fails with words of its own.
    for steps in [
        format!("  got = for n in [1, 2] isolated as lost {{ call ours(n: n) -> f: Text  yield f }}\n{lost}"),
        format!("  call feed(n: 1) -> before: Text\n  got = for n in [1, 2] isolated as lost {{ call ours(n: n) -> f: Text  yield f }}\n{lost}"),
        "  undo { if stopped { call send(to: \"ana\") -> x: Text } }\n  call feed(n: 1) -> f: Text\n  return \"{f.len}\"".into(),
    ] {
        assert_eq!(said(&steps), Vec::<String>::new(), "{steps}");
    }
}

/// What fresh readers of the book wrote first, and were answered badly.
#[test]
fn a_line_in_the_wrong_place_is_answered_with_its_own() {
    let agents = "agent a { provider: anthropic  model: \"m\"  key: K }\n\
                  agent b { provider: anthropic  model: \"m\"  key: K }\n";
    let done = "\nmain() { return \"ok\" }\n";
    for (name, src, why) in [
        (
            "door-at-the-top",
            "§expose§ \"/x\" as owner { describe: \"x\" }",
            "`expose` stands inside the workflow it opens",
        ),
        (
            "route-at-the-top",
            "§route§ post \"/x\" as owner { open: yes }",
            "`route` stands inside the workflow it opens",
        ),
        (
            "page-at-the-top",
            "§page§ \"/x\" as owner",
            "a page is what a workflow's `expose` or `route` shows",
        ),
        (
            "access-at-the-top",
            "§access§ { run: [owner] }",
            "`access` is a setting of a workflow",
        ),
        (
            "schedule-at-the-top",
            "§schedule§ cron \"0 9 * * *\" as owner",
            "`schedule` stands inside the workflow it begins",
        ),
        (
            "memory-with-braces",
            "§memory§ news { x: Text }",
            "`memory cases: Case by id`",
        ),
        (
            "enum-of-words",
            "enum Kind §=§ \"new\" | \"known\"",
            "`type Kind = \"new\" | \"known\"`",
        ),
        (
            "token-in-hand",
            "api s { url: \"https://x.example\"  oauth { token: §TOK§ }  tool look(q: Text) -> Text reads get \"/x\" \"Looks.\" }",
            "A token you already hold is a key: `key: THE_VARIABLE`",
        ),
        (
            "agent-by-a-match",
            "workflow w(s: Text) -> Text { agent: §match§ s { \"x\" => a, else => b }  return s }",
            "`let who: Agent = match kind",
        ),
        (
            "worker-by-a-match",
            "workflow w(s: Text) -> Text { t: Text = task go { by: §match§ s { \"x\" => a, else => b }  goal: \"g\"  ensure t.exists }  return t }",
            "`let who: Agent = match kind",
        ),
        (
            "signal-when",
            "signal news: Text\nworkflow w() -> Text { on signal news §when§ news == \"a\"  return \"x\" }",
            "`on signal news as owner skip s when",
        ),
    ] {
        points(name, &format!("{agents}{src}{done}"), why);
    }
    in_main(
        "timeout-with-a-colon",
        "ask owner -> ok: Approval { label: \"Go?\"  timeout§:§ 24h }",
        "`timeout 24h then abort`",
    );
    in_main(
        "recall-all",
        "§recall§ cases all -> old",
        "`recall cases top 100 -> last`",
    );
    for (step, why) in [
        (
            "§remember§ loans { who: \"a\"  state: \"open\" }",
            "`remember loans(id) { state: \"open\" }`",
        ),
        ("§forget§ loans", "`forget loans(id)`"),
        ("§recall§ loans", "`recall loans(id) -> known`"),
    ] {
        let src = format!("use roles {{ owner }}\ntype Loan {{ who: Text  state: Text }}\nmemory loans: Loan by who {{ erase on request }}\nmain {{\n  {step}\n  say \"a\"\n}}\n");
        points("memory-of-whom", &src, why);
    }
    points(
        "queue-with-braces",
        "§queue§ jobs(id) { id: Text  what: Text }\n",
        "`queue jobs: Job by id`",
    );
}

/// What did not happen, in a test.
#[test]
fn what_did_not_happen_is_said_with_a_mark() {
    for no in ["no", "not", "never"] {
        points(
            "expect-not",
            &format!("main {{ say \"a\" }}\ntest \"t\" {{\n  run main()\n  expect §{no}§ said \"b\"\n}}\n"),
            "`expect !said ...`",
        );
    }
}

/// Steps under the words other tools have for them, and a step taken for a value.
#[test]
fn a_step_by_another_name_is_told_its_own() {
    for (name, step, why) in [
        (
            "ask-a-text",
            "ask owner §\"Go?\"§",
            "`ask owner -> answer: Text { label: \"Go?\" }`",
        ),
        (
            "ask-nobody",
            "ask §\"Go?\"§ -> ok: Text",
            "`ask owner -> answer: Text { label: \"Go?\" }`",
        ),
        (
            "ask-with-no-type",
            "ask owner -> ok §{§ label: \"Go?\" }",
            "`ask owner -> ok: Text { ... }`",
        ),
        (
            "let-ask",
            "let ok = ask §owner§ \"Go?\"",
            "with no `let`: `ask owner -> ok: Text { label: \"Go?\" }`",
        ),
        (
            "let-call",
            "let ok = call §find§(q: \"a\")",
            "with no `let`: `call find(...) -> ok: Text`",
        ),
        (
            "let-wait",
            "let ok = wait §for§ signal told timeout 2d",
            "`wait for signal told timeout 2d -> ok`",
        ),
        ("sleep", "§sleep§ 5s", "`wait 5s`"),
        (
            "approve",
            "§approve§ owner \"Pay?\"",
            "`ask owner -> paid: Approval",
        ),
        (
            "prompt",
            "§prompt§ helper \"Hello\"",
            "an agent works at a `task`",
        ),
        ("send", "§send§ told(\"a\")", "`emit order_paid(id)`"),
    ] {
        in_main(name, step, why);
    }
}

/// What is said of a tool of an `api`, in the wrong place.
#[test]
fn the_marks_of_a_tool_have_their_places() {
    let api =
        |tool: &str| format!("api shop {{\n  url: SHOP_URL\n  {tool}\n}}\nmain {{ say \"a\" }}\n");
    points(
        "place-after-default",
        &api("tool find(id: Text, lang: Text = \"en\" §as§ header \"X-Lang\") -> Json get \"/{id}\" \"Finds.\""),
        "`lang: Text as header \"X-Lang\" = \"en\"`",
    );
    points(
        "fails-in-braces",
        &api("tool find(id: Text) -> Json get \"/{id}\" \"Finds.\" §{§ fails 409 as ok }"),
        "right after the tool, with no braces",
    );
}

/// The parts of a failure, by what another would call them.
#[test]
fn the_kind_of_a_failure_is_failure_itself() {
    for name in ["failure_kind", "failure_type"] {
        let program = format!(
            "use roles {{ owner }}\nworkflow go() -> Text {{\n  on fail {{ notify owner \"{{{name}}}\"  abort }}\n  return \"a\"\n}}\n"
        );
        let said = leash::Program::parse(&program).err().unwrap().join("\n");
        assert!(
            said.contains("what kind of failure it is, `auth` say, is `failure`"),
            "{said}"
        );
    }
}

#[test]
fn an_input_given_by_its_name_after_the_flag_is_told_how() {
    let dir = std::env::temp_dir().join(format!("leash-habit-input-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let at = dir.join("main.leash");
    std::fs::write(&at, "main(name: Text) {\n  say \"hello {name}\"\n}\n").unwrap();
    let o = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["run", at.to_str().unwrap(), "--input", "name=Ana"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&o.stderr).into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        said.contains("one by its name is written without it, `name=Ana`"),
        "{said}"
    );
}

/// The attributes of what came in are named without `-` and capitals.
#[test]
fn an_attribute_is_named_as_it_is_kept() {
    points(
        "attribute-name",
        "use roles { owner }\ntype P { id: Text }\nsignal parcel: P\nworkflow w(p: P) -> Text {\n  on signal parcel as owner\n  return received(p)?.attributes?.get(§\"X-Status\"§) ?? \"none\"\n}\n",
        "`.get(\"xstatus\")`",
    );
}

#[test]
fn a_program_is_named_without_quotes() {
    for name in ["§\"shop\"§.\"orders\"", "shop.§\"late\"§"] {
        points(
            "program-name",
            &format!("program {name} {{ version: \"1\" }}\nmain() -> Text {{ return \"a\" }}\n"),
            "`program shop.late-orders { version: \"1.2\" }`",
        );
    }
}
