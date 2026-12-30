//! Many runs that wait: a signal finds its run in an index, and the lists of
//! runs and of what waits for people keep what they read of each journal.
//! What is held here is that neither is ever behind: whoever wrote the
//! journal, and whatever became of it since.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

mod support_port;

const BIN: &str = env!("CARGO_BIN_EXE_leash");

const SHOP: &str = r#"
use roles { owner, clerk }

type Paid { id: Int }

signal paid: Paid

workflow order(n: Int) -> Text {
  access { run: [owner]  decide: [clerk] }
  wait for signal paid where p.id == n timeout 6h -> p
  if p == none { return "too late" }
  return "paid {p.id}"
}

workflow any() -> Text {
  access { run: [owner] }
  wait for signal paid timeout 6h -> p
  if p == none { return "too late" }
  return "any {p.id}"
}

workflow picky(n: Int) -> Text {
  access { run: [owner] }
  wait for signal paid where p.id * 2 == n timeout 6h -> p
  if p == none { return "too late" }
  return "picky {p.id}"
}

workflow asks(n: Int) -> Text {
  access { run: [owner]  decide: [clerk] }
  ask clerk -> ok: Approval { label: "Fine?"  show: [n] }
  return "answered"
}
"#;

fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-waiting-many-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("runs")).unwrap();
    std::fs::write(d.join("main.leash"), SHOP).unwrap();
    d
}

struct Served(Child, u16);

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn serve(dir: &Path, vars: &[(&str, &str)]) -> Served {
    let port = support_port::free_port();
    let child = Command::new(BIN)
        .args(["serve", ".", "--runs", "runs", "--port", &port.to_string()])
        .current_dir(dir)
        .envs(vars.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let s = Served(child, port);
    let end = Instant::now() + Duration::from_secs(30);
    while ureq::get(&format!("http://127.0.0.1:{port}/health"))
        .call()
        .is_err()
    {
        assert!(Instant::now() < end, "the server does not answer");
        std::thread::sleep(Duration::from_millis(20));
    }
    s
}

impl Served {
    fn at(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.1)
    }

    fn get(&self, path: &str) -> Value {
        let got = ureq::get(&self.at(path)).call().unwrap();
        got.into_json().unwrap()
    }

    fn post(&self, path: &str, body: Value) -> Value {
        let got = ureq::post(&self.at(path)).send_json(body);
        got.unwrap().into_json().unwrap()
    }

    fn begin(&self, workflow: &str, inputs: Value) -> String {
        let body = json!({"workflow": workflow, "inputs": inputs, "as": "owner"});
        self.post("/runs", body)["id"].as_str().unwrap().to_string()
    }

    fn paid(&self, n: i64) -> Value {
        let body = json!({"signal": "paid", "value": {"id": n}, "as": "owner"});
        self.post("/signals", body)
    }

    /// The state of each run in the list, by its id.
    fn states(&self) -> Vec<(String, String)> {
        let all = self.get("/runs?as=owner");
        let text = |v: &Value| v.as_str().unwrap().to_string();
        let one = |r: &Value| (text(&r["id"]), text(&r["state"]));
        all["runs"].as_array().unwrap().iter().map(one).collect()
    }

    fn open(&self) -> Vec<String> {
        let all = self.get("/worklist?as=clerk");
        let all = all["questions"].as_array().unwrap().iter();
        all.map(|q| q["run"].as_str().unwrap().to_string())
            .collect()
    }

    fn until(&self, what: &str, so: impl Fn(&Served) -> bool) {
        let end = Instant::now() + Duration::from_secs(30);
        while !so(self) {
            assert!(Instant::now() < end, "never: {what}");
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}

fn journal(dir: &Path, id: &str) -> PathBuf {
    dir.join("runs").join(format!("{id}.jsonl"))
}

fn text(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

/// A run of the command line in the same folder, that goes as far as its
/// wait.
fn alone(dir: &Path, id: &str, workflow: &str, args: &[&str]) {
    let journal = format!("runs/{id}.jsonl");
    let out = Command::new(BIN)
        .args(["run", ".", "--workflow", workflow, "--as", "owner"])
        .args(["--journal", &journal])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        text(&dir.join(&journal)).contains("signal.waiting"),
        "{said}"
    );
}

#[test]
fn a_signal_finds_the_run_it_is_for_among_many() {
    let dir = folder("among");
    let s = serve(&dir, &[("LEASH_SWEEP_SECS", "3600")]);
    let ids: Vec<String> = (0..40).map(|n| s.begin("order", json!({"n": n}))).collect();
    let any = s.begin("any", json!({}));
    s.until("all wait", |s| {
        s.states().iter().filter(|(_, x)| x == "waiting").count() == 41
    });
    let woke = |v: &Value| {
        let mut all: Vec<String> = v["woke"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| {
                w.as_str()
                    .or(w["id"].as_str())
                    .or(w["run"].as_str())
                    .unwrap()
                    .to_string()
            })
            .collect();
        all.sort();
        all
    };
    // The one it is for, and the one that hears any.
    let mut both = vec![ids[7].clone(), any.clone()];
    both.sort();
    assert_eq!(woke(&s.paid(7)), both);
    s.until("both are done", |s| {
        s.states().iter().filter(|(_, x)| x == "done").count() == 2
    });
    // They wait no more.
    assert_eq!(woke(&s.paid(7)), Vec::<String>::new());
    assert_eq!(woke(&s.paid(8)), vec![ids[8].clone()]);
    // Nor does one that was cancelled.
    ureq::delete(&s.at(&format!("/runs/{}?as=owner", ids[9])))
        .call()
        .unwrap();
    s.until("it is cancelled", |s| {
        s.states().contains(&(ids[9].clone(), "cancelled".into()))
    });
    assert_eq!(woke(&s.paid(9)), Vec::<String>::new());
    assert!(text(&journal(&dir, &ids[7])).contains("paid 7"));
}

#[test]
fn a_run_that_another_process_left_waiting_hears_what_came_a_moment_later() {
    let dir = folder("beside");
    // Nothing else would come to it: no sweep, and three seconds from one
    // look through the folder to the next.
    let vars = [
        ("LEASH_SWEEP_SECS", "3600"),
        ("LEASH_LOOK_AGAIN_MS", "3000"),
    ];
    let s = serve(&dir, &vars);
    let own = s.begin("order", json!({"n": 1}));
    s.until("it waits", |s| {
        s.states() == vec![(own.clone(), "waiting".to_string())]
    });
    // One that no hint tells of is played to see whether it is for it.
    let picky = s.begin("picky", json!({"n": 7}));
    s.until("it waits too", |s| {
        s.states().contains(&(picky.clone(), "waiting".to_string()))
    });
    // The first signal has the folder looked through.
    assert_eq!(s.paid(1)["woke"].as_array().unwrap().len(), 2);
    let looked = Instant::now();
    alone(&dir, "beside", "order", &["n=2"]);
    let said = s.paid(2);
    if looked.elapsed() < Duration::from_millis(2500) {
        let woke = said["woke"].as_array().unwrap().len();
        assert_eq!(woke, 1, "found before the next look: {said}");
    }
    s.until("it has heard it", |_| {
        text(&journal(&dir, "beside")).contains("paid 2")
    });
    // Once: a signal is not taken twice.
    let took = text(&journal(&dir, "beside"));
    assert_eq!(took.matches("\"kind\":\"signal.received\"").count(), 1);
    assert!(s.states().contains(&(picky, "waiting".to_string())));
}

#[test]
fn the_lists_are_never_behind_a_journal() {
    let dir = folder("lists");
    let s = serve(&dir, &[("LEASH_SWEEP_SECS", "3600")]);
    let ids: Vec<String> = (0..80).map(|n| s.begin("asks", json!({"n": n}))).collect();
    s.until("all ask", |s| s.open().len() == 80);
    assert!(s.states().iter().all(|(_, x)| x == "waiting"));
    // Answered: it leaves the one list and stands as done in the other.
    let all = s.get("/worklist?as=clerk");
    let all = all["questions"].as_array().unwrap().iter();
    let ask = all.clone().find(|q| q["run"] == ids[3].as_str()).unwrap()["ask"].clone();
    s.post(
        &format!("/runs/{}/answers", ids[3]),
        json!({"ask": ask, "answer": "approve", "as": "clerk"}),
    );
    s.until("it is done", |s| {
        s.states().contains(&(ids[3].clone(), "done".into()))
    });
    assert_eq!(s.open().len(), 79);
    // Written on by another process.
    let more = r#"{"ts":1,"plan":"p","addr":"","path":"","kind":"run.failed","k":"x","data":{"reason":"told so"}}"#;
    let at = journal(&dir, &ids[4]);
    std::fs::write(&at, format!("{}{more}\n", text(&at))).unwrap();
    assert!(s.states().contains(&(ids[4].clone(), "failed".into())));
    assert_eq!(s.open().len(), 78);
    // Deleted, and put there again as it was before.
    let at = journal(&dir, &ids[5]);
    let was = text(&at);
    std::fs::remove_file(&at).unwrap();
    assert!(!s.states().iter().any(|(id, _)| *id == ids[5]));
    assert_eq!(s.open().len(), 77);
    std::fs::write(&at, &was).unwrap();
    assert!(s.states().contains(&(ids[5].clone(), "waiting".into())));
    assert_eq!(s.open().len(), 78);
    // Another of the same length, in its place.
    let (six, seven) = (journal(&dir, &ids[6]), journal(&dir, &ids[7]));
    let other = text(&seven).replace("Fine?", "Sure?");
    assert_eq!(other.len(), text(&seven).len());
    std::fs::write(six.with_extension("tmp"), &other).unwrap();
    std::fs::rename(six.with_extension("tmp"), &six).unwrap();
    let all = s.get("/worklist?as=clerk");
    let all = all["questions"].as_array().unwrap();
    let of = |id: &str| all.iter().find(|q| q["run"] == id).unwrap()["message"].clone();
    assert!(of(&ids[6]).to_string().contains("Sure?"));
    assert!(of(&ids[7]).to_string().contains("Fine?"));
    // Who may not watch them is shown none, whatever is kept.
    let two = s.get("/runs?as=owner&last=2");
    assert_eq!(two["runs"].as_array().unwrap().len(), 2);
}
