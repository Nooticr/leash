//! Choosing a model: one eval played by several agents and the choice its
//! bars point to, what an agent says it holds and cannot do, and how fast
//! the models were. Stand-in servers answer; no model is asked.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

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

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn scratch(name: &str) -> String {
    scratch_path(name).to_string_lossy().to_string()
}

fn scratch_path(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-choosing-test-{}", std::process::id()));
    let p = dir.join(name);
    let _ = std::fs::remove_dir_all(&p);
    let _ = std::fs::remove_file(&p);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    p
}

type Seen = Arc<Mutex<Vec<Value>>>;

/// A server that speaks the chat protocol: it answers each request with the
/// next of `replies` (the last again), after `pause_ms`, and keeps what it
/// was asked.
fn server(replies: Vec<Value>, pause_ms: u64) -> (String, Seen) {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/v1",
        listener.local_addr().unwrap().port()
    );
    let seen: Seen = Arc::new(Mutex::new(vec![]));
    let sink = seen.clone();
    std::thread::spawn(move || {
        for (i, stream) in listener.incoming().flatten().enumerate() {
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
            sink.lock()
                .unwrap()
                .push(serde_json::from_slice(&body).unwrap());
            std::thread::sleep(std::time::Duration::from_millis(pause_ms));
            let reply = replies[i.min(replies.len() - 1)].to_string();
            let mut out = &stream;
            write!(out, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len()).unwrap();
        }
    });
    (url, seen)
}

fn said(label: &str) -> Value {
    json!({"choices": [{"message": {"role": "assistant", "content": json!({"label": label}).to_string()}}],
        "usage": {"prompt_tokens": 100, "completion_tokens": 10}})
}

/// A two-case eval that every agent named in `against` plays. `big` and
/// `small` are two servers; each agent is told what to be.
fn comparison(big: &str, small: &str, extra: &str, against: &str) -> String {
    format!(
        r#"
agent big {{ provider: openai url: "{big}" model: "big-one" tool_calls: json {extra}
  price {{ input: "1.00" output: "5.00" currency: USD }} }}
agent small {{ provider: openai url: "{small}" model: "small-one" tool_calls: json
  price {{ input: "0.10" output: "0.50" currency: USD }} }}
use roles {{ owner }}
workflow classify(text: Text, brain: Agent = big) -> Text {{
  agent: brain
  access {{ decide: [owner] }}
  on fail {{ notify owner "x" abort }}
  task sort -> label: Text {{ goal: "Positive or negative? {{text}}" ensure label == "positive" || label == "negative" }}
  return label
}}

eval "which model sorts" {{
  {against}
  cases [ {{ text: "I love it", expect: "positive" }}, {{ text: "I hate it", expect: "negative" }} ]
  run classify(text: case.text) as owner
  score "the right label": result == case.expect at least 90%
}}
"#
    )
}

const AGAINST: &str = "against brain: [big, small]";

fn options(dir: &std::path::Path) -> leash::evaluate::Options {
    leash::evaluate::Options {
        dir: Some(dir.to_path_buf()),
        parallel: 1,
        ..Default::default()
    }
}

// ------------------------------------------------------------ against

/// One eval, two agents: each plays every case on its own server, and the
/// report sets them side by side and names the one the bar points to.
#[test]
fn an_eval_against_several_agents_plays_each_and_sets_them_side_by_side() {
    let (big, big_seen) = server(vec![said("positive"), said("negative")], 20);
    let (small, small_seen) = server(vec![said("positive"), said("positive")], 5);
    let p = accepted(&comparison(&big, &small, "", AGAINST));
    let dir = scratch_path("against");
    let r = leash::evaluate::run(&p, &p.file.evals[0], &options(&dir)).unwrap();
    // Two cases each, two agents: 4 runs, every one done.
    assert_eq!(
        (r["runs"].clone(), r["done"].clone()),
        (json!(4), json!(4)),
        "{r}"
    );
    assert_eq!(r["against"], "brain");
    let agents = r["agents"].as_array().unwrap();
    assert_eq!(agents.len(), 2);
    assert_eq!(agents[0]["agent"], "big");
    assert_eq!(agents[0]["scores"][0]["held"], 2, "{r}");
    assert_eq!(agents[0]["met"], true);
    assert_eq!(agents[1]["agent"], "small");
    assert_eq!(agents[1]["scores"][0]["held"], 1, "{r}");
    assert_eq!(agents[1]["scores"][0]["met"], false);
    assert_eq!(agents[1]["model"], "small-one");
    // Each agent was asked by its own runs and by no others.
    assert_eq!(big_seen.lock().unwrap().len(), 2);
    assert_eq!(small_seen.lock().unwrap().len(), 2);
    assert_eq!(big_seen.lock().unwrap()[0]["model"], "big-one");
    assert_eq!(small_seen.lock().unwrap()[0]["model"], "small-one");
    // Money is each agent's own price: 2 turns of 100 in, 10 out.
    assert_eq!(agents[0]["cost"]["money"]["USD"], "0.000300", "{r}");
    assert_eq!(agents[1]["cost"]["money"]["USD"], "0.000030", "{r}");
    // How fast the models wrote: tokens over the time of their turns.
    assert!(
        agents[0]["tokens_per_second"].as_f64().unwrap() > 0.0,
        "{r}"
    );
    assert!(agents[0]["cost"]["model_ms"].as_u64().unwrap() >= 40, "{r}");
    // The one that holds the bar is the choice; the other is not.
    assert_eq!(r["choice"]["agent"], "big", "{r}");
    assert_eq!(r["met"], true);
    // A journal for each agent's run, kept apart.
    assert!(dir.join("big").join("case1-run1.jsonl").exists());
    assert!(dir.join("small").join("case2-run1.jsonl").exists());
    let text = leash::evaluate::text(&r);
    for needle in [
        "`brain` one of: big, small",
        "big-one",
        "small-one",
        "the right label",
        "2/2 100.0%",
        "1/2 50.0% !",
        "(! is under its `at least`)",
        "tokens/s written",
        "choice: `big`: the only agent that holds every `at least`",
        "missed by `small`:",
    ] {
        assert!(text.contains(needle), "no `{needle}` in:\n{text}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Of the agents that hold the bar, the cheapest is the choice; with no price
/// to tell them apart, the fastest; with no bar, nobody.
#[test]
fn the_choice_is_the_cheapest_agent_that_holds_every_bar() {
    // Both always right: `small` is the cheaper, and is chosen.
    let (big, _) = server(vec![said("positive"), said("negative")], 0);
    let (small, _) = server(vec![said("positive"), said("negative")], 0);
    let p = accepted(&comparison(&big, &small, "", AGAINST));
    let dir = scratch_path("cheapest");
    let r = leash::evaluate::run(&p, &p.file.evals[0], &options(&dir)).unwrap();
    assert_eq!(r["choice"]["agent"], "small", "{r}");
    assert_eq!(r["choice"]["by"], "cost");
    assert_eq!(r["choice"]["fit"], json!(["big", "small"]));
    assert!(leash::evaluate::text(&r).contains("the cheapest of the 2 that do"));

    // The order the eval names them in does not decide it.
    let (big, _) = server(vec![said("positive"), said("negative")], 0);
    let (small, _) = server(vec![said("positive"), said("negative")], 0);
    let flipped = comparison(&big, &small, "", "against brain: [small, big]");
    let p = accepted(&flipped);
    let r = leash::evaluate::run(&p, &p.file.evals[0], &options(&dir)).unwrap();
    assert_eq!(r["choice"]["agent"], "small", "{r}");

    // No `at least`: nothing says what is good enough.
    let (big, _) = server(vec![said("positive"), said("negative")], 0);
    let (small, _) = server(vec![said("positive"), said("negative")], 0);
    let loose = comparison(&big, &small, "", AGAINST).replace(" at least 90%", "");
    let p = accepted(&loose);
    let r = leash::evaluate::run(&p, &p.file.evals[0], &options(&dir)).unwrap();
    assert!(r["choice"]["agent"].is_null(), "{r}");
    assert!(
        leash::evaluate::text(&r).contains("choice: none: no score has an `at least`"),
        "{}",
        leash::evaluate::text(&r)
    );

    // No price: the faster of those that hold the bar.
    let (slow, _) = server(vec![said("positive"), said("negative")], 60);
    let (quick, _) = server(vec![said("positive"), said("negative")], 0);
    let unpriced = comparison(&slow, &quick, "", AGAINST)
        .replace(
            "price { input: \"1.00\" output: \"5.00\" currency: USD }",
            "",
        )
        .replace(
            "price { input: \"0.10\" output: \"0.50\" currency: USD }",
            "",
        );
    let p = accepted(&unpriced);
    let r = leash::evaluate::run(&p, &p.file.evals[0], &options(&dir)).unwrap();
    assert_eq!(r["choice"]["agent"], "small", "{r}");
    assert_eq!(r["choice"]["by"], "time", "{r}");

    // Nobody holds the bar: none is chosen, and the exit says so.
    let (wrong_a, _) = server(vec![said("negative"), said("positive")], 0);
    let (wrong_b, _) = server(vec![said("negative"), said("positive")], 0);
    let p = accepted(&comparison(&wrong_a, &wrong_b, "", AGAINST));
    let r = leash::evaluate::run(&p, &p.file.evals[0], &options(&dir)).unwrap();
    assert!(r["choice"]["agent"].is_null(), "{r}");
    assert_eq!(r["met"], false);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `--against` plays the eval with other agents; an eval with no `against`
/// has nothing for it to replace.
#[test]
fn the_agents_of_an_against_can_be_replaced_from_outside() {
    let (big, big_seen) = server(vec![said("positive"), said("negative")], 0);
    let (small, small_seen) = server(vec![said("positive"), said("negative")], 0);
    let p = accepted(&comparison(&big, &small, "", AGAINST));
    let dir = scratch_path("replaced");
    let mut opts = options(&dir);
    opts.against = Some(vec!["small".into(), "big".into()]);
    let r = leash::evaluate::run(&p, &p.file.evals[0], &opts).unwrap();
    assert_eq!(r["agents"][0]["agent"], "small");
    assert_eq!(r["agents"][1]["agent"], "big");
    assert_eq!(big_seen.lock().unwrap().len(), 2);
    assert_eq!(small_seen.lock().unwrap().len(), 2);
    opts.against = Some(vec!["big".into(), "huge".into()]);
    let e = leash::evaluate::run(&p, &p.file.evals[0], &opts).unwrap_err();
    assert!(
        e.contains(
            "--against names `huge`, which is not an agent of the program (there is: big, small)"
        ),
        "{e}"
    );
    let plain = comparison(&big, &small, "", "");
    let p = accepted(&plain.replace(
        "run classify(text: case.text)",
        "run classify(text: case.text, brain: small)",
    ));
    opts.against = Some(vec!["big".into(), "small".into()]);
    let e = leash::evaluate::run(&p, &p.file.evals[0], &opts).unwrap_err();
    assert!(e.contains("it has no `against`"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_against_is_held_to_what_exists() {
    let (big, _) = server(vec![said("positive")], 0);
    let (small, _) = server(vec![said("positive")], 0);
    let ok = comparison(&big, &small, "", AGAINST);
    accepted(&ok);
    let bad = |from: &str, to: &str, why: &str| refused(&ok.replace(from, to), why);
    bad(
        AGAINST,
        "against model: [big, small]",
        "`against model`, and `classify` has no such input (it takes `text`, `brain`)",
    );
    bad(
        AGAINST,
        "against text: [big, small]",
        "hands agents to an input of type `Agent`, and `text` is a Text",
    );
    bad(
        "run classify(text: case.text)",
        "run classify(text: case.text, brain: big)",
        "`brain` is given by `against`; take it out of `run`",
    );
    bad(
        AGAINST,
        "against brain: [big]",
        "`against` sets two agents or more side by side",
    );
    bad(
        AGAINST,
        "against brain: [big, big]",
        "`against` names `big` twice",
    );
    bad(
        AGAINST,
        "against brain: [big, smal]",
        "`against` names `smal`, which is not an agent (did you mean `small`?)",
    );
    bad(
        AGAINST,
        "against brain: [big, small]\n  against brain: [big, small]",
        "an eval says `against` once",
    );
    // An agent that has to be given something is not one a bare name gives.
    refused(
        &ok.replace(
            "agent small {",
            "agent needy(tone: Text) { provider: openai url: \"http://x.invalid\" model: \"m\" }\nagent small {",
        )
        .replace(AGAINST, "against brain: [big, needy]"),
        "`against` names `needy`, which takes inputs",
    );
}

// ------------------------------------------------------------ limits

const LIMITED: &str = r#"
agent small { provider: openai url: "URL" model: "tiny" tool_calls: json context: 400 max_tokens: 50 }
agent big { provider: openai url: "BIG" model: "huge" tool_calls: json context: 100000 }
use roles { owner }
workflow main(story: Text) -> Text {
  agent: small
  on fail { escalate to big  notify owner "x"  abort }
  task shorten -> note: Text {
    goal: "Summarise in one line: {story}"
    ensure note.len > 3
  }
  ensure note.exists
  return note
}"#;

fn story(chars: usize) -> Value {
    json!(format!(
        "Once upon a time. {}",
        "and on it went ".repeat(chars / 15)
    ))
}

/// A turn that surely does not fit the model's context is not asked: the
/// attempt fails, says why, and the task goes up to the agent with room.
#[test]
fn a_turn_too_long_for_the_context_is_not_asked_and_goes_to_an_agent_with_room() {
    let (small, small_seen) = server(
        vec![
            json!({"choices": [{"message": {"role": "assistant", "content": "{\"note\": \"short\"}"}}], "usage": {}}),
        ],
        0,
    );
    let (big, big_seen) = server(
        vec![
            json!({"choices": [{"message": {"role": "assistant", "content": "{\"note\": \"a fine summary\"}"}}], "usage": {}}),
        ],
        0,
    );
    let p = accepted(&LIMITED.replace("URL", &small).replace("BIG", &big));
    // Short enough: the small model takes it, and no other is asked.
    let j = scratch("fits.jsonl");
    let r = Engine::live(&p)
        .journal(&j)
        .run(None, &json!({"story": "a cat sat"}), &json!({}), "owner")
        .unwrap();
    assert!(
        matches!(r.outcome, Outcome::Done(ref v) if v == "short"),
        "{:?}",
        r.outcome
    );
    assert_eq!(small_seen.lock().unwrap().len(), 1);
    assert_eq!(big_seen.lock().unwrap().len(), 0);

    // Too long for 400 tokens: small is not asked at all, big answers.
    let j = scratch("too-long.jsonl");
    let before = small_seen.lock().unwrap().len();
    let r = Engine::live(&p)
        .journal(&j)
        .run(None, &json!({"story": story(3000)}), &json!({}), "owner")
        .unwrap();
    assert!(
        matches!(r.outcome, Outcome::Done(ref v) if v == "a fine summary"),
        "{:?}",
        r.outcome
    );
    assert_eq!(small_seen.lock().unwrap().len(), before, "small was asked");
    assert_eq!(big_seen.lock().unwrap().len(), 1);
    let journal = std::fs::read_to_string(&j).unwrap();
    assert!(
        journal.contains("agent `small` holds 400 tokens, and this turn is some")
            && journal.contains("and up to 50 to write: no model was asked"),
        "{journal}"
    );
}

/// With no agent to go up to, the run fails with the reason and no model is
/// asked.
#[test]
fn a_task_no_agent_has_room_for_fails_saying_so() {
    let (small, small_seen) = server(vec![said("x")], 0);
    let src = r#"
agent small { provider: openai url: "URL" model: "tiny" tool_calls: json context: 400 }
use roles { owner }
workflow main(story: Text) -> Text {
  agent: small
  on fail { retry 0  notify owner "x"  abort }
  task shorten -> note: Text { goal: "Summarise: {story}" ensure note.len > 3 }
  return note
}"#
    .replace("URL", &small);
    let p = accepted(&src);
    let r = Engine::live(&p)
        .journal(&scratch("no-room.jsonl"))
        .run(None, &json!({"story": story(3000)}), &json!({}), "owner")
        .unwrap();
    match r.outcome {
        Outcome::Failed(m) => assert!(m.contains("agent `small` holds 400 tokens"), "{m}"),
        o => panic!("{o:?}"),
    }
    assert!(small_seen.lock().unwrap().is_empty());
}

/// A model the engine serves is known to hold what its server is started
/// with, said or not; and what an agent declares is what its server gets.
#[test]
fn a_local_model_holds_what_its_server_is_started_with() {
    let p = accepted(
        r#"
agent a { provider: local model: hub::text::qwen_0_5b }
agent b { provider: local model: hub::text::qwen_0_5b context: 4096 }
agent c { provider: local model: hub::text::qwen_0_5b serve: "llama-server -m {model} --port {port} -c 2048" }
agent d { provider: openai url: "http://x.invalid" model: "m" }
agent e { provider: openai url: "http://x.invalid" model: "m" context: 32000 }
"#,
    );
    let holds = |n: &str| p.file.agents.iter().find(|a| a.name == n).unwrap().holds();
    assert_eq!(holds("a"), Some(8192));
    assert_eq!(holds("b"), Some(4096));
    assert_eq!(holds("c"), Some(2048));
    assert_eq!(holds("d"), None);
    assert_eq!(holds("e"), Some(32000));
    let command =
        |n: &str| leash::serve_local::command(p.file.agents.iter().find(|a| a.name == n).unwrap());
    assert!(command("a").contains("--ctx-size 8192"), "{}", command("a"));
    assert!(command("b").contains("--ctx-size 4096"), "{}", command("b"));
    assert!(!command("b").contains("8192"));
    assert!(command("c").ends_with("-c 2048"));
}

#[test]
fn what_an_agent_says_it_holds_and_cannot_do_is_held_to_the_rest_of_what_it_says() {
    let one = |agent: &str| {
        format!("{agent}\nuse roles {{ owner }}\nworkflow main() -> Text {{\n  agent: a\n  on fail {{ notify owner \"x\" abort }}\n  task t -> out: Text {{ goal: \"g\" ensure out.len > 0 }}\n  return out\n}}")
    };
    accepted(&one("agent a { provider: openai url: \"http://x.invalid\" model: \"m\" context: 8192 max_tokens: 1000 tools: none }"));
    refused(
        &one("agent a { provider: openai url: \"http://x.invalid\" model: \"m\" context: 1000 max_tokens: 1000 }"),
        "`max_tokens: 1000` leaves no room to read in a `context` of 1000 tokens",
    );
    refused(
        &one("agent a { provider: openai url: \"http://x.invalid\" model: \"m\" context: lots }"),
        "`context` is the tokens the model holds, a whole number",
    );
    refused(
        &one("agent a { provider: openai url: \"http://x.invalid\" model: \"m\" context: 0 }"),
        "`context` is the tokens the model holds",
    );
    refused(
        &one("agent a { provider: local model: hub::text::qwen_0_5b context: 4096 serve: \"llama-server -m {model} --port {port} --ctx-size 8192\" }"),
        "`context: 4096`, and its `serve` starts the server with --ctx-size 8192",
    );
    refused(
        &one("agent a { provider: openai url: \"http://x.invalid\" model: \"m\" tools: some }"),
        "`tools: [some]`, or `none`, for a model that cannot call any",
    );
    refused(
        &one("agent a { provider: openai url: \"http://x.invalid\" model: \"m\" tools: none tool_calls: native }"),
        "`tools: none` says it calls no tools, and `tool_calls: native`",
    );
    refused(
        &one("agent a { provider: anthropic model: \"m\" tools: none }"),
        "`tools: none` is for a model of the `openai` or `local` door",
    );
    refused(
        &one("agent a { provider: remote url: \"http://x.invalid\" context: 10 }"),
        "`context` is said by the workflow on the other side",
    );
}

/// A task that needs tools is refused for an agent that says it has none,
/// where it is written, and not on the first turn of a run.
#[test]
fn a_task_with_tools_is_refused_for_an_agent_that_calls_none() {
    let src = r#"
agent blind { provider: openai url: "http://x.invalid" model: "m" tools: none }
agent sighted { provider: openai url: "http://x.invalid" model: "m" tool_calls: json }
tools web { use: [fetch] }
use roles { owner }
workflow main() -> Text {
  agent: blind
  on fail { notify owner "x" abort }
  task t -> out: Text { goal: "g" ensure out.len > 0 }
  task look -> page: Text { by: sighted goal: "g" tools: [fetch] ensure page.len > 0 }
  return out
}"#;
    let p = accepted(src);
    // Asked for its result directly, as a model behind `tool_calls: json`.
    assert_eq!(
        p.file.agents[0].tool_calls.as_deref(),
        Some("json"),
        "tools: none is asked for its result directly"
    );
    refused(
        &src.replace("{ goal: \"g\" ensure out.len > 0 }", "{ goal: \"g\" tools: [fetch] ensure out.len > 0 }"),
        "task `t` is given to `blind`, which says `tools: none`: `tools: [fetch]` needs a model that calls tools",
    );
    refused(
        &src.replace("by: sighted", "by: blind"),
        "task `look` is given to `blind`, which says `tools: none`",
    );
}

// ------------------------------------------------------------ speed

#[test]
fn a_run_says_how_long_the_models_took_and_how_fast_they_wrote() {
    let (url, _) = server(vec![said("positive")], 30);
    let src = format!(
        r#"
agent a {{ provider: openai url: "{url}" model: "m" tool_calls: json }}
use roles {{ owner }}
workflow main() -> Text {{
  agent: a
  on fail {{ notify owner "x" abort }}
  task t -> label: Text {{ goal: "g" ensure label.len > 0 }}
  return label
}}"#
    );
    let p = accepted(&src);
    let j = scratch("speed.jsonl");
    Engine::live(&p)
        .journal(&j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    let s = leash::status(&j).unwrap();
    let c = &s["cost"];
    assert!(c["model_ms"].as_u64().unwrap() >= 30, "{c}");
    let said = leash::evaluate::speed(c).unwrap();
    assert!(said.contains("tokens/s written"), "{said}");
    // Ten tokens in at least 30 ms: no more than a third of a thousand a second.
    let per = leash::evaluate::tokens_per_second(c).unwrap();
    assert!(per > 0.0 && per <= 333.4, "{per}");
    assert!(leash::evaluate::speed(&json!({"model_ms": 0})).is_none());
}

// ------------------------------------------------------------ one load

/// A stand-in for llama-server: it says when it starts, and answers
/// "positive" to every question.
const LLAMA: &str = r#"
import json, sys
from http.server import BaseHTTPRequestHandler, HTTPServer
port, log = int(sys.argv[1]), sys.argv[2]
with open(log, "a") as f: f.write("start " + sys.argv[3] + "\n")
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def send(self, body):
        self.send_response(200); self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body))); self.end_headers(); self.wfile.write(body)
    def do_GET(self): self.send(b'{"data": []}')
    def do_POST(self):
        self.rfile.read(int(self.headers["content-length"]))
        with open(log, "a") as f: f.write("ask " + sys.argv[3] + "\n")
        self.send(json.dumps({"choices": [{"message": {"role": "assistant",
            "content": json.dumps({"label": "positive"})}}], "usage": {"prompt_tokens": 3, "completion_tokens": 4}}).encode())
HTTPServer(("127.0.0.1", port), H).serve_forever()
"#;

/// A model on this machine is loaded once for all the runs of an eval, and
/// each agent of an `against` has its own load, one after the other.
#[test]
fn an_eval_loads_each_local_model_once_for_all_its_runs() {
    let dir = scratch_path("loads");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("llama.py"), LLAMA).unwrap();
    std::fs::write(dir.join("m.gguf"), "not a model").unwrap();
    let log = dir.join("log.txt");
    let serve = |who: &str| {
        format!(
            "python3 {} {{port}} {} {who}",
            dir.join("llama.py")
                .display()
                .to_string()
                .replace('\\', "/"),
            log.display().to_string().replace('\\', "/")
        )
    };
    let src = format!(
        r#"
agent first {{ provider: local model: "m.gguf" serve: "{}" }}
agent second {{ provider: local model: "m.gguf" serve: "{}" }}
use roles {{ owner }}
workflow classify(text: Text, brain: Agent = first) -> Text {{
  agent: brain
  on fail {{ notify owner "x" abort }}
  task sort -> label: Text {{ goal: "Positive or negative? {{text}}" ensure label == "positive" || label == "negative" }}
  return label
}}
eval "two on this machine" {{
  against brain: [first, second]
  cases [ {{ text: "I love it" }}, {{ text: "I like it" }} ]
  run classify(text: case.text) as owner
  times 2
  score "positive": result == "positive" at least 100%
}}
"#,
        serve("first"),
        serve("second")
    );
    std::fs::write(dir.join("main.leash"), &src).unwrap();
    let p = Program::load(dir.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let mut opts = options(&dir.join("journals"));
    opts.parallel = 2;
    let r = leash::evaluate::run(&p, &p.file.evals[0], &opts).unwrap();
    assert_eq!(r["done"], 8, "{r}");
    assert_eq!(r["met"], true);
    let said: Vec<String> = std::fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(String::from)
        .collect();
    let count = |l: &str| said.iter().filter(|s| *s == l).count();
    // Four runs of each, and one start of each.
    assert_eq!(count("start first"), 1, "{said:?}");
    assert_eq!(count("start second"), 1, "{said:?}");
    assert_eq!(count("ask first"), 4, "{said:?}");
    assert_eq!(count("ask second"), 4, "{said:?}");
    // The first was let go before the second began.
    let first_ask = said.iter().rposition(|s| s == "ask first").unwrap();
    let second_start = said.iter().position(|s| s == "start second").unwrap();
    assert!(first_ask < second_start, "{said:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The first start finds its port taken, as when another program binds the
/// free port the engine chose before the server does.
const TAKEN_ONCE: &str = r#"
import os, sys, runpy
mark = os.path.join(os.path.dirname(sys.argv[0]), "taken")
if not os.path.exists(mark):
    open(mark, "w").close()
    sys.stderr.write("OSError: [Errno 98] Address already in use\n")
    sys.exit(1)
sys.argv = [os.path.join(os.path.dirname(sys.argv[0]), "llama.py")] + sys.argv[1:]
runpy.run_path(sys.argv[0], run_name="__main__")
"#;

/// A model server whose port was taken between the engine choosing it and the
/// server binding it is started again on another one: the run does not fail
/// for a race it did not lose on its own. Any other early stop is still said.
#[test]
fn a_model_server_whose_port_was_taken_is_started_on_another() {
    let dir = scratch_path("taken");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("llama.py"), LLAMA).unwrap();
    std::fs::write(dir.join("taken.py"), TAKEN_ONCE).unwrap();
    std::fs::write(dir.join("m.gguf"), "not a model").unwrap();
    let log = dir.join("log.txt");
    let src = format!(
        r#"
agent first {{ provider: local model: "m.gguf" serve: "python3 {} {{port}} {} first" }}
use roles {{ owner }}
workflow classify(text: Text, brain: Agent = first) -> Text {{
  agent: brain
  on fail {{ notify owner "x" abort }}
  task sort -> label: Text {{ goal: "Positive or negative? {{text}}" ensure label == "positive" || label == "negative" }}
  return label
}}
eval "taken once" {{
  cases [ {{ text: "I love it" }} ]
  run classify(text: case.text) as owner
  times 1
  score "positive": result == "positive" at least 100%
}}
"#,
        dir.join("taken.py")
            .display()
            .to_string()
            .replace('\\', "/"),
        log.display().to_string().replace('\\', "/")
    );
    std::fs::write(dir.join("main.leash"), &src).unwrap();
    let p = Program::load(dir.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let opts = options(&dir.join("journals"));
    let r = leash::evaluate::run(&p, &p.file.evals[0], &opts).unwrap();
    let r = serde_json::to_value(&r).unwrap();
    assert_eq!(r["done"], 1, "{r}");
    assert!(
        dir.join("taken").exists(),
        "the first start was refused its port"
    );
    let said = std::fs::read_to_string(&log).unwrap();
    assert_eq!(
        said.lines().filter(|l| *l == "start first").count(),
        1,
        "{said}"
    );

    // A server that stops for any other reason is not started again.
    std::fs::write(
        dir.join("broken.py"),
        "import sys; sys.exit('no model here')",
    )
    .unwrap();
    let src = src.replace("taken.py", "broken.py");
    std::fs::write(dir.join("main.leash"), &src).unwrap();
    let p = Program::load(dir.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let r = leash::evaluate::run(&p, &p.file.evals[0], &opts).unwrap();
    let r = serde_json::to_value(&r).unwrap();
    assert_eq!(r["done"], 0, "{r}");
    assert!(r.to_string().contains("no model here"), "{r}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `port:` serves a local model where the agent says, for what outside the
/// engine must know it ahead. Taken by another program, it is said, not
/// dodged. Two agents on one port, or a port on an agent the engine does not
/// serve, are refused before anything runs.
#[test]
fn a_local_model_is_served_on_the_port_its_agent_declares() {
    let dir = scratch_path("port");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("llama.py"), LLAMA).unwrap();
    std::fs::write(dir.join("m.gguf"), "not a model").unwrap();
    let log = dir.join("log.txt");
    let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = held.local_addr().unwrap().port();
    let src = |port: u16| {
        format!(
            r#"
agent first {{ provider: local model: "m.gguf" port: {port} serve: "python3 {} {{port}} {} first" }}
use roles {{ owner }}
workflow classify(text: Text, brain: Agent = first) -> Text {{
  agent: brain
  on fail {{ notify owner "x" abort }}
  task sort -> label: Text {{ goal: "Positive or negative? {{text}}" ensure label == "positive" || label == "negative" }}
  return label
}}
eval "on its port" {{
  cases [ {{ text: "I love it" }} ]
  run classify(text: case.text) as owner
  times 1
  score "positive": result == "positive" at least 100%
}}
"#,
            dir.join("llama.py")
                .display()
                .to_string()
                .replace('\\', "/"),
            log.display().to_string().replace('\\', "/")
        )
    };
    // Held by another program: said, with the port, and not dodged.
    std::fs::write(dir.join("main.leash"), src(port)).unwrap();
    let p = Program::load(dir.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let opts = options(&dir.join("journals"));
    let r = leash::evaluate::run(&p, &p.file.evals[0], &opts).unwrap();
    let r = serde_json::to_value(&r).unwrap();
    assert_eq!(r["done"], 0, "{r}");
    assert!(
        r.to_string()
            .contains(&format!("port {port}, its `port:`, is taken")),
        "{r}"
    );
    // Free: the server is started on it, and answers there.
    drop(held);
    let p = Program::load(dir.to_str().unwrap()).unwrap();
    let r = leash::evaluate::run(&p, &p.file.evals[0], &opts).unwrap();
    let r = serde_json::to_value(&r).unwrap();
    assert_eq!(r["done"], 1, "{r}");

    // Two agents on one port, and a port on an agent reached at its url.
    std::fs::write(
        dir.join("main.leash"),
        format!(
            r#"
agent a {{ provider: local model: "m.gguf" port: {port} }}
agent b {{ provider: local model: "m.gguf" port: {port} }}
agent c {{ provider: openai url: "http://127.0.0.1:9/v1" model: "x" port: 9 }}
"#
        ),
    )
    .unwrap();
    let errs = Program::load(dir.to_str().unwrap())
        .err()
        .unwrap()
        .join("\n");
    assert!(
        errs.contains(&format!("port {port} is already agent `a`'s")),
        "{errs}"
    );
    assert!(
        errs.contains("agent `c`: `port` is for `provider: local`"),
        "{errs}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
