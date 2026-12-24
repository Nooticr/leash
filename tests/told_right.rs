//! What is said of a run, to a person, an agent or the program itself, is
//! what happened: found by people who read Leash for the first time.

use leash::Program;

fn wrong(src: &str) -> String {
    match Program::parse(src) {
        Ok(_) => panic!("it is taken"),
        Err(e) => e.join("\n"),
    }
}

/// The tests of a program pass.
fn holds(src: &str) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let tests = p.test();
    assert!(!tests.is_empty());
    for t in tests {
        assert!(t.failures.is_empty(), "{}: {:?}", t.name, t.failures);
    }
}

/// The message of `on error`, of `on cancel` and of `on finalize` reads why
/// the run ended; one of a hook that begins before that is known does not.
#[test]
fn a_hook_reads_why_the_run_ended() {
    let shop = r#"
use roles { owner }
api shop { url: "https://shop.example"  tool stock(item: Text) -> Int reads get "/stock/{item}" "How many are left." }
"#;
    holds(&format!(
        r#"{shop}
main(item: Text = "tea") -> Int {{
  on error {{ notify owner "Stopped: {{failure_reason}} ({{failure}})" }}
  on finalize {{ notify owner "Over: {{if stopped {{ "stopped" }} else if failure_reason == "" {{ "well" }} else {{ failure_reason }}}}" }}
  call stock(item: item) -> n: Int {{ on fail {{ abort }} }}
  return n
}}
test "it fails" {{
  run main()
  tool stock fails "400 no such item"
  expect failed
  expect notified owner "Stopped: `call stock`: HTTP 400 no such item (validation)"
  expect notified owner "Over: `call stock`: HTTP 400 no such item"
}}
test "it does not" {{
  run main()
  tool stock returns 3
  expect result == 3
  expect notified owner "Over: well"
}}
"#
    ));
    let e = wrong(&format!(
        r#"{shop}
main(item: Text = "tea") -> Int {{
  after workflow {{ notify owner "Ended: {{failure_reason}}" }}
  call stock(item: item) -> n: Int {{ on fail {{ abort }} }}
  return n
}}
"#
    ));
    assert!(e.contains("failure_reason"), "{e}");
}

/// What a script of a test calls takes the inputs it is given: a call that
/// would be refused for its name shows nothing of the program.
#[test]
fn a_script_calls_a_tool_with_inputs_it_has() {
    let e = wrong(
        r#"
use roles { owner }
api shop { url: "https://x.example"  tool put(path: Text, words: Text) -> Text once put "/f" "Puts." }
agent a { provider: openai  model: "gpt-6-luna" }
/// Write a file.
workflow write_it(file_path: Text) -> Text { return "written {file_path}" }
main() -> Text {
  agent: a
  task work_ -> said: Text { goal: "Write it."  tools: [write_it, put]  ensure said.words >= 1 }
  return said
}
test "a workflow" { run main()  task work_ calls write_it(filepath: "x") returns "Written."  expect done }
test "a tool" { run main()  task work_ calls put(path: "x", text: "1") returns "Written."  expect !called put }
"#,
    );
    for said in [
        "test \"a workflow\": `work_` calls `write_it`, which has no input `filepath` (did you mean `file_path`?)",
        "test \"a tool\": `work_` calls `put`, which has no input `text`",
    ] {
        assert!(e.contains(said), "{e}");
    }
}

/// `work(task)`: a call that waited is one call, `called` holds the calls and
/// not the answer, and `failed` says why one did not do what it was asked.
#[test]
fn the_calls_of_a_task_are_as_they_were_made() {
    holds(
        r#"
use roles { owner }
agent a { provider: openai  model: "gpt-6-luna" }
api shop { url: "https://shop.example"  tool price(of: Text) -> Text reads get "/price" "A price." }
/// Sends it.
workflow slow(body: Text) -> Text {
  wait 2s
  if body == "x" { fail "Refused: 500" }
  return "sent"
}
/// Asks the price.
workflow ask_price(of: Text) -> Text {
  call price(of: of) -> p: Text { on fail { abort } }
  return p
}
main() -> Text {
  agent: a
  task do_it -> said: Text { prompt: "Do it."  tools: [slow, ask_price, price]  ensure said.exists }
  let w = work(do_it)
  let c = w.calls
  say "calls {c.len}: ok {c.first?.ok ?? true}, answer [{c.first?.answer ?? ""}], failed [{c.first?.failed ?? "no"}]"
  say "called [{w.called ?? "nothing"}]"
  return said
}
test "a call that waits, and fails" {
  run main() as owner
  task do_it calls slow(body: "x") then returns "It did not go out."
  later 10s
  expect said "calls 1: ok false, answer [`slow` failed: Refused: 500], failed [`slow` failed: Refused: 500]"
}
test "what the service said is for the program, not the agent" {
  run main() as owner
  tool price fails "HTTP 500: boom"
  task do_it calls ask_price(of: "tea") then returns "No price."
  expect !told do_it "boom"
  expect said "boom"
}
test "the answer is not among the calls" {
  run main() as owner
  tool price returns "40"
  task do_it calls price(of: "tea") then returns "It is forty."
  expect said "called [- shop.price with {\"of\":\"tea\"}: answered \"40\"]"
}
test "nothing was called" {
  run main() as owner
  task do_it returns "Hello."
  expect said "called [nothing]"
}
"#,
    );
}

/// What a comparison is measured by is named; `none` is what it is.
#[test]
fn none_is_not_said_to_be_none() {
    holds(
        r#"
use roles { owner }
agent a { provider: openai  model: "gpt-6-luna" }
type Out { grave: Bool, plan: Text? }
main() -> Text {
  agent: a
  task t -> out: Out { goal: "Look."  ensure !out.grave || out.plan != none else "the plan, where it is grave" }
  return out.plan ?? "none"
}
test "refused once" {
  run main()
  task t returns Out { grave: true, plan: none } then returns Out { grave: true, plan: "Rest." }
  expect told t "out.plan != none (out.plan is none): the plan"
  expect result == "Rest."
}
"#,
    );
}

/// A message of the compiler names what the program holds, and no name of the
/// compiler's own.
#[test]
fn a_message_names_what_the_program_holds() {
    let e = wrong(
        r#"
use roles { owner }
workflow play(n: Int) -> Int { ensure n > 0  return n }
main {
  run play(0) { on fail { notify owner "not played"  skip } }
}
"#,
    );
    assert!(e.contains("play") && !e.contains('·'), "{e}");
}

/// A moment before 1970 is one, and has passed; ten years are added in
/// thousandths as in seconds.
#[test]
fn moments_far_away() {
    holds(
        r#"
use roles { owner }
main() -> Text {
  wait until "1969-12-31T23:59:59Z"
  return "1970-01-01T00:00:00Z".add_ms(315360000000)
}
test "they are moments as others are" {
  run main()
  expect "1969-12-31T23:59:59Z".is_moment
  expect result == "1970-01-01T00:00:00Z".add_seconds(315360000)
}
"#,
    );
}
