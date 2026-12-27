//! `Json`: a value the program writes no type for, read by its path and
//! passed on as it is.

use leash::Program;

fn errors(src: &str) -> String {
    Program::parse(src).err().unwrap_or_default().join("\n")
}

fn played(src: &str) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = p.test();
    assert!(!reports.is_empty());
    for r in reports {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
}

/// What `main(j: Json) -> Text` gives for a document, `{ … }` as written.
fn gives(expr: &str, doc: &str, wanted: &str) {
    played(&format!(
        "use roles {{ owner }}\nmain(j: Json) -> Text {{ return \"{{{expr}}}\" }}\n\
         test \"t\" {{\n  run main(j: {doc}) as owner\n  expect result == {wanted:?}\n}}\n"
    ));
}

const DOC: &str =
    r#"{ id: "p1", n: 3, rate: 0.5, on: true, gone: none, list: [1, "x", { a: "deep" }] }"#;

#[test]
fn what_it_holds_is_read_by_its_path() {
    for (expr, wanted) in [
        ("j.at(\"id\")?.text ?? \"-\"", "p1"),
        ("j.at(\"n\")?.int ?? 0", "3"),
        ("j.at(\"n\")?.text ?? \"-\"", "-"),
        ("j.at(\"id\")?.int ?? 0", "0"),
        ("j.at(\"rate\")?.number ?? 0", "0.5"),
        ("j.at(\"rate\")?.int ?? 0", "0"),
        ("j.at(\"on\")?.bool ?? false", "true"),
        ("j.at(\"gone\").exists", "false"),
        ("j.at(\"nowhere.at.all\").exists", "false"),
        ("j.at(\"list.1\")?.int ?? 0", "1"),
        ("j.at(\"list.3.a\")?.text ?? \"-\"", "deep"),
        ("j.at(\"list.0\").exists", "false"),
        ("j.at(\"list.4\").exists", "false"),
        (
            "j.at(\"list\")?.items?.map(x => x.kind) ?? []",
            r#"["number","text","object"]"#,
        ),
        ("j.at(\"list\")?.len ?? 0", "3"),
        ("j.items.len", "0"),
        ("j.keys.join(\" \")", "id n rate on gone list"),
        ("j.kind()", "object"),
        (
            "j.with(\"list.3.a\", 7).at(\"list.3\")?.to_json?.without(\"\\n \") ?? \"-\"",
            r#"{"a":7}"#,
        ),
        ("j.with(\"list.4\", \"end\").at(\"list\")?.len ?? 0", "4"),
        (
            "j.with(\"new.one\", [1, \"b\"]).at(\"new.one.2\")?.text ?? \"-\"",
            "b",
        ),
        ("j.without(\"list.1\").at(\"list.1\")?.text ?? \"-\"", "x"),
        ("j.without(\"id\").without(\"not.there\").keys.len", "5"),
        ("j == j.with(\"n\", 3)", "true"),
        ("j == j.with(\"n\", 4)", "false"),
    ] {
        gives(expr, DOC, wanted);
    }
    // A key may be no name, or hold a dot: `.get` takes one as it is.
    let odd = r#"Map { "a.b": 1, "@type": "Order", "c": [none] }"#;
    gives("j.get(\"a.b\")?.int ?? 0", odd, "1");
    gives("j.at(\"a.b\")?.int ?? 0", odd, "0");
    gives("j.at(\"@type\")?.text ?? \"-\"", odd, "Order");
    gives("j.text ?? \"-\"", "\"said\"", "said");
}

/// The service gets the document, and not a text that writes it.
#[test]
fn a_tool_is_sent_it_as_it_is_and_answers_one() {
    played(
        r#"use roles { owner }
type Page { id: Text, title: Text }
api notion {
  url: "https://api.notion.example/v1"
  tool add(page: Text, children: List<Json>) -> Json patch "/blocks/{page}" "Add blocks."
  tool search(filter: Json) -> Json reads post "/search" "Find pages."
}
fn heading(words: Text) -> Json {
  { type: "heading_1", heading_1: { rich_text: [{ type: "text", text: { content: words } }] } }
}
main(topic: Text) -> Text {
  call search(filter: { value: topic, any: [topic, 1] }) -> found: Json
  let pages = (found.at("results")?.items ?? []).map(p => Page.from_json(p))
  let first = pages.first ?? Page { id: "none", title: "" }
  call add(page: first.id, children: [heading(topic), { type: "divider", divider: {} }]) -> done: Json
  return "{first.title}: {done.at("ok")?.bool ?? false}"
}
test "sent" {
  run main(topic: "Tides") as owner
  tool search returns { results: [{ id: "p1", title: "Tides", more: [1, "x"] }], next: none }
  tool add returns { ok: true }
  expect result == "Tides: true"
  expect called search(filter: { value: "Tides", any: ["Tides", 1] })
  expect called add(page: "p1", children: [{ type: "heading_1", heading_1: { rich_text: [{ type: "text", text: { content: "Tides" } }] } }, { type: "divider", divider: {} }])
}
"#,
    );
}

/// A document that is not the type it is read as stops the run, as a text
/// that writes one does.
#[test]
fn it_becomes_a_value_of_a_type_or_the_run_says_why_not() {
    let p = Program::parse(
        r#"use roles { owner }
type Page { id: Text, n: Int }
main(j: Json) -> Text { return Page.from_json(j).id }
test "no" {
  run main(j: { id: "a", n: "three" }) as owner
  expect result == "a"
}
"#,
    )
    .unwrap();
    let said = p.test()[0].failures.join("\n");
    assert!(
        said.contains("Page.from_json") && said.contains("n"),
        "{said}"
    );
}

/// A text that writes a document, of any shape.
#[test]
fn a_text_that_writes_one_is_read() {
    played(
        r#"use roles { owner }
impl Json { fn title(self) -> Text = self.at("title")?.text ?? "untitled" }
main(t: Text) -> Text {
  let j = Json.from_json(t)
  return "{j.kind} {j.title()} {j.len}"
}
test "an object" {
  run main(t: "\{\"title\": \"Tides\", \"n\": [1]}") as owner
  expect result == "object Tides 2"
}
test "a list" {
  run main(t: "[1, 2, 3]") as owner
  expect result == "list untitled 3"
}
"#,
    );
    let p = Program::parse(
        "use roles { owner }
main(t: Text) -> Text { return Json.from_json(t).kind }
         test \"no\" {\n  run main(t: \"not json\") as owner\n  expect result == \"x\"\n}\n",
    )
    .unwrap();
    let said = p.test()[0].failures.join("\n");
    assert!(said.contains("the text is not JSON"), "{said}");
}

/// An agent may answer one; what it answers is held by the task's checks.
#[test]
fn a_task_a_note_and_a_result_may_be_one() {
    played(
        r#"use roles { owner }
agent a { provider: anthropic  model: "claude-haiku-4-5" }
signal seen: Json
main(j: Json, k: Json = { a: [1, 2.5, "x"] }) -> Json {
  notes { last: Json? = none  all: List<Json> = [] }
  agent: a
  task read -> out: Json {
    goal: "Read it"
    reads: [j, k]
    ensure out.at("title")?.text.exists
  }
  note last = out
  note all += out
  emit seen(out)
  return out.with("k", k).with("j", j)
}
test "a" {
  run main(j: { x: true }) as owner
  task read returns "nothing" then returns { title: "T" }
  expect result.at("title")?.text == "T"
  expect result.at("k.a.2")?.number == 2.5
  expect result.at("j.x")?.bool == true
  expect emitted seen
}
"#,
    );
}

#[test]
fn what_it_is_not_is_said() {
    let of = |step: &str| errors(&format!("main(j: Json) {{\n  {step}\n  return \"x\"\n}}\n"));
    for (step, wanted) in [
        ("let a = j.title", "read with `.at(\"title\")`"),
        ("let a = j.at(\"x\").text", "may be none"),
        ("let a = j.at(1)", "is an Int, where a Text is expected"),
        ("let a: Text = j", "said to be a Text, and is given a Json"),
        ("let a: Json = none", "is given none"),
        ("let a: Json = j.at(\"x\")", "is given a Json?"),
        ("let a = j.with(\"x\")", "takes a path and a value"),
        (
            "let a = j.map(x => x)",
            "a Json has no `.map`: `.items` is what it lists, `.items.map",
        ),
        ("let a = j.itms", "did you mean `items`"),
        ("let a = j + 1", "Json"),
        (
            "for x in j { say \"a\" }",
            "this is a Json: `.items` is what it lists",
        ),
        // Several kinds in one list: where a `Json` is expected, only.
        ("let a = [1, \"x\"]", "a list holds one kind of value"),
        (
            "let a: List<Int> = [1, \"x\"]",
            "a list holds one kind of value",
        ),
        (
            "let a = Map { \"a\": 1, \"b\": \"x\" }",
            "a map holds one type of value",
        ),
    ] {
        let said = of(step);
        assert!(said.contains(wanted), "{step}\n{said}");
    }
    for step in [
        "let a: Json = [1, \"x\", none, [2, \"y\"]]",
        "let a: Json = Map { \"a\": 1, \"b\": \"x\" }",
        "let a: List<Json> = [1, \"x\", j, { a: 1 }]",
        "let a = j.with(\"k\", [1, \"x\"])",
        "let a = [j, 1]",
        "let a = if j.kind == \"text\" { j } else { \"x\" }",
    ] {
        assert_eq!(of(step), "", "{step}");
    }
}

/// The name was free before: a program's own type of that name is its own.
#[test]
fn a_type_a_program_calls_json_is_its_own() {
    played(
        r#"use roles { owner }
type Json { body: Text }
main(j: Json) -> Text { return j.body }
test "own" {
  run main(j: Json { body: "mine" }) as owner
  expect result == "mine"
}
"#,
    );
}

/// A `null` in a list from outside is a value of the list, and answers.
#[test]
fn a_null_in_a_list_is_asked_like_the_others() {
    let doc = r#"{ xs: ["a", none, 3] }"#;
    let xs = r#"(j.at("xs")?.items ?? [])"#;
    gives(&format!("{xs}.len"), doc, "3");
    gives(
        &format!("{xs}.map(x => x.kind)"),
        doc,
        r#"["text","none","number"]"#,
    );
    gives(
        &format!(r#"{xs}.map(x => x.text ?? "-")"#),
        doc,
        r#"["a","-","-"]"#,
    );
    gives(
        &format!("{xs}.map(x => x.len + x.items.len + x.keys.len)"),
        doc,
        "[0,0,0]",
    );
    gives(&format!(r#"{xs}.count(x => x.at("a") == none)"#), doc, "3");
    gives(
        &format!(r#"{xs}.filter(x => x.kind != "none").len"#),
        doc,
        "2",
    );
}

/// A comparison with `none` settles a type for what follows, and not what the
/// methods of the value are: a Json is read by its key either way.
#[test]
fn a_json_is_read_by_its_key_after_it_was_held_to_none() {
    let src = r#"
use roles { client }
workflow named(request: Json) -> Text {
  if request.at("id") == none { return "no id" }
  let id = request.at("id")
  return "{id}"
}
workflow whole(request: Json) -> Text {
  if request.at("id") == none { return "no id" }
  return "{request.at("id")}"
}
workflow mean(xs: List<Number>) -> Text {
  if xs.average == none { return "nothing" }
  return "{xs.average}"
}
test "named" { run named(request: { id: 1 }) as client  expect result == "1" }
test "whole" { run whole(request: { id: 1 }) as client  expect result == "1" }
test "mean" { run mean(xs: [1, 2]) as client  expect result == "1.5" }
"#;
    let p = leash::Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for t in p.test() {
        assert!(t.failures.is_empty(), "{}: {:?}", t.name, t.failures);
    }
}
