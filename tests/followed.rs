//! A test that follows a whole process: `run begun ship(...)` plays a run
//! that one above it began, `run above checkout` goes on with one that waited
//! while the others were played.

use leash::Program;

fn failures(src: &str) -> Vec<(String, String)> {
    let program = Program::parse(src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    let all = program.test().into_iter();
    all.map(|r| (r.name, r.failures.join("\n"))).collect()
}

fn plays(src: &str) {
    for (name, why) in failures(src) {
        assert!(why.is_empty(), "test \"{name}\":\n{why}\n{src}");
    }
}

/// Its one test fails, and says so.
fn fails(src: &str, words: &str) {
    let all = failures(src);
    let why = &all.last().expect("a test").1;
    assert!(why.contains(words), "{why}\n(expected: {words})\n{src}");
}

fn refused(src: &str, words: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("taken:\n{src}"),
        Err(all) => {
            let all = all.join("\n");
            assert!(all.contains(words), "{all}\n(expected: {words})");
        }
    }
}

const ORDER: &str = r#"
use roles { clerk, packer }

type Parcel { order: Text, code: Text }
type Label { code: Text }
signal shipped: Parcel
signal order_done: Text

agent care { provider: anthropic, model: "claude-haiku-5-5" }

workflow checkout(order: Text) -> Text {
  spawn ship(order: order)
  wait for signal shipped where got.order == order timeout 2d -> got
  if got == none { return "late" }
  ask clerk -> told: Bool { label: "Told?"  show: got  timeout 1d then abort }
  return "{order} is on its way: {got.code}"
}

workflow ship(order: Text) -> Text {
  on fail { notify packer "not packed"  abort }
  task pack -> box: Text {
    by: care
    goal: "Which box for {order}?"
    ensure box.words <= 5
  }
  ask packer -> sent: Label { label: "Is it out?"  show: box  timeout 1d then abort }
  emit shipped(Parcel { order: order, code: sent.code })
  emit order_done(order)
  return sent.code
}

workflow count(order: Text) -> Text {
  on signal order_done as clerk
  notes { n: Int = 0 }
  note n += 1
  return "counted {order}"
}
"#;

const FOLLOWED: &str = r#"
test "an order, from the cart to the parcel" {
  run checkout(order: "o-1") as clerk
  expect waiting
  expect begun ship(order: "o-1")

  run begun ship(order: "o-1")
  task pack returns "box 4"
  answer sent with provide Label { code: "DHL-1" }
  expect result == "DHL-1"
  expect begun count

  run begun count
  expect n == 1
  expect result == "counted o-1"

  run above checkout
  answer told with provide true
  expect result == "o-1 is on its way: DHL-1"
}
"#;

#[test]
fn an_order_is_followed_through_four_runs() {
    plays(&format!("{ORDER}{FOLLOWED}"));
}

#[test]
fn it_holds_with_a_crash_at_every_line_and_in_other_orders() {
    let src = format!("{ORDER}{FOLLOWED}");
    let p = Program::parse(&src).unwrap();
    let mut crashes = 0;
    p.crashed(&|_| true, &mut |c| {
        let c = c.unwrap_or_else(|r| panic!("{}: {}", r.name, r.failures.join("\n")));
        assert!(c.broken.is_empty(), "{:?}", c.broken);
        crashes += c.lines;
    });
    assert!(crashes > 20, "{crashes}");
    p.ordered(&|_| true, &mut |o| {
        let o = o.unwrap_or_else(|r| panic!("{}: {}", r.name, r.failures.join("\n")));
        assert!(o.broken.is_empty(), "{:?}", o.broken);
    });
}

#[test]
fn what_the_run_that_began_it_was_given_is_told_of_as_before() {
    // Not played, it is on record only, and nothing else has changed.
    plays(&format!(
        r#"{ORDER}
test "late" {{
  run checkout(order: "o-1") as clerk
  later 2d
  expect begun ship(order: "o-1") 1 times
  expect !begun count
  expect result == "late"
}}
"#
    ));
    // A line for a step of it says how it is played.
    let src = format!(
        r#"{ORDER}
test "nobody packs" {{
  run checkout(order: "o-1") as clerk
  task pack returns "box 4"
  answer sent with provide Label {{ code: "x" }}
  later 2d
  expect result == "late"
}}
"#
    );
    fails(
        &src,
        "task `pack` never ran: a run of `ship` was begun, and is a run of its own: `run begun ship` plays it",
    );
    fails(
        &src,
        "was never asked for: a run of `ship` was begun, and is a run of its own",
    );
}

const TOLD: &str = r#"
use roles { owner }
signal go: Text
signal ready: Text

workflow parent(id: Text) -> Text {
  spawn child(id: id)
  emit go(id)
  wait for signal ready where r == id timeout 1h -> r
  return r ?? "nobody"
}
workflow child(id: Text) -> Text {
  wait for signal go where g == id timeout 5m -> g
  emit ready(id)
  return g ?? "never told"
}
"#;

#[test]
fn what_was_said_since_it_was_begun_is_heard() {
    // The parent speaks before the child is played, as it would before a
    // busy server gets to it.
    plays(&format!(
        r#"{TOLD}
test "heard" {{
  run parent(id: "a") as owner
  run begun child
  expect result == "a"
  run above parent
  expect result == "a"
}}
test "said by the test, since" {{
  run parent(id: "a") as owner
  signal go("b")
  run parent(id: "b") as owner
  run begun child(id: "b")
  expect result == "b"
  run above parent(id: "b")
  expect result == "b"
  run above parent(id: "a")
  expect waiting
}}
"#
    ));
}

#[test]
fn what_was_said_before_it_was_begun_is_not() {
    plays(
        r#"
use roles { owner }
signal go: Text
workflow parent() -> Int {
  emit go("early")
  spawn child()
  return 1
}
workflow child() -> Text {
  wait for signal go timeout 5m -> g
  return g ?? "never told"
}
test "not heard" {
  run parent() as owner
  run begun child
  later 5m
  expect result == "never told"
}
"#,
    );
}

#[test]
fn a_run_that_begins_again_leaves_the_next_what_it_did_not_take() {
    plays(
        r#"
use roles { owner }
type Command { account: Text, cents: Int }
signal command: Command

workflow account(name: Text, balance: Int = 0, round: Int = 1) -> Int {
  one per name
  wait for signal command where asked.account == name timeout 1d -> asked
  let now = balance + (asked?.cents ?? 0)
  if round < 3 { begin again(name: name, balance: now, round: round + 1) }
  return now
}
workflow two(name: Text) -> Int {
  emit command(Command { account: name, cents: 5 })
  emit command(Command { account: name, cents: 7 })
  return 2
}

test "five, seven and one" {
  run account(name: "ana") as owner
  run two(name: "ana") as owner
  run above account
  expect done
  run begun account
  expect begun account(balance: 12, round: 3)
  run begun account(name: "ana")
  signal command(Command { account: "bo", cents: 50 })
  signal command(Command { account: "ana", cents: 1 })
  expect result == 13
}
"#,
    );
}

#[test]
fn each_of_several_is_played_by_what_it_was_given() {
    const ALL: &str = r#"
use roles { owner }
workflow all() -> Int {
  for n in range(1, 3) { spawn one(n: n) }
  return 3
}
workflow one(n: Int) -> Int { return n * 10 }
workflow other() -> Int { return 0 }
"#;
    plays(&format!(
        r#"{ALL}
test "the second, then what is left in the order they were begun" {{
  run all() as owner
  expect begun one 3 times
  run begun one(n: 2)
  expect result == 20
  run begun one
  expect result == 10
  run begun one
  expect result == 30
}}
"#
    ));
    let of = |lines: &str| {
        format!("{ALL}\ntest \"t\" {{\n  run all() as owner\n{lines}\n  expect result == 40\n}}\n")
    };
    fails(
        &of("  run begun one(n: 4)"),
        "no run above began one with n: 4 that is still to be played (of `one`: {\"n\":1}, {\"n\":2}, {\"n\":3})",
    );
    fails(
        &of("  run begun one(n: 1)\n  run begun one(n: 1)"),
        "still to be played (of `one`: {\"n\":2}, {\"n\":3})",
    );
    fails(&of("  run begun other"), "(of others: one)");
}

#[test]
fn a_run_begins_by_what_the_test_does_too() {
    // A signal of the test's, a change of what is kept, a person's hand.
    plays(
        r#"
use roles { owner, clerk }
type Plan { id: Text, tier: Text }
memory plans: Plan by id
notes shop { mugs: Int = 5 }
signal said: Text

workflow sells(n: Int) -> Int {
  note shop.mugs -= n
  remember plans("ana") { tier: "gold" }
  wait 1h
  return shop.mugs
}
workflow orders() -> Int {
  when shop.mugs < 3 as clerk
  note shop.mugs += 10
  return shop.mugs
}
workflow welcome(plan: Plan) -> Text {
  on change plans as clerk
  return "{plan.id} is on {plan.tier}"
}
workflow hears(what: Text) -> Text {
  on signal said as clerk
  return "{what} from {received.first?.by ?? "nobody"}"
}

test "all three" {
  run sells(n: 4) as owner
  signal said("hello")
  later 1h
  expect begun hears
  run begun orders
  expect shop.mugs == 11
  run begun welcome
  expect result == "ana is on gold"
  run begun hears
  expect result == "hello from owner"
}
"#,
    );
}

#[test]
fn it_has_the_role_the_tenant_and_the_context_it_was_begun_with() {
    plays(
        r#"
use roles { owner, clerk }
use context { quota: Int }
tenant Shop { zone: Text }

workflow asks() -> Int {
  access { run: [owner] }
  spawn does()
  return quota
}
workflow does() -> Text {
  access { run: [owner] }
  return "{quota} in {tenant.zone}"
}
test "as begun" {
  tenant acme = Shop { zone: "Europe/Paris" }
  given quota = 7
  run asks() as owner
  run begun does
  expect result == "7 in Europe/Paris"
}
"#,
    );
    plays(
        r#"
use roles { owner, clerk }
signal low: Int
tenant Shop { zone: Text }

workflow says() -> Int { emit low(3)  return 3 }
workflow hears(n: Int) -> Text {
  on signal low as clerk
  access { run: [clerk] }
  return "{n} in {tenant.zone}"
}
test "of this shop, as the clerk" {
  tenant acme = Shop { zone: "Europe/Paris" }
  run says() as owner
  run begun hears
  expect result == "3 in Europe/Paris"
}
"#,
    );
}

#[test]
fn one_that_fails_is_said_to() {
    const SRC: &str = r#"
use roles { owner }
workflow begins() -> Int { spawn breaks()  return 1 }
workflow breaks() -> Int { fail "the glass is broken" }
test "t" {
  run begins() as owner
  run begun breaks
"#;
    plays(&format!("{SRC}  expect failed \"glass\"\n}}\n"));
    fails(
        &format!("{SRC}  expect !event run.spawned\n}}\n"),
        "the run failed, and no line of the test says it does",
    );
}

#[test]
fn a_queued_call_is_answered_once_the_run_is_gone_back_to() {
    plays(
        r#"
use roles { owner }
tools shop { tool refund(order: Text) -> Text "Pays an order back" }
policy { approve tool_call shop.refund by owner timeout 1d, refused skip }
agent desk { provider: anthropic, model: "claude-haiku-5-5" }
workflow asks() -> Text {
  on fail { notify owner "no"  abort }
  task pay -> r: Text {
    by: desk
    goal: "refund o-1"
    tools: [refund]
    ensure r.words < 9
  }
  return r
}
workflow other() -> Int { return 1 }
test "asked, left and gone back to" {
  run asks() as owner
  task pay calls refund(order: "o-1") returns "refunded"
  tool refund returns "ok"
  expect waiting
  run other() as owner
  expect result == 1
  run above asks
  expect event ask.waiting 1 times
  answer pay with approve
  expect result == "refunded"
  expect called refund
}
"#,
    );
}

#[test]
fn an_earlier_run_wakes_at_its_moment() {
    // Its hour is counted from when it began, whenever the next one does.
    let of = |ago: &str, long: &str, heard: &str| {
        plays(&format!(
            r#"
use roles {{ owner }}
signal go: Text
workflow speaks() -> Text {{
  wait 1h
  let at = now()
  emit go(at.to_text)
  return "said"
}}
workflow hears() -> Text {{
  wait for signal go timeout {long} -> g
  let at = now()
  return "{{g ?? "none"}} at {{at}}"
}}
test "t" {{
  clock "2027-01-04T09:00:00Z"
  run speaks() as owner
  later {ago}
  run hears() as owner
  later 3h
  expect result == "{heard}"
}}
"#
        ));
    };
    let ten = "2027-01-04T10:00:00Z";
    of("30m", "45m", &format!("{ten} at {ten}"));
    of("10m", "2h", &format!("{ten} at {ten}"));
    of("10m", "45m", "none at 2027-01-04T09:55:00Z");
}

#[test]
fn the_time_a_run_waited_is_behind_it_as_it_is_gone_back_to() {
    plays(
        r#"
use roles { owner }
workflow waits() -> Text {
  ask owner -> ok: Bool? { label: "ok?"  timeout 2h then skip }
  let at = now()
  return "{ok ?? false} at {at}"
}
workflow other() -> Int { return 1 }
test "within the time" {
  clock "2027-01-04T09:00:00Z"
  run waits() as owner
  later 1h
  run other() as owner
  expect result == 1
  run above waits
  later 30m
  answer ok with provide true
  expect result == "true at 2027-01-04T10:30:00Z"
}
test "and past it" {
  clock "2027-01-04T09:00:00Z"
  run waits() as owner
  later 1h
  run other() as owner
  expect result == 1
  run above waits
  later 1h
  expect result == "false at 2027-01-04T11:00:00Z"
}
"#,
    );
}

#[test]
fn what_cannot_be_gone_on_with_is_said() {
    const TWO: &str = r#"
use roles { owner }
workflow begins(n: Int) -> Int { spawn waits(n: n)  return n }
signal go: Text
workflow waits(n: Int) -> Int { wait for signal go timeout 1h -> g  return n }
workflow other() -> Int { return 1 }
"#;
    let of = |lines: &str| format!("{TWO}\ntest \"t\" {{\n{lines}\n  expect result == 40\n}}\n");
    refused(
        &of("  run begun waits"),
        "goes on with a run the test has already, and this is its first",
    );
    refused(
        &of("  run begins(n: 1) as owner\n  run begun waits as owner"),
        "takes no `as`: what began it says as whom",
    );
    refused(
        &of("  run other() as owner\n  run above other as owner"),
        "takes no `as`: it has the role it began with",
    );
    refused(
        &of("  run begins(n: 1) as owner\n  run above waits"),
        "there is no run of `waits` above it",
    );
    // The workflow left out: the next line is not read as its name.
    refused(
        &of("  run begins(n: 1) as owner\n  run begun waits\n  run above\n  expect waiting"),
        "`run above` says of which workflow the run is: `run above waits`",
    );
    refused(
        &of("  run begins(n: 1) as owner\n  run begun\n  expect waiting"),
        "`run begun` says of which workflow the run is",
    );
    refused(
        &of("  run begins(n: 1) as owner\n  run begun nobody"),
        "no workflow `nobody`",
    );
    refused(
        &of("  run begins(n: 1) as owner\n  run begun waits(m: 1)"),
        "`waits` has no input `m`",
    );
    fails(
        &of("  run other() as owner\n  run other() as owner\n  run above other"),
        "`run above other`: it had ended before the next `run` line",
    );
    fails(
        &of("  run waits(n: 1) as owner\n  run waits(n: 2) as owner\n  run other() as owner\n  run above waits"),
        "may be one of several: say which, by what it was given (of `waits`: {\"n\":1}, {\"n\":2})",
    );
    fails(
        &of("  run waits(n: 1) as owner\n  run waits(n: 2) as owner\n  run other() as owner\n  run above waits(n: 3)"),
        "no run above with n: 3 went on beside the others",
    );
    // A workflow may still go by either name.
    plays(
        r#"
use roles { owner }
workflow begun(n: Int) -> Int { return n }
workflow above(n: Int) -> Int { return n }
test "t" {
  run begun(n: 1) as owner
  expect result == 1
  run above(n: 2) as owner
  expect result == 2
}
"#,
    );
}

const JOB: &str = r#"
use roles { owner, clerk }
api s { url: S  tool send(id: Text) -> Text once post "/pay" "Sends." }
workflow job(id: Text) -> Text {
  on cancel { notify owner "stopped: {id}" }
  ask clerk -> ok: Approval { label: "Send it?" }
  call send(id: id) -> r: Text
  return r
}
workflow stops(id: Text, late: Bool = false) -> Text {
  spawn job(id: id) -> j
  if late { ask clerk -> go: Approval { label: "Stop it?" } }
  cancel job(j) "no need"
  let s = job.status(j)
  return "{s.state}"
}
"#;

/// Stopped by the one that began it before the test came to play it, it
/// does nothing, as in a real run; and so where it is stopped later on.
#[test]
fn one_that_was_stopped_before_it_was_played() {
    plays(&format!(
        r#"{JOB}
test "at once" {{
  run stops(id: "a") as owner
  expect result == "cancelled"
  run begun job
  expect !called send
  expect cancelled
}}
test "at its question" {{
  run stops(id: "a", late: true) as owner
  run begun job
  run above stops
  answer go with approve
  run above job
  expect !called send
  expect cancelled
}}
"#
    ));
    fails(
        &format!(
            r#"{JOB}
test "it is not played to its end" {{
  run stops(id: "a") as owner
  run begun job
  answer ok with approve
  tool send returns "sent"
  expect called send 1 times
}}
"#
        ),
        "send",
    );
}

/// A test that does not know the id of what was begun names its workflow.
#[test]
fn a_run_of_a_workflow_was_cancelled() {
    plays(&format!(
        r#"{JOB}
test "with its reason, or without" {{
  run stops(id: "a") as owner
  expect cancelled job "no need"
  expect cancelled job
}}
"#
    ));
    fails(
        &format!(
            r#"{JOB}
test "for another reason" {{
  run stops(id: "a") as owner
  expect cancelled job "too late"
}}
"#
        ),
        "too late",
    );
    fails(
        &format!(
            r#"{JOB}
test "nobody stopped it" {{
  run job(id: "a") as owner
  answer ok with approve
  tool send returns "sent"
  expect cancelled job
}}
"#
        ),
        "job",
    );
}

#[test]
fn a_run_named_by_a_word_of_the_tests_own_was_cancelled() {
    // `answer` begins a line of a test too: its id says what is meant.
    plays(
        r#"use roles { owner }
workflow answer(id: Text) -> Text {
  one per id
  access { run: [owner] }
  wait 2d
  return "x"
}
main() -> Text {
  access { run: [owner] }
  cancel answer("t-1")
  return "stopped"
}
test "by its id" {
  given answer("t-1") running
  run main() as owner
  expect cancelled answer("t-1")
  expect result == "stopped"
}
"#,
    );
}
