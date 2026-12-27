//! A type read from a JSON Schema holds a value to the whole of it.

use leash::openapi::held::schema_of;
use serde_json::{json, Value};
use std::path::Path;

/// The tests that the JSON Schema project publishes, where they are at hand:
/// `LEASH_SCHEMA_SUITE=.../tests cargo test --test json_schema -- --ignored`.
#[test]
#[ignore = "reads the published test suite from LEASH_SCHEMA_SUITE"]
fn the_published_suite() {
    let root = std::env::var("LEASH_SCHEMA_SUITE").expect("where the suite is");
    // The documents its schemas name, by the address they are meant to be at.
    let mut others = vec![];
    let remotes = Path::new(&root).join("../remotes");
    let mut left = vec![remotes.clone()];
    while let Some(dir) = left.pop() {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            match e.path() {
                p if p.is_dir() => left.push(p),
                p => {
                    let at = p
                        .strip_prefix(&remotes)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned();
                    let text = std::fs::read_to_string(&p).unwrap();
                    others.push((format!("http://localhost:1234/{at}"), text));
                }
            }
        }
    }
    let mut said = String::new();
    for draft in ["draft4", "draft6", "draft7", "draft2019-09", "draft2020-12"] {
        for sub in ["", "optional", "optional/format"] {
            let dir = Path::new(&root).join(draft).join(sub);
            let (mut good, mut bad, mut unread) = (0, 0, 0);
            let mut files: Vec<_> = (std::fs::read_dir(&dir).into_iter().flatten().flatten())
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "json"))
                .collect();
            files.sort();
            for f in files {
                let name = f.file_name().unwrap().to_string_lossy().into_owned();
                let all: Value =
                    serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
                for case in all.as_array().unwrap() {
                    let mut schema = case["schema"].clone();
                    if draft == "draft4" || draft == "draft6" || draft == "draft7" {
                        if let Some(o) = schema.as_object_mut() {
                            let of = format!(
                                "http://json-schema.org/{}/schema#",
                                draft.replace("draft", "draft-0")
                            );
                            o.entry("$schema").or_insert(json!(of));
                        }
                    }
                    let read = schema_of(&schema.to_string(), others.clone());
                    for t in case["tests"].as_array().unwrap() {
                        let read = match &read {
                            Ok(r) => r,
                            Err(why) => {
                                unread += 1;
                                said += &format!(
                                    "UNREAD {draft}/{sub}/{name}: {}: {why}\n",
                                    case["description"]
                                );
                                break;
                            }
                        };
                        let wrong = read.wrong(&t["data"]);
                        if wrong.is_none() == t["valid"].as_bool().unwrap() {
                            good += 1;
                        } else {
                            bad += 1;
                            said += &format!(
                                "WRONG {draft}/{sub}/{name}: {} / {}: {} of {} by {}\n",
                                case["description"],
                                t["description"],
                                wrong.unwrap_or("taken".into()),
                                t["data"],
                                case["schema"]
                            );
                        }
                    }
                }
            }
            said += &format!(
                "SUM {draft}/{sub}: {good} right, {bad} wrong, {unread} schemas not read\n"
            );
        }
    }
    println!("{said}");
}

/// What is wrong, and where, in words that whoever wrote the value can use.
#[test]
fn what_is_wrong_is_told_by_where_it_is() {
    for (schema, value, says) in [
        (json!({"type": "integer"}), json!("a"), ""),
        (
            json!({"patternProperties": {"^n_": {"type": "integer"}}}),
            json!({"n_a": "x"}),
            "n_a",
        ),
        (
            json!({"contains": {"const": 3}, "minContains": 2}),
            json!([3, 4]),
            "",
        ),
        (
            json!({"prefixItems": [{"type": "string"}], "items": false}),
            json!(["a", 1]),
            "",
        ),
        (
            json!({"properties": {"lines": {"items": {"required": ["sku"]}}}}),
            json!({"lines": [{"sku": 1}, {}]}),
            "lines[2]",
        ),
        (
            json!({"type": "string", "pattern": "^(?!no)"}),
            json!("none"),
            "",
        ),
        (
            json!({"propertyNames": {"maxLength": 2}}),
            json!({"abc": 1}),
            "abc",
        ),
        (
            json!({"$ref": "#/$defs/a", "$defs": {"a": {"enum": ["x", 1, null]}}}),
            json!("y"),
            "",
        ),
        (
            json!({"dependentSchemas": {"a": {"required": ["b"]}}}),
            json!({"a": 1}),
            "b",
        ),
        (
            json!({"unevaluatedItems": false, "prefixItems": [true]}),
            json!([1, 2]),
            "",
        ),
        (
            json!({"type": "string", "format": "ipv6"}),
            json!("::g"),
            "ipv6",
        ),
        (json!({"multipleOf": 0.01}), json!(1.005), "0.01"),
    ] {
        let read = schema_of(&schema.to_string(), vec![]).unwrap();
        assert_eq!(read.unread, Vec::<String>::new());
        let wrong = read
            .wrong(&value)
            .unwrap_or_else(|| panic!("{value} is taken by {schema}"));
        println!("{schema} {value}\n    {wrong}");
        assert!(wrong.contains(says), "{schema} {value}: {wrong}");
    }
    // And what holds.
    for (schema, value) in [
        (json!({"multipleOf": 0.01}), json!(4.35)),
        (
            json!({"$dynamicRef": "#node", "$defs": {"n": {"$dynamicAnchor": "node", "type": "array", "items": {"$dynamicRef": "#node"}}}}),
            json!([[], [[]]]),
        ),
        (
            json!({"type": "string", "pattern": "^(?!no)"}),
            json!("yes"),
        ),
        (json!({"minLength": 2, "maxLength": 2}), json!("\u{1F600}a")),
        (
            json!({"uniqueItems": true}),
            json!([1, true, "1", [1], {"a": 1}]),
        ),
        (
            json!({"const": {"a": 1, "b": 2}}),
            json!({"b": 2.0, "a": 1}),
        ),
    ] {
        let read = schema_of(&schema.to_string(), vec![]).unwrap();
        assert_eq!(read.wrong(&value), None, "{schema}");
    }
}

/// One that asks for more than can be worked out ends, and says so.
#[test]
fn one_without_an_end_ends() {
    let round = json!({"$ref": "#"}).to_string();
    match schema_of(&round, vec![]) {
        Ok(read) => println!("{:?}", read.wrong(&json!(1))),
        Err(why) => println!("{why}"),
    }
    let mut deep = json!({"type": "integer"});
    for _ in 0..30 {
        deep = json!({"anyOf": [deep.clone(), deep]});
        if deep.to_string().len() > 200_000 {
            break;
        }
    }
    let read = schema_of(&deep.to_string(), vec![]);
    println!("{:?}", read.map(|r| r.wrong(&json!("x")).is_some()));
}

/// A schema of a list, a map, a number, a text or of several of them.
#[test]
fn a_schema_of_any_form_is_a_type() {
    let dir = std::env::temp_dir().join(format!("leash-json-schema-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("schemas")).unwrap();
    std::fs::write(dir.join("schemas/s.json"), SCHEMAS).unwrap();
    std::fs::write(dir.join("main.leash"), PROGRAM).unwrap();
    let p = leash::Program::load(&dir.join("main.leash").to_string_lossy())
        .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(p.file.tests.len(), 34);
    for t in &p.file.tests {
        let r = leash::testing::run_test(&p.file, &p.plan, t);
        assert!(r.failures.is_empty(), "{}: {:?}", t.name, r.failures);
    }
}

const SCHEMAS: &str = r##"{"$defs":{
 "Tags":{"type":"array","items":{"type":"string","pattern":"^[a-z]+$"},"minItems":1,"uniqueItems":true,"description":"The tags."},
 "Code":{"type":"string","pattern":"^[A-Z]{3}$"},
 "Level":{"type":"integer","minimum":1,"maximum":5},
 "Prices":{"type":"object","additionalProperties":{"type":"number","minimum":0}},
 "Either":{"oneOf":[{"type":"string"},{"type":"integer","minimum":3}]},
 "Loose":{"type":"object","properties":{"a":{"type":"string"},"b":{"type":["integer","null"]}},"required":["a","b"],"additionalProperties":{"type":"integer"}},
 "Never":{"type":"object","properties":{"x":false,"y":{"type":"string"}}},
 "Pair":{"type":"array","prefixItems":[{"type":"string"},{"type":"integer"}],"items":false,"minItems":2},
 "MaybeText":{"type":["string","null"]},
 "Tree":{"type":"array","items":{"$ref":"#/$defs/Tree"}},
 "Any": {},
 "Dash":{"type":"object","properties":{"first-name":{"type":"string"},"ok":{"type":"string"}},"required":["first-name"]},
 "Forms":{"type":"object","properties":{"k":{"type":"string"}},"unevaluatedProperties":false,"oneOf":[
   {"properties":{"k":{"const":"a"},"v":{"type":"string"},"n":{"type":"null"}},"required":["v"]},
   {"properties":{"k":{"const":"b"},"v":{"type":"integer"},"n":{"type":"string"}},"required":["v"]}]}
}}
"##;

const PROGRAM: &str = r##"use roles { owner }

type Tags from "schemas/s.json#/$defs/Tags"
type Code from "schemas/s.json#/$defs/Code"
type Level from "schemas/s.json#/$defs/Level"
type Prices from "schemas/s.json#/$defs/Prices"
type Either from "schemas/s.json#/$defs/Either"
type Loose from "schemas/s.json#/$defs/Loose"
type Never from "schemas/s.json#/$defs/Never"
type Pair from "schemas/s.json#/$defs/Pair"
type MaybeText from "schemas/s.json#/$defs/MaybeText"
type Tree from "schemas/s.json#/$defs/Tree"
type Any from "schemas/s.json#/$defs/Any"
type Dash from "schemas/s.json#/$defs/Dash"
type Forms from "schemas/s.json#/$defs/Forms"
fn try_tags(t: Text) -> Text { if t == "" { "" } else { Tags.from_json(t).to_json } }
fn try_code(t: Text) -> Text { if t == "" { "" } else { Code.from_json(t).to_json } }
fn try_level(t: Text) -> Text { if t == "" { "" } else { Level.from_json(t).to_json } }
fn try_prices(t: Text) -> Text { if t == "" { "" } else { Prices.from_json(t).to_json } }
fn try_either(t: Text) -> Text { if t == "" { "" } else { Either.from_json(t).to_json } }
fn try_loose(t: Text) -> Text { if t == "" { "" } else { Loose.from_json(t).to_json } }
fn try_never(t: Text) -> Text { if t == "" { "" } else { Never.from_json(t).to_json } }
fn try_pair(t: Text) -> Text { if t == "" { "" } else { Pair.from_json(t).to_json } }
fn try_maybetext(t: Text) -> Text { if t == "" { "" } else { MaybeText.from_json(t).to_json } }
fn try_tree(t: Text) -> Text { if t == "" { "" } else { Tree.from_json(t).to_json } }
fn try_any(t: Text) -> Text { if t == "" { "" } else { Any.from_json(t).to_json } }

workflow main(which: Text, t: Text) -> Text {
  access { run: [owner] }
  if which == "Tags" { return try_tags(t) }
  if which == "Code" { return try_code(t) }
  if which == "Level" { return try_level(t) }
  if which == "Prices" { return try_prices(t) }
  if which == "Either" { return try_either(t) }
  if which == "Loose" { return try_loose(t) }
  if which == "Never" { return try_never(t) }
  if which == "Pair" { return try_pair(t) }
  if which == "MaybeText" { return try_maybetext(t) }
  if which == "Tree" { return try_tree(t) }
  if which == "Any" { return try_any(t) }
  if which == "Forms" {
    let f = Forms.from_json(t)
    let n: Text? = f.n
    return "{f.v?.to_json ?? "-"} {n ?? "-"}"
  }
  if which == "Dash" { return Dash.from_json(t)."first-name" }
  return "?"
}
test "0 Tags ['a','b']" { run main(which: "Tags", t: "[\"a\",\"b\"]") as owner  expect result != "zz" }
test "1 Tags ['a','a']" { run main(which: "Tags", t: "[\"a\",\"a\"]") as owner  expect failed "" }
test "2 Tags []" { run main(which: "Tags", t: "[]") as owner  expect failed "" }
test "3 Tags ['A']" { run main(which: "Tags", t: "[\"A\"]") as owner  expect failed "" }
test "4 Code 'ABC'" { run main(which: "Code", t: "\"ABC\"") as owner  expect result != "zz" }
test "5 Code 'AB'" { run main(which: "Code", t: "\"AB\"") as owner  expect failed "" }
test "6 Level 3" { run main(which: "Level", t: "3") as owner  expect result != "zz" }
test "7 Level 9" { run main(which: "Level", t: "9") as owner  expect failed "" }
test "8 Prices ('a': 1.5)" { run main(which: "Prices", t: "\{\"a\": 1.5\}") as owner  expect result != "zz" }
test "9 Prices ('a': -1)" { run main(which: "Prices", t: "\{\"a\": -1\}") as owner  expect failed "" }
test "10 Either 'x'" { run main(which: "Either", t: "\"x\"") as owner  expect result != "zz" }
test "11 Either 4" { run main(which: "Either", t: "4") as owner  expect result != "zz" }
test "12 Either 2" { run main(which: "Either", t: "2") as owner  expect failed "" }
test "13 Either true" { run main(which: "Either", t: "true") as owner  expect failed "" }
test "14 Loose ('a':'x','b':null)" { run main(which: "Loose", t: "\{\"a\":\"x\",\"b\":null\}") as owner  expect result != "zz" }
test "15 Loose ('a':'x')" { run main(which: "Loose", t: "\{\"a\":\"x\"\}") as owner  expect failed "" }
test "16 Loose ('a':'x','b':2,'c':3)" { run main(which: "Loose", t: "\{\"a\":\"x\",\"b\":2,\"c\":3\}") as owner  expect result != "zz" }
test "17 Loose ('a':'x','b':2,'c':'3')" { run main(which: "Loose", t: "\{\"a\":\"x\",\"b\":2,\"c\":\"3\"\}") as owner  expect failed "" }
test "18 Never ('y':'a')" { run main(which: "Never", t: "\{\"y\":\"a\"\}") as owner  expect result != "zz" }
test "19 Never ('x':1)" { run main(which: "Never", t: "\{\"x\":1\}") as owner  expect failed "" }
test "20 Pair ['a',1]" { run main(which: "Pair", t: "[\"a\",1]") as owner  expect result != "zz" }
test "21 Pair ['a',1,2]" { run main(which: "Pair", t: "[\"a\",1,2]") as owner  expect failed "" }
test "22 Pair ['a','b']" { run main(which: "Pair", t: "[\"a\",\"b\"]") as owner  expect failed "" }
test "23 MaybeText 'a'" { run main(which: "MaybeText", t: "\"a\"") as owner  expect result != "zz" }
test "24 Tree [[],[[]]]" { run main(which: "Tree", t: "[[],[[]]]") as owner  expect result != "zz" }
test "25 Tree [1]" { run main(which: "Tree", t: "[1]") as owner  expect failed "" }
test "26 Any 5" { run main(which: "Any", t: "5") as owner  expect result != "zz" }
test "27 Dash ('first-name':'a')" { run main(which: "Dash", t: "\{\"first-name\":\"a\"\}") as owner  expect result == "a" }
test "28 Dash ('ok':'a')" { run main(which: "Dash", t: "\{\"ok\":\"a\"\}") as owner  expect failed "" }
test "29 Dash ('first-name':3)" { run main(which: "Dash", t: "\{\"first-name\":3\}") as owner  expect failed "" }
test "30 Forms ('k':'a','v':'x')" { run main(which: "Forms", t: "\{\"k\":\"a\",\"v\":\"x\"\}") as owner  expect result == "\"x\" -" }
test "31 Forms ('k':'b','v':3,'n':'y')" { run main(which: "Forms", t: "\{\"k\":\"b\",\"v\":3,\"n\":\"y\"\}") as owner  expect result == "3 y" }
test "32 Forms ('k':'a','v':3)" { run main(which: "Forms", t: "\{\"k\":\"a\",\"v\":3\}") as owner  expect failed "" }
test "33 Forms ('k':'a','v':'x','n':'y')" { run main(which: "Forms", t: "\{\"k\":\"a\",\"v\":\"x\",\"n\":\"y\"\}") as owner  expect failed "" }
"##;
