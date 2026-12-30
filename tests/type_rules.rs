//! What a type holds its values to: a `require` line in it, and a type read
//! from a JSON Schema beside the program, `type Order from "order.json"`.

use leash::Program;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn tree(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-type-rules-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    for (rel, text) in files {
        let p = d.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    d
}

fn leash(at: &Path, args: &[&str]) -> (bool, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .current_dir(at)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&o.stdout) + String::from_utf8_lossy(&o.stderr);
    (o.status.success(), said.to_string())
}

/// Every test of the program passes.
fn passes(at: &Path, main: &str, count: usize) {
    let (ok, said) = leash(at, &["test", main]);
    assert!(
        ok && said.contains(&format!("{count} test(s), 0 failed")),
        "{said}"
    );
}

/// The program is refused, in these words.
fn refused(at: &Path, main: &str, words: &[&str]) {
    let (ok, said) = leash(at, &["check", main]);
    assert!(!ok, "it is let through: {said}");
    for w in words {
        assert!(said.contains(w), "no `{w}` in: {said}");
    }
}

/// `expect "Yes"` compares nothing: it never held, and the program was let through.
#[test]
fn what_a_test_expects_is_true_or_false() {
    let main = |expects: &str| {
        format!(
            "use roles {{ owner }}\n\nmain(sure: Bool = true) -> Text {{\n  return if sure {{ \"Yes\" }} else {{ \"No\" }}\n}}\n\ntest \"a yes\" {{\n  run main() as owner\n  expect {expects}\n}}\n"
        )
    };
    for (i, (expects, words)) in [
        (
            r#""Yes""#,
            r#"`expect "Yes"` is a Text: it must be true or false (`expect result == "Yes"`)"#,
        ),
        (
            "result",
            "`expect result` is a Text: it must be true or false (`expect result == ...`)",
        ),
        ("result.len", "`expect result.len` is an Int"),
        ("3", "(`expect result == 3`)"),
    ]
    .into_iter()
    .enumerate()
    {
        let d = tree(&format!("expects-{i}"), &[("main.leash", &main(expects))]);
        refused(&d, "main.leash", &[words]);
    }
    for (i, expects) in [
        r#"result == "Yes""#,
        r#""Yes, Sir".contains(result)"#,
        r#"!result.contains("No")"#,
    ]
    .into_iter()
    .enumerate()
    {
        let d = tree(&format!("holds-{i}"), &[("main.leash", &main(expects))]);
        passes(&d, "main.leash", 1);
    }
}

/// A call that a test has an agent make without what the tool needs is
/// refused, and the test went on without a word.
#[test]
fn a_call_of_a_test_that_lacks_an_input_is_said() {
    let main = |calls: &str| {
        format!(
            r#"
use roles {{ owner }}

api shop {{
  url: "https://shop.example"
  tool stock(item: Text, near: Text?, most: Int = 3) -> Int reads get "/stock/{{item}}" "How many are left."
  tool move(item: Text, to: Text) -> Int acts post "/move" "Moves an item."
}}

agent clerk {{ provider: anthropic  model: "claude-haiku-5-5"  on fail {{ notify owner "No clerk"  abort }} }}

main(item: Text) -> Text {{
  task look -> said: Text {{
    by: clerk
    goal: "How many of {{item}} are left?"
    tools: [stock, move(to: "north")]
    ensure said.words < 20
  }}
  return said
}}

test "three are left" {{
  run main(item: "lamp") as owner
  tool stock returns 3
  tool move returns 1
  task look {calls} then returns "Three."
  expect result == "Three."
}}
"#
        )
    };
    let says = |name: &str, calls: &str| {
        let d = tree(name, &[("main.leash", &main(calls))]);
        leash(&d, &["analyze", "main.leash"]).1
    };
    let lacks = says("lacks", r#"calls stock() then calls move(item: "lamp")"#);
    assert!(
        lacks.contains("warning[incomplete-call]")
            && lacks.contains("`look` calls `stock` without `item`: the call is refused"),
        "{lacks}"
    );
    // What the program gives itself, what has a default and what may be none
    // are not missed.
    let whole = says(
        "whole",
        r#"calls stock(item: "lamp") then calls move(item: "lamp")"#,
    );
    assert!(!whole.contains("incomplete-call"), "{whole}");
}

/// The question of a remote agent comes with the words it is answered with,
/// or with none: a test need not say so.
#[test]
fn a_question_in_a_test_reaches_the_workflow_that_answers() {
    let d = tree(
        "asked",
        &[(
            "main.leash",
            r#"
use roles { buyer }

agent desk { provider: remote  url: "https://desk.example"  on fail { notify buyer "No price"  abort } }

workflow reply(question: Text, choices: List<Text>) -> Text {
  ask buyer -> said: Text { label: "The desk asks" show: [question, choices.join(", ")] }
  return said
}

main() -> Text {
  task quote -> price: Text { by: desk  goal: "The price of a coat"  questions: reply  ensure price.words < 9 }
  return price
}

test "a person says" {
  task quote calls reply(question: "Where to?") then returns "90 euros"
  answer said with provide "12 Quay Street"
  run main() as buyer
  expect result == "90 euros"
}
"#,
        )],
    );
    passes(&d, "main.leash", 1);
}

const PETS: &str = r#"
use roles { owner }

public type Pet {
  name: Text
  age: Int
  mail: Text? pii(email)
  require name.len > 0 else "a pet has a name"
  require age >= 0 && age < 200 else "an age is from 0 to 199"
  require mail == none || mail.contains("@") else "the owner is written to at an address"
}

type Shop { pets: List<Pet>  best: Pet?  require: Bool? }

agent clerk { provider: anthropic model: "claude-haiku-5-5" }

fn older(p: Pet, by: Int) -> Pet { Pet { ...p, age: p.age + by } }

workflow adopt(p: Pet, by: Int = 0) -> Text {
  access { run: [owner] }
  let q = older(p, by)
  return "{q.name} is {q.age}"
}

workflow look(what: Text) -> Text {
  access { run: [owner] }
  task found -> found: Shop {
    by: clerk
    goal: "Find {what}"
    ensure found.pets.len < 10
  }
  return "{found.pets.len}"
}

workflow read(t: Text) -> Text {
  access { run: [owner] }
  let p = Pet.from_json(t)
  return p.name
}
"#;

#[test]
fn a_type_holds_every_value_to_what_it_requires() {
    let tests = r#"
test "fine" { run adopt(p: Pet { name: "Rex", age: 3 }) as owner  expect result == "Rex is 3" }
test "one the program makes" {
  run adopt(p: Pet { name: "Rex", age: 3 }, by: 300) as owner
  expect failed "an age is from 0 to 199"
}
test "one a caller hands in" { run adopt(p: Pet { name: "", age: 3 }) as owner  expect refused }
test "one in a list a model answers" {
  run look(what: "dogs") as owner
  task found returns Shop { pets: [Pet { name: "", age: 2 }], best: none }
    then returns { pets: [], best: none }
  expect result == "0"
}
test "one read from a text" {
  run read(t: "\{\"name\": \"Rex\", \"age\": 3\}") as owner
  expect result == "Rex"
}
test "and one that is no pet" {
  run read(t: "\{\"name\": \"Rex\", \"age\": 900\}") as owner
  expect failed "an age is from 0 to 199"
}
"#;
    let d = tree("holds", &[("main.leash", &format!("{PETS}{tests}"))]);
    passes(&d, "main.leash", 6);

    // What a caller is told says what was wrong, and nothing of a labelled
    // field but its name.
    let say = |json: &str| {
        let given = format!("{{\"p\":{json}}}");
        leash(
            &d,
            &[
                "run",
                "main.leash",
                "adopt",
                "--as",
                "owner",
                "--input",
                &given,
            ],
        )
        .1
    };
    let said = say(r#"{"name":"Rex","age":-1}"#);
    assert!(
        said.contains("an age is from 0 to 199") && said.contains("age: -1"),
        "{said}"
    );
    let said = say(r#"{"name":"Rex","age":1,"mail":"ana at home"}"#);
    assert!(
        said.contains("the owner is written to at an address") && !said.contains("ana at home"),
        "{said}"
    );
}

#[test]
fn a_value_that_can_never_be_made_is_told_before_anything_runs() {
    let never = "\nworkflow bad() -> Text {\n  access { run: [owner] }\n  let p = Pet { name: \"Rex\", age: -4 }\n  return p.name\n}\n";
    let d = tree("never", &[("main.leash", &format!("{PETS}{never}"))]);
    refused(
        &d,
        "main.leash",
        &[
            "this Pet can never be made: an age is from 0 to 199",
            "age: -4",
        ],
    );
    for (line, why) in [
        ("require size > 1 else \"big\"", "`size`"),
        ("require name else \"a name\"", "true or false"),
        ("require name.len > 0", "else"),
    ] {
        let src = format!(
            "type A {{ name: Text\n  {line}\n}}\nworkflow w(a: A) -> Text {{ return a.name }}\n"
        );
        let errs = Program::parse(&src).err().unwrap_or_default().join("\n");
        assert!(errs.contains(why), "{line}: {errs}");
    }
}

#[test]
fn what_a_type_requires_goes_with_it_to_another_program() {
    let two = r#"
use roles { owner }
use shop { Pet }
workflow w(p: Pet) -> Text { access { run: [owner] }  return p.name }
test "held there too" { run w(p: Pet { name: "Rex", age: 900 }) as owner  expect refused }
test "and let through" { run w(p: Pet { name: "Rex", age: 9 }) as owner  expect result == "Rex" }
"#;
    let ws = "workspace pets {\n  goal: \"pets\"\n  members: [\"shop\", \"vet\"]\n}\n";
    let d = tree(
        "crosses",
        &[
            ("workspace.leash", ws),
            ("shop/main.leash", PETS),
            ("vet/main.leash", two),
        ],
    );
    passes(&d, "vet/main.leash", 2);
}

const ORDER: &str = r##"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "type": "object",
  "required": ["id", "lines", "customer", "status", "total"],
  "properties": {
    "id": {"type": "string", "pattern": "^ORD-[0-9]{4}$", "description": "The shop's own number."},
    "status": {"type": "string", "enum": ["new", "paid", "sent"]},
    "customer": {"$ref": "customer.yaml"},
    "lines": {"type": "array", "minItems": 1, "maxItems": 2, "items": {"$ref": "#/$defs/line"}},
    "total": {"type": "number", "exclusiveMinimum": 0, "multipleOf": 0.01},
    "note": {"type": ["string", "null"], "maxLength": 5},
    "tags": {"type": "array", "uniqueItems": true, "items": {"type": "string", "minLength": 2}},
    "discount": {"type": "integer", "minimum": 0, "maximum": 100, "multipleOf": 5}
  },
  "$defs": {
    "line": {
      "type": "object",
      "required": ["sku", "count"],
      "properties": {"sku": {"type": "string"}, "count": {"type": "integer", "minimum": 1}}
    }
  }
}"##;

const CUSTOMER: &str = "type: object\nrequired: [name]\nproperties:\n  name: { type: string, minLength: 1 }\n  home:\n    type: object\n    required: [city]\n    properties:\n      city: { type: string }\n";

const TAKES: &str = r#"
use roles { owner }

type Order from "schemas/order.json"
type Customer from "schemas/customer.yaml"

workflow take(o: Order) -> Text {
  access { run: [owner] }
  let who: Customer = o.customer
  return "{o.id} {who.name} {o.lines.len} {o.status} {who.home?.city ?? "-"}"
}
"#;

#[test]
fn a_type_is_read_from_a_schema_and_holds_values_to_it() {
    // One that is right, and each way of being wrong.
    let order = |id: &str, count: usize, total: &str, more: &str| {
        let lines = vec!["OrderLine { sku: \"x\", count: 2 }"; count].join(", ");
        format!(
            "Order {{ id: \"{id}\", status: \"new\", customer: Customer {{ name: \"Ana\", home: CustomerHome {{ city: \"Oslo\" }} }}, lines: [{lines}], total: {total}{more} }}"
        )
    };
    let mut tests = format!(
        "test \"right\" {{ run take(o: {}) as owner  expect result == \"ORD-0001 Ana 2 new Oslo\" }}\n",
        order("ORD-0001", 2, "12.55", ", note: \"short\", tags: [\"ab\", \"cd\"], discount: 15")
    );
    let wrong = [
        order("0001", 1, "1", ""),
        order("ORD-0001", 0, "1", ""),
        order("ORD-0001", 3, "1", ""),
        order("ORD-0001", 1, "0", ""),
        order("ORD-0001", 1, "1.555", ""),
        order("ORD-0001", 1, "1", ", note: \"too long\""),
        order("ORD-0001", 1, "1", ", tags: [\"ab\", \"ab\"]"),
        order("ORD-0001", 1, "1", ", tags: [\"a\"]"),
        order("ORD-0001", 1, "1", ", discount: 12"),
        order("ORD-0001", 1, "1", ", discount: 105"),
    ];
    for (i, o) in wrong.iter().enumerate() {
        tests.push_str(&format!(
            "test \"wrong {i}\" {{ run take(o: {o}) as owner  expect refused }}\n"
        ));
    }
    let d = tree(
        "schema",
        &[
            ("main.leash", &format!("{TAKES}{tests}")),
            ("schemas/order.json", ORDER),
            ("schemas/customer.yaml", CUSTOMER),
        ],
    );
    passes(&d, "main.leash", 1 + wrong.len());

    // What is wrong is said where the program names the schema.
    let (_, said) = leash(&d, &["analyze", "main.leash"]);
    assert!(!said.contains("never used"), "{said}");

    // The schemas are a part of the program: another one is another plan, and
    // a version that is kept has them.
    let load = || Program::load(&d.join("main.leash").to_string_lossy()).unwrap();
    let before = load().plan;
    assert_eq!(before, load().plan);
    std::fs::write(
        d.join("schemas/order.json"),
        ORDER.replace("\"maxItems\": 2", "\"maxItems\": 9"),
    )
    .unwrap();
    assert_ne!(before, load().plan);
}

#[test]
fn what_a_type_cannot_hold_to_is_told_and_what_it_cannot_be_is_refused() {
    let with = |name: &str, says: &str, schema: &str| {
        let src = format!(
            "use roles {{ owner }}\ntype T from \"{says}\"\nworkflow w(x: T) -> Text {{\n  access {{ run: [owner] }}\n  return x.to_json\n}}\n"
        );
        tree(name, &[("main.leash", &src), ("s.json", schema)])
    };
    let d = with(
        "looser",
        "s.json",
        r#"{"type":"object","properties":{"a":{"type":"string","pattern":"[a"},"b":{"type":"string","format":"colour"}}}"#,
    );
    let (ok, said) = leash(&d, &["analyze", "main.leash"]);
    assert!(ok, "{said}");
    for w in [
        "looser-than-schema",
        "the pattern [a is not one that can be read here",
        "the `format` `colour`: any text is taken there",
        "main.leash:2:",
    ] {
        assert!(said.contains(w), "no `{w}` in: {said}");
    }
    // All else is held to, whatever a type of the language can say of it.
    let d = with(
        "whole",
        "s.json",
        r#"{"type":"object","required":["a"],"minProperties":2,"additionalProperties":false,"properties":{"a":{"type":"string","pattern":"(?=x)..","format":"idn-hostname"},"any":{"minLength":3},"b-c":{"type":"string"},"n":{"type":"integer","format":"int64"}}}"#,
    );
    let (_, said) = leash(&d, &["analyze", "main.leash"]);
    assert!(!said.contains("looser-than-schema"), "{said}");
    for (v, wrong) in [
        (r#"{"a":"xy","n":1}"#, ""),
        (r#"{"a":"xy","any":"abc","b-c":"1"}"#, ""),
        (r#"{"a":"xy"}"#, "at least 2 fields"),
        (r#"{"a":"yx","n":1}"#, "the form (?=x).."),
        (r#"{"a":"xy","any":"ab"}"#, "`any`"),
        (r#"{"a":"xy","b-c":1}"#, "b-c"),
        (r#"{"a":"xy","z":1}"#, "there is `z`"),
    ] {
        let x = format!("x={v}");
        let (ok, said) = leash(&d, &["run", "main.leash", &x, "--as", "owner"]);
        assert_eq!(ok, wrong.is_empty(), "{v}: {said}");
        assert!(said.contains(wrong), "no `{wrong}` in: {said}");
    }
    for (name, says, schema, why) in [
        (
            "address",
            "s.json",
            r#"{"type":"object","properties":{"a":{"$ref":"https://example.com/a.json"}}}"#,
            "`$ref: https://example.com/a.json`: https://example.com/a.json is not fetched: `leash fetch`",
        ),
        (
            "outside",
            "../looser/s.json",
            "{}",
            "is outside the program's directory",
        ),
        ("missing", "none.json", "{}", "none.json"),
        (
            "nowhere",
            "s.json#/$defs/No",
            r#"{"$defs":{}}"#,
            "there is nothing at `/$defs/No`",
        ),
        ("broken", "s.json", "{\"type\": ", "not JSON"),
    ] {
        refused(
            &with(name, says, schema),
            "main.leash",
            &[why, "main.leash:2"],
        );
    }
    // Whatever its top is, it is a type.
    for (name, schema, right, wrong) in [
        (
            "short",
            r#"{"type":"string","maxLength":5}"#,
            "\"abcde\"",
            "\"abcdef\"",
        ),
        (
            "list",
            r#"{"type":"array","items":{"type":"string"}}"#,
            r#"["a"]"#,
            "[1]",
        ),
        (
            "forms",
            r#"{"oneOf":[{"type":"object","properties":{"a":{"type":"string"}}},{"type":"array","items":{"type":"string"}}]}"#,
            r#"{"a":"b"}"#,
            r#"{"a":1}"#,
        ),
        (
            "field",
            r#"{"type":"object","required":["a-b"],"properties":{"a-b":{"type":"string"}}}"#,
            r#"{"a-b":"c"}"#,
            "{}",
        ),
    ] {
        let d = with(name, "s.json", schema);
        let run = |v: &str| {
            let v = format!("{{\"x\":{v}}}");
            leash(&d, &["run", "main.leash", "--input", &v, "--as", "owner"])
        };
        let (ok, said) = run(right);
        assert!(ok, "{name}: {said}");
        assert!(!run(wrong).0, "{name}: {wrong}");
    }
    let errs = Program::parse("type T from \"s.json\"\n")
        .err()
        .unwrap_or_default()
        .join("\n");
    assert!(errs.contains("given as a text alone"), "{errs}");
}

#[test]
fn shapes_of_a_schema_are_read_as_what_they_are() {
    let src = r##"
use roles { owner }
type Colour from "s.json#/$defs/colour"
type Tree from "s.json#/$defs/tree"
type Both from "s.json#/$defs/both"
type TreeLeaf { own: Int }
workflow w(c: Colour, t: Tree, b: Both, l: TreeLeaf) -> Text {
  access { run: [owner] }
  let n = match c { "red" => 1, "green" => 2 }
  return "{n} {t.under?.first?.name ?? "-"} {b.a} {b.b ?? 0} {b.kind} {t.leaf?.size ?? 0} {l.own}"
}
test "read" {
  run w(c: "green", t: Tree { name: "a", leaf: TreeLeaf2 { size: 4 }, under: [Tree { name: "b" }] }, b: Both { a: 3, b: 2.5, kind: 7 }, l: TreeLeaf { own: 1 }) as owner
  expect result == "2 b 3 2.5 7 4 1"
}
test "both parts hold" {
  run w(c: "red", t: Tree { name: "a" }, b: Both { a: 2, kind: 7 }, l: TreeLeaf { own: 1 }) as owner
  expect refused
}
test "however deep" {
  run w(c: "red", t: Tree { name: "a", under: [Tree { name: "" }] }, b: Both { a: 3, kind: 7 }, l: TreeLeaf { own: 1 }) as owner
  expect refused
}
"##;
    let schema = r##"{"$defs": {
      "colour": {"enum": ["red", "green"]},
      "tree": {"type": "object", "required": ["name"], "properties": {
        "name": {"type": "string", "minLength": 1},
        "leaf": {"type": "object", "properties": {"size": {"type": "integer"}}, "required": ["size"]},
        "under": {"type": "array", "items": {"$ref": "#/$defs/tree"}}}},
      "both": {"allOf": [
        {"type": "object", "required": ["a", "kind"], "properties": {"a": {"type": "integer", "minimum": 3}, "kind": {"const": 7}}},
        {"type": "object", "properties": {"b": {"type": "number", "maximum": 2.5}}}]}
    }}"##;
    let d = tree("shapes", &[("main.leash", src), ("s.json", schema)]);
    passes(&d, "main.leash", 3);
}

/// What is no schema at all is said for what it is.
#[test]
fn a_page_or_a_schema_of_another_kind_is_said() {
    for (file, text, why) in [
        (
            "s.html",
            "<!DOCTYPE html>\n<html><body>Sign in</body></html>",
            "this is a web page, and no schema",
        ),
        (
            "s.xsd",
            "<?xml version=\"1.0\"?>\n<xs:schema xmlns:xs=\"http://www.w3.org/2001/XMLSchema\"/>",
            "an XML Schema is not read here",
        ),
        (
            "s.yaml",
            "- a\n- b\n",
            "a schema is an object, and this is none",
        ),
    ] {
        let main = format!("type T from \"{file}\"\nmain() -> Text {{ return \"x\" }}\n");
        let d = tree("page", &[("main.leash", &main), (file, text)]);
        refused(&d, "main.leash", &[why]);
    }
}

/// A schema that is a list or a map is a type too: what is in it has a name of
/// its own, which is not the type's.
#[test]
fn a_type_may_be_a_list_or_a_map_of_a_schema() {
    let src = r##"
type Words from "s.json#/$defs/words"
type Shops from "s.json#/$defs/shops"
type Rates from "s.json#/$defs/rates"
type Rows from "s.json#/$defs/rows"
main(p: Words, s: Shops, r: Rates, t: Rows) -> Text {
  let first: Word = p.first ?? "a"
  let one: Shop? = s.first
  return "{first} {one?.a ?? "-"} {r.len} {t.flatten.join("")}"
}
test "read" {
  run main(p: ["b"], s: [{ a: "z" }], r: { "EUR": "high" }, t: [["x", "y"], ["x"]])
  expect result == "b z 1 xyx"
}
test "a word it is not" { run main(p: ["c"], s: [], r: {}, t: [])  expect refused "\"a\"" }
test "too few" { run main(p: [], s: [], r: {}, t: [])  expect refused "1" }
"##;
    let schema = r##"{"$defs": {
      "words": {"type": "array", "minItems": 1, "items": {"enum": ["a", "b"]}},
      "shops": {"type": "array", "items": {"type": "object", "required": ["a"], "properties": {"a": {"type": "string"}}}},
      "rates": {"type": "object", "additionalProperties": {"enum": ["high", "low"]}},
      "rows": {"type": "array", "items": {"type": "array", "items": {"enum": ["x", "y"]}}}
    }}"##;
    let d = tree("lists", &[("main.leash", src), ("s.json", schema)]);
    passes(&d, "main.leash", 3);
}

/// One program with a schema, a workflow that takes a value of it, and each
/// value that is one or is none.
fn holds(name: &str, schema: &str, right: &[&str], wrong: &[(&str, &str)]) {
    let src = "use roles { owner }\ntype T from \"s.json\"\nworkflow w(x: T) -> Text {\n  access { run: [owner] }\n  return x.to_json\n}\n";
    let d = tree(name, &[("main.leash", src), ("s.json", schema)]);
    let run = |v: &str| {
        let x = format!("x={v}");
        leash(&d, &["run", "main.leash", &x, "--as", "owner"])
    };
    for v in right {
        let (ok, said) = run(v);
        assert!(ok, "{name}: {v}: {said}");
    }
    for (v, why) in wrong {
        let (ok, said) = run(v);
        assert!(!ok, "{name}: {v} was taken");
        assert!(said.contains(why), "{name}: {v}: no `{why}` in: {said}");
    }
    let (_, said) = leash(&d, &["analyze", "main.leash"]);
    assert!(!said.contains("looser-than-schema"), "{name}: {said}");
}

#[test]
fn a_type_is_held_to_what_its_schema_says_of_the_fields_together() {
    holds(
        "together",
        r#"{"type":"object","additionalProperties":false,"required":["kind","amount"],
          "properties":{"kind":{"enum":["card","bank","cash"]},"amount":{"type":"integer","minimum":1},
            "card":{"type":"string"},"iban":{"type":"string"},"mail":{"type":"string"},"reason":{"type":"string"},
            "tags":{"type":"array","items":{"type":"string"}}},
          "if":{"properties":{"kind":{"const":"card"}}},
          "then":{"required":["card"],"properties":{"card":{"pattern":"^[0-9]{4}$"}}},
          "else":{"properties":{"amount":{"maximum":1000}}},
          "dependentRequired":{"mail":["reason"]},
          "not":{"required":["card","iban"]},
          "maxProperties":5}"#,
        &[
            r#"{"kind":"card","amount":5000,"card":"1234"}"#,
            r#"{"kind":"bank","amount":1000,"iban":"NO1","mail":"a","reason":"b"}"#,
        ],
        &[
            (
                r#"{"kind":"card","amount":5}"#,
                "where `kind` is \"card\", `card` is there",
            ),
            (
                r#"{"kind":"card","amount":5,"card":"12"}"#,
                "`card` has the form ^[0-9]{4}$",
            ),
            (
                r#"{"kind":"cash","amount":1001}"#,
                "where `kind` is not \"card\", `amount` is at most 1000",
            ),
            (
                r#"{"kind":"cash","amount":1,"mail":"a"}"#,
                "where `mail` is there, `reason` is there",
            ),
            (
                r#"{"kind":"card","amount":1,"card":"1234","iban":"NO1"}"#,
                "`card` is not there or `iban` is not there",
            ),
            (
                r#"{"kind":"cash","amount":1,"resaon":"x"}"#,
                "there is `resaon` (did you mean `reason`?)",
            ),
            (
                r#"{"kind":"card","amount":1,"card":"1234","mail":"a","reason":"b","tags":[]}"#,
                "at most 5 fields",
            ),
        ],
    );
}

#[test]
fn a_record_of_several_forms_is_one_type_held_to_its_forms() {
    // Said apart by a word, and closed by what its form says.
    holds(
        "forms",
        r##"{"type":"object","required":["id"],"properties":{"id":{"type":"integer"}},"unevaluatedProperties":false,
          "oneOf":[{"$ref":"#/$defs/card"},{"$ref":"#/$defs/bank"}],
          "$defs":{
            "card":{"type":"object","required":["kind","digits"],"properties":{"kind":{"const":"card"},"digits":{"type":"string","minLength":4},"name":{"type":"string"}}},
            "bank":{"type":"object","required":["kind","iban"],"properties":{"kind":{"const":"bank"},"iban":{"type":"string"},"name":{"type":"string","maxLength":3}}}}}"##,
        &[
            r#"{"id":1,"kind":"card","digits":"1234","name":"Ana Maria"}"#,
            r#"{"id":1,"kind":"bank","iban":"NO1","name":"Ana"}"#,
        ],
        &[
            (
                r#"{"id":1,"kind":"card","iban":"NO1"}"#,
                "one of these and no other",
            ),
            (
                r#"{"id":1,"kind":"card","digits":"12"}"#,
                "one of these and no other",
            ),
            (
                r#"{"id":1,"kind":"bank","iban":"NO1","name":"Maria"}"#,
                "one of these and no other",
            ),
            (
                r#"{"id":1,"kind":"card","digits":"1234","iban":"NO1"}"#,
                "`iban`",
            ),
            (r#"{"id":1,"digits":"1234"}"#, "`kind`"),
            (
                r#"{"id":1,"kind":"card","digits":"1234","zip":"1"}"#,
                "there is `zip`",
            ),
        ],
    );
    // One of them at least.
    holds(
        "any",
        r#"{"type":"object","properties":{"mail":{"type":"string"},"tel":{"type":"string"}},
          "anyOf":[{"required":["mail"]},{"required":["tel"]}]}"#,
        &[r#"{"mail":"a"}"#, r#"{"mail":"a","tel":"1","more":1}"#],
        &[("{}", "`mail` is there or `tel` is there")],
    );
}

#[test]
fn what_stands_beside_a_reference_or_a_single_part_holds_too() {
    holds(
        "beside",
        r##"{"$ref":"#/$defs/base","required":["b"],"anyOf":[{"required":["c"]}],
          "allOf":[{"properties":{"a":{"maxLength":3}}}],
          "$defs":{"base":{"type":"object","properties":{"a":{"type":"string","minLength":2},"b":{"type":"integer"},"c":{"type":"boolean"}}}}}"##,
        &[r#"{"a":"xyz","b":1,"c":true}"#],
        &[
            (r#"{"a":"xy","c":true}"#, "no `b`"),
            (r#"{"a":"xy","b":1}"#, "no `c`"),
            (r#"{"a":"wxyz","b":1,"c":true}"#, "at most 3 characters"),
            (r#"{"a":"x","b":1,"c":true}"#, "at least 2 characters"),
        ],
    );
    // Up to draft 7 it is passed over, by every reader of schemas.
    holds(
        "old",
        r##"{"$schema":"http://json-schema.org/draft-07/schema#","type":"object",
          "properties":{"at":{"$ref":"#/$defs/base","required":["b"]}},
          "$defs":{"base":{"type":"object","properties":{"a":{"type":"string"},"b":{"type":"integer"}}}}}"##,
        &[r#"{"at":{"a":"x"}}"#],
        &[(r#"{"at":{"a":1}}"#, "expected Text")],
    );
}

#[test]
fn a_text_is_held_to_its_format_and_a_map_to_its_keys() {
    let forms = [
        ("date", "2027-02-28", "2027-02-30"),
        ("date-time", "2027-02-28T10:00:00Z", "2027-02-28 at ten"),
        ("time", "08:30:00Z", "8.30"),
        ("duration", "P1DT2H", "PT"),
        ("email", "ana@shop.com", "ana"),
        ("uri", "urn:isbn:0451450523", "shop.com/a"),
        ("uuid", "2f1d9a3e-8f43-4c1c-9a51-0f0e7f9d2b11", "2f1d9a3e"),
        ("ipv4", "10.0.255.1", "10.0.256.1"),
        ("hostname", "shop-1.example.com", "-shop.com"),
    ];
    for (form, right, wrong) in forms {
        holds(
            &format!("form-{form}"),
            &format!(
                r#"{{"type":"object","required":["v"],"properties":{{"v":{{"type":"string","format":"{form}"}}}}}}"#
            ),
            &[&format!(r#"{{"v":"{right}"}}"#)],
            &[(&format!(r#"{{"v":"{wrong}"}}"#), "`v` is ")],
        );
    }
    holds(
        "map",
        r#"{"type":"object","required":["m"],"properties":{"m":{"type":"object","minProperties":1,"maxProperties":2,
          "propertyNames":{"pattern":"^[a-z]+$"},"additionalProperties":{"type":"integer","minimum":3}}}}"#,
        &[r#"{"m":{"a":3,"b":4}}"#],
        &[
            (r#"{"m":{}}"#, "`m` has at least 1 key"),
            (r#"{"m":{"a":3,"b":3,"c":3}}"#, "`m` has at most 2 keys"),
            (r#"{"m":{"A":3}}"#, "only keys of which each has the form"),
            (
                r#"{"m":{"a":2}}"#,
                "only values of which each is at least 3",
            ),
        ],
    );
}

const WRITTEN: &str = r###"use roles { owner }

/// What a shop sends.
public type Payment from r"""
  {
    "type": "object",
    "required": ["kind"],
    "properties": {
      "kind": { "enum": ["card", "bank"] },
      "card": { "$ref": "#/$defs/card" }
    },
    "if": { "properties": { "kind": { "const": "card" } } },
    "then": { "required": ["card"] },
    "$defs": { "card": { "type": "string", "pattern": "^[0-9]{4}$" } }
  }
  """

type Note from r"""
  type: object
  required: [text]
  properties:
    text: { type: string, maxLength: 5 }
  """

workflow pay(p: Payment, n: Note) -> Text {
  access { run: [owner] }
  return "{p.kind} {p.card ?? "-"} {n.text}"
}

test "right" {
  run pay(p: Payment { kind: "card", card: "1234" }, n: Note { text: "hi" }) as owner
  expect result == "card 1234 hi"
}
test "no card" {
  run pay(p: Payment { kind: "card" }, n: Note { text: "hi" }) as owner
  expect refused "`card` is there"
}
test "too long" {
  run pay(p: Payment { kind: "bank" }, n: Note { text: "hello you" }) as owner
  expect refused "at most 5 characters"
}
"###;

#[test]
fn a_schema_may_stand_in_the_program() {
    let d = tree("written", &[("main.leash", WRITTEN)]);
    passes(&d, "main.leash", 3);
    let (ok, said) = leash(&d, &["fmt", "main.leash", "--check", "yes"]);
    assert!(ok, "{said}");
    // The same as one text, with no folder.
    let p = Program::parse(WRITTEN).unwrap();
    assert!(p.test().iter().all(|r| r.failures.is_empty()));
    let (ok, said) = leash(&d, &["doc", "main.leash"]);
    assert!(ok, "{said}");
    let page = std::fs::read_to_string(d.join(".leash/doc/program.md")).unwrap();
    assert!(
        page.contains("\"then\": { \"required\": [\"card\"] },"),
        "{page}"
    );

    // What is wrong in it is said at its own line, in JSON and in YAML.
    let wrong = |from: &str, to: &str, at: &str, why: &str| {
        let src = WRITTEN.replacen(from, to, 1);
        assert_ne!(src, WRITTEN);
        let d = tree("written-wrong", &[("main.leash", &src)]);
        refused(&d, "main.leash", &[at, why]);
        let errs = Program::parse(&src).err().unwrap_or_default().join("\n");
        assert!(errs.contains(why), "{errs}");
    };
    wrong("\"kind\"],\n", "\"kind\",],\n", "main.leash:7:", "not JSON");
    wrong(
        "maxLength: 5 }",
        "maxLength: 5",
        "main.leash:23:",
        "neither JSON nor YAML",
    );
    wrong(
        "#/$defs/card\"",
        "#/$defs/crad\"",
        "main.leash:4:",
        "there is nothing there",
    );
    wrong(
        "\"$ref\": \"#/$defs/card\"",
        "\"$ref\": \"card.json\"",
        "main.leash:4:",
        "card.json",
    );
}

/// What a schema says in no way that JSON Schema knows holds a value to
/// nothing: a type there is not is refused, the rest is told.
#[test]
fn a_slip_in_a_schema_is_said() {
    let refused_as = |schema: &str, why: &str| {
        let main = format!(
            "type T from r\"\"\"{schema}\"\"\"\nmain(t: T) -> Text {{ return \"{{t}}\" }}\n"
        );
        let d = tree("slip", &[("main.leash", &main)]);
        refused(&d, "main.leash", &[why]);
    };
    refused_as(
        r#"{"type": "objekt"}"#,
        r#"the type is "objekt", and there is no such type (did you mean `object`?)"#,
    );
    refused_as(
        r#"{"type": "object", "properties": {"n": {"type": "int"}}}"#,
        r#"the type of `n` is "int", and there is no such type (write "integer")"#,
    );
    refused_as(
        r##"{"type": "object", "properties": {"n": {"$ref": "#/$defs/k"}}, "$defs": {"k": {"type": ["string", "nul"]}}}"##,
        r#"the type of `k` is "nul""#,
    );
    refused_as(
        r#"{"type": "array", "items": {"type": 3}}"#,
        "the type is 3, and there is no such type",
    );
    let schema = r#"{"$schema": "https://acme.example/own", "type": "object", "x-shown": {"type": "slider"}, "properties": {
  "m": {"type": "integer", "minimum": "3"}, "r": {"type": "string", "required": true}, "a": {"type": "any"},
  "w": {"type": "string", "minLength": -1}, "p": {"const": null}}, "required": ["p"]}"#;
    let main = format!("type T from r\"\"\"{schema}\"\"\"\nmain(t: T) -> Text {{ return \"{{t}}\" }}\ntest \"null\" {{ run main(t: {{ p: none }})  expect done }}\ntest \"no null\" {{ run main(t: {{ p: 3 }})  expect refused \"must be none\" }}\n");
    let d = tree("slips", &[("main.leash", &main)]);
    passes(&d, "main.leash", 2);
    let (_, said) = leash(&d, &["analyze", "main.leash"]);
    for why in [
        "`minimum` of `m` is the text \"3\", which holds nothing: it takes a number",
        "`required` of `r` is true, which holds nothing",
        "the type of `a` is \"any\", which JSON Schema does not have: any value is taken there",
        "`minLength` of `w` is -1, which holds nothing",
        "its `$schema` is \"https://acme.example/own\", whose rules are not known here",
    ] {
        assert!(said.contains(why), "no `{why}` in: {said}");
    }
    // (Not of what stands under a key that is no keyword.)
    assert_eq!(said.matches("is looser than").count(), 5, "{said}");
}

#[test]
fn a_type_may_say_that_there_is_no_other_field() {
    let src = r##"
use roles { owner }
type Item {
  name: Text
  count: Int?
  require no other field else "an item has a name and a count"
}
type Order { items: List<Item>  note: Text? }
type Strict { a: Int  require a > 0 else "a is over 0"  require no other field }
workflow read(t: Text) -> Text {
  access { run: [owner] }
  return Item.from_json(t).name
}
workflow take(o: Order) -> Int { access { run: [owner] }  return o.items.len }
workflow more(i: Item) -> Text { access { run: [owner] }  return Item { ...i, count: 2 }.to_json }
workflow strict(t: Text) -> Int { access { run: [owner] }  return Strict.from_json(t).a }
test "one more" {
  run read(t: "\{\"name\":\"a\",\"colour\":\"red\"\}") as owner
  expect failed "an item has a name and a count"
}
test "its own" {
  run read(t: "\{\"name\":\"a\",\"count\":1\}") as owner
  expect result == "a"
}
test "a copy" { run more(i: Item { name: "a" }) as owner  expect result.contains("2") }
test "said by itself" {
  run strict(t: "\{\"a\":0,\"b\":1\}") as owner
  expect failed "it has no field beside those of its type"
}
"##;
    let d = tree("no-other", &[("main.leash", src)]);
    passes(&d, "main.leash", 4);
    let (ok, said) = leash(&d, &["fmt", "main.leash", "--check", "yes"]);
    assert!(said.contains("1 file(s)") || ok, "{said}");
    let run = |v: &str| {
        let o = format!("o={v}");
        leash(
            &d,
            &[
                "run",
                "main.leash",
                "--workflow",
                "take",
                &o,
                "--as",
                "owner",
            ],
        )
    };
    // In a list, and not of what the type around it says.
    let (ok, said) = run(r#"{"items":[{"name":"a"},{"name":"b","cuont":2}]}"#);
    assert!(
        !ok && said.contains("there is `cuont` (did you mean `count`?)"),
        "{said}"
    );
    let (ok, said) = run(r#"{"items":[{"name":"a"}],"colour":1}"#);
    assert!(ok, "{said}");

    let wrong = |body: &str, why: &str| {
        let src = format!("use roles {{ owner }}\n{body}\nworkflow w() -> Int {{ access {{ run: [owner] }}  return 1 }}\n");
        let errs = Program::parse(&src).err().unwrap_or_default().join("\n");
        assert!(errs.contains(why), "{errs}");
    };
    wrong(
        "type A { a: Int  require no more fields }",
        "`require no other field` says that",
    );
    wrong(
        "api s { url: \"https://a.example\"  tool t(a: Int) -> Int get \"/a\" \"A.\" require no other field }",
        "is said of a type",
    );
}

#[test]
fn a_union_of_one_form_keeps_its_fields_beside_other_conditions() {
    holds(
        "one-form",
        r#"{"type":"object","properties":{"e":{"type":"string"}},"unevaluatedProperties":false,
          "anyOf":[{"type":"object","properties":{"k":{"enum":["one","two"]}},"required":["k"]}],
          "dependentSchemas":{"e":{"properties":{"c":{"enum":[1,3]}}}}}"#,
        &[r#"{"k":"one"}"#, r#"{"k":"two","e":"u","c":3}"#],
        &[
            (r#"{"e":"u"}"#, "no `k`"),
            (
                r#"{"k":"one","e":"u","c":2}"#,
                "where `e` is there, `c` is not there or `c` is 1 or 3",
            ),
            (r#"{"k":"one","c":1}"#, "`c`"),
        ],
    );
}

#[test]
fn a_field_named_by_a_word_of_the_language_is_read_and_what_it_is_held_to_is_told() {
    let schema = r#"{"type":"object","properties":{"return":{"type":"string","minLength":2},"none":{"type":"string"},
      "match":{"type":"string","minLength":2},"n":{"type":"integer","minimum":3}},"dependentRequired":{"match":["n"]}}"#;
    let src = "use roles { owner }\ntype T from \"s.json\"\nworkflow w(x: T) -> Text {\n  access { run: [owner] }\n  return \"{x.return ?? \"-\"} {x.match ?? \"-\"}\"\n}\n";
    let d = tree("words", &[("main.leash", src), ("s.json", schema)]);
    let run = |v: &str| {
        let x = format!("x={v}");
        leash(
            &d,
            &["run", "main.leash", &x, "--as", "owner", "--quiet", "yes"],
        )
    };
    let (ok, said) = run(r#"{"return":"ab","match":"bc","n":3}"#);
    assert!(ok && said.contains("ab bc"), "{said}");
    let (ok, said) = run(r#"{"match":"bc"}"#);
    assert!(!ok && said.contains("where `match` is there"), "{said}");
    let (ok, said) = run(r#"{"return":"a"}"#);
    assert!(!ok && said.contains("`return`"), "{said}");
    let (ok, said) = run(r#"{"none":"a"}"#);
    assert!(ok && said.contains("- -"), "{said}");
    let (_, said) = leash(&d, &["analyze", "main.leash"]);
    assert!(!said.contains("looser-than-schema"), "{said}");
}

#[test]
fn types_that_share_types_on_and_on_are_no_work_without_end() {
    // Each holds the next one three times: written out in full, that is 3^40.
    let n = 40;
    let types: String = (0..n)
        .map(|i| {
            let t = i + 1;
            format!("type A{i} {{ a: A{t}?  b: A{t}?  c: List<A{t}> }}\n")
        })
        .collect();
    let src = |last: &str| {
        format!(
            r#"use roles {{ owner }}
{types}type A{n} {{ {last} }}
agent maker {{ provider: anthropic  model: "claude-haiku-5-5" }}
workflow w() -> Int {{
  access {{ run: [owner] }}
  task make -> x: A0 {{ by: maker  goal: "make one"  ensure x.c.len < 9 else "short" }}
  return x.c.len
}}
test "made" {{
  task make returns {{ c: [] }}
  run w() as owner
  expect result == 0
}}
"#
        )
    };
    let p = Program::parse(&src("a: Text?")).unwrap();
    assert!(p.test().iter().all(|r| r.failures.is_empty()));
    // A change to the innermost is a change to what is built on it.
    assert_ne!(p.plan, Program::parse(&src("a: Int?")).unwrap().plan);

    // And a schema whose parts name one another so.
    for (k, why) in [("allOf", "lead to one another so often"), ("anyOf", "")] {
        let mut defs: Vec<String> = (0..9)
            .map(|i| {
                let to = format!("{{\"$ref\":\"#/$defs/x{}\"}}", i + 1);
                format!("\"x{i}\":{{\"{k}\":[{}]}}", vec![to; 10].join(","))
            })
            .collect();
        defs.push(r#""x9":{"type":"object","properties":{"a":{"type":"string"}}}"#.into());
        let schema = format!(
            "{{\"$ref\":\"#/$defs/x0\",\"$defs\":{{{}}}}}",
            defs.join(",")
        );
        let errs = Program::parse(&format!("type T from r\"\"\"\n{schema}\n\"\"\"\n"));
        let errs = errs.err().unwrap_or_default().join("\n");
        assert!(errs.contains(why), "{k}: {errs}");
    }
}

const TICKETS: &str = r#"use roles { owner }
type Status = "open" | "on hold" | Text
type Short = "a" | "b" | Text { require it.len < 9 else "too long" }
type Ticket { id: Text, status: Status, was: Status? }
enum Got { Found(status: Status)  Lost }
api desk {
  url: "https://desk.example"
  tool read_it(id: Text) -> Ticket get "/t/{id}" "Reads one."
  tool set_it(id: Text, status: Status) -> Text post "/t/{id}" "Sets it."
}
fn word(s: Status) -> Text { match s { "open" => "O"  "on hold" => "H"  _ => "? {s}" } }
fn of(g: Got) -> Text { match g { Found(status: "open") => "yes"  Found(s) => "is {s}"  Lost => "no" } }
main(id: Text, short: Short = "b") -> Text {
  call read_it(id: id) -> t: Ticket
  let s = t.status
  if s == "open" { return "open" }
  if t.was != none and t.was == "on hold" { say "was held" }
  call set_it(id: id, status: t.status) -> x: Text
  call set_it(id: id, status: "open") -> y: Text
  return "{word(t.status)}, {of(Found(status: s))} {t.status.upper} {short}"
}
test "a word that nobody listed" {
  tool read_it returns Ticket { id: "1", status: "gone", was: "sold" }
  tool set_it returns "ok"
  run main(id: "1") as owner
  expect result == "? gone, is gone GONE b"
  expect result != "opne"
}
test "one that is" {
  tool read_it returns { id: "1", status: "open", was: none }
  run main(id: "1") as owner
  expect result == "open"
}
test "what else it is held to" {
  tool read_it returns { id: "1", status: "open", was: none }
  run main(id: "1", short: "far too long") as owner
  expect refused "too long"
}
"#;

/// `| Text` after the words: another may come, and a slip is still a slip.
#[test]
fn a_text_may_be_another_word_than_those_it_lists() {
    let src = TICKETS.replace(" and ", " && ");
    let at = tree("open", &[("main.leash", src.as_str())]);
    passes(&at, "main.leash", 3);
    let (ok, said) = leash(&at, &["fmt", "--check", "main.leash"]);
    assert!(ok || said.contains("to format"), "{said}");
    for (is, slip, says) in [
        ("s == \"open\"", "s == \"opne\"", "\"opne\" is no word that `Status` lists (did you mean `open`?): it has \"open\", \"on hold\". Where it may be that too, add it to the type"),
        ("s == \"open\"", "\"Open\" == t.status", "\"Open\" is no word that `Status` lists"),
        ("t.was == \"on hold\"", "t.was != \"onhold\"", "\"onhold\" is no word"),
        ("_ => \"? {s}\"", "o => if o == \"opne\" { \"\" } else { o }", "\"opne\" is no word"),
        ("match s { \"open\"", "match s { \"opened\"", "\"opened\" is no word"),
        ("Found(status: \"open\")", "Found(status: \"opened\")", "\"opened\" is no word"),
        ("status: \"open\") -> y", "status: \"closed\") -> y", "\"closed\" is no word"),
        ("  let s = t.status\n", "  let s = t.status\n  let k: Status = \"nope\"\n", "\"nope\" is no word"),
        ("of(Found(status: s))", "of(Found(status: \"held\"))", "\"held\" is no word"),
        ("  _ => \"? {s}\"", "", "leaves out any text that `Status` does not list"),
        ("\"on hold\" | Text\n", "\"on hold\" | Text | \"x\"\n", "`Text` is any other word: it comes last"),
        ("\"open\" | \"on hold\" | Text\n", "Text | \"open\"\n", "the words come first, and `Text` after them"),
        ("\"on hold\" | Text\n", "\"on hold\" | Int\n", "after `|` stands another of the words, in quotes, or `Text`"),
        ("\"on hold\" | Text\n", "\"open\" | Text\n", "type `Status` says \"open\" twice"),
    ] {
        assert!(src.contains(is), "{is}");
        refused(&tree("open", &[("main.leash", &src.replacen(is, slip, 1))]), "main.leash", &[says]);
    }
}

/// An agent is told the words, and what outsiders wrote is no safer for them.
#[test]
fn the_words_are_told_and_the_text_is_what_it_was() {
    let src = r#"use roles { owner }
type Status = "open" | "shut" | Text
type Kind = "open" | "shut"
type T { status: Status, kind: Kind }
agent a { provider: anthropic  model: "claude-haiku-5-5" }
api desk {
  url: "https://desk.example"
  tool read_it(id: Text) -> T untrusted get "/t/{id}" "Reads one."
  tool act(what: Text) -> Text post "/act" "Acts."
}
main(id: Text) -> Text {
  call read_it(id: id) -> t: T
  call act(what: t.kind) -> x: Text
  return x
}
workflow of_agent(id: Text) -> Status {
  task look -> s: Status { by: a  goal: "What is it?"  ensure s.len > 0 }
  return s
}
"#;
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let schema = leash::expr::schema(&leash::ast::Type::Named("Status".into()), &p.file);
    assert_eq!(schema["type"], "string");
    assert!(schema.get("enum").is_none(), "{schema}");
    let told = schema["description"].as_str().unwrap();
    assert!(
        told.contains("One of \"open\", \"shut\", or another text"),
        "{told}"
    );
    let said = Program::parse(&src.replace("t.kind", "t.status"))
        .err()
        .unwrap()
        .join("\n");
    assert!(said.contains("untrusted"), "{said}");
}
