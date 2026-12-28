//! What people wrote who had only the book, and were answered beside the
//! point: a lambda in another language's form, the address of a web socket,
//! a queue's `status` in the middle of an expression, a recording in which
//! nobody speaks, a key asked for that the run does not use, a folder given
//! and not used, a file named by its whole path, an `expect waiting` above
//! the line that ends the wait.

use leash::Program;
#[cfg(unix)]
use leash::Value;
#[cfg(unix)]
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "refused, but not for `{why}`:\n{said}");
}

fn failures(src: &str) -> Vec<(String, String)> {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    let of = p.test().into_iter();
    of.map(|r| (r.name, r.failures.join("\n"))).collect()
}

fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-plain-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn a_lambda_in_another_languages_form() {
    let of = |xs: &str, l: &str| format!("main(xs: {xs}) -> List<Int> {{ return xs.map({l}) }}");
    refused(&of("List<Int>", "(x) => x + 1"), "`x => ...`");
    refused(&of("List<Int>", "(x: Int) => x + 1"), "says no type");
    refused(
        &of("List<(Int, (Int, Int))>", "(i, (a, b)) => i + a + b"),
        "`(i, pair) => { let (a, b) = pair  a + b }`",
    );
    // What the last one is told to write.
    let said = failures(
        r#"use roles { app }
main() -> List<Int> {
  let xs = [(1, (2, 3))]
  return xs.map((i, pair) => { let (a, b) = pair  i + a + b })
}
test "t" { run main() as app  expect result == [6] }"#,
    );
    assert_eq!(said, [("t".to_string(), String::new())]);
}

#[test]
fn an_address_nothing_is_asked_at() {
    let of = |url: &str| {
        format!(
            r#"api s {{ url: "{url}"  tool t() -> Text get "/x" "X." }}
main() -> Text {{ call t() -> r: Text  return r }}"#
        )
    };
    refused(&of("wss://s.example/live"), "web socket");
    refused(&of("ftp://s.example"), "over https");
    assert!(Program::parse(&of("https://s.example")).is_ok());
}

#[test]
fn a_queues_status_is_a_step_of_its_own() {
    refused(
        r#"type C { id: Text }
queue desk: C by id
main(ids: List<Text>) -> Bool { return ids.any(i => desk.status(i).state == "open") }"#,
        "`let s = desk.status(id)`",
    );
}

#[test]
fn a_recording_in_which_nobody_speaks_is_none() {
    let said = failures(
        r#"use roles { app }
agent ear { provider: openai  model: "hears"  does: speech_to_text }
main(rec: Audio) -> Text {
  task hear -> words: Text? { by: ear  reads: [rec]  ensure true  on fail { retry 1 then skip } }
  return words ?? "nobody spoke"
}
test "spoken"  { run main(rec: "a.wav") as app  task hear returns "hello"  expect result == "hello" }
test "silence" { run main(rec: "a.wav") as app  task hear returns ""       expect result == "nobody spoke" }"#,
    );
    assert!(said.iter().all(|(_, why)| why.is_empty()), "{said:#?}");
}

/// The program of a folder, run by the command line with no key at hand.
fn run(dir: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["run", "main.leash"])
        .args(args)
        .args(["--quiet", "yes"])
        .current_dir(dir)
        .env_remove("ANTHROPIC_API_KEY")
        .output()
        .unwrap();
    let said = [out.stdout, out.stderr].concat();
    (
        out.status.success(),
        String::from_utf8_lossy(&said).into_owned(),
    )
}

#[test]
fn a_run_asks_for_the_keys_it_may_use() {
    let dir = folder("keys");
    std::fs::write(
        dir.join("main.leash"),
        r#"agent writer { provider: anthropic  model: "claude-haiku-5-5" }
workflow sum(n: Int = 1) -> Int { return n + 1 }
workflow twice(n: Int = 1) -> Int { run sum(n) -> a  return a * 2 }
workflow greet(n: Int = 1) -> Text {
  agent: writer
  task hello -> r: Text { goal: "Say hello"  ensure r.words < 9 else "shorter" }
  return r
}
workflow through(n: Int = 1) -> Text { run greet(n) -> r  return r }
"#,
    )
    .unwrap();
    assert_eq!(run(&dir, &["sum"]), (true, "2\n".to_string()));
    assert_eq!(run(&dir, &["twice"]), (true, "4\n".to_string()));
    for asks in ["greet", "through"] {
        let (went, said) = run(&dir, &[asks]);
        assert!(!went && said.contains("ANTHROPIC_API_KEY"), "{said}");
    }
    // Of two agents, only the one of the workflow asked for.
    std::fs::write(
        dir.join("main.leash"),
        r#"agent one { provider: anthropic  model: "claude-haiku-5-5"  key: LEASH_KEY_ONE  url: "http://127.0.0.1:9" }
agent two { provider: anthropic  model: "claude-haiku-5-5"  key: LEASH_KEY_TWO  url: "http://127.0.0.1:9" }
workflow sum(n: Int = 1) -> Int { return n + 1 }
workflow first() -> Text { agent: one  task hello -> r: Text { goal: "Hi"  ensure r.words < 9 }  return r }
workflow second() -> Text { agent: two  task hello -> r: Text { goal: "Hi"  ensure r.words < 9 }  return r }
workflow both() -> Text { run first() -> a  run second() -> b  return a + b }
"#,
    )
    .unwrap();
    for (asked, named) in [
        ("first", [true, false]),
        ("second", [false, true]),
        ("both", [true; 2]),
    ] {
        let (went, said) = run(&dir, &[asked]);
        let says = ["LEASH_KEY_ONE", "LEASH_KEY_TWO"].map(|k| said.contains(k));
        assert!(!went && says == named, "{asked}: {said}");
    }
    // `--runs` alone keeps the run there.
    assert!(run(&dir, &["sum", "--runs", "kept"]).0);
    let kept = std::fs::read_dir(dir.join("kept")).unwrap();
    let named = kept.map(|f| f.unwrap().file_name().to_string_lossy().into_owned());
    let journals: Vec<String> = named.filter(|n| n.ends_with(".jsonl")).collect();
    assert!(
        matches!(&journals[..], [one] if one.starts_with("sum-")),
        "{journals:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn a_file_inside_the_folder_by_its_whole_path() {
    let dir = folder("whole");
    std::fs::write(dir.join("a.txt"), "inside").unwrap();
    std::os::unix::fs::symlink("/etc", dir.join("out")).unwrap();
    let read = |path: String| {
        let args: Value = json!({ "args": [path] });
        let time = std::time::Duration::from_secs(5);
        leash::machine::run(&dir, "cat", &args, time, "k", &Default::default())
    };
    let of = |name: &str| dir.join(name).to_string_lossy().into_owned();
    assert!(read(of("a.txt")).unwrap().to_string().contains("inside"));
    // Nothing outside is reached that way, nor through a link.
    assert!(read("/etc/hostname".into()).is_err());
    assert!(read(of("../a.txt")).is_err());
    assert!(read(of("out/hostname")).is_err());
    // A folder that only begins alike is another.
    assert!(read(format!("{}x/a.txt", dir.display())).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_expect_waiting_above_the_line_that_ends_the_wait() {
    let said = failures(
        r#"use roles { boss }
main(n: Int) -> Int {
  ask boss -> ok: Bool { label: "Go on?" }
  if ok { return n }
  fail "no"
}
test "waits, then goes" {
  run main(n: 1) as boss
  expect waiting
  answer ok with provide true
  expect done
  expect result == 1
}
test "is over" { run main(n: 1) as boss  answer ok with provide true  expect waiting }
test "too early" { run main(n: 1) as boss  expect failed  answer ok with provide true }"#,
    );
    assert_eq!(said[0].1, "");
    assert!(
        said[1].1.contains("expected waiting, the run is done"),
        "{said:?}"
    );
    assert!(
        said[2].1.contains("an `expect` says is of the whole run"),
        "{said:?}"
    );
}

#[test]
fn a_model_that_will_not_is_known_by_its_makers_words() {
    let of = |words: &str| {
        failures(&format!(
            r#"use roles {{ owner }}
agent a {{ provider: anthropic  model: "claude-haiku-5-5" }}
main() -> Text {{
  agent: a
  task look -> r: Text? {{ goal: "Look."  ensure r == none || r != ""  on fail declined {{ skip }} }}
  return r ?? "it would not"
}}
test "t" {{ run main() as owner  task look fails "{words}"  expect result == "it would not" }}
"#
        ))
        .remove(0)
        .1
    };
    for words in [
        "refusal",
        "content_filter",
        "stop_reason: refusal",
        "declined",
        "refusal: cyber",
    ] {
        assert_eq!(of(words), "", "{words}");
    }
    assert_ne!(of("the tool said the card was declined"), "");
}

#[test]
fn a_door_for_what_another_tool_answers() {
    refused(
        r#"use tools { web_search, write_file }
web_search { url: SEARCH_URL  protocol: searxng }
agent a { provider: anthropic  model: "claude-haiku-5-5" }
main(topic: Text) -> Text {
  agent: a
  task look -> out: Text { goal: "Look {topic} up."  tools: [web_search, write_file(folder: "work")]  ensure out.exists }
  return out
}
"#,
        "a workflow of yours stands in its place among the tools: it calls it, and returns `found.vouch(\"why that is safe\")`",
    );
}

#[test]
fn the_most_rounds_of_a_loop_are_said_first() {
    for head in [
        "repeat until n > 2 max 3",
        "repeat max 3 until n > 2",
        "repeat until n > 2 up to 3",
        "repeat until n > 2 at most 3",
    ] {
        let src = format!("main() -> Int {{\n  let m = 1\n  k = {head} {{\n    let n = round\n    yield n\n  }}\n  return k\n}}\n");
        let said = Program::parse(&src).err().unwrap_or_default().join("\n");
        assert!(
            said.contains("`repeat up to 3 until <condition> { ... }`"),
            "{head}: {said}"
        );
    }
    let src = "main() -> Int {\n  k = repeat up to 3 until n > 2 {\n    let n = round\n    yield n\n  }\n  return k\n}\n";
    assert!(Program::parse(src).is_ok());
}
