//! What `leash run` shows in a terminal: the whole plan as a tree, from the
//! first instant, kept up to date from the run's events.

use leash::view::{render, show, Key, View};
use leash::Program;
use serde_json::{json, Value};

const SRC: &str = r#"
use roles { owner }
agent researcher { provider: openai  url: "http://127.0.0.1:1/v1"  model: "m" }
agent writer     { provider: openai  url: "http://127.0.0.1:1/v1"  model: "m" }

workflow outreach(n: Int = 3) -> List<Text> {
  label: "LinkedIn outreach"
  agent: researcher
  budget { credits: 200, time: 30m }

  task find -> leads: List<Text> {
    label: "Find the people"
    goal:  "Find {n} people"
    ensure leads.len >= n
  }

  workflow prepare -> notes: List<Text> {
    label: "Prepare the contacts"
    notes = for lead in leads parallel 2 {
      workflow one_contact -> note: Text {
        task research -> fact: Text { goal: "A fact about {lead}" ensure fact.exists }
        task write -> note: Text {
          by: writer
          goal: "A note for {lead} on {fact}"
          ensure note.words <= 30 else "at most thirty words"
        }
        return note
      }
      yield note
    }
    ensure notes.len >= n
  }

  ask owner -> ok: Approval {
    label: "Approve the contacts before sending"
    show:  notes
  }
  return notes
}
"#;

fn view() -> View {
    let p = Program::parse(SRC).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let wf = p.workflow(Some("outreach")).unwrap().clone();
    View::new(&p.file, &wf)
}

fn ev(addr: &str, kind: &str, data: Value) -> Value {
    json!({"ts": 1_000, "addr": addr, "kind": kind, "data": data})
}

fn shown(v: &View) -> String {
    render(v, 120, false)
}

#[test]
fn the_whole_plan_is_there_before_anything_is_played() {
    let text = shown(&view());
    for step in [
        "outreach",
        "LinkedIn outreach",
        "credits 0/200",
        "○ find",
        "Find the people",
        "○ prepare",
        "for each lead",
        "○ research",
        "○ write",
        "by writer",
        "○ ask owner",
        "Approve the contacts before sending",
    ] {
        assert!(text.contains(step), "`{step}` is missing from\n{text}");
    }
}

#[test]
fn a_loop_shows_its_items_and_a_refused_try_says_why() {
    let mut v = view();
    for e in [
        ev("1", "run.started", json!({})),
        ev("1", "workflow.started", json!({})),
        ev(
            "1.1",
            "task.started",
            json!({"attempt": 1, "agent": "researcher"}),
        ),
        ev("1.1", "ensure.passed", json!({"ensure": "leads.len >= n"})),
        ev("1.1", "task.done", json!({})),
        ev("1.2", "workflow.started", json!({})),
        ev(
            "1.2",
            "loop.expanded",
            json!({"count": 3, "parallel": 2, "def": def_of_loop()}),
        ),
        ev("1.2.1[0]", "workflow.started", json!({})),
        ev(
            "1.2.1[0].1",
            "task.started",
            json!({"attempt": 1, "agent": "researcher"}),
        ),
        ev("1.2.1[0].1", "task.done", json!({})),
        ev(
            "1.2.1[0].2",
            "task.started",
            json!({"attempt": 1, "agent": "writer"}),
        ),
        ev(
            "1.2.1[0].2",
            "task.attempt_failed",
            json!({"reason": "ensure failed: note.words <= 30 (note.words is 80)"}),
        ),
        ev(
            "1.2.1[0].2",
            "task.started",
            json!({"attempt": 2, "agent": "writer"}),
        ),
        ev("1.2.1[1]", "workflow.started", json!({})),
    ] {
        v.apply(&e);
    }
    let text = shown(&v);
    assert!(text.contains("✓ find"), "{text}");
    assert!(text.contains("1 ensure passed"), "{text}");
    assert!(text.contains("one_contact[0]"), "{text}");
    assert!(
        text.contains("↻ write"),
        "a task tried again is marked so\n{text}"
    );
    assert!(text.contains("try 2"), "{text}");
    assert!(
        text.contains("note.words is 80") && text.contains("asked again"),
        "the refusal is said under the task\n{text}"
    );
    assert!(text.contains("1 more, not begun"), "{text}");
    assert!(text.contains("0 of 3"), "{text}");
}

#[test]
fn a_question_opens_in_the_tree_where_it_was_asked() {
    let mut v = view();
    v.apply(&ev("1", "run.started", json!({})));
    v.apply(&ev(
        "1.3",
        "ask.waiting",
        json!({"id": "1.3", "roles": ["owner"], "message": "Approve the contacts before sending",
               "choices": ["approve", "reject"], "context": {"show": ["Hi Ana", "Hi Tom"]}}),
    ));
    let text = shown(&v);
    assert!(text.contains("⏸ ask owner"), "{text}");
    assert!(
        text.contains("\"Hi Ana\""),
        "what the person is shown is in the box\n{text}"
    );
    assert!(text.contains(" a  approve"), "{text}");
    assert!(text.contains("who may answer: owner"), "{text}");
    assert_eq!(v.waiting().len(), 1);

    v.apply(&ev(
        "1.3",
        "ask.answered",
        json!({"answer": "approve", "by": "owner"}),
    ));
    v.apply(&ev("1.3", "ask.done", json!({})));
    v.apply(&ev("1", "run.done", json!({"output": ["Hi Ana"]})));
    let text = shown(&v);
    assert!(text.contains("✓ outreach  succeeded"), "{text}");
    assert!(text.contains("owner said approve"), "{text}");
    assert!(v.waiting().is_empty());
}

/// The fingerprint of the program's one loop, as `loop.expanded` carries it.
fn def_of_loop() -> u32 {
    let p = Program::parse(SRC).unwrap();
    let mut found = 0;
    fn walk(steps: &[leash::ast::Step], found: &mut u32) {
        for s in steps {
            match s {
                leash::ast::Step::For(f) => *found = f.def,
                leash::ast::Step::Workflow(w) => walk(&w.body.steps, found),
                _ => {}
            }
        }
    }
    walk(
        &p.workflow(Some("outreach")).unwrap().body.steps,
        &mut found,
    );
    found
}

#[test]
fn a_step_is_picked_with_the_arrows_and_opened_with_enter() {
    let mut v = view();
    v.keys = true;
    for e in [
        ev("1", "run.started", json!({})),
        ev("1", "workflow.started", json!({})),
        ev(
            "1.1",
            "task.started",
            json!({"attempt": 1, "agent": "researcher", "model": "m",
                   "system": "You find people.", "goal": "Find 3 people", "tools": ["search_people"]}),
        ),
        ev(
            "1.1",
            "tool.called",
            json!({"tool": "search_people", "args": {"q": "fintech"}}),
        ),
        ev("1.1", "tool.returned", json!({"ok": true})),
        ev(
            "1.1",
            "agent.turn",
            json!({"text": "Three found.", "input_tokens": 900, "output_tokens": 60}),
        ),
        ev(
            "1.1",
            "ensure.failed",
            json!({"ensure": "leads.len >= n", "why": "leads.len is 2"}),
        ),
    ] {
        v.apply(&e);
    }
    let text = show(&mut v, 120);
    assert!(!text.contains("❯"), "nothing is picked at first\n{text}");
    v.key(&Key::Down);
    let text = show(&mut v, 120);
    assert!(text.contains("❯ ├─") && text.contains("find"), "{text}");
    v.key(&Key::Enter);
    let text = show(&mut v, 120);
    for part in [
        "goal   Find 3 people",
        "researcher · m · try 1 · turn 1 · tools: search_people",
        "✗ leads.len >= n  leads.len is 2",
        "✓ search_people({\"q\":\"fintech\"})",
        "said   Three found.",
        "900 tokens in · 60 out",
    ] {
        assert!(text.contains(part), "`{part}` is missing from\n{text}");
    }
    assert!(!text.contains("You find people."), "{text}");
    v.key(&Key::Char('e'));
    let text = show(&mut v, 120);
    assert!(
        text.contains("You find people."),
        "e shows its system prompt\n{text}"
    );
    v.key(&Key::Esc);
    let text = show(&mut v, 120);
    assert!(!text.contains("goal   Find"), "esc closes it\n{text}");
    assert!(text.contains("❯"), "and the step stays picked\n{text}");
}

/// `--stream yes`: the words of a model are shown under the step that writes
/// them, the last of them, and leave with the answer.
#[test]
fn what_a_model_writes_is_shown_under_its_step() {
    let mut v = view();
    v.keys = true;
    v.apply(&ev("1", "run.started", json!({})));
    v.apply(&ev("1", "workflow.started", json!({})));
    let mut begun = ev(
        "1.1",
        "task.started",
        json!({"attempt": 1, "agent": "researcher"}),
    );
    begun["path"] = json!("main/find");
    v.apply(&begun);
    let mut write = |text: &str| {
        v.piece(&leash::host::Piece {
            unrecorded: false,
            path: "main/find".into(),
            task: "find".into(),
            attempt: 1,
            turn: 0,
            kind: "text",
            text: text.into(),
        });
    };
    for n in 0..12 {
        write(&format!("line {n}\n"));
    }
    let shown = |v: &leash::view::View| {
        let lines = v.frame(100, 0, true);
        let lines: Vec<String> = lines.iter().map(|l| l.text(100, false)).collect();
        lines.join("\n")
    };
    let text = shown(&v);
    assert!(
        text.contains("line 11") && text.contains("line 4"),
        "{text}"
    );
    assert!(!text.contains("line 3\n"), "the last lines only\n{text}");
    let mut turn = ev("1.1", "agent.turn", json!({"text": "x"}));
    turn["path"] = json!("main/find");
    v.apply(&turn);
    v.piece(&leash::host::Piece {
        unrecorded: false,
        path: "main/find".into(),
        task: "find".into(),
        attempt: 1,
        turn: 0,
        kind: "text",
        text: "again".into(),
    });
    let text = shown(&v);
    assert!(
        text.contains("again") && !text.contains("line 11"),
        "{text}"
    );
    v.apply(&ev("1.1", "task.done", json!({"output": "x"})));
    let text = shown(&v);
    assert!(!text.contains("again"), "{text}");
}
