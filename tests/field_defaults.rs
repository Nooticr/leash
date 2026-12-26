//! What a field is where nothing says it: `gift: Bool = false`. A value has
//! it from the moment it comes to be, wherever it comes from.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

fn folder(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-usual-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    for (file, text) in files {
        std::fs::write(d.join(file), text).unwrap();
    }
    d
}

/// The exit code and everything said.
fn leash(dir: &Path, args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let said = [out.stdout, out.stderr].concat();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&said).into_owned(),
    )
}

fn refused(src: &str) -> String {
    match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    }
}

/// Its tests pass.
fn passes(src: &str) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    let all = p.test();
    assert!(!all.is_empty());
    for t in all {
        assert!(t.failures.is_empty(), "{}: {:?}", t.name, t.failures);
    }
}

fn gives(p: &Program, workflow: &str, inputs: Value) -> Value {
    let run = Engine::live(p).run(Some(workflow), &inputs, &json!({}), "owner");
    match run.unwrap().outcome {
        Outcome::Done(v) => v,
        o => panic!("{o:?}"),
    }
}

const ORDER: &str = r#"use roles { owner }

type Mood = "calm" | "cross"
enum Way { Post(days: Int) Desk }
type Address { city: Text  land: Text = "FR" }
type Order {
  id: Text
  gift: Bool = false
  qty: Int = 1
  mood: Mood = "calm"
  tags: List<Text> = ["new"]
  price: Money = 0.00 EUR
  way: Way = Post(3)
  from: Address = { city: "Lyon" }
  by: Text?
}
"#;

fn whole(id: &str) -> Value {
    json!({
        "id": id, "gift": false, "qty": 1, "mood": "calm", "tags": ["new"],
        "price": {"money": "0.00", "currency": "EUR"}, "way": {"is": "Post", "days": 3},
        "from": {"city": "Lyon", "land": "FR"}, "by": null,
    })
}

fn same(got: &Value, id: &str) {
    let want = whole(id);
    for (k, v) in want.as_object().unwrap() {
        if k == "price" {
            assert_eq!(got[k]["money"], v["money"], "{got}");
            continue;
        }
        assert_eq!(&got[k], v, "`{k}` of {got}");
    }
    // Each stands where its type has it.
    let said = |v: &Value| -> Vec<String> { v.as_object().unwrap().keys().cloned().collect() };
    let mut order = said(&want);
    order.retain(|k| said(got).contains(k));
    assert_eq!(said(got), order);
}

#[test]
fn a_record_the_program_writes_and_an_input_have_them() {
    let p = Program::parse(&format!(
        "{ORDER}
workflow main(o: Order) -> List<Order> {{
  let two: List<Order> = [{{ id: \"c\" }}, {{ id: \"d\", gift: false }}]
  return [o, Order {{ id: \"b\" }}] + two
}}
workflow over() -> Order {{
  let a = Order {{ id: \"a\", qty: 4, from: {{ city: \"Rome\", land: \"IT\" }} }}
  return Order {{ ...a, id: \"z\" }}
}}
"
    ))
    .unwrap();
    let all = gives(&p, "main", json!({"o": {"id": "a", "gift": null}}));
    for (v, id) in all.as_array().unwrap().iter().zip(["a", "b", "c", "d"]) {
        same(v, id);
    }
    // What a record is made of brings its own, and not the defaults.
    let z = gives(&p, "over", json!({}));
    assert_eq!(z["qty"], 4);
    assert_eq!(z["from"], json!({"city": "Rome", "land": "IT"}));
    assert_eq!(z["id"], "z");
}

#[test]
fn what_is_read_from_a_text_has_them() {
    let p = Program::parse(&format!(
        "{ORDER}
type Row {{ id: Text  qty: Int = 1  gift: Bool = true  note: Text = \"none\" }}
type Bill {{ id: Text  qty: Int = 1  tags: List<Text> = [\"new\"]  lines: List<Row> = [] }}
workflow json() -> Order {{ return Order.from_json(\"\\{{\\\"id\\\": \\\"j\\\"\\}}\") }}
workflow csv() -> List<Row> {{ return Row.from_csv(\"id;qty;note\\na;;\\nb;7;x\\n\") }}
workflow xml() -> Bill {{ return Bill.from_xml(r\"<bill id='a'><qty/><lines><id>s</id></lines></bill>\") }}
"
    ))
    .unwrap();
    same(&gives(&p, "json", json!({})), "j");
    // An empty cell says no number; for a text, it is the empty text.
    assert_eq!(
        gives(&p, "csv", json!({})),
        json!([
            {"id": "a", "qty": 1, "gift": true, "note": ""},
            {"id": "b", "qty": 7, "gift": true, "note": "x"},
        ])
    );
    let row = json!({"id": "s", "qty": 1, "gift": true, "note": "none"});
    assert_eq!(
        gives(&p, "xml", json!({})),
        json!({"id": "a", "qty": 1, "tags": ["new"], "lines": [row]})
    );
}

/// A model, tools, a signal, a queue, a memory, a note: a program that names
/// no field it does not need.
#[test]
fn what_a_model_a_tool_a_signal_or_a_queue_gives_has_them() {
    passes(
        r#"use roles { owner }

type Kind = "small" | "big"
type Reply { text: Text  urgent: Bool = false  tags: List<Text> = [] }
type Item { id: Text  weight: Int = 5  kind: Kind = "small" }
type Stay { guest: Text  nights: Int = 1  vip: Bool = false }
agent writer { provider: anthropic  model: "claude-haiku-5-5" }
api shop { url: "https://shop.example.com"
  tool look(id: Text) -> Item get "/items/{id}" "An item of the shop."
  tool put(item: Item) -> Json post "/items" "Puts an item in the shop."
}
queue jobs: Item by id
memory stays: Stay by guest
signal came: Item
notes stock { last: Item = { id: "none" } }
rule heavy(i: Item) = i.weight > 4

workflow main(topic: Text) -> Text {
  task write -> r: Reply {
    by: writer
    prompt: "Write of {topic}."
    ensure r.text.len > 0
    on fail { notify owner "no text" }
  }
  call look(id: "7") -> it: Item
  call put(item: { id: "9" }) -> done: Json
  remember stays("ana") { nights: 2 }
  recall stays("ana") -> ana
  let before = stock.last.weight
  note stock.last = { id: "s" }
  emit came({ id: "e" })
  let all = Map { "a": it }.with("b", { id: "b" })
  return "{r.urgent} {r.tags.len} {it.weight} {it.kind} {ana?.vip} {before} {stock.last.weight} {heavy({ id: "h" })} {all.get("b")?.weight}"
}
workflow hear() -> Int {
  wait for signal came timeout 1d -> c
  return c?.weight ?? 0
}
workflow drain() -> Int {
  let all = for j in jobs.ready { yield j.weight }
  return all.sum
}
workflow told() -> Int {
  ask owner -> it: Item { label: "Which?" }
  return it.weight + stock.last.weight
}
test "all of them" {
  task write returns { text: "Hi" }
  tool look returns { id: "7" }
  tool put returns {}
  run main(topic: "x") as owner
  expect result == "false 0 5 small false 5 5 true 5"
  expect called put(item: { id: "9", weight: 5, kind: "small" })
}
test "a signal" { run hear() as owner  signal came(Item { id: "a" })  expect result == 5 }
test "a queue" { given queue jobs has [{ id: "a" }, { id: "b", weight: 2 }]  run drain() as owner  expect result == 7 }
test "a person" {
  given stock.last = { id: "k" }
  run told() as owner
  answer it with provide { id: "p" } as owner
  expect result == 10
}
"#,
    );
}

#[test]
fn a_type_that_takes_a_type_has_them_too() {
    passes(
        r#"use roles { owner }
type Page<T> { items: List<T> = []  size: Int = 10  next: T? }
fn rest<T>(p: Page<T>) -> Int = p.size - p.items.len
workflow main() -> Int {
  let p = Page { items: [1, 2] }
  let q: Page<Text> = {}
  return p.size + rest(q) + rest(Page { items: ["x"], size: 3 })
}
test "it" { run main()  expect result == 22 }
"#,
    );
}

/// What was kept before the field was there has it when it is read.
#[test]
fn what_was_kept_before_the_field_was_there_has_it() {
    let was = r#"use roles { owner }
type Guest { id: Text  nights: Int }
type Seen { last: Guest?  all: List<Guest> }
memory guests: Guest by id
queue todo: Guest by id
notes book { seen: Seen = { last: none, all: [] } }
workflow keep() -> Int {
  let g = Guest { id: "ana", nights: 2 }
  remember guests("ana") { nights: 2 }
  add todo g
  note book.seen = { last: g, all: [g] }
  return 1
}
"#;
    let now = r#"
workflow read() -> Text {
  recall guests("ana") -> g
  let all = for t in todo.ready { yield "{t.nights}{t.vip}{t.way}" }
  return "{g?.vip} {g?.way} | {all.join(",")} | {book.seen.last?.vip} {book.seen.all.first?.way}"
}
"#;
    let d = folder("before", &[("main.leash", was)]);
    let run = |w: &str| {
        let args = [
            "run",
            ".",
            "--workflow",
            w,
            "--as",
            "owner",
            "--quiet",
            "yes",
        ];
        leash(&d, &args)
    };
    assert_eq!(run("keep"), (0, "1\n".into()));
    let more = was.replace(
        "nights: Int }",
        "nights: Int  vip: Bool = false  way: Text = \"post\" }",
    );
    std::fs::write(d.join("main.leash"), more + now).unwrap();
    let (code, said) = run("read");
    assert_eq!(
        (code, said.trim()),
        (0, "false post | 2falsepost | false post"),
    );
}

#[test]
fn a_model_and_a_caller_are_told_of_them() {
    let p = Program::parse(&format!(
        "{ORDER}workflow main(o: Order) -> Text {{ return o.id }}"
    ))
    .unwrap();
    let s = leash::expr::schema(&leash::ast::Type::Named("Order".into()), &p.file);
    let all = s.to_string();
    let its = [
        s["required"].clone(),
        s["$defs"]["Order"]["required"].clone(),
    ];
    assert!(its.contains(&json!(["id"])), "{all}");
    assert!(all.contains(r#""default":["new"]"#), "{all}");
    assert!(all.contains(r#""default":1"#), "{all}");
}

#[test]
fn a_default_is_written_out_and_of_its_type() {
    let of = |field: &str| {
        refused(&format!(
            "use roles {{ owner }}\ntype A {{ b: Int  {field} }}\nworkflow main(a: A) -> Int {{ return 1 }}\n"
        ))
    };
    for (field, why) in [
        (
            "n: Int = \"x\"",
            "the default of `A.n`, which is an Int: expected Int, got the text \"x\"",
        ),
        ("n: Int = 1 + 2", "it is worked out where a record is made"),
        ("f: Text = now()", "`now(...)` is worked out"),
        (
            "f: Text = \"a {1}\"",
            "a text with a value in it is worked out",
        ),
        ("s: Secret = \"x\"", "never written in a program"),
        ("n: Int = 1 untrusted", "stands before its default"),
        ("again: A = { b: 1 }", "so without end"),
    ] {
        let said = of(field);
        assert!(said.contains(why), "{field}: {said}");
    }
    // The type is right, and the default that is held to it is not.
    let said = refused(
        "use roles { owner }\ntype P = Int { require it <= 100 else \"up to 100\" }\ntype A { p: P = 200 }\nworkflow main(a: A) -> Int { return 1 }\n",
    );
    assert!(said.contains("the default of `A.p`"), "{said}");
}

/// Types that refer to one another over and over: said, and at once.
#[test]
fn defaults_that_grow_without_end_are_refused_at_once() {
    let ten: String = (0..12).map(|i| format!(" f{i}: T = {{}}")).collect();
    let mut src = format!("use roles {{ owner }}\ntype T {{{ten} }}\n");
    for i in 0..30 {
        let n = i + 1;
        src += &format!("type A{i} {{ a: A{n} = {{}}  b: A{n} = {{}} }}\n");
    }
    src += "type A30 { x: Int = 1 }\ntype P { q: Q = {} }\ntype Q { p: P = {} }\nworkflow main() -> Int { return 1 }\n";
    let began = std::time::Instant::now();
    let said = refused(&src);
    assert!(began.elapsed().as_secs() < 20);
    assert!(
        said.contains("`T.f0` holds another of its own kind"),
        "{said}"
    );
    assert!(
        said.contains("`P.q` holds another of its own kind"),
        "{said}"
    );
    assert!(said.contains("holds more than 10,000 values"), "{said}");
    // Nothing is said of those that hold what is wrong.
    assert!(!said.contains("has no `"), "{said}");
}

#[test]
fn a_record_handed_on_under_a_name_is_not_given_them() {
    let src = |way: &str| {
        format!("use roles {{ owner }}\ntype B {{ a: Int  b: Bool = false }}\nfn f(b: B) -> Int = b.a\nworkflow main() -> Int {{\n  {way}\n}}\n")
    };
    let said = refused(&src("let r = { a: 1 }\n  return f(r)"));
    assert!(said.contains("this B is missing: b"), "{said}");
    assert!(said.contains("where it is written"), "{said}");
    let p = Program::parse(&src("let r = B { a: 1 }\n  return f(r) + f({ a: 2 })")).unwrap();
    assert_eq!(gives(&p, "main", json!({})), 3);
}

const SCHEMA: &str = r##"{ "type": "object", "required": ["id"],
  "properties": {
    "id": {"type": "string"},
    "qty": {"type": "integer", "minimum": 1, "default": 1},
    "way": {"enum": ["post", "desk"], "default": "post"},
    "ship-to": {"$ref": "#/$defs/place"},
    "rate": {"type": ["number", "null"], "default": 1.5},
    "note": {"type": "string"}
  },
  "$defs": { "place": {"type": "object",
    "properties": {"city": {"type": "string", "default": "Lyon"}, "land": {"type": "string"}},
    "default": {"land": "FR"}} } }"##;

#[test]
fn a_schema_has_its_own_and_the_program_asks_for_them() {
    let main = |with: &str| {
        format!("use roles {{ owner }}\ntype Order from \"order.json\"{with}\nworkflow main(o: Order) -> Order {{ return o }}\n")
    };
    let d = folder("schema", &[("order.json", SCHEMA)]);
    let of = |with: &str, o: Value| {
        std::fs::write(d.join("main.leash"), main(with)).unwrap();
        let p = Program::load(d.join("main.leash").to_str().unwrap()).unwrap();
        gives(&p, "main", json!({ "o": o }))
    };
    let all = of(" with defaults", json!({"id": "a", "rate": null}));
    assert_eq!(
        all,
        json!({"id": "a", "qty": 1, "way": "post", "ship-to": {"city": "Lyon", "land": "FR"}, "rate": null})
    );
    // Without the words, a default is what the schema says, and no more.
    let plain = of("", json!({"id": "a"}));
    assert!(plain["qty"].is_null(), "{plain}");
    let said = leash(&d, &["analyze", "."]).1;
    assert!(said.contains("with defaults"), "{said}");
    // One that has none has nothing to ask for.
    std::fs::write(
        d.join("order.json"),
        r#"{"type": "object", "properties": {"a": {"type": "string"}}}"#,
    )
    .unwrap();
    std::fs::write(d.join("main.leash"), main(" with defaults")).unwrap();
    let said = leash(&d, &["check", "."]).1;
    assert!(
        said.contains("no property there that may be left out has one"),
        "{said}"
    );
}

/// A fork gives a value that names what it changes and no more.
#[test]
fn a_fork_a_note_and_the_documentation_have_them() {
    let d = folder(
        "fork",
        &[(
            "main.leash",
            r#"use roles { owner }
/// What is sold.
type Item {
  id: Text
  /// In kilos.
  weight: Int = 5
}
notes stock { last: Item = { id: "none" } }
workflow main(i: Item) -> Int {
  run weigh(i) -> n
  return n + stock.last.weight
}
workflow weigh(i: Item) -> Int { return i.weight }
"#,
        )],
    );
    let run = [
        "run",
        ".",
        "--as",
        "owner",
        "--quiet",
        "yes",
        "--runs",
        "runs",
        "--input",
        r#"{"i": {"id": "a", "weight": 1}}"#,
    ];
    assert_eq!(leash(&d, &run), (0, "6\n".into()));
    let journal = std::fs::read_dir(d.join("runs"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .unwrap();
    let journal = journal.to_str().unwrap();
    let (code, said) = leash(
        &d,
        &[
            "fork",
            ".",
            journal,
            "--set",
            r#"i={"id": "b"}"#,
            "--to",
            "runs/two.jsonl",
        ],
    );
    assert_eq!(code, 0, "{said}");
    let on = ["run", ".", "--journal", "runs/two.jsonl", "--as", "owner"];
    let (code, said) = leash(&d, &on);
    assert!(code == 0 && said.ends_with("\n10\n"), "{said}");
    let (code, said) = leash(&d, &["doc", ".", "--out", "docs"]);
    assert_eq!(code, 0, "{said}");
    let page = std::fs::read_to_string(d.join("docs/program.md")).unwrap_or_default();
    assert!(page.contains("weight: Int = 5"), "{page}");
}

#[test]
fn a_program_is_laid_out_with_them_as_it_was_written() {
    let src = "use roles { owner }\ntype A {\n  a: Int = 1\n  note: Text untrusted = \"x\"\n}\ntype B from \"x.json\" with defaults\nworkflow main() -> Int { return 1 }\n";
    assert_eq!(leash::format::format(src).unwrap(), src);
}
