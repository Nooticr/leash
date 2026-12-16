//! A business whose employee gets better from what it is told: rubrics,
//! examples kept from refusals (`lessons`, `learns:`), `leash learn` and
//! `leash judges` on journals.

use leash::board::FileBoard;
use leash::host::{open_spec, Call, Host, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

fn parse(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}", e.join("\n")))
}

fn refused(src: &str) -> String {
    match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    }
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-learning-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// What each judge says, verdict and reason, in turn.
type Verdicts = Arc<Mutex<HashMap<String, Vec<(bool, String)>>>>;

/// A writer that hands in what it is told to, in turn, and a set of judges
/// that answer in turn; everything asked of either is noted.
#[derive(Clone, Default)]
struct Mock {
    writes: Arc<Mutex<Vec<String>>>,
    said: Verdicts,
    asked: Arc<Mutex<Vec<(String, String)>>>,
    prompts: Arc<Mutex<Vec<String>>>,
    models: Arc<Mutex<usize>>,
    refuse: bool,
}

impl Mock {
    fn writes(self, w: &[&str]) -> Self {
        *self.writes.lock().unwrap() = w.iter().rev().map(|s| s.to_string()).collect();
        self
    }
    fn says(self, who: &str, v: &[(bool, &str)]) -> Self {
        self.said.lock().unwrap().insert(
            who.into(),
            v.iter().map(|(b, w)| (*b, w.to_string())).collect(),
        );
        self
    }
    fn asked_of(&self, who: &str) -> usize {
        self.asked
            .lock()
            .unwrap()
            .iter()
            .filter(|a| a.0 == who)
            .count()
    }
}

impl Host for Mock {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        if self.refuse {
            panic!("a model was asked, and none should be");
        }
        *self.models.lock().unwrap() += 1;
        if let Some(leash::host::Msg::User(u)) = req.messages.first() {
            self.prompts.lock().unwrap().push(u.clone());
        }
        let mut w = self.writes.lock().unwrap();
        let text = if w.len() > 1 {
            w.pop().unwrap()
        } else {
            w.last().cloned().unwrap_or("a short note".into())
        };
        Ok(Turn {
            calls: vec![ToolCall {
                id: "c".into(),
                name: "submit".into(),
                args: json!({"copy": text, "answer": text}),
            }],
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, _: &str, _: &Value) -> Result<Value, String> {
        Ok(json!("ok"))
    }
    fn judge(&mut self, a: &leash::ast::AgentDecl, t: &str, p: &str, o: &Value) -> Option<bool> {
        self.judge_why(a, t, p, o).map(|v| v.0)
    }
    fn judge_why(
        &mut self,
        a: &leash::ast::AgentDecl,
        _: &str,
        p: &str,
        _: &Value,
    ) -> Option<(bool, String)> {
        if self.refuse {
            panic!("a judge was asked, and none should be");
        }
        self.asked
            .lock()
            .unwrap()
            .push((a.name.clone(), p.to_string()));
        let mut said = self.said.lock().unwrap();
        let list = said.get_mut(&a.name)?;
        if list.len() > 1 {
            Some(list.remove(0))
        } else {
            list.first().cloned()
        }
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

fn events(path: &str) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn kind(path: &str, k: &str) -> Vec<Value> {
    events(path)
        .into_iter()
        .filter(|e| e["kind"] == k)
        .collect()
}

const AGENTS: &str = r#"
use roles { owner }
agent writer { provider: http url: "http://w.invalid" }
agent expert { provider: http url: "http://e.invalid" }
agent critic { provider: http url: "http://c.invalid" }
agent checker { provider: http url: "http://k.invalid" }
"#;

// ------------------------------------------------------------- rubrics

fn rubric_program(ensure: &str) -> String {
    format!(
        r#"{AGENTS}
rubric voice {{
  "speaks as we"
  must "promises nothing"
  should "one emoji at most"
}}
workflow main() -> Text {{
  agent: writer
  return task "Reply" {{
    ensure answer.words >= 1
    {ensure}
  }}
}}
"#
    )
}

fn go(p: &Program, host: Mock, j: &str) -> Outcome {
    Engine::new(p, host)
        .journal(j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome
}

fn jfile(dir: &Path, n: &str) -> String {
    dir.join(format!("{n}.jsonl")).to_string_lossy().into()
}

#[test]
fn a_rubric_is_checked_when_it_is_named() {
    let e = refused(&rubric_program("ensure judge by expert rubric vioce"));
    assert!(
        e.contains("no rubric of that name") && e.contains("did you mean `voice`"),
        "{e}"
    );
    let e = refused(&format!("{AGENTS}\nrubric r {{ should \"a\" }}\nworkflow main() -> Text {{ agent: writer return task \"x\" {{ ensure answer.words >= 1 }} }}"));
    assert!(e.contains("only `should`"), "{e}");
    let e = refused(&format!("{AGENTS}\nrubric r {{ }}\nworkflow main() -> Text {{ agent: writer return task \"x\" {{ ensure answer.words >= 1 }} }}"));
    assert!(e.contains("no criterion"), "{e}");
    parse(&rubric_program("ensure judge by expert rubric voice"));
    parse(&rubric_program("ensure judge rubric voice"));
    parse(&rubric_program(
        "ensure judge by [expert, critic] quorum 1 rubric voice",
    ));
}

#[test]
fn each_criterion_is_judged_and_the_refusal_names_the_ones_that_failed() {
    let p = parse(&rubric_program("ensure judge by expert rubric voice"));
    let d = scratch("rubric");
    let j = jfile(&d, "r1");
    // First try: it says "I" (a must) and has two emoji (a should); second
    // try: only the emoji (a should), which refuses nothing.
    let host = Mock::default()
        .writes(&["I made this", "We made this"])
        .says(
            "expert",
            &[
                (false, "it says I"),
                (true, ""),
                (false, "two emoji"),
                (true, ""),
                (true, ""),
                (false, "two emoji"),
            ],
        );
    assert!(matches!(go(&p, host.clone(), &j), Outcome::Done(_)));
    assert_eq!(host.asked_of("expert"), 6, "three criteria, twice");
    // The writer is shown the criteria up front, and what failed after.
    let prompts = host.prompts.lock().unwrap().clone();
    assert!(
        prompts[0].contains("speaks as we") && prompts[0].contains("promises nothing"),
        "{}",
        prompts[0]
    );
    assert!(
        prompts[0].contains("(preferably) one emoji at most"),
        "{}",
        prompts[0]
    );
    let failed = kind(&j, "task.attempt_failed");
    let why = failed[0]["data"]["reason"].as_str().unwrap();
    assert!(why.contains("rubric voice not met"), "{why}");
    assert!(why.contains("fails \"speaks as we\" (it says I)"), "{why}");
    assert!(
        why.contains("should \"one emoji at most\" (two emoji)"),
        "{why}"
    );
    assert!(
        !why.contains("promises nothing"),
        "a criterion that held is not named: {why}"
    );
    // One vote on the journal, with each criterion in it.
    let votes = kind(&j, "judge.voted");
    assert_eq!(votes.len(), 2);
    assert_eq!(votes[0]["data"]["passed"], false);
    assert_eq!(votes[0]["data"]["rubric"], "voice");
    assert_eq!(votes[0]["data"]["criteria"][0]["criterion"], "speaks as we");
    assert_eq!(votes[0]["data"]["criteria"][0]["passed"], false);
    assert_eq!(votes[0]["data"]["criteria"][1]["passed"], true);
    assert_eq!(votes[1]["data"]["passed"], true);
    assert_eq!(votes[1]["data"]["failed"], json!(["one emoji at most"]));
    // Played again from its journal: no model of any kind, and the audit holds.
    let models = *host.models.lock().unwrap();
    let asked = host.asked.lock().unwrap().len();
    assert!(matches!(go(&p, host.clone(), &j), Outcome::Done(_)));
    assert_eq!(*host.models.lock().unwrap(), models);
    assert_eq!(host.asked.lock().unwrap().len(), asked);
    let a = p.audit(&j).unwrap();
    assert!(a.problems.is_empty(), "{:?}", a.problems);
}

#[test]
fn a_quorum_is_read_for_each_criterion() {
    let p = parse(&rubric_program(
        "ensure judge by [expert, critic, checker] quorum 2 rubric voice",
    ));
    let d = scratch("quorum");
    let host = Mock::default()
        .says("expert", &[(true, "")])
        .says("critic", &[(true, "")])
        .says("checker", &[(false, "never asked")]);
    assert!(matches!(
        go(&p, host.clone(), &jfile(&d, "q")),
        Outcome::Done(_)
    ));
    assert_eq!(host.asked_of("expert"), 3);
    assert_eq!(host.asked_of("critic"), 3);
    assert_eq!(host.asked_of("checker"), 0);
}

#[test]
fn a_rubric_without_by_is_judged_by_the_writer() {
    let p = parse(&rubric_program("ensure judge rubric voice"));
    let d = scratch("writer");
    let host = Mock::default().says("writer", &[(true, "")]);
    assert!(matches!(
        go(&p, host.clone(), &jfile(&d, "w")),
        Outcome::Done(_)
    ));
    assert_eq!(host.asked_of("writer"), 3);
}

#[test]
fn a_task_cannot_rest_on_a_rubric_alone() {
    let src = format!("{AGENTS}\nrubric r {{ \"a\" }}\nworkflow main() -> Text {{ agent: writer return task \"x\" {{ ensure judge by expert rubric r }} }}");
    let e = refused(&src);
    assert!(e.contains("rests on `judge` alone"), "{e}");
}

// ------------------------------------------------------------- lessons

const NOTES: &str = r#"
use roles { owner }
agent writer { provider: http url: "http://w.invalid" }
lessons notes { window 3  keep 90d  redact emails after 30d  erase on request }

workflow main() -> Text {
  agent: writer
  on fail { retry 0 then notify owner "x" then abort }
  copy: Text = task describe {
    goal: "Write a note."
    learns: notes last 2
    ensure copy.words <= 5 else "at most five words"
  }
  return copy
}
"#;

fn board(d: &Path) -> FileBoard {
    FileBoard(d.join("board.json"))
}

fn turns(d: &Path, key: &str) -> Vec<Value> {
    let got = leash::board::kept(
        &board(d),
        "",
        &leash::keep::Op::Memory(leash::memory::Mop::Get {
            memory: "notes".into(),
            key: key.into(),
        }),
        0,
    )
    .unwrap();
    got["value"]["turns"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn run_on(d: &Path, p: &Program, host: Mock, n: &str) -> (Outcome, String) {
    let j = jfile(d, n);
    let o = Engine::new(p, host)
        .journal(&j)
        .board(board(d))
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    (o, j)
}

#[test]
fn a_refusal_is_kept_and_shown_to_the_writer_on_the_next_run() {
    let p = parse(NOTES);
    let d = scratch("lessons");
    // The first run is refused (seven words) and fails; what was refused is kept.
    let first = Mock::default().writes(&["one two three four five six seven"]);
    let (o, j1) = run_on(&d, &p, first, "r1");
    assert!(!matches!(o, Outcome::Done(_)));
    let kept = turns(&d, "describe");
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0]["refused"], "one two three four five six seven");
    assert_eq!(kept[0]["source"], "ensure");
    assert!(
        kept[0]["reason"]
            .as_str()
            .unwrap()
            .contains("at most five words"),
        "{kept:?}"
    );
    let written = kind(&j1, "memory.written");
    assert_eq!(written.len(), 1);
    assert_eq!(written[0]["data"]["lesson"], true);

    // The second run reads it as the task begins, on the journal, and the
    // writer is shown it.
    let second = Mock::default().writes(&["short note here"]);
    let seen = second.prompts.clone();
    let (o, j2) = run_on(&d, &p, second, "r2");
    assert!(matches!(o, Outcome::Done(_)), "{o:?}");
    let told = seen.lock().unwrap()[0].clone();
    assert!(told.contains("refused before"), "{told}");
    assert!(told.contains("one two three four five six seven"), "{told}");
    assert!(told.contains("at most five words"), "{told}");
    let read = &kind(&j2, "memory.read")[0]["data"];
    assert_eq!(
        read["value"]["turns"][0]["refused"],
        "one two three four five six seven"
    );
    // A run that passes its checks adds no lesson.
    assert_eq!(turns(&d, "describe").len(), 1);

    // Played again from the journal: no model, no store read, the same prompt
    // is not asked for again, and the audit holds.
    std::fs::remove_file(d.join("board.json")).unwrap();
    let silent = Mock {
        refuse: true,
        ..Default::default()
    };
    let (o, _) = run_on(&d, &p, silent, "r2");
    assert!(matches!(o, Outcome::Done(_)), "{o:?}");
    assert!(turns(&d, "describe").is_empty(), "a replay writes nothing");
    let a = p.audit(&j2).unwrap();
    assert!(a.problems.is_empty(), "{:?}", a.problems);
}

#[test]
fn the_same_refusal_twice_is_one_example_and_the_window_is_kept() {
    let p = parse(NOTES);
    let d = scratch("window");
    for (i, text) in [
        "a b c d e f",
        "a b c d e f",
        "g h i j k l",
        "m n o p q r",
        "s t u v w x",
        "y z a b c d",
    ]
    .iter()
    .enumerate()
    {
        run_on(&d, &p, Mock::default().writes(&[text]), &format!("w{i}"));
    }
    let kept = turns(&d, "describe");
    // Window 3: the newest three of five different ones, the repeat once.
    assert_eq!(kept.len(), 3);
    assert_eq!(kept[0]["refused"], "m n o p q r");
    assert_eq!(kept[2]["refused"], "y z a b c d");
    // `last 2` is what the writer is shown.
    let host = Mock::default().writes(&["ok"]);
    let seen = host.prompts.clone();
    run_on(&d, &p, host, "w-next");
    let told = seen.lock().unwrap()[0].clone();
    assert!(
        !told.contains("m n o p q r")
            && told.contains("s t u v w x")
            && told.contains("y z a b c d"),
        "{told}"
    );
}

#[test]
fn what_the_writer_is_shown_is_masked_by_its_policy() {
    let src = format!("{NOTES}\npolicy for writer {{ mask emails before model }}\n");
    let p = parse(&src);
    let d = scratch("masked");
    run_on(
        &d,
        &p,
        Mock::default().writes(&["mail ana@example.com about the order now please"]),
        "m1",
    );
    assert!(turns(&d, "describe")[0]["refused"]
        .as_str()
        .unwrap()
        .contains("ana@example.com"));
    let host = Mock::default().writes(&["ok"]);
    let seen = host.prompts.clone();
    run_on(&d, &p, host, "m2");
    let told = seen.lock().unwrap()[0].clone();
    assert!(told.contains("refused before"), "{told}");
    assert!(!told.contains("ana@example.com"), "{told}");
}

#[test]
fn each_business_has_its_own_examples() {
    let p = parse(NOTES);
    let (a, b) = (scratch("biz-a"), scratch("biz-b"));
    run_on(&a, &p, Mock::default().writes(&["1 2 3 4 5 6 7"]), "a1");
    assert_eq!(turns(&a, "describe").len(), 1);
    assert!(turns(&b, "describe").is_empty());
}

#[test]
fn a_question_teaches_a_task_that_learns() {
    let ok = format!(
        r#"{AGENTS}
lessons notes {{ window 3 }}
workflow main() -> Text {{
  agent: writer
  copy: Text = task describe {{
    goal: "Write a note."
    learns: notes
    ensure copy.words >= 1
  }}
  ask owner -> ok: Approval {{ label: "Publish?"  show: copy  teaches: describe }}
  return copy
}}
"#
    );
    parse(&ok);
    let e = refused(&ok.replace("learns: notes", ""));
    assert!(
        e.contains("`teaches: describe`") && e.contains("does not learn"),
        "{e}"
    );
    let e = refused(&ok.replace("teaches: describe", "teaches: descirbe"));
    assert!(
        e.contains("no task of that name") && e.contains("describe"),
        "{e}"
    );
}

#[test]
fn what_is_learned_from_is_declared() {
    let e = refused(&NOTES.replace(
        "lessons notes { window 3  keep 90d  redact emails after 30d  erase on request }",
        "session notes by ticket { window 3 }",
    ));
    assert!(e.contains("not `lessons`"), "{e}");
    let e = refused(&NOTES.replace("learns: notes last 2", "learns: nots"));
    assert!(e.contains("no `lessons` of that name"), "{e}");
    let e = refused(&NOTES.replace("learns: notes last 2", "learns: notes last 99"));
    assert!(e.contains("from 1 to 20"), "{e}");
    let e = refused(&NOTES.replace(
        "learns: notes last 2",
        "remembers: notes(\"a\") { user: copy, assistant: copy }",
    ));
    assert!(e.contains("written by the engine"), "{e}");
}

#[test]
fn the_example_passes_its_own_tests() {
    let program = Program::load("examples/learning").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = program.test();
    assert_eq!(reports.len(), 4);
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

// ------------------------------------------------------------- journals

const DESK: &str = r#"
use roles { owner }
agent small { provider: http url: "http://s.invalid" }
agent critic { provider: http url: "http://c.invalid" }
rubric voice { "speaks as we" }
workflow main(n: Text = "a") -> Text {
  agent: small
  copy: Text = task describe {
    goal: "Write"
    ensure copy.words >= 1
    ensure judge by critic "it is kind"
  }
  return copy
}
"#;

struct J {
    lines: Vec<String>,
    plan: String,
    ts: u64,
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

impl J {
    fn new(plan: &str, id: &str) -> J {
        let mut j = J {
            lines: vec![],
            plan: plan.into(),
            ts: now(),
        };
        j.at(
            "1",
            "main",
            "run.started",
            json!({"workflow": "main", "id": id}),
        );
        j
    }
    fn at(&mut self, addr: &str, path: &str, kind: &str, data: Value) {
        self.ts += 10;
        self.lines.push(
            json!({"ts": self.ts, "plan": self.plan, "addr": addr, "path": path, "kind": kind,
                "k": format!("{addr}|{kind}|{}", self.lines.len()), "data": data})
            .to_string(),
        );
    }
    fn ev(&mut self, kind: &str, data: Value) {
        self.at("1.1", "main/describe", kind, data);
    }
    fn start(&mut self, n: u32) {
        self.ev("task.started", json!({"attempt": n, "agent": "small"}));
    }
    /// An attempt refused by the judge, with its reason.
    fn refused(&mut self, n: u32, why: &str, output: &str) {
        self.start(n);
        self.ev(
            "ensure.passed",
            json!({"ensure": "copy.words >= 1", "why": ""}),
        );
        self.ev("agent.turn", json!({"judge": true, "agent": "critic", "text": "it is kind", "verdict": false, "why": why}));
        self.ev(
            "ensure.failed",
            json!({"ensure": "judge by critic \"it is kind\"", "why": why, "output": output}),
        );
        self.ev("task.attempt_failed", json!({"attempt": n, "reason": format!("ensure failed: judge by critic \"it is kind\" ({why})")}));
    }
    /// An attempt the judge let through.
    fn accepted(&mut self, n: u32, output: &str) {
        self.start(n);
        self.ev(
            "ensure.passed",
            json!({"ensure": "copy.words >= 1", "why": ""}),
        );
        self.ev("agent.turn", json!({"judge": true, "agent": "critic", "text": "it is kind", "verdict": true, "why": ""}));
        self.ev(
            "ensure.passed",
            json!({"ensure": "judge by critic \"it is kind\"", "why": ""}),
        );
        self.ev(
            "task.done",
            json!({"output": output, "attempt": n, "by": "small"}),
        );
    }
    /// The owner is shown a result, and answers.
    fn owner(&mut self, show: &str, answer: &str, value: Value) {
        self.at(
            "1.2",
            "main/ok",
            "ask.waiting",
            json!({"id": "1.2", "n": 0, "context": {"show": show}, "message": "Publish?"}),
        );
        self.at(
            "1.2",
            "main/ok",
            "ask.answered",
            json!({"id": "1.2", "answer": answer, "value": value, "by": "owner"}),
        );
    }
    fn end(&mut self) {
        self.at("1", "main", "run.done", json!({"output": "x"}));
    }
    fn save(&self, dir: &Path, name: &str) {
        std::fs::write(
            dir.join(format!("{name}.jsonl")),
            self.lines.join("\n") + "\n",
        )
        .unwrap();
    }
}

fn words(n: usize, w: &str) -> String {
    vec![w; n].join(" ")
}

fn desk(name: &str) -> (Program, PathBuf, PathBuf) {
    let d = scratch(name);
    let prog = d.join("prog");
    std::fs::create_dir_all(&prog).unwrap();
    std::fs::write(prog.join("main.leash"), DESK).unwrap();
    let p = Program::load(&prog.to_string_lossy()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let runs = d.join("runs");
    std::fs::create_dir_all(&runs).unwrap();
    (p, prog, runs)
}

fn learn_opts(runs: &Path, min: usize) -> leash::learn::Options {
    leash::learn::Options {
        scan: leash::learn::Scan {
            runs: runs.to_path_buf(),
            ..Default::default()
        },
        min,
    }
}

#[test]
fn a_recurring_too_long_becomes_a_computed_ensure() {
    let (p, _, runs) = desk("learn-long");
    // Four runs: the judge says "too long" in four ways, and what it let
    // through is twenty words.
    for (i, why) in [
        "too long",
        "way too many words",
        "please shorten it",
        "it is too wordy",
    ]
    .iter()
    .enumerate()
    {
        let mut j = J::new(&p.plan, &format!("r{i}"));
        j.refused(1, why, &words(60, "word"));
        j.accepted(2, &words(20, "word"));
        j.end();
        j.save(&runs, &format!("r{i}"));
    }
    let r = leash::learn::analyze(&p, &learn_opts(&runs, 3));
    let prop = r
        .groups
        .iter()
        .find_map(|(_, p)| p.clone())
        .expect("a proposal");
    assert_eq!(prop.kind, "ensure");
    assert_eq!(prop.line, "ensure copy.words <= 20", "{prop:?}");
    assert_eq!(prop.count, 4);
    // Nothing is written to the program, and the proposal is on the log.
    assert_eq!(leash::learn::record(&r, &runs, &p.plan).unwrap(), 1);
    assert_eq!(leash::learn::record(&r, &runs, &p.plan).unwrap(), 0, "once");
    let listed = leash::learn::list(&runs);
    assert_eq!(listed[0]["status"], "proposed");
    assert!(std::fs::read_to_string(&p.files[0]).unwrap() == DESK);
    // Fewer than --min: nothing.
    let r = leash::learn::analyze(&p, &learn_opts(&runs, 5));
    assert!(r.groups.is_empty());
}

#[test]
fn what_is_not_mechanical_becomes_a_criterion() {
    let (p, _, runs) = desk("learn-criterion");
    for i in 0..3 {
        let mut j = J::new(&p.plan, &format!("c{i}"));
        j.refused(1, "it sounds pushy", "Buy now!");
        j.accepted(2, "A mug, made by hand.");
        j.end();
        j.save(&runs, &format!("c{i}"));
    }
    let r = leash::learn::analyze(&p, &learn_opts(&runs, 3));
    let prop = r.groups[0].1.clone().expect("a proposal");
    assert_eq!(prop.kind, "criterion");
    assert_eq!(
        prop.line,
        "ensure judge \"the result is free of this fault: it sounds pushy\""
    );
    assert!(prop.rubric.is_none());
}

#[test]
fn a_forbidden_word_and_a_missing_term_are_mechanical() {
    let (p, _, runs) = desk("learn-words");
    for i in 0..3 {
        let mut j = J::new(&p.plan, &format!("f{i}"));
        j.refused(1, "avoid the word 'revolutionary'", "A revolutionary mug.");
        j.accepted(2, "A mug.");
        j.end();
        j.save(&runs, &format!("f{i}"));
    }
    for i in 0..3 {
        let mut j = J::new(&p.plan, &format!("m{i}"));
        j.refused(1, "it does not mention \"refund\"", "Sorry.");
        j.accepted(2, "A refund is on its way.");
        j.end();
        j.save(&runs, &format!("m{i}"));
    }
    let r = leash::learn::analyze(&p, &learn_opts(&runs, 3));
    let lines: Vec<String> = r
        .groups
        .iter()
        .filter_map(|(_, p)| p.as_ref().map(|p| p.line.clone()))
        .collect();
    assert!(
        lines.contains(&"ensure !copy.lower.contains(\"revolutionary\")".to_string()),
        "{lines:?}"
    );
    assert!(
        lines.contains(&"ensure copy.lower.contains(\"refund\")".to_string()),
        "{lines:?}"
    );
}

#[test]
fn the_owner_taking_a_word_out_is_a_reason_too() {
    let (p, _, runs) = desk("learn-owner");
    for i in 0..3 {
        let mut j = J::new(&p.plan, &format!("o{i}"));
        let out = "A revolutionary mug for tea.";
        j.accepted(1, out);
        j.owner(out, "provide", json!("A mug for tea."));
        j.end();
        j.save(&runs, &format!("o{i}"));
    }
    let r = leash::learn::analyze(&p, &learn_opts(&runs, 3));
    let prop = r
        .groups
        .iter()
        .find_map(|(_, p)| p.clone())
        .expect("a proposal");
    assert_eq!(
        prop.line, "ensure !copy.lower.contains(\"revolutionary\")",
        "{prop:?}"
    );
}

#[test]
fn a_proposal_changes_nothing_until_it_is_approved_and_applied() {
    let (p, prog, runs) = desk("learn-apply");
    for i in 0..3 {
        let mut j = J::new(&p.plan, &format!("a{i}"));
        j.refused(1, "too long", &words(60, "word"));
        j.accepted(2, &words(20, "word"));
        j.end();
        j.save(&runs, &format!("a{i}"));
    }
    let r = leash::learn::analyze(&p, &learn_opts(&runs, 3));
    leash::learn::record(&r, &runs, &p.plan).unwrap();
    let id = leash::learn::list(&runs)[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    // Not approved: refused, the file untouched.
    let e = leash::learn::apply(&p, &runs, &id).unwrap_err();
    assert!(e.contains("only an approved one"), "{e}");
    assert_eq!(
        std::fs::read_to_string(prog.join("main.leash")).unwrap(),
        DESK
    );
    // The patch can be read first.
    let patch = leash::learn::patch_text(&p, &leash::learn::proposal(&runs, &id).unwrap()).unwrap();
    assert!(patch.contains("+    ensure copy.words <= 20"), "{patch}");
    leash::learn::decide(&runs, &id, true, "dana").unwrap();
    let (file, from, to) = leash::learn::apply(&p, &runs, &id).unwrap();
    assert!(file.ends_with("main.leash"));
    assert_ne!(from, to);
    let now = std::fs::read_to_string(prog.join("main.leash")).unwrap();
    // Before the first `ensure`: a computed check is asked before a judge.
    let at = now.find("ensure copy.words <= 20").expect("the line is in");
    assert!(at < now.find("ensure copy.words >= 1").unwrap());
    // It is a program, on a new version that is kept.
    let q = Program::load(&prog.to_string_lossy()).unwrap();
    assert_eq!(q.plan, to);
    assert!(runs.join(".versions").join(&to).exists());
    let log = leash::learn::read_log(&runs);
    assert_eq!(leash::learn::status_of(&log, &id), "applied");
    assert!(log
        .iter()
        .any(|e| e["event"] == "approved" && e["by"] == "dana"));
    // Applied once.
    assert!(leash::learn::apply(&q, &runs, &id).is_err());
}

#[test]
fn a_rejected_proposal_is_not_proposed_again() {
    let (p, _, runs) = desk("learn-reject");
    for i in 0..3 {
        let mut j = J::new(&p.plan, &format!("x{i}"));
        j.refused(1, "too long", &words(60, "word"));
        j.accepted(2, &words(20, "word"));
        j.end();
        j.save(&runs, &format!("x{i}"));
    }
    let r = leash::learn::analyze(&p, &learn_opts(&runs, 3));
    leash::learn::record(&r, &runs, &p.plan).unwrap();
    let id = leash::learn::list(&runs)[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    leash::learn::decide(&runs, &id, false, "dana").unwrap();
    assert_eq!(leash::learn::record(&r, &runs, &p.plan).unwrap(), 0);
    assert!(leash::learn::apply(&p, &runs, &id)
        .unwrap_err()
        .contains("rejected"));
}

#[test]
fn a_criterion_goes_into_the_rubric_the_task_is_judged_by() {
    let src = DESK.replace(
        "ensure judge by critic \"it is kind\"",
        "ensure judge by critic \"it is kind\"\n    ensure judge by critic rubric voice",
    );
    let d = scratch("learn-rubric");
    let prog = d.join("prog");
    std::fs::create_dir_all(&prog).unwrap();
    std::fs::write(prog.join("main.leash"), &src).unwrap();
    let p = Program::load(&prog.to_string_lossy()).unwrap();
    let runs = d.join("runs");
    std::fs::create_dir_all(&runs).unwrap();
    for i in 0..3 {
        let mut j = J::new(&p.plan, &format!("k{i}"));
        j.refused(1, "it sounds pushy", "Buy!");
        j.accepted(2, "A mug.");
        j.end();
        j.save(&runs, &format!("k{i}"));
    }
    let r = leash::learn::analyze(&p, &learn_opts(&runs, 3));
    let prop = r
        .groups
        .iter()
        .find_map(|(_, p)| p.clone())
        .expect("a proposal");
    assert_eq!(prop.rubric.as_deref(), Some("voice"));
    assert!(
        prop.line.starts_with("should \"is free of this fault"),
        "{}",
        prop.line
    );
    leash::learn::record(&r, &runs, &p.plan).unwrap();
    leash::learn::decide(&runs, &prop.id, true, "dana").unwrap();
    leash::learn::apply(&p, &runs, &prop.id).unwrap();
    let now = std::fs::read_to_string(prog.join("main.leash")).unwrap();
    assert!(!now.contains("rubric voice { \"speaks as we\" }"));
    let q = Program::load(&prog.to_string_lossy()).unwrap();
    assert_eq!(q.file.rubric("voice").unwrap().criteria.len(), 2, "{now}");
}

#[test]
fn a_model_may_word_a_criterion_and_it_is_on_the_log() {
    let (p, _, runs) = desk("learn-phrase");
    for i in 0..3 {
        let mut j = J::new(&p.plan, &format!("p{i}"));
        j.refused(1, "it sounds pushy", "Buy now!");
        j.accepted(2, "A mug.");
        j.end();
        j.save(&runs, &format!("p{i}"));
    }
    let mut r = leash::learn::analyze(&p, &learn_opts(&runs, 3));
    let mut host = Mock::default().says("critic", &[(false, "avoids pushy wording")]);
    let n = leash::learn::phrase(&mut host, &p, &runs, &mut r, "critic").unwrap();
    assert_eq!(n, 1);
    let prop = r.groups[0].1.clone().unwrap();
    assert_eq!(
        prop.line,
        "ensure judge \"the result avoids pushy wording\""
    );
    let log = leash::learn::read_log(&runs);
    let phrased = log
        .iter()
        .find(|e| e["event"] == "phrased")
        .expect("on the log");
    assert_eq!(phrased["agent"], "critic");
    assert!(phrased["question"]
        .as_str()
        .unwrap()
        .contains("it sounds pushy"));
    // No model is needed to group, propose or apply.
    let again = leash::learn::analyze(&p, &learn_opts(&runs, 3));
    assert!(again.groups[0]
        .1
        .as_ref()
        .unwrap()
        .line
        .contains("free of this fault"));
}

// ------------------------------------------------------------- judges

#[test]
fn a_judge_is_set_beside_what_the_owner_decided() {
    let (p, _, runs) = desk("judges");
    // Ten results the judge let through: the owner approved seven, took one
    // as it stood when asked to write it, rejected one and rewrote one.
    for i in 0..10 {
        let mut j = J::new(&p.plan, &format!("j{i}"));
        let out = format!("note number {i}");
        j.accepted(1, &out);
        if i < 7 {
            j.owner(&out, "approve", Value::Null);
        } else if i == 7 {
            j.owner(&out, "reject", Value::Null);
        } else if i == 8 {
            j.owner(&out, "provide", json!("something else"));
        } else {
            j.owner(&out, "provide", json!(out));
        }
        j.end();
        j.save(&runs, &format!("j{i}"));
    }
    // 10 yeses: approve 7 + provide-same 1 = 8 approved; reject 1 + edit 1 = 2 rejected.
    let r = leash::judges::report(
        &p,
        &leash::judges::Options {
            scan: leash::learn::Scan {
                runs: runs.clone(),
                ..Default::default()
            },
            max_false_yes: 10.0,
            min: 5,
        },
    );
    let critic = &r["judges"][0];
    assert_eq!(critic["judge"], "critic");
    assert_eq!(critic["ruled"], 10);
    assert_eq!(critic["yes"], 10);
    assert_eq!(critic["false_yes"], 2);
    assert_eq!(critic["false_yes_rate"], 20.0);
    assert_eq!(critic["agreement_rate"], 80.0);
    assert_eq!(critic["flagged"], true);
    assert_eq!(r["flagged"], json!(["critic"]));
    // A looser threshold, or too few rulings, flags nothing.
    let r = leash::judges::report(
        &p,
        &leash::judges::Options {
            scan: leash::learn::Scan {
                runs: runs.clone(),
                ..Default::default()
            },
            max_false_yes: 25.0,
            min: 5,
        },
    );
    assert_eq!(r["flagged"], json!([]));
    let r = leash::judges::report(
        &p,
        &leash::judges::Options {
            scan: leash::learn::Scan {
                runs: runs.clone(),
                ..Default::default()
            },
            max_false_yes: 10.0,
            min: 20,
        },
    );
    assert_eq!(r["flagged"], json!([]));
    let t = leash::judges::text(&leash::judges::report(
        &p,
        &leash::judges::Options {
            scan: leash::learn::Scan {
                runs,
                ..Default::default()
            },
            ..Default::default()
        },
    ));
    assert!(
        t.contains("critic") && t.contains("FLAGGED") && t.contains("false yes 2/10"),
        "{t}"
    );
}

#[test]
fn a_no_the_owner_overruled_is_a_false_no_and_criteria_are_told_apart() {
    let src = DESK.replace(
        "ensure judge by critic \"it is kind\"",
        "ensure judge by critic rubric voice",
    );
    let d = scratch("judges-fn");
    let prog = d.join("prog");
    std::fs::create_dir_all(&prog).unwrap();
    std::fs::write(prog.join("main.leash"), src).unwrap();
    let p = Program::load(&prog.to_string_lossy()).unwrap();
    let runs = d.join("runs");
    std::fs::create_dir_all(&runs).unwrap();
    // The judge refused a result; the task gave up; the owner wrote that very result.
    for i in 0..2 {
        let mut j = J::new(&p.plan, &format!("n{i}"));
        j.start(1);
        j.ev("agent.turn", json!({"judge": true, "agent": "critic", "text": "speaks as we", "verdict": false, "why": "no 'we'"}));
        j.ev("agent.turn", json!({"judge": true, "agent": "critic", "text": "one emoji", "verdict": true, "why": ""}));
        j.ev("ensure.failed", json!({"ensure": "judge by critic rubric voice", "why": "no 'we'", "output": "Our mug."}));
        j.ev("task.attempt_failed", json!({"attempt": 1, "reason": "ensure failed: judge by critic rubric voice (no 'we')"}));
        j.at("1.1", "main/describe", "ask.waiting", json!({"id": "1.1", "n": 0, "context": {"task": "describe", "last_error": "x", "kind": "output"}, "message": "stuck"}));
        j.at(
            "1.1",
            "main/describe",
            "ask.answered",
            json!({"id": "1.1", "answer": "provide", "value": "Our mug.", "by": "owner"}),
        );
        j.end();
        j.save(&runs, &format!("n{i}"));
    }
    let r = leash::judges::report(
        &p,
        &leash::judges::Options {
            scan: leash::learn::Scan {
                runs,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let critic = &r["judges"][0];
    assert_eq!(critic["false_no"], 2, "{r}");
    assert_eq!(critic["false_no_rate"], 100.0);
    let crit = critic["criteria"].as_array().unwrap();
    let we = crit
        .iter()
        .find(|c| c["criterion"] == "speaks as we")
        .unwrap();
    assert_eq!(
        (we["no"].clone(), we["false_no"].clone()),
        (json!(2), json!(2))
    );
    let emoji = crit.iter().find(|c| c["criterion"] == "one emoji").unwrap();
    assert_eq!(
        (emoji["yes"].clone(), emoji["false_yes"].clone()),
        (json!(2), json!(0)),
        "the owner took the result, so its yes was right: {emoji}"
    );
}

// ------------------------------------------------------------- a workspace

fn tree(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let d = scratch(name);
    for (rel, text) in files {
        let p = d.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    d
}

const WS: &str = "workspace shop { members: [\"voice\", \"desk\"] }\n";
const VOICE: &str = r#"
use roles { owner }
public rubric brand_voice {
  "speaks as 'we', never as 'I'"
  should "uses at most one emoji"
}
rubric private_notes { "not for anyone else" }
"#;
const DESK_MEMBER: &str = r#"
use roles { owner }
use voice { brand_voice }
agent writer { provider: http url: "http://w.invalid" }
agent expert { provider: http url: "http://e.invalid" }
workflow main() -> Text {
  agent: writer
  return task "Reply" {
    ensure answer.words >= 1
    ensure judge by expert rubric brand_voice
  }
}
"#;

#[test]
fn a_rubric_is_public_in_a_workspace_and_used_by_name() {
    let d = tree(
        "ws-rubric",
        &[
            ("workspace.leash", WS),
            ("voice/main.leash", VOICE),
            ("desk/main.leash", DESK_MEMBER),
        ],
    );
    let p = Program::load(&d.join("desk").to_string_lossy())
        .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    assert_eq!(p.file.rubric("brand_voice").unwrap().criteria.len(), 2);
    assert!(p.file.rubric("private_notes").is_none());
    // The judges are the member's own.
    let host = Mock::default().says("expert", &[(true, "")]);
    assert!(matches!(
        go(&p, host.clone(), &jfile(&d, "ws")),
        Outcome::Done(_)
    ));
    assert_eq!(host.asked_of("expert"), 2);
}

#[test]
fn a_private_rubric_is_not_for_the_others() {
    let d = tree(
        "ws-private",
        &[
            ("workspace.leash", WS),
            ("voice/main.leash", VOICE),
            (
                "desk/main.leash",
                &DESK_MEMBER
                    .replace("use voice { brand_voice }", "use voice { private_notes }")
                    .replace("rubric brand_voice", "rubric private_notes"),
            ),
        ],
    );
    let e = Program::load(&d.join("desk").to_string_lossy())
        .err()
        .expect("refused")
        .join("\n");
    assert!(
        e.contains("private_notes") && e.contains("not public"),
        "{e}"
    );
}

// ------------------------------------------------------------- house rules

#[test]
fn a_house_rule_may_be_a_rubric_judged_by_the_agent_itself() {
    let src = format!(
        r#"{AGENTS}
rubric voice {{ "speaks as we" }}
rules maison {{ ensure judge rubric voice }}
agent shop {{ provider: http url: "http://s.invalid"  rules: [maison] }}
workflow main() -> Text {{
  agent: shop
  return task "Reply" {{ ensure answer.words >= 1 }}
}}
"#
    );
    let p = parse(&src);
    let d = scratch("house");
    let host = Mock::default().says("shop", &[(true, "")]);
    assert!(matches!(
        go(&p, host.clone(), &jfile(&d, "h")),
        Outcome::Done(_)
    ));
    assert_eq!(host.asked_of("shop"), 1);
    let e = refused(&src.replace(
        "ensure judge rubric voice",
        "ensure judge by expert rubric voice",
    ));
    assert!(e.contains("leave out `by`"), "{e}");
}

#[test]
fn a_program_named_by_a_relative_path_gets_its_proposal() {
    // `leash learn prog --runs runs`, from the folder that holds both:
    // the program's files are named relative to where the command is run.
    let (p, _, runs) = desk("learn-relative");
    for i in 0..3 {
        let mut j = J::new(&p.plan, &format!("rel{i}"));
        j.refused(1, "too long", &words(60, "word"));
        j.accepted(2, &words(20, "word"));
        j.end();
        j.save(&runs, &format!("rel{i}"));
    }
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["learn", "prog", "--runs", "runs", "--min", "3"])
        .current_dir(runs.parent().unwrap())
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{said}");
    assert!(said.contains("ensure copy.words <= 20"), "{said}");
    assert!(said.contains("1 proposal(s) written"), "{said}");
}
