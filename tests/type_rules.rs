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
        r#"{"type":"object","required":["a"],"minProperties":2,"additionalProperties":false,"properties":{"a":{"type":"string","pattern":"(?=x)y","format":"email"},"b-c":{"type":"string"},"n":{"type":"integer","format":"int64"}}}"#,
    );
    let (ok, said) = leash(&d, &["analyze", "main.leash"]);
    assert!(ok, "{said}");
    for w in [
        "looser-than-schema",
        "of `a`, the pattern (?=x)y is not one that can be read here",
        "the field \"b-c\", which is no name a field has",
        "what `minProperties` says of T",
        "that T has no other fields (`additionalProperties: false`): one more is let through",
        "the `format` of `a` (email): any text is taken there",
        "main.leash:2:",
    ] {
        assert!(said.contains(w), "no `{w}` in: {said}");
    }
    for (name, says, schema, why) in [
        (
            "address",
            "s.json",
            r#"{"type":"object","properties":{"a":{"$ref":"https://example.com/a.json"}}}"#,
            "is at an address",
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
        (
            "short",
            "s.json",
            r#"{"type":"string","maxLength":5}"#,
            "write `Text` where `T` is meant; what it is held to besides (has at most 5 characters) goes in a `require`",
        ),
        (
            "list",
            "s.json",
            r#"{"type":"array","items":{"type":"string"}}"#,
            "write `List<Text>` where `T` is meant",
        ),
        (
            "forms",
            "s.json",
            r#"{"oneOf":[{"type":"object","properties":{"a":{"type":"string"}}},{"type":"object","properties":{"b":{"type":"string"}}}]}"#,
            "read it as `Json`",
        ),
        (
            "field",
            "s.json",
            r#"{"type":"object","required":["a-b"],"properties":{"a-b":{"type":"string"}}}"#,
            "its field \"a-b\" must be there",
        ),
        ("broken", "s.json", "{\"type\": ", "not JSON"),
    ] {
        refused(
            &with(name, says, schema),
            "main.leash",
            &[why, "main.leash:2"],
        );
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
