//! The commands as a person types them: what they print, what they exit
//! with, and where they keep things. Each test is a mistake once found in
//! the commands and put right.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-commands-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// `leash ARGS` in `dir`: the exit code, and stdout and stderr together.
fn leash_in(dir: &Path, args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .current_dir(dir)
        .env_remove("LEASH_TOKEN")
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

fn events(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

const ASKS: &str = r#"
use roles { owner }
main -> Text {
  ask owner -> ok: Approval { label: "Go on?" }
  say "on"
  return "done"
}
"#;

#[test]
fn two_runs_begun_in_the_same_second_get_journals_of_their_own() {
    let d = scratch("same-second");
    std::fs::write(d.join("main.leash"), ASKS).unwrap();
    let begin = |d: PathBuf| {
        move || {
            Command::new(env!("CARGO_BIN_EXE_leash"))
                .args([
                    "run", "--tenant", "acme", "--runs", "runs", "--view", "lines",
                ])
                .current_dir(&d)
                .output()
                .unwrap()
        }
    };
    // Begun at once, as two people or two scripts would.
    let a = std::thread::spawn(begin(d.clone()));
    let b = begin(d.clone())();
    let a = a.join().unwrap();
    for o in [&a, &b] {
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        assert_eq!(o.status.code(), Some(2), "both wait for the owner: {said}");
    }
    let dir = d.join("runs").join("tenants").join("acme");
    let journals: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    assert_eq!(journals.len(), 2, "{journals:?}");
    for j in &journals {
        let started = events(j)
            .iter()
            .filter(|e| e["kind"] == "run.started")
            .count();
        assert_eq!(started, 1, "{}", j.display());
    }
}

#[test]
fn help_lists_learn_and_judges_and_check_and_test_take_this_directory() {
    let d = scratch("bare");
    let (_, help) = leash_in(&d, &["help"]);
    assert!(help.contains("leash learn  <program>"), "{help}");
    assert!(help.contains("leash judges <program>"), "{help}");
    std::fs::write(
        d.join("main.leash"),
        "main -> Int {\n  return 1\n}\ntest \"one\" {\n  run main()\n  expect result == 1\n}\n",
    )
    .unwrap();
    let (code, said) = leash_in(&d, &["check"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.starts_with("ok: 1 workflow(s)"), "{said}");
    let (code, said) = leash_in(&d, &["test"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("1 test(s), 0 failed"), "{said}");
}

#[test]
fn audit_exits_1_on_a_broken_chain_and_2_on_a_run_not_ended() {
    let d = scratch("audit");
    std::fs::write(d.join("main.leash"), ASKS).unwrap();
    let (code, said) = leash_in(
        &d,
        &[
            "run",
            ".",
            "--journal",
            "r.jsonl",
            "--view",
            "lines",
            "--as",
            "owner",
        ],
    );
    assert_eq!(code, 2, "{said}");
    // Waiting: nothing is wrong, the rest is not reached yet.
    let (code, said) = leash_in(&d, &["audit", ".", "r.jsonl"]);
    assert_eq!(code, 2, "{said}");
    assert!(said.contains("not played yet"), "{said}");
    leash_in(
        &d,
        &["answer", "r.jsonl", "1.1", "approve", "--as", "owner"],
    );
    let (code, said) = leash_in(&d, &["run", ".", "--journal", "r.jsonl", "--view", "lines"]);
    assert_eq!(code, 0, "{said}");
    let (code, said) = leash_in(&d, &["audit", ".", "r.jsonl"]);
    assert_eq!(code, 0, "{said}");
    // An edited line: the chain breaks, without --verify too.
    let text = std::fs::read_to_string(d.join("r.jsonl")).unwrap();
    assert!(text.contains("\"done\""));
    std::fs::write(
        d.join("edited.jsonl"),
        text.replacen("\"output\":\"done\"", "\"output\":\"DONE\"", 1),
    )
    .unwrap();
    let (code, said) = leash_in(&d, &["audit", ".", "edited.jsonl"]);
    assert!(said.contains("chain: BROKEN"), "{said}");
    assert_eq!(code, 1, "{said}");
    let (code, _) = leash_in(&d, &["audit", ".", "edited.jsonl", "--verify"]);
    assert_eq!(code, 1);
}

#[test]
fn explain_reads_on_fail_as_the_engine_does_and_says_what_egress_refused() {
    let d = scratch("explain");
    std::fs::write(
        d.join("main.leash"),
        r#"
use roles { owner }
agent writer {
  provider: local
  model: hub::text::qwen_0_5b
  on fail auth { notify owner "reconnect"  abort }
}
api web {
  url: "https://help.shop.example"
  tool read_page(url: Url) -> Text untrusted get "/page" "Read a page."
}
policy {
  egress allow ["*.shop.example"]
}
main(page: Url = "https://help.shop.example/returns") -> Text {
  agent: writer
  on fail { retry 1  notify owner "no note"  abort }
  note: Text = task thanks {
    goal: "Summarise {page}"
    tools: [read_page]
    ensure note.words >= 3 else "a sentence"
  }
  workflow inner -> Text {
    other: Text = task other {
      goal: "Again"
      ensure other.words >= 3 else "a sentence"
    }
    return other
  }
  return note
}
test "a page elsewhere" {
  run main() as owner
  task thanks calls read_page(url: "https://evil.example/x") returns "Nothing to see here."
  expect failed
}
"#,
    )
    .unwrap();
    let (code, said) = leash_in(&d, &["explain", "."]);
    assert_eq!(code, 0, "{said}");
    // The agent's `on fail` has a section for `auth` alone: every other
    // failure plays the workflow's, and a nested workflow is told so.
    assert!(
        said.contains("when it fails, its workflow's `on fail`: 2 attempts in all, then `owner` is told, then the run fails; an auth failure: `owner` is told, then the run fails (agent `writer`'s `on fail`)"),
        "{said}"
    );
    assert!(
        said.contains(
            "when it fails, the `on fail` of workflow `main` around it: 2 attempts in all"
        ),
        "{said}"
    );
    assert!(!said.contains("no plain `on fail`"), "{said}");
    // The call the engine refused, and why.
    assert!(
        said.contains("the engine refused `web.read_page`: egress:"),
        "{said}"
    );
    assert!(said.contains("is not in `egress allow"), "{said}");
}

#[test]
fn tenants_show_is_text_unless_json_is_asked_and_history_says_no_empty_value() {
    let d = scratch("tenants");
    std::fs::write(d.join("main.leash"), ASKS).unwrap();
    let (code, said) = leash_in(
        &d,
        &[
            "run", ".", "--tenant", "bolt", "--runs", "runs", "--view", "lines",
        ],
    );
    assert_eq!(code, 2, "{said}");
    let (code, said) = leash_in(&d, &["tenants", ".", "show", "bolt", "--runs", "runs"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.starts_with("tenant bolt\n"), "{said}");
    assert!(said.contains("  runs     1: 1 waiting"), "{said}");
    let (_, said) = leash_in(
        &d,
        &[
            "tenants", ".", "show", "bolt", "--runs", "runs", "--format", "json",
        ],
    );
    let v: Value = serde_json::from_str(&said).unwrap_or_else(|e| panic!("{e}: {said}"));
    assert_eq!(v["id"], "bolt");

    leash_in(&d, &["run", ".", "--journal", "h.jsonl", "--view", "lines"]);
    leash_in(
        &d,
        &[
            "answer", "h.jsonl", "1.1", "approve", "--as", "owner", "--who", "ana",
        ],
    );
    let (_, said) = leash_in(&d, &["history", "h.jsonl"]);
    assert!(said.contains("approve by owner (ana)\n"), "{said}");
    assert!(!said.contains(": none"), "{said}");
}

#[test]
fn knowledge_takes_lock_before_or_after_the_program() {
    let d = scratch("knowledge");
    std::fs::create_dir_all(d.join("kb")).unwrap();
    std::fs::write(
        d.join("kb/returns.md"),
        "# Returns\n\nWithin thirty days.\n",
    )
    .unwrap();
    std::fs::write(
        d.join("main.leash"),
        "knowledge policies { from: \"kb/*.md\"  lock }\nmain -> Int {\n  return 1\n}\n",
    )
    .unwrap();
    let (code, said) = leash_in(&d, &["check", "."]);
    assert_eq!(code, 1);
    assert!(
        said.contains("`leash knowledge <program> lock` writes it"),
        "{said}"
    );
    let (code, said) = leash_in(&d, &["knowledge", "lock", "."]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("policies: 1 file(s) locked"), "{said}");
    let (code, said) = leash_in(&d, &["knowledge", ".", "lock"]);
    assert_eq!(code, 0, "{said}");
    let (code, said) = leash_in(&d, &["check", "."]);
    assert_eq!(code, 0, "{said}");
}

#[test]
fn status_says_the_kind_of_each_failure_and_what_a_batch_gathered() {
    let d = scratch("status");
    let j = d.join("r.jsonl");
    let ev = |n: usize, addr: &str, path: &str, kind: &str, data: Value| {
        json!({"ts": 1_800_000_000_000u64 + n as u64, "plan": "p", "addr": addr, "path": path, "kind": kind,
               "k": format!("{addr}|{kind}|{n}"), "data": data})
        .to_string()
    };
    let lines = [
        ev(
            0,
            "1",
            "main",
            "run.started",
            json!({"workflow": "main", "by": "owner",
            "origin": {"signal": "order", "from": "gather", "gathered": 3,
                       "first": 1_800_000_000_000u64, "last": 1_800_000_060_000u64}}),
        ),
        ev(1, "1", "main", "workflow.started", json!({})),
        ev(
            2,
            "1.1",
            "main/draft",
            "task.started",
            json!({"attempt": 1}),
        ),
        ev(
            3,
            "1.1",
            "main/draft",
            "task.attempt_failed",
            json!({"attempt": 1, "kind": "auth", "reason": "agent `clerk`: HTTP 401: invalid api key"}),
        ),
        ev(
            4,
            "1.1",
            "main/draft",
            "task.started",
            json!({"attempt": 2}),
        ),
        ev(
            5,
            "1.1",
            "main/draft",
            "task.attempt_failed",
            json!({"attempt": 2, "kind": "auth", "reason": "agent `clerk`: HTTP 401: invalid api key"}),
        ),
        ev(
            6,
            "1.1",
            "main/draft",
            "task.started",
            json!({"attempt": 3}),
        ),
        ev(
            7,
            "1.1",
            "main/draft",
            "task.attempt_failed",
            json!({"attempt": 3, "kind": "output", "reason": "ensure failed: x"}),
        ),
        ev(
            8,
            "1.1",
            "main/draft",
            "task.failed",
            json!({"kind": "output", "reason": "ensure failed: x"}),
        ),
    ];
    std::fs::write(&j, lines.join("\n") + "\n").unwrap();
    let (_, said) = leash_in(&d, &["status", "r.jsonl", "--view", "lines"]);
    assert!(
        said.contains("begun by: signal order, gathered: 3 signal(s), from "),
        "{said}"
    );
    assert!(!said.contains("from run  at step"), "{said}");
    // One that was asked for at an endpoint says which, and how.
    for (more, line) in [
        (json!({}), "begun by: a call of the endpoint /desk\n"),
        (
            json!({"mcp": {"client": "desktop"}}),
            "begun by: a call of the endpoint /desk, over MCP (desktop)\n",
        ),
        (
            json!({"a2a": {"message": "m1"}}),
            "begun by: a call of the endpoint /desk, by another agent (A2A)\n",
        ),
    ] {
        let mut first: Value = serde_json::from_str(&lines[0]).unwrap();
        let mut origin = json!({"endpoint": "/desk"});
        let more = more.as_object().unwrap().clone();
        origin.as_object_mut().unwrap().extend(more);
        first["data"]["origin"] = origin;
        std::fs::write(d.join("e.jsonl"), format!("{first}\n")).unwrap();
        let (_, said) = leash_in(&d, &["status", "e.jsonl", "--view", "lines"]);
        assert!(said.contains(line), "{said}");
    }
    assert!(
        said.contains("3 attempt(s) refused (2 auth, 1 output)"),
        "{said}"
    );
    assert!(
        said.contains("draft  failed  [output] ensure failed: x"),
        "{said}"
    );
}

#[test]
fn a_run_with_no_as_is_its_first_role_as_written_and_one_with_no_roles_is_by_nobody() {
    let d = scratch("roles");
    std::fs::write(
        d.join("main.leash"),
        r#"
use roles { owner, marketing }
signal launched: Text
main(name: Text = "a") -> Text {
  on signal launched as marketing
  say "hi {name}"
  return name
}
"#,
    )
    .unwrap();
    let (code, said) = leash_in(&d, &["run", ".", "--view", "lines"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("run.started         main by owner"), "{said}");
    let n = scratch("no-roles");
    std::fs::write(n.join("main.leash"), "main -> Int {\n  return 1\n}\n").unwrap();
    let (_, said) = leash_in(&n, &["run", ".", "--view", "lines"]);
    assert!(said.contains("run.started         main  plan"), "{said}");
    assert!(!said.contains(" by  "), "{said}");
}

#[test]
fn a_signal_said_again_under_its_id_begins_nothing_again() {
    let d = scratch("emit");
    std::fs::write(
        d.join("main.leash"),
        r#"
use roles { owner }
signal ping: Text
workflow celebrate(what: Text) -> Text {
  on signal ping as owner
  say "{what}"
  return what
}
"#,
    )
    .unwrap();
    let (code, said) = leash_in(
        &d,
        &[
            "emit", ".", "ping", "--as", "owner", "--value", "\"x\"", "--id", "p-1", "--runs",
            "runs",
        ],
    );
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("began celebrate as owner"), "{said}");
    let (code, said) = leash_in(
        &d,
        &[
            "emit", ".", "ping", "--as", "owner", "--value", "\"x\"", "--id", "p-1", "--runs",
            "runs",
        ],
    );
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("already received"), "{said}");
    assert!(said.contains("celebrate began with it already"), "{said}");
    assert!(!said.contains("began celebrate as owner"), "{said}");
}

#[test]
fn answering_a_run_that_is_not_there_says_so() {
    let d = scratch("answer");
    let (code, said) = leash_in(
        &d,
        &[
            "answer",
            "runs/nope.jsonl",
            "1.1",
            "approve",
            "--as",
            "owner",
        ],
    );
    assert_eq!(code, 1);
    assert_eq!(said.trim(), "runs/nope.jsonl: no such run");
}

#[test]
fn rules_reads_the_board_beside_runs_kept_in_this_directory() {
    let d = scratch("rules");
    std::fs::write(
        d.join("main.leash"),
        r#"
use roles { owner, clerk }
api shop {
  url: "https://shop.example"
  tool refund(order: Text, cents: Int) -> Text once post "/refunds" "Refund an order."
}
policy {
  rule refunds for shop.refund {
    auto      when cents <= 2000
    ask owner otherwise
    owner may change it up to auto when cents <= 20000
  }
}
main(order: Text = "A-1", cents: Int = 100) -> Text {
  access { run: [clerk, owner] decide: [owner] }
  call refund(order: order, cents: cents) -> r: Text
  return r
}
"#,
    )
    .unwrap();
    // A board in this directory, as a run kept here writes it.
    let (code, said) = leash_in(
        &d,
        &[
            "rules",
            ".",
            "set",
            "refunds",
            "auto",
            "when",
            "cents <= 5000",
            "--as",
            "owner",
            "--board",
            "board.json",
        ],
    );
    assert_eq!(code, 0, "{said}");
    assert!(d.join("board.json").exists());
    let (code, said) = leash_in(&d, &["rules", "."]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("auto when cents <= 5000"), "{said}");
    assert!(!said.contains("now: code"), "{said}");
}

#[test]
fn a_test_reads_today_and_started_and_files_leaves_the_engine_s_folders_out() {
    let d = scratch("today");
    std::fs::create_dir_all(d.join("runs/.versions/abc")).unwrap();
    std::fs::write(d.join("runs/.versions/abc/main.leash"), "old").unwrap();
    std::fs::create_dir_all(d.join(".leash/runs")).unwrap();
    std::fs::write(d.join(".leash/runs/x.leash"), "old").unwrap();
    std::fs::write(
        d.join("main.leash"),
        r#"
main -> List<Text> {
  say "{started.to_date}"
  return files("*.leash")
}
test "the day, and the program's own files" {
  clock "2027-03-08T14:05:00Z"
  run main()
  expect done
  expect today == "2027-03-08"
  expect started == "2027-03-08T14:05:00Z"
  expect started.to_date == "2027-03-08"
  expect result == ["main.leash"]
}
"#,
    )
    .unwrap();
    let (code, said) = leash_in(&d, &["test", "."]);
    assert_eq!(code, 0, "{said}");
    // A wrong line in a test names every line a test takes.
    std::fs::write(
        d.join("main.leash"),
        "main -> Int {\n  return 1\n}\ntest \"x\" {\n  agent w\n}\n",
    )
    .unwrap();
    let (_, said) = leash_in(&d, &["check", "."]);
    assert!(
        said.contains("`later`, `clock`, `tenant`, `signal`"),
        "{said}"
    );
}

/// A stand-in for a model server that speaks OpenAI's protocol: every model
/// sorts every message as `question`, in 100 tokens in and 10 out.
fn stand_in() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut s = s;
                let mut buf = vec![];
                let mut chunk = [0u8; 8192];
                let body = loop {
                    let n = s.read(&mut chunk).unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf).to_string();
                    if let Some(i) = text.find("\r\n\r\n") {
                        let len = text[..i]
                            .lines()
                            .find_map(|l| {
                                l.to_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                            })
                            .unwrap_or(0);
                        if buf.len() >= i + 4 + len {
                            break String::from_utf8_lossy(&buf[i + 4..i + 4 + len]).to_string();
                        }
                    }
                };
                let req: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                let out = req["tools"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|t| t["function"]["name"] == "submit")
                    .and_then(|t| t["function"]["parameters"]["required"][0].as_str())
                    .unwrap_or("kind")
                    .to_string();
                let answer = json!({
                    "choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [
                        {"id": "c1", "type": "function", "function": {"name": "submit",
                         "arguments": json!({out: "question"}).to_string()}}]},
                        "finish_reason": "tool_calls"}],
                    "usage": {"prompt_tokens": 100, "completion_tokens": 10}
                })
                .to_string();
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                    answer.len()
                );
            });
        }
    });
    port
}

#[test]
fn eval_on_another_model_is_counted_at_that_model_s_price_and_lists_every_miss() {
    let port = stand_in();
    let d = scratch("eval");
    std::fs::write(
        d.join("main.leash"),
        format!(
            r#"
use roles {{ owner }}
agent big {{
  provider: openai
  url: "http://127.0.0.1:{port}/v1"
  model: "big-one"
  key: STAND_IN_KEY
  price {{ input: "1.00" output: "5.00" currency: USD }}
}}
agent small from big {{
  model: "small-one"
  price {{ input: "0.10" output: "0.50" currency: USD }}
}}
type Kind = "refund" | "question"
workflow sort_one(message: Text, brain: Agent = big) -> Kind {{
  agent: brain
  on fail {{ retry 1  notify owner "No kind"  abort }}
  kind: Kind = task sort {{
    goal: "What does this customer want? {{message}}"
    unchecked: ok
  }}
  return kind
}}
eval "sorted" {{
  cases [{{message: "a", kind: "refund"}}, {{message: "b", kind: "refund"}}, {{message: "c", kind: "refund"}}]
  run sort_one(message: case.message) as owner
  times 3
  score "the right kind": result == case.kind
}}
eval "side by side" {{
  against brain: [big, small]
  cases [{{message: "a", kind: "refund"}}, {{message: "b", kind: "refund"}}, {{message: "c", kind: "refund"}}]
  run sort_one(message: case.message) as owner
  times 3
  score "the right kind": result == case.kind
}}
"#
        ),
    )
    .unwrap();
    std::fs::write(d.join(".env"), "STAND_IN_KEY=x\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(d.join(".env"), std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    // On its own model: nine turns at `big`'s price.
    let (_, said) = leash_in(&d, &["eval", ".", "--eval", "sorted", "--parallel", "1"]);
    assert!(said.contains("cost: 0.001350 USD in all"), "{said}");
    // On `small-one`: at `small`'s price, the agent already on it.
    let (_, said) = leash_in(
        &d,
        &[
            "eval",
            ".",
            "--eval",
            "sorted",
            "--parallel",
            "1",
            "--model",
            "small-one",
        ],
    );
    assert!(said.contains("cost: 0.000135 USD in all"), "{said}");
    // On a model no agent is on with a price: not counted, and said so.
    let (_, said) = leash_in(
        &d,
        &[
            "eval",
            ".",
            "--eval",
            "sorted",
            "--parallel",
            "1",
            "--model",
            "other-one",
        ],
    );
    assert!(
        said.contains("--model other-one: no agent of the program is on it with a `price`"),
        "{said}"
    );
    assert!(!said.contains("0.001350 USD"), "{said}");
    // Side by side: each agent's nine misses, none cut.
    let (_, said) = leash_in(
        &d,
        &["eval", ".", "--eval", "side by side", "--parallel", "1"],
    );
    let small = said
        .split("missed by `small`:")
        .nth(1)
        .unwrap_or_else(|| panic!("{said}"));
    assert_eq!(
        small.lines().filter(|l| l.starts_with("  case ")).count(),
        9,
        "{said}"
    );
}

/// A run played while a signal its `where` refuses lies in the inbox says
/// what it waits for, and ends: it was played for that signal for ever.
#[test]
fn a_signal_that_is_refused_is_not_played_for_again() {
    let d = scratch("refused-signal");
    let src = r#"
use roles { owner }
signal esc: Text
main() -> Text {
  wait for signal esc where e == "right" timeout 1h -> e
  return e ?? "none"
}
"#;
    std::fs::write(d.join("main.leash"), src).unwrap();
    let run = [
        "run",
        "main.leash",
        "--as",
        "owner",
        "--journal",
        "runs/a.jsonl",
    ];
    std::fs::create_dir_all(d.join("runs")).unwrap();
    assert_eq!(leash_in(&d, &run).0, 2);
    let before = events(&d.join("runs/a.jsonl")).len();
    let sent = r#"{"id": "esc-1", "signal": "esc", "value": "wrong", "at": NOW, "by": "owner"}"#;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    std::fs::create_dir_all(d.join("runs/signals")).unwrap();
    std::fs::write(
        d.join("runs/signals/esc-1.json"),
        sent.replace("NOW", &now.to_string()),
    )
    .unwrap();
    let (code, said) = leash_in(&d, &run);
    assert_eq!(code, 2, "{said}");
    assert!(said.contains("waiting for signal esc"), "{said}");
    assert_eq!(events(&d.join("runs/a.jsonl")).len(), before);
}

/// Every event is one line of the plain view, whatever was said in it, and a
/// workflow is found by its name as other systems would write it.
#[test]
fn the_plain_view_is_a_line_for_each_event() {
    let dir = scratch("lines");
    std::fs::write(
        dir.join("main.leash"),
        r#"
use roles { owner }
workflow send_reminder() -> Text {
  say "one\ntwo\r\nthree"
  return "four\nfive"
}
"#,
    )
    .unwrap();
    let args = ["run", ".", "--view", "lines", "--workflow", "send-reminder"];
    let (code, said) = leash_in(&dir, &args);
    assert_eq!(code, 0, "{said}");
    let (events, result) = said.split_once("-- done").unwrap();
    assert!(events.lines().all(|l| l.starts_with('#')), "{said}");
    assert!(events.contains("one two  three"), "{said}");
    assert!(result.contains(r#""four\nfive""#), "{said}");
    let (code, said) = leash_in(&dir, &["run", ".", "--workflow", "send-remainder"]);
    assert_eq!(code, 1, "{said}");
    assert!(
        said.contains("no workflow `send-remainder`. This program has: send_reminder"),
        "{said}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A run that begins another and waits says that the other goes on by itself.
#[test]
fn a_run_that_waits_names_the_run_it_began() {
    let dir = scratch("gone-off");
    std::fs::write(
        dir.join("main.leash"),
        r#"
use roles { owner }
workflow other() -> Text {
  ask owner -> ok: Approval { label: "Other?" }
  return "x"
}
main() {
  spawn other() -> began
  ask owner -> ok: Approval { label: "Go on?" }
}
"#,
    )
    .unwrap();
    let (code, said) = leash_in(&dir, &["run", ".", "--journal", "runs/a.jsonl"]);
    assert_eq!(code, 2, "{said}");
    assert!(
        said.contains("goes on by itself, in a program of its own: `leash runs runs` shows it"),
        "{said}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_step_that_is_a_workflow_goes_by_its_label() {
    let d = scratch("label");
    let src = r#"use roles { owner }
workflow main() -> Text {
  workflow clean_data(word: Text = "x") -> cleaned: Text {
    label: "Clean data"
    return word.upper
  }
  return cleaned
}
"#;
    std::fs::write(d.join("main.leash"), src).unwrap();
    let (code, said) = leash_in(&d, &["run", ".", "--journal", "r.jsonl"]);
    assert_eq!(code, 0, "{said}");
    let status = leash::status(&d.join("r.jsonl").to_string_lossy()).unwrap();
    let steps = status["steps"].as_array().unwrap();
    let labels: Vec<(&str, &Value)> = steps
        .iter()
        .map(|s| (s["path"].as_str().unwrap(), &s["label"]))
        .collect();
    assert_eq!(
        labels,
        [
            ("main", &Value::Null),
            ("main/clean_data", &json!("Clean data"))
        ]
    );
}

/// A `leash run .` that names no folder keeps what is between its runs here:
/// the commands that show it look here too, unless there is a `runs`.
#[test]
fn what_a_plain_run_keeps_is_found_by_the_commands_that_show_it() {
    let d = scratch("kept-here");
    let src = r#"
use roles { owner }
notes desk { seen: Int = 0 }
main() -> Int { note desk.seen += 1  return desk.seen }
"#;
    std::fs::write(d.join("main.leash"), src).unwrap();
    let (code, said) = leash_in(&d, &["run", ".", "--quiet", "yes"]);
    assert_eq!((code, said.trim()), (0, "1"), "{said}");
    let (code, said) = leash_in(&d, &["notes", "."]);
    assert!(code == 0 && said.contains("seen"), "{said}");
    // With a folder of runs that keeps something, that one is meant.
    let (code, said) = leash_in(&d, &["run", ".", "--runs", "runs", "--quiet", "yes"]);
    assert_eq!((code, said.trim()), (0, "1"), "{said}");
    std::fs::write(d.join("board.json"), "{}").unwrap();
    let (code, said) = leash_in(&d, &["notes", "."]);
    assert!(code == 0 && said.contains("seen"), "{said}");
}
