//! Types that take types, tuples, traits and methods, and types that hold
//! themselves. First what the compiler refuses, then whole programs played
//! by their own `test` blocks, then what only Rust can check: what a
//! program in folders reaches, what an agent and a caller are told of the
//! new types, and what the analyzer says.

use leash::host::{open_spec, Call, Host, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};

const HEAD: &str = r#"use roles { owner }
type Lead { name: Text, size: Int, note: Text? }
type Page<T> { items: List<T>, next: Text? }
enum Result<T, E> { Ok(value: T)  Err(error: E) }
trait Describe {
  fn describe(self) -> Text
}
"#;

/// Declarations, then the steps of a workflow that has a few leads.
fn program(decls: &str, body: &str) -> String {
    format!(
        "{HEAD}{decls}\nworkflow main(leads: List<Lead> = [], n: Int = 3) -> Text {{\n  access {{ decide: [owner] }}\n{body}\n  let done = \"x\"\n  ensure done.exists\n  return done\n}}\n"
    )
}

fn refused(src: &str, why: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}\n{src}",
            errs.join("\n")
        ),
    }
}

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

/// Each: declarations, steps, and what the refusal says.
fn all_refused(cases: &[(&str, &str, &str)]) {
    for (decls, body, why) in cases {
        refused(&program(decls, body), why);
    }
}

// ---------------------------------------------------------------- compiler

#[test]
fn a_type_that_takes_types_is_given_them() {
    all_refused(&[
        (
            "fn f(p: Page) -> Int = 1",
            "",
            "`Page` takes 1 type(s): write which",
        ),
        (
            "fn f(p: Page<Int, Text>) -> Int = 1",
            "",
            "`Page` takes 1 type(s) (`Page<T>`), and is given 2",
        ),
        (
            "fn f(p: Lead<Int>) -> Int = 1",
            "",
            "`Lead` takes no type: it is written `Lead`, not `Lead<Int>`",
        ),
        (
            "fn f(p: Nope<Int>) -> Int = 1",
            "",
            "type `Nope` is not declared",
        ),
        (
            "type Box<Lead> { v: Lead }",
            "",
            "`Box` takes a type under the name `Lead`, which is a type of the program",
        ),
        (
            "fn f<Lead>(x: Lead) -> Lead = x",
            "",
            "fn `f` takes a type under the name `Lead`, which the program declares",
        ),
        ("fn f<T, T>(x: T) -> T = x", "", "`T` is taken twice"),
        ("fn f(x: T) -> T = x", "", "type `T` is not declared"),
        // What is given is held to what the type was given.
        (
            "",
            "  let p: Page<Lead> = Page { items: [1, 2] }",
            "`p` is said to be a Page<Lead>, and is given a Page<Int>",
        ),
        (
            "",
            "  let r: Result<Int, Text> = Ok(\"a\")",
            "`r` is said to be a Result<Int, Text>, and is given a Result<Text, _>",
        ),
        (
            "type Pair<A, B> { a: A, b: B }",
            "  let p = Pair { a: 1, b: \"x\" }\n  let q: Pair<Int, Int> = p",
            "`q` is said to be a Pair<Int, Int>, and is given a Pair<Int, Text>",
        ),
        (
            "type Pair<A, B> { a: A, b: B }",
            "  let p = Pair { a: 1 }",
            "this Pair<Int, _> is missing: b",
        ),
        // An `fn` that takes a type: one type under one name, and nothing
        // read of it that not every type has.
        (
            "fn id<T>(x: T) -> T = x",
            "  let a: Text = id(n)",
            "`a` is said to be a Text, and is given an Int",
        ),
        (
            "fn same<T>(a: T, b: T) -> T = a",
            "  let a = same(n, \"x\")",
            "`same` takes one type as `T`: it is given an Int in one place and a Text in another",
        ),
        (
            "fn f<T>(x: T) -> Text = x.name",
            "",
            "`T` could be any type: `.name` is not read of it",
        ),
        (
            "fn f<T>(x: T) -> Int = x + 1",
            "",
            "`+` cannot add a T and an Int",
        ),
        // A type given a larger one of itself has no end.
        (
            "type W<T> { w: W<List<T>>? }",
            "",
            "`W` is given a larger one of itself, without end",
        ),
    ]);
    // What nothing settles holds whatever it is given.
    accepted(&program(
        "fn none_of<T>() -> T? = none\nfn spare<T>(x: Int) -> Int = x",
        "  let a = none_of()\n  let p: Page<Lead> = Page { items: [] }\n  let q = Page { ...p, next: \"more\" }",
    ));
}

#[test]
fn a_method_is_its_types_and_is_given_what_it_takes() {
    let label = "impl Lead { fn label(self) -> Text = self.name }";
    let bigger = "impl Lead { fn bigger(self, than: Int) -> Bool = self.size > than }";
    all_refused(&[
        (
            label,
            "  let x = n.label()",
            "an Int has no method `label` (it is a method of Lead)",
        ),
        (
            label,
            "  let x = leads.at(1).nope()",
            "`.nope(...)` does not exist: the program has label, and the language all, any",
        ),
        (
            "fn first<T>(xs: List<T>) -> T? = if xs.len > 0 { xs.first } else { none }\nimpl Lead { fn label(self) -> Text = self.name }",
            "  let a = first(leads)\n  let x = a.label()",
            "`.label(...)` is asked of a Lead?, which may be none: ask it with `?.label(...)`",
        ),
        (
            label,
            "  let x = leads.at(1).label(1)",
            "`.label` takes 0 value(s) (nothing), got 1",
        ),
        (
            bigger,
            "  let x = leads.at(1).bigger()",
            "`.bigger` is not given `than` (it takes than: Int)",
        ),
        (
            bigger,
            "  let x = leads.at(1).bigger(\"a\")",
            "`than`, given to `.bigger`, is a Text, where an Int is expected",
        ),
        (
            bigger,
            "  let x = leads.at(1).bigger(y => y)",
            "`.bigger(...)` is a method of the program: it is given values, not `x => ...`",
        ),
        (
            "impl Lead { fn count(self) -> Int = 1 }",
            "",
            "`.count(...)` is the language's own: give the method another name",
        ),
        (
            "impl Lead { fn label() -> Text = \"a\" }",
            "",
            "a method is given the value it is called on, first and by the name `self`",
        ),
        (
            "impl Lead { fn label(self) -> Text = self.name }\nimpl Lead { fn label(self) -> Text = self.name }",
            "",
            "`Lead` already has a method `label`",
        ),
        (
            "impl Nope { fn label(self) -> Text = \"a\" }",
            "",
            "type `Nope` is not declared",
        ),
        (
            "impl (Int, Text) { fn x(self) -> Int = 1 }",
            "",
            "an `impl` is for a declared type, or for Text, Int, Bool or Url, not for (Int, Text)",
        ),
        (
            "impl Page<Int> { fn sum(self) -> Int = 1 }",
            "",
            "an `impl` is for every `Page`, whatever it is given",
        ),
        (
            "impl<A, B> Result<B, A> { fn x(self) -> Int = 1 }",
            "",
            "an `impl` is for every `Result`, whatever it is given",
        ),
        (
            "impl<T> Page<T> { fn label(self) -> Text = self.items.at(1).label() }",
            "",
            "`T` could be any type, and nothing says it has a `.label(...)`",
        ),
        (
            "impl<T: Describe> Page<T> { fn label(self) -> Text = \"a\" }",
            "",
            "a type holds a `T` whatever it can do",
        ),
        (
            "impl<T> Page<T> { fn head(self) -> T? = self.items.first }",
            "  let p = Page { items: leads }\n  let f: Int = p.head()",
            "`f` is said to be an Int, and is given a Lead?",
        ),
        (
            "impl Text { fn shout(self) -> Text = self.upper }",
            "  let a = \"x\".shout()\n  let b = n.shout()",
            "an Int has no method `shout` (it is a method of Text)",
        ),
    ]);
    // A value whose type nothing says cannot be asked a method.
    refused(
        "use roles { owner }\nuse context { user }\ntype Lead { name: Text }\nimpl Lead { fn label(self) -> Text = self.name }\nworkflow main() -> Text {\n  access { decide: [owner] }\n  let who = user.label()\n  ensure who.exists\n  return who\n}\n",
        "nothing says what type `.label(...)` is asked of",
    );
    // A default stands for what is left out; a method may share the name
    // of a field or of an `fn`, and give back its own type.
    accepted(&program(
        "impl Lead {\n  fn bigger(self, than: Int = 3) -> Bool = self.size > than\n  fn name(self) -> Text = \"x\"\n  fn me(self) -> Self = self\n  fn label(self) -> Text = self.name\n}\nfn label(l: Lead) -> Text = l.label()",
        "  let x = leads.at(1).bigger()\n  let a = leads.at(1).name\n  let b = leads.at(1).name()\n  let c: Lead = leads.at(1).me().me()\n  let d = label(leads.at(1))",
    ));
}

#[test]
fn a_trait_is_answered_whole_and_asked_only_where_it_is_said() {
    let lead = "impl Describe for Lead { fn describe(self) -> Text = \"a\" }";
    let show = "impl Describe for Lead { fn describe(self) -> Text = \"a\" }\nfn show<T: Describe>(x: T) -> Text = x.describe()";
    all_refused(&[
        (
            "impl Describe for Lead { }",
            "",
            "`impl Describe for Lead` leaves out `describe`: trait `Describe` only says it",
        ),
        (
            "impl Describe for Lead { fn describe(self) -> Int = 1 }",
            "",
            "`describe` of `Lead` is `fn describe(self: Lead) -> Int`, and trait `Describe` says `fn describe(self: Lead) -> Text`",
        ),
        (
            "impl Describe for Lead { fn describe(self, x: Int) -> Text = \"a\" }",
            "",
            "and trait `Describe` says `fn describe(self: Lead) -> Text`",
        ),
        (
            "impl Describe for Lead { fn describe(self) -> Text = \"a\"  fn more(self) -> Text = \"b\" }",
            "",
            "trait `Describe` has no method `more` (it has: describe): a method of `Lead` alone goes in `impl Lead { ... }`",
        ),
        (
            "impl Describe for Lead { fn describe(self) -> Text = \"a\" }\nimpl Describe for Lead { fn describe(self) -> Text = \"b\" }",
            "",
            "`Lead` answers to `Describe` twice",
        ),
        (
            "impl Nope for Lead { fn x(self) -> Int = 1 }",
            "",
            "trait `Nope` is not declared",
        ),
        (
            "fn show<T: Nope>(x: T) -> Text = \"a\"",
            "",
            "trait `Nope` is not declared (`T: Nope`)",
        ),
        (
            "trait Describe { fn other(self) -> Text }",
            "",
            "trait `Describe` is declared twice",
        ),
        (
            "trait A { fn a(self) -> Text  fn a(self) -> Text }",
            "",
            "trait `A` says `a` twice",
        ),
        ("trait A { }", "", "trait `A` asks for nothing"),
        (
            "trait A { fn make() -> Self }",
            "",
            "a method is given the value it is called on",
        ),
        (
            "trait A { fn count(self) -> Int }",
            "",
            "`.count(...)` is the language's own",
        ),
        // Two traits, one name: a type has one method of a name.
        (
            "trait Describe2 { fn describe(self) -> Text }\nimpl Describe for Lead { fn describe(self) -> Text = \"a\" }\nimpl Describe2 for Lead { fn describe(self) -> Text = \"b\" }",
            "",
            "`Lead` already has a method `describe`",
        ),
        (
            "trait A { fn a(self) -> Text }\ntrait B { fn a(self) -> Text }\nfn f<T: A + B>(x: T) -> Text = x.a()",
            "",
            "`A` and `B` both say a `.a(...)`",
        ),
        // A trait is not a type.
        (
            "fn f(x: Describe) -> Text = \"a\"",
            "",
            "`Describe` is a trait, not a type",
        ),
        (
            "fn f(xs: List<Describe>) -> Int = 1",
            "",
            "`Describe` is a trait, not a type",
        ),
        // What an `fn` asks of a type is held where it is called.
        (
            show,
            "  let s = show(n)",
            "`show` needs a Describe, and an Int is not one: there is no `impl Describe for Int`",
        ),
        (
            show,
            "  let s = show(none)",
            "nothing here says which type `T` is, and `show` needs it to be a Describe",
        ),
        (
            "impl Describe for Lead { fn describe(self) -> Text = \"a\" }\nfn show<T: Describe>(x: T) -> Text = x.describe()\nfn wrap<T>(x: T) -> Text = show(x)",
            "",
            "`show` needs a Describe, and `T` could be any type: say that it must be one (`<T: Describe>`)",
        ),
        (
            lead,
            "  let x = leads.at(1).describe(1)",
            "`.describe` takes 0 value(s) (nothing), got 1",
        ),
        (
            "trait Same { fn same(self, other: Self) -> Bool }\nimpl Same for Lead { fn same(self, other: Lead) -> Bool = self.name == other.name }",
            "  let c = leads.at(1).same(3)",
            "`other`, given to `.same`, is an Int, where a Lead is expected",
        ),
        (
            "trait Same { fn same(self, other: Self) -> Bool }\nimpl Same for Lead { fn same(self, other: Self) -> Bool = self.name == other.name }\nfn both<T: Same>(a: T, b: T) -> Bool = a.same(b)",
            "  let c = both(leads.at(1), 3)",
            "`both` takes one type as `T`: it is given a Lead in one place and an Int in another",
        ),
        // Written out for each type it is used with: not for types without end.
        (
            "type Box<T> { v: T }\nimpl<T> Describe for Box<T> { fn describe(self) -> Text = \"box\" }\nfn grow<T: Describe>(x: T, k: Int) -> Text = if k <= 0 { x.describe() } else { grow(Box { v: x }, k - 1) }",
            "  let g = grow(Box { v: 1 }, 3)",
            "`grow` is used with a larger type each time it calls itself, without end",
        ),
    ]);
    refused(
        "public impl Lead { }",
        "an `impl` is neither public nor private",
    );
}

#[test]
fn a_tuple_is_taken_apart_part_by_part() {
    all_refused(&[
        (
            "",
            "  let t = (1, \"a\")\n  let x = t.2",
            "a (Int, Text) has no `.2`: its parts are read by their place, `.0` to `.1`",
        ),
        (
            "",
            "  let x = n.0",
            "`.0` reads a part of a tuple, and this is an Int",
        ),
        (
            "",
            "  let (a, b, c) = (1, \"a\")",
            "`let (a, b, c)` takes 3 parts, and a (Int, Text) has 2",
        ),
        (
            "",
            "  let (a, b) = n",
            "`let (a, b)` takes a tuple apart, and this is an Int",
        ),
        (
            "",
            "  let p: (Int, Text)? = none\n  let (a, b) = p",
            "`let (a, b)` takes a tuple apart, and this one may be none",
        ),
        (
            "",
            "  let (a, a) = (1, 2)",
            "`a` is given twice in `let (...)`",
        ),
        ("", "  let e = (1,)", "a tuple holds two values or more"),
        (
            "fn f(p: (Int)) -> Int = p",
            "",
            "a tuple holds two values or more",
        ),
        (
            "",
            "  let t = (1, leads)\n  let u: (Int, Text) = t",
            "`u` is said to be a (Int, Text), and is given a (Int, List<Lead>)",
        ),
        (
            "",
            "  let t: (Int, Text) = (1, \"a\", 2)",
            "`t` is said to be a (Int, Text), and is given a (Int, Text, Int)",
        ),
        (
            "fn f(t: (Int, Text)) -> Text = t.1",
            "  let a = f((1, 2))",
            "`t`, given to `f`, is a (Int, Int), where a (Int, Text) is expected",
        ),
        (
            "",
            "  let pairs = [(1, \"a\")]\n  let f = pairs.at(1).1\n  let k: Int = f",
            "`k` is said to be an Int, and is given a Text",
        ),
        (
            "fn f(t: (Int, Text)) -> Int = match t { (a, b, c) => 1 }",
            "",
            "this arm takes a tuple of 3 parts, and what is matched is a (Int, Text)",
        ),
        (
            "fn f(t: Int) -> Int = match t { (a, b) => 1 }",
            "",
            "this arm takes a tuple of 2 parts, and what is matched is an Int",
        ),
        (
            "",
            "  let pairs = [1, 2]\n  let m = pairs.map((a, b) => a)",
            "this arm takes a tuple of 2 parts, and what is matched is an Int",
        ),
        (
            "fn f(t: (Int, Text)) -> Int = match t { (0, _) => 1  (k, \"x\") => k  (Ok(_), _) => 0 }",
            "",
            "(arms written on one line are parted with `,`)",
        ),
    ]);
    accepted(&program(
        "fn f(p: (Int, Text) = (1, \"a\"), q: (Int, Text)? = none) -> Int = p.0 + (q?.0 ?? 0)\nfn g(p: List<(Text, Int)>, q: Page<(Int, Text)>, r: Page<Page<Lead>>, s: Page<Lead?>, t: Result<List<Lead>, (Int, Text)>) -> Int = p.at(1).1 + q.items.at(1).0 + r.items.at(1).items.len",
        "  let k: Int = f()\n  let j: Int = g([(\"a\", 1)], Page { items: [(1, \"a\")] }, Page { items: [Page { items: leads }] }, Page { items: [none] }, Ok(leads))\n  let nested = ((1, \"a\"), [2, 3])\n  let deep: Text = nested.0.1",
    ));
}

#[test]
fn arms_that_take_a_value_apart_are_held_together() {
    let tree = "enum Tree { Leaf(value: Int)  Node(left: Tree, right: Tree) }\n";
    let kind = "type Kind = \"a\" | \"b\"\n";
    for (decls, why) in [
        (
            "fn f(t: (Bool, Bool)) -> Int = match t { (true, _) => 1, (false, true) => 2 }"
                .to_string(),
            "this `match` on a (Bool, Bool) leaves out `(false, false)`",
        ),
        (
            "fn f(t: (Int, Text)) -> Int = match t { (0, _) => 1, (k, \"x\") => k }".to_string(),
            "leaves out `(another Int, another Text)`",
        ),
        (
            "fn f(t: (Result<Int, Text>, Bool)) -> Int = match t {\n  (Ok(k), true) => k\n  (Err(_), _) => 1\n}".to_string(),
            "leaves out `(Ok(_), false)`",
        ),
        (
            "fn f(r: Result<(Int, Bool), Text>) -> Int = match r {\n  Ok((k, true)) => k\n  Err(\"x\") => 1\n  Err(_) => 1\n}".to_string(),
            "leaves out `Ok((_, false))`",
        ),
        (
            format!("{kind}fn f(t: (Kind, Kind)) -> Int = match t {{ (\"a\", _) => 1, (_, \"a\") => 2 }}"),
            "leaves out `(\"b\", \"b\")`",
        ),
        (
            format!("{tree}fn f(t: Tree) -> Int = match t {{\n  Leaf(k) => k\n  Node(Leaf(a), Leaf(b)) => a + b\n  Node(Node(_, _), _) => 1\n}}"),
            "leaves out `Node(Leaf(_), Node(_, _))`",
        ),
        (
            "fn f(t: (Lead?, Bool)) -> Int = match t {\n  (none, true) => 0\n  (l, true) => 2\n}".to_string(),
            "leaves out `(none, false)`",
        ),
        // An arm with an `if` takes nothing for sure.
        (
            "fn f(t: (Bool, Bool)) -> Int = match t { (true, _) => 1, (false, b) if b => 2, (false, false) => 3 }".to_string(),
            "leaves out `(false, true)`",
        ),
    ] {
        refused(&program(&decls, ""), why);
    }
    accepted(&program(
        &format!(
            "{tree}{kind}fn a(t: (Bool, Bool)) -> Int = match t {{ (true, _) => 1, (false, true) => 2, (false, false) => 3 }}\nfn b(t: (Result<Int, Text>, Bool)) -> Int = match t {{\n  (Ok(k), true) => k\n  (Ok(_), false) => 0\n  (Err(_), _) => 1\n}}\nfn c(t: (Kind, Kind)) -> Int = match t {{ (\"a\", _) => 1, (_, \"a\") => 2, (\"b\", \"b\") => 3 }}\nfn d(t: Tree) -> Int = match t {{\n  Leaf(k) => k\n  Node(Leaf(x), Leaf(y)) => x + y\n  Node(Node(_, _), _) => 1\n  Node(_, Node(_, _)) => 2\n}}\nfn e(t: (Lead?, Bool)) -> Int = match t {{\n  (none, _) => 0\n  (l, true) => 2\n  (_, false) => 1\n}}"
        ),
        "",
    ));
}

#[test]
fn a_type_holds_itself_where_a_value_can_end() {
    for (decls, why) in [
        (
            "type A { a: A }",
            "type `A` contains itself with no way to end: every value of it would hold another. To hold itself, let `a` be none (`?`) or a list",
        ),
        (
            "type A { b: B }\ntype B { a: A }",
            "contains itself with no way to end",
        ),
        (
            "enum Loop { One(next: Loop) }",
            "contains itself with no way to end",
        ),
        (
            "type A { both: (A, Int) }",
            "contains itself with no way to end",
        ),
        (
            "enum Chain<T> { Link(head: T, tail: Chain<T>) }\nfn f(c: Chain<Int>) -> Int = 1",
            "contains itself with no way to end",
        ),
    ] {
        refused(&program(decls, ""), why);
    }
    accepted(&program(
        "type Folder { name: Text, inside: List<Folder> }\ntype Link { value: Int, next: Link? }\nenum Tree { Leaf(value: Int)  Node(left: Tree, right: Tree) }\ntype A { b: B? }\ntype B { a: A }\nenum Chain<T> { End  Link2(head: T, tail: Chain<T>) }\nfn f(c: Chain<Int>, t: Tree, l: Link, d: Folder, a: A) -> Int = 1",
        "",
    ));
}

// ------------------------------------------------------------------- plays

/// Every piece at once: a type and an enum that take types, a tree, a
/// chain, methods, a trait with a method it writes out, an `fn` written
/// out for each type it is used with.
#[test]
fn a_program_with_all_of_it() {
    plays(
        r##"
use roles { owner }

type Lead { name: Text, size: Int, note: Text? }
type Page<T> { items: List<T>, next: Text? }
enum Result<T, E> { Ok(value: T)  Err(error: E) }
enum Tree { Leaf(value: Int)  Node(left: Tree, right: Tree) }
type Chain { value: Int, next: Chain? }

trait Describe {
  fn describe(self) -> Text
  fn loud(self) -> Text = self.describe().upper
}

impl Lead {
  fn label(self) -> Text = "{self.name} ({self.size})"
  fn bigger(self, than: Int) -> Bool = self.size > than
}
impl Describe for Lead {
  fn describe(self) -> Text = self.label()
}
impl Describe for Int {
  fn describe(self) -> Text = "number {self}"
}
impl<T> Page<T> {
  fn many(self) -> Int = self.items.len
}

fn first<T>(xs: List<T>) -> T? = if xs.len > 0 { xs.first } else { none }
fn pair<A, B>(a: A, b: B) -> (A, B) = (a, b)
fn show<T: Describe>(x: T) -> Text = "<{x.describe()}>"
fn show_all<T: Describe>(xs: List<T>) -> List<Text> = xs.map(x => show(x))
fn total(t: Tree) -> Int {
  match t {
    Leaf(v) => v
    Node(l, r) => total(l) + total(r)
  }
}
fn length(c: Chain) -> Int = if c.next != none { 1 + length(c.next) } else { 1 }
fn safe_div(a: Int, b: Int) -> Result<Int, Text> = if b == 0 { Err("by zero") } else { Ok(a / b) }

workflow main(leads: List<Lead>) -> Text {
  access { decide: [owner] }
  let page = Page { items: leads }
  let one = first(leads)
  let (who, n) = pair(leads.at(1), 3)
  let t = Node(Leaf(1), Node(Leaf(2), Leaf(3)))
  let c = Chain { value: 1, next: Chain { value: 2 } }
  let d = match safe_div(6, 2) {
    Ok(v) => "got {v}"
    Err(e) => e
  }
  let z = match safe_div(1, 0) {
    Ok(v) => "got {v}"
    Err(e) => e
  }
  let both = (who.label(), n)
  ensure page.many() == leads.len
  return "{page.many()} {one?.label() ?? "-"} {who.bigger(n)} {total(t)} {length(c)} {d} {z} {show(who)} {show(7)} {who.loud()} {show_all(leads)} {both.0} {both.1}"
}

test "all of it" {
  run main(leads: [Lead { name: "Ana", size: 5 }, Lead { name: "Bo", size: 2 }]) as owner
  expect done
  expect result == "2 Ana (5) true 6 2 got 3 by zero <Ana (5)> <number 7> ANA (5) [\"<Ana (5)>\",\"<Bo (2)>\"] Ana (5) 3"
}
"##,
    );
}

/// Types given themselves, methods that take types, traits that give back
/// `Self`, an enum's methods, tuples in arms.
#[test]
fn types_given_themselves_and_methods_that_take_types() {
    plays(
        r##"
use roles { owner }
type Lead { name: Text, size: Int, note: Text? }
type Box<T> { v: T }
type Page<T> { items: List<T>, next: Text? }
enum Chain<T> { End  Link(head: T, tail: Chain<T>) }
enum Maybe<T> { Just(value: T)  Nothing }
enum Found<T> { Hit(value: T)  Miss(why: Text) }

trait Describe {
  fn describe(self) -> Text
  fn loud(self) -> Text = self.describe().upper
}
trait Twice { fn twice(self) -> Self }
trait Plain { fn plain(self) -> Text = "plain" }

impl Describe for Lead { fn describe(self) -> Text = self.name }
impl Describe for Int { fn describe(self) -> Text = "#{self}" }
impl Describe for Text { fn describe(self) -> Text = "'{self}'" }
impl<T> Describe for Box<T> { fn describe(self) -> Text = "box" }
impl<T> Describe for Page<T> { fn describe(self) -> Text = "page of {self.items.len}" }
impl Twice for Int { fn twice(self) -> Int = self * 2 }
impl Twice for Text { fn twice(self) -> Self = self + self }
impl Plain for Lead {}

impl Lead {
  fn with<T>(self, x: T) -> (Lead, T) = (self, x)
  fn shown<T: Describe>(self, x: T) -> Text = "{self.name}:{x.describe()}"
  fn note_of(self) -> Text? = self.note
}
impl<T> Found<T> {
  fn or_else(self, d: T) -> T = match self { Hit(v) => v  Miss(_) => d }
  fn hit(self) -> Bool = match self { Hit(_) => true  Miss(_) => false }
}
impl<T> Chain<T> {
  fn long(self) -> Int = match self { End => 0  Link(_, t) => 1 + t.long() }
}

fn two<A: Describe, B: Describe>(a: A, b: B) -> Text = "{a.describe()}+{b.describe()}"
fn rep<T: Describe>(x: T, n: Int) -> Text = if n <= 0 { "" } else { x.describe() + rep(x, n - 1) }
fn quad<T: Twice>(x: T) -> T = x.twice().twice()
fn sum(l: Chain<Int>) -> Int = match l { End => 0  Link(h, t) => h + sum(t) }
fn len2<T>(l: Chain<T>) -> Int = match l { End => 0  Link(_, t) => 1 + len2(t) }
fn show_found<T: Describe>(f: Found<T>) -> Text = match f { Hit(v) => v.describe()  Miss(w) => w }
fn get<T>(m: Maybe<T>, d: T) -> T = match m { Just(v) => v  Nothing => d }
fn swap<A, B>(p: (A, B)) -> (B, A) = (p.1, p.0)
fn kind(p: (Int, Text)) -> Text {
  match p {
    (0, _) => "zero"
    (n, "x") => "x{n}"
    (a, b) => "{a}{b}"
  }
}

workflow main(leads: List<Lead>) -> Text {
  access { decide: [owner] }
  let who = leads.at(1)
  let c = Link(1, Link(2, Link(3, End)))
  let names = Link("a", End)
  let (l, n) = who.with(7)
  let nested = ((1, "a"), [2, 3])
  let sw = swap((1, "a"))
  let p: Page<Lead> = Page { items: [] }
  let q = Page { ...p, next: "more" }
  let f: Found<Lead> = Miss("none")
  let noted = if who.note_of() != none { who.note_of().len } else { 0 }
  return "{two(who, 3)} {two("t", Box { v: 1 })} {rep(who, 2)} {quad(3)} {quad("ab")} {sum(c)} {len2(c)} {len2(names)} {c.long()} {show_found(Hit(who))} {show_found(f)} {get(Just(4), 0)} {get(Nothing, 9)} {l.shown(n)} {l.shown(p)} {nested.0.1} {nested.1.len} {sw.0}{sw.1} {kind((0, "q"))} {kind((2, "x"))} {kind((3, "y"))} {q.next ?? "-"} {f.or_else(who).name} {f.hit()} {who.plain()} {who.loud()} {noted} {(1, "a") == (1, "a")} {sw}"
}

test "all" {
  run main(leads: [Lead { name: "Ana", size: 5, note: "hey" }]) as owner
  expect done
  expect result == "Ana+#3 't'+box AnaAna 12 abababab 6 3 1 3 Ana none 4 9 Ana:#7 Ana:page of 0 a 2 a1 zero x2 3y more Ana false plain ANA 3 true [\"a\",1]"
}
"##,
    );
}

/// A method and an `fn` written out for a type stand wherever a value
/// does: what an agent is given, a hook, a loop, a goal, an `ensure`, an
/// arm's `if`, a rule, what a workflow is run with, what a test expects.
#[test]
fn a_method_stands_wherever_a_value_does() {
    plays(
        r##"
use roles { owner, member }
agent a(tone: Text) { provider: http url: "http://agent.invalid" system: "Be {tone}" on fail { retry 1 notify owner "gave up" abort } }
type Lead { name: Text, size: Int, note: Text? }
trait Describe { fn describe(self) -> Text }
impl Describe for Lead { fn describe(self) -> Text = "{self.name}/{self.size}" }
impl Lead {
  fn big(self, than: Int = 3) -> Bool = self.size > than
  fn tone(self) -> Text = if self.big() { "formal" } else { "warm" }
  fn pair(self) -> (Text, Int) = (self.name, self.size)
}
fn show<T: Describe>(x: T) -> Text = "<{x.describe()}>"
rule worth(l: Lead) = l.big(1) && show(l).len > 2

workflow inner(l: Lead, label: Text) -> Text {
  access { decide: [owner] }
  ensure label.exists
  return "{label}:{show(l)}"
}

workflow main(leads: List<Lead>) -> Text {
  access { decide: [owner] }
  agent: a(leads.at(1).tone())
  on fail { retry 1 notify owner "failed on {show(leads.at(1))}" abort }
  on cancel { notify owner "stopped {leads.at(1).describe()}" }
  let bigs = leads.filter(l => l.big())
  let shown = leads.map(l => show(l)).join(",")
  seen = for l in leads {
    one = if l.big() && worth(l) {
      r: Text = task write {
        goal: "Write to {l.describe()} in a {l.tone()} tone, {show(l)}"
        ensure r.len > l.pair().1 - 100
      }
      yield "{r}:{l.pair().0}"
    } else {
      yield "skip {show(l)}"
    }
    yield one
  }
  verdict = match leads.at(1).pair() {
    (name, n) if leads.at(1).big(n - 1) => { yield "big {name}" }
    (name, _) => { yield "small {name}" }
  }
  run inner(leads.at(1), show(leads.at(1))) -> got
  ask owner -> go: Approval { label: "Send?"  show: leads.at(1).describe() }
  ensure bigs.len == leads.count(l => l.big())
  return "{shown} | {seen.join(";")} | {verdict} | {got} | {bigs.len}"
}

test "methods everywhere" {
  run main(leads: [Lead { name: "Ana", size: 5 }, Lead { name: "Bo", size: 2 }]) as owner
  task write returns "hello"
  answer go with approve
  expect done
  expect result == "<Ana/5>,<Bo/2> | hello:Ana;skip <Bo/2> | big Ana | <Ana/5>:<Ana/5> | 1"
  expect result.len > show(Lead { name: "x", size: 1 }).len
}
"##,
    );
}

/// Tuples through a loop, a lambda and a result; a tree, a folder of
/// folders and a chain handed in by an agent, and handed back when they
/// are not of the type.
#[test]
fn what_an_agent_hands_in_is_held_to_the_new_types() {
    plays(
        r##"
use roles { owner }
agent a { provider: http url: "http://agent.invalid" on fail { retry 3 notify owner "gave up" abort } }
type Lead { name: Text, size: Int }
enum Result<T, E> { Ok(value: T)  Err(error: E) }
enum Tree { Leaf(value: Int)  Node(left: Tree, right: Tree) }
type Folder { name: Text, inside: List<Folder> }
type Chain { value: Int, next: Chain? }

impl Folder {
  fn size(self) -> Int = 1 + sum(self.inside.map(f => f.size()))
}
fn sum(ns: List<Int>) -> Int = if ns.len == 0 { 0 } else { ns.at(1) + sum(ns.skip(1)) }
fn depth(t: Tree) -> Int = match t {
  Leaf(_) => 1
  Node(Leaf(a), Leaf(b)) => 2
  Node(l, r) => 1 + (if depth(l) > depth(r) { depth(l) } else { depth(r) })
}
fn verdict(t: (Result<Int, Text>, Bool)) -> Text = match t {
  (Ok(n), true) => "ok {n}"
  (Ok(_), false) => "quiet"
  (Err(why), _) => "no: {why}"
}
fn rank(leads: List<Lead>) -> List<(Lead, Int)> = leads.map(l => (l, l.size * 2))
fn ends(c: Chain) -> Int = if c.next != none { ends(c.next) } else { c.value }

workflow main(leads: List<Lead>, at: (Int, Text) = (1, "start"), maybe: (Int, Int)? = none) -> (Text, Int) {
  access { decide: [owner] }
  agent: a
  let ranked = rank(leads)
  let named = ranked.map((l, score) => "{l.name}={score}").join(",")
  let top = ranked.filter((_, score) => score > 5).len
  lines = for (l, score) in ranked {
    yield "{l.name}:{score}"
  }
  tree: Tree = task grow { goal: "Grow a tree"  ensure depth(tree) > 0 }
  folder: Folder = task list { goal: "List folders"  ensure folder.size() > 0 }
  pair: (Lead, List<Int>) = task pick { goal: "Pick one of {named}"  ensure pair.1.len > 0 }
  chain: Chain = task link { goal: "Link"  ensure chain.value > 0 }
  let (who, nums) = pair
  let m = maybe ?? (0, 0)
  ensure nums.len > 0
  return ("{named} | {top} | {lines.join(";")} | {depth(tree)} | {folder.size()} | {who.name} {sum(nums)} | {ends(chain)} | {verdict((Ok(3), true))} {verdict((Ok(3), false))} {verdict((Err("x"), true))} | {at.1}{at.0} | {m.0 + m.1}", leads.len)
}

test "tuples, trees and folders from agents" {
  run main(leads: [Lead { name: "Ana", size: 5 }, Lead { name: "Bo", size: 2 }], maybe: (2, 3)) as owner
  task grow returns Node(Leaf(1), Node(Node(Leaf(2), Leaf(3)), Leaf(4)))
  task list returns { name: "root", inside: [{ name: "a", inside: [] }, { name: "b", inside: [{ name: "c", inside: [] }] }] }
  task pick returns [{ name: "Ana", size: 5 }, [1, 2, 3]]
  task link returns { value: 1, next: { value: 2, next: { value: 3 } } }
  expect done
  expect result.0 == "Ana=10,Bo=4 | 1 | Ana:10;Bo:4 | 4 | 4 | Ana 6 | 3 | ok 3 quiet no: x | start1 | 5"
  expect result.1 == 2
  expect result == ("Ana=10,Bo=4 | 1 | Ana:10;Bo:4 | 4 | 4 | Ana 6 | 3 | ok 3 quiet no: x | start1 | 5", 2)
}

test "what does not fit the shape is handed back" {
  run main(leads: [Lead { name: "Ana", size: 5 }]) as owner
  task grow returns { is: "Node", left: { is: "Leaf", value: "one" }, right: { is: "Leaf", value: 2 } }
    then returns Leaf(1)
  task list returns { name: "root", inside: [{ name: "a" }] }
    then returns { name: "root", inside: [] }
  task pick returns [{ name: "Ana", size: 5 }, [1], 3]
    then returns [{ name: "Ana", size: 5 }, ["x"]]
    then returns [{ name: "Ana", size: 5 }, [4]]
  task link returns { value: 1, next: { value: "x" } }
    then returns { value: 7 }
  expect done
  expect result.0 == "Ana=10 | 1 | Ana:10 | 1 | 1 | Ana 4 | 7 | ok 3 quiet no: x | start1 | 0"
  expect event task.attempt_failed in grow
  expect event task.attempt_failed in list
  expect event task.attempt_failed in pick
  expect event task.attempt_failed in link
}
"##,
    );
}

/// What a test reads of the run's result is of the workflow's type.
#[test]
fn a_test_asks_a_method_of_the_result() {
    plays(
        r#"
use roles { owner }
type Lead { name: Text, size: Int }
impl Lead { fn label(self) -> Text = "{self.name}!" }
workflow main(l: Lead) -> Lead {
  access { decide: [owner] }
  ensure l.label().exists
  return l
}
test "result is of the workflow's type" {
  run main(l: Lead { name: "Ana", size: 1 }) as owner
  expect done
  expect result.label() == "Ana!"
}
"#,
    );
}

/// Several `impl`s of one type add up; a type's own method stands in place
/// of the one its trait writes out; two traits are asked of one type.
#[test]
fn a_types_own_method_stands_for_the_one_its_trait_writes_out() {
    plays(
        r#"
use roles { owner }
type Lead { name: Text, size: Int }
trait Rank { fn rank(self) -> Int }
trait Loud {
  fn say(self) -> Text
  fn loud(self) -> Text = self.say().upper
}
impl Lead { fn label(self) -> Text = self.name }
impl Lead { fn big(self) -> Bool = self.size > 3 }
impl Loud for Lead {
  fn say(self) -> Text = self.label()
  fn loud(self) -> Text = "own {self.say()}"
}
impl Loud for Int { fn say(self) -> Text = "n{self}" }
impl Rank for Lead { fn rank(self) -> Int = self.size }
fn top<T: Loud + Rank>(x: T) -> Text = "{x.loud()} {x.rank()}"

workflow main(l: Lead, n: Int = 7) -> Text {
  access { decide: [owner] }
  let (_, kept) = (n, "kept")
  ensure l.big()
  return "{l.label()} {l.big()} {l.loud()} {n.loud()} {top(l)} {kept}"
}

test "each its own" {
  run main(l: Lead { name: "Ana", size: 5 }) as owner
  expect done
  expect result == "Ana true own Ana N7 own Ana 5 kept"
}
"#,
    );
}

/// Inside `fn f<T: Tagged>`, a `T` is asked only what `Tagged` says, and
/// gets the method of the `impl` by which its type answers: of a value, a
/// list's items, what may be none, a field of a type that takes types, what
/// an `fn` that takes a type gives, and through another such `fn`. A type
/// has one method of a name, so the trait's and an inherent one of the name
/// cannot both be there: refused, with how to fix it, and not dropped.
#[test]
fn a_bound_reaches_the_traits_method_wherever_its_type_is_said() {
    plays(
        r#"
use roles { owner }
type Price { cents: Int }
type Box<T> { item: T }
trait Tagged {
  fn tag(self) -> Text
  fn loud(self) -> Text = self.tag().upper
}
impl Tagged for Price { fn tag(self) -> Text = "p{self.cents}" }
impl Tagged for Text { fn tag(self) -> Text = "t" + self }
fn pick<T>(x: T) -> T = x
fn one<T: Tagged>(x: T) -> Text = x.tag()
fn all<T: Tagged>(xs: List<T>) -> Text = xs.map(x => x.tag()).join(",")
fn maybe<T: Tagged>(x: T?) -> Text = x?.tag() ?? "none"
fn unbox<T: Tagged>(b: Box<T>) -> Text = b.item.tag()
fn via<T: Tagged>(x: T) -> Text = pick(x).tag() + one(x) + x.loud()
fn deep<T: Tagged>(xs: List<T>, n: Int) -> Text = if n <= 0 { all(xs) } else { deep(xs, n - 1) }
workflow w(c: Int) -> Text {
  access { decide: [owner] }
  let p = Price { cents: c }
  return [one(p), all([p, p]), maybe(p), maybe("x"), unbox(Box { item: "y" }), via(p), deep(["z"], 2), pick(p).tag()].join("|")
}
test "t" { run w(c: 3) as owner  expect result == "p3|p3,p3|p3|tx|ty|p3p3P3|tz|p3" }
"#,
    );
    let tagged = "use roles { owner }\ntrait Tagged {\n  fn name(self) -> Text\n  fn tag(self) -> Text = \"default:\" + self.name()\n}\ntype Price { cents: Int }\n";
    refused(
        &format!("{tagged}impl Price {{ fn tag(self) -> Text = \"inherent\" }}\nimpl Tagged for Price {{ fn name(self) -> Text = \"B\"\n  fn tag(self) -> Text = \"trait\" }}\nfn show<T: Tagged>(x: T) -> Text = x.tag()\n"),
        "`Price` already has a method `tag`",
    );
    // Released versions dropped the inherent `tag` here without a word, and
    // ran the trait's.
    refused(
        &format!("{tagged}impl Price {{ fn tag(self) -> Text = \"inherent\" }}\nimpl Tagged for Price {{ fn name(self) -> Text = \"B\" }}\nworkflow w(c: Int) -> Text {{\n  access {{ decide: [owner] }}\n  return Price {{ cents: c }}.tag()\n}}\n"),
        "`Price` has a method `tag` of its own (line 7), and `impl Tagged for Price` leaves `tag` to trait `Tagged`, which writes out another: a type has one method of a name, so rename one of them, or write `tag` inside `impl Tagged for Price`",
    );
}

// ----------------------------------------------------------------- folders

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-generic-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    let _ = std::fs::remove_file(&p);
    let _ = std::fs::remove_dir_all(&p);
    p
}

const SHAPES: &str = r##"public type Lead { name: Text, size: Int }
public type Page<T> { items: List<T>, next: Text? }
public enum Found<T> { Hit(value: T)  Miss(why: Text) }
public enum Tree { Leaf(value: Int)  Node(left: Tree, right: Tree) }

public trait Describe {
  fn describe(self) -> Text
  fn loud(self) -> Text = self.describe().upper
}

impl Lead {
  fn label(self) -> Text = "{self.name} ({self.size})"
}
impl Describe for Lead {
  fn describe(self) -> Text = self.label()
}
impl<T> Page<T> {
  fn many(self) -> Int = self.items.len
  fn head(self) -> T? = self.items.first
}
impl Tree {
  fn total(self) -> Int {
    match self {
      Leaf(v) => v
      Node(l, r) => l.total() + r.total()
    }
  }
}

public fn show<T: Describe>(x: T) -> Text = "<{x.describe()}>"
public fn find(leads: List<Lead>, name: Text) -> Found<Lead> {
  let hits = leads.filter(l => l.name == name)
  if hits.len > 0 { Hit(hits.at(1)) } else { Miss("no {name}") }
}
"##;

const COUNT: &str = r##"public task gather(n: Int) -> page: model::shapes::Page<model::shapes::Lead> {
  goal: "Gather {n}"
  ensure page.many() > 0
}

public task grow(n: Int) -> t: model::shapes::Tree {
  goal: "Grow {n}"
  ensure t.total() > 0
}

public task both(n: Int) -> pair: (model::shapes::Lead, Int) {
  goal: "Both {n}"
  ensure pair.1 > 0
}
"##;

const MAIN: &str = r##"use roles { owner }
agent here { provider: http url: "http://agent.invalid" on fail { retry 1 notify owner "no" abort } }

impl model::shapes::Describe for Int {
  fn describe(self) -> Text = "number {self}"
}

main(n: Int = 3) -> Text {
  access { decide: [owner] }
  agent: here
  run flows::count::gather(n) -> page
  run flows::count::grow(n) -> t
  run flows::count::both(n) -> pair
  let (who, k) = pair
  let found = match model::shapes::find(page.items, "Ana") {
    model::shapes::Hit(l) => l.loud()
    model::shapes::Miss(why) => why
  }
  let lost = match model::shapes::find(page.items, "Zed") {
    model::shapes::Hit(l) => l.loud()
    model::shapes::Miss(why) => why
  }
  ensure page.many() == page.items.len
  return "{page.many()} {page.head()?.label() ?? "-"} {t.total()} {who.label()} {k} {found} {lost} {model::shapes::show(who)} {model::shapes::show(k)} {k.loud()}"
}

test "generic types across folders" {
  run main() as owner
  task flows::count::gather returns { items: [{ name: "Ana", size: 5 }, { name: "Bo", size: 2 }] }
  task flows::count::grow returns { is: "Node", left: { is: "Leaf", value: 1 }, right: { is: "Node", left: { is: "Leaf", value: 2 }, right: { is: "Leaf", value: 3 } } }
  task flows::count::both returns [{ name: "Cy", size: 9 }, 4]
  expect done
  expect result == "2 Ana (5) 6 Cy (9) 4 ANA (5) no Zed <Cy (9)> <number 4> NUMBER 4"
}

test "what an agent hands in is held to the type it was given" {
  run main() as owner
  task flows::count::gather returns { items: [{ name: "Ana" }] }
    then returns { items: [{ name: "Ana", size: 5 }] }
  task flows::count::grow returns { is: "Node", left: { is: "Leaf", value: 1 } }
    then returns { is: "Leaf", value: 7 }
  task flows::count::both returns [{ name: "Cy", size: 9 }]
    then returns [{ name: "Cy", size: 9 }, 4]
  expect done
  expect result == "1 Ana (5) 7 Cy (9) 4 ANA (5) no Zed <Cy (9)> <number 4> NUMBER 4"
  expect event task.attempt_failed in flows::count::gather
  expect event task.attempt_failed in flows::count::grow
  expect event task.attempt_failed in flows::count::both
}
"##;

fn folders(name: &str, shapes: &str, main: &str) -> Result<Program, Vec<String>> {
    let dir = scratch(name);
    std::fs::create_dir_all(dir.join("model")).unwrap();
    std::fs::create_dir_all(dir.join("flows")).unwrap();
    std::fs::write(dir.join("model/shapes.leash"), shapes).unwrap();
    std::fs::write(dir.join("flows/count.leash"), COUNT).unwrap();
    std::fs::write(dir.join("main.leash"), main).unwrap();
    Program::load(&dir.to_string_lossy())
}

/// A type that takes types, its methods, a trait and an `fn` written out
/// for a type are reached from another folder; a trait is answered for a
/// type from outside the folder that declares it.
#[test]
fn the_new_types_are_reached_from_another_folder() {
    let p = folders("reached", SHAPES, MAIN).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = p.test();
    assert_eq!(reports.len(), 2);
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "{}: {}",
            r.name,
            r.failures.join("\n")
        );
    }

    // A trait that is not `public` stays in its folder, like any name.
    let hidden = SHAPES.replace("public trait Describe", "trait Describe");
    let errs = folders("hidden", &hidden, MAIN)
        .err()
        .expect("a private trait");
    assert!(
        errs.iter()
            .any(|e| e.contains("`model::shapes::Describe` is private to `model::shapes`")),
        "{}",
        errs.join("\n")
    );

    // A method is not a name of its folder: an `fn` of the same name
    // beside it is another thing.
    let both = format!("{SHAPES}\npublic fn label(n: Int) -> Text = \"n{{n}}\"\n");
    let main = MAIN
        .replace("{k.loud()}\"", "{k.loud()} {model::shapes::label(k)}\"")
        .replace("NUMBER 4\"", "NUMBER 4 n4\"");
    let p = folders("beside", &both, &main).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in p.test() {
        assert!(
            r.failures.is_empty(),
            "{}: {}",
            r.name,
            r.failures.join("\n")
        );
    }
}

// ------------------------------------------------------ what is told of them

const DESK: &str = r#"
use roles { owner }
agent a { provider: http url: "http://agent.invalid" on fail { retry 1 notify owner "gave up" abort } }
type Lead { name: Text, size: Int }
type Page<T> { items: List<T>, next: Text? }
enum Tree { Leaf(value: Int)  Node(left: Tree, right: Tree) }
type Folder { name: Text, inside: List<Folder> }
impl Tree {
  fn total(self) -> Int = match self { Leaf(v) => v  Node(l, r) => l.total() + r.total() }
}

workflow main(page: Page<Lead>, at: (Int, Text) = (1, "start"), tree: Tree = Leaf(0), folder: Folder? = none) -> (Text, Int) {
  expose "/desk" as owner { open: yes }
  access { decide: [owner] }
  agent: a
  grown: Tree = task grow { goal: "Grow past {tree.total()}"  ensure grown.total() > tree.total() }
  ensure grown.total() > 0
  return ("{page.items.len} {at.1} {folder?.inside?.len ?? 0}", grown.total())
}
"#;

/// Hands in the same value for every task.
struct Fixed(Value, usize);

impl Host for &mut Fixed {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        self.1 += 1;
        let out = req
            .tools
            .iter()
            .find(|t| t.name == "submit")
            .unwrap()
            .schema["required"][0]
            .as_str()
            .unwrap()
            .to_string();
        Ok(Turn {
            calls: vec![ToolCall {
                id: "s".into(),
                name: "submit".into(),
                args: json!({out: self.0.clone()}),
            }],
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, _: &str, _: &Value) -> Result<Value, String> {
        Ok(json!("page"))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        Some(true)
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

/// What comes from outside is held to a type that takes types, a tuple
/// and a type that holds itself, as it is to any other.
#[test]
fn what_is_given_from_outside_is_held_to_the_new_types() {
    let p = accepted(DESK);
    let page = json!({"items": [{"name": "Ana", "size": 5}]});
    for (inputs, want) in [
        (json!({"page": page}), Ok(json!(["1 start 0", 3]))),
        (
            json!({"page": page, "at": [7, "noon"], "folder": {"name": "r", "inside": [{"name": "a", "inside": []}]}}),
            Ok(json!(["1 noon 1", 3])),
        ),
        (
            json!({"page": page, "tree": {"is": "Node", "left": {"is": "Leaf", "value": 1}, "right": {"is": "Leaf", "value": 1}}}),
            Ok(json!(["1 start 0", 3])),
        ),
        (
            json!({"page": {"items": [{"name": "Ana"}]}}),
            Err("input `page`"),
        ),
        (json!({"page": {"items": [3]}}), Err("input `page`")),
        (json!({"page": page, "at": [7]}), Err("input `at`")),
        (json!({"page": page, "at": ["noon", 7]}), Err("input `at`")),
        (
            json!({"page": page, "at": [7, "noon", 1]}),
            Err("input `at`"),
        ),
        (
            json!({"page": page, "tree": {"is": "Node", "left": {"is": "Leaf", "value": 1}}}),
            Err("input `tree`"),
        ),
        (
            json!({"page": page, "folder": {"name": "r", "inside": [{"name": "a"}]}}),
            Err("input `folder`"),
        ),
    ] {
        let mut host = Fixed(json!({"is": "Leaf", "value": 3}), 0);
        let r = Engine::new(&p, &mut host)
            .run(None, &inputs, &json!({}), "owner")
            .unwrap();
        match (want, &r.outcome) {
            (Ok(v), Outcome::Done(got)) => assert_eq!(got, &v, "{inputs}"),
            (Err(why), Outcome::Failed(m)) => assert!(m.contains(why), "{inputs}: {m}"),
            (_, other) => panic!("{inputs}: {other:?}"),
        }
    }
}

/// An endpoint and an agent are told the shape of each: a type given its
/// types is written out, a tuple is a list of that many parts, and a type
/// that holds itself is written out to where it comes round again.
#[test]
fn an_endpoint_and_an_agent_are_told_the_shape_of_the_new_types() {
    let p = accepted(DESK);
    let wf = p.workflow(None).unwrap();
    let schema = leash::endpoint::inputs_schema(&p.file, wf);
    let page = &schema["properties"]["page"];
    assert_eq!(
        page["properties"]["items"]["items"]["required"],
        json!(["name", "size"]),
        "{page}"
    );
    let at = &schema["properties"]["at"];
    assert_eq!(at["type"], "array", "{at}");
    assert_eq!(at["minItems"], 2, "{at}");
    assert_eq!(at["maxItems"], 2, "{at}");
    assert_eq!(at["prefixItems"][0]["type"], "integer", "{at}");
    assert_eq!(at["prefixItems"][1]["type"], "string", "{at}");
    assert_eq!(schema["required"], json!(["page"]), "{schema}");

    // A tree: its shapes, and inside the one that holds trees, trees
    // again, down to where the description says so in words.
    let tree = leash::expr::schema(&wf.params[2].ty, &p.file);
    let shapes = tree["anyOf"].as_array().unwrap();
    assert_eq!(shapes.len(), 2, "{tree}");
    let node = &shapes[1];
    assert_eq!(node["required"], json!(["is", "left", "right"]), "{node}");
    let inner = &node["properties"]["left"];
    assert!(inner["anyOf"].is_array(), "{inner}");
    let text = tree.to_string();
    assert!(text.contains("another Tree, of the same form"), "{text}");
    assert!(
        text.len() < 20_000,
        "a type that holds itself is written out without end"
    );
}

// ----------------------------------------------------------------- analyzer

#[test]
fn the_analyzer_says_what_of_the_new_declarations_is_never_used() {
    let dir = scratch("unused");
    std::fs::create_dir_all(&dir).unwrap();
    let src = program(
        "impl Lead {\n  fn label(self) -> Text = self.name\n  fn spare(self) -> Int = 1\n}\nimpl Describe for Lead { fn describe(self) -> Text = self.label() }\nfn show<T: Describe>(x: T) -> Text = x.describe()",
        "  let s = show(leads.at(1))",
    );
    std::fs::write(dir.join("main.leash"), &src).unwrap();
    let report = leash::analyze::analyze(&dir.to_string_lossy());
    let said: Vec<String> = report
        .diagnostics
        .iter()
        .map(|d| d.message.clone())
        .collect();
    assert!(
        said.iter()
            .any(|m| m.contains("method `spare` of `Lead` is never called")),
        "{said:?}"
    );
    assert!(
        !said
            .iter()
            .any(|m| m.contains("label") || m.contains("describe") || m.contains("show")),
        "{said:?}"
    );
}
