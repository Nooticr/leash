//! Workspaces: several programs, each an employee, in one organization. What
//! a member makes `public` and another `use`s, the checks that need every
//! member (a signal heard and never said, declared twice, a ring between
//! members), `leash org`, and one process that serves them all. No model is
//! asked anywhere: the members compute, say and listen.

mod support_port;

use leash::host::{open_spec, Call, Host, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-workspace-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A workspace written to a folder of its own: each file by its path.
fn tree(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let d = dir(name);
    for (rel, text) in files {
        let p = d.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    d
}

fn s(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

/// A pair of members: `a` hears `ping` from outside and says `said`, which
/// `b` hears.
const PAIR_WS: &str = r#"
workspace pair {
  goal:    "a says, b hears"
  members: ["a", "b"]
  outside: [ping]
}
"#;

const PAIR_A: &str = r#"
use roles { owner }

public type Note { text: Text }
public signal said: Note
signal ping: Note

workflow relay(n: Note) -> Text {
  on signal ping as owner
  emit said(n)
  return n.text
}

test "a ping is relayed" {
  run relay(n: Note { text: "hi" }) as owner
  expect done
  expect emitted said
}
"#;

const PAIR_B: &str = r#"
use roles { owner }
use a { said }

workflow hear(n: Note) -> Text {
  on signal said as owner
  say "heard {n.text}"
  return "heard {n.text}"
}

test "a note is heard" {
  run hear(n: Note { text: "hi" }) as owner
  expect done
  expect result == "heard hi"
}
"#;

fn pair(name: &str) -> PathBuf {
    tree(
        name,
        &[
            ("workspace.leash", PAIR_WS),
            ("a/main.leash", PAIR_A),
            ("b/main.leash", PAIR_B),
        ],
    )
}

fn refused(path: &Path, why: &str) -> Vec<String> {
    match leash::workspace::load(&s(path)) {
        Ok(_) => panic!("accepted, but should be refused for: {why}"),
        Err(errs) => {
            let errs: Vec<String> = errs.iter().map(|e| e.replace('\\', "/")).collect();
            assert!(
                errs.iter().any(|e| e.contains(why)),
                "refused, but not for `{why}`:\n{}",
                errs.join("\n")
            );
            errs
        }
    }
}

fn leash(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

// ---------------------------------------------------------------------------
// The example, and the members as programs

#[test]
fn the_example_organization_checks_and_its_members_pass_their_tests() {
    let ws = leash::workspace::load("examples/org").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    assert_eq!(ws.name(), "shop");
    assert_eq!(
        ws.members
            .iter()
            .map(|m| m.name.as_str())
            .collect::<Vec<_>>(),
        ["types", "care", "finance", "shipping"]
    );
    let mut played = 0;
    for (member, reports) in ws.test() {
        for r in reports {
            played += 1;
            assert!(
                r.failures.is_empty(),
                "{member}: test \"{}\":\n{}",
                r.name,
                r.failures.join("\n")
            );
        }
    }
    assert!(played >= 12, "the example lost tests: {played}");
}

#[test]
fn a_member_is_a_program_that_runs_alone() {
    // Loaded by its own folder, as any program is, with what it `use`s
    // read from the workspace around it.
    for member in ["care", "finance", "shipping", "types"] {
        let path = format!(
            "examples/org/{}",
            match member {
                "types" => "shared/types".to_string(),
                m => format!("employees/{m}"),
            }
        );
        let p = Program::load(&path).unwrap_or_else(|e| panic!("{path}: {}", e.join("\n")));
        for r in p.test() {
            assert!(r.failures.is_empty(), "{member}: {}", r.failures.join("\n"));
        }
    }
}

#[test]
fn the_signals_between_the_members_are_the_ones_the_example_draws() {
    let ws = leash::workspace::load("examples/org").unwrap();
    let rows = ws.signals();
    let row = |n: &str| {
        rows.iter()
            .find(|r| r.name == n)
            .unwrap_or_else(|| panic!("no {n}"))
    };
    let paid = row("order_paid");
    assert_eq!(paid.declared_in, "finance");
    assert_eq!(paid.said_by, [("finance".to_string(), "bill".to_string())]);
    assert_eq!(paid.heard_by.len(), 1);
    assert_eq!(paid.heard_by[0].member, "shipping");
    let placed = row("order_placed");
    assert!(placed.outside && placed.said_by.is_empty());
    assert_eq!(placed.heard_by.len(), 2);
    // Care and finance hear each other.
    assert_eq!(row("refund_requested").heard_by[0].member, "finance");
    assert_eq!(row("refund_issued").heard_by[0].member, "care");
}

// ---------------------------------------------------------------------------
// What the interface is

#[test]
fn what_a_member_takes_is_the_declaration_of_the_member_that_makes_it() {
    let d = pair("take");
    let ws = leash::workspace::load(&s(&d)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let b = ws.member("b").unwrap();
    let f = &b.program.file;
    // The signal, and the type it carries, are b's own to read.
    assert!(f.signal("said").is_some());
    assert!(f.type_decl("Note").is_some());
    assert!(f
        .borrowed
        .iter()
        .any(|x| x.name == "said" && x.member == "a" && x.signal));
    assert!(f
        .borrowed
        .iter()
        .any(|x| x.name == "Note" && x.member == "a" && !x.signal));
    // And not a copy that could differ: a declares it, b does not.
    assert_eq!(ws.member("b").unwrap().declares().len(), 0);
    assert_eq!(ws.member("a").unwrap().declares().len(), 2);
}

#[test]
fn a_name_that_is_not_public_is_not_for_the_others() {
    let d = tree(
        "private",
        &[
            ("workspace.leash", PAIR_WS),
            (
                "a/main.leash",
                &PAIR_A.replace("public signal said", "signal said"),
            ),
            ("b/main.leash", PAIR_B),
        ],
    );
    let errs = refused(&d, "`said` is not public in `a`");
    assert!(
        errs.iter().any(|e| e.contains("b/main.leash:3")),
        "{errs:?}"
    );
}

#[test]
fn a_name_the_member_does_not_have_is_refused_with_the_nearest() {
    let d = tree(
        "nothere",
        &[
            ("workspace.leash", PAIR_WS),
            ("a/main.leash", PAIR_A),
            (
                "b/main.leash",
                &PAIR_B.replace("use a { said }", "use a { sad }"),
            ),
        ],
    );
    let errs = refused(
        &d,
        "member `a` declares no signal, type, rubric, fn, rule, trait or lock `sad`",
    );
    assert!(
        errs.iter().any(|e| e.contains("did you mean `said`")),
        "{errs:?}"
    );
}

#[test]
fn a_member_that_is_not_one_is_refused_and_so_is_a_member_using_itself() {
    let d = tree(
        "nomember",
        &[
            ("workspace.leash", PAIR_WS),
            ("a/main.leash", PAIR_A),
            (
                "b/main.leash",
                &PAIR_B.replace("use a { said }", "use a { said }\nuse c { x }\nuse b { y }"),
            ),
        ],
    );
    let errs = refused(&d, "pair has no member `c`");
    assert!(
        errs.iter()
            .any(|e| e.contains("a member does not use itself")),
        "{errs:?}"
    );
}

#[test]
fn a_program_that_uses_a_member_outside_any_workspace_is_refused() {
    let d = tree("alone", &[("b/main.leash", PAIR_B)]);
    let err = Program::load(&s(&d.join("b"))).err().expect("refused");
    assert!(
        err.iter().any(|e| e.contains("not in a workspace")),
        "{}",
        err.join("\n")
    );
}

#[test]
fn a_member_cannot_declare_what_it_also_takes() {
    let d = tree(
        "twice",
        &[
            ("workspace.leash", PAIR_WS),
            ("a/main.leash", PAIR_A),
            (
                "b/main.leash",
                &PAIR_B.replace("workflow hear", "type Note { other: Int }\nworkflow hear"),
            ),
        ],
    );
    refused(&d, "declares `Note` itself");
}

#[test]
fn a_public_name_made_of_one_that_is_not_is_refused() {
    let d = tree(
        "madeof",
        &[
            ("workspace.leash", PAIR_WS),
            (
                "a/main.leash",
                &PAIR_A.replace("public type Note", "type Note"),
            ),
            ("b/main.leash", PAIR_B),
        ],
    );
    let errs = refused(&d, "`Note` is not public");
    assert!(errs.iter().any(|e| e.contains("a/main.leash")), "{errs:?}");
}

#[test]
fn what_a_type_is_made_of_comes_with_it() {
    let d = tree(
        "closure",
        &[
            (
                "workspace.leash",
                r#"workspace w { members: ["shapes", "user"] }"#,
            ),
            (
                "shapes/main.leash",
                r#"
public type Money { cents: Int }
public type Line { what: Text, price: Money }
public type Cart { lines: List<Line> }
public signal checked_out: Cart
workflow go() -> Text { emit checked_out(Cart { lines: [] })  return "x" }
"#,
            ),
            (
                "user/main.leash",
                r#"
use shapes { checked_out }
use roles { owner }
workflow total(c: Cart) -> Int {
  on signal checked_out as owner
  return c.lines.len
}
test "empty" { run total(c: Cart { lines: [] }) as owner  expect done }
"#,
            ),
        ],
    );
    let ws = leash::workspace::load(&s(&d)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let f = &ws.member("user").unwrap().program.file;
    for t in ["Cart", "Line", "Money"] {
        assert!(f.type_decl(t).is_some(), "{t} did not come with the signal");
    }
}

#[test]
fn a_type_that_takes_types_crosses_and_each_member_makes_its_own() {
    let d = tree(
        "generic",
        &[
            (
                "workspace.leash",
                r#"workspace w { members: ["shapes", "user"] }"#,
            ),
            (
                "shapes/main.leash",
                r#"
public type Page<T> { items: List<T>, next: Text? }
public type Order { id: Text, cents: Int }
public type Batch { orders: Page<Order>, from: Text }
public signal batched: Batch
workflow go() -> Text { emit batched(Batch { orders: Page { items: [], next: none }, from: "x" })  return "x" }
"#,
            ),
            (
                "user/main.leash",
                r#"
use shapes { batched, Page }
use roles { owner }
type Ticket { id: Text }
workflow count(b: Batch) -> Int {
  on signal batched as owner
  return b.orders.items.len
}
workflow tickets(p: Page<Ticket>) -> Int {
  return p.items.len
}
test "a batch of two" {
  run count(b: Batch { orders: Page { items: [Order { id: "o-1", cents: 5 }, Order { id: "o-2", cents: 7 }], next: none }, from: "x" }) as owner
  expect result == 2
}
test "a page of its own" {
  run tickets(p: Page { items: [Ticket { id: "t-1" }], next: "2" }) as owner
  expect result == 1
}
"#,
            ),
        ],
    );
    let ws = leash::workspace::load(&s(&d)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let user = &ws.member("user").unwrap().program;
    for t in ["Page", "Order", "Batch", "Page<Order>", "Page<Ticket>"] {
        assert!(user.file.type_decl(t).is_some(), "{t} is not in the member");
    }
    for r in user.test() {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
}

#[test]
fn an_fn_crosses_with_the_types_and_the_fns_it_calls() {
    let files = |helper: &str| {
        vec![
            (
                "workspace.leash".to_string(),
                r#"workspace w { members: ["money", "user"] }"#.to_string(),
            ),
            (
                "money/main.leash".to_string(),
                format!(
                    r#"
public type Price {{ cents: Int, currency: Text }}
{helper} fn units(cents: Int) -> Text = "{{cents / 100}}.{{if cents % 100 < 10 {{ "0" }} else {{ "" }}}}{{cents % 100}}"
public fn shown(p: Price) -> Text = "{{units(p.cents)}} {{p.currency}}"
public fn free(currency: Text) -> Price = Price {{ cents: 0, currency: currency }}
"#
                ),
            ),
            (
                "user/main.leash".to_string(),
                r#"
use money { shown, free }
use roles { owner }
workflow label(cents: Int) -> Text {
  return "{shown(Price { cents: cents, currency: "EUR" })} / {shown(free("EUR"))}"
}
test "a price" {
  run label(cents: 1205) as owner
  expect result == "12.05 EUR / 0.00 EUR"
}
"#
                .to_string(),
            ),
        ]
    };
    let open = files("public");
    let d = tree(
        "fns",
        &open
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect::<Vec<_>>(),
    );
    let ws = leash::workspace::load(&s(&d)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let user = &ws.member("user").unwrap().program;
    assert!(user.file.type_decl("Price").is_some());
    for r in user.test() {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
    // A private helper does not become a name of every program that uses
    // the fn that calls it.
    let closed = files("");
    let d = tree(
        "fns-private",
        &closed
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect::<Vec<_>>(),
    );
    refused(&d, "calls `units`, which is not public there");
}

#[test]
fn a_type_crosses_with_its_methods_and_the_traits_they_answer_to() {
    let d = tree(
        "methods",
        &[
            (
                "workspace.leash",
                r#"workspace w { members: ["shapes", "user"] }"#,
            ),
            (
                "shapes/main.leash",
                r#"
public type Order { id: Text, cents: Int }
public type Page<T> { items: List<T> }
public fn units(cents: Int) -> Text = "{cents / 100}.{if cents % 100 < 10 { "0" } else { "" }}{cents % 100}"
impl Order {
  fn label(self) -> Text = "{self.id}: {units(self.cents)}"
  fn big(self, than: Int = 1000) -> Bool = self.cents > than
}
impl<T> Page<T> {
  fn head(self) -> T? = self.items.first
}
public trait Describe {
  fn describe(self) -> Text
  fn loud(self) -> Text = self.describe().upper
}
impl Describe for Order { fn describe(self) -> Text = self.label() }
impl Describe for Int { fn describe(self) -> Text = "number {self}" }
public fn show<T: Describe>(x: T) -> Text = "<{x.describe()}>"
"#,
            ),
            (
                "user/main.leash",
                r##"
use shapes { Order, Page, show }
use roles { owner }
type Ticket { id: Text }
impl Describe for Ticket { fn describe(self) -> Text = "ticket {self.id}" }
impl Order { fn tag(self) -> Text = "#{self.id}" }
workflow sum(o: Order, p: Page<Order>) -> Text {
  let first = p.head()?.label() ?? "nobody"
  return "{o.label()} | {first} | {o.big()} | {show(o)} | {show(3)} | {show(Ticket { id: "t-1" })} | {o.loud()} | {o.tag()}"
}
test "an order and a page" {
  run sum(o: Order { id: "o-1", cents: 1205 }, p: Page { items: [Order { id: "o-2", cents: 7 }] }) as owner
  expect result == "o-1: 12.05 | o-2: 0.07 | true | <o-1: 12.05> | <number 3> | <ticket t-1> | O-1: 12.05 | #o-1"
}
"##,
            ),
        ],
    );
    let ws = leash::workspace::load(&s(&d)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let user = &ws.member("user").unwrap().program;
    assert!(user.file.traits.iter().any(|t| t.name == "Describe"));
    assert!(user
        .file
        .borrowed
        .iter()
        .any(|b| b.name == "Describe" && b.member == "shapes"));
    for m in [
        "Order.label",
        "Order.big",
        "Page.head",
        "Order.describe",
        "Int.describe",
    ] {
        assert!(
            user.file.fns.iter().any(|d| is_method(d, m)),
            "{m} did not come"
        );
    }
    let results = user.test();
    assert_eq!(results.len(), 1);
    for r in results {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
}

#[test]
fn a_rule_crosses_with_the_rules_and_fns_it_asks() {
    let files = |helper: &str| {
        vec![
            (
                "workspace.leash".to_string(),
                r#"workspace w { members: ["house", "user"] }"#.to_string(),
            ),
            (
                "house/main.leash".to_string(),
                format!(
                    r#"
{helper} rule brief(t: Text, most: Int) = t.words <= most && !t.contains("!!")
public fn signature() -> Text = "Ana"
public rule signed(t: Text) = t.ends_with(signature()) && brief(t, 6)
"#
                ),
            ),
            (
                "user/main.leash".to_string(),
                r#"
use house { signed }
use roles { owner }
fn verdict(t: Text) -> Text = if signed(t) { "ok" } else { "no" }
workflow judge(t: Text) -> Text {
  return verdict(t)
}
test "signed and brief" {
  run judge(t: "See you soon, Ana") as owner
  expect result == "ok"
}
test "too loud" {
  run judge(t: "See you soon!! Ana") as owner
  expect result == "no"
}
"#
                .to_string(),
            ),
        ]
    };
    let tree_of = |name: &str, files: Vec<(String, String)>| {
        tree(
            name,
            &files
                .iter()
                .map(|(a, b)| (a.as_str(), b.as_str()))
                .collect::<Vec<_>>(),
        )
    };
    let d = tree_of("rules", files("public"));
    let ws = leash::workspace::load(&s(&d)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let user = &ws.member("user").unwrap().program;
    for r in ["signed", "brief"] {
        assert!(
            user.file.rules.iter().any(|x| x.name == r),
            "{r} did not come"
        );
    }
    let results = user.test();
    assert_eq!(results.len(), 2);
    for r in results {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
    // A private rule is not reached, named or asked.
    let d = tree_of("rules-private", files(""));
    refused(
        &d,
        "rule `signed` of `house` asks `brief`, which is not public there",
    );
    let mut named = files("");
    named[2].1 = named[2]
        .1
        .replace("use house { signed }", "use house { brief }");
    let d = tree_of("rules-named", named);
    refused(&d, "`brief` is not public in `house`");
}

#[test]
fn what_methods_and_rules_may_not_do_across_members_is_refused() {
    // A method that calls what its member keeps private.
    let d = tree(
        "method-private",
        &[
            (
                "workspace.leash",
                r#"workspace w { members: ["shapes", "user"] }"#,
            ),
            (
                "shapes/main.leash",
                r#"
public type Order { id: Text }
fn shout(t: Text) -> Text = t.upper
impl Order { fn label(self) -> Text = shout(self.id) }
"#,
            ),
            (
                "user/main.leash",
                "use shapes { Order }\nworkflow w(o: Order) -> Text { return o.id }\n",
            ),
        ],
    );
    refused(
        &d,
        "method `label` of `Order` of `shapes` calls `shout`, which is not public there",
    );
    // A type that answers to a trait its member keeps private.
    let d = tree(
        "trait-private",
        &[
            (
                "workspace.leash",
                r#"workspace w { members: ["shapes", "user"] }"#,
            ),
            (
                "shapes/main.leash",
                r#"
public type Order { id: Text }
trait Describe { fn describe(self) -> Text }
impl Describe for Order { fn describe(self) -> Text = self.id }
"#,
            ),
            (
                "user/main.leash",
                "use shapes { Order }\nworkflow w(o: Order) -> Text { return o.id }\n",
            ),
        ],
    );
    refused(
        &d,
        "`impl Describe for Order` of `shapes` answers to `Describe`, which is not public there",
    );
    // This program writes a method its type already comes with: its own
    // code calls its own.
    let d = tree(
        "method-twice",
        &[
            ("workspace.leash", r#"workspace w { members: ["shapes", "user"] }"#),
            (
                "shapes/main.leash",
                "public type Order { id: Text }\nimpl Order { fn label(self) -> Text = self.id }\n",
            ),
            (
                "user/main.leash",
                "use shapes { Order }\nuse roles { owner }\nimpl Order { fn label(self) -> Text = \"mine\" }\nworkflow w(o: Order) -> Text { return o.label() }\n",
            ),
        ],
    );
    assert_eq!(
        answer(&d.join("user"), "w", json!({"o": {"id": "x"}})),
        Answer::Gave("mine".into())
    );
    // A member that writes a method for a type it takes, which the type
    // already comes with: its code calls its own, and the code of the
    // member that declares the type calls that member's.
    let d = tree(
        "method-on-taken",
        &[
            (
                "workspace.leash",
                r#"workspace w { members: ["a", "b", "c"] }"#,
            ),
            (
                "a/main.leash",
                "public type Order { id: Text }\nimpl Order { fn tag(self) -> Text = \"a:{self.id}\" }\n",
            ),
            (
                "b/main.leash",
                "use a { Order }\nimpl Order { fn tag(self) -> Text = \"b:{self.id}\" }\npublic fn tagged(o: Order) -> Text = o.tag()\n",
            ),
            (
                "c/main.leash",
                "use a { Order }\nuse b { tagged }\nuse roles { owner }\nworkflow w(o: Order) -> Text { return tagged(o) + \" \" + o.tag() }\n",
            ),
        ],
    );
    assert_eq!(
        answer(&d.join("c"), "w", json!({"o": {"id": "x"}})),
        Answer::Gave("b:x a:x".into())
    );
    // Two members each give one type the same method: each one's code calls
    // its own.
    let d = tree(
        "method-two-members",
        &[
            (
                "workspace.leash",
                r#"workspace w { members: ["a", "b", "c"] }"#,
            ),
            (
                "a/main.leash",
                "impl Text { fn shout(self) -> Text = self.upper }\npublic fn loud(t: Text) -> Text = t.shout()\n",
            ),
            (
                "b/main.leash",
                "impl Text { fn shout(self) -> Text = \"{self}!\" }\npublic fn cry(t: Text) -> Text = t.shout()\n",
            ),
            (
                "c/main.leash",
                "use a { loud }\nuse b { cry }\nuse roles { owner }\nworkflow w(t: Text) -> Text { return \"{loud(t)} {cry(t)}\" }\n",
            ),
        ],
    );
    assert_eq!(
        answer(&d.join("c"), "w", json!({"t": "hi"})),
        Answer::Gave("HI hi!".into())
    );
    // A rule of a member's policy is not something another member can name.
    let d = tree(
        "policy-rule",
        &[
            (
                "workspace.leash",
                r#"workspace w { members: ["pay", "user"] }"#,
            ),
            (
                "pay/main.leash",
                r#"
use roles { owner }
api payments {
  url: PAYMENTS_URL
  tool refund(order: Text, cents: Int) -> Text   once post "/orders/{order}/refund"  "Refund an order."
}
policy {
  rule refunds for payments.refund {
    auto when cents <= 2000
    ask owner otherwise
  }
}
"#,
            ),
            (
                "user/main.leash",
                "use pay { refunds }\nworkflow w() -> Text { return \"x\" }\n",
            ),
        ],
    );
    refused(
        &d,
        "`refunds` is a rule of the policy of `pay`, and such a rule does not cross",
    );
}

/// A workspace that loads, and the member whose tests all pass, `n` of them.
fn passes(d: &Path, member: &str, n: usize) -> leash::workspace::Workspace {
    let ws = leash::workspace::load(&s(d)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let results = ws.member(member).unwrap().program.test();
    assert_eq!(results.len(), n, "{member} has {} test(s)", results.len());
    for r in results {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
    ws
}

#[test]
fn an_impl_goes_with_the_code_of_its_member_and_no_other_code_reaches_it() {
    let files = |house: &str, mine: &str| {
        let c = format!(
            "use house {{ f }}\nuse roles {{ owner }}\n{mine}\nworkflow w(t: Text) -> Text {{ return f(t) + \"/\" + t.shout() }}\n"
        );
        vec![
            ("workspace.leash".to_string(), r#"workspace w { members: ["money", "house", "c"] }"#.to_string()),
            ("money/main.leash".to_string(), "impl Text { fn shout(self) -> Text = self.upper }\npublic fn loud(t: Text) -> Text = t.shout()\n".to_string()),
            ("house/main.leash".to_string(), format!("use money {{ loud }}\n{house}\n")),
            ("c/main.leash".to_string(), c),
        ]
    };
    // `loud` crosses to `c` by way of `house` with the `shout` of `money`
    // it calls, and `c`'s own `shout` is `c`'s own.
    let d = tree_of(
        "through-use",
        files(
            "public fn f(t: Text) -> Text = \"{loud(t)}!\"",
            "impl Text { fn shout(self) -> Text = \"mine\" }",
        ),
    );
    assert_eq!(
        answer(&d.join("c"), "w", json!({"t": "hi"})),
        Answer::Gave("HI!/mine".into())
    );
    // Without one of its own, `c` has no `shout`: the one of `money` came
    // for the code of `money`.
    let d = tree_of(
        "through-use-none",
        files("public fn f(t: Text) -> Text = \"{loud(t)}!\"", ""),
    );
    let errs = refused(&d, "a Text has no method `shout`");
    assert!(
        errs.iter().any(|e| e.contains("/c/main.leash:")
            && e.contains(
                "`money` writes one, which comes only for the code of `money` that calls it"
            )),
        "{errs:?}"
    );
    // Nor does `house`'s own code reach it: a method on a type its member
    // does not declare is shared as a trait.
    let d = tree_of(
        "through-use-house",
        files(
            "public fn f(t: Text) -> Text = \"{t.shout()}!\"",
            "impl Text { fn shout(self) -> Text = \"mine\" }",
        ),
    );
    let errs = refused(&d, "a Text has no method `shout`");
    assert!(
        errs.iter().any(|e| e.contains("/house/main.leash:")),
        "{errs:?}"
    );
}

#[test]
fn a_trait_impl_a_bound_asks_for_goes_with_the_code_that_asks() {
    let files = |mine: &str| {
        let c = format!(
            "use b {{ g }}\nuse roles {{ owner }}\n{mine}\nworkflow w(t: Text) -> Text {{ return g(t) }}\ntest \"shown\" {{ run w(t: \"hi\") as owner  expect result == \"<text hi>\" }}\n"
        );
        vec![
            ("workspace.leash".to_string(), r#"workspace w { members: ["t", "b", "c"] }"#.to_string()),
            ("t/main.leash".to_string(), "public trait Describe { fn describe(self) -> Text }\npublic fn show<T: Describe>(x: T) -> Text = \"<{x.describe()}>\"\n".to_string()),
            ("b/main.leash".to_string(), "use t { show, Describe }\nimpl Describe for Text { fn describe(self) -> Text = \"text {self}\" }\npublic fn g(x: Text) -> Text = show(x)\n".to_string()),
            ("c/main.leash".to_string(), c),
        ]
    };
    let d = tree_of("bound", files(""));
    passes(&d, "c", 1);
    let d = tree_of(
        "bound-mine",
        files("impl Describe for Text { fn describe(self) -> Text = \"mine\" }"),
    );
    refused(
        &d,
        "this program and `b` each make `Text` answer to `Describe`, and this program has both",
    );
}

#[test]
fn an_impl_comes_for_a_type_that_is_here_and_a_trait_is_taken_by_name() {
    let d = tree(
        "impls-here",
        &[
            (
                "workspace.leash",
                r#"workspace w { members: ["coins", "money", "user"] }"#,
            ),
            ("coins/main.leash", "public type Coin { n: Int }\n"),
            (
                "money/main.leash",
                r#"
use coins { Coin }
public type Price { cents: Int }
impl Price { fn label(self) -> Text = "{self.cents} cents" }
fn hidden(n: Int) -> Text = "{n}"
impl Coin { fn label(self) -> Text = hidden(self.n) }
public trait Describe {
  fn describe(self) -> Text
  fn loud(self) -> Text = self.describe().upper
}
impl Describe for Coin { fn describe(self) -> Text = "coin" }
public fn shown(p: Price) -> Text = p.label()
"#,
            ),
            (
                "user/main.leash",
                r#"
use money { shown, Describe }
use roles { owner }
type Coin { other: Text }
impl Describe for Coin { fn describe(self) -> Text = self.other }
workflow w(c: Coin) -> Text { return "{shown(Price { cents: 5 })} {c.loud()}" }
test "mine" { run w(c: Coin { other: "shell" }) as owner  expect result == "5 cents SHELL" }
"#,
            ),
        ],
    );
    let ws = passes(&d, "user", 1);
    let user = &ws.member("user").unwrap().program.file;
    assert!(user
        .borrowed
        .iter()
        .any(|b| b.name == "Describe" && b.member == "money"));
    assert!(
        !user.borrowed.iter().any(|b| b.name == "Coin"),
        "money's Coin came"
    );
    // With `Coin` here too, `shown` calls `label` on a `Price`, and the
    // `label` money gives `Coin` stays where it is.
    let user = "use money { shown }\nuse coins { Coin }\nuse roles { owner }\nworkflow w(c: Coin) -> Text { return \"{shown(Price { cents: c.n })}\" }\ntest \"two\" { run w(c: Coin { n: 2 }) as owner  expect result == \"2 cents\" }\n";
    std::fs::write(d.join("user/main.leash"), user).unwrap();
    let ws = passes(&d, "user", 1);
    let user = &ws.member("user").unwrap().program.file;
    assert!(
        !user.fns.iter().any(|d| is_method(d, "Coin.label")),
        "Coin's label came"
    );
}

#[test]
fn a_method_a_trait_writes_out_meets_the_one_its_type_has() {
    let d = tree(
        "default-meets",
        &[
            ("workspace.leash", r#"workspace w { members: ["shapes", "t", "c"] }"#),
            ("shapes/main.leash", "public type Order { id: Text }\nimpl Order { fn describe(self) -> Text = \"inherent\" }\n"),
            ("t/main.leash", "use shapes { Order }\npublic trait Describe { fn describe(self) -> Text = \"default\" }\nimpl Describe for Order {}\n"),
            ("c/main.leash", "use shapes { Order }\nuse t { Describe }\nworkflow w(o: Order) -> Text { return o.describe() }\n"),
        ],
    );
    let errs = refused(
        &d,
        "`shapes` (`shapes/main.leash:2`) and `t` (`t/main.leash:3`) each give `Order` a method `describe`",
    );
    assert!(
        errs.iter().any(|e| e.contains("/c/main.leash:")),
        "{errs:?}"
    );
    // In one program, the trait's would replace the type's own unseen.
    let one = tree(
        "default-meets-one",
        &[(
            "main.leash",
            "type Order { id: Text }\nimpl Order { fn describe(self) -> Text = \"inherent\" }\ntrait Describe { fn describe(self) -> Text = \"default\" }\nimpl Describe for Order {}\nworkflow w(o: Order) -> Text { return o.describe() }\n",
        )],
    );
    let errs = match Program::load(&s(&one)) {
        Ok(_) => panic!("the trait's `describe` replaced the type's own"),
        Err(e) => e,
    };
    assert!(
        errs.iter()
            .any(|e| e.contains("`Order` has a method `describe` of its own")),
        "{errs:?}"
    );
}

#[test]
fn two_members_that_give_one_trait_to_one_type_are_named() {
    let impl_of = |m: &str| {
        format!("use t {{ Describe }}\nimpl Describe for Text {{}}\npublic fn {m}(x: Text) -> Text = x.describe()\n")
    };
    let d = tree(
        "default-twice",
        &[
            ("workspace.leash", r#"workspace w { members: ["t", "a", "b", "c"] }"#),
            ("t/main.leash", "public trait Describe { fn describe(self) -> Text = \"t\" }\n"),
            ("a/main.leash", &impl_of("fa")),
            ("b/main.leash", &impl_of("fb")),
            ("c/main.leash", "use a { fa }\nuse b { fb }\nworkflow w(x: Text) -> Text { return \"{fa(x)}{fb(x)}\" }\n"),
        ],
    );
    let errs = refused(&d, "`a` and `b` each make `Text` answer to `Describe`");
    assert!(
        errs.iter().all(|e| e.contains("/c/main.leash:")),
        "{errs:?}"
    );
}

#[test]
fn a_name_is_taken_from_the_member_that_gave_it() {
    let d = tree(
        "which-use",
        &[
            ("workspace.leash", r#"workspace w { members: ["a", "c", "b", "user"] }"#),
            ("a/main.leash", "type Order { x: Int }\npublic type P { n: Int }\n"),
            ("c/main.leash", "public type Order { id: Text }\n"),
            ("b/main.leash", "use a { P }\nuse c { Order }\npublic fn f(o: Order) -> Text = o.id\n"),
            (
                "user/main.leash",
                "use b { f }\nuse roles { owner }\nworkflow w() -> Text { return f(Order { id: \"z\" }) }\ntest \"z\" { run w() as owner  expect result == \"z\" }\n",
            ),
        ],
    );
    let ws = passes(&d, "user", 1);
    let user = &ws.member("user").unwrap().program.file;
    assert!(user
        .borrowed
        .iter()
        .any(|b| b.name == "Order" && b.member == "c"));
}

#[test]
fn what_a_default_calls_crosses_with_it() {
    let money = "public type Order { id: Text }\nfn base() -> Int = 100\npublic fn price(n: Int, each: Int = base()) -> Int = n * each\nimpl Order { fn cost(self, each: Int = base()) -> Int = each }\n";
    let d = tree(
        "default-fn",
        &[
            (
                "workspace.leash",
                r#"workspace w { members: ["money", "user"] }"#,
            ),
            ("money/main.leash", money),
            (
                "user/main.leash",
                "use money { price }\nworkflow w() -> Int { return price(2) }\n",
            ),
        ],
    );
    refused(
        &d,
        "fn `price` of `money` calls `base`, which is not public there",
    );
    let d = tree(
        "default-method",
        &[
            (
                "workspace.leash",
                r#"workspace w { members: ["money", "user"] }"#,
            ),
            ("money/main.leash", money),
            (
                "user/main.leash",
                "use money { Order }\nworkflow w(o: Order) -> Text { return o.id }\n",
            ),
        ],
    );
    refused(
        &d,
        "method `cost` of `Order` of `money` calls `base`, which is not public there",
    );
}

#[test]
fn a_set_of_house_rules_does_not_cross() {
    let d = tree(
        "house-rules",
        &[
            (
                "workspace.leash",
                r#"workspace w { members: ["m", "user"] }"#,
            ),
            (
                "m/main.leash",
                "rules maison {\n  ensure out.words <= 120 else \"short: at most 120 words\"\n}\n",
            ),
            (
                "user/main.leash",
                "use m { maison }\nworkflow w() -> Text { return \"x\" }\n",
            ),
        ],
    );
    refused(
        &d,
        "`maison` is a set of house rules of `m`, and such a set does not cross",
    );
}

/// A workspace written from owned paths and texts.
fn tree_of(name: &str, files: Vec<(String, String)>) -> PathBuf {
    tree(
        name,
        &files
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect::<Vec<_>>(),
    )
}

/// `leash` run on `args` in a process of its own, killed when it has not
/// finished within `secs`: members that use each other must not be read
/// without end, and a reading that hangs must not go on burning a core after
/// the test has failed. Gives its exit code and what it printed.
fn leash_within(secs: u64, args: &[&str]) -> (i32, String) {
    let out = std::env::temp_dir().join(format!(
        "leash-workspace-{}-out-{}",
        std::process::id(),
        args.join("_")
            .replace(['/', '\\', ':', ' '], "_")
            .chars()
            .rev()
            .take(60)
            .collect::<String>()
    ));
    let file = std::fs::File::create(&out).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .stderr(file.try_clone().unwrap())
        .stdout(file)
        .spawn()
        .unwrap();
    let start = std::time::Instant::now();
    let code = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status.code().unwrap_or(-1);
        }
        if start.elapsed() > Duration::from_secs(secs) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("`leash {}` was still running after {secs}s", args.join(" "));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let printed = std::fs::read_to_string(&out).unwrap_or_default();
    let _ = std::fs::remove_file(&out);
    (code, printed)
}

/// A workspace whose members use each other: its tests run, all of them
/// pass, and it is read within a minute.
fn ring_passes(name: &str, files: &[(&str, &str)], tests: usize) {
    let d = tree(name, files);
    let (code, printed) = leash_within(60, &["test", &s(&d)]);
    assert_eq!(code, 0, "{name}:\n{printed}");
    assert!(
        printed.contains(&format!("\n{tests} test(s) in ")) && printed.contains(", 0 failed"),
        "{name}: not {tests} test(s) passing:\n{printed}"
    );
}

#[test]
fn members_that_use_each_other_carry_the_impls_each_wrote() {
    // A method on `Text`, written by the member that reads the program.
    ring_passes(
        "ring-inherent",
        &[
            ("workspace.leash", r#"workspace w { members: ["a", "b"] }"#),
            (
                "a/main.leash",
                "use b { greet }\nuse roles { owner }\nimpl Text { fn shout(self) -> Text = self.upper }\npublic fn loud(t: Text) -> Text = t.shout()\nworkflow w(t: Text) -> Text { return greet(t) }\ntest \"ring\" { run w(t: \"hi\") as owner  expect result == \"HI HI\" }\n",
            ),
            (
                "b/main.leash",
                "use a { loud }\npublic fn greet(t: Text) -> Text = \"{loud(t)} {loud(t)}\"\n",
            ),
        ],
        1,
    );
}

#[test]
fn members_that_use_each_other_carry_a_trait_impl_back_to_the_one_that_wrote_it() {
    // `b` declares the trait and has `a`'s answer for `Text` with `loud`;
    // `a`, taking the trait back, finds its own answer there.
    ring_passes(
        "ring-trait",
        &[
            ("workspace.leash", r#"workspace w { members: ["a", "b"] }"#),
            (
                "a/main.leash",
                "use b { Describe, greet }\nuse roles { owner }\nimpl Describe for Text { fn describe(self) -> Text = \"text {self}\" }\npublic fn loud(t: Text) -> Text = t.describe()\nworkflow w(t: Text) -> Text { return greet(t) }\ntest \"ring\" { run w(t: \"hi\") as owner  expect result == \"text hi!\" }\n",
            ),
            (
                "b/main.leash",
                "public trait Describe { fn describe(self) -> Text }\nuse a { loud }\npublic fn greet(t: Text) -> Text = \"{loud(t)}!\"\n",
            ),
        ],
        1,
    );
}

#[test]
fn members_that_use_each_other_carry_an_impl_of_a_type_from_a_third() {
    ring_passes(
        "ring-third",
        &[
            ("workspace.leash", r#"workspace w { members: ["a", "b", "c"] }"#),
            ("c/main.leash", "public type Coin { n: Int }\n"),
            (
                "a/main.leash",
                "use c { Coin }\nuse b { greet }\nuse roles { owner }\nimpl Coin { fn label(self) -> Text = \"coin {self.n}\" }\npublic fn loud(x: Coin) -> Text = x.label()\nworkflow w(n: Int) -> Text { return greet(Coin { n: n }) }\ntest \"ring\" { run w(n: 2) as owner  expect result == \"coin 2 coin 2\" }\n",
            ),
            (
                "b/main.leash",
                "use c { Coin }\nuse a { loud }\npublic fn greet(x: Coin) -> Text = \"{loud(x)} {loud(x)}\"\n",
            ),
        ],
        1,
    );
}

#[test]
fn an_impl_another_member_writes_for_this_programs_type_comes() {
    ring_passes(
        "ring-own-type",
        &[
            ("workspace.leash", r#"workspace w { members: ["a", "b"] }"#),
            (
                "a/main.leash",
                "use b { tag }\nuse roles { owner }\npublic type Order { id: Text }\nworkflow w(id: Text) -> Text { return tag(Order { id: id }) }\ntest \"ring\" { run w(id: \"o-1\") as owner  expect result == \"O-1\" }\n",
            ),
            (
                "b/main.leash",
                "use a { Order }\nimpl Order { fn shout(self) -> Text = self.id.upper }\npublic fn tag(o: Order) -> Text = o.shout()\n",
            ),
        ],
        1,
    );
}

#[test]
fn a_ring_reads_a_name_from_the_member_that_gave_it() {
    // `a` has `D` from `d`, by way of `E`; `c` has a `D` of its own. What `b`
    // makes of `Pa` is `d`'s `D`, whichever member is read first.
    ring_passes(
        "ring-order",
        &[
            ("workspace.leash", r#"workspace w { members: ["a", "b", "c", "d"] }"#),
            ("d/main.leash", "public type D { n: Int }\npublic type E { d: D }\n"),
            ("c/main.leash", "type D { other: Text }\npublic type Cx { t: Text }\n"),
            (
                "a/main.leash",
                "use d { E }\nuse c { Cx }\nuse b { Pb }\nuse roles { owner }\npublic type Pa { d: D }\nworkflow w(n: Int) -> Int { return n }\ntest \"n\" { run w(n: 3) as owner  expect result == 3 }\nworkflow v(p: Pb) -> Int { return p.d.n }\n",
            ),
            ("b/main.leash", "use a { Pa }\npublic type Pb { p: Pa, d: D }\n"),
        ],
        1,
    );
}

#[test]
fn an_impl_comes_for_the_type_its_member_means_not_one_spelt_the_same() {
    let d = tree(
        "same-spelling",
        &[
            (
                "workspace.leash",
                r#"workspace w { members: ["coins", "mint", "money", "user"] }"#,
            ),
            ("coins/main.leash", "public type Coin { n: Int }\n"),
            ("mint/main.leash", "public type Coin { n: Int }\n"),
            (
                "money/main.leash",
                "use coins { Coin }\npublic trait Describe { fn describe(self) -> Text }\nimpl Describe for Coin { fn describe(self) -> Text = \"coins\" }\n",
            ),
            (
                "user/main.leash",
                "use money { Describe }\nuse mint { Coin }\nuse roles { owner }\nimpl Describe for Coin { fn describe(self) -> Text = \"mint\" }\nworkflow w(n: Int) -> Text { return Coin { n: n }.describe() }\ntest \"mint\" { run w(n: 1) as owner  expect result == \"mint\" }\n",
            ),
        ],
    );
    let ws = passes(&d, "user", 1);
    let user = &ws.member("user").unwrap().program.file;
    assert!(user
        .borrowed
        .iter()
        .any(|b| b.name == "Coin" && b.member == "mint"));
}

#[test]
fn only_the_methods_the_code_is_checked_to_call_come_with_it() {
    // `up(s).label()` is a `Text`'s `label`: `Order`'s, which calls a
    // private fn, stays where it is.
    let d = tree(
        "checked-calls",
        &[
            ("workspace.leash", r#"workspace w { members: ["shop", "util", "user"] }"#),
            ("shop/main.leash", "public type Order { id: Text }\n"),
            (
                "util/main.leash",
                "use shop { Order }\nfn stamp(t: Text) -> Text = \"#{t}\"\nimpl Order { fn label(self) -> Text = stamp(self.id) }\nimpl Text { fn label(self) -> Text = self.upper }\npublic fn up(s: Text) -> Text = s.trim\npublic fn tag(s: Text) -> Text = up(s).label()\n",
            ),
            (
                "user/main.leash",
                "use shop { Order }\nuse util { tag }\nuse roles { owner }\nworkflow w(s: Text) -> Text { return tag(s) }\ntest \"tag\" { run w(s: \" hi \") as owner  expect result == \"HI\" }\n",
            ),
        ],
    );
    let ws = passes(&d, "user", 1);
    assert!(!ws
        .member("user")
        .unwrap()
        .program
        .file
        .fns
        .iter()
        .any(|d| is_method(d, "Order.label")));
}

#[test]
fn a_bound_fn_given_text_brings_the_answer_of_text_alone() {
    let d = tree(
        "checked-bound",
        &[
            ("workspace.leash", r#"workspace w { members: ["t", "shop", "b", "user"] }"#),
            ("t/main.leash", "public trait Describe { fn describe(self) -> Text }\npublic fn show<T: Describe>(x: T) -> Text = x.describe()\n"),
            ("shop/main.leash", "public type Order { id: Text }\n"),
            (
                "b/main.leash",
                "use t { show, Describe }\nuse shop { Order }\nfn secret(o: Order) -> Text = o.id\nimpl Describe for Order { fn describe(self) -> Text = secret(self) }\nimpl Describe for Text { fn describe(self) -> Text = \"text {self}\" }\npublic fn g(x: Text) -> Text = show(x)\n",
            ),
            (
                "user/main.leash",
                "use b { g }\nuse shop { Order }\nuse roles { owner }\nworkflow w(s: Text) -> Text { return g(s) }\ntest \"g\" { run w(s: \"hi\") as owner  expect result == \"text hi\" }\n",
            ),
        ],
    );
    passes(&d, "user", 1);
}

#[test]
fn a_method_that_asks_for_a_trait_brings_the_answer_of_what_it_is_given() {
    let d = tree(
        "checked-method-bound",
        &[
            ("workspace.leash", r#"workspace w { members: ["t", "b", "user"] }"#),
            (
                "t/main.leash",
                "public trait Describe { fn describe(self) -> Text }\npublic type Box { n: Int }\nimpl Box { fn show<T: Describe>(self, x: T) -> Text = \"{self.n} {x.describe()}\" }\n",
            ),
            (
                "b/main.leash",
                "use t { Box, Describe }\nimpl Describe for Text { fn describe(self) -> Text = \"text {self}\" }\npublic fn g(s: Text) -> Text = Box { n: 1 }.show(s)\n",
            ),
            (
                "user/main.leash",
                "use b { g }\nuse roles { owner }\nworkflow w(s: Text) -> Text { return g(s) }\ntest \"g\" { run w(s: \"hi\") as owner  expect result == \"1 text hi\" }\n",
            ),
        ],
    );
    passes(&d, "user", 1);
}

#[test]
fn two_traits_that_write_out_one_method_for_one_type_are_named() {
    let one = tree(
        "two-defaults",
        &[(
            "main.leash",
            "type Order { id: Text }\ntrait A { fn d(self) -> Text = \"a\" }\ntrait B { fn d(self) -> Text = \"b\" }\nimpl A for Order {}\nimpl B for Order {}\nworkflow w(o: Order) -> Text { return o.id }\n",
        )],
    );
    let errs = match Program::load(&s(&one)) {
        Ok(_) => panic!("two traits wrote out one method for `Order`"),
        Err(e) => e,
    };
    assert!(
        errs.iter()
            .any(|e| e.contains("`Order` answers to `A` and to `B`")),
        "{errs:?}"
    );
    // Taken from one member, which gives one type the same method twice.
    let d = tree(
        "two-defaults-member",
        &[
            ("workspace.leash", r#"workspace w { members: ["t", "user"] }"#),
            (
                "t/main.leash",
                "public trait A { fn d(self) -> Text = \"a\" }\npublic trait B { fn d(self) -> Text = \"b\" }\nimpl A for Text {}\nimpl B for Text {}\n",
            ),
            ("user/main.leash", "use t { A, B }\nworkflow w(x: Text) -> Text { return x }\n"),
        ],
    );
    refused(&d, "`t` gives `Text` a method `d` twice");
}

#[test]
fn two_members_may_use_each_other() {
    let d = tree(
        "mutual",
        &[
            (
                "workspace.leash",
                r#"workspace w { members: ["care", "finance"] outside: [complaint] }"#,
            ),
            (
                "care/main.leash",
                r#"
use roles { owner }
use finance { paid_back }
public type Case { id: Text }
public signal asked: Case
signal complaint: Case
workflow take(c: Case) -> Text { on signal complaint as owner  emit asked(c)  return c.id }
workflow thank(c: Case) -> Text { on signal paid_back as owner  return c.id }
"#,
            ),
            (
                "finance/main.leash",
                r#"
use roles { owner }
use care { asked }
public signal paid_back: Case
workflow pay(c: Case) -> Text { on signal asked as owner  emit paid_back(c)  return c.id }
"#,
            ),
        ],
    );
    leash::workspace::load(&s(&d)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
}

// ---------------------------------------------------------------------------
// What no member can check alone

#[test]
fn what_a_member_hears_is_said_by_someone_or_comes_from_outside() {
    let d = tree(
        "unsaid",
        &[
            (
                "workspace.leash",
                r#"workspace pair { members: ["a", "b"] }"#,
            ),
            ("a/main.leash", PAIR_A),
            ("b/main.leash", PAIR_B),
        ],
    );
    // `ping` is heard by a, and nobody says it, and the workspace does not
    // list it as coming from outside.
    let errs = refused(&d, "hears `ping`, and no member of workspace pair says it");
    assert!(errs.iter().any(|e| e.contains("a/main.leash")), "{errs:?}");
    assert!(
        errs.iter().any(|e| e.contains("outside: [ping]")),
        "{errs:?}"
    );
}

#[test]
fn an_outside_signal_no_member_declares_is_refused() {
    let d = tree(
        "outside",
        &[
            (
                "workspace.leash",
                &PAIR_WS.replace("outside: [ping]", "outside: [ping, pong]"),
            ),
            ("a/main.leash", PAIR_A),
            ("b/main.leash", PAIR_B),
        ],
    );
    refused(&d, "`outside` lists `pong`");
}

#[test]
fn a_signal_declared_by_two_members_is_refused_with_both() {
    let d = tree(
        "dup",
        &[
            ("workspace.leash", PAIR_WS),
            ("a/main.leash", PAIR_A),
            (
                "b/main.leash",
                &format!("{PAIR_B}\n\ntype Other {{ n: Int }}\nsignal ping: Other\n"),
            ),
        ],
    );
    let errs = refused(&d, "signal `ping` is declared by more than one member");
    let e = errs
        .iter()
        .find(|e| e.contains("more than one member"))
        .unwrap();
    assert!(e.contains("`a`") && e.contains("`b`"), "{e}");
    assert!(
        e.contains("a/main.leash") && e.contains("b/main.leash"),
        "{e}"
    );
    assert!(e.contains("do not even agree on its type"), "{e}");
}

#[test]
fn a_ring_of_signals_between_members_is_refused_naming_both() {
    // a hears `ping` and says `said`; b hears `said` and says `ping`.
    let d = tree(
        "ring",
        &[
            (
                "workspace.leash",
                r#"workspace pair { members: ["a", "b"] }"#,
            ),
            (
                "a/main.leash",
                &PAIR_A.replace("\nsignal ping", "\npublic signal ping"),
            ),
            (
                "b/main.leash",
                r#"
use roles { owner }
use a { said, ping }
workflow hear(n: Note) -> Text {
  on signal said as owner
  emit ping(n)
  return n.text
}
"#,
            ),
        ],
    );
    let errs = refused(&d, "form a ring");
    let e = errs.iter().find(|e| e.contains("form a ring")).unwrap();
    assert!(e.contains("`a.relay`") && e.contains("`b.hear`"), "{e}");
    assert!(
        e.contains("a/main.leash") && e.contains("b/main.leash"),
        "{e}"
    );
    assert!(e.contains("`said`") && e.contains("`ping`"), "{e}");
}

#[test]
fn a_ring_through_a_workflow_run_inside_a_member_is_still_a_ring() {
    let d = tree(
        "ring3",
        &[
            (
                "workspace.leash",
                r#"workspace pair { members: ["a", "b"] }"#,
            ),
            (
                "a/main.leash",
                &PAIR_A.replace("\nsignal ping", "\npublic signal ping"),
            ),
            (
                "b/main.leash",
                r#"
use roles { owner }
use a { said, ping }
workflow tell(n: Note) -> Text {
  emit ping(n)
  return n.text
}
workflow hear(n: Note) -> Text {
  on signal said as owner
  run tell(n) -> out
  return out
}
"#,
            ),
        ],
    );
    refused(&d, "form a ring");
}

#[test]
fn the_workspace_file_is_held_to_what_it_says() {
    let ws = |text: &str| {
        tree(
            "wsfile",
            &[
                ("workspace.leash", text),
                ("a/main.leash", PAIR_A),
                ("b/main.leash", PAIR_B),
            ],
        )
    };
    refused(
        &ws(r#"workspace w { members: ["a", "nowhere"] outside: [ping] }"#),
        "there is no program at \"nowhere\"",
    );
    refused(
        &ws(r#"workspace w { members: ["a", "x/a"] outside: [ping] }"#),
        "two members are called `a`",
    );
    refused(&ws(r#"workspace w { members: [] }"#), "lists no member");
    refused(
        &ws(r#"workspace w { members: ["a"] colour: "red" }"#),
        "a workspace says `goal`, `members` and `outside`",
    );
    refused(&ws(r#"workspace w { members: ["a"]"#), "expected");
    let d = tree(
        "reserved",
        &[
            ("workspace.leash", r#"workspace w { members: ["roles"] }"#),
            ("roles/main.leash", ""),
        ],
    );
    refused(&d, "cannot be called `roles`");
}

// ---------------------------------------------------------------------------
// The plan, and the versions

#[test]
fn a_member_plan_follows_what_it_takes_and_not_what_the_other_does() {
    let plan_of_b = |a: &str, name: &str| {
        let d = tree(
            name,
            &[
                ("workspace.leash", PAIR_WS),
                ("a/main.leash", a),
                ("b/main.leash", PAIR_B),
            ],
        );
        Program::load(&s(&d.join("b"))).unwrap().plan
    };
    let base = plan_of_b(PAIR_A, "plan1");
    // What a does inside itself is not b's concern.
    let inside = plan_of_b(
        &PAIR_A.replace("return n.text", "return \"other\""),
        "plan2",
    );
    assert_eq!(base, inside);
    // What it lets b read is.
    let wider = plan_of_b(
        &PAIR_A.replace("{ text: Text }", "{\n  text: Text  /// the words\n}"),
        "plan3",
    );
    assert_ne!(base, wider);
}

#[test]
fn a_kept_version_reads_back_without_the_workspace_and_as_it_was() {
    let d = pair("kept");
    let b = s(&d.join("b"));
    let program = Program::load(&b).unwrap();
    let runs = dir("kept-runs");
    let journal = s(&runs.join("r1.jsonl"));
    let run = Engine::new(&program, Nothing)
        .journal(&journal)
        .run(
            Some("hear"),
            &json!({"n": {"text": "hi"}}),
            &json!({}),
            "owner",
        )
        .unwrap();
    assert!(matches!(run.outcome, Outcome::Done(_)));
    let store = leash::versions::store_of(&journal);
    assert!(store
        .join(&program.plan)
        .join("tree/.members/a/main.leash")
        .is_file());
    // The workspace changes meanwhile: what a lets b read is not what it was.
    std::fs::write(
        d.join("a/main.leash"),
        PAIR_A.replace("{ text: Text }", "{\n  text: Text  /// the words\n}"),
    )
    .unwrap();
    let now = Program::load(&b).unwrap();
    assert_ne!(now.plan, program.plan);
    // The kept version is read back from its own folder, interfaces and all.
    let old = leash::versions::load(&store, &program.plan, &now).unwrap();
    assert_eq!(old.plan, program.plan);
    assert!(old.file.type_decl("Note").unwrap().docs.is_empty());
    assert_eq!(now.file.type_decl("Note").unwrap().docs.len(), 1);
}

// ---------------------------------------------------------------------------
// Tests in the language

#[test]
fn expect_emitted_says_what_the_run_told_whoever_listens() {
    let p = Program::parse(
        r#"
signal done_with: Text
workflow main() -> Text {
  emit done_with("x")
  return "ok"
}
test "said" { run main()  expect done  expect emitted done_with }
test "said, and returns" { run main()  expect done  expect emitted done_with  expect result == "ok" }
"#,
    )
    .unwrap();
    for r in p.test() {
        assert!(r.failures.is_empty(), "{:?}", r.failures);
    }
    let p = Program::parse(
        r#"
signal one: Text
signal two: Text
workflow main() -> Text {
  emit one("x")
  return "ok"
}
test "the other" { run main()  expect done  expect emitted two }
"#,
    )
    .unwrap();
    let r = &p.test()[0];
    assert!(
        r.failures
            .iter()
            .any(|f| f.contains("`two` was never emitted")),
        "{:?}",
        r.failures
    );
    let err = Program::parse(
        r#"
signal one: Text
workflow main() -> Text { return "ok" }
test "typo" { run main()  expect emitted ones }
"#,
    )
    .err()
    .unwrap();
    assert!(
        err.iter()
            .any(|e| e.contains("no signal of that name") && e.contains("did you mean `one`")),
        "{err:?}"
    );
}

// ---------------------------------------------------------------------------
// A signal handed to the members that hear it

/// A host that must not be asked for anything.
struct Nothing;
impl Host for Nothing {
    fn turn(&mut self, _: &TurnRequest) -> Result<Turn, String> {
        panic!("a model was asked")
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, full: &str, _: &Value) -> Result<Value, String> {
        panic!("tool {full} was called")
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        panic!("a judge was asked")
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn an_emit_is_handed_over_once_and_a_run_played_again_hands_over_nothing() {
    let d = pair("beyond");
    let a = Program::load(&s(&d.join("a"))).unwrap();
    let runs = dir("beyond-runs");
    let journal = s(&runs.join("r1.jsonl"));
    let seen: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
    let play = |seen: &Arc<Mutex<Vec<(String, String)>>>| {
        let log = seen.clone();
        Engine::new(&a, Nothing)
            .journal(&journal)
            .on_spawn(|_| Ok(()))
            .beyond(move |sig| {
                log.lock().unwrap().push((sig.id.clone(), sig.name.clone()));
                Ok(vec![json!({"member": "b", "workflow": "hear", "run": "x"})])
            })
            .run(
                Some("relay"),
                &json!({"n": {"text": "hi"}}),
                &json!({}),
                "owner",
            )
            .unwrap()
    };
    assert!(matches!(play(&seen).outcome, Outcome::Done(_)));
    let first = seen.lock().unwrap().clone();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].1, "said");
    // What it began elsewhere is on its journal.
    let text = std::fs::read_to_string(&journal).unwrap();
    let line: Value = text
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .find(|e| e["kind"] == "signal.emitted")
        .unwrap();
    assert_eq!(line["data"]["to"][0]["member"], "b");
    // Played again from its journal: nothing handed over, no model, no tool.
    assert!(matches!(play(&seen).outcome, Outcome::Done(_)));
    assert_eq!(seen.lock().unwrap().len(), 1);
    // Killed after handing over and before writing it down: the step is
    // played again and hands over the very same signal, under the same id.
    let kept: Vec<&str> = text
        .lines()
        .filter(|l| {
            !l.contains("\"signal.emitted\"")
                && !l.contains("\"run.done\"")
                && !l.contains("\"workflow.done\"")
        })
        .collect();
    std::fs::write(&journal, kept.join("\n") + "\n").unwrap();
    play(&seen);
    let again = seen.lock().unwrap().clone();
    assert_eq!(again.len(), 2);
    assert_eq!(again[0].0, again[1].0, "the same step, the same id");
}

#[test]
fn the_runs_a_signal_begins_in_another_member_have_ids_made_from_its_id() {
    let d = pair("ids");
    let b = Program::load(&s(&d.join("b"))).unwrap();
    let runs = dir("ids-runs");
    let hand = |at: u64| {
        leash::receive_signal_at(
            &b,
            &runs,
            "said",
            &json!({"text": "hi"}),
            "a:r1",
            Some("a:r1-1_2"),
            at,
        )
        .unwrap()
    };
    // The moment the sender says it happened is kept, whenever it is handed over.
    let now = leash::inbox::now_ms();
    let one = hand(now);
    let two = hand(now + 5);
    assert!(!one.duplicate && two.duplicate);
    assert_eq!(one.begun.len(), 1);
    assert_eq!(one.begun[0].id, two.begun[0].id);
    assert_eq!(one.begun[0].workflow, "hear");
}

// ---------------------------------------------------------------------------
// The organization, seen

#[test]
fn the_organization_view_says_who_talks_to_whom() {
    let ws = leash::workspace::load("examples/org").unwrap();
    let text = leash::org::text(&ws);
    for want in [
        "organization shop",
        "finance  (employees/finance)",
        "agents:    clerk (anthropic claude-sonnet-5-5)",
        "schedule: cron \"0 18 * * 1-5\" zone \"Europe/Paris\" as owner",
        "asks:     owner  \"Bill this large order?\"",
        "rule refunds for payments.refund: auto cents <= 2000",
        "may change: owner up to auto when cents <= 20000",
        "order_paid : Payment  [finance, public]",
        "finance.bill -> shipping.pack (as warehouse)",
        "outside -> care.triage (as support)",
    ] {
        assert!(text.contains(want), "no `{want}` in:\n{text}");
    }
    let m = leash::org::mermaid(&ws);
    assert!(m.starts_with("graph LR"));
    assert!(
        m.contains("finance__bill -- \"order_paid\" --> shipping__pack"),
        "{m}"
    );
    assert!(
        m.contains("outside -- \"order_placed\" --> care__confirm"),
        "{m}"
    );
    assert!(m.contains("subgraph finance__member[\"finance\"]"), "{m}");
    let j = leash::org::json(&ws);
    assert_eq!(j["workspace"], "shop");
    assert_eq!(j["members"].as_array().unwrap().len(), 4);
    let sig = j["signals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "order_paid")
        .unwrap();
    assert_eq!(sig["declared_in"], "finance");
    assert_eq!(sig["heard_by"][0]["member"], "shipping");
    assert_eq!(sig["heard_by"][0]["as"], "warehouse");
    let finance = j["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "finance")
        .unwrap();
    assert_eq!(finance["rules"][0]["name"], "refunds");
    assert_eq!(finance["workflows"][0]["asks"][0]["role"], "owner");
}

// ---------------------------------------------------------------------------
// The command line

#[test]
fn the_command_line_takes_a_workspace() {
    let base = dir("cli");
    let shop = s(&base.join("shop"));
    let (code, out, err) = leash(&["new", "--workspace", &shop]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(base.join("shop/workspace.leash").is_file());
    assert!(base.join("shop/employees/writer/main.leash").is_file());
    let (code, out, err) = leash(&["new", "--workspace", &shop]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(err.contains("already a workspace"), "{err}");

    let (code, out, err) = leash(&["check", &shop]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.starts_with("ok: workspace shop: 2 member(s), 1 signal(s), 1 between members"),
        "{out}"
    );

    let (code, out, err) = leash(&["test", &shop]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("2 test(s) in 2 member(s), 0 failed"), "{out}");

    // Each member is a program: the command line takes its folder.
    let editor = s(&base.join("shop/employees/editor"));
    let (code, out, err) = leash(&["test", &editor]);
    assert_eq!(code, 0, "{out}{err}");
    let (code, out, _) = leash(&[
        "run",
        &editor,
        "review",
        "draft={\"title\":\"T\",\"words\":3}",
        "--as",
        "editor",
        "--quiet",
        "yes",
    ]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("reviewed: T"), "{out}");

    let (code, out, _) = leash(&["org", &shop]);
    assert_eq!(code, 0);
    assert!(
        out.contains("writer.write -> editor.review (as editor)"),
        "{out}"
    );
    let (_, out, _) = leash(&["org", &shop, "--format", "mermaid"]);
    assert!(
        out.contains("writer__write -- \"draft_ready\" --> editor__review"),
        "{out}"
    );
    let (_, out, _) = leash(&["org", &shop, "--format", "json"]);
    let j: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(j["signals"][0]["name"], "draft_ready");
    let (code, _, err) = leash(&["org", &shop, "--format", "pdf"]);
    assert_eq!(code, 1);
    assert!(err.contains("--format takes"), "{err}");

    // A workspace is no program, and says so.
    let (code, _, err) = leash(&["plan", &shop]);
    assert_eq!(code, 1);
    assert!(err.contains("this is a workspace, not a program"), "{err}");

    // A refusal names the members and the files, and exits 1.
    std::fs::write(
        base.join("shop/employees/editor/main.leash"),
        "use writer { draft_ready, nothing }\n",
    )
    .unwrap();
    let (code, _, err) = leash(&["check", &shop]);
    assert_eq!(code, 1);
    assert!(
        err.contains("employees/editor/main.leash:1")
            && err.contains("declares no signal, type, rubric, fn, rule, trait or lock `nothing`"),
        "{err}"
    );
}

#[test]
fn analyze_takes_a_workspace_and_every_example_has_nothing_against_it() {
    let r = leash::analyze::analyze("examples/org");
    assert_eq!(r.count(leash::analyze::Severity::Error), 0, "{}", r.text());
    let d = tree(
        "analyze",
        &[
            (
                "workspace.leash",
                r#"workspace pair { members: ["a", "b"] }"#,
            ),
            ("a/main.leash", PAIR_A),
            ("b/main.leash", PAIR_B),
        ],
    );
    let r = leash::analyze::analyze(&s(&d));
    assert!(
        r.count(leash::analyze::Severity::Error) >= 1,
        "{}",
        r.text()
    );
    assert!(
        r.text().contains("no member of workspace pair says it"),
        "{}",
        r.text()
    );
}

// ---------------------------------------------------------------------------
// One process for every member

fn call(method: &str, url: &str, body: Option<Value>) -> (u16, Value) {
    let mut req = ureq::request(method, url).timeout(Duration::from_secs(20));
    req = req.set("content-type", "application/json");
    let resp = match body {
        Some(b) => req.send_string(&b.to_string()),
        None => req.call(),
    };
    let resp = match resp {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => r,
        Err(e) => panic!("{url}: {e}"),
    };
    let status = resp.status();
    let text = resp.into_string().unwrap_or_default();
    (
        status,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
    )
}

fn journals(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    v.retain(|p| p.extension().is_some_and(|x| x == "jsonl"));
    v.sort();
    v
}

fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let began = std::time::Instant::now();
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(began.elapsed().as_secs() < 20, "never: {what}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn serve(d: &Path, runs: &Path) -> String {
    std::env::remove_var("LEASH_TOKEN");
    let port = support_port::free_port();
    let ws = leash::workspace::load(&s(d)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let runs = s(runs);
    std::thread::spawn(move || {
        leash::serve::serve_workspace(ws, &runs, &format!("127.0.0.1:{port}"), false).unwrap();
    });
    for _ in 0..200 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    format!("http://127.0.0.1:{port}")
}

#[test]
fn one_process_serves_every_member_and_a_signal_crosses_from_one_to_the_other() {
    let d = pair("serve");
    let runs = dir("serve-runs");
    let url = serve(&d, &runs);

    let (code, org) = call("GET", &format!("{url}/org"), None);
    assert_eq!(code, 200);
    assert_eq!(org["workspace"], "pair");
    let (_, members) = call("GET", &format!("{url}/members"), None);
    assert_eq!(members["members"].as_array().unwrap().len(), 2);
    assert_eq!(
        call("GET", &format!("{url}/members/nobody/runs"), None).0,
        404
    );

    // A signal from outside begins a's workflow, which says one b hears.
    let (code, body) = call(
        "POST",
        &format!("{url}/signals"),
        Some(json!({"signal": "ping", "value": {"text": "hello"}, "as": "owner", "id": "hook-1"})),
    );
    assert_eq!(code, 201, "{body}");
    assert!(
        body["members"]["a"]["begun"][0]["workflow"] == "relay",
        "{body}"
    );
    assert!(
        body["members"].get("b").is_none(),
        "b hears `said`, not `ping`: {body}"
    );
    // The same webhook delivered again is the same signal.
    let (code, again) = call(
        "POST",
        &format!("{url}/signals"),
        Some(json!({"signal": "ping", "value": {"text": "hello"}, "as": "owner", "id": "hook-1"})),
    );
    assert_eq!(code, 200);
    assert_eq!(again["members"]["a"]["duplicate"], true);

    // Each member keeps its own folder of journals.
    let b_runs = runs.join("b");
    let b_run = until("a run of b", || {
        let j = journals(&b_runs);
        (j.len() == 1).then(|| j[0].clone())
    });
    let a_run = until("a run of a", || journals(&runs.join("a")).first().cloned());
    assert!(!runs.join("a").join(b_run.file_name().unwrap()).exists());
    let st = until("b done", || {
        let st = leash::status(&s(&b_run)).ok()?;
        (st["state"] == "done").then_some(st)
    });
    assert_eq!(st["workflow"], "hear");
    assert_eq!(st["origin"]["member"], "a");
    assert_eq!(st["origin"]["signal"], "said");
    assert!(st["origin"]["run"].as_str().unwrap().len() > 3);
    until("a done", || {
        (leash::status(&s(&a_run)).ok()?["state"] == "done").then_some(())
    });
    // The journal of the one that said it tells what it began elsewhere.
    let text = std::fs::read_to_string(&a_run).unwrap();
    let emitted: Value = text
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .find(|e| e["kind"] == "signal.emitted")
        .unwrap();
    assert_eq!(emitted["data"]["to"][0]["member"], "b");
    assert_eq!(
        emitted["data"]["to"][0]["run"],
        b_run.file_stem().unwrap().to_str().unwrap()
    );
    // Each is audited against its own program, in its own folder.
    let a = Program::load(&s(&d.join("a"))).unwrap();
    let b = Program::load(&s(&d.join("b"))).unwrap();
    let (au, bu) = (a.audit(&s(&a_run)).unwrap(), b.audit(&s(&b_run)).unwrap());
    assert!(
        au.problems.is_empty() && au.remaining.is_empty() && au.done == au.planned,
        "{:?}",
        au.problems
    );
    assert!(
        bu.problems.is_empty() && bu.remaining.is_empty() && bu.done == bu.planned,
        "{:?}",
        bu.problems
    );

    // A run begun by hand in a member emits the same way: its own route.
    let (code, started) = call(
        "POST",
        &format!("{url}/members/a/runs"),
        Some(json!({"workflow": "relay", "inputs": {"n": {"text": "by hand"}}, "as": "owner"})),
    );
    assert_eq!(code, 201, "{started}");
    until("a second run of b", || {
        (journals(&b_runs).len() == 2).then_some(())
    });
    // A signal nobody in the workspace knows is refused, and so is a role no
    // member that hears it has.
    assert_eq!(
        call(
            "POST",
            &format!("{url}/signals"),
            Some(json!({"signal": "nope", "value": {}, "as": "owner"}))
        )
        .0,
        404
    );
    assert_eq!(
        call(
            "POST",
            &format!("{url}/signals"),
            Some(json!({"signal": "ping", "value": {"text": "x"}, "as": "nobody"}))
        )
        .0,
        403
    );
}

#[test]
fn a_member_served_alone_hears_only_its_own_program() {
    // Outside the workspace's process nothing else runs to hear it: the
    // signal is on record, and nobody listens in a.
    let d = pair("alone-run");
    let a = Program::load(&s(&d.join("a"))).unwrap();
    let runs = dir("alone-run-runs");
    let journal = s(&runs.join("r1.jsonl"));
    let run = Engine::new(&a, Nothing)
        .journal(&journal)
        .on_spawn(|_| Ok(()))
        .run(
            Some("relay"),
            &json!({"n": {"text": "hi"}}),
            &json!({}),
            "owner",
        )
        .unwrap();
    assert!(matches!(run.outcome, Outcome::Done(_)));
    assert!(std::fs::read_to_string(&journal)
        .unwrap()
        .contains("\"signal.emitted\""));
}

#[test]
fn a_run_waiting_in_one_member_is_woken_by_a_signal_another_member_says() {
    let d = tree(
        "wake",
        &[
            ("workspace.leash", PAIR_WS),
            ("a/main.leash", PAIR_A),
            (
                "b/main.leash",
                r#"
use roles { owner }
use a { said }

workflow waiter() -> Text {
  wait for signal said timeout 1h -> n
  return "got {n?.text ?? "nothing"}"
}
"#,
            ),
        ],
    );
    let runs = dir("wake-runs");
    let url = serve(&d, &runs);
    let (code, started) = call(
        "POST",
        &format!("{url}/members/b/runs"),
        Some(json!({"workflow": "waiter", "inputs": {}, "as": "owner"})),
    );
    assert_eq!(code, 201, "{started}");
    let id = started["id"].as_str().unwrap().to_string();
    until("the run waits", || {
        let (_, st) = call("GET", &format!("{url}/members/b/runs/{id}"), None);
        (st["state"] == "waiting").then_some(())
    });
    // a hears `ping` from outside and says `said`: b's run, which waits for
    // it, takes it and ends.
    let (code, _) = call(
        "POST",
        &format!("{url}/signals"),
        Some(json!({"signal": "ping", "value": {"text": "wake up"}, "as": "owner"})),
    );
    assert_eq!(code, 201);
    let done = until("the run ends", || {
        let (_, st) = call("GET", &format!("{url}/members/b/runs/{id}"), None);
        (st["state"] == "done").then_some(st)
    });
    assert_eq!(done["output"], "got wake up", "{done}");
}

#[test]
fn leash_emit_tells_every_member_that_hears_it_and_each_keeps_its_own_folder() {
    let d = pair("emit");
    let runs = dir("emit-runs");
    let (code, out, err) = leash(&[
        "emit",
        &s(&d),
        "ping",
        "--as",
        "owner",
        "--value",
        "{\"text\":\"x\"}",
        "--runs",
        &s(&runs),
    ]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.starts_with("a:"), "{out}");
    let a_run = until("a run of a", || journals(&runs.join("a")).first().cloned());
    until("it ends", || {
        (leash::status(&s(&a_run)).ok()?["state"] == "done").then_some(())
    });
    assert!(runs.join("a/signals").is_dir());
    assert!(!runs.join("b").exists(), "b hears `said`, not `ping`");
    // A signal no member hears is said so.
    let (code, _, err) = leash(&["emit", &s(&d), "nope", "--as", "owner", "--runs", &s(&runs)]);
    assert_eq!(code, 1);
    assert!(
        err.contains("no member of workspace pair hears a signal `nope`"),
        "{err}"
    );
}

/// Five members in a ring, each with ten fns that call the next member's and
/// a method of its own: read in time. Each member of a ring used to be worked
/// out again for every member that asked for it, and each asking checked the
/// member again, so that this workspace was still being read after ten
/// minutes.
#[test]
fn a_ring_of_five_members_of_ten_fns_each_is_read_in_time() {
    let (n, k) = (5, 10);
    let mut files = vec![(
        "workspace.leash".to_string(),
        format!(
            "workspace w {{ members: [{}] }}\n",
            (0..n)
                .map(|i| format!("\"r{i}\""))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    )];
    for i in 0..n {
        let j = (i + 1) % n;
        let mut lines = vec![
            format!(
                "use r{j} {{ {} }}",
                (0..k)
                    .map(|x| format!("g{j}_{x}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            format!("impl Text {{ fn m{i}(self) -> Text = self.upper }}"),
        ];
        for x in 0..k {
            lines.push(if x < k - 1 {
                format!(
                    "public fn g{i}_{x}(t: Text) -> Text = \"{{t.m{i}()}}{{g{j}_{}(t)}}\"",
                    x + 1
                )
            } else {
                format!("public fn g{i}_{x}(t: Text) -> Text = t.m{i}()")
            });
        }
        if i == 0 {
            lines.push("use roles { owner }".into());
            lines.push("workflow w(t: Text) -> Text { return g0_0(t) }".into());
            lines.push(format!(
                "test \"round\" {{ run w(t: \"hi\") as owner  expect result == \"{}\" }}",
                "HI".repeat(k)
            ));
        }
        files.push((format!("r{i}/main.leash"), lines.join("\n") + "\n"));
    }
    let d = tree_of("ring-of-five", files);
    // Within the deadline `leash_within` kills it at: a bound that holds on
    // a loaded machine, and that the old reading missed by minutes.
    let (code, printed) = leash_within(60, &["test", &s(&d)]);
    assert_eq!(code, 0, "{printed}");
    assert!(
        printed.contains("\n1 test(s) in 5 member(s), 0 failed"),
        "{printed}"
    );
}

/// Three members in a ring, each taking from the next: each carries the
/// methods the code it takes calls, from the member that wrote them, and
/// what comes back round to the member that wrote it is its own.
#[test]
fn a_ring_of_three_members_carries_each_ones_methods() {
    ring_passes(
        "ring-of-three",
        &[
            ("workspace.leash", r#"workspace w { members: ["a", "b", "c"] }"#),
            (
                "a/main.leash",
                "use b { two }\nuse roles { owner }\nimpl Text { fn ax(self) -> Text = \"{self}a\" }\npublic fn one(t: Text) -> Text = t.ax()\nworkflow w(t: Text) -> Text { return two(t) }\ntest \"a\" { run w(t: \"hi\") as owner  expect result == \"hiac\" }\n",
            ),
            ("b/main.leash", "use c { three }\npublic fn two(t: Text) -> Text = three(t)\n"),
            (
                "c/main.leash",
                "use a { one }\nuse roles { owner }\nimpl Text { fn cx(self) -> Text = \"{self}c\" }\npublic fn three(t: Text) -> Text = one(t).cx()\nworkflow v(t: Text) -> Text { return three(t) }\ntest \"c\" { run v(t: \"hi\") as owner  expect result == \"hiac\" }\n",
            ),
        ],
        2,
    );
}

/// A member with an error of its own that has nothing to do with what is
/// taken from it: the member that takes is not refused for it. Code that
/// calls only fns needs nothing of the member's checker; code that calls a
/// method is read by the calls as written when the member does not check.
#[test]
fn a_member_that_does_not_check_still_gives_what_it_makes_public() {
    let d = tree(
        "broken-giver",
        &[
            ("workspace.leash", r#"workspace w { members: ["util", "user"] }"#),
            (
                "util/main.leash",
                "impl Text { fn yell(self) -> Text = \"{self.upper}!\" }\npublic fn helper(s: Text) -> Text = s.upper\npublic fn up(s: Text) -> Text = helper(s)\npublic fn loud(s: Text) -> Text = s.yell()\nworkflow broken() -> Int { return \"x\" }\n",
            ),
            (
                "user/main.leash",
                "use util { up, loud }\nuse roles { owner }\nworkflow w(t: Text) -> Text { return \"{up(t)} {loud(t)}\" }\ntest \"both\" { run w(t: \"hi\") as owner  expect result == \"HI HI!\" }\n",
            ),
        ],
    );
    let user = Program::load(&s(&d.join("user"))).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let results = user.test();
    assert_eq!(results.len(), 1);
    assert!(results[0].failures.is_empty(), "{:?}", results[0].failures);
    // The workspace is refused for util's own error, said of util, and
    // for nothing of user's.
    let errs = refused(&d, "util/main.leash:5");
    assert!(
        errs.iter().all(|e| !e.contains("user/main.leash")),
        "{}",
        errs.join("\n")
    );
}

/// What an editor is told of a name in one member is what that member's
/// checker read: another member checked on the way (for the methods its code
/// calls) leaves nothing of its own reads behind, though its workflow binds
/// a name of the same spelling on the same line of its own first file.
#[test]
fn an_editor_reads_nothing_of_a_member_checked_on_the_way() {
    let d = tree(
        "editor-aside",
        &[
            ("workspace.leash", r#"workspace w { members: ["util", "user"] }"#),
            (
                "util/main.leash",
                "impl Text { fn shout(self) -> Text = self.upper }\npublic fn up(t: Text) -> Text = t.shout()\nworkflow w() -> Int {\n  let x = 1\n  return x\n}\n",
            ),
            (
                "user/main.leash",
                "use util { up }\nuse roles { owner }\nworkflow w(t: Text) -> Text {\n  let x = up(t)\n  return x\n}\n",
            ),
        ],
    );
    let said = leash::names::describe(&d.join("user/main.leash"), 3, 6);
    assert_eq!(said.as_deref(), Some("```leash\nx: Text\n```\na `let`"));
}

/// The files of `only_the_methods_the_code_is_checked_to_call_come_with_it`,
/// with what is added to util and user.
fn checked_calls(util: &str, user: &str) -> Vec<(String, String)> {
    vec![
        (
            "workspace.leash".into(),
            r#"workspace w { members: ["shop", "util", "user"] }"#.into(),
        ),
        ("shop/main.leash".into(), "public type Order { id: Text }\n".into()),
        (
            "util/main.leash".into(),
            format!("use shop {{ Order }}\nfn stamp(t: Text) -> Text = \"#{{t}}\"\nimpl Order {{ fn label(self) -> Text = stamp(self.id) }}\nimpl Text {{ fn label(self) -> Text = self.upper }}\npublic fn up(s: Text) -> Text = s.trim\npublic fn tag(s: Text) -> Text = up(s).label()\n{util}"),
        ),
        (
            "user/main.leash".into(),
            format!("use shop {{ Order }}\nuse util {{ tag }}\nuse roles {{ owner }}\nworkflow w(s: Text) -> Text {{ return tag(s) }}\ntest \"tag\" {{ run w(s: \" hi \") as owner  expect result == \"HI\" }}\n{user}"),
        ),
    ]
}

fn has_fn(ws: &leash::workspace::Workspace, member: &str, name: &str) -> bool {
    ws.member(member)
        .unwrap()
        .program
        .file
        .fns
        .iter()
        .any(|d| is_method(d, name))
}

/// Whether `d` is the method `Type.name` (or the `fn` of that name),
/// whichever member's it is: another member's goes by a name of its own.
fn is_method(d: &leash::ast::FnDecl, key: &str) -> bool {
    d.name == key
        || d.method
            .as_ref()
            .is_some_and(|m| format!("{}.{}", m.of, m.name) == key)
}

/// In a ring, a call is matched to a method by its name, so `up(s).label()`
/// matches `Order`'s `label` as well as `Text`'s. `Order`'s calls a private
/// fn: it is a candidate that cannot cross, and is left out, not refused.
#[test]
fn in_a_ring_a_method_matched_by_name_alone_that_cannot_cross_is_left_out() {
    let d = tree_of(
        "ring-candidate",
        checked_calls("use user { x }\n", "public fn x(s: Text) -> Text = s\n"),
    );
    let ws = passes(&d, "user", 1);
    assert!(!has_fn(&ws, "user", "Order.label"));
    assert!(has_fn(&ws, "user", "Text.label"));
}

/// The same when util does not check, for an error of its own: its code is
/// read by the calls as written, and what cannot cross of that is left out.
#[test]
fn of_a_member_that_does_not_check_a_method_matched_by_name_that_cannot_cross_is_left_out() {
    let d = tree_of(
        "broken-candidate",
        checked_calls("workflow broken() -> Int { return \"x\" }\n", ""),
    );
    let user = Program::load(&s(&d.join("user"))).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let results = user.test();
    assert_eq!(results.len(), 1);
    assert!(results[0].failures.is_empty(), "{:?}", results[0].failures);
    assert!(!user.file.fns.iter().any(|d| is_method(d, "Order.label")));
}

/// A method matched by its name alone, of a type the program writes one of
/// the same name for: `util`'s code calls `util`'s, and the program's code
/// its own.
#[test]
fn in_a_ring_a_method_matched_by_name_alone_and_the_programs_own_each_serve_their_code() {
    let d = tree(
        "ring-own-method",
        &[
            ("workspace.leash", r#"workspace w { members: ["shop", "util", "user"] }"#),
            ("shop/main.leash", "public type Order { id: Text }\n"),
            (
                "util/main.leash",
                "use shop { Order }\nuse user { x }\nimpl Order { fn label(self) -> Text = self.id }\nimpl Text { fn label(self) -> Text = self.upper }\npublic fn up(s: Text) -> Text = s.trim\npublic fn tag(s: Text) -> Text = up(s).label()\n",
            ),
            (
                "user/main.leash",
                "use shop { Order }\nuse util { tag }\nuse roles { owner }\nimpl Order { fn label(self) -> Text = \"mine\" }\npublic fn x(s: Text) -> Text = s\nworkflow w(s: Text) -> Text { return \"{tag(s)} {Order { id: s }.label()}\" }\ntest \"own\" { run w(s: \" hi \") as owner  expect result == \"HI mine\" }\n",
            ),
        ],
    );
    passes(&d, "user", 1);
}

/// When the code that crossed did need a method that was left out, the
/// program is told at the call, with whose method it was and why it stayed.
#[test]
fn a_method_left_out_that_the_code_needs_is_said_at_the_call() {
    let d = tree(
        "ring-left-out",
        &[
            ("workspace.leash", r#"workspace w { members: ["shop", "util", "user"] }"#),
            ("shop/main.leash", "public type Order { id: Text }\n"),
            (
                "util/main.leash",
                "use shop { Order }\nuse user { x }\nfn stamp(t: Text) -> Text = \"#{t}\"\nimpl Order { fn label(self) -> Text = stamp(self.id) }\npublic fn tag(o: Order) -> Text = o.label()\n",
            ),
            (
                "user/main.leash",
                "use shop { Order }\nuse util { tag }\nuse roles { owner }\npublic fn x(s: Text) -> Text = s\nworkflow w(s: Text) -> Text { return tag(Order { id: s }) }\n",
            ),
        ],
    );
    let errs = refused(&d, "left out of what this program takes");
    let said = errs.join("\n");
    assert!(
        said.contains("`util`") && said.contains("left out") && said.contains("`stamp`"),
        "{said}"
    );
}

/// A file of a member read alone (`leash check util/scratch.leash`) takes
/// what its own `use`s say, not what the member's program takes: neither
/// a name the program takes and the file declares itself, nor an error of
/// the program's `use`s.
#[test]
fn a_file_of_a_member_read_alone_takes_what_it_says() {
    let d = tree(
        "scratch",
        &[
            ("workspace.leash", r#"workspace w { members: ["a", "util", "other"] }"#),
            (
                "a/main.leash",
                "public fn f(t: Text) -> Text = t.upper\npublic fn g(t: Text) -> Text = t.lower\n",
            ),
            ("util/main.leash", "use a { f }\npublic fn h(t: Text) -> Text = f(t)\n"),
            (
                "util/scratch.leash",
                "use a { g }\nuse roles { owner }\nfn f(t: Text) -> Text = \"own\"\nworkflow s(t: Text) -> Text { return \"{g(t)} {f(t)}\" }\ntest \"g\" { run s(t: \"HI\") as owner  expect result == \"hi own\" }\n",
            ),
            ("other/main.leash", "use a { nothere }\n"),
            (
                "util/bad.leash",
                "use roles { owner }\nworkflow b() -> Text { return \"b\" }\nuse a { missing }\n",
            ),
            (
                "other/scratch.leash",
                "use a { f }\nuse roles { owner }\nworkflow s(t: Text) -> Text { return f(t) }\ntest \"f\" { run s(t: \"hi\") as owner  expect result == \"HI\" }\n",
            ),
        ],
    );
    for m in ["util", "other"] {
        let p = Program::load(&s(&d.join(m).join("scratch.leash")))
            .unwrap_or_else(|e| panic!("{m}: {}", e.join("\n")));
        let results = p.test();
        assert_eq!(results.len(), 1, "{m}");
        assert!(
            results[0].failures.is_empty(),
            "{m}: {:?}",
            results[0].failures
        );
    }
    // Its own error is said in its own file, at its own line.
    let errs = Program::load(&s(&d.join("util").join("bad.leash")))
        .err()
        .expect("bad.leash takes a name `a` does not declare");
    let said = errs.join("\n");
    assert!(
        said.contains("bad.leash:3") && said.contains("missing"),
        "{said}"
    );
}

/// A member that uses itself is told so, and is read in time.
#[test]
fn a_member_that_uses_itself_is_refused_in_time() {
    let d = tree(
        "self-use",
        &[
            ("workspace.leash", r#"workspace w { members: ["a"] }"#),
            (
                "a/main.leash",
                "use a { f }\npublic fn f(t: Text) -> Text = t.upper\n",
            ),
        ],
    );
    let (code, printed) = leash_within(60, &["check", &s(&d)]);
    assert_ne!(code, 0, "{printed}");
    assert!(
        printed.contains("a member does not use itself"),
        "{printed}"
    );
}

/// Two rings of two that share a member (`a` and `b` use each other, so do
/// `b` and `c`): one ring of three, each member carrying the methods of what
/// it takes.
#[test]
fn two_rings_that_share_a_member_are_read_as_one() {
    ring_passes(
        "two-rings",
        &[
            ("workspace.leash", r#"workspace w { members: ["a", "b", "c"] }"#),
            (
                "a/main.leash",
                "use b { fb }\nuse roles { owner }\nimpl Text { fn ax(self) -> Text = \"{self}a\" }\npublic fn fa(t: Text) -> Text = t.ax()\nworkflow w(t: Text) -> Text { return fb(t) }\ntest \"a\" { run w(t: \"hi\") as owner  expect result == \"hiahic\" }\n",
            ),
            (
                "b/main.leash",
                "use a { fa }\nuse c { fc }\nimpl Text { fn bx(self) -> Text = \"{self}b\" }\npublic fn fb(t: Text) -> Text = \"{fa(t)}{fc(t)}\"\npublic fn fb2(t: Text) -> Text = t.bx()\n",
            ),
            (
                "c/main.leash",
                "use b { fb2 }\nuse roles { owner }\nimpl Text { fn cx(self) -> Text = \"{self}c\" }\npublic fn fc(t: Text) -> Text = t.cx()\nworkflow v(t: Text) -> Text { return fb2(t) }\ntest \"c\" { run v(t: \"hi\") as owner  expect result == \"hib\" }\n",
            ),
        ],
        2,
    );
}

/// `y` and `z` each give `Text` a `shout` and each call it in a public fn;
/// `p` uses both fns. Each `shout` is found by its name alone when `y` and
/// `z` are in a ring with `p`, or do not check.
fn two_shouts(y: &str, z: &str, rest: &str) -> Vec<(String, String)> {
    vec![
        (
            "workspace.leash".into(),
            format!(r#"workspace w {{ members: ["{y}", "{z}", "p"] }}"#),
        ),
        (
            format!("{y}/main.leash"),
            format!("{rest}impl Text {{ fn shout(self) -> Text = \"Y:{{self}}\" }}\npublic fn yell(t: Text) -> Text = t.shout()\n"),
        ),
        (
            format!("{z}/main.leash"),
            format!("{rest}impl Text {{ fn shout(self) -> Text = \"Z:{{self}}\" }}\npublic fn zell(t: Text) -> Text = t.shout()\n"),
        ),
        (
            "p/main.leash".into(),
            format!("use {y} {{ yell }}\nuse {z} {{ zell }}\nuse roles {{ owner }}\npublic fn one() -> Int = 1\nworkflow v(t: Text) -> Text {{ return \"{{yell(t)}} {{zell(t)}}\" }}\ntest \"p\" {{ run v(t: \"hi\") as owner  expect result == \"Y:hi Z:hi\" }}\n"),
        ),
    ]
}

/// Two members that each give `Text` a `shout`, each with code that calls
/// it: in a ring, each one's code calls its own, as with no ring, whatever
/// the members are called. (Once, the second was left out, and `z`'s fn
/// ran `y`'s `shout`.)
#[test]
fn two_members_methods_of_one_name_each_serve_their_own_code() {
    for (y, z) in [("y", "z"), ("zz", "aa")] {
        let d = tree_of(
            &format!("ring-two-shouts-{y}"),
            two_shouts(y, z, "use p { one }\n"),
        );
        passes(&d, "p", 1);
    }
    let d = tree_of("checked-two-shouts", two_shouts("y", "z", ""));
    passes(&d, "p", 1);
}

/// The same of members that do not check, for an error of their own.
#[test]
fn of_members_that_do_not_check_two_methods_of_one_name_each_serve_their_own_code() {
    let d = tree_of(
        "broken-two-shouts",
        two_shouts("y", "z", "workflow broken(n: Int) -> Text { return n }\n"),
    );
    let p = Program::load(&s(&d.join("p"))).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let results = p.test();
    assert_eq!(results.len(), 1);
    assert!(results[0].failures.is_empty(), "{:?}", results[0].failures);
}

/// `a` and `b` use each other; `a`'s `loud` calls `t.shout()`, and `a` gives
/// `Text` a `shout`. Whether `b` writes its own `shout` for `Text` or not,
/// `loud` runs `a`'s, as with no ring.
#[test]
fn in_a_ring_a_method_found_by_name_never_gives_way_to_the_programs_own() {
    let files = |mine: &str| {
        vec![
            ("workspace.leash".to_string(), r#"workspace w { members: ["a", "b"] }"#.to_string()),
            (
                "a/main.leash".to_string(),
                "use b { x }\nimpl Text { fn shout(self) -> Text = \"A:{self}\" }\npublic fn loud(t: Text) -> Text = t.shout()\n".to_string(),
            ),
            (
                "b/main.leash".to_string(),
                format!("use a {{ loud }}\nuse roles {{ owner }}\n{mine}public fn x() -> Int = 1\nworkflow w(t: Text) -> Text {{ return loud(t) }}\ntest \"b\" {{ run w(t: \"hi\") as owner  expect result == \"A:hi\" }}\n"),
            ),
        ]
    };
    let d = tree_of(
        "ring-own-shout",
        files("impl Text { fn shout(self) -> Text = \"B:{self}\" }\n"),
    );
    passes(&d, "b", 1);
    let d = tree_of("ring-their-shout", files(""));
    passes(&d, "b", 1);
}

/// A candidate brings what it calls and names only if it is kept. `a`'s
/// `Text.shout` is found by its name (`c.shout()` says no type); it calls
/// `a`'s `helper`, which `b` declares too, or which calls what `a` keeps
/// private. Nothing `b` uses calls `Text.shout`: `b` is not refused for
/// what it would have brought.
#[test]
fn a_candidate_brings_nothing_unless_it_is_kept() {
    let a = |head: &str, helper: &str, tail: &str| {
        format!("{head}use roles {{ owner }}\npublic type Coin {{ n: Int }}\n{helper}impl Text {{ fn shout(self) -> Text = helper(self) }}\nimpl Coin {{ fn shout(self) -> Text = \"coin {{self.n}}\" }}\npublic fn loud(cs: List<Coin>) -> Text = cs.map(c => c.shout()).join(\",\")\n{tail}")
    };
    // In a ring, `helper` declared by both.
    let d = tree_of(
        "candidate-ring-helper",
        vec![
            ("workspace.leash".into(), r#"workspace w { members: ["a", "b"] }"#.into()),
            (
                "a/main.leash".into(),
                a(
                    "use b { greet }\n",
                    "public fn helper(t: Text) -> Text = t.upper\n",
                    "workflow w(n: Int) -> Text { return greet(n) }\ntest \"ring\" { run w(n: 2) as owner  expect result == \"coin 2\" }\n",
                ),
            ),
            (
                "b/main.leash".into(),
                "use a { loud, Coin }\nuse roles { owner }\nfn helper(n: Int) -> Int = n + 1\npublic fn greet(n: Int) -> Text = loud([Coin { n: n }])\nworkflow v(n: Int) -> Int { return helper(n) }\ntest \"b\" { run v(n: 2) as owner  expect result == 3 }\n".into(),
            ),
        ],
    );
    passes(&d, "a", 1);
    passes(&d, "b", 1);
    // `a` does not check: `helper` declared by both, or calling a private fn.
    for (name, helper, b_helper) in [
        (
            "candidate-broken-helper",
            "public fn helper(t: Text) -> Text = t.upper\n",
            "fn helper(n: Int) -> Int = n + 1\n",
        ),
        (
            "candidate-broken-secret",
            "fn secret(t: Text) -> Text = t.upper\npublic fn helper(t: Text) -> Text = secret(t)\n",
            "fn helper(n: Int) -> Int = n + 1\n",
        ),
    ] {
        let d = tree_of(
            name,
            vec![
                ("workspace.leash".into(), r#"workspace w { members: ["a", "b"] }"#.into()),
                (
                    "a/main.leash".into(),
                    a("", helper, "workflow broken(n: Int) -> Text { return n }\n"),
                ),
                (
                    "b/main.leash".into(),
                    format!("use a {{ loud, Coin }}\nuse roles {{ owner }}\n{b_helper}workflow v(n: Int) -> Text {{ return \"{{helper(n)}} {{loud([Coin {{ n: n }}])}}\" }}\ntest \"b\" {{ run v(n: 2) as owner  expect result == \"3 coin 2\" }}\n"),
                ),
            ],
        );
        let b =
            Program::load(&s(&d.join("b"))).unwrap_or_else(|e| panic!("{name}: {}", e.join("\n")));
        let results = b.test();
        assert_eq!(results.len(), 1, "{name}");
        assert!(
            results[0].failures.is_empty(),
            "{name}: {:?}",
            results[0].failures
        );
        assert!(
            !b.file.fns.iter().any(|d| is_method(d, "Text.shout")),
            "{name}"
        );
    }
}

/// A file of a member read alone, in a ring: what crosses to it and calls
/// back into its own member (`price` calls `util`'s `fmt`) brings that name
/// from the member's files.
#[test]
fn a_file_read_alone_takes_its_own_members_names_that_come_round_a_ring() {
    let d = tree(
        "alone-ring",
        &[
            ("workspace.leash", r#"workspace w { members: ["util", "money"] }"#),
            ("money/main.leash", "use util { fmt }\npublic fn price(n: Int) -> Text = fmt(n)\n"),
            (
                "util/main.leash",
                "use money { price }\nuse roles { owner }\npublic fn fmt(n: Int) -> Text = \"${n}\"\nworkflow w(n: Int) -> Text { return price(n) }\ntest \"u\" { run w(n: 2) as owner  expect result == \"$2\" }\n",
            ),
            (
                "util/scratch.leash",
                "use money { price }\nuse roles { owner }\nworkflow s(n: Int) -> Text { return price(n) }\ntest \"s\" { run s(n: 3) as owner  expect result == \"$3\" }\n",
            ),
        ],
    );
    let p = Program::load(&s(&d.join("util").join("scratch.leash")))
        .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let results = p.test();
    assert_eq!(results.len(), 1);
    assert!(results[0].failures.is_empty(), "{:?}", results[0].failures);
    passes(&d, "util", 2);
}

/// A kept version of a member that a member it uses uses back: the version
/// holds no copy of itself among its members, says which member it is, and
/// reads back as that member rather than as a program that declares that
/// member's names again.
#[test]
fn a_kept_version_of_a_member_in_a_ring_reads_back_as_that_member() {
    let d = tree(
        "kept-ring",
        &[
            ("workspace.leash", r#"workspace w { members: ["a", "b"] }"#),
            (
                "a/main.leash",
                "use b { tag }\nuse roles { owner }\npublic type Order { id: Text }\nworkflow w(id: Text) -> Text { return tag(Order { id: id }) }\n",
            ),
            (
                "b/main.leash",
                "use a { Order }\nimpl Order { fn shout(self) -> Text = self.id.upper }\npublic fn tag(o: Order) -> Text = o.shout()\n",
            ),
        ],
    );
    let program = Program::load(&s(&d.join("a"))).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let runs = dir("kept-ring-runs");
    let journal = s(&runs.join("r1.jsonl"));
    let run = Engine::new(&program, Nothing)
        .journal(&journal)
        .run(Some("w"), &json!({"id": "o-1"}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(run.outcome, Outcome::Done(_)));
    let store = leash::versions::store_of(&journal);
    let tree = store.join(&program.plan).join("tree");
    assert!(tree.join(".members/b/main.leash").is_file());
    assert!(!tree.join(".members/a").exists());
    assert_eq!(
        std::fs::read_to_string(tree.join(".members/.member"))
            .unwrap()
            .trim(),
        "a"
    );
    let old =
        leash::versions::load(&store, &program.plan, &program).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(old.plan, program.plan);
}

/// A method left out is told at the call by the value's type where the
/// program has a method of that name, and with every one left out of that
/// name where it has none; the methods its trait writes out are told too.
#[test]
fn a_method_left_out_is_told_by_its_type_and_with_its_trait() {
    let d = tree(
        "left-out-types",
        &[
            ("workspace.leash", r#"workspace w { members: ["shop", "util", "user"] }"#),
            ("shop/main.leash", "public type Order { id: Text }\n"),
            (
                "util/main.leash",
                "use shop { Order }\nuse user { x }\nfn stamp(t: Text) -> Text = \"#{t}\"\nimpl Order { fn label(self) -> Text = stamp(self.id) }\nimpl Text { fn label(self) -> Text = stamp(self) }\npublic trait Named { fn name(self) -> Text  fn shown(self) -> Text = \"<{self.name()}>\" }\nimpl Named for Text { fn name(self) -> Text = stamp(self) }\npublic fn tag(xs: List<Text>) -> Text = xs.map(x => x.label()).join(\",\")\npublic fn show(xs: List<Text>) -> Text = xs.map(x => x.shown()).join(\",\")\n",
            ),
            (
                "user/main.leash",
                "use shop { Order }\nuse util { tag, show }\nuse roles { owner }\npublic fn x(s: Text) -> Text = s\nworkflow w(s: Text) -> Text { return \"{tag([s])} {show([s])}\" }\n",
            ),
        ],
    );
    let errs = refused(&d, "left out of what this program takes");
    let said = errs.join("\n");
    let label = errs
        .iter()
        .find(|e| e.contains("`.label(...)`"))
        .unwrap_or_else(|| panic!("{said}"));
    assert!(
        label.contains("`util` writes one for `Order`")
            && label.contains("`util` writes one for `Text`"),
        "{said}"
    );
    let shown = errs
        .iter()
        .find(|e| e.contains("`.shown(...)`"))
        .unwrap_or_else(|| panic!("{said}"));
    assert!(shown.contains("`util` writes one for `Text`"), "{said}");
    // With a method of the name in the program, the value's type says which.
    let user = d.join("user/main.leash");
    std::fs::write(
        &user,
        "use shop { Order }\nuse util { tag }\nuse roles { owner }\ntype Box { n: Int }\nimpl Box { fn label(self) -> Text = \"box\" }\npublic fn x(s: Text) -> Text = s\nworkflow w(s: Text) -> Text { return \"{tag([s])} {Box { n: 1 }.label()}\" }\n",
    )
    .unwrap();
    let errs = Program::load(&s(&d.join("user")))
        .err()
        .expect("Text has no label here");
    let said = errs.join("\n");
    assert!(
        said.contains("a Text has no method `label`")
            && said.contains("`util` writes one, left out"),
        "{said}"
    );
}

// ---------------------------------------------------------------------------
// Which method a crossed call reaches: the same with a ring or without

/// What a program answers: the value its workflow gave, or that it was
/// refused, or that its run failed.
#[derive(Debug, Clone, PartialEq)]
enum Answer {
    Gave(String),
    Refused(String),
    Failed(String),
}

impl Answer {
    fn refused(&self) -> bool {
        matches!(self, Answer::Refused(_))
    }
    fn same(&self, other: &Answer) -> bool {
        match (self, other) {
            (Answer::Refused(_), Answer::Refused(_)) => true,
            (a, b) => a == b,
        }
    }
}

/// Reads the program at `path` and runs its workflow `w` with `input`.
fn answer(path: &Path, w: &str, input: Value) -> Answer {
    let program = match Program::load(&s(path)) {
        Ok(p) => p,
        Err(e) => return Answer::Refused(e.join("\n")),
    };
    match Engine::new(&program, Nothing).run(Some(w), &input, &json!({}), "owner") {
        Ok(run) => match run.outcome {
            Outcome::Done(Value::String(v)) => Answer::Gave(v),
            Outcome::Done(v) => Answer::Gave(v.to_string()),
            other => Answer::Failed(format!("{other:?}")),
        },
        Err(e) => Answer::Failed(e),
    }
}

/// A shape of workspace: the libraries the taker `b` uses, each a member of
/// its own, and `b`'s own program, whose workflow `w(t: Text)` is run with
/// `t: "x"`. `want` is what the checked reading, with no ring, answers:
/// `None` when it refuses.
struct Shape {
    name: &'static str,
    libs: &'static [(&'static str, &'static str)],
    b: &'static str,
    want: Option<&'static str>,
}

/// The ways one shape is read: as written (every member checks, no ring),
/// with each library using `b` back (a ring), with each library carrying
/// an error of its own (a member that does not check), both, and each of
/// those with `b`'s program read as one file of `b` alone.
const VARIANTS: [(&str, bool, bool, bool); 8] = [
    ("checked", false, false, false),
    ("ring", true, false, false),
    ("not checking", false, true, false),
    ("ring, not checking", true, true, false),
    ("alone", false, false, true),
    ("alone, ring", true, false, true),
    ("alone, not checking", false, true, true),
    ("alone, ring, not checking", true, true, true),
];

fn read_shape(shape: &Shape, variant: (&str, bool, bool, bool)) -> Answer {
    let (label, ring, broken, alone) = variant;
    let mut files: Vec<(String, String)> = vec![];
    let mut members: Vec<String> = shape.libs.iter().map(|(m, _)| m.to_string()).collect();
    members.push("b".into());
    let list: Vec<String> = members.iter().map(|m| format!("\"{m}\"")).collect();
    files.push((
        "workspace.leash".into(),
        format!("workspace w {{ members: [{}] }}\n", list.join(", ")),
    ));
    for (m, text) in shape.libs {
        let mut t = String::new();
        if ring {
            t.push_str("use b { bb }\n");
        }
        t.push_str(text);
        if broken {
            t.push_str(&format!(
                "\nworkflow broken_{m}(n: Int) -> Text {{ return n }}\n"
            ));
        }
        files.push((format!("{m}/main.leash"), t));
    }
    let own = format!("use roles {{ owner }}\n{}\n", shape.b);
    if alone {
        files.push(("b/main.leash".into(), "public fn bb() -> Int = 1\n".into()));
        files.push(("b/scratch.leash".into(), own));
    } else {
        files.push((
            "b/main.leash".into(),
            format!("{own}public fn bb() -> Int = 1\n"),
        ));
    }
    let name = format!("diff-{}-{}", shape.name, label.replace([',', ' '], "-"));
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    let d = tree(&name, &refs);
    let taker = if alone {
        d.join("b/scratch.leash")
    } else {
        d.join("b")
    };
    answer(&taker, "w", json!({"t": "x"}))
}

const SHAPES: &[Shape] = &[
    // An Optional narrowed by `!= none`: the type the input says is `Text?`.
    Shape {
        name: "narrowed",
        libs: &[(
            "a",
            "impl Text { fn shout(self) -> Text = \"A:\" + self }\npublic fn loud(t: Text?) -> Text = if t != none { t.shout() } else { \"\" }\n",
        )],
        b: "use a { loud }\nimpl Text { fn shout(self) -> Text = \"B:\" + self }\nworkflow w(t: Text) -> Text { return loud(t) + \"/\" + t.shout() }",
        want: Some("A:x/B:x"),
    },
    Shape {
        name: "narrowed-alone",
        libs: &[(
            "a",
            "impl Text { fn shout(self) -> Text = \"A:\" + self }\npublic fn loud(t: Text?) -> Text = if t != none { t.shout() } else { \"\" }\n",
        )],
        b: "use a { loud }\nworkflow w(t: Text) -> Text { return loud(t) }",
        want: Some("A:x"),
    },
    // A lambda's input, whose type nothing writes.
    Shape {
        name: "lambda",
        libs: &[(
            "a",
            "impl Text { fn shout(self) -> Text = \"A\" + self }\npublic fn fa(ts: List<Text>) -> Text = ts.map(x => x.shout()).join(\",\")\n",
        )],
        b: "use a { fa }\nimpl Text { fn shout(self) -> Text = \"B\" + self }\nworkflow w(t: Text) -> Text { return fa([t, t]) + t.shout() }",
        want: Some("Ax,AxBx"),
    },
    // A method that calls another of the same member.
    Shape {
        name: "chained",
        libs: &[(
            "a",
            "impl Text { fn s1(self) -> Text = self.s2() }\nimpl Text { fn s2(self) -> Text = \"A\" + self }\npublic fn fa(t: Text) -> Text = t.s1()\n",
        )],
        b: "use a { fa }\nimpl Text { fn s2(self) -> Text = \"B\" + self }\nworkflow w(t: Text) -> Text { return fa(t) + t.s2() }",
        want: Some("AxBx"),
    },
    // Two members that each give `Text` a `shout`, and `Coin` its own.
    Shape {
        name: "two-types",
        libs: &[
            (
                "a",
                "public type Coin { n: Int }\nimpl Coin { fn shout(self) -> Text = \"coin {self.n}\" }\nfn priv(t: Text) -> Text = t + \"!\"\nimpl Text { fn shout(self) -> Text = priv(self) }\npublic fn fa(cs: List<Coin>) -> Text = cs.map(c => c.shout()).join(\",\")\n",
            ),
            (
                "c",
                "use a { Coin }\nfn priv2(t: Text) -> Text = t + \"?\"\nimpl Text { fn shout(self) -> Text = priv2(self) }\npublic fn fc(cs: List<Coin>) -> Text = cs.map(c => c.shout()).join(\";\")\n",
            ),
        ],
        b: "use a { fa, Coin }\nuse c { fc }\nworkflow w(t: Text) -> Text { return fa([Coin { n: t.len }]) + fc([Coin { n: t.len }]) }",
        want: Some("coin 1coin 1"),
    },
    Shape {
        name: "two-libs",
        libs: &[
            (
                "y",
                "impl Text { fn shout(self) -> Text = \"Y:{self}\" }\npublic fn yell(t: Text) -> Text = t.shout()\n",
            ),
            (
                "z",
                "impl Text { fn shout(self) -> Text = \"Z:{self}\" }\npublic fn zell(t: Text) -> Text = t.shout()\n",
            ),
        ],
        b: "use y { yell }\nuse z { zell }\nworkflow w(t: Text) -> Text { return \"{yell(t)} {zell(t)}\" }",
        want: Some("Y:x Z:x"),
    },
    // A trait's method written out, calling one the type answers with.
    Shape {
        name: "trait-default",
        libs: &[(
            "a",
            "public trait Describe {\n  fn tag(self) -> Text\n  fn describe(self) -> Text = \"<\" + self.tag() + \">\"\n}\nimpl Text { fn tag(self) -> Text = \"A-text\" }\n",
        )],
        b: "use a { Describe }\ntype Lead { n: Int }\nimpl Describe for Lead { fn tag(self) -> Text = \"lead\" }\nimpl Text { fn tag(self) -> Text = \"B-text\" }\nworkflow w(t: Text) -> Text { return Lead { n: 1 }.describe() + t.tag() }",
        want: Some("<lead>B-text"),
    },
    // A method of another member that nothing of it calls here.
    Shape {
        name: "never-taken",
        libs: &[(
            "a",
            "public trait Describe {\n  fn tag(self) -> Text\n  fn describe(self) -> Text = \"<\" + self.tag() + \">\"\n}\nimpl Text { fn tag(self) -> Text = \"A-text\" }\n",
        )],
        b: "use a { Describe }\ntype Lead { n: Int }\nimpl Describe for Lead { fn tag(self) -> Text = \"lead\" }\nworkflow w(t: Text) -> Text { return t.tag() }",
        want: None,
    },
    // An `fn` that takes a type, given this program's.
    Shape {
        name: "generic",
        libs: &[(
            "a",
            "public trait Nick { fn nick(self) -> Text }\npublic fn show<T: Nick>(x: T) -> Text = \"[\" + x.nick() + \"]\"\nimpl Text { fn hello(self) -> Text = \"A\" }\npublic fn hi(t: Text) -> Text = t.hello()\n",
        )],
        b: "use a { show, Nick, hi }\ntype Lead { n: Int }\nimpl Nick for Lead { fn nick(self) -> Text = \"lead\" }\nimpl Text { fn hello(self) -> Text = \"B\" }\nworkflow w(t: Text) -> Text { return show(Lead { n: 1 }) + hi(t) + t.hello() }",
        want: Some("[lead]AB"),
    },
    Shape {
        name: "generic-text",
        libs: &[(
            "a",
            "public trait Nick { fn nick(self) -> Text }\npublic fn show<T: Nick>(x: T) -> Text = \"[\" + x.nick() + \"]\"\n",
        )],
        b: "use a { show, Nick }\nimpl Nick for Text { fn nick(self) -> Text = \"T\" + self }\nworkflow w(t: Text) -> Text { return show(t) }",
        want: Some("[Tx]"),
    },
    // A trait's `impl` for `Text`, by the member that declares the trait.
    Shape {
        name: "trait-text",
        libs: &[(
            "a",
            "public trait Dd { fn dd(self) -> Text }\nimpl Dd for Text { fn dd(self) -> Text = \"A\" + self }\npublic fn fa(t: Text) -> Text = t.dd()\n",
        )],
        b: "use a { fa }\nimpl Text { fn dd(self) -> Text = \"B\" + self }\nworkflow w(t: Text) -> Text { return fa(t) + t.dd() }",
        want: Some("AxBx"),
    },
    // A type of another member, and this program's own method of a name
    // its member gives it too.
    Shape {
        name: "foreign-type",
        libs: &[(
            "a",
            "public type Price { cents: Int }\nimpl Price { fn label(self) -> Text = \"A{self.cents}\" }\npublic fn shown(p: Price) -> Text = p.label()\n",
        )],
        b: "use a { Price, shown }\nimpl Price { fn label(self) -> Text = \"B{self.cents}\" }\nworkflow w(t: Text) -> Text { return shown(Price { cents: t.len }) + Price { cents: t.len }.label() }",
        want: Some("A1B1"),
    },
    Shape {
        name: "foreign-type-method",
        libs: &[(
            "a",
            "public type Price { cents: Int }\nimpl Price { fn label(self) -> Text = \"A{self.cents}\" }\n",
        )],
        b: "use a { Price }\nworkflow w(t: Text) -> Text { return Price { cents: t.len }.label() }",
        want: Some("A1"),
    },
    // An `impl` for a type that takes types, by a member that does not
    // declare it.
    Shape {
        name: "generic-type",
        libs: &[
            ("p", "public type Page<T> { items: List<T> }\n"),
            (
                "q",
                "use p { Page }\nimpl<T> Page<T> { fn size(self) -> Int = self.items.len }\npublic fn f(pg: Page<Int>) -> Int = pg.size()\n",
            ),
        ],
        b: "use q { f }\nuse p { Page }\nworkflow w(t: Text) -> Text { return \"{f(Page { items: [1, 2] })}\" }",
        want: Some("2"),
    },
    // What a method calls is private: it cannot cross.
    Shape {
        name: "private",
        libs: &[(
            "a",
            "fn priv(t: Text) -> Text = t + \"!\"\nimpl Text { fn shout(self) -> Text = priv(self) }\npublic fn loud(t: Text) -> Text = t.shout()\n",
        )],
        b: "use a { loud }\nworkflow w(t: Text) -> Text { return loud(t) }",
        want: None,
    },
    // A rule.
    Shape {
        name: "rule",
        libs: &[(
            "a",
            "public fn h(t: Text) -> Text = t + \"!\"\nimpl Text { fn shout(self) -> Text = h(self) }\npublic rule loudish(t: Text) = t.shout().len > 2\n",
        )],
        b: "use a { loudish }\nimpl Text { fn shout(self) -> Text = \"BBBB\" + self }\nworkflow w(t: Text) -> Text { return if loudish(t) { \"loud\" } else { \"quiet\" } }",
        want: Some("quiet"),
    },
    // Inside `fn show<T: Tagged>(x: T)`, `x.tag()` is the trait's `tag`
    // for the type it is given, and nothing else (SPEC §5): never an
    // inherent `tag` of that type, in the member that wrote `show`, in
    // another member, or in the program that calls it.
    Shape {
        name: "bound-inherent-author",
        libs: &[(
            "a",
            "public trait Tagged {\n  fn tag(self) -> Text\n}\nimpl Text { fn tag(self) -> Text = \"A-inherent\" }\npublic fn show<T: Tagged>(x: T) -> Text = x.tag()\npublic fn direct(t: Text) -> Text = t.tag()\n",
        )],
        b: "use a { Tagged, show, direct }\nimpl Tagged for Text { fn tag(self) -> Text = \"B-trait\" }\nworkflow w(t: Text) -> Text { return show(t) + \"|\" + direct(t) + \"|\" + t.tag() }",
        want: Some("B-trait|A-inherent|B-trait"),
    },
    Shape {
        name: "bound-inherent-other",
        libs: &[
            ("a", "public trait Tagged {\n  fn tag(self) -> Text\n}\npublic fn show<T: Tagged>(x: T) -> Text = x.tag()\n"),
            (
                "c",
                "impl Text { fn tag(self) -> Text = \"C-inherent\" }\npublic fn cc(t: Text) -> Text = t.tag()\n",
            ),
        ],
        b: "use a { Tagged, show }\nuse c { cc }\nimpl Tagged for Text { fn tag(self) -> Text = \"B-trait\" }\nworkflow w(t: Text) -> Text { return show(t) + \"|\" + cc(t) }",
        want: Some("B-trait|C-inherent"),
    },
    Shape {
        name: "bound-inherent-taker",
        libs: &[(
            "a",
            "public trait Loud { fn shout(self) -> Text }\nimpl Loud for Text { fn shout(self) -> Text = \"A-trait:\" + self }\npublic fn ga<T: Loud>(x: T) -> Text = x.shout()\n",
        )],
        b: "use a { Loud, ga }\nimpl Text { fn shout(self) -> Text = \"B-inherent:\" + self }\nfn g<T: Loud>(x: T) -> Text = x.shout()\nworkflow w(t: Text) -> Text { return g(t) + \"|\" + ga(t) + \"|\" + t.shout() }",
        want: Some("A-trait:x|A-trait:x|B-inherent:x"),
    },
    // A type of the member, which comes with an inherent `tag`.
    Shape {
        name: "bound-type-inherent",
        libs: &[(
            "a",
            "public trait Tagged {\n  fn tag(self) -> Text\n}\npublic type Price { cents: Int }\nimpl Price { fn tag(self) -> Text = \"A-inherent\" }\npublic fn show<T: Tagged>(x: T) -> Text = x.tag()\npublic fn direct(p: Price) -> Text = p.tag()\n",
        )],
        b: "use a { Tagged, show, Price, direct }\nimpl Tagged for Price { fn tag(self) -> Text = \"B-trait\" }\nfn mine<T: Tagged>(x: T) -> Text = x.tag()\nworkflow w(t: Text) -> Text { let p = Price { cents: t.len }\n  return show(p) + \"|\" + direct(p) + \"|\" + p.tag() + \"|\" + mine(p) }",
        want: Some("B-trait|A-inherent|B-trait|B-trait"),
    },
    // A trait's default beside the inherent method its type comes with:
    // refused, as in one program.
    Shape {
        name: "bound-default-beside-inherent",
        libs: &[(
            "a",
            "public trait Tagged {\n  fn name(self) -> Text\n  fn tag(self) -> Text = \"default:\" + self.name()\n}\npublic type Price { cents: Int }\nimpl Price { fn tag(self) -> Text = \"A-inherent\" }\npublic fn show<T: Tagged>(x: T) -> Text = x.tag()\n",
        )],
        b: "use a { Tagged, Price, show }\nimpl Tagged for Price { fn name(self) -> Text = \"B\" }\nworkflow w(t: Text) -> Text { let p = Price { cents: t.len }\n  return show(p) + \"|\" + p.tag() }",
        want: None,
    },
    // Beside one that is only another member's code's own: each keeps its.
    Shape {
        name: "bound-default-beside-another-members",
        libs: &[
            ("a", "public trait Tagged {\n  fn name(self) -> Text\n  fn tag(self) -> Text = \"default:\" + self.name()\n}\npublic fn show<T: Tagged>(x: T) -> Text = x.tag()\n"),
            (
                "c",
                "impl Text { fn tag(self) -> Text = \"C-inherent\" }\npublic fn cc(t: Text) -> Text = t.tag()\n",
            ),
        ],
        b: "use a { Tagged, show }\nuse c { cc }\nimpl Tagged for Text { fn name(self) -> Text = \"B\" }\nworkflow w(t: Text) -> Text { return show(t) + \"|\" + cc(t) + \"|\" + t.tag() }",
        want: Some("default:B|C-inherent|default:B"),
    },
    // A default written out for the type, beside the author's inherent
    // one of another name it calls.
    Shape {
        name: "bound-default-author-inherent",
        libs: &[(
            "a",
            "public trait Tagged {\n  fn name(self) -> Text\n  fn tag(self) -> Text = \"default:\" + self.name()\n}\nimpl Text { fn tag(self) -> Text = \"A-inherent\" }\npublic fn show<T: Tagged>(x: T) -> Text = x.tag()\n",
        )],
        b: "use a { Tagged, show }\nimpl Tagged for Text { fn name(self) -> Text = \"B\" }\nworkflow w(t: Text) -> Text { return show(t) + \"|\" + t.tag() }",
        want: Some("default:B|default:B"),
    },
    // A default's `self` is the type: what it asks of the trait is the
    // `impl`'s, beside an inherent one of the name where the trait is.
    Shape {
        name: "bound-default-calls-trait",
        libs: &[(
            "a",
            "public trait Tagged {\n  fn name(self) -> Text\n  fn tag(self) -> Text = \"default:\" + self.name()\n}\nimpl Text { fn name(self) -> Text = \"A-name\" }\npublic fn show<T: Tagged>(x: T) -> Text = x.tag()\npublic fn nm(t: Text) -> Text = t.name()\n",
        )],
        b: "use a { Tagged, show, nm }\nimpl Tagged for Text { fn name(self) -> Text = \"B\" }\nworkflow w(t: Text) -> Text { return show(t) + \"|\" + nm(t) + \"|\" + t.tag() + \"|\" + t.name() }",
        want: Some("default:B|A-name|default:B|B"),
    },
    // Where the type of the receiver is said by a `T` that is not the
    // value's own: a list, an optional, a field of a type that takes types,
    // what an `fn` that takes a type gives, and another such `fn` called.
    Shape {
        name: "bound-containers",
        libs: &[(
            "a",
            "public trait Tagged {\n  fn tag(self) -> Text\n}\npublic type Box<T> { item: T }\nimpl Text { fn tag(self) -> Text = \"A\" }\npublic fn pick<T>(x: T) -> T = x\npublic fn all<T: Tagged>(xs: List<T>) -> Text = xs.map(x => x.tag()).join(\",\")\npublic fn maybe<T: Tagged>(x: T?) -> Text = x?.tag() ?? \"none\"\npublic fn unbox<T: Tagged>(b: Box<T>) -> Text = b.item.tag()\npublic fn via<T: Tagged>(x: T) -> Text = pick(x).tag()\npublic fn outer<T: Tagged>(x: T) -> Text = all([x]) + via(x)\npublic fn direct(t: Text) -> Text = pick(t).tag() + [t].map(x => x.tag()).join(\"\")\n",
        )],
        b: "use a { Tagged, Box, pick, all, maybe, unbox, via, outer, direct }\nimpl Tagged for Text { fn tag(self) -> Text = \"B\" }\nworkflow w(t: Text) -> Text { return [all([t, t]), maybe(t), unbox(Box { item: t }), via(t), outer(t), direct(t), pick(t).tag()].join(\"|\") }",
        want: Some("B,B|B|B|B|BB|AA|B"),
    },
];

/// The differential: a ring, a member that does not check, or a file read
/// alone never gives a program another answer than the checked reading with
/// no ring gives. It may refuse where that one does not; it never runs
/// something else.
#[test]
fn a_ring_or_a_member_that_does_not_check_never_changes_what_a_call_reaches() {
    let mut wrong = vec![];
    for shape in SHAPES {
        let base = read_shape(shape, VARIANTS[0]);
        match (&base, shape.want) {
            (Answer::Gave(v), Some(w)) if v == w => {}
            (Answer::Refused(_), None) => {}
            _ => wrong.push(format!(
                "{}: checked, no ring: {base:?}, and it should be {:?}",
                shape.name, shape.want
            )),
        }
        for variant in &VARIANTS[1..] {
            let got = read_shape(shape, *variant);
            if !(got.refused() || got.same(&base)) {
                wrong.push(format!(
                    "{}: {}: {got:?}, where checked with no ring: {base:?}",
                    shape.name, variant.0
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// The workspaces two reviews found a crossed call reaching the wrong method
/// in, or refused for no reason: each with what it must answer. A program
/// that may be refused is marked; none may answer anything else.
type Probe = (&'static str, &'static [(&'static str, &'static str)]);
const PROBES: &[Probe] = &[
        ("t1", &[
            ("a/main.leash", "public trait Describe {\n  fn tag(self) -> Text\n  fn describe(self) -> Text = \"<\" + self.tag() + \">\"\n}\nimpl Text { fn tag(self) -> Text = \"A-text\" }\n"),
            ("b/main.leash", "use a { Describe }\nuse roles { owner }\ntype Lead { n: Int }\nimpl Describe for Lead { fn tag(self) -> Text = \"lead\" }\nimpl Text { fn tag(self) -> Text = \"B-text\" }\nworkflow w(t: Text) -> Text { return Lead { n: 1 }.describe() + t.tag() }\ntest \"b\" { run w(t: \"x\") as owner  expect result == \"<lead>B-text\" }\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\"] }\n"),
        ]),
        ("t2", &[
            ("a/main.leash", "public trait Describe {\n  fn tag(self) -> Text\n  fn describe(self) -> Text = \"<\" + self.tag() + \">\"\n}\nimpl Text { fn tag(self) -> Text = \"A-text\" }\n"),
            ("b/main.leash", "use a { Describe }\nuse roles { owner }\ntype Lead { n: Int }\nimpl Describe for Lead { fn tag(self) -> Text = \"lead\" }\nworkflow w(t: Text) -> Text { return t.tag() }\ntest \"b\" { run w(t: \"x\") as owner  expect result == \"A-text\" }\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\"] }\n"),
        ]),
        ("t3", &[
            ("a/main.leash", "use c { cc }\nfn priv(t: Text) -> Text = t + \"!\"\nimpl Text { fn shout(self) -> Text = priv(self) }\npublic fn loud(t: Text) -> Text = t.shout()\n"),
            ("b/main.leash", "use a { loud }\nuse roles { owner }\npublic fn bb() -> Int = 1\nworkflow w(t: Text) -> Text { return loud(t) }\ntest \"b\" { run w(t: \"x\") as owner  expect result == \"x!\" }\n"),
            ("c/main.leash", "use b { bb }\npublic fn cc() -> Int = bb()\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\", \"c\"] }\n"),
        ]),
        ("t4", &[
            ("a/main.leash", "use b { bb }\npublic type Coin { n: Int }\nimpl Coin { fn shout(self) -> Text = \"coin {self.n}\" }\nfn priv(t: Text) -> Text = t + \"!\"\nimpl Text { fn shout(self) -> Text = priv(self) }\npublic fn fa(cs: List<Coin>) -> Text = cs.map(c => c.shout()).join(\",\")\n"),
            ("b/main.leash", "use a { fa, Coin }\nuse c { fc }\nuse roles { owner }\npublic fn bb() -> Int = 1\nworkflow w(n: Int) -> Text { return fa([Coin { n: n }]) + fc([Coin { n: n }]) }\ntest \"b\" { run w(n: 2) as owner  expect result == \"coin 2coin 2\" }\n"),
            ("c/main.leash", "use b { bb }\nuse a { Coin }\nfn priv2(t: Text) -> Text = t + \"?\"\nimpl Text { fn shout(self) -> Text = priv2(self) }\npublic fn fc(cs: List<Coin>) -> Text = cs.map(c => c.shout()).join(\";\")\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\", \"c\"] }\n"),
        ]),
        ("t4n", &[
            ("a/main.leash", "public type Coin { n: Int }\nimpl Coin { fn shout(self) -> Text = \"coin {self.n}\" }\nfn priv(t: Text) -> Text = t + \"!\"\nimpl Text { fn shout(self) -> Text = priv(self) }\npublic fn fa(cs: List<Coin>) -> Text = cs.map(c => c.shout()).join(\",\")\n"),
            ("b/main.leash", "use a { fa, Coin }\nuse c { fc }\nuse roles { owner }\npublic fn bb() -> Int = 1\nworkflow w(n: Int) -> Text { return fa([Coin { n: n }]) + fc([Coin { n: n }]) }\ntest \"b\" { run w(n: 2) as owner  expect result == \"coin 2coin 2\" }\n"),
            ("c/main.leash", "use a { Coin }\nfn priv2(t: Text) -> Text = t + \"?\"\nimpl Text { fn shout(self) -> Text = priv2(self) }\npublic fn fc(cs: List<Coin>) -> Text = cs.map(c => c.shout()).join(\";\")\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\", \"c\"] }\n"),
        ]),
        ("t5", &[
            ("a/main.leash", "use b { bb }\npublic fn h(t: Text) -> Text = t + \"!\"\nimpl Text { fn shout(self) -> Text = h(self) }\npublic rule loudish(t: Text) = t.shout().len > 2\n"),
            ("b/main.leash", "use a { loudish }\nuse roles { owner }\npublic fn bb() -> Int = 1\nworkflow w(t: Text) -> Bool { return loudish(t) }\ntest \"b\" { run w(t: \"xy\") as owner  expect result == true }\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\"] }\n"),
        ]),
        ("t6", &[
            ("a/main.leash", "public fn h(t: Text) -> Text = t + \"!\"\nimpl Text { fn shout(self) -> Text = h(self) }\nimpl Text { fn whisper(self) -> Text = self.lower }\npublic fn fa(ts: List<Text>) -> Text = ts.map(t => t.shout()).join(\",\")\npublic fn fw(t: Text) -> Text = if t.len > 100 { t.whisper() } else { t }\n"),
            ("b/main.leash", "use a { fa, fw }\nuse roles { owner }\nworkflow w(t: Text) -> Text { return fa([t, t]) + fw(t) }\ntest \"b\" { run w(t: \"X\") as owner  expect result == \"X!,X!X\" }\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\"] }\n"),
        ]),
        ("t7", &[
            ("money/main.leash", "use util { fmt }\npublic fn price(n: Int) -> Text = fmt(n)\n"),
            ("util/main.leash", "use money { price }\nuse roles { owner }\nimpl Text { fn shout(self) -> Text = \"M\" + self }\npublic fn fmt(n: Int) -> Text = \"{n}\".shout()\nworkflow w(n: Int) -> Text { return price(n) }\ntest \"u\" { run w(n: 2) as owner  expect result == \"M2\" }\n"),
            ("util/scratch.leash", "use money { price }\nuse roles { owner }\nimpl Text { fn shout(self) -> Text = \"S\" + self }\nworkflow s(n: Int) -> Text { return price(n) }\ntest \"s\" { run s(n: 3) as owner  expect result == \"S3\" }\n"),
            ("workspace.leash", "workspace w { members: [\"util\", \"money\"] }\n"),
        ]),
        ("t8", &[
            ("k/main.leash", "use m { mm }\nimpl Text { fn shout(self) -> Text = \"K\" + self }\npublic fn fk(t: Text) -> Text = t.shout()\n"),
            ("m/main.leash", "use k { fk }\nuse n { fn1 }\nuse roles { owner }\npublic fn mm() -> Int = 1\nworkflow w(t: Text) -> Text { return fk(t) + fn1(t) }\ntest \"m\" { run w(t: \"x\") as owner  expect result == \"KxNx\" }\n"),
            ("n/main.leash", "impl Text { fn shout(self) -> Text = \"N\" + self }\npublic fn fn1(t: Text) -> Text = t.shout()\n"),
            ("workspace.leash", "workspace w { members: [\"k\", \"m\", \"n\"] }\n"),
        ]),
        ("t9", &[
            ("a/main.leash", "use b { bb }\nimpl Text { fn shout(self) -> Text = \"A:\" + self }\npublic fn loud(t: Text?) -> Text = if t != none { t.shout() } else { \"\" }\n"),
            ("b/main.leash", "use a { loud }\nuse roles { owner }\npublic fn bb() -> Int = 1\nimpl Text { fn shout(self) -> Text = \"B:\" + self }\nworkflow w(t: Text) -> Text { return loud(t) }\ntest \"b\" { run w(t: \"x\") as owner  expect result == \"B:x\" }\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\"] }\n"),
        ]),
        ("t9b", &[
            ("a/main.leash", "use b { bb }\nimpl Text { fn shout(self) -> Text = \"A:\" + self }\npublic fn loud(t: Text?) -> Text = if t != none { t.shout() } else { \"\" }\n"),
            ("b/main.leash", "use a { loud }\nuse roles { owner }\npublic fn bb() -> Int = 1\nworkflow w(t: Text) -> Text { return loud(t) }\ntest \"b\" { run w(t: \"x\") as owner  expect result == \"A:x\" }\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\"] }\n"),
        ]),
        ("t9n", &[
            ("a/main.leash", "impl Text { fn shout(self) -> Text = \"A:\" + self }\npublic fn loud(t: Text?) -> Text = if t != none { t.shout() } else { \"\" }\n"),
            ("b/main.leash", "use a { loud }\nuse roles { owner }\npublic fn bb() -> Int = 1\nimpl Text { fn shout(self) -> Text = \"B:\" + self }\nworkflow w(t: Text) -> Text { return loud(t) }\ntest \"b\" { run w(t: \"x\") as owner  expect result == \"B:x\" }\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\"] }\n"),
        ]),
        ("r1", &[
            ("a/main.leash", "public type Price { cents: Int }\nimpl Price { fn label(self) -> Text = \"A{self.cents}\" }\n"),
            ("b/main.leash", "use a { Price }\nuse roles { owner }\nimpl Price { fn label(self) -> Text = \"B{self.cents}\" }\nworkflow w(n: Int) -> Text { return Price { cents: n }.label() }\ntest \"b\" { run w(n: 2) as owner  expect result == \"B2\" }\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\"] }\n"),
        ]),
        ("p1", &[
            ("a/main.leash", "use b { greet }\nuse roles { owner }\npublic type Coin { n: Int }\npublic fn helper(t: Text) -> Text = t.upper\nimpl Text { fn shout(self) -> Text = helper(self) }\nimpl Coin { fn shout(self) -> Text = \"coin {self.n}\" }\npublic fn loud(cs: List<Coin>) -> Text = cs.map(c => c.shout()).join(\",\")\nworkflow w(n: Int) -> Text { return greet(n) }\ntest \"ring\" { run w(n: 2) as owner  expect result == \"coin 2\" }\n"),
            ("b/main.leash", "use a { loud, Coin }\nuse roles { owner }\nfn helper(n: Int) -> Int = n + 1\npublic fn greet(n: Int) -> Text = loud([Coin { n: n }])\nworkflow v(n: Int) -> Int { return helper(n) }\ntest \"b\" { run v(n: 2) as owner  expect result == 3 }\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\"] }\n"),
        ]),
        ("p1c", &[
            ("a/main.leash", "use b { greet }\nuse roles { owner }\npublic type Coin { n: Int }\npublic fn helper(t: Text) -> Text = t.upper\n\nimpl Coin { fn shout(self) -> Text = \"coin {self.n}\" }\npublic fn loud(cs: List<Coin>) -> Text = cs.map(c => c.shout()).join(\",\")\nworkflow w(n: Int) -> Text { return greet(n) }\ntest \"ring\" { run w(n: 2) as owner  expect result == \"coin 2\" }\n"),
            ("b/main.leash", "use a { loud, Coin }\nuse roles { owner }\nfn helper(n: Int) -> Int = n + 1\npublic fn greet(n: Int) -> Text = loud([Coin { n: n }])\nworkflow v(n: Int) -> Int { return helper(n) }\ntest \"b\" { run v(n: 2) as owner  expect result == 3 }\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\"] }\n"),
        ]),
        ("p2", &[
            ("a/main.leash", "use roles { owner }\npublic type Coin { n: Int }\npublic fn helper(t: Text) -> Text = t.upper\nimpl Text { fn shout(self) -> Text = helper(self) }\nimpl Coin { fn shout(self) -> Text = \"coin {self.n}\" }\npublic fn loud(cs: List<Coin>) -> Text = cs.map(c => c.shout()).join(\",\")\nworkflow broken(n: Int) -> Text { return n }\n"),
            ("b/main.leash", "use a { loud, Coin }\nuse roles { owner }\nfn helper(n: Int) -> Int = n + 1\nworkflow v(n: Int) -> Text { return \"{helper(n)} {loud([Coin { n: n }])}\" }\ntest \"b\" { run v(n: 2) as owner  expect result == \"3 coin 2\" }\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\"] }\n"),
        ]),
        ("p3", &[
            ("a/main.leash", "use roles { owner }\npublic type Coin { n: Int }\nfn secret(t: Text) -> Text = t.upper\npublic fn helper(t: Text) -> Text = secret(t)\nimpl Text { fn shout(self) -> Text = helper(self) }\nimpl Coin { fn shout(self) -> Text = \"coin {self.n}\" }\npublic fn loud(cs: List<Coin>) -> Text = cs.map(c => c.shout()).join(\",\")\nworkflow broken(n: Int) -> Text { return n }\n"),
            ("b/main.leash", "use a { loud, Coin }\nuse roles { owner }\nfn hh(n: Int) -> Int = n + 1\nworkflow v(n: Int) -> Text { return \"{hh(n)} {loud([Coin { n: n }])}\" }\ntest \"b\" { run v(n: 2) as owner  expect result == \"3 coin 2\" }\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\"] }\n"),
        ]),
        ("p4", &[
            ("p/main.leash", "use y { yell }\nuse z { zell }\nuse roles { owner }\nworkflow v(t: Text) -> Text { return \"{yell(t)} {zell(t)}\" }\ntest \"p\" { run v(t: \"hi\") as owner  expect result == \"Y:hi Z:hi\" }\n"),
            ("workspace.leash", "workspace w { members: [\"y\", \"z\", \"p\"] }\n"),
            ("y/main.leash", "use roles { owner }\nimpl Text { fn shout(self) -> Text = \"Y:{self}\" }\npublic fn yell(t: Text) -> Text = t.shout()\nworkflow broken(n: Int) -> Text { return n }\n"),
            ("z/main.leash", "use roles { owner }\nimpl Text { fn shout(self) -> Text = \"Z:{self}\" }\npublic fn zell(t: Text) -> Text = t.shout()\nworkflow broken(n: Int) -> Text { return n }\n"),
        ]),
        ("p5", &[
            ("money/main.leash", "use util { fmt }\npublic fn price(n: Int) -> Text = fmt(n)\n"),
            ("util/main.leash", "use money { price }\nuse roles { owner }\npublic fn fmt(n: Int) -> Text = \"${n}\"\nworkflow w(n: Int) -> Text { return price(n) }\ntest \"u\" { run w(n: 2) as owner  expect result == \"$2\" }\n"),
            ("util/scratch.leash", "use money { price }\nuse roles { owner }\nworkflow s(n: Int) -> Text { return price(n) }\ntest \"s\" { run s(n: 3) as owner  expect result == \"$3\" }\n"),
            ("workspace.leash", "workspace w { members: [\"util\", \"money\"] }\n"),
        ]),
        ("p6", &[
            ("p/main.leash", "use y { yell }\nuse z { zell }\nuse roles { owner }\npublic fn one() -> Int = 1\nworkflow v(t: Text) -> Text { return \"{yell(t)} {zell(t)}\" }\ntest \"p\" { run v(t: \"hi\") as owner  expect result == \"Y:hi Z:hi\" }\n"),
            ("workspace.leash", "workspace w { members: [\"y\", \"z\", \"p\"] }\n"),
            ("y/main.leash", "use p { one }\nimpl Text { fn shout(self) -> Text = \"Y:{self}\" }\npublic fn yell(t: Text) -> Text = t.shout()\n"),
            ("z/main.leash", "use p { one }\nimpl Text { fn shout(self) -> Text = \"Z:{self}\" }\npublic fn zell(t: Text) -> Text = t.shout()\n"),
        ]),
        ("p7", &[
            ("money/main.leash", "public fn fmt(n: Int) -> Text = \"${n}\"\npublic type Price { c: Int }\nimpl Price { fn label(self) -> Text = fmt(self.c) }\n"),
            ("util/main.leash", "use money { fmt }\nfn x() -> Text = fmt(1)\n"),
            ("util/scratch.leash", "\n\nuse money { Pryce }\nuse roles { owner }\nworkflow s(n: Int) -> Text { return Price { c: n }.label() }\ntest \"s\" { run s(n: 3) as owner  expect result == \"$3\" }\n"),
            ("workspace.leash", "workspace w { members: [\"util\", \"money\"] }\n"),
        ]),
        ("p8", &[
            ("a/main.leash", "public type Page<T> { items: List<T> }\n"),
            ("b/main.leash", "use a { Page }\nimpl<T> Page<T> { fn size(self) -> Int = self.items.len }\npublic fn f(p: Page<Int>) -> Int = p.size()\n"),
            ("c/main.leash", "use b { f }\nuse roles { owner }\nworkflow w(n: Int) -> Int { return f(Page { items: [n, n] }) }\ntest \"c\" { run w(n: 2) as owner  expect result == 2 }\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\", \"c\"] }\n"),
        ]),
        ("p9", &[
            ("a/main.leash", "impl Text { fn shout(self) -> Text = \"A:{self}\" }\npublic fn loud(t: Text) -> Text = t.shout()\n"),
            ("b/main.leash", "use a { loud }\nuse roles { owner }\nimpl Text { fn shout(self) -> Text = \"B:{self}\" }\npublic fn x() -> Int = 1\nworkflow w(t: Text) -> Text { return loud(t) }\ntest \"b\" { run w(t: \"hi\") as owner  expect result == \"A:hi\" }\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\"] }\n"),
        ]),
        ("ro", &[
            ("a/main.leash", "use b { tag }\nuse roles { owner }\npublic type Order { id: Text }\nworkflow w(id: Text) -> Text { return tag(Order { id: id }) }\ntest \"ring\" { run w(id: \"o-1\") as owner  expect result == \"O-1\" }\n"),
            ("b/main.leash", "use a { Order }\nimpl Order { fn shout(self) -> Text = self.id.upper }\npublic fn tag(o: Order) -> Text = o.shout()\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\"] }\n"),
        ]),
        // Trait-bound receivers (SPEC §5): the trait's method, whatever
        // inherent one of the name the type has where.
        ("g1", &[
            ("a/main.leash", "public trait Tagged {\n  fn tag(self) -> Text\n}\nimpl Text { fn tag(self) -> Text = \"A-inherent\" }\npublic fn show<T: Tagged>(x: T) -> Text = x.tag()\n"),
            ("b/main.leash", "use a { Tagged, show }\nuse roles { owner }\nimpl Tagged for Text { fn tag(self) -> Text = \"B-trait\" }\nworkflow w(t: Text) -> Text { return show(t) }\ntest \"b\" { run w(t: \"x\") as owner  expect result == \"B-trait\" }\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\"] }\n"),
        ]),
        ("g1n", &[
            ("a/main.leash", "public trait Tagged {\n  fn tag(self) -> Text\n}\npublic fn show<T: Tagged>(x: T) -> Text = x.tag()\n"),
            ("b/main.leash", "use a { Tagged, show }\nuse roles { owner }\nimpl Tagged for Text { fn tag(self) -> Text = \"B-trait\" }\nworkflow w(t: Text) -> Text { return show(t) }\ntest \"b\" { run w(t: \"x\") as owner  expect result == \"B-trait\" }\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\"] }\n"),
        ]),
        ("g4", &[
            ("a/main.leash", "public trait Tagged {\n  fn tag(self) -> Text\n}\npublic type Price { cents: Int }\nimpl Price { fn tag(self) -> Text = \"A-inherent\" }\npublic fn show<T: Tagged>(x: T) -> Text = x.tag()\npublic fn direct(p: Price) -> Text = p.tag()\n"),
            ("b/main.leash", "use a { Tagged, show, Price, direct }\nuse roles { owner }\nimpl Tagged for Price { fn tag(self) -> Text = \"B-trait\" }\nworkflow w(c: Int) -> Text { let p = Price { cents: c }\n  return show(p) + \"|\" + direct(p) + \"|\" + p.tag() }\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\"] }\n"),
        ]),
        ("g4r", &[
            ("a/main.leash", "use b { ping }\npublic trait Tagged {\n  fn tag(self) -> Text\n}\npublic type Price { cents: Int }\nimpl Price { fn tag(self) -> Text = \"A-inherent\" }\npublic fn show<T: Tagged>(x: T) -> Text = x.tag()\npublic fn direct(p: Price) -> Text = p.tag()\n"),
            ("b/main.leash", "use a { Tagged, show, Price, direct }\nuse roles { owner }\nimpl Tagged for Price { fn tag(self) -> Text = \"B-trait\" }\nworkflow w(c: Int) -> Text { let p = Price { cents: c }\n  return show(p) + \"|\" + direct(p) + \"|\" + p.tag() }\npublic signal ping: Int\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\"] }\n"),
        ]),
        ("g4e", &[
            ("a/main.leash", "public trait Tagged {\n  fn tag(self) -> Text\n}\npublic type Price { cents: Int }\nimpl Price { fn tag(self) -> Text = \"A-inherent\" }\npublic fn show<T: Tagged>(x: T) -> Text = x.tag()\npublic fn direct(p: Price) -> Text = p.tag()\nfn broken() -> Int = \"x\"\n"),
            ("b/main.leash", "use a { Tagged, show, Price, direct }\nuse roles { owner }\nimpl Tagged for Price { fn tag(self) -> Text = \"B-trait\" }\nworkflow w(c: Int) -> Text { let p = Price { cents: c }\n  return show(p) + \"|\" + direct(p) + \"|\" + p.tag() }\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\"] }\n"),
        ]),
        ("c3", &[
            ("a/main.leash", "public trait Loud { fn shout(self) -> Text }\nimpl Loud for Text { fn shout(self) -> Text = \"A-trait:\" + self }\npublic fn ga<T: Loud>(x: T) -> Text = x.shout()\n"),
            ("b/main.leash", "use a { Loud, ga }\nuse roles { owner }\nimpl Text { fn shout(self) -> Text = \"B-inherent:\" + self }\nfn g<T: Loud>(x: T) -> Text = x.shout()\nworkflow w(t: Text) -> Text { return g(t) + \"|\" + ga(t) + \"|\" + t.shout() }\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\"] }\n"),
        ]),
        ("g6", &[
            ("a/main.leash", "public trait Tagged {\n  fn name(self) -> Text\n  fn tag(self) -> Text = \"default:\" + self.name()\n}\npublic type Price { cents: Int }\nimpl Price { fn tag(self) -> Text = \"A-inherent\" }\npublic fn show<T: Tagged>(x: T) -> Text = x.tag()\n"),
            ("b/main.leash", "use a { Tagged, Price, show }\nuse roles { owner }\nimpl Tagged for Price { fn name(self) -> Text = \"B\" }\nworkflow w(c: Int) -> Text { let p = Price { cents: c }\n  return show(p) + \"|\" + p.tag() }\n"),
            ("workspace.leash", "workspace w { members: [\"a\", \"b\"] }\n"),
        ]),
];

#[test]
fn the_reviewed_workspaces_answer_what_their_members_wrote() {
    // (probe, program, workflow, input, the answers it may give, whether it
    // may be refused)
    #[allow(clippy::type_complexity)]
    let cases: &[(&str, &str, &str, &str, &[&str], bool)] = &[
        ("t1", "b", "w", r#"{"t":"x"}"#, &["<lead>B-text"], false),
        ("t2", "b", "w", r#"{"t":"x"}"#, &[], true),
        ("t3", "b", "w", r#"{"t":"x"}"#, &[], true),
        ("t4", "b", "w", r#"{"n":2}"#, &["coin 2coin 2"], false),
        ("t4n", "b", "w", r#"{"n":2}"#, &["coin 2coin 2"], false),
        ("t5", "b", "w", r#"{"t":"xy"}"#, &["true"], false),
        ("t6", "b", "w", r#"{"t":"X"}"#, &["X!,X!X"], false),
        ("t7", "util/scratch.leash", "s", r#"{"n":3}"#, &["M3"], true),
        ("t8", "m", "w", r#"{"t":"x"}"#, &["KxNx"], false),
        ("t9", "b", "w", r#"{"t":"x"}"#, &["A:x"], false),
        ("t9b", "b", "w", r#"{"t":"x"}"#, &["A:x"], false),
        ("t9n", "b", "w", r#"{"t":"x"}"#, &["A:x"], false),
        ("r1", "b", "w", r#"{"n":2}"#, &["B2"], false),
        ("p1", "a", "w", r#"{"n":2}"#, &["coin 2"], false),
        ("p1", "b", "v", r#"{"n":2}"#, &["3"], false),
        ("p1c", "a", "w", r#"{"n":2}"#, &["coin 2"], false),
        ("p2", "b", "v", r#"{"n":2}"#, &["3 coin 2"], false),
        ("p3", "b", "v", r#"{"n":2}"#, &["3 coin 2"], false),
        ("p4", "p", "v", r#"{"t":"hi"}"#, &["Y:hi Z:hi"], false),
        (
            "p5",
            "util/scratch.leash",
            "s",
            r#"{"n":3}"#,
            &["$3"],
            false,
        ),
        ("p5", "util", "w", r#"{"n":2}"#, &["$2"], false),
        ("p6", "p", "v", r#"{"t":"hi"}"#, &["Y:hi Z:hi"], false),
        ("p7", "util/scratch.leash", "s", r#"{"n":3}"#, &[], true),
        ("p8", "c", "w", r#"{"n":2}"#, &["2"], false),
        ("p9", "b", "w", r#"{"t":"hi"}"#, &["A:hi"], false),
        ("ro", "a", "w", r#"{"id":"o-1"}"#, &["O-1"], false),
        ("g1", "b", "w", r#"{"t":"x"}"#, &["B-trait"], false),
        ("g1n", "b", "w", r#"{"t":"x"}"#, &["B-trait"], false),
        (
            "g4",
            "b",
            "w",
            r#"{"c":3}"#,
            &["B-trait|A-inherent|B-trait"],
            false,
        ),
        (
            "g4r",
            "b",
            "w",
            r#"{"c":3}"#,
            &["B-trait|A-inherent|B-trait"],
            false,
        ),
        (
            "g4e",
            "b",
            "w",
            r#"{"c":3}"#,
            &["B-trait|A-inherent|B-trait"],
            false,
        ),
        (
            "c3",
            "b",
            "w",
            r#"{"t":"x"}"#,
            &["A-trait:x|A-trait:x|B-inherent:x"],
            false,
        ),
        ("g6", "b", "w", r#"{"c":3}"#, &[], true),
    ];
    let mut wrong = vec![];
    for (name, at, w, input, may, refuse) in cases {
        let files = PROBES.iter().find(|(n, _)| n == name).expect("a probe").1;
        let d = tree(&format!("probe-{name}"), files);
        let got = answer(&d.join(at), w, serde_json::from_str(input).unwrap());
        let fine = match &got {
            Answer::Gave(v) => may.contains(&v.as_str()),
            Answer::Refused(_) => *refuse,
            Answer::Failed(_) => false,
        };
        if !fine {
            wrong.push(format!(
                "{name} ({at}): {got:?}, and it may give {may:?}{}",
                if *refuse { " or be refused" } else { "" }
            ));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// A trait's default left beside the method its type comes with from
/// another member is refused as in one program, and says how to fix it; two
/// members that each give a type a method of one name are named at their
/// `impl`s, not only at a `use`.
#[test]
fn a_clash_of_methods_across_members_is_said_where_they_are_written() {
    let d = tree(
        "default-beside-inherent",
        &[
            ("workspace.leash", "workspace w { members: [\"a\", \"b\"] }\n"),
            ("a/main.leash", "public trait Tagged {\n  fn name(self) -> Text\n  fn tag(self) -> Text = \"default:\" + self.name()\n}\npublic type Price { cents: Int }\nimpl Price { fn tag(self) -> Text = \"A-inherent\" }\n"),
            ("b/main.leash", "use a { Tagged, Price }\nuse roles { owner }\nimpl Tagged for Price { fn name(self) -> Text = \"B\" }\nworkflow w(c: Int) -> Text { return Price { cents: c }.tag() }\n"),
        ],
    );
    let errs = match Program::load(&s(&d.join("b"))) {
        Ok(_) => panic!("accepted a default beside `a`'s `Price.tag`"),
        Err(e) => e,
    };
    let errs: Vec<String> = errs.iter().map(|e| e.replace('\\', "/")).collect();
    assert!(
        errs.iter().any(|e| e.contains("b/main.leash:3:")
            && e.contains("`Price` comes with a method `tag` from `a`")
            && e.contains("write `tag` inside `impl Tagged for Price`")),
        "{errs:?}"
    );
    let d = tree(
        "two-give-one",
        &[
            ("workspace.leash", "workspace w { members: [\"a\", \"b\", \"c\"] }\n"),
            ("a/main.leash", "public type Price { cents: Int }\n\n\nimpl Price { fn label(self) -> Text = \"a\" }\n"),
            ("c/main.leash", "use a { Price }\npublic trait L { fn label(self) -> Text }\n\nimpl L for Price { fn label(self) -> Text = \"c\" }\n"),
            ("b/main.leash", "use roles { owner }\nuse a { Price }\nuse c { L }\nworkflow w(n: Int) -> Text { return Price { cents: n }.label() }\n"),
        ],
    );
    let errs = refused(&d, "each give `Price` a method `label`");
    assert!(
        errs.iter()
            .any(|e| e.contains("`a` (`a/main.leash:4`) and `c` (`c/main.leash:4`)")),
        "{errs:?}"
    );
}

/// A run that 2.8.0 left waiting in a member goes on in this version: what
/// the member takes from another is said as it was, whatever a declaration
/// has learned to say since.
#[test]
fn the_plan_of_a_member_is_what_it_was_in_2_8_0() {
    let ws = tree(
        "as-in-280",
        &[
            (
                "workspace.leash",
                "workspace pair {\n  goal:    \"a and b\"\n  members: [\"a\", \"b\"]\n}\n",
            ),
            ("a/main.leash", SHARES_ALL),
            ("b/main.leash", TAKES_ALL),
        ],
    );
    let p = Program::load(&s(&ws.join("b"))).unwrap();
    assert_eq!(&p.plan[..12], "f83497c679a7");
}

const SHARES_ALL: &str = r#"use roles { owner }

/// What a person wrote.
public type Note { text: Text untrusted  by: Text? pii(email)  n: Int  tags: List<Text>  all: Map<Text, Int> }
public type Mood = "good" | "bad"
public type Page<T> { items: List<T>  next: Text? }
public enum Way { Sent(to: Text, at: Int) Kept }
public trait Shown { fn shown(self) -> Text }
public signal said: Note
public signal urgent_said: Note priority urgent
public fn shout(t: Text, end: Text = "!") -> Text {
  let up = t.upper
  if up.len > 3 { "{up}{end}" } else { match end { "!" => up.trim, _ => "none" } }
}
public fn first<T>(xs: List<T>) -> T? { xs.at(1) }
public fn total(xs: List<Int>) -> Int { xs.map(x => x * 2 + 1).filter(x => x > 2 && x != 7).sum }
public fn way(w: Way) -> Text { match w { Sent(to, at) if at > 1 => "to {to}", Sent(to, _) => to, Kept => "kept" } }
public rule short(n: Note) = n.text.len < 100 && !(n.n < 0) || n.by.exists
public rubric Clear { "it is short"  "it is clear" }

impl Shown for Note { fn shown(self) -> Text { "{self.text} ({self.n})" } }
impl Note { fn twice(self) -> Int { self.n * 2 - 1 } }

workflow main() -> Text {
  return "a"
}
"#;

const TAKES_ALL: &str = r#"use roles { owner }
use a { Note, Mood, Page, Way, Shown, shout, first, total, way, short, said }

workflow main() -> Text {
  let n = Note { text: "hello", by: none, n: 2, tags: [], all: {} }
  ask owner -> ok: Bool { label: "Send it?" }
  return "{shout("abcd")} {n.twice()} {total([1, 2, 3])} {way(Kept)}"
}
"#;
