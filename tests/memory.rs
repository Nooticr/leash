//! What a program remembers of each subject from one run to the next:
//! `memory`, read as a task begins and written after its checks pass, held to
//! the version it read, erased on request, scrubbed by the retention rules.
//! Played on a real board file with real journals, as the command line does.

use leash::board::FileBoard;
use leash::host::{open_spec, Call, Host, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::keep::Op;
use leash::memory::Mop;
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const PROGRAM: &str = r#"
agent care { provider: http url: "http://agent.invalid" }
use roles { owner }

type Lang = "en" | "de"
type Profile {
  customer_id: Text
  language:    Lang?
  visits:      Int
  tags:        List<Text>
  words:       Text untrusted
}
memory customer: Profile by customer_id {
  keep 30d
  redact emails after 1d
  erase on request
}
memory scratch: Profile by customer_id

type Ticket { customer_id: Text, text: Text untrusted }
type Reply  { text: Text, language: Lang }

workflow handle(ticket: Ticket) -> Text {
  agent: care
  on fail { retry 0 then notify owner "x" then abort }
  task reply -> r: Reply {
    goal: "Answer {ticket.text}. Seen {customer.visits} time(s); language {customer.language}."
    reads:     [customer(ticket.customer_id)]
    remembers: customer(ticket.customer_id) {
      language,
      visits: customer.visits + 1,
      words:  ticket.text
    }
    ensure r.text.words >= 2 else "a sentence"
  }
  return r.text
}

workflow twice(ticket: Ticket) -> Text {
  agent: care
  on fail { retry 0 then notify owner "x" then abort }
  task first -> a: Reply {
    goal: "Answer {ticket.text}"
    reads:     [customer(ticket.customer_id)]
    remembers: customer(ticket.customer_id) { language, visits: customer.visits + 1 }
    ensure a.text.words >= 2
  }
  task second -> b: Reply {
    goal: "Answer again {ticket.text}; seen {customer.visits}"
    reads:     [customer(ticket.customer_id)]
    remembers: customer(ticket.customer_id) { visits: customer.visits + 1 }
    ensure b.text.words >= 2
  }
  return a.text
}
"#;

/// What happens once, on the side, while the run goes on.
type Meanwhile = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;

/// A model that hands in a fixed reply, and notes what it was told.
#[derive(Clone)]
struct Care {
    reply: Value,
    prompts: Arc<Mutex<Vec<String>>>,
    inputs: Arc<Mutex<Vec<Value>>>,
    turns: Arc<Mutex<usize>>,
    /// Played at the model's first turn: somebody else writes meanwhile.
    meanwhile: Meanwhile,
    refuse: bool,
}

impl Care {
    fn new(text: &str) -> Care {
        Care {
            reply: json!({"text": text, "language": "de"}),
            prompts: Default::default(),
            inputs: Default::default(),
            turns: Default::default(),
            meanwhile: Default::default(),
            refuse: false,
        }
    }
}

impl Host for Care {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        if self.refuse {
            panic!("a model was asked, and none should be");
        }
        *self.turns.lock().unwrap() += 1;
        if let Some(leash::host::Msg::User(u)) = req.messages.first() {
            self.prompts.lock().unwrap().push(u.clone());
        }
        self.inputs.lock().unwrap().push(req.inputs.clone());
        if let Some(f) = self.meanwhile.lock().unwrap().take() {
            f();
        }
        Ok(Turn {
            calls: vec![ToolCall {
                id: "c".into(),
                name: "submit".into(),
                args: json!({"r": self.reply, "a": self.reply, "b": self.reply}),
            }],
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, full: &str, _: &Value) -> Result<Value, String> {
        Err(format!("no tool {full}: none should be called"))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

struct Desk {
    dir: std::path::PathBuf,
    program: Program,
    n: std::sync::atomic::AtomicUsize,
}

impl Desk {
    fn new(name: &str) -> Desk {
        Desk::with(name, PROGRAM)
    }
    fn with(name: &str, src: &str) -> Desk {
        let dir = std::env::temp_dir().join(format!("leash-memory-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Desk {
            dir,
            program: Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n"))),
            n: Default::default(),
        }
    }
    fn board(&self) -> FileBoard {
        FileBoard(self.dir.join("board.json"))
    }
    fn journal(&self) -> String {
        let n = self.n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        self.dir
            .join(format!("run{n}.jsonl"))
            .to_string_lossy()
            .to_string()
    }
    fn go(&self, host: &Care, journal: &str, workflow: &str, ticket: Value) -> Outcome {
        Engine::new(&self.program, host.clone())
            .journal(journal)
            .board(self.board())
            .run(
                Some(workflow),
                &json!({"ticket": ticket}),
                &json!({}),
                "owner",
            )
            .unwrap()
            .outcome
    }
    fn held(&self, memory: &str, key: &str) -> Value {
        leash::board::kept(
            &self.board(),
            "",
            &Op::Memory(Mop::Get {
                memory: memory.into(),
                key: key.into(),
            }),
            0,
        )
        .unwrap()
    }
    fn write(&self, memory: &str, key: &str, value: Value) {
        let v = self.held(memory, key)["version"].as_u64().unwrap();
        leash::board::kept(
            &self.board(),
            "",
            &Op::Memory(Mop::Put {
                was: false,
                memory: memory.into(),
                key: key.into(),
                value,
                expect: v,
                run: "another".into(),
            }),
            now(),
        )
        .unwrap();
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

fn ticket(id: &str, text: &str) -> Value {
    json!({"customer_id": id, "text": text})
}

fn done(o: Outcome) -> String {
    match o {
        Outcome::Done(v) => v
            .as_str()
            .map(String::from)
            .unwrap_or_else(|| v.to_string()),
        other => panic!("{other:?}"),
    }
}

fn events(path: &str, kind: &str) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter(|e| e["kind"] == kind)
        .collect()
}

fn refused(src: &str, why: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}",
            errs.join("\n")
        ),
    }
}

// ---------------------------------------------------------------- reading and writing

#[test]
fn a_task_reads_what_the_last_run_remembered_and_writes_after_its_checks() {
    let d = Desk::new("basic");
    let care = Care::new("Ihr Paket kommt morgen.");
    let j1 = d.journal();
    // A subject nobody wrote about reads as the blank of its type.
    assert_eq!(
        done(d.go(&care, &j1, "handle", ticket("c-1", "Wo ist es?"))),
        "Ihr Paket kommt morgen."
    );
    let told = care.prompts.lock().unwrap()[0].clone();
    assert!(told.contains("Seen 0 time(s)"), "{told}");
    assert!(
        told.contains("\"visits\": 0"),
        "what it can read holds the record: {told}"
    );
    let held = d.held("customer", "c-1");
    assert_eq!(held["version"], 1);
    assert_eq!(held["value"]["visits"], 1);
    assert_eq!(held["value"]["language"], "de");
    assert_eq!(held["value"]["customer_id"], "c-1");
    // What was kept of the ticket is the customer's text, in the field that says so.
    assert_eq!(held["value"]["words"], "Wo ist es?");
    // Another customer is another subject.
    assert_eq!(d.held("customer", "c-2")["version"], 0);

    // On the journal: what was read, with its version, and what was written.
    let read = &events(&j1, "memory.read")[0]["data"];
    assert_eq!(
        (read["memory"].as_str(), read["key"].as_str()),
        (Some("customer"), Some("c-1"))
    );
    assert_eq!(read["version"], 0);
    let written = &events(&j1, "memory.written")[0]["data"];
    assert_eq!(written["version"], 1);
    assert_eq!(written["value"]["visits"], 1);
    let done_line = &events(&j1, "task.done")[0]["data"];
    assert_eq!(done_line["remembers"][0]["expect"], 0);

    // The next run reads it.
    let j2 = d.journal();
    assert_eq!(
        done(d.go(&care, &j2, "handle", ticket("c-1", "Und mein Geld?"))),
        "Ihr Paket kommt morgen."
    );
    let told = care.prompts.lock().unwrap()[1].clone();
    assert!(
        told.contains("Seen 1 time(s)") && told.contains("language de"),
        "{told}"
    );
    assert_eq!(events(&j2, "memory.read")[0]["data"]["version"], 1);
    assert_eq!(d.held("customer", "c-1")["version"], 2);
    assert_eq!(d.held("customer", "c-1")["value"]["visits"], 2);
}

#[test]
fn nothing_is_written_when_the_checks_do_not_pass() {
    let d = Desk::new("checks");
    let care = Care::new("No");
    let j = d.journal();
    let out = d.go(&care, &j, "handle", ticket("c-1", "hello there"));
    assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
    assert_eq!(d.held("customer", "c-1")["version"], 0);
    assert!(events(&j, "memory.written").is_empty());
    // What it read is on the journal all the same.
    assert_eq!(events(&j, "memory.read").len(), 1);
}

#[test]
fn a_run_reads_back_what_it_wrote_and_writes_on_top_of_it() {
    let d = Desk::new("twice");
    let care = Care::new("Ihr Paket kommt morgen.");
    let j = d.journal();
    assert_eq!(
        done(d.go(&care, &j, "twice", ticket("c-1", "Wo?"))),
        "Ihr Paket kommt morgen."
    );
    assert_eq!(d.held("customer", "c-1")["version"], 2);
    assert_eq!(d.held("customer", "c-1")["value"]["visits"], 2);
    // The second task read the subject once more, but not from the store:
    // from what the run had written.
    let reads = events(&j, "memory.read");
    assert_eq!(reads.len(), 2);
    assert_eq!(reads[1]["data"]["cached"], true);
    assert_eq!(reads[1]["data"]["version"], 1);
    let seconds = care.prompts.lock().unwrap()[1].clone();
    assert!(seconds.contains("seen 1"), "{seconds}");
}

// ---------------------------------------------------------------- versions

#[test]
fn a_write_is_refused_when_another_run_wrote_meanwhile() {
    let d = Desk::new("conflict");
    let care = Care::new("Ihr Paket kommt morgen.");
    // While the model works, another run writes the same customer.
    let other = Desk {
        dir: d.dir.clone(),
        program: Program::parse(PROGRAM).unwrap(),
        n: Default::default(),
    };
    *care.meanwhile.lock().unwrap() = Some(Box::new(move || {
        other.write(
            "customer",
            "c-1",
            json!({"customer_id": "c-1", "language": "en", "visits": 7, "tags": [], "words": ""}),
        );
    }));
    let j = d.journal();
    let out = d.go(&care, &j, "handle", ticket("c-1", "Wo?"));
    let Outcome::Failed(why) = out else {
        panic!("{out:?}")
    };
    assert!(
        why.contains("another run or a person wrote `customer` for `c-1`"),
        "{why}"
    );
    assert!(why.contains("read version 0"), "{why}");
    // The other's write stands; this run wrote nothing.
    assert_eq!(d.held("customer", "c-1")["value"]["visits"], 7);
    assert_eq!(d.held("customer", "c-1")["version"], 1);
    assert!(events(&j, "memory.written").is_empty());
    // Begun again, it reads what the other wrote.
    let care2 = Care::new("Ihr Paket kommt morgen.");
    assert_eq!(
        done(d.go(&care2, &d.journal(), "handle", ticket("c-1", "Wo?"))),
        "Ihr Paket kommt morgen."
    );
    assert_eq!(d.held("customer", "c-1")["value"]["visits"], 8);
}

// ---------------------------------------------------------------- replay and recovery

#[test]
fn a_run_played_again_calls_no_model_and_reads_no_store() {
    let d = Desk::new("replay");
    let care = Care::new("Ihr Paket kommt morgen.");
    let j = d.journal();
    let first = done(d.go(&care, &j, "handle", ticket("c-1", "Wo?")));
    // The store moves on: another run, then an erasure.
    done(d.go(&care, &d.journal(), "handle", ticket("c-1", "Noch einmal")));
    let file = leash::memory::erase(
        &d.program.file,
        &d.board(),
        None,
        "customer",
        "c-1",
        "a test",
    );
    file.unwrap();
    let before = std::fs::read(d.dir.join("board.json")).unwrap();
    let stamp = std::fs::metadata(d.dir.join("board.json"))
        .unwrap()
        .modified()
        .unwrap();
    let turns = *care.turns.lock().unwrap();

    let mut silent = care.clone();
    silent.refuse = true;
    let again = done(d.go(&silent, &j, "handle", ticket("c-1", "Wo?")));
    assert_eq!(again, first);
    assert_eq!(*care.turns.lock().unwrap(), turns);
    assert_eq!(
        std::fs::read(d.dir.join("board.json")).unwrap(),
        before,
        "the store was not touched"
    );
    assert_eq!(
        std::fs::metadata(d.dir.join("board.json"))
            .unwrap()
            .modified()
            .unwrap(),
        stamp
    );
    // The journal proves its whole plan was played.
    let a = d.program.audit(&j).unwrap();
    assert!(
        a.problems.is_empty() && a.remaining.is_empty(),
        "{:?}",
        a.problems
    );
}

#[test]
fn a_crash_after_the_task_was_done_writes_what_it_proposed_once() {
    let d = Desk::new("crash-after");
    let care = Care::new("Ihr Paket kommt morgen.");
    let j = d.journal();
    done(d.go(&care, &j, "handle", ticket("c-1", "Wo?")));
    assert_eq!(d.held("customer", "c-1")["version"], 1);
    // The process died after `task.done` and before the write was on the journal.
    let text = std::fs::read_to_string(&j).unwrap();
    let cut = text
        .lines()
        .position(|l| l.contains("\"memory.written\""))
        .unwrap();
    let kept: Vec<&str> = text.lines().take(cut).collect();
    std::fs::write(&j, kept.join("\n") + "\n").unwrap();
    // Resumed: no model, and the store (which had the write) is not written twice.
    let mut silent = care.clone();
    silent.refuse = true;
    done(d.go(&silent, &j, "handle", ticket("c-1", "Wo?")));
    assert_eq!(d.held("customer", "c-1")["version"], 1);
    assert_eq!(events(&j, "memory.written").len(), 1);

    // The same, when the store never had the write: it is made now, from
    // the journal, and no model is asked.
    let d2 = Desk::new("crash-after-2");
    let j2 = d2.journal();
    done(d2.go(&care, &j2, "handle", ticket("c-9", "Wo?")));
    let text = std::fs::read_to_string(&j2).unwrap();
    let cut = text
        .lines()
        .position(|l| l.contains("\"memory.written\""))
        .unwrap();
    std::fs::write(
        &j2,
        text.lines().take(cut).collect::<Vec<_>>().join("\n") + "\n",
    )
    .unwrap();
    std::fs::remove_file(d2.dir.join("board.json")).unwrap();
    done(d2.go(&silent, &j2, "handle", ticket("c-9", "Wo?")));
    assert_eq!(d2.held("customer", "c-9")["value"]["visits"], 1);
    assert_eq!(d2.held("customer", "c-9")["version"], 1);
}

#[test]
fn a_crash_before_the_task_was_done_reads_the_journal_and_not_the_store() {
    let d = Desk::new("crash-before");
    let care = Care::new("Ihr Paket kommt morgen.");
    let j = d.journal();
    done(d.go(&care, &j, "handle", ticket("c-1", "Wo?")));
    // Cut after the read: the model's work and the write are lost.
    let text = std::fs::read_to_string(&j).unwrap();
    let cut = text
        .lines()
        .position(|l| l.contains("\"memory.read\""))
        .unwrap();
    std::fs::write(
        &j,
        text.lines().take(cut + 1).collect::<Vec<_>>().join("\n") + "\n",
    )
    .unwrap();
    // The store never had the write, and has meanwhile moved to another
    // version: the task, played again, still has what it read, and its
    // write is then refused (it was held to version 0).
    std::fs::remove_file(d.dir.join("board.json")).unwrap();
    d.write(
        "customer",
        "c-1",
        json!({"customer_id": "c-1", "language": null, "visits": 5, "tags": [], "words": ""}),
    );
    let out = d.go(&care, &j, "handle", ticket("c-1", "Wo?"));
    let Outcome::Failed(why) = out else {
        panic!("{out:?}")
    };
    assert!(why.contains("read version"), "{why}");
    let told = care.prompts.lock().unwrap().last().unwrap().clone();
    assert!(
        told.contains("Seen 0 time(s)"),
        "it read the journal, not the store: {told}"
    );
}

// ---------------------------------------------------------------- erasing

#[test]
fn erasing_leaves_a_tombstone_and_takes_the_subject_out_of_finished_journals() {
    let d = Desk::new("erase");
    let care = Care::new("Ihr Paket kommt morgen.");
    let (j1, j2) = (d.journal(), d.journal());
    done(d.go(&care, &j1, "handle", ticket("c-1", "Mail ana@example.org")));
    done(d.go(&care, &j2, "handle", ticket("c-2", "other")));
    assert!(std::fs::read_to_string(&j1)
        .unwrap()
        .contains("Mail ana@example.org"));

    // A memory that does not say `erase on request` is not erased by hand.
    let no = leash::memory::erase(&d.program.file, &d.board(), None, "scratch", "c-1", "me");
    assert!(no.unwrap_err().contains("erase on request"));

    let r = leash::memory::erase(
        &d.program.file,
        &d.board(),
        Some(&d.dir),
        "customer",
        "c-1",
        "dpo",
    )
    .unwrap();
    assert_eq!(r["existed"], true);
    assert_eq!(r["version"], 2);
    let held = d.held("customer", "c-1");
    assert_eq!(held["erased"], true);
    assert!(held["value"].is_null());
    assert_eq!(held["version"], 2);
    // The journal of the run that wrote about it no longer holds what it kept.
    let text = std::fs::read_to_string(&j1).unwrap();
    let written = &events(&j1, "memory.written")[0]["data"];
    assert_eq!(written["value"], json!({"erased": true}));
    assert_eq!(
        events(&j1, "memory.read")[0]["data"]["value"],
        json!({"erased": true})
    );
    assert!(
        !text.contains("\"words\":\"Mail ana@example.org\""),
        "{text}"
    );
    // Another customer's journal is as it was.
    assert_eq!(
        events(&j2, "memory.written")[0]["data"]["value"]["visits"],
        1
    );
    // The erasure is on a journal of its own.
    let log = std::fs::read_to_string(d.dir.join("memory.erasures.journal")).unwrap();
    assert!(
        log.contains("\"memory.erased\"") && log.contains("\"dpo\"") && log.contains("c-1"),
        "{log}"
    );

    // A later run reads a blank, and writes on top of the tombstone.
    done(d.go(&care, &d.journal(), "handle", ticket("c-1", "Hallo wieder")));
    assert_eq!(d.held("customer", "c-1")["version"], 3);
    assert_eq!(d.held("customer", "c-1")["value"]["visits"], 1);
    assert_eq!(d.held("customer", "c-1")["erased"], false);
}

#[test]
fn a_run_that_read_a_subject_is_told_when_it_was_erased_meanwhile() {
    let d = Desk::new("erase-meanwhile");
    d.write(
        "customer",
        "c-1",
        json!({"customer_id": "c-1", "language": "de", "visits": 3, "tags": [], "words": ""}),
    );
    let care = Care::new("Ihr Paket kommt morgen.");
    let (program, board) = (
        Program::parse(PROGRAM).unwrap(),
        FileBoard(d.dir.join("board.json")),
    );
    *care.meanwhile.lock().unwrap() = Some(Box::new(move || {
        leash::memory::erase(&program.file, &board, None, "customer", "c-1", "dpo").unwrap();
    }));
    let out = d.go(&care, &d.journal(), "handle", ticket("c-1", "Wo?"));
    let Outcome::Failed(why) = out else {
        panic!("{out:?}")
    };
    assert!(
        why.contains("erased `customer` for `c-1` while this one was playing"),
        "{why}"
    );
    assert_eq!(d.held("customer", "c-1")["erased"], true);
}

// ---------------------------------------------------------------- how long

#[test]
fn what_is_kept_is_kept_as_long_as_the_memory_says() {
    let d = Desk::new("retention");
    d.write("customer", "old", json!({"customer_id": "old", "language": null, "visits": 1, "tags": [], "words": "write to ana@example.org"}));
    d.write("customer", "new", json!({"customer_id": "new", "language": null, "visits": 1, "tags": [], "words": "write to bob@example.org"}));
    let rules = leash::retention::Rules::of(&d.program.file);
    assert_eq!(rules.memory.len(), 1);
    assert_eq!(rules.memory[0].keep, Some(30 * 86_400_000));
    let day = 86_400_000u64;
    let at = |ms: u64| now() + ms;
    // A day and a bit on: the emails go, the customers stay.
    let r = leash::keep::sweep(&d.board(), &rules, at(day + 1000), false).unwrap();
    assert_eq!(r["scrubbed"], 2, "{r}");
    assert_eq!(r["dropped"], 0);
    assert_eq!(
        d.held("customer", "old")["value"]["words"],
        "write to [email]"
    );
    // A month on: both are dropped.
    let r = leash::keep::sweep(&d.board(), &rules, at(31 * day), false).unwrap();
    assert_eq!(r["dropped"], 2, "{r}");
    assert_eq!(d.held("customer", "old")["version"], 0);
}

// ---------------------------------------------------------------- what the compiler refuses

const HEAD: &str = r#"
agent care { provider: http url: "http://agent.invalid" }
use roles { owner }
type Lang = "en" | "de"
type Profile { customer_id: Text, language: Lang?, visits: Int, said: Text untrusted, note: Text }
memory customer: Profile by customer_id
type Ticket { customer_id: Text, text: Text untrusted }
type Reply { text: Text, language: Lang }
"#;

fn wf(task: &str) -> String {
    format!(
        "{HEAD}\nworkflow w(ticket: Ticket) -> Text {{\n  agent: care\n  on fail {{ retry 0 then notify owner \"x\" then abort }}\n  {task}\n  return \"done\"\n}}"
    )
}

#[test]
fn untrusted_text_is_kept_only_in_a_field_that_says_so() {
    // The customer's words in a field that says untrusted: fine.
    Program::parse(&wf(
        "task t -> r: Reply { goal: \"Answer {ticket.text}\" reads: [customer(ticket.customer_id)] remembers: customer(ticket.customer_id) { said: ticket.text } ensure r.text.words > 1 }",
    ))
    .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    // In one that does not: refused, with where the text came in.
    refused(
        &wf("task t -> r: Reply { goal: \"Answer {ticket.text}\" reads: [customer(ticket.customer_id)] remembers: customer(ticket.customer_id) { note: ticket.text } ensure r.text.words > 1 }"),
        "writes untrusted text into `note`",
    );
    // What a model made after reading it is as untrusted; a choice is not.
    refused(
        &wf("task t -> r: Reply { goal: \"Answer {ticket.text}\" reads: [customer(ticket.customer_id)] remembers: customer(ticket.customer_id) { note: r.text } ensure r.text.words > 1 }"),
        "writes untrusted text into `note`",
    );
    Program::parse(&wf(
        "task t -> r: Reply { goal: \"Answer {ticket.text}\" reads: [customer(ticket.customer_id)] remembers: customer(ticket.customer_id) { language } ensure r.text.words > 1 }",
    ))
    .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    // A memory that holds untrusted fields makes the task that reads it a
    // reader of untrusted text: it may not be offered a tool that acts.
    let src = format!(
        "{HEAD}\napi shop {{ url: \"https://shop.example\" tool refund(id: Text) -> Text once post \"/refund\" \"Refund.\" }}\nworkflow w(id: Text) -> Text {{\n  agent: care\n  on fail {{ retry 0 then notify owner \"x\" then abort }}\n  task t -> r: Reply {{ goal: \"Handle {{customer.said}}\" reads: [customer(id)] tools: [refund] ensure r.text.words > 1 }}\n  return \"x\"\n}}"
    );
    refused(&src, "reads untrusted text");
}

#[test]
fn what_a_task_says_of_a_memory_is_held_to_the_declaration() {
    refused(&wf("task t -> r: Reply { goal: \"x {ticket.text}\" reads: [nobody(ticket.customer_id)] ensure r.text.words > 1 }"), "no memory or session of that name");
    refused(&wf("task t -> r: Reply { goal: \"x\" reads: [customer(ticket.customer_id)] remembers: customer(ticket.customer_id) { colour: r.text } ensure r.text.words > 1 }"), "has no field `colour`");
    refused(&wf("task t -> r: Reply { goal: \"x\" reads: [customer(ticket.customer_id)] remembers: customer(ticket.customer_id) { customer_id: r.text } ensure r.text.words > 1 }"), "names the subject");
    refused(&wf("task t -> r: Reply { goal: \"x\" remembers: customer(ticket.customer_id) { visits: 1 } ensure r.text.words > 1 }"), "without reading it");
    refused(&wf("task t -> r: Reply { goal: \"x\" reads: [customer(ticket.customer_id)] remembers: customer(ticket.text) { visits: 1 } ensure r.text.words > 1 }"), "writes the subject it read");
    refused(&wf("task t -> r: Reply { goal: \"x\" reads: [customer(ticket.customer_id)] remembers: customer(ticket.customer_id) { visits: r.text } ensure r.text.words > 1 }"), "which `customer` remembers");
    refused(&wf("task t -> r: Reply { goal: \"x\" reads: [customer(ticket.customer_id)] remembers: customer(ticket.customer_id) { visits: 1 } explore: 3 pick: \"best\" ensure r.text.words > 1 }"), "(`explore`) and `remembers`");
    // The declaration.
    refused(
        &format!("{HEAD}\nmemory other: Reply by nothing"),
        "has no such field",
    );
    refused(
        &format!("{HEAD}\nmemory other: Lang by x"),
        "is not a record type",
    );
    refused(
        &format!("{HEAD}\ntype Odd {{ id: Text, kind: Lang }}\nmemory other: Odd by id"),
        "is one of a few texts, which has no value before one is written",
    );
    refused(
        &format!("{HEAD}\nmemory customer: Profile by customer_id"),
        "already taken",
    );
    refused(
        &format!("{HEAD}\nmemory other: Profile by customer_id {{ redact moods after 1d }}"),
        "the kinds are",
    );
    // Names of a memory are not names of anything else.
    refused(
        &format!("{HEAD}\nworkflow w(customer: Text) -> Text {{ agent: care\n return customer }}"),
        "a memory, a session or a knowledge source",
    );
}

// ---------------------------------------------------------------- sessions

const CHAT: &str = r#"
agent care { provider: http url: "http://agent.invalid" }
use roles { owner }

session support_chat by ticket {
  window 3 turns
  keep 30d
  redact emails after 7d
  erase on request
}

type Message { ticket: Text, text: Text untrusted }

workflow say(m: Message) -> Text {
  agent: care
  on fail { retry 0 then notify owner "x" then abort }
  task answer -> r: Text {
    goal: "Continue: {support_chat}. Now: {m.text}"
    reads:     [support_chat(m.ticket)]
    remembers: support_chat(m.ticket) { user: m.text, assistant: r }
    ensure r.words >= 2
  }
  return r
}
"#;

fn chat(d: &Desk, care: &Care, ticket: &str, text: &str) -> (Outcome, String) {
    let j = d.journal();
    let out = Engine::new(&d.program, care.clone())
        .journal(&j)
        .board(d.board())
        .run(
            Some("say"),
            &json!({"m": {"ticket": ticket, "text": text}}),
            &json!({}),
            "owner",
        )
        .unwrap()
        .outcome;
    (out, j)
}

/// A model that answers each turn with what it is given to say.
fn answering(text: &str) -> Care {
    let mut care = Care::new("unused");
    care.reply = json!(text);
    care
}

#[test]
fn a_session_gives_a_task_the_turns_so_far_and_keeps_a_bounded_window() {
    let d = Desk::with("session", CHAT);
    let care = answering("Hello there");
    // Each turn is added after the task's checks: the third message reads two.
    for (i, said) in ["one", "two", "three", "four", "five"].iter().enumerate() {
        let (out, j) = chat(&d, &care, "t-1", said);
        assert!(matches!(out, Outcome::Done(_)), "{out:?}");
        let read = &events(&j, "memory.read")[0]["data"];
        assert_eq!(read["kind"], "session");
        assert_eq!(
            read["value"]["turns"].as_array().unwrap().len(),
            i.min(3),
            "what the run read at turn {i}"
        );
    }
    let told = care.prompts.lock().unwrap().clone();
    assert!(told[0].contains("Continue: []"), "{}", told[0]);
    assert!(
        told[2].contains("\"user\": \"one\"") && told[2].contains("\"user\": \"two\""),
        "{}",
        told[2]
    );
    // The window holds the last three: the first two were let go.
    let held = d.held("support_chat", "t-1");
    let turns = held["value"]["turns"].as_array().unwrap();
    assert_eq!(turns.len(), 3);
    assert_eq!(turns[0]["user"], "three");
    assert_eq!(turns[2]["user"], "five");
    assert_eq!(turns[2]["assistant"], "Hello there");
    assert_eq!(held["version"], 5);
    // Another conversation is its own.
    assert_eq!(d.held("support_chat", "t-2")["version"], 0);
}

/// `reads: [chat(t) when fork]`: a helper that is told of the conversation
/// so far, or begins with none.
#[test]
fn a_task_reads_what_is_kept_only_where_its_condition_holds() {
    let src = CHAT
        .replace("say(m: Message)", "say(m: Message, fork: Bool = true)")
        .replace(
            "[support_chat(m.ticket)]",
            "[support_chat(m.ticket) when fork && m.text != \"\"]",
        );
    let d = Desk::with("session-when", &src);
    let care = answering("Hello there");
    let say = |text: &str, fork: bool| {
        let j = d.journal();
        let m = json!({"m": {"ticket": "t-1", "text": text}, "fork": fork});
        let out = Engine::new(&d.program, care.clone())
            .journal(&j)
            .board(d.board())
            .run(Some("say"), &m, &json!({}), "owner");
        assert!(matches!(out.unwrap().outcome, Outcome::Done(_)));
        care.prompts.lock().unwrap().last().unwrap().clone()
    };
    say("one", true);
    assert!(say("two", true).contains("\"user\": \"one\""));
    let alone = say("three", false);
    assert!(
        alone.contains("Continue: []") && !alone.contains("Hello there"),
        "{alone}"
    );
    // What it adds is added to all that is kept, not to what it was shown.
    let held = d.held("support_chat", "t-1");
    assert_eq!(held["value"]["turns"].as_array().unwrap().len(), 3);
    assert!(say("four", true).contains("\"user\": \"three\""));

    refused(
        &src.replace("when fork && m.text != \"\"", "when m.text"),
        "Bool",
    );
    refused(
        &src.replace("when fork && m.text != \"\"", "when nope"),
        "nope",
    );
    refused(
        &src.replace(
            "[support_chat(m.ticket) when fork && m.text != \"\"]",
            "[m when fork]",
        ),
        "is for what the program keeps",
    );
}

const SUMMARIZED: &str = r#"
agent care { provider: http url: "http://agent.invalid" }
use roles { owner }

session support_chat by ticket { window 2 turns  summarized }
type Notes { ticket: Text, summary: Text untrusted }
memory notes: Notes by ticket

type Message { ticket: Text, text: Text untrusted }

workflow say(m: Message) -> Text {
  agent: care
  on fail { retry 0 then notify owner "x" then abort }
  task answer -> r: Text {
    goal: "Continue: {support_chat}. Now: {m.text}"
    reads:     [support_chat(m.ticket)]
    remembers: support_chat(m.ticket) { user: m.text, assistant: r }
    ensure r.words >= 2
  }
  return r
}

workflow recap(m: Message) -> Text {
  agent: care
  on fail { retry 0 then notify owner "x" then abort }
  task fold -> r: Text {
    goal: "So far: {notes.summary}. Add: {support_chat}"
    reads:     [support_chat(m.ticket) leaving, notes(m.ticket)]
    remembers: notes(m.ticket) { summary: r }
    ensure r.words >= 2
  }
  return r
}
"#;

#[test]
fn a_summarized_session_keeps_what_leaves_its_window_for_the_task_that_summarizes_it() {
    let d = Desk::with("summarized", SUMMARIZED);
    let care = answering("Hello there");
    for said in ["one", "two", "three", "four"] {
        let (out, _) = chat(&d, &care, "t-1", said);
        assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    }
    // The window holds two; the two before them wait beside it.
    let held = d.held("support_chat", "t-1")["value"].clone();
    assert_eq!(held["turns"][0]["user"], "three");
    let leaving: Vec<&str> = held["leaving"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["user"].as_str().unwrap())
        .collect();
    assert_eq!(leaving, ["one", "two"]);
    // The task that summarizes is given them, and only them.
    let recap = |d: &Desk, care: &Care| {
        let j = d.journal();
        let out = Engine::new(&d.program, care.clone())
            .journal(&j)
            .board(d.board())
            .run(
                Some("recap"),
                &json!({"m": {"ticket": "t-1", "text": ""}}),
                &json!({}),
                "owner",
            )
            .unwrap()
            .outcome;
        (out, j)
    };
    let (out, j) = recap(&d, &care);
    assert_eq!(done(out), "Hello there");
    let told = care.prompts.lock().unwrap().last().unwrap().clone();
    assert!(
        told.contains("\"user\": \"one\"") && told.contains("\"user\": \"two\""),
        "{told}"
    );
    assert!(!told.contains("\"user\": \"three\""), "{told}");
    // What it made of them is kept; they are let go, and the window is as it was.
    assert_eq!(d.held("notes", "t-1")["value"]["summary"], "Hello there");
    let held = d.held("support_chat", "t-1")["value"].clone();
    assert_eq!(held["leaving"], json!([]));
    assert_eq!(held["turns"].as_array().unwrap().len(), 2);
    assert_eq!(events(&j, "memory.written").len(), 2);
    // Played again from its journal: no model, no store.
    let mut quiet = Care::new("unused");
    quiet.refuse = true;
    let again = Engine::new(&d.program, quiet)
        .journal(&j)
        .board(d.board())
        .run(
            Some("recap"),
            &json!({"m": {"ticket": "t-1", "text": ""}}),
            &json!({}),
            "owner",
        )
        .unwrap()
        .outcome;
    assert_eq!(done(again), "Hello there");
    // Nothing waits: the next summary is given nothing until a turn leaves.
    let (_, j) = recap(&d, &care);
    let read = events(&j, "memory.read");
    assert_eq!(read[0]["data"]["value"]["leaving"], json!([]));
    chat(&d, &care, "t-1", "five");
    let held = d.held("support_chat", "t-1")["value"].clone();
    assert_eq!(held["leaving"][0]["user"], "three");
    assert_eq!(held["leaving"].as_array().unwrap().len(), 1);
}

#[test]
fn what_reading_the_turns_that_leave_is_refused_for() {
    refused(
        &SUMMARIZED.replace("window 2 turns  summarized", "window 2 turns"),
        "say `summarized` in its braces",
    );
    refused(
        &SUMMARIZED.replace("remembers: notes(m.ticket) { summary: r }", ""),
        "keeps nothing of them",
    );
    refused(
        &SUMMARIZED.replace(
            "remembers: notes(m.ticket) { summary: r }",
            "remembers: notes(m.ticket) { summary: r }\n    remembers: support_chat(m.ticket) { user: r, assistant: r }",
        ),
        "does not also take part in it",
    );
    refused(
        "lessons copy { window 5 summarized }",
        "`summarized` is for a session",
    );
}

#[test]
fn a_session_is_held_to_a_version_and_erased_like_a_memory() {
    let d = Desk::with("session-erase", CHAT);
    let care = answering("Hello there");
    let (_, j) = chat(&d, &care, "t-1", "write to ana@example.org");
    // Two runs at once on one conversation: the second to write is refused.
    let other = Desk {
        dir: d.dir.clone(),
        program: Program::parse(CHAT).unwrap(),
        n: Default::default(),
    };
    *care.meanwhile.lock().unwrap() = Some(Box::new(move || {
        other.write("support_chat", "t-1", json!({"turns": []}));
    }));
    let (out, _) = chat(&d, &care, "t-1", "again");
    let Outcome::Failed(why) = out else {
        panic!("{out:?}")
    };
    assert!(
        why.contains("another run or a person wrote `support_chat` for `t-1`"),
        "{why}"
    );

    let r = leash::memory::erase(
        &d.program.file,
        &d.board(),
        Some(&d.dir),
        "support_chat",
        "t-1",
        "dpo",
    )
    .unwrap();
    assert_eq!(r["existed"], true);
    // What the session held of it is out of the journal (the run's own
    // inputs are the run's, held by `keep journals` and `redact`).
    assert_eq!(
        events(&j, "memory.written")[0]["data"]["value"],
        json!({"erased": true})
    );
    assert_eq!(
        events(&j, "task.done")[0]["data"]["remembers"][0]["value"],
        json!({"erased": true})
    );
    let (out, j2) = chat(&d, &care, "t-1", "fresh start");
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(
        events(&j2, "memory.read")[0]["data"]["value"]["turns"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
}

#[test]
fn a_session_is_untrusted_text_and_a_turn_has_two_texts() {
    let head = "agent care { provider: http url: \"http://agent.invalid\" }\nuse roles { owner }\nsession chat by ticket { window 2 turns }\ntype Message { ticket: Text, text: Text untrusted }\napi shop { url: \"https://shop.example\" tool refund(id: Text) -> Text once post \"/refund\" \"Refund.\" }\n";
    // A task that reads the conversation reads what customers wrote.
    refused(
        &format!("{head}workflow w(m: Message) -> Text {{ agent: care\n task t -> r: Text {{ goal: \"{{chat}}\" reads: [chat(m.ticket)] tools: [refund] ensure r.words > 1 }}\n return r }}"),
        "reads untrusted text",
    );
    refused(
        &format!("{head}workflow w(m: Message) -> Text {{ agent: care\n task t -> r: Text {{ goal: \"x\" reads: [chat(m.ticket)] remembers: chat(m.ticket) {{ user: m.text }} ensure r.words > 1 }}\n return r }}"),
        "a turn of a session is",
    );
    refused(
        &format!(
            "{head}type ChatTurn {{ a: Text, b: Text }}\nworkflow w() -> Text {{ return \"x\" }}"
        ),
        "the program already has a type of that name",
    );
    refused(&format!("{head}session chat by x"), "already taken");
    refused(
        &format!("{head}session other by x {{ window 0 turns }}"),
        "from 1 to 1000",
    );
}

#[test]
fn the_memory_example_passes_its_own_tests() {
    let program = Program::load("examples/memory").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = program.test();
    assert_eq!(reports.len(), 3, "the example lost tests");
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

#[test]
fn the_key_of_a_subject_is_not_text_an_outsider_wrote() {
    // `ticket.text` is untrusted: whoever wrote it would choose the customer.
    refused(
        &wf("task t -> r: Reply { goal: \"x {ticket.text}\" reads: [customer(ticket.text)] ensure r.text.words > 1 }"),
        "the key is untrusted text",
    );
    // What the model made of it is as untrusted.
    refused(
        &wf("task who -> w: Text { goal: \"Who wrote {ticket.text}?\" ensure w.words > 0 }\n  task t -> r: Reply { goal: \"x\" reads: [customer(w)] ensure r.text.words > 1 }"),
        "the key is untrusted text",
    );
    // The customer's own id is the program's.
    Program::parse(&wf("task t -> r: Reply { goal: \"x {ticket.text}\" reads: [customer(ticket.customer_id)] ensure r.text.words > 1 }"))
        .unwrap_or_else(|e| panic!("{}", e.join("\n")));
}

/// A memory that says `recall by` gives a task the subjects nearest a text, as a list, on the
/// journal (`memory.recalled`); `leash test` plays it with the stand-in that hashes words.
#[test]
fn a_memory_is_recalled_by_meaning() {
    let src = r#"
use roles { owner }
agent desk { provider: http url: "http://agent.invalid" }
agent embedder { provider: local model: hub::embedding::nomic_embed_v1_5 }

type Case { id: Text, problem: Text, fix: Text }

memory cases: Case by id { recall by embedder }

workflow help(problem: Text) -> Text {
  agent: desk
  access { run: [owner]  decide: [owner] }
  on fail { retry 1 then notify owner "x" then abort }
  task advise -> fix: Text {
    reads: [cases similar(problem) top 1]
    goal: "Fix {problem}. Fixed before: {cases}"
    ensure fix.words >= 2
    ensure cases.len == 1
    ensure cases.all(c => c.id == "c-2")
  }
  return fix
}

test "the case that was like it" {
  given cases("c-1") = Case { id: "c-1", problem: "the invoice total is wrong", fix: "recompute the taxes" }
  given cases("c-2") = Case { id: "c-2", problem: "the printer jams on thick paper", fix: "use the manual tray" }
  run help(problem: "my printer jams every time on thick card") as owner
  task advise returns "Use the manual tray."
  expect done
  expect event memory.recalled in advise
}
"#;
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = p.test();
    assert_eq!(reports.len(), 1);
    assert!(
        reports[0].failures.is_empty(),
        "{}",
        reports[0].failures.join("\n")
    );
    // What the compiler refuses.
    let without = src.replace(" { recall by embedder }", "");
    let errs = Program::parse(&without).err().unwrap_or_default();
    assert!(
        errs.iter().any(|e| e.contains("`recall by <agent>`")),
        "{errs:?}"
    );
    let writes = src.replace(
        "    ensure fix.words >= 2\n",
        "    remembers: cases(problem) { fix }\n    ensure fix.words >= 2\n",
    );
    let errs = Program::parse(&writes).err().unwrap_or_default();
    assert!(
        errs.iter()
            .any(|e| e.contains("recalls `cases` by meaning")),
        "{errs:?}"
    );
    let not_embedding = src.replace("{ recall by embedder }", "{ recall by desk }");
    let errs = Program::parse(&not_embedding).err().unwrap_or_default();
    assert!(
        errs.iter().any(|e| e.contains("turns texts into numbers")),
        "{errs:?}"
    );
}

const RECALLED: &str = r#"
use roles { owner }
agent desk { provider: http url: "http://agent.invalid" }
agent embedder { provider: local model: hub::embedding::nomic_embed_v1_5 }

type Case { id: Text, contact: Text, problem: Text }

memory cases: Case by id { recall by embedder }

workflow help(problem: Text) -> Text {
  agent: desk
  access { run: [owner]  decide: [owner] }
  task advise -> r: Reply {
    reads: [cases similar(problem) top 1]
    goal: "Fix {problem}. Fixed before: {cases}"
    ensure r.text.words >= 2
  }
  return r.text
}

type Reply { text: Text, language: Text }
"#;

/// The embedding model behind `recall by` that notes every text it is sent.
#[derive(Clone)]
struct Recaller {
    care: Care,
    sent: Arc<Mutex<Vec<String>>>,
}

impl Host for Recaller {
    fn embed(&mut self, _: &leash::ast::AgentDecl, xs: &[String]) -> Result<Vec<Vec<f32>>, String> {
        self.sent.lock().unwrap().extend(xs.iter().cloned());
        Ok(xs.iter().map(|x| leash::knowledge::stand_in(x)).collect())
    }
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        self.care.turn(req)
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, full: &str, args: &Value) -> Result<Value, String> {
        self.care.tool(full, args)
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

fn recall_desk(name: &str, policy: &str, contact: &str) -> (Desk, Recaller, String, Outcome) {
    let d = Desk::with(name, &format!("{policy}\n{RECALLED}"));
    d.write(
        "cases",
        "c-1",
        json!({"id": "c-1", "contact": contact, "problem": "the printer jams on thick paper"}),
    );
    let host = Recaller {
        care: Care::new("Use the manual tray."),
        sent: Default::default(),
    };
    let j = d.journal();
    let out = Engine::new(&d.program, host.clone())
        .journal(&j)
        .board(d.board())
        .run(
            Some("help"),
            &json!({"problem": "my printer jams on card"}),
            &json!({}),
            "owner",
        )
        .unwrap()
        .outcome;
    (d, host, j, out)
}

/// A subject's field the policy masks reaches the embedding model as its placeholder, as it
/// would reach a chat model: a recall by meaning sends every subject it compares.
#[test]
fn a_recall_by_meaning_sends_a_masked_field_as_its_placeholder() {
    let (_d, host, j, out) = recall_desk(
        "recall-masked",
        "policy { mask emails before model }",
        "ana@client.example",
    );
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    let sent = host.sent.lock().unwrap().join("\n");
    assert!(!sent.contains("ana@client.example"), "{sent}");
    assert!(sent.contains("[email#1]"), "{sent}");
    assert!(events(&j, "data.masked")
        .iter()
        .any(|e| e["data"]["embedding"] == true));
    // Unmasked, the same subject is sent as it is: the test above is not vacuous.
    let (_d, host, _, out) = recall_desk("recall-plain", "", "ana@client.example");
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert!(host
        .sent
        .lock()
        .unwrap()
        .join("\n")
        .contains("ana@client.example"));
}

/// A subject that holds what the policy denies every model stops the recall before the
/// embedding model is sent anything.
#[test]
fn a_recall_by_meaning_does_not_send_a_denied_field() {
    let (_d, host, j, out) = recall_desk(
        "recall-denied",
        "policy { deny cards to model * }",
        "card 4111 1111 1111 1111",
    );
    assert!(!matches!(out, Outcome::Done(_)), "{out:?}");
    assert!(host.sent.lock().unwrap().is_empty());
    assert!(host.care.prompts.lock().unwrap().is_empty());
    let denied = events(&j, "data.denied");
    assert_eq!(denied.len(), 1, "{denied:?}");
    assert_eq!(denied[0]["data"]["kinds"], json!(["card"]));
    assert_eq!(denied[0]["data"]["embedding"], true);
}
