//! Every name a `test` reads is one it can read there: a misspelt one is
//! refused by `leash check`, where it is written, and not found out (or
//! missed) when the test is played.

use leash::analyze::{analyze, Severity};

const PROGRAM: &str = r#"
use roles { owner }
use context { quota }
type Lead { name: Text, city: Text }
type Client { key: Text, city: Text }
type Reply { text: Text }
import "house.md" as house
signal answered: Reply
queue fixes: Lead by name
memory client: Client by key {
  keep 30d
}
tools web {
  use: [fetch, search]
  tool fetch(url: Text) -> Text "a page of the web"
}
agent writer {
  provider: local
  model: "m"
  on fail { retry 1  notify owner "no answer"  abort }
}
workflow main(message: Text, lead: Lead) -> Text {
  agent: writer
  access { run: [owner] decide: [owner] }
  let subject = "Hello {lead.name}"
  call fetch(url: "x") -> page: Text
  drafts = for step in ["a", "b"] {
    task write -> reply: Text {
      goal: "Answer {message}, step {step}, after {previous(reply) ?? "nothing"}"
      ensure reply.words <= 50
    }
    yield reply
  }
  ask owner -> ok: Approval { label: "Send?" }
  return drafts.join(" ")
}
"#;

fn errors(name: &str, steps: &str) -> Vec<(usize, usize, usize, String)> {
    let dir = std::env::temp_dir()
        .join(format!("leash-test-names-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("house.md"), "Be short.").unwrap();
    std::fs::write(dir.join("main.leash"), format!("{PROGRAM}{steps}")).unwrap();
    analyze(&dir.to_string_lossy())
        .diagnostics
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| (d.line, d.column, d.end_column, d.message))
        .collect()
}

/// `marked` is the text of a test with one `§...§`: the one error there is.
fn points(name: &str, marked: &str, why: &str) {
    let whole = format!("{PROGRAM}{marked}");
    let from = whole.find('§').expect("a mark");
    let to = whole.rfind('§').unwrap();
    let line = whole[..from].matches('\n').count() + 1;
    let column = whole[..from].rsplit('\n').next().unwrap().chars().count() + 1;
    let long = whole[from + '§'.len_utf8()..to].chars().count();
    let found = errors(name, &marked.replace('§', ""));
    let [(l, c, e, said)] = found.as_slice() else {
        panic!("{name}: one error was expected, and there are {found:#?}");
    };
    assert!(said.contains(why), "{name}: `{why}` is not in: {said}");
    assert_eq!(
        (*l, *c, *e),
        (line, column, column + long),
        "{name}: {said}"
    );
}

const RUN: &str = r#"run main(message: "m", lead: Lead { name: "Ana", city: "Lyon" }) as owner"#;

fn with(step: &str) -> String {
    format!("test \"t\" {{\n  {RUN}\n  {step}\n  expect done\n}}\n")
}

#[test]
fn a_name_nobody_declared_is_refused_where_a_test_writes_it() {
    points(
        "input",
        "test \"t\" {\n  run main(message: §nonsense§, lead: Lead { name: \"Ana\", city: \"Lyon\" }) as owner\n  expect done\n}\n",
        "test \"t\": `nonsense` is not defined here: a text is written in quotes, `\"nonsense\"`",
    );
    for (name, step, why) in [
        (
            "in-a-text",
            "tool fetch returns \"see {§adress§}\"",
            "`adress` is not defined here",
        ),
        (
            "given",
            "given quota = { week: §wek§ }",
            "`wek` is not defined here",
        ),
        (
            "queue",
            "given queue fixes has [Lead { name: \"a\", city: §lyon§ }]",
            "`lyon` is not defined here",
        ),
        (
            "memory-key",
            "given client(§ana§) = Client { key: \"a\", city: \"b\" }",
            "`ana` is not defined here",
        ),
        (
            "memory",
            "given client(\"a\") = Client { key: §ana§, city: \"b\" }",
            "`ana` is not defined here",
        ),
        (
            "signal",
            "signal answered(Reply { text: §yes§ })",
            "`yes` is not defined here",
        ),
        (
            "answer",
            "answer ok with provide §yes§",
            "`yes` is not defined here",
        ),
        (
            "tool",
            "tool fetch returns §page§",
            "nothing of the run is read here",
        ),
        (
            "tool-when",
            "tool fetch when §adress§ == \"x\" returns \"p\"",
            "reads what it is called with (url)",
        ),
        (
            "task-when",
            "task write when §mesage§ == \"m\" returns \"ok\"",
            "(did you mean `message`?)",
        ),
        (
            "task",
            "task write returns \"{§subjct§}\"",
            "(did you mean `subject`?)",
        ),
        (
            "task-then",
            "task write returns \"a\"\n    then returns §zzzzzz§",
            "a line of `write` reads what the task can read",
        ),
        (
            "task-call",
            "task write calls fetch(url: §adress§) returns \"a\"",
            "`adress` is not defined here",
        ),
        // Made after the task: it does not stand where the task runs.
        (
            "later-step",
            "task write returns §drafts§",
            "`drafts` is not defined here",
        ),
        (
            "previous",
            "task write when §previous(subject)§ == \"a\" returns \"b\"",
            "no step of the loops around gives `subject` a value",
        ),
        (
            "function",
            "task write returns §shorten§(message)",
            "no rule, `fn` or shape of an enum has that name",
        ),
    ] {
        points(name, &with(step), why);
    }
}

#[test]
fn what_a_test_can_read_is_let_through() {
    let steps = [
        "given quota = { week: 3 }",
        "given queue fixes has [Lead { name: \"a\", city: \"b\" }, { name: \"c\", city: \"d\", state: \"taken\" }]",
        "given client(\"a\") = Client { key: \"a\", city: \"b\" }",
        "tool fetch when url.contains(\"x\") returns house",
        // No contract: whatever it is called with is not known here.
        "tool search when query == \"x\" returns [\"a\", \"b\"].map(x => x + \"!\")",
        "task write when step == \"a\" && message == \"m\" returns \"{subject} {lead.city} {page} {quota.week} {today}\"",
        "task write when previous(reply) == \"x\" returns if message == \"m\" { \"one\" } else { house }",
        "task write calls fetch(url: subject) returns none",
    ];
    let found = errors("fine", &with(&steps.join("\n  ")));
    assert!(found.is_empty(), "{found:#?}");
}

/// Two tasks of one name stand in two places: a line may read what either
/// can, and is refused only if it reads in none.
#[test]
fn a_line_for_two_tasks_of_one_name_reads_what_one_of_them_can() {
    let two = r#"
workflow other(topic: Text) -> Text {
  agent: writer
  task write -> reply: Text { goal: "On {topic}" ensure reply.words <= 9 }
  return reply
}
"#;
    let test = |step: &str| {
        format!(
            "{two}test \"t\" {{\n  run other(topic: \"x\") as owner\n  {step}\n  expect done\n}}\n"
        )
    };
    let fine = errors(
        "two-fine",
        &test("task write when topic == \"x\" returns \"a\""),
    );
    assert!(fine.is_empty(), "{fine:#?}");
    points(
        "two-neither",
        &test("task write when §nowhere§ == \"x\" returns \"a\""),
        "`nowhere` is not defined here",
    );
}
