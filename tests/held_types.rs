//! A type that is another held to more, `type Percent = Int { require ... }`,
//! and fields whose names stand in quotes.

use leash::testing::run_test;
use leash::Program;

fn passes(src: &str) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    assert!(!p.file.tests.is_empty());
    for t in &p.file.tests {
        let r = run_test(&p.file, &p.plan, t);
        assert!(r.failures.is_empty(), "{}: {:?}", t.name, r.failures);
    }
}

fn refused(src: &str, why: &str) {
    let src = format!("use roles {{ owner }}\n{src}");
    let errs = Program::parse(&src)
        .err()
        .unwrap_or_else(|| panic!("accepted:\n{src}"));
    assert!(
        errs.iter().any(|e| e.contains(why)),
        "not for {why:?}:\n{}",
        errs.join("\n")
    );
}

/// Wherever a value is said to be of such a type, it is held to it.
#[test]
fn it_is_held_to_wherever_it_stands() {
    passes(
        r##"use roles { owner }

/// A percentage.
type Percent = Int { require it >= 0 && it <= 100 else "a percentage is from 0 to 100" }
type Slug = Text { require it.matches("^[a-z-]+$") else "a slug is small letters and dashes" }
type Tags = List<Slug> { require it.len <= 3 else "at most three tags" }
type Stats = Map<Text, Percent> { require it.len > 0 else "there is something to say" }
type Pair = (Int, Int) { require it.0 < it.1 else "the first is the smaller" }
type Item { id: Slug  off: Percent  tags: Tags }
signal done: Slug

memory items: Item by id
lock one(id: Slug)

agent writer { provider: anthropic  model: "claude-haiku-5-5" }

api shop {
  url: "https://shop.example"
  tool item(id: Slug) -> Item get "/items/{id}" "One item."
  tool name(id: Slug) -> Slug get "/names/{id}" "Its name."
}

workflow main(id: Slug, off: Percent, stats: Stats, pair: Pair, note: Tags? = none) -> Text {
  access { run: [owner] }
  agent: writer
  task slug -> s: Slug { goal: "a slug" }
  task many -> all: Tags { goal: "tags" }
  task it -> i: Item { goal: "an item"  ensure i.off > 0 }
  let l = "{s} {all.join(",")} {i.off + 1} {stats.keys.len} {pair.0} {(note ?? []).len}"
  remember items(i.id) { off: i.off, tags: all }
  hold one(id) { say "held" }
  for t in all { say t.upper }
  return l
}

workflow heard -> Text {
  access { run: [owner] }
  wait for signal done timeout 1d -> d
  call name(id: d ?? "x") -> n: Slug
  return "{d} {n}"
}

test "a" {
  run main(id: "a-b", off: 3, stats: Map { "a": 3 }, pair: (1, 2)) as owner
  task slug returns "x-y"
  task many returns ["a", "b"]
  task it returns Item { id: "z", off: 9, tags: ["q"] }
  expect result == "x-y a,b 10 1 1 0"
}
test "refused by the model" {
  run main(id: "a-b", off: 3, stats: Map { "a": 3 }, pair: (1, 2)) as owner
  task slug returns "X" then returns "x"
  task many returns ["a", "b"]
  task it returns Item { id: "z", off: 9, tags: ["q"] }
  expect result == "x a,b 10 1 1 0"
}
test "stats" {
  run main(id: "a-b", off: 3, stats: Map { "a": 300 }, pair: (1, 2)) as owner
  expect refused "from 0 to 100"
}
test "pair" {
  run main(id: "a-b", off: 3, stats: Map { "a": 30 }, pair: (3, 2)) as owner
  expect refused "smaller"
}
test "heard" {
  run heard() as owner
  signal done("abc")
  tool name returns "it"
  expect result == "abc it"
}
test "heard wrong" {
  run heard() as owner
  signal done("abc")
  tool name returns "It"
  expect failed "a slug is small"
}
"##,
    );
}

/// What the program works out, by every way it says the type.
#[test]
fn what_the_program_works_out() {
    passes(
        r##"use roles { owner }
type Percent = Int { require it >= 0 && it <= 100 else "from 0 to 100" }
type Item { off: Percent  all: List<Percent> }
enum Move { Left  Right(by: Percent) }
fn up(p: Percent) -> Int { p + 1 }
fn next(p: Int) -> Percent { p + 1 }
fn total(all: List<Percent>) -> Int { all.map(p => p * 2).sum }

workflow main(how: Text, n: Int) -> Int {
  access { run: [owner] }
  let p: Percent = 40
  let all: List<Percent> = [p, 2]
  let same: List<Int> = all
  if how == "let" { let q: Percent = n  return q }
  if how == "input" { return up(n) }
  if how == "gives" { return next(n) }
  if how == "field" { return Item { off: n, all: all }.off }
  if how == "item" { return Item { off: 1, all: [1, n] }.all.sum }
  if how == "list" { return total([n, 1]) }
  if how == "shape" { let m = Right(by: n)  return 1 }
  if how == "json" { return Item.from_json("\{\"off\": {n}, \"all\": []\}").off }
  return p + same.sum + total(all)
}
test "as a number" { run main(how: "", n: 0) as owner  expect result == 166 }
test "let" { run main(how: "let", n: 100) as owner  expect result == 100 }
test "let, wrong" { run main(how: "let", n: 101) as owner  expect failed "from 0 to 100" }
test "input" { run main(how: "input", n: 7) as owner  expect result == 8 }
test "input, wrong" { run main(how: "input", n: -1) as owner  expect failed "from 0 to 100" }
test "gives" { run main(how: "gives", n: 99) as owner  expect result == 100 }
test "gives, wrong" { run main(how: "gives", n: 100) as owner  expect failed "from 0 to 100" }
test "field, wrong" { run main(how: "field", n: 101) as owner  expect failed "from 0 to 100" }
test "item, wrong" { run main(how: "item", n: 101) as owner  expect failed "from 0 to 100" }
test "list, wrong" { run main(how: "list", n: 101) as owner  expect failed "from 0 to 100" }
test "shape, wrong" { run main(how: "shape", n: 101) as owner  expect failed "from 0 to 100" }
test "json" { run main(how: "json", n: 5) as owner  expect result == 5 }
test "json, wrong" { run main(how: "json", n: 101) as owner  expect failed "from 0 to 100" }
"##,
    );
}

/// `it`, the whole of the value, and a field by a name in quotes.
#[test]
fn a_field_with_any_name() {
    passes(
        r##"use roles { owner }

type Person {
  "first-name": Text untrusted
  "@id": Int?
  "len": Int
  none_: Text?
  require it."first-name".len >= 2 else "a first name has two letters or more"
  require it."@id" == none || it."@id" > 0 else "an id is more than zero"
}

fn hello(p: Person) -> Text { "hello {p."first-name"} {p."@id" ?? 0} {p.len}" }

workflow main(p: Person) -> Text {
  access { run: [owner] }
  let q = Person { ...p, "@id": 4 }
  let r: Person? = q
  return "{hello(p)}; {hello(q)}; {r?."first-name" ?? "-"}; {q."@id" ?? 1}"
}

test "a" {
  run main(p: Person { "first-name": "Ann", len: 7 }) as owner
  expect result == "hello Ann 0 7; hello Ann 4 7; Ann; 4"
}
test "b" {
  run main(p: { "first-name": "A", len: 7 }) as owner
  expect refused "two letters"
}
test "c" {
  run main(p: { "first-name": "Ann", "@id": 0, len: 7 }) as owner
  expect refused "more than zero"
}
"##,
    );
}

#[test]
fn what_is_no_such_type() {
    let main = "workflow main() -> Text { access { run: [owner] } return \"x\" }";
    for (src, why) in [
        (
            "type P = Int",
            "a type has no second name: write `Int` where `P` is meant",
        ),
        (
            "type P = Int {}",
            "says nothing that its values are held to",
        ),
        ("type P = Int? { require it > 0 else \"no\" }", "`P?`"),
        ("type P = Nope { require it > 0 else \"no\" }", "Nope"),
        (
            "type P = List<Nope> { require it.len > 0 else \"x\" }",
            "Nope",
        ),
        (
            "type P = Int { require it else \"no\" }",
            "a `require` of `P` is an Int: it must be true or false",
        ),
        ("type P = Int { require it.len > 0 else \"no\" }", "len"),
        ("type P = Int { require other > 0 else \"no\" }", "other"),
        (
            "type P = P { require it > 0 else \"no\" }",
            "type `P` is said by itself",
        ),
        (
            "type A = B { require it > 0 else \"no\" }\ntype B = A { require it > 0 else \"no\" }",
            "type `A` is said by itself",
        ),
        (
            "type P = List<Image> { require it.len < 3 else \"no\" }",
            "In a record they are, `type P { all: List<Image>  require ... }`",
        ),
        ("type P { \"\": Int }", "a field's name is not empty"),
        ("type P { \"json:x\": Int }", "the engine's own"),
        ("type P { \"a-b\": Int  \"a-b\": Text }", "a-b"),
        (
            "type P { \"a-b\": Int  require a-b > 0 else \"no\" }",
            "did you mean `it.\"a-b\"`?",
        ),
        (
            "type P { \"a-b\": Int }\nfn f(p: P) -> Int { p.\"a-c\" }",
            "P has no field `a-c` (it has: \"a-b\")",
        ),
    ] {
        refused(&format!("{src}\n{main}"), why);
    }
}
