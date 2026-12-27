//! What an embedding model made of a source's passages and of what a memory
//! holds is kept from one process to the next, as long as the text is there
//! and no longer.

use leash::board::FileBoard;
use leash::host::{open_spec, Call, Host, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const PROGRAM: &str = r#"
use roles { owner }
agent embedder { provider: openai url: EMBED_AT model: "m1" does: embedding }
agent care { provider: http url: "http://agent.invalid" }
knowledge book { from: "kb/*.md"  index: meaning by embedder }
type Fact { id: Text, words: Text }
memory fact: Fact by id { recall by embedder  erase on request }

workflow keep(id: Text, words: Text) -> Text {
  remember fact(id) { words }
  return "kept"
}
workflow near(q: Text) -> List<Text> {
  recall fact similar(q) top 9 -> found
  return found.map(f => f.words)
}
workflow ask(q: Text) -> Text {
  agent: care
  on fail { notify owner "x" then abort }
  task answer -> a: Text { goal: "Answer: {q}"  knows: [book top 1 about q]  ensure a.words >= 1 }
  return a
}
"#;

/// Counts what it is asked to embed: the vector of a text is how often each
/// of three letters is in it, and `long` more numbers.
#[derive(Clone, Default)]
struct Numbers {
    asked: Arc<Mutex<Vec<String>>>,
    long: usize,
}

impl Host for Numbers {
    fn embed(
        &mut self,
        _: &leash::ast::AgentDecl,
        texts: &[String],
    ) -> Result<Vec<Vec<f32>>, String> {
        self.asked.lock().unwrap().extend(texts.iter().cloned());
        let of = |t: &String| {
            let mut v: Vec<f32> = "abc"
                .chars()
                .map(|c| t.matches(c).count() as f32 + 0.1)
                .collect();
            v.extend(vec![0.5; self.long]);
            v
        };
        Ok(texts.iter().map(of).collect())
    }
    fn turn(&mut self, _: &TurnRequest) -> Result<Turn, String> {
        Ok(Turn {
            calls: vec![leash::host::ToolCall {
                id: "1".into(),
                name: "submit".into(),
                args: json!({"a": "yes"}),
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
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

struct Desk {
    dir: PathBuf,
    runs: std::cell::Cell<usize>,
}

impl Desk {
    fn new(name: &str) -> Desk {
        let dir = std::env::temp_dir().join(format!("leash-vectors-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("kb")).unwrap();
        std::fs::write(dir.join("kb/a.md"), "# A\n\naaa aaa\n\n## B\n\nbbb bbb\n").unwrap();
        std::fs::write(dir.join("main.leash"), PROGRAM).unwrap();
        let runs = std::cell::Cell::new(0);
        Desk { dir, runs }
    }
    fn program(&self) -> Program {
        Program::load(self.dir.join("main.leash").to_str().unwrap())
            .unwrap_or_else(|e| panic!("{}", e.join("\n")))
    }
    /// One run, as another process would play it: what was asked of the
    /// embedding model, and what the run gave.
    fn play(&self, wf: &str, inputs: Value, long: usize) -> (Vec<String>, Value) {
        self.runs.set(self.runs.get() + 1);
        let j = self.dir.join(format!("runs/{}.jsonl", self.runs.get()));
        std::fs::create_dir_all(j.parent().unwrap()).unwrap();
        let host = Numbers {
            long,
            ..Default::default()
        };
        let r = Engine::new(&self.program(), host.clone())
            .journal(j.to_str().unwrap())
            .board(FileBoard(self.dir.join("runs/board.json")))
            .run(Some(wf), &inputs, &json!({}), "owner")
            .unwrap();
        let Outcome::Done(v) = r.outcome else {
            panic!("{:?}", r.outcome)
        };
        let asked = host.asked.lock().unwrap().clone();
        (asked, v)
    }
    fn kept(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.dir.join("runs/board.json.vectors"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        names
    }
}

#[test]
fn a_source_is_embedded_once_and_again_only_where_it_changed() {
    let d = Desk::new("source");
    let ask = |long| d.play("ask", json!({"q": "bb?"}), long).0;
    let first = ask(0);
    assert_eq!(first.len(), 3, "{first:?}");
    assert_eq!(ask(0), ["bb?"]);
    // One passage is written anew: that one is sent, and what it was goes.
    let size = |d: &Desk| {
        let at = d.dir.join("runs/board.json.vectors").join(&d.kept()[0]);
        std::fs::metadata(at).unwrap().len()
    };
    let was = size(&d);
    std::fs::write(d.dir.join("kb/a.md"), "# A\n\naaa aaa\n\n## B\n\nbcb bcb\n").unwrap();
    let third = ask(0);
    assert!(third.len() == 2 && third[0].contains("bcb"), "{third:?}");
    assert_eq!(size(&d), was);
    assert_eq!(ask(0), ["bb?"]);
    // The model that answers under this name is another: all are made anew.
    let other = ask(4);
    assert_eq!(other.len(), 1 + 3, "{other:?}");
    assert_eq!(ask(4), ["bb?"]);
    // Another model of its own name has its own file, and the old one goes.
    let old = d.kept();
    let src = PROGRAM.replace("\"m1\"", "\"m2\"");
    std::fs::write(d.dir.join("main.leash"), src).unwrap();
    assert_eq!(ask(0).len(), 3);
    let now = d.kept();
    assert!(now.len() == 1 && now != old, "{old:?} {now:?}");
}

#[test]
fn what_a_memory_held_leaves_with_it() {
    let d = Desk::new("memory");
    for (id, words) in [("one", "aaa"), ("two", "bbb"), ("three", "ccc")] {
        d.play("keep", json!({"id": id, "words": words}), 0);
    }
    let near = || d.play("near", json!({"q": "bb"}), 0);
    let (asked, found) = near();
    assert_eq!((asked.len(), &found[0]), (4, &json!("bbb")), "{asked:?}");
    assert_eq!(near().0, ["bb"]);
    // Written again: the vector of what it was is not kept beside the new.
    d.play("keep", json!({"id": "two", "words": "abab"}), 0);
    let (asked, _) = near();
    assert_eq!(asked.len(), 2, "{asked:?}");
    let at = d.dir.join("runs/board.json.vectors").join(&d.kept()[0]);
    assert_eq!(std::fs::metadata(&at).unwrap().len(), 12 + 3 * (32 + 12));
    // Erased: nothing a model made of it is left on the disk.
    let board = FileBoard(d.dir.join("runs/board.json"));
    let p = d.program();
    leash::memory::erase(&p.file, &board, None, "fact", "one", "dpo").unwrap();
    assert_eq!(d.kept(), Vec::<String>::new());
    let (asked, found) = near();
    assert_eq!((asked.len(), found.as_array().unwrap().len()), (3, 2));
    assert_eq!(std::fs::metadata(&at).unwrap().len(), 12 + 2 * (32 + 12));
}

/// `recall by embedder of words`: what is compared is what is sent.
#[test]
fn a_memory_says_what_a_question_is_compared_with() {
    let d = Desk::new("of");
    let with = |of: &str| {
        let src = PROGRAM.replace("recall by embedder", &format!("recall by embedder of {of}"));
        std::fs::write(d.dir.join("main.leash"), src).unwrap();
    };
    with("words");
    d.play("keep", json!({"id": "bbbb", "words": "aaa"}), 0);
    d.play("keep", json!({"id": "aaaa", "words": "bbb"}), 0);
    let (asked, found) = d.play("near", json!({"q": "bb"}), 0);
    assert_eq!(asked, ["bbb", "aaa", "bb"]);
    assert_eq!(found[0], "bbb");
    with("words, id");
    let (asked, _) = d.play("near", json!({"q": "bb"}), 0);
    assert_eq!(asked[0], "bbb\naaaa");
    with("wrods");
    let e = Program::load(d.dir.join("main.leash").to_str().unwrap());
    let e = e.err().unwrap_or_default().join("\n");
    assert!(e.contains("`Fact` has no field `wrods`"), "{e}");
}

/// Neither a test nor the question asked leaves anything there.
#[test]
fn a_test_keeps_no_vectors() {
    let d = Desk::new("test");
    let src = format!(
        "{PROGRAM}\ntest \"t\" {{\n  run ask(q: \"bb\") as owner\n  task answer returns \"yes\"\n  expect done\n}}\n"
    );
    std::fs::write(d.dir.join("main.leash"), src).unwrap();
    let r = d.program().test().remove(0);
    assert!(r.failures.is_empty(), "{:?}", r.failures);
    assert!(!d.dir.join("runs").exists() && !d.dir.join("board.json.vectors").exists());
}
