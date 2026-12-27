//! `best of N by <agent>`, `ensure judge by [a, b] cascade`, `sample`, and
//! a judge shown pictures (`with [...]`).

use leash::board::{Board, MemoryBoard};
use leash::host::{
    open_spec, Attachment, Call, Host, JudgeKit, Said, ToolCall, ToolSpec, Turn, TurnRequest,
};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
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

const AGENTS: &str = r#"
use roles { owner }
agent writer { provider: http url: "http://w.invalid" }
agent expert { provider: http url: "http://e.invalid" }
agent haiku  { provider: http url: "http://h.invalid" }
agent sonnet { provider: http url: "http://s.invalid" }
agent eyes   { provider: anthropic model: "vision-model" url: "http://v.invalid" }
agent eyes2  { provider: openai model: "vision-model" url: "http://v2.invalid" key: EYES_KEY }
"#;

/// A workflow of one task, whose lines (`ensure`s, `best of`) are given.
fn program(lines: &str) -> String {
    format!(
        r#"{AGENTS}
workflow main(frame: Image = "frame.png", words: Text = "a spoken line") -> Text {{
  agent: writer
  on fail {{ retry 1  notify owner "x"  abort }}
  return task "Reply" {{
    {lines}
  }}
}}
"#
    )
}

/// What was judged: judge, output, criteria, verdict.
type Judged = Arc<Mutex<Vec<(String, String, Vec<String>, bool)>>>;

/// The choices each pick was made among.
type PickedFrom = Arc<Mutex<Vec<(String, Vec<Value>)>>>;

/// The pictures each task was shown.
type TaskMedia = Arc<Mutex<Vec<(String, Vec<String>)>>>;

#[derive(Clone, Default)]
struct Mock {
    /// What the writer hands in, in turn.
    texts: Arc<Mutex<Vec<String>>>,
    /// What each judge answers, in turn: verdict, why, sure.
    said: Verdicts,
    /// Who judged, what they saw (the result), and what pictures.
    judged: Judged,
    /// The picks, in turn, and what the picker was shown each time.
    picks: Arc<Mutex<Vec<(usize, String)>>>,
    picked_from: PickedFrom,
    models: Arc<Mutex<usize>>,
    prompts: Arc<Mutex<Vec<String>>>,
    /// The pictures each model turn was sent, by agent.
    task_media: TaskMedia,
}

impl Mock {
    fn writes(self, t: &[&str]) -> Self {
        *self.texts.lock().unwrap() = t.iter().rev().map(|s| s.to_string()).collect();
        self
    }
    fn says(self, who: &str, v: &[(bool, &str, Option<bool>)]) -> Self {
        self.said.lock().unwrap().insert(
            who.into(),
            v.iter().map(|(b, w, s)| (*b, w.to_string(), *s)).collect(),
        );
        self
    }
    fn picks(self, v: &[(usize, &str)]) -> Self {
        *self.picks.lock().unwrap() = v.iter().rev().map(|(n, w)| (*n, w.to_string())).collect();
        self
    }
    fn judged_by(&self) -> Vec<String> {
        self.judged
            .lock()
            .unwrap()
            .iter()
            .map(|j| j.0.clone())
            .collect()
    }
    fn answer(&self, who: &str) -> Option<(bool, String, Option<bool>)> {
        let mut said = self.said.lock().unwrap();
        let list = said.get_mut(who)?;
        if list.len() > 1 {
            Some(list.remove(0))
        } else {
            list.first().cloned()
        }
    }
}

impl Host for Mock {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        *self.models.lock().unwrap() += 1;
        self.task_media.lock().unwrap().push((
            req.agent.name.clone(),
            req.media.iter().map(|m| m.name().to_string()).collect(),
        ));
        let sent: String = req
            .messages
            .iter()
            .map(|m| format!("{m:?}"))
            .collect::<Vec<_>>()
            .join("\n");
        self.prompts.lock().unwrap().push(sent);
        let n = self.prompts.lock().unwrap().len();
        let text = self
            .texts
            .lock()
            .unwrap()
            .pop()
            .unwrap_or_else(|| format!("reply number {n} for ana@example.com"));
        Ok(Turn {
            calls: vec![ToolCall {
                id: format!("c{n}"),
                name: "submit".into(),
                args: json!({"answer": text}),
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
        _: &str,
        o: &Value,
    ) -> Option<(bool, String)> {
        self.judged
            .lock()
            .unwrap()
            .push((a.name.clone(), o.to_string(), vec![], false));
        self.answer(&a.name).map(|(b, w, _)| (b, w))
    }
    fn judge_kit(
        &mut self,
        a: &leash::ast::AgentDecl,
        _: &str,
        p: &str,
        o: &Value,
        kit: &JudgeKit,
    ) -> Option<Said> {
        let shown: Vec<String> = kit.media.iter().map(|m| m.name().to_string()).collect();
        self.judged
            .lock()
            .unwrap()
            .push((a.name.clone(), format!("{o} // {p}"), shown, kit.sure));
        self.answer(&a.name).map(|(pass, why, sure)| Said {
            pass,
            why,
            sure: kit.sure.then_some(sure).flatten(),
        })
    }
    fn pick_one(
        &mut self,
        a: &leash::ast::AgentDecl,
        _: &str,
        p: &str,
        c: &[Value],
    ) -> Option<(usize, String)> {
        self.picked_from
            .lock()
            .unwrap()
            .push((p.to_string(), c.to_vec()));
        let _ = a;
        self.picks.lock().unwrap().pop()
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

fn journal(name: &str) -> String {
    let p = std::env::temp_dir().join(format!("leash-more-{}-{name}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&p);
    p.to_string_lossy().into()
}

fn events(path: &str) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn of_kind<'a>(ev: &'a [Value], kind: &str) -> Vec<&'a Value> {
    ev.iter().filter(|e| e["kind"] == kind).collect()
}

fn run(p: &Program, host: Mock, j: &str) -> Outcome {
    Engine::new(p, host)
        .journal(j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome
}

/// A board several runs share.
#[derive(Clone, Default)]
struct Shared(Arc<MemoryBoard>);
impl Board for Shared {
    fn read(&self) -> Result<Map<String, Value>, String> {
        self.0.read()
    }
    fn post(&self, k: &str, m: &str, add: bool, v: &Value, from: &Value) -> Result<Value, String> {
        self.0.post(k, m, add, v, from)
    }
    fn keep(
        &self,
        f: &mut dyn FnMut(&mut Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        self.0.keep(f)
    }
}

fn run_on(p: &Program, host: Mock, j: &str, board: &Shared) -> Outcome {
    Engine::new(p, host)
        .journal(j)
        .board(board.clone())
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome
}

// ============================================================ best of N

const BEST: &str = r#"best of 3 by expert "the strongest line"
    ensure answer.words <= 4  else "at most four words""#;

#[test]
fn best_of_is_refused_where_it_cannot_work() {
    let e = refused(&program(
        r#"best of 1 by expert "x"  ensure answer.words >= 1"#,
    ));
    assert!(e.contains("2 to 8"), "{e}");
    let e = refused(&program(
        r#"best of 9 by expert "x"  ensure answer.words >= 1"#,
    ));
    assert!(e.contains("2 to 8"), "{e}");
    let e = refused(&program(
        r#"best of 3 by expret "x"  ensure answer.words >= 1"#,
    ));
    assert!(e.contains("did you mean `expert`"), "{e}");
    let e = refused(&program(r#"best of 3 by expert  ensure answer.words >= 1"#));
    assert!(e.contains("in quotes"), "{e}");
    let e = refused(&program(
        r#"best of 3 expert "x"  ensure answer.words >= 1"#,
    ));
    assert!(e.contains("says who picks"), "{e}");
    // A picker is a judge: the task needs a check the engine computes.
    let e = refused(&program(
        r#"best of 3 by expert "x"  ensure judge by haiku "y""#,
    ));
    assert!(
        e.contains("rests on `judge` alone") || e.contains("no check the runtime computes"),
        "{e}"
    );
    // A media model cannot pick.
    let e = refused(&format!(
        "{}\nagent painter {{ provider: local model: hub::text_to_image::sdxs }}",
        program(r#"best of 3 by painter "x"  ensure answer.words >= 1"#)
    ));
    assert!(e.contains("painter"), "{e}");
    // Each candidate would call a tool the task requires.
    let src = format!(
        r#"{AGENTS}
tools web {{ use: [fetch] }}
workflow main() -> Text {{
  agent: writer
  return task "Reply" {{
    tools: [fetch]
    requires: [fetch]
    best of 3 by expert "x"
    ensure answer.words >= 1
  }}
}}
"#
    );
    let e = refused(&src);
    assert!(e.contains("best of 3") && e.contains("requires"), "{e}");
    // `explore` already makes candidates.
    let e = refused(&program(
        r#"explore: 3  pick: "x"  best of 3 by expert "x"  ensure answer.words >= 1"#,
    ));
    assert!(e.contains("`best of` and `explore`"), "{e}");
    parse(&program(BEST));
}

#[test]
fn candidates_that_fail_the_checks_are_dropped_and_the_picker_sees_the_rest() {
    let p = parse(&program(BEST));
    let host = Mock::default()
        .writes(&[
            "far too many words to be a good line",
            "warm hands slow",
            "held by hand",
        ])
        .picks(&[(2, "the second is plainer")]);
    let from = host.picked_from.clone();
    let models = host.models.clone();
    let j = journal("pick");
    let Outcome::Done(v) = run(&p, host.clone(), &j) else {
        panic!()
    };
    // Of the two that passed, the second: the third candidate.
    assert_eq!(v, "held by hand");
    assert_eq!(*models.lock().unwrap(), 3);
    let seen = from.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(
        seen[0].1,
        vec![json!("warm hands slow"), json!("held by hand")]
    );
    assert!(seen[0].0.contains("the strongest line"));
    let ev = events(&j);
    let dropped = of_kind(&ev, "candidate.dropped");
    assert_eq!(dropped.len(), 1);
    assert_eq!(dropped[0]["data"]["candidate"], 1);
    assert!(dropped[0]["data"]["reason"]
        .as_str()
        .unwrap()
        .contains("at most four words"));
    let picked = of_kind(&ev, "candidate.picked");
    assert_eq!(picked.len(), 1);
    let d = &picked[0]["data"];
    assert_eq!(d["choice"], 3);
    assert_eq!(d["passed"], json!([2, 3]));
    assert_eq!(d["dropped"], json!([1]));
    assert_eq!(d["why"], "the second is plainer");
    assert_eq!(d["picker"], "expert");
    // The pick is a turn of the picker's, in its own name.
    let turns: Vec<&Value> = ev
        .iter()
        .filter(|e| e["kind"] == "agent.turn" && e["data"]["pick"].is_u64())
        .collect();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0]["data"]["agent"], "expert");
    // One attempt, whatever the number of candidates.
    assert_eq!(of_kind(&ev, "task.started").len(), 1);
    assert_eq!(of_kind(&ev, "task.candidate").len(), 3);
    let done = of_kind(&ev, "task.done");
    assert_eq!(done[0]["data"]["output"], "held by hand");
    let a = p.audit(&j).unwrap();
    assert!(a.problems.is_empty(), "{:?}", a.problems);
}

#[test]
fn a_task_played_again_from_its_journal_picks_the_same_and_calls_no_model() {
    let p = parse(&program(BEST));
    let host = Mock::default()
        .writes(&["warm hands", "held by hand", "slow mornings"])
        .picks(&[(3, "plainest")]);
    let j = journal("again");
    let Outcome::Done(first) = run(&p, host.clone(), &j) else {
        panic!()
    };
    let (models, picked) = (
        *host.models.lock().unwrap(),
        host.picked_from.lock().unwrap().len(),
    );
    let Outcome::Done(second) = run(&p, host.clone(), &j) else {
        panic!()
    };
    assert_eq!(first, second);
    assert_eq!(*host.models.lock().unwrap(), models);
    assert_eq!(host.picked_from.lock().unwrap().len(), picked);
    assert_eq!(of_kind(&events(&j), "candidate.picked").len(), 1);
}

#[test]
fn a_single_survivor_is_not_put_to_the_picker() {
    let p = parse(&program(BEST));
    let host = Mock::default().writes(&[
        "much too many words in this line",
        "held by hand",
        "also much too many words in it",
    ]);
    let from = host.picked_from.clone();
    let j = journal("one");
    let Outcome::Done(v) = run(&p, host, &j) else {
        panic!()
    };
    assert_eq!(v, "held by hand");
    assert!(from.lock().unwrap().is_empty());
    let ev = events(&j);
    let d = &of_kind(&ev, "candidate.picked")[0]["data"];
    assert_eq!(d["why"], "the only candidate that passed the checks");
    assert!(ev.iter().all(|e| e["data"]["pick"].is_null()));
}

#[test]
fn with_no_candidate_left_the_task_is_tried_again_and_handed_up() {
    let p = parse(&format!(
        r#"{AGENTS}
workflow main() -> Text {{
  agent: writer
  on fail {{ retry 1  escalate to expert  notify owner "x"  abort }}
  return task "Reply" {{
    {BEST}
  }}
}}
"#
    ));
    // Two attempts of three, all too long; the expert then writes (three
    // candidates of its own, the first one good).
    let long = "this line has far too many words in it";
    let host = Mock::default()
        .writes(&[
            long,
            long,
            long,
            long,
            long,
            long,
            "held by hand",
            long,
            long,
        ])
        .picks(&[(1, "fine")]);
    let models = host.models.clone();
    let j = journal("handed");
    let Outcome::Done(v) = run(&p, host, &j) else {
        panic!()
    };
    assert_eq!(v, "held by hand");
    let ev = events(&j);
    assert_eq!(of_kind(&ev, "task.attempt_failed").len(), 2);
    assert_eq!(of_kind(&ev, "candidate.dropped").len(), 8);
    assert_eq!(*models.lock().unwrap(), 9);
    let failed = of_kind(&ev, "task.attempt_failed");
    assert!(failed[0]["data"]["reason"]
        .as_str()
        .unwrap()
        .contains("none of the 3 candidates"));
    // The attempts after the first are told why the first was refused.
    let started = of_kind(&ev, "task.started");
    assert_eq!(started.len(), 3);
    assert_eq!(started[2]["data"]["agent"], "expert");
    let a = p.audit(&j).unwrap();
    assert!(a.problems.is_empty(), "{:?}", a.problems);
}

#[test]
fn the_pick_is_held_to_the_task_s_judges_and_costs_the_pickers_turn() {
    let src = program(
        r#"best of 3 by expert "the strongest line"
    ensure answer.words <= 4  else "at most four words"
    ensure judge by haiku "it promises nothing""#,
    );
    let src = src.replace(
        "agent expert {",
        "agent expert { price { input: \"10.00\" output: \"20.00\" currency: USD }",
    );
    let p = parse(&src);
    let host = Mock::default()
        .writes(&["warm hands", "held by hand", "slow mornings"])
        .picks(&[(2, "plainest")])
        .says("haiku", &[(true, "", None)]);
    let j = journal("judges");
    assert!(matches!(run(&p, host.clone(), &j), Outcome::Done(ref v) if v == "held by hand"));
    // Only the one picked was judged.
    assert_eq!(host.judged_by(), ["haiku"]);
    assert!(host.judged.lock().unwrap()[0].1.contains("held by hand"));
    let ev = events(&j);
    // A judge that says no to the pick fails the attempt.
    let p2 = parse(&src);
    let host = Mock::default()
        .writes(&[
            "warm hands",
            "held by hand",
            "slow mornings",
            "plain hands",
            "held tight",
            "slow time",
        ])
        .picks(&[(1, "warmest"), (2, "plainest")])
        .says(
            "haiku",
            &[(false, "it promises warmth", None), (true, "", None)],
        );
    let j2 = journal("judges-no");
    assert!(matches!(run(&p2, host, &j2), Outcome::Done(_)));
    let ev2 = events(&j2);
    assert_eq!(of_kind(&ev2, "task.attempt_failed").len(), 1);
    assert!(of_kind(&ev2, "task.attempt_failed")[0]["data"]["reason"]
        .as_str()
        .unwrap()
        .contains("it promises warmth"));
    // Money: the pick's turn carries the picker's price (zero tokens here,
    // but the currency says whose price).
    let turn = ev.iter().find(|e| e["data"]["pick"].is_u64()).unwrap();
    assert_eq!(turn["data"]["money"]["currency"], "USD");
}

#[test]
fn the_picker_reads_what_its_policy_lets_it() {
    let src = format!(
        "{}\npolicy for expert {{ mask emails before model }}\n",
        program(BEST)
    );
    let p = parse(&src);
    let host = Mock::default()
        .writes(&["write ana@example.com", "held by hand", "warm hands"])
        .picks(&[(1, "x")]);
    let from = host.picked_from.clone();
    assert!(matches!(run(&p, host, &journal("mask")), Outcome::Done(_)));
    let seen = from.lock().unwrap();
    assert!(
        !seen[0]
            .1
            .iter()
            .any(|c| c.to_string().contains("ana@example.com")),
        "{:?}",
        seen[0].1
    );
}

#[test]
fn a_picker_that_picks_nobody_fails_the_attempt() {
    let p = parse(&program(BEST));
    let host = Mock::default()
        .writes(&["warm hands", "held by hand", "slow mornings"])
        .picks(&[(7, "out of range")]);
    let j = journal("outside");
    let out = run(&p, host, &j);
    assert!(
        !matches!(out, Outcome::Done(_)) || !of_kind(&events(&j), "task.attempt_failed").is_empty()
    );
    let ev = events(&j);
    let failed = of_kind(&ev, "task.attempt_failed");
    assert!(
        failed[0]["data"]["reason"]
            .as_str()
            .unwrap()
            .contains("picked candidate 7"),
        "{failed:?}"
    );
}

// ================================================================ cascade

#[test]
fn a_cascade_is_refused_where_it_does_not_make_sense() {
    let e = refused(&program(
        r#"ensure answer.words >= 1  ensure judge by [haiku, sonnet] quorum 1 cascade "x""#,
    ));
    assert!(
        e.contains("`cascade` and `quorum`") || e.contains("`quorum`"),
        "{e}"
    );
    let e = refused(&program(
        r#"ensure answer.words >= 1  ensure judge by [haiku, sonnet] cascade quorum 1 "x""#,
    ));
    assert!(e.contains("quorum") || e.contains("expected"), "{e}");
    let e = refused(&program(
        r#"ensure answer.words >= 1  ensure judge by haiku cascade "x""#,
    ));
    assert!(e.contains("cascade") && e.contains("list of judges"), "{e}");
    parse(&program(
        r#"ensure answer.words >= 1  ensure judge by [haiku, sonnet] cascade "x""#,
    ));
}

const CASCADE: &str = r#"ensure answer.words >= 1  ensure judge by [haiku, sonnet] cascade "it says when" else "say when""#;

#[test]
fn a_cascade_stops_at_the_cheap_judge_when_it_says_yes_and_is_sure() {
    let p = parse(&program(CASCADE));
    let host = Mock::default()
        .says("haiku", &[(true, "", Some(true))])
        .says("sonnet", &[(false, "never asked", None)]);
    let j = journal("c-sure");
    assert!(matches!(run(&p, host.clone(), &j), Outcome::Done(_)));
    assert_eq!(host.judged_by(), ["haiku"]);
    assert!(
        host.judged.lock().unwrap()[0].3,
        "the cheap judge is asked whether it is sure"
    );
    let ev = events(&j);
    let vote = &of_kind(&ev, "judge.voted")[0]["data"];
    assert_eq!(vote["cascade"], true);
    assert_eq!(vote["decided_by"], "haiku");
    assert_eq!(vote["passed"], true);
    assert_eq!(vote["skipped"], json!(["sonnet"]));
    let turn = ev.iter().find(|e| e["data"]["judge"] == true).unwrap();
    assert_eq!(turn["data"]["sure"], true);
}

#[test]
fn a_cascade_asks_the_next_when_the_first_says_no_or_is_unsure_and_the_last_decides() {
    let p = parse(&program(CASCADE));
    // Unsure of a yes: the next judge decides, and it says no.
    let host = Mock::default()
        .says("haiku", &[(true, "", Some(false))])
        .says(
            "sonnet",
            &[(false, "it never says when", Some(true)), (true, "", None)],
        )
        .writes(&["a first reply", "a second reply"]);
    let j = journal("c-unsure");
    assert!(matches!(run(&p, host.clone(), &j), Outcome::Done(_)));
    // Attempt one: haiku (unsure yes) then sonnet (no). Attempt two: a new
    // result, both asked again: haiku still unsure, sonnet yes.
    assert_eq!(host.judged_by(), ["haiku", "sonnet", "haiku", "sonnet"]);
    // Only the last judge is asked nothing about how sure it is.
    let asked: Vec<bool> = host.judged.lock().unwrap().iter().map(|j| j.3).collect();
    assert_eq!(asked, [true, false, true, false]);
    let ev = events(&j);
    let votes = of_kind(&ev, "judge.voted");
    assert_eq!(votes.len(), 2);
    assert_eq!(votes[0]["data"]["passed"], false);
    assert_eq!(votes[0]["data"]["votes"][0]["sure"], false);
    assert_eq!(votes[0]["data"]["votes"][0]["escalated"], true);
    assert_eq!(votes[0]["data"]["decided_by"], "sonnet");
    // The writer is told the last judge's reason, not the first's.
    let failed = of_kind(&ev, "task.attempt_failed");
    assert!(failed[0]["data"]["reason"]
        .as_str()
        .unwrap()
        .contains("sonnet: it never says when"));
    assert_eq!(votes[1]["data"]["passed"], true);

    // A no from the cheap judge goes up too; a yes from the last stands even
    // when it is not sure.
    let host = Mock::default()
        .says("haiku", &[(false, "too vague", Some(true))])
        .says("sonnet", &[(true, "", Some(false))]);
    let j = journal("c-no");
    assert!(matches!(run(&p, host.clone(), &j), Outcome::Done(_)));
    assert_eq!(host.judged_by(), ["haiku", "sonnet"]);
    let ev = events(&j);
    assert_eq!(of_kind(&ev, "judge.voted")[0]["data"]["passed"], true);
    assert_eq!(
        of_kind(&ev, "judge.voted")[0]["data"]["decided_by"],
        "sonnet"
    );
}

#[test]
fn a_cascade_replays_from_its_journal_with_no_judge_asked() {
    let p = parse(&program(CASCADE));
    let host = Mock::default()
        .says("haiku", &[(false, "vague", Some(true))])
        .says("sonnet", &[(true, "", None)]);
    let j = journal("c-replay");
    assert!(matches!(run(&p, host.clone(), &j), Outcome::Done(_)));
    let asked = host.judged.lock().unwrap().len();
    assert!(matches!(run(&p, host.clone(), &j), Outcome::Done(_)));
    assert_eq!(host.judged.lock().unwrap().len(), asked);
    let a = p.audit(&j).unwrap();
    assert!(a.problems.is_empty(), "{:?}", a.problems);
}

// ============================================================== sampling

#[test]
fn a_sample_is_refused_where_it_does_not_make_sense() {
    for bad in [
        "sample 0%",
        "sample 100%",
        "sample every 1",
        "sample",
        "sample 10",
        "sample every",
    ] {
        let e = refused(&program(&format!(
            r#"ensure answer.words >= 1  ensure judge by expert "x" {bad}"#
        )));
        assert!(e.contains("sample"), "{bad}: {e}");
    }
    let e = refused(&program(
        r#"ensure answer.words >= 1  ensure judge "x" sample 10%"#,
    ));
    assert!(e.contains("named"), "{e}");
    parse(&program(
        r#"ensure answer.words >= 1  ensure judge by expert "x" sample 10% after 5 back 7"#,
    ));
    parse(&program(
        r#"ensure answer.words >= 1  ensure judge by [haiku, sonnet] cascade "x" sample every 5"#,
    ));
}

const SAMPLED: &str = r#"ensure answer.words >= 1  ensure judge by expert "it is fine" sample every 4 after 3 back 5"#;

/// One run on a shared board: whether the judge was asked, and the board's
/// figures of the step.
fn once(p: &Program, board: &Shared, host: Mock, name: &str) -> (usize, Vec<Value>) {
    let j = journal(name);
    assert!(matches!(
        run_on(p, host.clone(), &j, board),
        Outcome::Done(_)
    ));
    (host.judged.lock().unwrap().len(), events(&j))
}

#[test]
fn a_step_is_judged_in_full_until_it_has_a_record_and_then_one_run_in_four() {
    let p = parse(&program(SAMPLED));
    let board = Shared::default();
    let yes = || Mock::default().says("expert", &[(true, "", None)]);
    // Three judged runs in a row: the record.
    let mut judged = vec![];
    for i in 0..3 {
        judged.push(once(&p, &board, yes(), &format!("s-a{i}")).0);
    }
    assert_eq!(judged, [1, 1, 1]);
    // Then: three runs are passed over, the fourth is judged.
    let mut seen = vec![];
    for i in 0..8 {
        let (n, ev) = once(&p, &board, yes(), &format!("s-b{i}"));
        seen.push(n);
        let d = &of_kind(&ev, "judge.sampled")[0]["data"];
        assert_eq!(d["decision"], if n == 1 { "judged" } else { "skipped" });
        if n == 0 {
            // A run that was not judged says so on its check.
            assert_eq!(
                of_kind(&ev, "ensure.passed").last().unwrap()["data"]["sampled"],
                "skipped"
            );
        }
    }
    assert_eq!(seen, [0, 0, 0, 1, 0, 0, 0, 1]);
}

#[test]
fn a_no_puts_the_next_runs_back_under_a_judge_for_a_window() {
    let p = parse(&program(SAMPLED));
    let board = Shared::default();
    for i in 0..3 {
        once(
            &p,
            &board,
            Mock::default().says("expert", &[(true, "", None)]),
            &format!("w-a{i}"),
        );
    }
    // Three passed over; the fourth is judged and refused (the writer then
    // hands in another, which is judged too: the window is open).
    for i in 0..3 {
        assert_eq!(
            once(
                &p,
                &board,
                Mock::default().says("expert", &[(true, "", None)]),
                &format!("w-b{i}")
            )
            .0,
            0
        );
    }
    let host = Mock::default().says("expert", &[(false, "too bold", None), (true, "", None)]);
    let (n, _) = once(&p, &board, host, "w-no");
    assert_eq!(n, 2);
    // Back at every run for `back 5` runs, whatever the share says; the
    // runs judged in full build the record again, so that sampling goes on
    // after them.
    let mut after = vec![];
    for i in 0..7 {
        after.push(
            once(
                &p,
                &board,
                Mock::default().says("expert", &[(true, "", None)]),
                &format!("w-c{i}"),
            )
            .0,
        );
    }
    assert_eq!(after, [1, 1, 1, 1, 1, 0, 0]);
}

#[test]
fn a_run_decides_once_and_a_replay_does_not_decide_again() {
    let p = parse(&program(SAMPLED));
    let board = Shared::default();
    for i in 0..3 {
        once(
            &p,
            &board,
            Mock::default().says("expert", &[(true, "", None)]),
            &format!("r-a{i}"),
        );
    }
    let j = journal("r-b");
    let host = Mock::default().says("expert", &[(true, "", None)]);
    assert!(matches!(
        run_on(&p, host.clone(), &j, &board),
        Outcome::Done(_)
    ));
    let before = board.read().unwrap();
    let events_before = events(&j).len();
    // The same run played again: no event, no figure moved, no model.
    assert!(matches!(
        run_on(&p, host.clone(), &j, &board),
        Outcome::Done(_)
    ));
    assert_eq!(board.read().unwrap(), before);
    assert_eq!(events(&j).len(), events_before);
    assert_eq!(of_kind(&events(&j), "judge.sampled").len(), 1);
    let a = p.audit(&j).unwrap();
    assert!(a.problems.is_empty(), "{:?}", a.problems);
    // The record is on the board, under a name no program can post.
    assert!(
        before.keys().any(|k| k.starts_with("$judge:")),
        "{before:?}"
    );
}

#[test]
fn a_share_of_runs_is_told_by_the_run_and_comes_near_the_share() {
    let src = program(
        r#"ensure answer.words >= 1  ensure judge by expert "it is fine" sample 25% after 1"#,
    );
    let p = parse(&src);
    let board = Shared::default();
    let mut judged = 0;
    let runs = 200;
    for i in 0..runs {
        judged += once(
            &p,
            &board,
            Mock::default().says("expert", &[(true, "", None)]),
            &format!("p{i}"),
        )
        .0;
    }
    // One judged run is the record; then a quarter, by the runs' own ids.
    assert!(
        judged > runs / 10 && judged < runs / 2,
        "{judged} of {runs}"
    );
}

#[test]
fn a_changed_task_has_no_record() {
    let p = parse(&program(SAMPLED));
    let board = Shared::default();
    for i in 0..3 {
        once(
            &p,
            &board,
            Mock::default().says("expert", &[(true, "", None)]),
            &format!("c-a{i}"),
        );
    }
    assert_eq!(
        once(
            &p,
            &board,
            Mock::default().says("expert", &[(true, "", None)]),
            "c-b"
        )
        .0,
        0
    );
    // The goal is not the same: a task nobody has judged yet.
    let changed =
        parse(&program(SAMPLED).replace("return task \"Reply\"", "return task \"Reply, kindly\""));
    assert_eq!(
        once(
            &changed,
            &board,
            Mock::default().says("expert", &[(true, "", None)]),
            "c-c"
        )
        .0,
        1
    );
}

// ================================================================== media

fn png(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-more-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend_from_slice(&[0, 0, 0, 13, b'I', b'H', b'D', b'R', 1, 2, 3, 4]);
    std::fs::write(&path, bytes).unwrap();
    path.to_string_lossy().into()
}

#[test]
fn media_for_a_judge_is_refused_where_it_cannot_be_sent() {
    // A provider that has no way to send a picture.
    let e = refused(&program(
        r#"ensure answer.words >= 1  ensure judge by expert "x" with [frame]"#,
    ));
    assert!(
        e.contains("expert") && e.contains("cannot be sent pictures"),
        "{e}"
    );
    let e = refused(&program(
        r#"ensure answer.words >= 1  ensure judge "x" with [frame]"#,
    ));
    assert!(e.contains("named"), "{e}");
    // A policy that masks what a model reads cannot mask a picture.
    let src = format!(
        "{}\npolicy for eyes {{ mask emails before model }}\n",
        program(r#"ensure answer.words >= 1  ensure judge by eyes "x" with [frame]"#)
    );
    let e = refused(&src);
    assert!(e.contains("eyes") && e.contains("picture"), "{e}");
    // An unknown name.
    let e = refused(&program(
        r#"ensure answer.words >= 1  ensure judge by eyes "x" with [framee]"#,
    ));
    assert!(e.contains("framee"), "{e}");
    // Both vision-capable providers are accepted.
    parse(&program(
        r#"ensure answer.words >= 1  ensure judge by eyes "x" with [frame]"#,
    ));
    parse(&program(
        r#"ensure answer.words >= 1  ensure judge by eyes2 "x" with [frame, words]"#,
    ));
    parse(&program(
        r#"ensure answer.words >= 1  ensure judge by [eyes, eyes2] quorum 1 "x" with [frame]"#,
    ));
}

#[test]
fn a_judge_is_shown_the_pictures_and_the_words_it_is_given() {
    let p = parse(&program(
        r#"ensure answer.words >= 1  ensure judge by eyes "the frame shows a mug" with [frame, words]"#,
    ));
    let frame = png("frame1.png");
    let host = Mock::default().says("eyes", &[(true, "", None)]);
    let j = journal("media");
    let out = Engine::new(&p, host.clone())
        .journal(&j)
        .run(None, &json!({"frame": frame}), &json!({}), "owner")
        .unwrap()
        .outcome;
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    let seen = host.judged.lock().unwrap();
    assert_eq!(seen[0].2, ["frame1.png"]);
    // The words that stand for what is not a picture are part of what it reads.
    assert!(seen[0].1.contains("a spoken line"), "{}", seen[0].1);
    let ev = events(&j);
    let turn = ev.iter().find(|e| e["data"]["judge"] == true).unwrap();
    assert_eq!(turn["data"]["media"], json!(["frame1.png"]));
    // Asked again with the same picture, it is read back; with another, it is asked.
    drop(seen);
    let again = Engine::new(&p, host.clone())
        .journal(&j)
        .run(
            None,
            &json!({"frame": png("frame1.png")}),
            &json!({}),
            "owner",
        )
        .unwrap()
        .outcome;
    assert!(matches!(again, Outcome::Done(_)));
    assert_eq!(host.judged.lock().unwrap().len(), 1);
}

#[test]
fn a_file_that_is_not_a_picture_or_not_there_is_a_no_that_says_so() {
    let p = parse(&program(
        r#"ensure answer.words >= 1  ensure judge by eyes "the frame shows a mug" with [frame]"#,
    ));
    let dir = std::env::temp_dir().join(format!("leash-more-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let text = dir.join("not-a-picture.png");
    std::fs::write(&text, "just words").unwrap();
    let host = Mock::default().says("eyes", &[(true, "", None)]);
    let j = journal("media-bad");
    let out = Engine::new(&p, host.clone())
        .journal(&j)
        .run(
            None,
            &json!({"frame": text.to_string_lossy()}),
            &json!({}),
            "owner",
        )
        .unwrap()
        .outcome;
    assert!(!matches!(out, Outcome::Done(_)), "{out:?}");
    assert!(host.judged.lock().unwrap().is_empty());
    let ev = events(&j);
    let failed = of_kind(&ev, "task.attempt_failed");
    assert!(
        failed[0]["data"]["reason"]
            .as_str()
            .unwrap()
            .contains("not a picture"),
        "{failed:?}"
    );
}

#[test]
fn a_task_is_shown_the_pictures_it_reads() {
    let src = format!(
        r#"{AGENTS}
workflow main(shot: Image, more: List<Image>, note: Text = "a line") -> Text {{
  agent: eyes
  on fail {{ retry 1  notify owner "x"  abort }}
  task look -> answer: Text {{
    reads: [shot, more, note]
    goal: "Say what the pictures show"
    ensure answer.words >= 1
  }}
  return answer
}}
"#
    );
    let p = parse(&src);
    let (a, b, c) = (png("task-a.png"), png("task-b.png"), png("task-c.png"));
    let host = Mock::default();
    let j = journal("task-media");
    let out = Engine::new(&p, host.clone())
        .journal(&j)
        .run(
            None,
            &json!({"shot": a, "more": [b, c]}),
            &json!({}),
            "owner",
        )
        .unwrap()
        .outcome;
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    let sent = host.task_media.lock().unwrap().clone();
    // The model that can see is sent each picture its task reads, a list's
    // in order; a text is not a picture.
    assert_eq!(
        sent[0],
        (
            "eyes".to_string(),
            vec![
                "task-a.png".to_string(),
                "task-b.png".into(),
                "task-c.png".into()
            ]
        )
    );
    // Its journal line names them.
    let turn = events(&j)
        .into_iter()
        .find(|e| e["kind"] == "agent.turn")
        .unwrap();
    assert_eq!(
        turn["data"]["media"],
        json!(["task-a.png", "task-b.png", "task-c.png"])
    );
    // A model that cannot be sent pictures reads the path alone.
    let blind = parse(&src.replace("agent: eyes", "agent: writer"));
    let host2 = Mock::default();
    let out = Engine::new(&blind, host2.clone())
        .run(
            None,
            &json!({"shot": png("task-a.png"), "more": []}),
            &json!({}),
            "owner",
        )
        .unwrap()
        .outcome;
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(
        host2.task_media.lock().unwrap()[0],
        ("writer".to_string(), vec![])
    );
}

#[test]
fn a_recording_is_not_shown_to_a_judge() {
    let p = parse(&program(
        r#"ensure answer.words >= 1  ensure judge by eyes "x" with [frame]"#,
    ));
    let out = Engine::new(&p, Mock::default().says("eyes", &[(true, "", None)]))
        .journal(&journal("audio"))
        .run(None, &json!({"frame": "memo.wav"}), &json!({}), "owner")
        .unwrap()
        .outcome;
    assert!(!matches!(out, Outcome::Done(_)));
}

// ---- what the providers are sent

/// A server that answers each request from `answer` and keeps the bodies.
fn model_server(
    answer: impl Fn(&Value) -> Value + Send + 'static,
) -> (String, Arc<Mutex<Vec<Value>>>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen = Arc::new(Mutex::new(vec![]));
    let sink = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let reply = answer(&body).to_string();
            sink.lock().unwrap().push(body);
            let mut out = &stream;
            write!(
                out,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            )
            .unwrap();
        }
    });
    (url, seen)
}

fn live_program(anthropic: &str, openai: &str, judge: &str) -> String {
    format!(
        r#"use roles {{ owner }}
agent writer {{ provider: anthropic model: "writer-model" url: "{anthropic}" }}
agent eyes   {{ provider: anthropic model: "vision-model" url: "{anthropic}" }}
agent eyes2  {{ provider: openai model: "vision-model" url: "{openai}" }}
workflow main(frame: Image, shot: Url = "https://example.com/shot.jpg") -> Text {{
  agent: writer
  on fail {{ retry 0  notify owner "x"  abort }}
  return task "Reply" {{
    ensure answer.words >= 1
    ensure judge by {judge} "the frame shows a mug" with [frame, shot]
  }}
}}
"#
    )
}

#[test]
fn the_anthropic_and_openai_providers_are_sent_the_pictures() {
    let frame = png("live.png");
    // Anthropic: the writer hands in through `submit`, the judge through `verdict`.
    let (a_url, a_seen) = model_server(|body| {
        let tools = body["tools"].to_string();
        let (name, input) = if tools.contains("\"verdict\"") {
            ("verdict", json!({"pass": true}))
        } else {
            ("submit", json!({"answer": "a fine line"}))
        };
        json!({"content": [{"type": "tool_use", "id": "c1", "name": name, "input": input}],
            "stop_reason": "tool_use", "usage": {"input_tokens": 9, "output_tokens": 4}})
    });
    let (o_url, o_seen) = model_server(|_| {
        json!({"choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [
            {"id": "c1", "type": "function", "function": {"name": "verdict", "arguments": "{\"pass\": true}"}}]},
            "finish_reason": "tool_calls"}], "usage": {"prompt_tokens": 9, "completion_tokens": 4}})
    });
    for judge in ["eyes", "eyes2"] {
        let p = parse(&live_program(&a_url, &o_url, judge));
        let r = Engine::live(&p)
            .run(None, &json!({"frame": frame}), &json!({}), "owner")
            .unwrap();
        assert!(
            matches!(r.outcome, Outcome::Done(_)),
            "{judge}: {:?}",
            r.outcome
        );
    }
    let seen = a_seen.lock().unwrap();
    let judged = seen
        .iter()
        .find(|b| b["tools"].to_string().contains("\"verdict\""))
        .expect("a judge turn");
    let content = judged["messages"][0]["content"].as_array().expect("blocks");
    assert_eq!(content[0]["type"], "image");
    assert_eq!(content[0]["source"]["type"], "base64");
    assert_eq!(content[0]["source"]["media_type"], "image/png");
    assert!(content[0]["source"]["data"]
        .as_str()
        .unwrap()
        .starts_with("iVBORw0KGgo"));
    assert_eq!(content[1]["type"], "image");
    assert_eq!(
        content[1]["source"],
        json!({"type": "url", "url": "https://example.com/shot.jpg"})
    );
    assert_eq!(content[2]["type"], "text");
    assert!(content[2]["text"]
        .as_str()
        .unwrap()
        .contains("the frame shows a mug"));
    // The writer was sent no picture.
    let writer = seen
        .iter()
        .find(|b| !b["tools"].to_string().contains("\"verdict\""))
        .unwrap();
    assert!(writer["messages"][0]["content"].is_string());
    let o = o_seen.lock().unwrap();
    let content = o[0]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["role"] == "user")
        .unwrap()["content"]
        .as_array()
        .expect("blocks")
        .clone();
    assert_eq!(content[0]["type"], "text");
    assert_eq!(content[1]["type"], "image_url");
    assert!(content[1]["image_url"]["url"]
        .as_str()
        .unwrap()
        .starts_with("data:image/png;base64,iVBOR"));
    assert_eq!(
        content[2]["image_url"]["url"],
        "https://example.com/shot.jpg"
    );
}

#[test]
fn a_cascade_is_asked_whether_it_is_sure_through_the_verdict_tool() {
    let (a_url, a_seen) = model_server(|body| {
        let tools = body["tools"].to_string();
        let (name, input) = if tools.contains("\"verdict\"") {
            ("verdict", json!({"pass": true, "sure": false}))
        } else {
            ("submit", json!({"answer": "a fine line"}))
        };
        json!({"content": [{"type": "tool_use", "id": "c1", "name": name, "input": input}],
            "stop_reason": "tool_use", "usage": {"input_tokens": 9, "output_tokens": 4}})
    });
    let src = format!(
        r#"use roles {{ owner }}
agent writer {{ provider: anthropic model: "writer-model" url: "{a_url}" }}
agent cheap  {{ provider: anthropic model: "cheap-model" url: "{a_url}" }}
agent dear   {{ provider: anthropic model: "dear-model" url: "{a_url}" }}
workflow main() -> Text {{
  agent: writer
  on fail {{ retry 0  notify owner "x"  abort }}
  return task "Reply" {{
    ensure answer.words >= 1
    ensure judge by [cheap, dear] cascade "it is fine"
  }}
}}
"#
    );
    let p = parse(&src);
    let j = journal("live-sure");
    let r = Engine::live(&p)
        .journal(&j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(r.outcome, Outcome::Done(_)), "{:?}", r.outcome);
    let seen = a_seen.lock().unwrap();
    let verdicts: Vec<&Value> = seen
        .iter()
        .filter(|b| b["tools"].to_string().contains("\"verdict\""))
        .collect();
    // Both asked: the cheap judge was not sure. Only the first was asked
    // about it.
    assert_eq!(verdicts.len(), 2);
    assert!(verdicts[0]["tools"].to_string().contains("\"sure\""));
    assert!(!verdicts[1]["tools"].to_string().contains("\"sure\""));
    let ev = events(&j);
    let vote = &of_kind(&ev, "judge.voted")[0]["data"];
    assert_eq!(vote["votes"][0]["sure"], false);
    assert_eq!(vote["decided_by"], "dear");
}

/// What the judge's own `system` says reaches its model, masked as the
/// question is, and what a check's `with` names is shown for every criterion
/// of a rubric.
#[test]
fn a_judge_hears_its_own_words_and_is_shown_what_with_names() {
    let (url, seen) = model_server(|body| {
        let tools = body["tools"].to_string();
        let (name, input) = if tools.contains("\"verdict\"") {
            ("verdict", json!({"pass": true}))
        } else {
            ("submit", json!({"out": "It left on Monday."}))
        };
        json!({"content": [{"type": "tool_use", "id": "c1", "name": name, "input": input}],
            "stop_reason": "tool_use", "usage": {"input_tokens": 9, "output_tokens": 4}})
    });
    let program = |check: &str| {
        format!(
            r#"use roles {{ owner }}
agent writer {{ provider: anthropic model: "w" url: "{url}" system: "You write for the shop." }}
agent critic(of: Text) {{
  provider: anthropic model: "c" url: "{url}"
  system: "You read replies as {{of}} would."
}}
policy for critic {{ mask emails before model }}
rubric true_to_it {{ "every claim is in the evidence"  should "it is short" }}
workflow main(evidence: Text = "The parcel left on Monday.") -> Text {{
  agent: writer
  on fail {{ retry 0  notify owner "x"  abort }}
  task reply -> out: Text {{
    goal: "Answer the customer."
    ensure out.words >= 1
    {check}
  }}
  return out
}}
"#
        )
    };
    let judged = |check: &str| -> Vec<Value> {
        seen.lock().unwrap().clear();
        let p = parse(&program(check));
        let r = Engine::live(&p)
            .run(None, &json!({}), &json!({}), "owner")
            .unwrap();
        assert!(matches!(r.outcome, Outcome::Done(_)), "{:?}", r.outcome);
        let seen = seen.lock().unwrap().clone();
        let judges = seen.into_iter();
        judges
            .filter(|b| b["tools"].to_string().contains("\"verdict\""))
            .collect()
    };
    let one =
        judged(r#"ensure judge by critic(of: "ana@example.com") "it is true" with [evidence]"#);
    assert_eq!(one.len(), 1);
    let (told, asked) = (one[0]["system"].to_string(), one[0]["messages"].to_string());
    assert!(told.contains("You read replies as "), "{told}");
    assert!(!told.contains("ana@example.com"), "{told}");
    assert!(told.contains("against one criterion"), "{told}");
    assert!(asked.contains("The parcel left on Monday."), "{asked}");
    // Each criterion of a rubric, with the same words in view.
    let each =
        judged(r#"ensure judge by critic(of: "a customer") rubric true_to_it with [evidence]"#);
    assert_eq!(each.len(), 2);
    for b in &each {
        assert!(b["system"].to_string().contains("as a customer would"));
        let asked = b["messages"].to_string();
        assert!(asked.contains("The parcel left on Monday."), "{asked}");
    }
    // The agent that wrote it judges: it is who it was.
    let own = judged(r#"ensure judge "it is true""#);
    assert!(own[0]["system"]
        .to_string()
        .contains("You write for the shop."));
}

/// One that is sent no pictures can be shown words; a picture among them is
/// refused, at the check where the program says it is one.
#[test]
fn a_judge_that_sees_no_pictures_is_shown_words() {
    let of = |shown: &str| {
        program(&format!(
            r#"ensure answer.words >= 1  ensure judge by expert "x" with [{shown}]"#
        ))
    };
    parse(&of("words"));
    parse(&of(r#""what the page says: {words}""#));
    for shown in ["frame", "words, frame", r#""logo.png""#] {
        let e = refused(&of(shown));
        assert!(e.contains("cannot be sent pictures"), "{shown}: {e}");
    }
}

#[test]
fn the_example_passes_its_own_tests() {
    let program =
        Program::load("examples/judge-more").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = program.test();
    assert_eq!(reports.len(), 9);
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

/// What each judge says, verdict, reason and whether it is sure, in turn.
type Verdicts = Arc<Mutex<HashMap<String, Vec<(bool, String, Option<bool>)>>>>;

#[allow(dead_code)]
fn unused(_: Attachment) {}
