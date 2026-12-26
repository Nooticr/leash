//! `long_answers` and `long_conversation`: a workflow of the program sums up
//! what an agent has to read, and the agent goes on with the summary. A
//! stand-in for the models says what each was sent.

use leash::ast::AgentDecl;
use leash::host::{Host, Msg, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn refused(src: &str) -> String {
    match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    }
}

fn scratch(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-summed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    for f in [p.clone(), dir.join(format!("{name}.told"))] {
        let _ = std::fs::remove_file(f);
    }
    p.to_string_lossy().to_string()
}

/// One request: who was asked, and what it was told, message by message.
#[derive(Clone, Debug, PartialEq)]
struct Sent {
    agent: String,
    said: Vec<String>,
    thoughts: usize,
}

/// `reader` calls `page` for each entry of `turns`, so many at once, then
/// hands in; `small` sums up, or gives what `sums` says.
struct Models {
    turns: Vec<usize>,
    long: usize,
    /// What the `n`th summary is; none: it fails.
    sums: fn(usize) -> Option<String>,
    dies: Option<&'static str>,
    told: Option<(Program, String)>,
    sent: Arc<Mutex<Vec<Sent>>>,
    called: usize,
}

impl Models {
    fn new(turns: &[usize], long: usize) -> Models {
        Models {
            turns: turns.to_vec(),
            long,
            sums: |n| Some(format!("summary {n}")),
            dies: None,
            told: None,
            sent: Arc::new(Mutex::new(vec![])),
            called: 0,
        }
    }
}

impl Host for Models {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        let (mut said, mut thoughts) = (vec![], 0);
        for m in req.messages {
            match m {
                Msg::User(t) | Msg::Earlier { text: t, .. } => said.push(t.clone()),
                Msg::Assistant { raw, .. } => {
                    let blocks = raw.as_array().unwrap().iter();
                    thoughts += blocks.filter(|b| b["type"] == "thinking").count();
                }
                Msg::ToolResults(rs) => said.extend(rs.iter().map(|r| r.content.clone())),
            }
        }
        let who = req.agent.name.clone();
        let before = {
            let mut sent = self.sent.lock().unwrap();
            let before = sent.iter().filter(|s| s.agent == who).count();
            sent.push(Sent {
                agent: who.clone(),
                said,
                thoughts,
            });
            before
        };
        if self.dies == Some(&format!("{who} {before}")) {
            panic!("the process dies here");
        }
        let calls: Vec<(&str, Value)> = if who == "small" {
            let Some(s) = (self.sums)(before + 1) else {
                return Err("HTTP 400: the model refuses".into());
            };
            vec![("submit", json!({"s": s}))]
        } else {
            let turn = req.turn as usize + 1;
            if let (Some((p, j)), 2) = (&self.told, turn) {
                leash::tell(p, j, "owner", None, None, "Only what is new in 2026.").unwrap();
            }
            match self.turns.get(turn - 1) {
                Some(n) => (0..*n)
                    .map(|i| ("page", json!({"n": turn * 10 + i})))
                    .collect(),
                None => vec![("submit", json!({"r": "It says yes."}))],
            }
        };
        let id = |i: usize| format!("{who}{before}-{i}");
        let mut raw = vec![json!({"type": "thinking", "thinking": "", "signature": "s"})];
        raw.extend(calls.iter().enumerate().map(
            |(i, (name, args))| json!({"type": "tool_use", "id": id(i), "name": name, "input": args}),
        ));
        Ok(Turn {
            raw: json!(raw),
            calls: calls
                .into_iter()
                .enumerate()
                .map(|(i, (name, args))| ToolCall {
                    id: id(i),
                    name: name.into(),
                    args,
                })
                .collect(),
            input_tokens: 10,
            output_tokens: 5,
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        ToolSpec {
            name: full.rsplit('.').next().unwrap().into(),
            description: "A page of the report".into(),
            schema: json!({"type": "object", "properties": {"n": {"type": "integer"}}, "required": ["n"]}),
        }
    }
    fn tool(&mut self, _: &str, args: &Value) -> Result<Value, String> {
        self.called += 1;
        let word = format!("p{} ", args["n"]);
        Ok(json!(word.repeat(self.long / word.len())))
    }
    fn judge(&mut self, _: &AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
    fn handler(&mut self, _: &leash::host::Call) -> Result<(), String> {
        Ok(())
    }
}

const DIGEST: &str = r#"
workflow digest(said: Text, goal: Text) -> Text {
  task shorten -> s: Text {
    by: small
    goal: "For this work: {goal}\n\n{said}"
    ensure s.len < 2000
    on fail { notify owner "could not sum up" }
  }
  return s
}
"#;

fn report(agent: &str, set: &str, digest: &str) -> String {
    format!(
        r#"
use roles {{ owner }}
agent small {{ provider: anthropic model: "claude-haiku-5-5" }}
agent reader {{ provider: anthropic model: "claude-haiku-5-5" {agent} }}
tools library {{ url: "https://x.example/mcp" use: [page] {set} }}
{digest}
main() -> Text {{
  task answer -> r: Text {{
    by: reader
    tools: [page]
    goal: "What does the report say?"
    ensure r.len > 2
    on fail {{ notify owner "no answer" }}
  }}
  return r
}}
"#
    )
}

struct Played {
    outcome: Result<Outcome, String>,
    sent: Vec<Sent>,
    events: Vec<Value>,
}

impl Played {
    fn of(&self, kind: &str) -> Vec<&Value> {
        let of = self.events.iter().filter(|e| e["kind"] == kind);
        of.map(|e| &e["data"]).collect()
    }
    fn asked(&self, who: &str) -> Vec<&Sent> {
        self.sent.iter().filter(|s| s.agent == who).collect()
    }
    fn done(&self) {
        assert!(
            matches!(&self.outcome, Ok(Outcome::Done(v)) if *v == json!("It says yes.")),
            "{:?}",
            self.outcome
        );
    }
}

fn play(p: &Program, journal: &str, models: Models) -> Played {
    let sent = models.sent.clone();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        Engine::new(p, models)
            .journal(journal)
            .run(None, &json!({}), &json!({}), "owner")
            .map(|r| r.outcome)
    }))
    .unwrap_or_else(|_| Err("died".into()));
    let events = std::fs::read_to_string(journal).unwrap();
    let events = events.lines().map(|l| serde_json::from_str(l).unwrap());
    let sent = sent.lock().unwrap().clone();
    Played {
        outcome,
        sent,
        events: events.collect(),
    }
}

const READS: &str = "reads: [page]";

#[test]
fn a_long_answer_is_read_as_its_summary() {
    let p = accepted(&report(
        "long_answers: digest over 900 characters",
        READS,
        DIGEST,
    ));
    let r = play(&p, &scratch("answer.jsonl"), Models::new(&[1], 1000));
    r.done();
    let read = &r.asked("reader")[1].said;
    assert_eq!(
        read[1],
        "(This answer had 1000 characters. Summed up:)\nsummary 1"
    );
    // What sums up is told the goal, and the whole answer.
    let told = &r.asked("small")[0].said[0];
    assert!(
        told.starts_with("For this work: What does the report say?") && told.contains("p10 p10"),
        "{told}"
    );
    let sum = r.of("context.summed");
    assert_eq!(sum.len(), 1);
    assert_eq!(sum[0]["what"], "answer");
    assert_eq!(sum[0]["tool"], "page");
    assert_eq!(sum[0]["chars"], 1000);
    assert_eq!(sum[0]["ok"], true);
    // The journal has the answer as it was.
    let whole = r.of("tool.returned")[0].to_string();
    assert!(whole.len() > 1000, "{whole}");
    // One that is no longer than that is read as it is.
    let r = play(&p, &scratch("short.jsonl"), Models::new(&[1], 900));
    r.done();
    assert!(r.asked("small").is_empty());
}

#[test]
fn each_long_answer_of_a_turn_is_summed_up_by_itself() {
    let p = accepted(&report(
        "long_answers: digest over 900 characters",
        READS,
        DIGEST,
    ));
    let r = play(&p, &scratch("several.jsonl"), Models::new(&[3], 1000));
    r.done();
    let read = &r.asked("reader")[1].said;
    let last = |i: usize| read[i].lines().last().unwrap().to_string();
    assert_eq!(
        [last(1), last(2), last(3)],
        ["summary 1", "summary 2", "summary 3"]
    );
    for (i, page) in ["p10 ", "p11 ", "p12 "].iter().enumerate() {
        assert!(r.asked("small")[i].said[0].contains(page));
    }
}

#[test]
fn what_was_said_before_the_last_turns_is_summed_up() {
    let p = accepted(&report(
        "long_conversation: digest over 4000 characters keep 2 turns",
        READS,
        DIGEST,
    ));
    let r = play(&p, &scratch("talk.jsonl"), Models::new(&[1; 8], 1000));
    r.done();
    let sums = r.of("context.summed");
    assert!((2..=3).contains(&sums.len()), "{sums:?}");
    assert_eq!(sums[0]["what"], "conversation");
    let asked = r.asked("reader");
    assert_eq!(asked.len(), 9);
    // Never more than the size it is held to and one answer more.
    for s in &asked {
        let long: usize = s.said[1..].iter().map(String::len).sum();
        assert!(long <= 5000, "{long}");
    }
    // The task is told as it was, the summary comes next, the last turns stay.
    let last = asked.last().unwrap();
    assert_eq!(last.said[0], asked[0].said[0]);
    assert!(
        last.said[1].starts_with("(What you did up to here, summed up:")
            && last.said[1].ends_with(&format!("\nsummary {}", sums.len())),
        "{}",
        last.said[1]
    );
    assert!(last.said.last().unwrap().starts_with("p80 p80"));
    // The second summary is made of the first and what came since.
    let told = &r.asked("small")[1].said[0];
    assert!(
        told.contains("Before that, summed up:\nsummary 1\n")
            && told.contains("The agent called page with {\"n\":")
            && !told.contains("p10 p10"),
        "{told}"
    );
    // What the model thought over what is gone does not go back to it.
    let at = asked
        .iter()
        .position(|s| s.said.iter().any(|m| m.starts_with("(What you did")));
    assert_eq!(asked[at.unwrap()].thoughts, 0);
}

#[test]
fn turns_can_be_counted_instead() {
    let p = accepted(&report(
        "long_conversation: digest over 3 turns keep 1 turn",
        READS,
        DIGEST,
    ));
    let r = play(&p, &scratch("turns.jsonl"), Models::new(&[1; 6], 100));
    r.done();
    let sums = r.of("context.summed");
    assert_eq!(sums.len(), 1, "{sums:?}");
    assert_eq!(sums[0]["turns"], 3);
    assert_eq!(r.asked("reader")[4].said.len(), 3);
}

/// A person's word is not the model's to shorten.
#[test]
fn what_a_person_said_on_the_way_stays_word_for_word() {
    let src = report(
        "long_conversation: digest over 2000 characters keep 1 turn",
        READS,
        DIGEST,
    );
    let p = accepted(&src);
    let j = scratch("told.jsonl");
    let mut models = Models::new(&[1; 7], 1000);
    models.told = Some((accepted(&src), j.clone()));
    let r = play(&p, &j, models);
    r.done();
    assert!(r.of("context.summed").len() > 1);
    for s in &r.asked("reader")[2..] {
        let words = s
            .said
            .iter()
            .filter(|m| m.contains("Only what is new in 2026."));
        assert_eq!(words.count(), 1, "{:#?}", s.said);
    }
}

#[test]
fn a_run_that_died_reads_the_same_and_asks_for_no_summary_twice() {
    let src = report(
        "long_answers: digest over 900 characters long_conversation: digest over 1000 characters keep 1 turn",
        READS,
        DIGEST,
    );
    let p = accepted(&src);
    let long = |n: usize| Some(format!("summary {n} {}", "word ".repeat(120)));
    let models = || {
        let mut m = Models::new(&[2, 1, 2, 1], 1000);
        m.sums = long;
        m
    };
    let whole = play(&p, &scratch("whole.jsonl"), models());
    whole.done();
    let kinds: Vec<_> = whole.of("context.summed");
    assert!(
        kinds.iter().any(|d| d["what"] == "conversation"),
        "{kinds:?}"
    );
    let all = whole.sent.len();
    for (i, s) in whole.sent.iter().enumerate() {
        let before = whole.sent[..i]
            .iter()
            .filter(|x| x.agent == s.agent)
            .count();
        let j = scratch(&format!("died{i}.jsonl"));
        let mut m = models();
        m.dies = Some(Box::leak(format!("{} {before}", s.agent).into_boxed_str()));
        let sent = m.sent.clone();
        let first = play(&p, &j, m);
        assert!(!matches!(first.outcome, Ok(Outcome::Done(_))));
        // The same stand-ins go on: what they were asked is asked once more
        // only where the process died.
        let mut m = models();
        m.sent = sent;
        m.sent.lock().unwrap().pop();
        let r = play(&p, &j, m);
        r.done();
        assert_eq!(r.sent.len(), all, "died at {i}");
        assert_eq!(r.sent, whole.sent, "died at {i}");
    }
}

#[test]
fn a_summary_that_does_not_come_changes_nothing() {
    let agent = "long_answers: digest over 900 characters long_conversation: digest over 2000 characters keep 1 turn";
    let p = accepted(&report(agent, READS, DIGEST));
    for (name, sums) in [
        ("fails", (|_| None) as fn(usize) -> Option<String>),
        ("empty", |_| Some("  ".into())),
        ("longer", |_| Some("x".repeat(1999))),
    ] {
        let mut m = Models::new(&[1; 5], 1000);
        m.sums = sums;
        let r = play(&p, &scratch(&format!("{name}.jsonl")), m);
        r.done();
        let last = r.asked("reader").pop().unwrap().clone();
        let sums = r.of("context.summed");
        assert!(sums.iter().any(|d| d["ok"] == false), "{name}: {sums:?}");
        let why = sums[0]["why"].as_str().unwrap();
        match name {
            "fails" => assert!(why.contains("the model refuses"), "{why}"),
            "empty" => assert!(why.contains("`s` is empty"), "{why}"),
            _ => assert!(why.contains("no shorter"), "{why}"),
        }
        assert!(
            last.said[1].starts_with("p10 p10"),
            "{name}: {}",
            last.said[1]
        );
        // A conversation is not tried again and again.
        let talk = sums.iter().filter(|d| d["what"] == "conversation");
        assert_eq!(talk.count(), 1, "{name}: {sums:?}");
    }
}

/// The workflow may ask a person: the run waits for the answer, and goes on.
#[test]
fn what_sums_up_may_ask_a_person() {
    let asks = r#"
workflow digest(said: Text) -> Text {
  ask owner -> s: Text { label: "Sum this up" show: said }
  return s
}
"#;
    let p = accepted(&report(
        "long_answers: digest over 900 characters",
        READS,
        asks,
    ));
    let j = scratch("asks.jsonl");
    let first = play(&p, &j, Models::new(&[1], 1000));
    assert!(
        matches!(first.outcome, Ok(Outcome::Waiting)),
        "{:?}",
        first.outcome
    );
    let open = leash::pending(&j).unwrap();
    assert_eq!(open.len(), 1);
    let id = open[0]["data"]["id"].as_str().unwrap().to_string();
    leash::answer(&j, &id, "provide", Some(json!("all is well")), "owner").unwrap();
    let r = play(&p, &j, Models::new(&[1], 1000));
    r.done();
    assert!(r.sent[0].said[1].ends_with("\nall is well"));
}

#[test]
fn a_summary_of_marked_text_is_marked() {
    let p = accepted(&report(
        "spotlight: delimit long_answers: digest over 900 characters",
        "reads: [page] untrusted: [page]",
        DIGEST,
    ));
    let r = play(&p, &scratch("marked.jsonl"), Models::new(&[1], 1000));
    r.done();
    let read = &r.asked("reader")[1].said[1];
    let (head, summary) = read.split_once('\n').unwrap();
    assert_eq!(head, "(This answer had 1000 characters. Summed up:)");
    assert!(summary.starts_with("<<untrusted-"), "{read}");
}

#[test]
fn a_variant_has_what_its_base_says_unless_it_says_otherwise() {
    let more = r#"
agent other from reader { max_tokens: 500 }
agent plain from reader { long_answers: none  long_conversation: none }
"#;
    let src = report(
        "long_answers: digest over 900 characters long_conversation: digest over 9000 characters",
        READS,
        &format!("{DIGEST}{more}"),
    );
    let p = accepted(&src);
    let of = |n: &str| p.file.agents.iter().find(|a| a.name == n).unwrap().clone();
    assert_eq!(of("other").long_answers.unwrap().over, 900);
    assert_eq!(of("other").long_conversation.unwrap().keep, 2);
    assert!(of("plain").long_answers.is_none() && of("plain").long_conversation.is_none());
}

#[test]
fn what_is_wrong_with_it_is_said_before_a_run() {
    for (agent, digest, says) in [
        (
            "long_answers: digest",
            DIGEST,
            "`long_answers` takes a workflow, and how long an answer may be before it is summed up: `long_answers: digest over 8000 characters`",
        ),
        (
            "long_answers: digest over 20 characters",
            DIGEST,
            "(200 is the least)",
        ),
        (
            "long_answers: digest over 20 turns",
            DIGEST,
            "`long_answers` takes a workflow",
        ),
        (
            "long_conversation: digest over 9000 characters keep 0 turns",
            DIGEST,
            "`keep` is how many of the last turns stay as they are, at least 1",
        ),
        (
            "long_answers: digset over 900 characters",
            DIGEST,
            "names a workflow of the program, which is given what is long and returns what is read in its place: `workflow digest(said: Text) -> Text { ... }` (did you mean `digest`?)",
        ),
        (
            "long_answers: digest over 900 characters",
            "workflow digest(n: Int) -> Text { return \"x\" }",
            "it has no input that is a `Text`",
        ),
        (
            "long_answers: digest over 900 characters",
            "workflow digest(said: Text, tone: Text) -> Text { return tone }",
            "nothing gives it its `tone`",
        ),
        (
            "long_answers: digest over 900 characters",
            "workflow digest(said: Text) -> Int { return said.len }",
            "it returns what is read in its place, a `Text`",
        ),
    ] {
        let said = refused(&report(agent, READS, digest));
        assert!(said.contains(says), "{agent}:\n{said}\n--\n{says}");
    }
}

/// Text from outside does not become the program's own by being handed on.
#[test]
fn what_sums_up_reads_untrusted_text_as_untrusted() {
    let acts = r#"
api mail {
  url: "https://mail.example"
  tool send(to: Text) -> Text once post "/send" "Sends a letter."
}
workflow digest(said: Text) -> Text {
  call send(to: said) -> sent: Text
  return sent
}
"#;
    let of = |set: &str| report("long_answers: digest over 900 characters", set, acts);
    let said = refused(&of("reads: [page] untrusted: [page]"));
    assert!(
        said.contains("its input `to` is untrusted text")
            && said.contains("what the agent of task `answer` read"),
        "{said}"
    );
}

/// What a program's steps lead to is followed into the workflow that sums up:
/// the keys a run needs, the locks it takes, and whether it ever ends.
#[test]
fn it_is_a_part_of_what_the_task_does() {
    let agents = |small: &str, digest: &str, main: &str| {
        format!(
            r#"
use roles {{ owner }}
agent small {{ provider: openai model: "gpt-5-mini" key: SMALL_KEY {small} }}
agent reader {{ provider: anthropic model: "claude-haiku-5-5" long_answers: digest over 900 characters }}
tools library {{ url: "https://x.example/mcp" use: [page] reads: [page] }}
lock desk
workflow digest(said: Text) -> Text {{
  {digest}
  return s
}}
workflow other() -> Text {{ return "nothing asked" }}
main() -> Text {{
  {main}
  return r
}}
"#
        )
    };
    let shorten = r#"task shorten -> s: Text { by: small goal: "{said}" ensure s.len < 2000 on fail { notify owner "x" } }"#;
    let answer = r#"task answer -> r: Text { by: reader tools: [page] goal: "What does it say?" ensure r.len > 2 on fail { notify owner "x" } }"#;
    let p = accepted(&agents("", shorten, answer));
    let needs = p.missing_keys_of("main").unwrap_or_default();
    assert!(needs.contains("SMALL_KEY"), "{needs}");
    let needs = p.missing_keys_of("other").unwrap_or_default();
    assert!(!needs.contains("SMALL_KEY"), "{needs}");
    // It would wait for the lock its own run holds.
    let said = refused(&agents(
        "",
        &format!("hold desk {{ {shorten} }}"),
        &format!("hold desk {{ {answer} }}"),
    ));
    assert!(said.contains("desk"), "{said}");
    // The agent that sums up has long answers summed up by the same.
    let again = "long_answers: digest over 900 characters";
    accepted(&agents(again, shorten, answer));
    let said = refused(&agents(
        again,
        &shorten.replace("goal:", "tools: [page] goal:"),
        answer,
    ));
    assert!(
        said.contains("workflow `digest` runs itself: it would never end"),
        "{said}"
    );
}

/// `leash test PROGRAM --from RUN.jsonl`: the summaries are answers of the
/// workflow's own task, each told from the others.
#[test]
fn a_run_with_summaries_is_written_as_a_test() {
    let src = report(
        "long_conversation: digest over 2000 characters keep 1 turn",
        "",
        DIGEST,
    );
    let src = src.replace(
        r#"tools library { url: "https://x.example/mcp" use: [page]  }"#,
        r#"api library { url: "https://x.example" tool page(n: Int) -> Text get "/{n}" "A page." }"#,
    );
    let dir = std::env::temp_dir().join(format!("leash-summed-{}-from", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), &src).unwrap();
    let path = dir.to_string_lossy().to_string();
    let p = Program::load(&path).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    let r = play(&p, &scratch("from.jsonl"), Models::new(&[1; 5], 1000));
    r.done();
    let sums = r.of("context.summed").len();
    assert!(sums > 1);
    let said = leash::recorded::written(&path, &r.events, Some("again"), None);
    let said = said.unwrap();
    assert!(said.failures.is_empty(), "{:?}", said.failures);
    let said = said.text;
    assert_eq!(said.matches("task shorten").count(), sums, "{said}");
}

/// The workflow stands in a folder, and is named by its path; a rename in an
/// editor finds it there; a path that is none is told.
#[test]
fn what_sums_up_is_named_by_its_path() {
    let dir = std::env::temp_dir().join(format!("leash-summed-{}-path", std::process::id()));
    std::fs::create_dir_all(dir.join("tidy")).unwrap();
    let main = r##"use roles { owner }
api library { url: "https://x.example"  tool page(n: Int) -> Text get "/{n}" "A page." }
agent reader { provider: anthropic  model: "claude-haiku-5-5"
  long_answers: tidy::digest over 200 characters
}
main() -> Text {
  task answer -> r: Text { by: reader  tools: [page]  goal: "What does page 1 say?"  ensure r.len > 1  on fail { notify owner "x" } }
  return r
}
test "a long page" {
  run main() as owner
  tool page returns "tea ".repeat(100)
  task answer calls page(n: 1) returns "Tea."
  task shorten returns "All of it is about tea."
  expect event context.summed 1 times
}
"##;
    let digest = r##"agent tiny { provider: anthropic  model: "claude-haiku-5-5" }
public workflow digest(said: Text untrusted) -> Text {
  task shorten -> s: Text { by: tiny  goal: "Sum up: {said}"  ensure s.len < 200  on fail { notify owner "x" } }
  return s
}
"##;
    std::fs::write(dir.join("main.leash"), main).unwrap();
    std::fs::write(dir.join("tidy/digest.leash"), digest).unwrap();
    let path = dir.to_string_lossy().to_string();
    let p = Program::load(&path).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in p.test() {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
    let at = digest.lines().nth(1).unwrap().find("digest").unwrap();
    let found = leash::names::references(&dir.join("tidy/digest.leash"), 1, at);
    assert_eq!(found.len(), 2, "{found:?}");

    // Beside `main.leash`, a file is no module.
    std::fs::write(dir.join("tidy.leash"), digest.replace("tiny", "small")).unwrap();
    std::fs::remove_dir_all(dir.join("tidy")).unwrap();
    let said = Program::load(&path).err().unwrap().join("\n");
    assert!(
        said.contains("`long_answers: tidy::digest` names a workflow of the program")
            && said.contains(
                "`digest` is declared at the program's top, and has no path before its name"
            ),
        "{said}"
    );
}
