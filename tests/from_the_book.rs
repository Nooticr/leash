//! What people who had only the book to go by ran into, held: each program
//! here was written that way, and did something else than its page says.

use leash::board::FileBoard;
use leash::host::{open_spec, Call, Host, Stopper, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::keep::Op;
use leash::memory::Mop;
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

type Did = Arc<dyn Fn(usize) + Send + Sync>;

/// A model that asks for these calls, a turn each, and tools that answer
/// "ok" and are written down.
#[derive(Clone, Default)]
struct Desk {
    turns: Vec<Vec<(&'static str, Value)>>,
    turn: Arc<Mutex<usize>>,
    called: Arc<Mutex<Vec<String>>>,
    /// Done as the nth call (from 1) is under way.
    during: Option<Did>,
    /// Done as the model is asked the nth time.
    thinking: Option<Did>,
}

impl Host for Desk {
    fn turn(&mut self, _: &TurnRequest) -> Result<Turn, String> {
        let nth = {
            let mut n = self.turn.lock().unwrap();
            *n += 1;
            *n
        };
        if let Some(f) = &self.thinking {
            f(nth);
        }
        let calls = self.turns.get(nth - 1).ok_or("no turn is left")?;
        let calls = calls.iter().enumerate().map(|(i, (name, args))| ToolCall {
            id: format!("{nth}-{i}"),
            name: name.to_string(),
            args: args.clone(),
        });
        Ok(Turn {
            calls: calls.collect(),
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, full: &str, args: &Value) -> Result<Value, String> {
        let nth = {
            let mut all = self.called.lock().unwrap();
            all.push(format!("{full} {args}"));
            all.len()
        };
        if let Some(f) = &self.during {
            f(nth);
        }
        Ok(json!("ok"))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

struct Place {
    dir: PathBuf,
    program: Program,
}

impl Place {
    fn new(name: &str, src: &str) -> Place {
        let dir = std::env::temp_dir().join(format!("leash-book-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Place {
            dir,
            program: Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n"))),
        }
    }
    fn journal(&self) -> String {
        self.dir.join("run.jsonl").to_string_lossy().into()
    }
    fn board(&self) -> FileBoard {
        FileBoard(self.dir.join("board.json"))
    }
    fn engine(&self, desk: &Desk) -> Engine<'_> {
        Engine::new(&self.program, desk.clone())
            .journal(&self.journal())
            .board(self.board())
    }
    fn go(&self, engine: Engine<'_>, inputs: Value) -> Outcome {
        engine
            .run(None, &inputs, &json!({}), "owner")
            .unwrap()
            .outcome
    }
    fn memory(&self, op: Mop) -> Value {
        leash::board::kept(&self.board(), "", &Op::Memory(op), 0).unwrap()
    }
    fn put(&self, memory: &str, value: Value, expect: u64) {
        self.memory(Mop::Put {
            was: false,
            memory: memory.into(),
            key: "ana".into(),
            value,
            expect,
            run: "another".into(),
        });
    }
    fn held(&self, memory: &str) -> Value {
        self.memory(Mop::Get {
            memory: memory.into(),
            key: "ana".into(),
        })
    }
    fn kinds(&self, kind: &str) -> usize {
        std::fs::read_to_string(self.journal())
            .unwrap()
            .lines()
            .filter(|l| serde_json::from_str::<Value>(l).unwrap()["kind"] == kind)
            .count()
    }
}

fn accepted(src: &str) {
    if let Err(e) = Program::parse(src) {
        panic!("{}\n{src}", e.join("\n"));
    }
}

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "{said}\nnot: {why}");
}

const ORDERS: &str = r#"
use roles { owner }
agent support { provider: http  url: "http://agent.invalid" }
api desk {
  url: "http://desk.invalid"
  tool cancel_order(id: Int) -> Text  once post "/orders/{id}/cancel" "Cancels an order."
}
policy { approve tool_call desk.cancel_order by owner, refused skip }
main() -> Text {
  agent: support
  task handle -> said: Text {
    goal:  "Cancel orders 7, 8 and 9"
    tools: [cancel_order]
    ensure said != ""
  }
  return said
}
"#;

/// All the calls of one turn are asked about at once, those of a tool that
/// is done `once` too; and one done already is not asked about again.
#[test]
fn a_person_sees_every_call_of_the_turn() {
    let p = Place::new("turn", ORDERS);
    let of = |id: i64| ("cancel_order", json!({"id": id}));
    let desk = Desk {
        turns: vec![
            vec![of(7), of(8)],
            vec![of(8), of(9)],
            vec![("submit", json!({"said": "done"}))],
        ],
        ..Default::default()
    };
    let asked = || -> Vec<(String, i64)> {
        let all = leash::pending(&p.journal()).unwrap();
        all.iter()
            .map(|e| {
                let d = &e["data"];
                (
                    d["id"].as_str().unwrap().to_string(),
                    d["context"]["args"]["id"].as_i64().unwrap(),
                )
            })
            .collect()
    };
    let say = |id: &str, yes: &str| {
        leash::answer(&p.journal(), id, yes, None, "owner").unwrap();
    };
    assert!(matches!(p.go(p.engine(&desk), json!({})), Outcome::Waiting));
    let first = asked();
    assert_eq!(first.iter().map(|q| q.1).collect::<Vec<_>>(), [7, 8]);
    // In any order.
    say(&first[1].0, "approve");
    say(&first[0].0, "reject");
    assert!(matches!(p.go(p.engine(&desk), json!({})), Outcome::Waiting));
    let second = asked();
    assert_eq!(second.iter().map(|q| q.1).collect::<Vec<_>>(), [9]);
    say(&second[0].0, "approve");
    let out = p.go(p.engine(&desk), json!({}));
    assert!(matches!(&out, Outcome::Done(v) if v == "done"), "{out:?}");
    assert_eq!(
        *desk.called.lock().unwrap(),
        [
            r#"desk.cancel_order {"id":8}"#,
            r#"desk.cancel_order {"id":9}"#
        ]
    );
}

const MOVES: &str = r#"
use roles { owner }
agent a { provider: http  url: "http://agent.invalid" }
type Kept  { user: Text, facts: List<Text> untrusted }
type Inbox { user: Text, notes: List<Text> untrusted }
memory known: Kept by user
memory inbox: Inbox by user
main(user: Text = "ana") -> Text {
  agent: a
  on fail { retry 0 then notify owner "x" then abort }
  task consolidate -> said: Text {
    goal: "{known.facts} {inbox.notes}"
    reads: [known(user), inbox(user)]
    remembers: known(user) { facts: known.facts + inbox.notes }
    remembers: inbox(user) { notes: [] }
    ensure said != ""
  }
  return said
}
"#;

/// Two memories written by one task are written both, or neither: one that
/// another run wrote meanwhile keeps the other from being written too.
#[test]
fn what_a_task_remembers_is_kept_whole_or_not_at_all() {
    let notes = |all: &[&str]| json!({"user": "ana", "notes": all});
    let turns = vec![vec![("submit", json!({"said": "ok"}))]];
    // Nobody in the way.
    let p = Place::new("memories", MOVES);
    p.put("inbox", notes(&["first"]), 0);
    let desk = Desk {
        turns: turns.clone(),
        ..Default::default()
    };
    let out = p.go(p.engine(&desk), json!({}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(p.held("known")["value"]["facts"], json!(["first"]));
    assert_eq!(p.held("inbox")["value"]["notes"], json!([]));
    assert_eq!(p.kinds("memory.written"), 2);
    // Killed between the two lines: the second is written down, and nothing
    // is written to the store again.
    let whole = std::fs::read_to_string(p.journal()).unwrap();
    let at = whole.find("\"memory.written\"").unwrap();
    let end = at + whole[at..].find('\n').unwrap() + 1;
    std::fs::write(p.journal(), &whole[..end]).unwrap();
    let out = p.go(p.engine(&Desk::default()), json!({}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(p.kinds("memory.written"), 2);
    assert_eq!(p.held("known")["version"], 1);
    assert_eq!(p.held("inbox")["version"], 2);

    // Another run writes the second of them while the model thinks.
    let p = Arc::new(Place::new("memories-late", MOVES));
    p.put("inbox", notes(&["first"]), 0);
    let q = p.clone();
    let desk = Desk {
        turns,
        thinking: Some(Arc::new(move |_| {
            q.put(
                "inbox",
                json!({"user": "ana", "notes": ["first", "second"]}),
                1,
            )
        })),
        ..Default::default()
    };
    match p.go(p.engine(&desk), json!({})) {
        Outcome::Failed(why) => assert!(
            why.contains("wrote `inbox` for `ana`") && why.contains("Nothing was written"),
            "{why}"
        ),
        other => panic!("{other:?}"),
    }
    assert_eq!(p.held("known")["version"], 0);
    assert_eq!(
        p.held("inbox")["value"]["notes"],
        json!(["first", "second"])
    );
    assert_eq!(p.kinds("memory.written"), 0);
}

const MAKES: &str = r#"
use roles { owner }
api b {
  url: "http://b.invalid"
  tool make(id: Text) -> Text  once post "/make/{id}" "Makes."
  tool unmake(id: Text) -> Text  once delete "/make/{id}" "Unmakes."
}
main() -> Text {
  call make(id: "one") -> m1: Text
  undo { call unmake(id: "one") -> u1: Text }
  call make(id: "two") -> m2: Text
  undo { call unmake(id: "two") -> u2: Text }
  return "made"
}
"#;

/// Told to stop while its last step is under way, a run stops as it would
/// have before any other: it is not done, and puts right what it did.
#[test]
fn a_run_is_stopped_during_its_last_step() {
    let p = Place::new("last", MAKES);
    let stop = Stopper::new();
    let word = stop.clone();
    let desk = Desk {
        during: Some(Arc::new(move |nth| {
            if nth == 2 {
                word.stop("owner", "changed my mind");
            }
        })),
        ..Default::default()
    };
    let out = p.go(p.engine(&desk).stopper(&stop), json!({}));
    assert!(matches!(out, Outcome::Cancelled(_)), "{out:?}");
    let called = desk.called.lock().unwrap().clone();
    let names: Vec<&str> = called.iter().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            r#"b.make {"id":"one"}"#,
            r#"b.make {"id":"two"}"#,
            r#"b.unmake {"id":"two"}"#,
            r#"b.unmake {"id":"one"}"#
        ]
    );
    assert_eq!((p.kinds("run.cancelled"), p.kinds("run.done")), (1, 0));
}

/// Whichever branch is written first.
#[test]
fn a_value_that_may_be_none_in_one_branch_may_be_in_both() {
    let of = |cond: &str, one: &str, two: &str, out: &str| {
        format!(
            "use roles {{ owner }}\nworkflow a(x: Text? = none, y: Text? = none, n: Int = 1) -> {out} {{\n  z = if {cond} {{ yield {one} }} else {{ yield {two} }}\n  return z\n}}\n"
        )
    };
    accepted(&of("x != none", "x", "y", "Text?"));
    accepted(&of("x == none", "y", "x", "Text?"));
    accepted(&of("n > 1", "n", "2.5", "Number"));
    accepted(&of("n > 1", "2.5", "n", "Number"));
    refused(&of("x != none", "x", "y", "Text"), "Text?");
    refused(&of("x == none", "y", "x", "Text"), "Text?");
    refused(&of("x != none", "x", "n", "Text"), "yields a Text");
}

#[test]
fn an_address_is_one() {
    let of = |url: &str| {
        format!(
            "use roles {{ owner }}\napi hooks {{ url: {url}  tool tell(to: Url, text: Text) -> Text once post \"/done\" \"Tells it.\" }}\nmain(to: Url) -> Text {{ call tell(to: to, text: \"x\") -> ok: Text  return ok }}\n"
        )
    };
    accepted(&of("\"https://hooks.example/v1\""));
    accepted(&of("HOOKS_URL"));
    refused(&of("\"{to}\""), "say at which hosts it may be");
    refused(&of("\"not an address\""), "is neither");
}
