//! What makes a check good. A check reads what it reads and no more: two
//! things are done so that what it does not read is not left to chance.
//! The engine refuses what is never a result (the task said again), for
//! every program; and a test says which wrong results a task's checks
//! would let through, so that the program's author can close them.

use leash::runtime::Hole;
use leash::Program;

const HEAD: &str = r#"
agent a { provider: anthropic model: "m" key: K }
use roles { owner }
type Fit = "strong" | "weak"
type Lead { company: Text, fit: Fit, reason: Text }
"#;

/// A program with one task and one test that hands in `handed`, and what
/// the test says of it: nothing when the run is done.
fn played(task: &str, handed: &str) -> String {
    let src = format!(
        r#"{HEAD}
workflow main(name: Text = "Ana", about: Text = "Atelier Nord sells furniture.") -> Text {{
  agent: a
  on fail {{ retry 0 then notify owner "x" then abort }}
{task}
  ensure name.len > 0
  return "done"
}}
test "t" {{
  run main() as owner
  task t returns {handed}
  expect done
}}"#
    );
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    let reports = p.test();
    reports[0].failures.join("\n")
}

const WELCOME: &str = r#"  task t -> note: Text {
    goal: "Write one short sentence that welcomes {name} to the team."
    ensure note.contains(name) else "the sentence names {name}"
    ensure note.words <= 40
  }"#;

const QUALIFY: &str = r#"  task t -> lead: Lead {
    goal: "Say whether this company is a strong or a weak fit, and why."
    reads: [about]
    ensure lead.company.contains("Atelier") else "the company is named as it is written"
    ensure lead.reason.words >= 4
  }"#;

/// Each of these was handed in by a real model (SmolLM2 360M, Qwen2.5
/// 0.5B, Gemma 3 1B), and several passed the checks a program had: a
/// goal that names Ana holds "Ana"; a check's words are four words long.
#[test]
fn the_task_said_again_is_not_its_result() {
    // Its goal, word for word.
    let why = played(
        WELCOME,
        r#""Write one short sentence that welcomes Ana to the team.""#,
    );
    assert!(why.contains("`note` is its goal said again"), "{why}");
    // Its goal as it begins, and no word of its own.
    let why = played(WELCOME, r#""Write one short sentence that welcomes Ana""#);
    assert!(why.contains("`note` says its goal again"), "{why}");
    // One of its checks: its words, or the condition as it is written.
    let why = played(WELCOME, r#""the sentence names Ana""#);
    assert!(
        why.contains("`note` is one of its checks said again"),
        "{why}"
    );
    // The place the engine left for it.
    for place in ["<text>", "<note>", "<Ana's note>", "<note text>"] {
        let why = played(WELCOME, &format!("{place:?}"));
        assert!(why.contains("is a place left to fill in"), "{place}: {why}");
    }
    // What the agent is told.
    let why = played(
        &WELCOME.replace(
            "goal:",
            "system: \"You write warm notes for a furniture maker.\"\n    goal:",
        ),
        r#""You write warm notes for a furniture maker.""#,
    );
    assert!(
        why.contains("is what its agent is told said again"),
        "{why}"
    );
}

/// In one text of a record that holds a result, or before an answer, the
/// task said again is a matter of wording: asked about once more, kept, and
/// on the record. (Refused, a note that began "I read the whole pipeline with
/// one ..." cost a run its four creators.)
#[test]
fn the_task_said_again_beside_a_result_is_kept_and_said() {
    let lead = |reason: &str| {
        format!("Lead {{ company: \"Atelier Nord\", fit: \"strong\", reason: \"{reason}\" }}")
    };
    for (task, handed) in [
        (
            WELCOME,
            r#""Write one short sentence that welcomes Ana: Welcome, Ana!""#.to_string(),
        ),
        (QUALIFY, lead("the company is named as it is written")),
        (
            &QUALIFY.replace("words >= 4", "words >= 3"),
            lead("lead.reason.words >= 3"),
        ),
        (
            &QUALIFY.replace("ensure lead.reason.words >= 4", ""),
            lead("reason"),
        ),
    ] {
        let kept =
            format!("{handed}\n  expect event should.unmet in t\n  expect event should.asked in t");
        assert_eq!(played(task, &kept), "", "{handed}");
    }
}

/// The refusal is of what is never a result, and of nothing else.
#[test]
fn a_result_that_only_looks_like_the_task_is_kept() {
    // A sentence that welcomes Ana.
    assert_eq!(played(WELCOME, r#""Welcome to the team, Ana!""#), "");
    // Five of its goal's words in a row are not its goal.
    assert_eq!(
        played(
            WELCOME,
            r#""Ana, here is one short sentence that welcomes you: welcome!""#
        ),
        ""
    );
    // An order two words long is its own result.
    let short = r#"  task t -> note: Text { goal: "Welcome {name}" ensure note.contains(name) }"#;
    assert_eq!(played(short, r#""Welcome, Ana!""#), "");
    assert_eq!(played(short, r#""Welcome Ana""#), "");
    // A goal that is a value: a task may have to give back what it read.
    let value = r#"  task t -> note: Text { goal: "{about}" ensure note.len > 3 }"#;
    assert_eq!(played(value, r#""Atelier Nord sells furniture.""#), "");
    // One word that is a check's word too.
    let yes = r#"  task t -> note: Text { goal: "Is {name} on the team? Answer yes or no." ensure note == "yes" else "yes" }"#;
    assert_eq!(played(yes, r#""yes""#), "");
    // A mark-up of its own is a text like another.
    let html = r#"  task t -> note: Text { goal: "Write the tag for a line break in HTML." ensure note.len > 2 }"#;
    assert_eq!(played(html, r#""<br>""#), "");
    // One of a few texts is a choice, not a text someone wrote: a choice
    // named as its field is a choice.
    let src = format!(
        r#"{HEAD}
type Kind = "kind" | "unkind"
workflow main() -> Kind {{
  agent: a
  on fail {{ retry 0 then notify owner "x" then abort }}
  task t -> kind: Kind {{ goal: "Say whether this reply is kind or unkind." ensure kind == "kind" }}
  ensure kind.exists
  return kind
}}
test "t" {{ run main() as owner  task t returns "kind"  expect done }}"#
    );
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    assert!(p.test()[0].failures.is_empty());
}

fn holes(task: &str, handed: &str) -> Vec<Hole> {
    let src = format!(
        r#"{HEAD}
workflow main(name: Text = "Ana", about: Text = "Atelier Nord sells furniture.") -> Text {{
  agent: a
  on fail {{ retry 0 then notify owner "x" then abort }}
{task}
  ensure name.len > 0
  return "done"
}}
test "t" {{
  run main() as owner
  task t returns {handed}
  expect done
}}"#
    );
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    let reports = p.test();
    assert!(reports[0].failures.is_empty(), "{:?}", reports[0].failures);
    reports[0].holes.clone()
}

fn kinds(found: &[Hole], text: &str) -> Vec<&'static str> {
    found
        .iter()
        .filter(|h| h.text == text)
        .map(|h| h.kind)
        .collect()
}

/// A test hands in a right result; the engine makes wrong ones from it and
/// plays them against the task's checks, with no model. `note.contains(name)`
/// is passed by the name alone: Qwen2.5 0.5B handed in "Ana", and it was
/// accepted.
#[test]
fn a_test_says_which_wrong_results_the_checks_would_let_through() {
    let found = holes(
        WELCOME,
        r#""Welcome to the team, Ana, we are glad you are here!""#,
    );
    // The name alone holds the name. Nothing asks for more than a word.
    assert_eq!(kinds(&found, "note"), ["given back"], "{found:?}");
    assert_eq!(found[0].path, "main/t");
    assert_eq!(found[0].what, "its input `name` given back");
    assert_eq!(found[0].shown, "Ana");
    assert!(!found[0].judged);

    // A floor on its length closes it.
    let floor = WELCOME.replace(
        "ensure note.words <= 40",
        "ensure note.words <= 40\n    ensure note.words >= 4",
    );
    let found = holes(
        &floor,
        r#""Welcome to the team, Ana, we are glad you are here!""#,
    );
    assert!(found.is_empty(), "{found:?}");

    // A task whose only check is that there is something: everything
    // passes, and each way of being wrong is said once.
    let open = r#"  task t -> note: Text { goal: "Write a reply about {name} for the team." reads: [about] ensure note.exists }"#;
    let found = holes(open, r#""Ana joins us on Monday, be kind.""#);
    assert_eq!(
        kinds(&found, "note"),
        ["given back", "beside", "one word", "twenty"],
        "{found:?}"
    );
    // The first input that gets through says it for the others.
    assert_eq!(found[0].what, "its input `about` given back");
}

/// A record is looked at text by text; one of a few texts is not a text
/// someone wrote, and is left alone.
#[test]
fn each_text_of_a_record_is_tried_on_its_own() {
    let found = holes(
        QUALIFY,
        r#"Lead { company: "Atelier Nord", fit: "strong", reason: "They sell furniture and asked for a demo twice." }"#,
    );
    // `company` must hold "Atelier": the input does, and so does itself
    // twenty times; a refusal does not.
    assert_eq!(
        kinds(&found, "lead.company"),
        ["given back", "twenty"],
        "{found:?}"
    );
    // `reason` has a floor and nothing else.
    assert_eq!(
        kinds(&found, "lead.reason"),
        ["given back", "beside", "twenty"],
        "{found:?}"
    );
    assert!(kinds(&found, "lead.fit").is_empty());
    assert!(kinds(&found, "lead").is_empty());
}

/// A check that costs a model turn is not played: what gets past the
/// others is still said, with what stands behind them.
#[test]
fn what_a_judge_stands_behind_is_said_so() {
    let judged = r#"  task t -> note: Text {
    goal: "Write a reply about {name} for the team."
    ensure note.words <= 40
    ensure judge "the reply is about {name} joining the team"
  }"#;
    let src = format!(
        r#"{HEAD}
workflow main(name: Text = "Ana") -> Text {{
  agent: a
  on fail {{ retry 0 then notify owner "x" then abort }}
{judged}
  ensure name.len > 0
  return "done"
}}
test "t" {{
  run main() as owner
  task t returns "Ana joins us on Monday, be kind."
  judge t returns true
  expect done
}}"#
    );
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    let reports = p.test();
    assert!(reports[0].failures.is_empty(), "{:?}", reports[0].failures);
    let found = &reports[0].holes;
    assert_eq!(
        kinds(found, "note"),
        ["given back", "beside", "one word"],
        "{found:?}"
    );
    assert!(found.iter().all(|h| h.judged));
}

/// `leash test` prints them after the tests; `--holes fail` makes them a
/// failure, for a program that means to have none; `--holes off` is silent.
#[test]
fn the_command_shows_them_and_can_fail_on_them() {
    let run = |program: &str, flags: &[&str]| {
        let o = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
            .arg("test")
            .arg(program)
            .args(flags)
            .output()
            .unwrap();
        (
            o.status.code(),
            String::from_utf8_lossy(&o.stdout).to_string(),
        )
    };
    let dir = std::env::temp_dir().join(format!("leash-checks-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = format!(
        r#"{HEAD}
workflow main(name: Text = "Ana") -> Text {{
  agent: a
  on fail {{ retry 0 then notify owner "x" then abort }}
{WELCOME}
  ensure name.len > 0
  return "done"
}}
test "t" {{
  run main() as owner
  task t returns "Welcome to the team, Ana, we are glad you are here!"
  expect done
}}"#
    );
    std::fs::write(dir.join("main.leash"), &src).unwrap();
    let at = dir.to_str().unwrap();
    let (code, said) = run(at, &[]);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("1 test(s), 0 failed"), "{said}");
    assert!(
        said.contains("\n  main/t\n")
            && said.contains("`note` would pass as its input `name` given back (Ana)"),
        "{said}"
    );
    let (code, _) = run(at, &["--holes", "fail"]);
    assert_eq!(code, Some(1));
    let (code, said) = run(at, &["--holes", "off"]);
    assert_eq!(code, Some(0));
    assert!(!said.contains("would pass"), "{said}");
    let (code, _) = run(at, &["--holes", "maybe"]);
    assert_ne!(code, Some(0));

    // What a judge reads is said apart, and is no failure: the author had
    // a model read it, and that is the one check there is for a meaning.
    let judged = src
        .replace(
            "ensure note.words <= 40",
            "ensure note.words <= 40\n    ensure judge \"the sentence welcomes {name}\"",
        )
        .replace("  expect done", "  judge t returns true\n  expect done");
    std::fs::write(dir.join("main.leash"), judged).unwrap();
    let (code, said) = run(at, &["--holes", "fail"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(!said.contains("would let a wrong result through"), "{said}");
    assert!(
        said.contains("held by a `judge` or a `check` alone")
            && said.contains("`note` is held by it against its input `name` given back (Ana)")
            && said.contains("`leash test --holes ask` asks it for real"),
        "{said}"
    );
}

/// The examples one starts from have no hole a computation could close:
/// what is left in them is read by a `judge` or a `check`. (Five examples
/// that show other parts of the language are as they were, and `leash
/// test` says what theirs let through.)
#[test]
fn the_examples_one_starts_from_have_no_open_hole() {
    for name in [
        "hello", "start", "welcome", "small", "studio", "project", "sdr", "verified", "machine",
    ] {
        let p = Program::load(&format!("examples/{name}"))
            .unwrap_or_else(|e| panic!("{name}: {}", e.join("\n")));
        let reports = p.test();
        assert!(!reports.is_empty(), "{name}");
        for r in &reports {
            assert!(r.failures.is_empty(), "{name}: {:?}", r.failures);
        }
        let open: Vec<String> = reports
            .iter()
            .flat_map(|r| &r.holes)
            .filter(|h| !h.judged)
            .map(|h| format!("{} `{}` {}", h.path, h.text, h.what))
            .collect();
        assert!(open.is_empty(), "{name}: {open:#?}");
    }
}

/// A model server on a local port that answers a judge's question as
/// `says` decides, from what it was asked.
fn judge_server(says: fn(&str) -> bool) -> String {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/v1",
        listener.local_addr().unwrap().port()
    );
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).unwrap();
            let asked: serde_json::Value = serde_json::from_slice(&body).unwrap();
            let question = asked["messages"]
                .as_array()
                .and_then(|m| m.last())
                .and_then(|m| m["content"].as_str())
                .unwrap_or_default()
                .to_string();
            let verdict = format!(
                r#"{{"tool": "verdict", "args": {{"pass": {}}}}}"#,
                says(&question)
            );
            let reply = serde_json::json!({
                "choices": [{"message": {"role": "assistant", "content": verdict}}],
                "usage": {"prompt_tokens": 10, "completion_tokens": 5}
            })
            .to_string();
            let mut out = &stream;
            write!(out, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len()).unwrap();
        }
    });
    url
}

/// A judge is a model, and a model is measured: `leash test --holes ask`
/// puts to each judge, for real, the wrong results it alone stands
/// against, and the right one its test hands in. (Asked this way, Gemma 3
/// 1B said yes to fifty-six wrong results in fifty-six.)
#[test]
fn a_judge_is_asked_for_real_whether_it_can_say_no() {
    let asked = |says: fn(&str) -> bool, name: &str| {
        let url = judge_server(says);
        let dir = std::env::temp_dir().join(format!("leash-ask-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = format!(
            r#"
agent a {{ provider: openai url: "{url}" model: "tiny" tool_calls: json }}
use roles {{ owner }}
workflow main(name: Text = "Ana") -> Text {{
  agent: a
  on fail {{ retry 0 then notify owner "x" then abort }}
  task t -> note: Text {{
    goal: "Write one short sentence that welcomes {{name}} to the team."
    ensure note.contains(name) else "the sentence names {{name}}"
    ensure note.words <= 40
    ensure judge "the sentence welcomes {{name}}"
  }}
  ensure name.len > 0
  return "done"
}}
test "t" {{
  run main() as owner
  task t returns "Welcome to the team, Ana, we are glad you are here!"
  judge t returns true
  expect done
}}"#
        );
        std::fs::write(dir.join("main.leash"), src).unwrap();
        let o = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
            .args(["test", dir.to_str().unwrap(), "--holes", "ask"])
            .output()
            .unwrap();
        (
            o.status.code(),
            String::from_utf8_lossy(&o.stdout).to_string(),
        )
    };
    // A judge that reads: no to the name alone, yes to the sentence.
    let (code, said) = asked(|q| q.contains("glad you are here"), "reads");
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains("held by its judge (no, 3 times in 3)")
            && said.contains("`note`: its input `name` given back (Ana)"),
        "{said}"
    );
    // A judge that says yes to anything is found out, and is a failure.
    let (code, said) = asked(|_| true, "blind");
    assert_eq!(code, Some(1), "{said}");
    assert!(
        said.contains("a judge that says yes to a wrong result")
            && said.contains("`note`: yes 3 time(s) in 3 to its input `name` given back (Ana)"),
        "{said}"
    );
    // And so is one that says no to the right result every time.
    let (code, said) = asked(|_| false, "deaf");
    assert_eq!(code, Some(1), "{said}");
    assert!(
        said.contains("a judge that says no to the result its own test hands in")
            && said.contains("no 3 time(s) in 3 to"),
        "{said}"
    );
}

/// A check over a list says which item it does not hold for. Told only
/// "every metric is named with a word of the report", Qwen2.5 3B handed in
/// the same list three times.
#[test]
fn a_check_over_a_list_names_the_item_it_fails_for() {
    let list = r#"  task t -> words: List<Text> {
    goal: "List three words about {name}."
    ensure words.all(w => w.len <= 5) else "short words"
  }"#;
    let why = played(list, r#"["warm", "considerate", "kind"]"#);
    assert!(
        why.contains("short words") && why.contains("it does not hold for item 2: considerate"),
        "{why}"
    );
    assert_eq!(played(list, r#"["warm", "calm", "kind"]"#), "");
}

/// The five published workflows written again in `compare/leash` compile,
/// and their tests pass with no model.
#[test]
fn the_compared_workflows_compile_and_pass_their_tests() {
    for name in ["chain", "parallel", "route", "evaluator", "orchestrator"] {
        let p = Program::load(&format!("compare/leash/{name}"))
            .unwrap_or_else(|e| panic!("{name}: {}", e.join("\n")));
        let reports = p.test();
        assert!(!reports.is_empty(), "{name}");
        for r in &reports {
            assert!(r.failures.is_empty(), "{name}: {:?}", r.failures);
        }
    }
}
