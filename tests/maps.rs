//! `Map<Text, T>`: values under texts, in the order the keys came. First
//! whole programs played by their own `test` blocks on the runtime, then
//! what `leash check` refuses, then what only Rust can see: the JSON
//! schema a model is told, what is held to the type from outside, and the
//! journal.

use leash::host::{open_spec, Call, Host, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};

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

/// The steps of a workflow that returns an Int, refused for `why`.
fn step_refused(steps: &str, why: &str) {
    refused(
        &format!("use roles {{ owner }}\nworkflow main() -> Int {{\n{steps}\n  return 1\n}}\n"),
        why,
    );
}

// ------------------------------------------------------------- played

#[test]
fn a_map_is_written_read_and_made_anew() {
    plays(
        r#"
use roles { owner }

fn total(m: Map<Text, Int>) -> Int = m.values.sum

workflow main() -> Text {
  let m: Map<Text, Int> = Map { "nord": 3, "sud": 4 }
  let who = "est"
  let m2 = m.with(who, 5).with("nord", 9)
  ensure m2.keys == ["nord", "sud", "est"]
  ensure m2.values == [9, 4, 5]
  ensure m2.entries == [("nord", 9), ("sud", 4), ("est", 5)]
  ensure m2.len == 3
  ensure m2.len() == 3
  ensure !m2.is_empty
  ensure (m2.get("nord") ?? 0) == 9
  ensure m2.get("ouest") == none
  ensure m2.has("sud") && !m2.has("ouest")
  ensure m2.without("sud").keys == ["nord", "est"]
  ensure m2.without("nowhere") == m2
  ensure m.merge(Map { "sud": 1, "x": 2 }) == Map { "nord": 3, "sud": 1, "x": 2 }
  ensure m.map_values(v => v * 10) == Map { "nord": 30, "sud": 40 }
  ensure m2.filter((k, v) => v > 4 && k != "est").keys == ["nord"]
  ensure total(m2) == 18
  // What was there is as it was: a map is a value.
  ensure m.keys == ["nord", "sud"]
  // The same keys with the same values, in any order.
  ensure Map { "a": 1, "b": 2 } == Map { "b": 2, "a": 1 }
  ensure Map { "a": 1 } != Map { "a": 2 }
  let empty: Map<Text, Int> = Map {}
  ensure empty.is_empty && empty.len == 0 && empty.keys == []
  let k = "z"
  let spaced = Map { "{k}1": 1, "a key, with spaces": 2 }
  ensure spaced.keys == ["z1", "a key, with spaces"]
  return "ok"
}

test "maps" {
  run main() as owner
  expect done
  expect result == "ok"
}
"#,
    );
}

#[test]
fn a_map_is_made_from_a_list_and_gone_through() {
    plays(
        r#"
use roles { owner }
type Lead { name: Text, size: Int }

workflow main() -> List<Text> {
  let leads = [Lead { name: "Nord", size: 3 }, Lead { name: "Sud", size: 5 }]
  let by_name = leads.to_map(l => l.name.lower)
  ensure (by_name.get("sud")?.size ?? 0) == 5
  ensure by_name.keys == ["nord", "sud"]
  // A key that comes again takes the later value, in the first one's place.
  let pairs = [("a", 1), ("b", 2), ("a", 3)]
  ensure pairs.to_map == Map { "a": 3, "b": 2 }
  ensure pairs.to_map.keys == ["a", "b"]
  ensure pairs.to_map().len == 2
  // `.group_by` gives pairs: a map of them.
  let sizes = leads.group_by(l => if l.size > 4 { "big" } else { "small" }).to_map
  ensure (sizes.get("big")?.len ?? 0) == 1
  let lines = for (name, lead) in by_name {
    yield "{name}={lead.size}"
  }
  ensure lines == ["nord=3", "sud=5"]
  let more = for e in by_name.entries {
    yield e.0
  }
  ensure more == ["nord", "sud"]
  return lines
}

test "made and gone through" {
  run main() as owner
  expect done
  expect result == ["nord=3", "sud=5"]
}
"#,
    );
}

/// A key may be the name of one of a map's methods: `m.keys` is still its
/// keys. A record's field of that name is still the field, and a program's
/// method of that name is still the program's.
#[test]
fn a_key_that_is_the_name_of_a_method_is_still_a_key() {
    plays(
        r#"
use roles { owner }
type Stats { len: Int, keys: List<Text> }
type Lead { name: Text, size: Int }
impl Lead {
  fn get(self, k: Text) -> Text = "{self.name}:{k}"
  fn values(self) -> Int = self.size
}

fn first_key<T>(m: Map<Text, T>) -> Text? = m.keys.first
fn sizes(ms: List<Map<Text, Int>>) -> List<Int> = ms.map(m => m.len)

workflow main() -> Text {
  let m = Map { "keys": 1, "len": 2, "values": 3 }
  ensure m.keys == ["keys", "len", "values"]
  ensure m.len == 3
  ensure m.values() == [1, 2, 3]
  ensure (m.get("len") ?? 0) == 2
  let s = Stats { len: 7, keys: ["x"] }
  ensure s.len == 7
  ensure s.keys == ["x"]
  let lead = Lead { name: "ana", size: 4 }
  ensure lead.get("k") == "ana:k"
  ensure lead.values() == 4
  ensure (first_key(m) ?? "") == "keys"
  ensure sizes([m, Map { "a": 1 }]) == [3, 1]
  ensure "{m.keys.len} keys" == "3 keys"
  return "ok"
}

test "keys" {
  run main() as owner
  expect result == "ok"
}
"#,
    );
}

/// A map of a type an `fn` takes, in an `fn` written out for each type.
#[test]
fn a_map_in_an_fn_that_takes_types() {
    plays(
        r#"
use roles { owner }
type Lead { name: Text, size: Int }
trait Describe {
  fn describe(self) -> Text
}
impl Describe for Lead {
  fn describe(self) -> Text = self.name
}
fn names<T: Describe>(m: Map<Text, T>) -> Text = "{m.keys.join(",")}/{m.values.map(x => x.describe()).join(",")}/{m.len}"
fn ks<T: Describe>(m: Map<Text, T>) -> List<Text> = m.keys
fn n<T: Describe>(m: Map<Text, T>) -> Int = m.len
workflow main() -> Text {
  let m = Map { "a": Lead { name: "ana", size: 1 }, "b": Lead { name: "bo", size: 2 } }
  let odd = Map { "keys": Lead { name: "cy", size: 3 }, "len": Lead { name: "di", size: 4 } }
  ensure ks(odd) == ["keys", "len"]
  ensure n(odd) == 2
  return names(m)
}
test "written out" {
  run main() as owner
  expect result == "a,b/ana,bo/2"
  expect Map { "keys": 5 }.keys == ["keys"]
  expect Map { "len": 5, "b": 6 }.len == 2
}
"#,
    );
}

#[test]
fn a_map_goes_to_json_and_back() {
    plays(
        r#"
use roles { owner }
type Stock { name: Text, counts: Map<Text, Int>, notes: Map<Text, List<Text>>? }

workflow main() -> Text {
  let s = Stock { name: "depot", counts: Map { "zeta": 1, "alpha": 2 } }
  ensure "{s.counts}" == "{\"zeta\":1,\"alpha\":2}"
  let back = Stock.from_json(s.to_json)
  ensure back == s
  ensure back.counts.keys == ["zeta", "alpha"]
  let read = Stock.from_json("{\"name\": \"x\", \"counts\": {\"b\": 2, \"a\": 1}, \"notes\": {\"b\": [\"late\"]}}")
  ensure read.counts.keys == ["b", "a"]
  ensure (read.notes?.get("b") ?? []) == ["late"]
  return "{s.counts}"
}

test "json" {
  run main() as owner
  expect done
  expect result == "{\"zeta\":1,\"alpha\":2}"
}
"#,
    );
    // What is not a map of numbers stops the run, and says where.
    let p = accepted(
        r#"
use roles { owner }
type Stock { counts: Map<Text, Int> }
workflow main(raw: Text) -> Int {
  let s = Stock.from_json(raw)
  return s.counts.len
}
"#,
    );
    let mut host = Scripted::new(json!(null));
    let r = Engine::new(&p, &mut host)
        .run(
            None,
            &json!({"raw": "{\"counts\": {\"a\": \"one\"}}"}),
            &json!({}),
            "owner",
        )
        .unwrap();
    match &r.outcome {
        Outcome::Failed(m) => assert!(m.contains("key \"a\""), "{m}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_task_hands_in_a_map() {
    plays(
        r#"
use roles { owner }
agent counter { provider: http url: "http://agent.invalid" on fail { retry 2 notify owner "gave up" abort } }
type Tally { counts: Map<Text, Int>, note: Text }

workflow main() -> Int {
  agent: counter
  tally: Tally = task count {
    goal: "Count the tickets of each team"
    ensure tally.counts.len > 0
    ensure tally.counts.values.all(n => n >= 0)
  }
  return tally.counts.values.sum
}

test "a map comes back from a task" {
  run main() as owner
  task count returns { counts: { billing: 3, bugs: 4 }, note: "ok" }
  expect done
  expect result == 7
}

test "a value of the wrong type is refused, then the right one taken" {
  run main() as owner
  task count returns { counts: { billing: "three" }, note: "ok" }
    then returns { counts: { billing: 3 }, note: "ok" }
  expect done
  expect result == 3
  expect event output.rejected in count
}

test "an empty map is refused by the check" {
  run main() as owner
  task count returns { counts: {}, note: "ok" }
    then returns { counts: { a: 1 }, note: "ok" }
  expect done
  expect result == 1
  expect event task.attempt_failed in count
}
"#,
    );
}

// ------------------------------------------------------------- refused

#[test]
fn what_check_refuses_of_maps() {
    step_refused(
        r#"  let m = Map { "a": 1, "b": "x" }"#,
        "a map holds one type of value, and this one holds an Int and a Text",
    );
    step_refused(
        "  let m = Map { \"a\": 1 }\n  let x = m.get(3)",
        "the key given to `.get` is an Int, where a Text is expected",
    );
    step_refused(
        "  let m: Map<Int, Text> = Map {}",
        "the keys of a map are texts, as JSON's are",
    );
    step_refused(
        "  let m: Map<Text> = Map {}",
        "a map says what its keys and its values are",
    );
    step_refused(
        "  let m = Map { \"a\": 1 }\n  let x = m.a",
        "a map has no field `.a`: the value under a key is read with `.get(\"a\")`",
    );
    step_refused(
        "  let m = Map { \"a\": 1 }\n  let x = m.size",
        "a map has `.len`",
    );
    step_refused(
        "  let m = Map { \"a\": 1 }\n  let x = m.contains(\"a\")",
        "has no `.contains`: a map has `.has`",
    );
    step_refused(
        "  let m = Map { \"a\": 1 }\n  let x = m.map(v => v)",
        "has no `.map`: a map has `.map_values`",
    );
    step_refused(
        "  let m = Map { \"a\": 1 }\n  let x = m.with(\"b\", \"two\")",
        "the value `.with` puts in the map is a Text, where an Int is expected",
    );
    step_refused(
        "  let m = Map { \"a\": 1, \"a\": 2 }",
        "the key \"a\" is written twice in this map",
    );
    step_refused(
        "  let m = Map { \"a\": 1 }\n  let x = m.merge(Map { \"b\": \"t\" })",
        "`.merge` takes a map of the same values",
    );
    step_refused(
        "  let x = [1, 2].to_map",
        "`.to_map` makes a map of (key, value) pairs",
    );
    step_refused(
        "  let x = [1, 2].to_map(n => n)",
        "the key `.to_map` gives an item is an Int, where a Text is expected",
    );
    step_refused(
        "  let m = Map { \"a\": 1 }\n  let x: Map<Text, Text> = m",
        "is given a Map<Text, Int>",
    );
    step_refused(
        "  let m = Map { a: 1 }",
        "a key of a map is a text in quotes",
    );
    step_refused(
        "  let m = Map { \"a\": 1 }\n  let x = m.get(\"a\") + 1",
        "may be none",
    );
    step_refused(
        "  let m = Map { \"a\": 1 }\n  let x = m.keys(1)",
        "`.keys` of a map takes nothing",
    );
    step_refused(
        "  let m = Map { \"a\": 1 }\n  let x = m.filter(v => true)\n  let y = m.map_values(3)",
        "`.map_values` takes what each value becomes",
    );
    step_refused(
        "  let m = Map { \"a\": 1 }\n  let x = for (a, b, c) in m { yield a }",
        "has no `.2`",
    );
    refused(
        "type Map { a: Int }\nuse roles { owner }\nworkflow main() -> Int { return 1 }\n",
        "`Map` is a type of the language",
    );
}

// ------------------------------------------------- outside the program

/// Answers each task with one value, and keeps what it was told.
struct Scripted {
    answer: Value,
    told: Vec<Value>,
}

impl Scripted {
    fn new(answer: Value) -> Self {
        Scripted {
            answer,
            told: vec![],
        }
    }
}

impl Host for &mut Scripted {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        let submit = req.tools.iter().find(|t| t.name == "submit").unwrap();
        self.told.push(submit.schema.clone());
        let out = submit.schema["required"][0].as_str().unwrap().to_string();
        Ok(Turn {
            calls: vec![ToolCall {
                id: "s".into(),
                name: "submit".into(),
                args: json!({out: self.answer.clone()}),
            }],
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, _: &str, _: &Value) -> Result<Value, String> {
        Ok(json!(""))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        Some(true)
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

const TALLY: &str = r#"
use roles { owner }
agent counter { provider: http url: "http://agent.invalid" on fail { retry 2 notify owner "gave up" abort } }
type Tally { counts: Map<Text, Int>, groups: Map<Text, List<Text>> }

workflow main(start: Map<Text, Int> = Map {}) -> Tally {
  agent: counter
  tally: Tally = task count {
    goal: "Count the tickets of each team, from {start}"
    ensure tally.counts.values.all(n => n >= 0)
  }
  return Tally { ...tally, counts: start.merge(tally.counts) }
}
"#;

/// The model is told a map is an object of any keys, each holding a value
/// of the one type; so is a caller of the workflow.
#[test]
fn a_model_and_a_caller_are_told_a_map_is_an_object_of_any_keys() {
    let p = accepted(TALLY);
    let mut host =
        Scripted::new(json!({"counts": {"zeta": 1, "alpha": 2}, "groups": {"a": ["x"]}}));
    let r = Engine::new(&p, &mut host)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(r.outcome, Outcome::Done(_)), "{:?}", r.outcome);
    let told = &host.told[0];
    let tally = &told["properties"]["tally"];
    assert_eq!(
        tally["properties"]["counts"]["type"],
        json!("object"),
        "{told}"
    );
    assert_eq!(
        tally["properties"]["counts"]["additionalProperties"],
        json!({"type": "integer"}),
        "{told}"
    );
    assert_eq!(
        tally["properties"]["groups"]["additionalProperties"],
        json!({"type": "array", "items": {"type": "string"}}),
        "{told}"
    );
    let wf = p.workflow(None).unwrap();
    let inputs = leash::endpoint::inputs_schema(&p.file, wf, &Default::default());
    assert_eq!(
        inputs["properties"]["start"]["additionalProperties"],
        json!({"type": "integer"}),
        "{inputs}"
    );
}

/// What is given from outside is held to the map's type; what is handed
/// out keeps the order its keys came in, and so does the journal.
#[test]
fn a_map_from_outside_is_held_to_its_type_and_keeps_its_order() {
    let p = accepted(TALLY);
    let answer = json!({"counts": {"zeta": 1, "alpha": 2}, "groups": {}});
    for (inputs, want) in [
        (
            json!({}),
            Ok(json!({"counts": {"zeta": 1, "alpha": 2}, "groups": {}})),
        ),
        (
            json!({"start": {"mid": 5, "zeta": 9}}),
            Ok(json!({"counts": {"mid": 5, "zeta": 1, "alpha": 2}, "groups": {}})),
        ),
        (json!({"start": {"mid": "five"}}), Err("input `start`")),
        (json!({"start": [1, 2]}), Err("input `start`")),
    ] {
        let mut host = Scripted::new(answer.clone());
        let mut events: Vec<Value> = vec![];
        let r = Engine::new(&p, &mut host)
            .on_event(|e| events.push(e.clone()))
            .run(None, &inputs, &json!({}), "owner")
            .unwrap();
        match (want, &r.outcome) {
            (Ok(v), Outcome::Done(got)) => {
                assert_eq!(got, &v, "{inputs}");
                // In the order the keys came, not sorted.
                let written = serde_json::to_string(&got["counts"]).unwrap();
                assert_eq!(written, serde_json::to_string(&v["counts"]).unwrap());
                let journal: String = events.iter().map(|e| e.to_string()).collect();
                assert!(journal.contains(r#"{"zeta":1,"alpha":2}"#), "{journal}");
            }
            (Err(why), Outcome::Failed(m)) => assert!(m.contains(why), "{inputs}: {m}"),
            (_, other) => panic!("{inputs}: {other:?}"),
        }
    }
    // What a model hands in that is not a map of numbers is not taken.
    let mut host = Scripted::new(json!({"counts": {"a": "one"}, "groups": {}}));
    let r = Engine::new(&p, &mut host)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(r.outcome, Outcome::Failed(_)), "{:?}", r.outcome);
}

/// A mail whose body someone outside wrote, and a tool that acts; `BODY`
/// is the workflow's steps.
fn desk(body: &str) -> String {
    format!(
        r#"
agent a {{ provider: http url: "http://agent.invalid" }}
use roles {{ owner }}
type Mail {{ id: Text, from: Text, body: Text untrusted }}
api crm {{
  url: "https://crm.example"
  tool next() -> Mail get "/next" "The next mail."
  tool send(to: Text, body: Text) -> Text once post "/send" "Send a reply."
}}
workflow main() -> Text {{
  agent: a
  on fail {{ retry 0 then notify owner "x" then abort }}
  call next() -> mail: Mail
{body}
}}
"#
    )
}

/// Text from outside put in a map is still text from outside, whichever
/// way it comes out: as a value, as a key, through a loop.
#[test]
fn text_from_outside_in_a_map_is_still_untrusted() {
    let acts = "`call send` acts, and its input `body` is untrusted text";
    for steps in [
        "  let m = Map { \"b\": mail.body }\n  call send(to: \"a@b.c\", body: m.get(\"b\") ?? \"\") -> sent: Text",
        "  let m = Map { \"b\": mail.body }\n  call send(to: \"a@b.c\", body: m.values.join(\",\")) -> sent: Text",
        "  let m = [mail].to_map(x => x.body)\n  call send(to: \"a@b.c\", body: m.keys.join(\",\")) -> sent: Text",
        "  let m = Map { \"b\": mail.body }\n  let out = for (k, v) in m { yield v }\n  call send(to: \"a@b.c\", body: out.join(\",\")) -> sent: Text",
        "  let m = Map { \"{mail.body}\": 1 }\n  call send(to: \"a@b.c\", body: m.keys.join(\",\")) -> sent: Text",
    ] {
        refused(&desk(&format!("{steps}\n  return sent")), acts);
    }
    // What the program's own fields hold, and a yes or a no, are not.
    accepted(&desk(
        "  let m = Map { \"b\": mail.from }\n  call send(to: \"a@b.c\", body: m.get(\"b\") ?? \"\") -> sent: Text\n  return sent",
    ));
    accepted(&desk(
        "  let m = Map { \"b\": mail.body }\n  let known = if m.has(\"b\") { \"yes\" } else { \"no\" }\n  call send(to: \"a@b.c\", body: known) -> sent: Text\n  return sent",
    ));
}
