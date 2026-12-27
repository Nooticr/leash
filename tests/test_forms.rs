//! What a test of a program can say, and what it is told when it does not
//! hold; and the words for what newcomers wrote and the language has not.

use leash::Program;

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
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

/// What the tests of a program say is wrong, by name.
fn told(src: &str) -> Vec<(String, String)> {
    accepted(src)
        .test()
        .into_iter()
        .map(|r| (r.name, r.failures.join("\n")))
        .collect()
}

fn plays(src: &str) {
    for (name, failures) in told(src) {
        assert_eq!(failures, "", "test \"{name}\"");
    }
}

const DESK: &str = r#"
use roles { owner }
type Go { n: Int }
signal go: Go
workflow w(n: Int) -> Text {
  say "sent to Ana, {n} times"
  x = race {
    wait for signal go where g.n > 0 timeout 1h -> g
    yield g
  } or {
    wait 2h
    yield none
  }
  if n > 5 { fail "too many: {n}" }
  return "{x?.n ?? 0} of {n}"
}
"#;

#[test]
fn what_was_said_and_why_it_failed() {
    let with = |n: i64, expects: &str| {
        format!(
            "{DESK}\ntest \"t\" {{\n  run w(n: {n})\n  signal go(Go {{ n: 2 }})\n  {expects}\n}}\n"
        )
    };
    for (n, good) in [
        (3, "expect said \"sent to Ana\""),
        (3, "expect result == \"2 of 3\""),
        (6, "expect failed \"too many\""),
        (6, "expect failed"),
    ] {
        assert_eq!(told(&with(n, good))[0].1, "", "{good}");
    }
    for (n, bad, why) in [
        (
            3,
            "expect said \"sent to Bob\"",
            "(said: \"sent to Ana, 3 times\")",
        ),
        (
            6,
            "expect failed \"too few\"",
            "the run failed (too many: 6)",
        ),
        (
            3,
            "expect failed \"too few\"",
            "expected failed, the run is done",
        ),
        // What was compared, and not only that it is false.
        (3, "expect result == \"2 of 4\"", "result is \"2 of 3\""),
        (3, "expect result.contains(\"5\")", "result is \"2 of 3\""),
        (3, "expect result.len > 40", "result.len is 6"),
    ] {
        let said = &told(&with(n, bad))[0].1;
        assert!(said.contains(why), "{bad}: {said}");
    }
}

#[test]
fn signals_come_in_the_order_they_are_written() {
    plays(
        r#"
type U { seq: Int }
signal first: U
signal second: U
signal cleared: U
workflow two() -> Text {
  got = for n in range(1, 2) {
    x = race {
      wait for signal first timeout 1h -> a
      yield "first"
    } or {
      wait for signal second timeout 1h -> b
      yield "second"
    }
    yield x
  }
  return got.join(", ")
}
// What a run says itself, it hears, before time goes by.
workflow aloud() -> Text {
  parallel {
    wait for signal cleared where c.seq == 1 timeout 1h -> c
  } and {
    emit cleared(U { seq: 1 })
  }
  return if c == none { "timed out" } else { "heard" }
}
test "second, then first" {
  run two()
  signal second(U { seq: 1 })
  signal first(U { seq: 2 })
  expect result == "second, first"
}
test "a run hears what it says itself" {
  run aloud()
  later 2h
  expect result == "heard"
}
"#
        .replace("  later 2h\n", "")
        .as_str(),
    );
}

#[test]
fn a_tool_may_take_its_time() {
    let src = r#"
api svc {
  url: "https://x.example"
  tool fetch(id: Text) -> Text get "/f/{id}" "Fetch."
  tool slow(id: Text) -> Text get "/s/{id}" "Slow."
}
agent a { provider: anthropic  model: "claude-haiku-5-5" }
workflow w(id: Text) -> Text {
  x = race { call fetch(id: id) -> r: Text yield r } or { wait 10s yield "gave up" }
  return x
}
workflow both(id: Text) -> Text {
  x = race { call fetch(id: id) -> r: Text yield r } or { call slow(id: id) -> r: Text yield r }
  return x
}
workflow asked(id: Text) -> Text {
  agent: a
  task look -> r: Text { goal: "Look at {id}" tools: [fetch] ensure r != "" }
  return r
}
test "in time" {
  run w(id: "7")
  tool fetch takes 5s returns "ok"
  later 6s
  expect result == "ok"
}
test "too late" {
  run w(id: "7")
  tool fetch takes 15s returns "ok"
  later 11s
  expect result == "gave up"
}
test "the faster of two" {
  run both(id: "7")
  tool fetch takes 15s returns "fetch"
  tool slow takes 3s returns "slow"
  later 4s
  expect result == "slow"
}
test "an agent's call too" {
  run asked(id: "7")
  tool fetch takes 5s returns "x"
  task look calls fetch(id: "7") returns "y"
  later 6s
  expect result == "y"
}
"#;
    plays(src);
}

#[test]
fn a_queue_item_is_what_the_test_says_it_is() {
    let src = r#"
type Lead { email: Text, score: Int, reason: Text }
queue leads: Lead by email
workflow put() -> Text {
  add leads Lead { email: "a@x.example", score: 1, reason: "she called" } "put by triage"
  seen = for l in leads.ready { close leads l done  yield l.reason }
  return seen.join("; ")
}
workflow count() -> Text {
  got = for l in leads.ready { yield "{l.score}" }
  return "{got.len} ready"
}
test "its own field is its own" {
  run put()
  expect result == "she called"
}
test "done is done" {
  run count()
  given queue leads has [Lead { email: "a@x.example", score: 1, reason: "", state: "done" }]
  expect result == "0 ready"
}
test "ready is ready" {
  run count()
  given queue leads has [Lead { email: "a@x.example", score: 1, reason: "" }]
  expect result == "1 ready"
}
"#;
    plays(src);
    refused(
        &src.replace("state: \"done\"", "stat: \"done\""),
        "Lead has no field `stat`",
    );
}

#[test]
fn an_answer_that_was_not_taken_says_why() {
    let said = told(
        r#"
use roles { owner }
workflow w() -> Text {
  ask owner -> n: Int { label: "How many?" }
  return "{n}"
}
test "t" {
  run w() as owner
  answer n with provide "many"
  expect done
}
"#,
    );
    assert!(
        said[0]
            .1
            .contains("wants Int, and was given the text \"many\""),
        "{}",
        said[0].1
    );
    // What the question does not say it takes is found when the answer is read.
    let said = told(
        r#"
use roles { owner }
type Slot { day: Text, hour: Int }
workflow w() -> Text {
  ask owner -> s: Slot { label: "When?" }
  return s.day
}
test "t" {
  run w() as owner
  answer s with provide "monday"
  expect done
}
"#,
    );
    assert!(
        said[0].1.contains("asked again: the answer was not taken"),
        "{}",
        said[0].1
    );
}

/// A side that yields `none` says that there may be nothing: it is no
/// other kind of thing.
#[test]
fn none_beside_a_value() {
    plays(
        r#"
type Review = "approved" | "rejected"
fn read(w: Text) -> Review? = if w == "approved" { "approved" } else { none }
workflow w(t: Text) -> Text {
  x = if t == "" { yield none } else { yield t.len }
  return "{x ?? -1} {read(t) ?? "rejected"}"
}
test "a" { run w(t: "approved") expect result == "8 approved" }
test "b" { run w(t: "") expect result == "-1 rejected" }
"#,
    );
    refused(
        "type Review = \"approved\" | \"rejected\"\nfn read(w: Text) -> Review? = if w == \"a\" { \"aproved\" } else { none }\nworkflow w() -> Text { return \"{read(\"a\") ?? \"rejected\"}\" }",
        "\"aproved\" is not a Review",
    );
}

/// What people used to other languages wrote, and what they are told.
#[test]
fn the_words_for_what_is_written_another_way() {
    for (src, why) in [
        (
            "type A { go_on: \"yes\" | \"no\", n: Int }\nworkflow w() -> Text { return \"a\" }",
            "`type GoOn = \"yes\" | \"no\"` on a line of its own, then `go_on: GoOn` here",
        ),
        (
            "type A = { n: Int }\nworkflow w() -> Text { return \"a\" }",
            "a record is written with no `=`: `type A { ... }`",
        ),
        (
            "type Id = Text\nworkflow w() -> Text { return \"a\" }",
            "a type has no second name: write `Text` where `Id` is meant",
        ),
        (
            "type S = Circle | Square\nworkflow w() -> Text { return \"a\" }",
            "is an `enum`: `enum S { Circle(...)  ... }`",
        ),
        (
            "workflow w(a: List<Text>, b: Text) -> Text { let c = a + b return \"{c}\" }",
            "one more item is joined as a list, `items + [item]`",
        ),
        (
            "workflow w(why: Text) -> Text { if why != \"\" { fail why } return \"a\" }",
            "a text stands between quotes: `fail \"{why}\"`",
        ),
        (
            "api s { url: \"https://x.example\" tool undo(id: Text) -> Text post \"/u/{id}\" \"Undo.\" }\nworkflow w(id: Text) -> Text { on cancel { call undo(id: id) } return id }",
            "write after the step that did it: `undo { call undo(...) -> done: Text }`",
        ),
        (
            "type A { n: Int }\nworkflow w(a: A) -> A { return a.with(n: 2) }",
            "is written `Order { ...order, n: ... }`",
        ),
        (
            "type A { n: Int }\nworkflow w(a: A) -> A { return a.with(2) }",
            "is written `A { ...it, field: value }`",
        ),
        (
            "workflow w(d: Text) -> Text { if d.matches(\"^[0-9]{4}\") { say \"year\" } return d }",
            "`{4}` in an ordinary text is the value 4, not a count of a pattern",
        ),
        (
            "workflow w(n: Int) -> Int { return n }\ntest \"t\" { run w(1) expect done }",
            "each value is given by the name of its input",
        ),
        (
            "type D { id: Text }\nqueue docs: D by id\nworkflow w() -> Text { return \"a\" }\ntest \"t\" { run w() expect docs.status(\"x\") == \"ready\" }",
            "a test reads `docs` as a list of its items",
        ),
        (
            "type M { t: Text }\nworkflow w(a: M?, b: M?) -> Text { let c = b?.t ?? \"\" let d = a == none || a?.t != \"\" return \"{c}{d}\" }",
            "`a?.` is asked of a M, which is never none here",
        ),
        (
            "type A { n: Int }\nworkflow w(a: A) -> A { return a with { n: 2 } }",
            "`Lead { ...lead, score: 3 }`",
        ),
        (
            "workflow w() -> Text { try { say \"a\" } return \"a\" }",
            "a `try` is followed by what is done when one of its steps fails",
        ),
        (
            "workflow w() -> Text { rollback { say \"a\" } return \"a\" }",
            "is played, last first, when the run fails or is cancelled",
        ),
        (
            "workflow w(tz: Text) -> Text { schedule cron \"0 2 * * *\" zone tz as owner return \"a\" }",
            "a schedule's zone is written out",
        ),
        (
            "workflow w() -> Text { let s = \"fn a() {\\n  b = 1\\n}\" return s }",
            "write `\\{` for a brace that is only a brace",
        ),
    ] {
        refused(src, why);
    }
}

/// An `on fail` that no failure can reach is said to be one.
#[test]
fn a_policy_that_hears_nothing() {
    let api = "use roles { owner }\nagent a { provider: anthropic model: \"claude-haiku-5-5\" }\napi s { url: \"https://x.example\" tool pay(id: Text) -> Text post \"/p/{id}\" \"Pay.\" }\n";
    let on_fail = "on fail { retry 2 notify owner \"no\" abort }";
    let warned = |body: &str| accepted(&format!("{api}{body}")).deaf_warnings();
    let deaf = warned(&format!(
        "workflow w(id: Text) -> Text {{ {on_fail} call pay(id: id) -> r: Text return r }}"
    ));
    assert_eq!(deaf.len(), 1);
    assert!(
        deaf[0].contains("`call pay(...) -> x: Text { on fail { retry 2 } }`"),
        "{deaf:?}"
    );
    for heard in [
        format!("workflow w(id: Text) -> Text {{ agent: a {on_fail} call pay(id: id) -> r: Text task t -> s: Text {{ goal: \"{{r}}\" ensure s != \"\" }} return s }}"),
        format!("workflow in_it(id: Text) -> Text {{ agent: a task t -> s: Text {{ goal: \"{{id}}\" ensure s != \"\" }} return s }}\nworkflow w(id: Text) -> Text {{ {on_fail} call pay(id: id) -> r: Text run in_it(id: r) -> s return s }}"),
        "workflow w(id: Text) -> Text { on error { notify owner \"no\" } call pay(id: id) -> r: Text return r }".to_string(),
    ] {
        assert_eq!(warned(&heard), Vec::<String>::new(), "{heard}");
    }
}

const MAIL: &str = r#"
use roles { owner }
agent writer { provider: anthropic  model: "claude-haiku-5-5" }
api mail {
  url: "https://mail.example"
  tool send(to: Text, body: Text) -> Text post "/send" "Sends a mail."
  tool look(id: Text) -> Text get "/m/{id}" "Reads a mail."
}
policy { approve tool_call mail.send by owner, timeout 24h, REFUSED }
workflow reply(id: Text) -> Text {
  agent: writer
  task answer -> done: Text {
    goal: "Read mail {id}, and answer it."
    tools: [look, send]
    ensure done != ""
  }
  return done
}
"#;

/// A person's no fails the task, or is heard by the agent, which goes on:
/// as the policy says. Either way it can say why.
#[test]
fn a_no_that_the_agent_hears() {
    let skip = MAIL.replace("REFUSED", "refused skip");
    plays(&format!(
        r#"{skip}
test "it writes another" {{
  run reply(id: "7") as owner
  tool look returns "Where is my parcel?"
  tool send returns "sent"
  task answer calls look(id: "7") then calls send(to: "ana", body: "Tomorrow!") then calls send(to: "ana", body: "Friday.") returns "Friday."
  answer answer with reject "it comes on Friday"
  answer answer with approve
  expect result == "Friday."
  expect called send 1 time
  expect !called send(body: "Tomorrow!")
  expect event approval.skipped in answer
}}
test "all that one turn asks for is asked at once" {{
  run reply(id: "7") as owner
  tool send returns "sent"
  task answer calls send(to: "ana", body: "1") calls send(to: "bo", body: "2") calls send(to: "cy", body: "3") returns "two of three"
  answer answer with approve
  answer answer with reject "Bo has left"
  answer answer with approve
  expect result == "two of three"
  expect called send 2 times
  expect !called send(to: "bo")
}}
test "unanswered in time, it is a no like another" {{
  run reply(id: "7") as owner
  task answer calls send(to: "ana", body: "1") returns "nothing sent"
  later 25h
  expect result == "nothing sent"
}}
"#
    ));
    let fails = |policy: &str| {
        let src = MAIL.replace("REFUSED", policy);
        told(&format!(
            r#"{src}
test "t" {{
  run reply(id: "7") as owner
  tool send returns "sent"
  task answer calls send(to: "ana", body: "1") returns "sent"
  answer answer with reject "too early"
  expect done
}}
"#
        ))[0]
            .1
            .clone()
    };
    let said = fails("refused fail");
    assert!(
        said.contains("a person refused its call to mail.send: too early"),
        "{said}"
    );
    for (policy, why) in [
        ("refused", "`refused` says what a no does"),
        (
            "refused skip, queued",
            "`queued` and `refused skip` are two ways to go on",
        ),
        ("skip", "`refused skip` on a person's no"),
    ] {
        refused(&MAIL.replace("REFUSED", policy), why);
    }
    // The question about a call is answered by the name of its task.
    refused(
        &format!(
            "{skip}\ntest \"t\" {{\n  run reply(id: \"7\") as owner\n  answer send with approve\n  expect done\n}}\n"
        ),
        "`answer answer with approve`",
    );
}

/// An arm of a rule says the same of the question it puts; and the engine's
/// own `call`, which no agent makes, fails on a no.
#[test]
fn a_no_to_a_rule_and_to_a_step() {
    let head = r#"
use roles { owner }
agent writer { provider: anthropic  model: "claude-haiku-5-5" }
api shop {
  url: "https://shop.example"
  tool refund(id: Text, cents: Int) -> Text post "/refund" "Pays back."
}
policy {
  rule refunds for shop.refund {
    auto when cents <= 500
    ask owner otherwise, refused skip "Offer a voucher"
    owner may change it up to auto
  }
}
"#;
    plays(&format!(
        r#"{head}
workflow w() -> Text {{
  agent: writer
  task settle -> done: Text {{ goal: "Settle it." tools: [refund] ensure done != "" }}
  return done
}}
test "t" {{
  run w() as owner
  tool refund returns "ok"
  task settle calls refund(id: "a", cents: 900) then calls refund(id: "a", cents: 400) returns "400"
  answer settle with reject "half of it"
  expect result == "400"
  expect called refund 1 time
}}
"#
    ));
    let said = told(&format!(
        r#"{head}
workflow w() -> Text {{
  call refund(id: "a", cents: 900) -> done: Text
  return done
}}
test "t" {{
  run w() as owner
  tool refund returns "ok"
  answer done with reject "not this one"
  expect done
}}
"#
    ));
    assert!(
        said[0]
            .1
            .contains("`call refund`: a person refused it: not this one"),
        "{}",
        said[0].1
    );
}

const CARE: &str = r#"
use roles { owner }
agent care { provider: anthropic, model: "claude-haiku-5-5" }
api shop {
  url: SHOP_URL
  tool stock(of: Text) -> Text  get "/stock/{of}"
}
type Job { name: Text }
queue jobs: Job by name
session chat by ticket { window 10 turns  keep 30d }

workflow answer(ticket: Text, text: Text untrusted) -> Text {
  agent: care
  notes { handled: Int = 0 }
  on fail { notify owner "no answer"  abort }
  task reply -> r: Text {
    goal:      "Answer {text}. Until now: {chat}"
    reads:     [chat(ticket)]
    remembers: chat(ticket) { user: text, assistant: r }
    ensure r.words <= 100
  }
  note handled += 1
  return r
}
workflow look(of: Text) -> Text {
  call stock(of: of) -> s: Text
  return s
}
workflow later_on(name: Text) -> Text {
  defer jobs Job { name: name } for 10m
  return "kept"
}
workflow desk() -> Int {
  done = for j in jobs.ready { close jobs j done  yield j.name }
  return done.len
}
workflow asks() -> Text {
  ask owner -> said: Text { label: "What of it?" }
  return said
}
"#;

/// A test may have several runs: each finds what the ones before it left,
/// and what stands under a `run` line is said of that run.
#[test]
fn a_test_of_several_runs() {
    plays(&format!(
        r#"{CARE}
test "the second message is read after the first" {{
  run answer(ticket: "t-1", text: "Where is it?") as owner
  task reply returns "It left on Monday."
  expect handled == 1
  expect result == "It left on Monday."

  later 2d
  run answer(ticket: "t-1", text: "And my refund?") as owner
  task reply when chat.len == 1 && chat.first?.assistant == "It left on Monday." returns "Within five days."
  expect handled == 2
  expect result == "Within five days."
  expect chat.first.len == 2
}}

test "what a task answers is said once for all of them" {{
  task reply returns "Yes."
  run answer(ticket: "t-1", text: "One?") as owner
  run answer(ticket: "t-2", text: "Two?") as owner
  expect handled == 2
  expect chat.len == 2
}}

test "a tool gives one answer after the other" {{
  tool stock returns "3" then returns "2"
  run look(of: "socks") as owner
  expect result == "3"
  run look(of: "socks") as owner
  expect result == "2"
}}

test "work waits for its time" {{
  run later_on(name: "a") as owner
  clock "2027-01-10T10:00:00Z"
  later 9m
  run desk() as owner
  expect result == 0
  expect started == "2027-01-10T10:09:00Z"
  later 1m
  run desk() as owner
  expect result == 1
}}

test "what is given between two runs is there for the second" {{
  run desk() as owner
  expect result == 0
  given queue jobs has [{{ name: "x" }}, {{ name: "y" }}]
  run desk() as owner
  expect result == 2
}}

test "a run left waiting does not keep the next from beginning" {{
  run asks() as owner
  expect waiting
  run asks() as owner
  answer said with provide "nothing"
  expect result == "nothing"
}}
"#
    ));
}

#[test]
fn what_is_wrong_in_a_test_of_several_runs() {
    let one = |body: &str| {
        told(&format!("{CARE}\ntest \"it\" {{\n{body}\n}}"))[0]
            .1
            .clone()
    };
    let wrong = |body: &str, why: &str| {
        let said = one(body);
        assert!(said.contains(why), "{why:?} is not in: {said}");
    };
    // The first run that goes wrong is the one that is told of.
    wrong(
        "run look(of: \"a\") as owner\n tool stock returns \"1\"\n expect result == \"2\"\n run look(of: \"b\") as owner\n expect result == \"1\"",
        "expected result == \"2\": result is \"1\"",
    );
    wrong(
        "run desk() as owner\n clock \"2027-01-10T10:00:00Z\"\n later 1d\n run desk() as owner\n clock \"2027-01-10T12:00:00Z\"\n expect result == 0",
        "goes back to before the end of the run before it",
    );
    wrong(
        "run look(of: \"a\") as owner\n tool stock returns \"1\"\n run look(of: \"b\") as owner\n tool stock when of == \"c\" returns \"2\"\n expect result == \"1\"",
        "the 2nd `tool stock` line never answered",
    );
    // Each run is held to its own workflow.
    let of = |body: &str| format!("{CARE}\ntest \"it\" {{\n{body}\n}}");
    refused(
        &of("run desk() as owner\n run nothing() as owner\n expect done"),
        "no workflow `nothing`",
    );
    refused(
        &of("run desk() as owner\n run look(off: \"a\") as owner\n expect done"),
        "`look` has no input `off`",
    );
    refused(
        &of("run desk() as owner\n run look(of: \"a\") as owner"),
        "expects nothing",
    );
}

const SIGNED: &str = r#"
use roles { owner, finance }
workflow pay(cents: Int) -> Text {
  access { run: [owner, finance]  decide: [owner, finance] }
  ask finance -> account: Text { label: "Which account?" }
  ask finance -> ok: Approval { label: "Pay?" }
  return account
}
"#;

/// Whoever answers may be said, whatever the answer is.
#[test]
fn an_answer_says_who_gave_it() {
    plays(&format!(
        r#"{SIGNED}
test "a value from a named person" {{
  run pay(cents: 100) as owner
  answer account with provide "12-34" as finance who dana
  answer ok with approve as finance who "Bo Lind"
  expect result == "12-34"
  expect event ask.answered in account
}}
test "a no from a named person, with its reason" {{
  run pay(cents: 100) as owner
  answer account with provide "12-34"
  answer ok with reject "over the budget" as finance who dana
  expect failed "over the budget"
}}
"#
    ));
    refused(
        &format!(
            "{SIGNED}\ntest \"x\" {{\n  run pay(cents: 1) as owner\n  answer account with provide \"1\" as nobody\n  expect waiting\n}}"
        ),
        "role `nobody`",
    );
}

/// An agent that looks, reads what it is told, and looks again: turn by turn,
/// within one attempt; what is left is for the attempt after one that failed.
#[test]
fn the_turns_of_an_attempt() {
    let head = r#"use roles { owner }
agent a { provider: openai  url: "http://127.0.0.1:1/v1"  model: "x"  max_turns: 3 }
api desk {
  url: "http://127.0.0.1:1"
  tool search(query: Text) -> Text get "/search" "Searches."
}
main(asks: Text = "x") -> Text {
  agent: a
  task look -> said: Text? {
    goal: "{asks}"
    tools: [search]
    ensure said.exists
    on fail { RETRY skip }
  }
  return "{said ?? work(look).failed ?? "-"}, {work(look).calls.len} calls, {work(look).attempts} tries"
}
"#;
    let one = head.replace("RETRY", "");
    let two = head.replace("RETRY", "retry 1");
    plays(&format!(
        "{one}{}",
        r#"
test "it goes on" {
  run main() as owner
  tool search when query == "first" returns "ask about wool"
  tool search returns "found"
  task look calls search(query: "first") then calls search(query: "wool") calls search(query: "yarn") then returns "wool"
  expect result == "wool, 3 calls, 1 tries"
  expect called search(query: "first") then search(query: "wool")
}
test "it runs out of turns" {
  run main() as owner
  tool search returns "nothing"
  task look calls search(query: "1") then calls search(query: "2") then calls search(query: "3") returns "never said"
  expect result == "no result after 3 turns, 3 calls, 1 tries"
}
test "what is said of how it ends holds for the whole attempt" {
  run main() as owner
  tool search returns "found"
  task look calls search(query: "1") then calls search(query: "2") takes 5m returns "slow"
  later 5m
  expect result == "slow, 2 calls, 1 tries"
}
test "and is waited for until then" {
  run main() as owner
  tool search returns "found"
  task look calls search(query: "1") then calls search(query: "2") takes 5m returns "slow"
  later 4m
  expect waiting
}
"#
    ));
    plays(&format!(
        "{two}{}",
        r#"
test "one that failed leaves the rest to the next" {
  run main() as owner
  tool search when query == "2" fails "HTTP 503 busy" then returns "found"
  tool search returns "found"
  task look calls search(query: "1") then calls search(query: "2") returns "" then calls search(query: "2") then returns "second"
  expect result == "second, 3 calls, 2 tries"
}
"#
    ));
}

/// What a run did not say, what its signals carried, and the one call among
/// several that an answer is for.
#[test]
fn what_was_not_said_and_what_a_signal_carried() {
    let src = r#"use roles { owner }
agent a { provider: openai  url: "http://127.0.0.1:1/v1"  model: "x" }
type Paid { id: Text, cents: Int }
signal paid: Paid
api shop {
  url: "http://127.0.0.1:1"
  tool cancel(order: Int) -> Text once post "/cancel" "Cancels an order."
}
policy { approve tool_call shop.cancel by owner, refused skip }
main(id: Text) -> Text {
  agent: a
  emit paid(Paid { id: id, cents: 500 })
  emit paid(Paid { id: "b", cents: 700 })
  say "sent {id}"
  task tidy -> said: Text { goal: "Tidy up after {id}."  tools: [cancel]  ensure said.words < 9 }
  return said
}
"#;
    plays(&format!(
        "{src}{}",
        r#"
test "said, and not said" {
  run main(id: "a") as owner
  task tidy returns "ok"
  expect emitted paid(id: "a", cents: 500)
  expect emitted paid(cents: 700) 1 time
  expect emitted paid 2 times
  expect !emitted paid(id: "c")
  expect said "sent a" 1 time
  expect !said "sent b"
  expect told tidy "after a"
  expect !told tidy "after b"
}
test "one of three is answered" {
  run main(id: "a") as owner
  tool cancel returns "gone"
  task tidy calls cancel(order: 1) calls cancel(order: 2) calls cancel(order: 3) returns "ok"
  answer tidy when order == 2 with reject "not that one"
  answer tidy with approve
  answer tidy with approve
  expect result == "ok"
  expect called cancel(order: 1) then cancel(order: 3)
  expect !called cancel(order: 2)
}
"#
    ));
    let why = told(&format!(
        "{src}{}",
        r#"
test "wrong" {
  run main(id: "a") as owner
  task tidy returns "ok"
  expect emitted paid(id: "z")
  expect !said "sent"
  expect !told tidy "Tidy"
}
"#
    ));
    let why = &why[0].1;
    for part in [
        r#"`paid(id: "z")` was never emitted (it carried: "#,
        r#""sent" was said once"#,
        r#"`tidy`'s agent was told "Tidy" once"#,
    ] {
        assert!(why.contains(part), "{why}\n--- {part}");
    }
    for (line, says) in [
        (
            "expect emitted paid(cent: 5)",
            "has no `cent` (did you mean `cents`?)",
        ),
        ("expect emitted payd(cents: 5)", "no signal of that name"),
        (
            "answer tidy when zebra == 2 with approve",
            "and the inputs of the call it is asked about",
        ),
    ] {
        refused(
            &format!("{src}test \"t\" {{ run main(id: \"a\") as owner  task tidy returns \"ok\"  {line} }}"),
            says,
        );
    }
    refused(
        &src.replace("by owner, refused skip", "by owner when order > 5"),
        "To ask of some, write a rule, here in the `policy`: `rule cancel for shop.cancel { ask owner when ...",
    );
    refused(
        &src.replace("ensure said.words < 9", "unchecked: ok"),
        "and this one may say anything",
    );
    refused(
        &src.replace("  say \"sent {id}\"", "  call cancel(order: 1) -> gone"),
        "a `call` says what comes back: `call cancel(...) -> gone: Text`",
    );
}

/// `later` stops at each moment something waits for: one jump over two waits,
/// or over two attempts and the pause between them, is as good as four.
#[test]
fn later_stops_at_each_moment_waited_for() {
    plays(
        r#"use roles { owner }
agent a { provider: anthropic  model: "claude-haiku-5-5"  key: K }
api s {
  url: "https://s.example"
  tool one(a: Text) -> Text once post "/one" "x"
}
workflow waits() -> Text { wait 1h  wait 1h  return "over" }
workflow far() -> Int { wait 90d  wait 20d  return 1 }
workflow tries() -> Text {
  agent: a
  task w -> r: Text? { goal: "x"  within: 30m  ensure r.exists  on fail { retry 1  notify owner "no"  skip } }
  return r ?? "none"
}
workflow calls() -> Text {
  call one(a: "x") -> r: Text { within: 30s  on fail transient { retry 3 backoff 1s } }
  return r
}
test "two waits, one jump" { run waits() as owner  later 3h  expect result == "over" }
test "not far enough" { run far()  later 100d  expect waiting  expect event wait.started 2 times }
test "in small steps" { run far()  later 10d  later 10d  later 10d  expect waiting  expect event wait.started 1 times }
test "two attempts, one jump" { run tries() as owner  task w takes 2h returns "x"  later 3h  expect result == "none" }
test "a slow answer, then a quick one" {
  run calls() as owner
  tool one takes 40s returns "late" then returns "quick"
  later 31s
  expect result == "quick"
  expect event tool.called 2 times
}
test "in more lines than needed" {
  run calls() as owner
  tool one takes 40s returns "late" then returns "quick"
  later 1m  later 1m  later 1m
  expect result == "quick"
}"#,
    );
}

/// `one per`, played twice in one test: the second run is given the place the
/// first has left, and reads what it wrote.
#[test]
fn one_per_twice_in_a_test() {
    plays(
        r#"use roles { owner }
workflow count(who: Text) -> Text {
  one per who
  notes { n: Int = 0 }
  note n += 1
  return "{who} {n}"
}
test "the same" { run count(who: "a") as owner  run count(who: "a") as owner  expect result == "a 2" }
test "two of them" { run count(who: "a") as owner  run count(who: "b") as owner  expect result == "b 1" }"#,
    );
}

/// A `then` belongs to the next attempt, and each round begins at the first
/// answer: a line never reached because of it says so.
#[test]
fn a_line_never_reached_in_a_loop_says_that_each_round_begins_again() {
    let src = r#"
use roles { owner }
agent writer { provider: anthropic model: "claude-haiku-4-5" }
main() -> Text {
  on fail { notify owner "x" abort }
  agent: writer
  best = repeat up to 3 until done {
    task draft -> d: Text { goal: "Draft" ensure d != "" }
    let done = d == "good"
    yield d
  }
  return best
}
test "two rounds" {
  run main() as owner
  task draft returns "bad"
  task draft returns "good"
  expect result == "bad"
}"#;
    let program = leash::Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let said = program.test()[0].failures.join("\n");
    assert!(
        said.contains("each round begins at the first answer again") && said.contains("when"),
        "{said}"
    );
}

/// An answer the test holds ready and nobody asks for says that the first was
/// refused, and it was taken.
#[test]
fn an_answer_that_was_never_asked_for() {
    let src = r#"
use roles { owner }
agent writer { provider: anthropic model: "claude-haiku-4-5" }
main() -> Text {
  on fail { retry 2 notify owner "x" abort }
  agent: writer
  task draft -> d: Text { goal: "Draft" ensure d.len > 3 else "too short" }
  return d
}
test "refused, then taken" { run main() as owner  task draft returns "no" then returns "good"  expect result == "good" }
test "taken at once" { run main() as owner  task draft returns "good" then returns "better"  expect result == "good" }
test "two too many" { run main() as owner  task draft returns "no" then returns "good" then returns "b" then returns "c"  expect done }"#;
    let said = told(src);
    assert_eq!(said[0].1, "");
    assert_eq!(said[1].1, ": `task draft` has 2 answers in turn (`then`), and the last was never asked for: its first answer was taken");
    assert_eq!(said[2].1, ": `task draft` has 4 answers in turn (`then`), and the last 2 were never asked for: its first 2 answers were enough");
}

/// Words sent as they are written are answered in words: what a test makes
/// such a task call is not what it answers.
#[test]
fn a_task_of_plain_words_says_what_it_answers_after_its_calls() {
    let src = r#"
use roles { owner }
agent a { provider: anthropic model: "claude-haiku-4-5" }
/// Hands back plain words.
workflow look(n: Int) -> Text { return "n is {n}" }
/// Hands back a JSON text.
workflow rows(n: Int) -> Text { return "\{\"n\": {n}\}" }
main() -> Text {
  agent: a
  on fail { retry 0 notify owner "x" abort }
  task turn -> said: Text { prompt: "Look." tools: [look, rows] ensure said.len <= 100 else "short" }
  return said
}
workflow taken() -> Text {
  agent: a
  on fail { retry 0 notify owner "x" abort }
  task turn -> said: Text { prompt: "Look." tools: [look, rows] answer: [look, rows] ensure said.len <= 100 else "short" }
  return said
}
test "nothing said" { run main() as owner  task turn calls look(n: 3)  expect done }
test "said" { run main() as owner  task turn calls look(n: 3) then returns "three"  expect result == "three" }
test "words taken" { run taken() as owner  task turn calls look(n: 3)  expect result == "n is 3" }
test "a JSON text taken" { run taken() as owner  task turn calls rows(n: 3)  expect result == "\{\"n\": 3\}" }"#;
    let said = told(src);
    assert!(
        said[0]
            .1
            .contains("does not say what it answers then: add `then returns ...`"),
        "{}",
        said[0].1
    );
    for (name, why) in &said[1..] {
        assert_eq!(why, "", "{name}");
    }
}

#[test]
fn a_call_made_again_is_one_call() {
    let src = r#"
use roles { owner }
api shop { url: "https://shop.example"  tool book(name: Text) -> Text once post "/book/{name}" "Books." }
main() -> Text {
  call book(name: "ana") -> r: Text { on fail transient { retry 2 } on fail { abort } }
  return r
}
test "twice" {
  run main() as owner
  tool book fails "503 busy" then returns "ok"
  expect called book(name: "ana") 2 times
}"#;
    let said = &told(src)[0].1;
    assert!(
        said.contains("was called once, and not 2 times (a call made again after it failed is one call: this was tried 2 times)"),
        "{said}"
    );
}

/// Only a run of its own is counted: played inside another, a workflow that is
/// `one per` account went on twice at once for one.
#[test]
fn one_per_is_of_runs() {
    let with = |per: &str, body: &str| {
        format!(
            r#"use roles {{ owner }}
agent a {{ provider: anthropic model: "claude-haiku-4-5" }}
/// Moves money.
workflow move(who: Text) -> Text {{ one per {per}  return who }}
main() -> Text {{
  agent: a
  on fail {{ notify owner "x" abort }}
  {body}
  return "x"
}}"#
        )
    };
    let why = "is counted, hears what comes for it, and can be asked how it stands. Begin one with `spawn move(...) -> id`";
    refused(&with("who", "run move(who: \"ana\") -> x"), why);
    refused(
        &with(
            "who",
            "task t -> n: Text { goal: \"g\" tools: [move] ensure n.exists }",
        ),
        why,
    );
    accepted(&with("who", "spawn move(who: \"ana\") -> id"));
    // One of the workflow at a time, by a name.
    accepted(&with("\"drive\"", "spawn move(who: \"ana\") -> id"));
    refused(
        &with("1 + 1", "spawn move(who: \"ana\") -> id"),
        "for one run of `move` at a time whatever it is given, by a name, `one per \"move\"`",
    );
}

#[test]
fn a_json_list_is_read_as_records() {
    plays(
        r#"use roles { owner }
type Row { a: Int, b: Text? }
main(printed: Text) -> Int { let rows = List<Row>.from_json(printed)  return rows.map(r => r.a).sum }
test "two" { run main(printed: "[\{\"a\": 1\}, \{\"a\": 2, \"b\": \"x\"\}]") as owner  expect result == 3 }
test "none" { run main(printed: "[]") as owner  expect result == 0 }
test "a wrong one" { run main(printed: "[\{\"a\": 1\}, \{\"b\": \"x\"\}]") as owner  expect failed "item 2: Row has no `a`" }"#,
    );
    refused(
        "type Row { a: Int }\nmain(t: Text) { let r = List<Row>.from_csv(t)  return \"{r.len}\" }\n",
        "a CSV text is a list of records already: `Row.from_csv(text)` gives a `List<Row>`",
    );
}

/// `read` in a program gives the whole file: it was cut after 200,000
/// characters, and nothing said so.
#[test]
fn a_file_is_read_whole() {
    let dir = std::env::temp_dir().join(format!("leash-forms-read-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("long.txt"), "abcdefghi\n".repeat(30_000)).unwrap();
    std::fs::write(
        dir.join("main.leash"),
        "use roles { owner }\nmain() -> Int { return read(\"long.txt\").len }\n",
    )
    .unwrap();
    let p = Program::load(&dir.to_string_lossy()).unwrap();
    let none = serde_json::json!({});
    let r = leash::Engine::live(&p)
        .run(None, &none, &none, "owner")
        .unwrap();
    assert!(
        matches!(&r.outcome, leash::Outcome::Done(v) if v == 300_000),
        "{:?}",
        r.outcome
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Telling the people of a role is a step of its own, told once.
#[test]
fn notify_is_a_step() {
    plays(
        r#"use roles { owner, clerk }
main(order: Text = "A-17") -> Text {
  notify owner "Order {order} is on its way"
  return order
}
test "told" { run main() as owner  expect notified owner "A-17 is on its way"  expect result == "A-17" }"#,
    );
    let wrong = r#"use roles { owner, clerk }
main() -> Text { notify owner "one"  return "x" }
test "told" { run main() as owner  expect notified clerk "one" }"#;
    assert_ne!(told(wrong)[0].1, "");
    refused(
        "use roles { owner }\nmain() -> Text { notify nobody \"one\"  return \"x\" }\n",
        "nobody",
    );
}

/// How long a signal is waited for may be worked out; one that is no such
/// time fails the step, in words.
#[test]
fn a_signal_is_waited_for_as_long_as_the_run_works_out() {
    plays(
        r#"use roles { owner }
signal go: Text
main(days: Int = 2) -> Text {
  let from = now()
  wait for signal go timeout days * 1d -> g
  let to = now()
  return "{g ?? "none"} after {from.minutes_until(to)}"
}
test "two days" { run main() as owner  later 2d  expect result == "none after 2880" }
test "it comes" { run main() as owner  later 1d  signal go("yes")  expect result == "yes after 1440" }
test "too far" { run main(days: 5000) as owner  expect failed "10 years" }"#,
    );
}

/// What an earlier mistake took away is not reported a second time.
#[test]
fn one_mistake_is_told_once() {
    let errs = |src: &str| Program::parse(src).err().unwrap_or_default();
    let src = r#"use roles { owner }
workflow w(n: Int) -> Int { return n }
main() -> Int {
  start run w(n: 1) -> first
  await first -> one
  return one
}"#;
    let all = errs(src);
    assert_eq!(all.len(), 1, "{}", all.join("\n"));
    assert!(all[0].contains("start w("), "{}", all[0]);
}

/// `expect told` that finds the words in what a tool answered says so.
#[test]
fn a_text_the_agent_read_elsewhere_is_said_to_be_there() {
    let program = |text: &str| {
        format!(
            r#"api web {{ url: "https://w.example"  tool look(n: Int) -> Text get "/{{n}}" "Looks." }}
agent a {{ provider: anthropic  model: "claude-haiku-5-5" }}
main() {{
  task t -> x: Text {{ by: a  goal: "Look it up."  tools: [look]  ensure x != "" }}
  return x
}}
test "told" {{
  tool look returns "the answer is blue"
  task t calls look(n: 1) then returns "Blue it is"
  run main()
  expect told t "{text}"
}}
"#
        )
    };
    let says = |text: &str| {
        let p = leash::Program::parse(&program(text)).unwrap_or_else(|e| panic!("{e:?}"));
        p.test()[0].failures.join("\n")
    };
    assert_eq!(says("Look it up."), "");
    let of_tool = says("the answer is blue");
    assert!(of_tool.contains("a tool answered it"), "{of_tool}");
    let of_none = says("green");
    assert!(of_none.contains("never told \"green\""), "{of_none}");
    assert!(!of_none.contains("answered it"), "{of_none}");
}

/// A tool's line that reads an input which the call leaves out does not
/// answer it, and the next one is looked at.
#[test]
fn an_input_left_out_is_none_to_the_line_that_reads_it() {
    plays(
        r#"
use roles { owner }
use tools { run_python }
main() -> Text {
  call run_python(code: "a", stdin: "in") -> a: Text
  call run_python(code: "b") -> b: Text
  return "{a}{b}"
}
test "by its input" {
  run main() as owner
  tool run_python when stdin == "in" returns "1"
  tool run_python returns "2"
  expect result == "12"
}
"#,
    );
}
