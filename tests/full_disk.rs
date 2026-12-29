//! The machine fails a run: its disk is full, a file of its own cannot be
//! read, the last line it wrote was cut in the middle of a letter. The run
//! stops where it is, begins nothing anew, sends nothing twice under another
//! key, and goes on once it can.

#[cfg(unix)]
mod support_port;

use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

/// By path, the idempotency keys that came.
type Came = Arc<Mutex<BTreeMap<String, Vec<String>>>>;

/// A shop that takes every payment, and remembers under which key.
fn shop() -> (String, Came) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let came = Came::default();
    let kept = came.clone();
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let kept = kept.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(c);
                let (mut first, mut key, mut len) = (String::new(), String::new(), 0);
                r.read_line(&mut first).unwrap();
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).unwrap() == 0 || h.trim().is_empty() {
                        break;
                    }
                    let (name, v) = h.trim().split_once(':').unwrap_or(("", ""));
                    match name.to_ascii_lowercase().as_str() {
                        "content-length" => len = v.trim().parse().unwrap(),
                        "idempotency-key" => key = v.trim().to_string(),
                        _ => {}
                    }
                }
                r.read_exact(&mut vec![0; len]).unwrap();
                let path = first.split(' ').nth(1).unwrap_or("").to_string();
                kept.lock().unwrap().entry(path).or_default().push(key);
                let _ = r.get_mut().write_all(
                    b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 11\r\nconnection: close\r\n\r\n{\"ok\":true}",
                );
            });
        }
    });
    (url, came)
}

/// Every path was asked for under one key, however often.
fn once_each(came: &Came, paths: &[&str]) {
    let came = came.lock().unwrap();
    let asked: Vec<&str> = came.keys().map(String::as_str).collect();
    assert_eq!(asked, paths);
    for (path, keys) in came.iter() {
        let one: BTreeSet<&String> = keys.iter().collect();
        assert_eq!(one.len(), 1, "{path}: {keys:?}");
    }
}

fn folder(name: &str, src: &str, url: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-full-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), src.replace("SHOP", url)).unwrap();
    d
}

const PAYS: &str = r#"
use roles { owner }
api shop { url: "SHOP"
  tool pay(n: Int, who: Text) -> Json once post "/pay/{n}" "Pays."
}
main(id: Text) {
  access { run: [owner]  decide: [owner] }
  call pay(n: 1, who: "Zoé") -> a: Json
  call pay(n: 2, who: "Zoé") -> b: Json
  ask owner -> ok: Approval { label: "Zoé: fine?" show: [a] }
  return "ok"
}
"#;

fn leash() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
    c.env("LEASH_PLAIN_HTTP", "allow")
        .env("NO_PROXY", "127.0.0.1")
        .stdin(Stdio::null());
    c
}

fn run(mut c: Command, dir: &Path, journal: &Path) -> (Option<i32>, String) {
    let out = (c.args(["run", dir.to_str().unwrap(), "--as", "owner", "--journal"]))
        .args([journal.to_str().unwrap(), "id=c1"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = [out.stdout, out.stderr].concat();
    (
        out.status.code(),
        String::from_utf8_lossy(&said).into_owned(),
    )
}

fn events(journal: &Path) -> Vec<Value> {
    let text = std::fs::read_to_string(journal).unwrap();
    let each = text.lines().map(serde_json::from_str);
    each.collect::<Result<_, _>>().unwrap()
}

fn many(events: &[Value], kind: &str) -> usize {
    events.iter().filter(|e| e["kind"] == kind).count()
}

/// A crash, or a disk that is full, ends the journal anywhere: also in the
/// middle of a letter that takes several bytes. Read as text, such a file was
/// no file at all, and the run began again and paid once more.
#[test]
fn a_journal_cut_in_the_middle_of_a_letter_is_gone_on_with() {
    let (url, came) = shop();
    let dir = folder("letter", PAYS, &url);
    let whole = dir.join("whole.jsonl");
    let (_, said) = run(leash(), &dir, &whole);
    assert!(said.contains("waiting for a human"), "{said}");
    let bytes = std::fs::read(&whole).unwrap();
    let first = bytes.iter().position(|b| *b == b'\n').unwrap();
    let inside: Vec<usize> = (first..bytes.len())
        .filter(|i| bytes[*i] & 0xC0 == 0x80)
        .collect();
    assert!(inside.len() >= 3, "no letter of several bytes: {inside:?}");
    for (n, cut) in inside.into_iter().enumerate() {
        let journal = dir.join(format!("cut{n}.jsonl"));
        std::fs::write(&journal, &bytes[..cut]).unwrap();
        assert!(std::fs::read_to_string(&journal).is_err());
        let (_, said) = run(leash(), &dir, &journal);
        assert!(said.contains("waiting for a human"), "{said}");
        let events = events(&journal);
        assert_eq!(many(&events, "run.started"), 1, "cut at {cut}");
        assert_eq!(many(&events, "ask.waiting"), 1, "cut at {cut}");
        let audit = (leash().args(["audit", dir.to_str().unwrap()]))
            .arg(&journal)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&audit.stdout).into_owned();
        assert!(said.contains("chain: intact"), "{said}");
    }
    once_each(&came, &["/pay/1", "/pay/2"]);
}

/// A line in the midst that cannot be read is left out of what is shown, and
/// that is said.
#[test]
fn what_cannot_be_read_of_a_journal_is_said() {
    let (url, _) = shop();
    let dir = folder("unread", PAYS, &url);
    let journal = dir.join("r.jsonl");
    run(leash(), &dir, &journal);
    let mut bytes = std::fs::read(&journal).unwrap();
    bytes.extend(b"{\"kind\":\"Zo\xC3\n");
    std::fs::write(&journal, bytes).unwrap();
    let out = leash().arg("trace").arg(&journal).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(said.contains("1 line(s)"), "{said}");
    assert!(!out.stdout.is_empty());
}

/// What is there and cannot be read is no new run.
#[test]
fn a_journal_that_cannot_be_read_begins_nothing() {
    let (url, came) = shop();
    let dir = folder("unreadable", PAYS, &url);
    let journal = dir.join("r.jsonl");
    std::fs::create_dir_all(&journal).unwrap();
    let (code, said) = run(leash(), &dir, &journal);
    assert!(code != Some(0) && said.contains("r.jsonl"), "{said}");
    assert!(came.lock().unwrap().is_empty());
}

/// Whether the run is paused cannot be read: it does not go on as if it were
/// not, and goes on when it can be.
#[test]
fn a_run_goes_on_only_when_it_is_known_not_to_be_paused() {
    let (url, came) = shop();
    let dir = folder("paused", PAYS, &url);
    let runs = dir.join("runs");
    std::fs::create_dir_all(runs.join(".pauses")).unwrap();
    let journal = runs.join("r.jsonl");
    let (code, said) = run(leash(), &dir, &journal);
    assert_eq!(code, Some(1), "{said}");
    assert!(
        said.contains("held: ") && said.contains(".pauses"),
        "{said}"
    );
    assert!(came.lock().unwrap().is_empty());
    std::fs::remove_dir(runs.join(".pauses")).unwrap();
    let (_, said) = run(leash(), &dir, &journal);
    assert!(said.contains("waiting for a human"), "{said}");
    once_each(&came, &["/pay/1", "/pay/2"]);
}

/// A signal that is there and cannot be read is not one that never came: the
/// run neither fails nor goes on without it.
#[test]
fn a_wait_does_not_end_without_a_signal_it_cannot_read() {
    let src = r#"
use roles { owner }
signal go: Int
main(id: Text) {
  access { run: [owner] }
  wait for signal go timeout 1s -> g
  if g == none { return "nothing came" }
  return "came {g}"
}
"#;
    let dir = folder("signals", src, "");
    let runs = dir.join("runs");
    std::fs::create_dir_all(&runs).unwrap();
    std::fs::write(runs.join("signals"), "no folder").unwrap();
    let journal = runs.join("r.jsonl");
    let (code, said) = run(leash(), &dir, &journal);
    assert_eq!(code, Some(1), "{said}");
    assert!(
        said.contains("held: ") && said.contains("signals"),
        "{said}"
    );
    let all = events(&journal);
    assert_eq!(many(&all, "run.failed") + many(&all, "run.done"), 0);
}

/// The tenant's other keys are not written over with the one that is given.
#[test]
fn what_cannot_be_read_is_not_written_over() {
    let dir = folder("keys", PAYS, "");
    let keys = json!({"SHOP_KEY": "k-1"});
    let given = keys.as_object().unwrap();
    std::fs::write(dir.join(leash::tenant::KEYS_FILE), b"{\"A\": \"\xC3\"}").unwrap();
    leash::tenant::set_keys(&dir, given).unwrap();
    std::fs::remove_file(dir.join(leash::tenant::KEYS_FILE)).unwrap();
    std::fs::create_dir(dir.join(leash::tenant::KEYS_FILE)).unwrap();
    assert!(leash::tenant::set_keys(&dir, given).is_err());
}

#[cfg(unix)]
mod limited {
    //! No file of the process may be longer than so many blocks: what is
    //! written past that is refused, as on a disk that is full.
    use super::*;
    use std::time::{Duration, Instant};

    /// The program, whose files may take `blocks` of 512 bytes.
    fn with_room(blocks: usize, args: &str) -> Command {
        let mut c = Command::new("sh");
        c.args([
            "-c",
            &format!("trap '' XFSZ; ulimit -f {blocks}; exec \"$0\" {args} \"$@\""),
            env!("CARGO_BIN_EXE_leash"),
        ]);
        c.env("LEASH_PLAIN_HTTP", "allow")
            .env("NO_PROXY", "127.0.0.1");
        c
    }

    /// Wherever the room ends, the run stops there, says so, and is gone on
    /// with: nothing fails, nothing begins anew.
    #[test]
    fn a_run_whose_disk_is_full_is_held_and_goes_on() {
        let (url, came) = shop();
        let dir = folder("held", PAYS, &url);
        let mut held = 0;
        for blocks in 0..9 {
            came.lock().unwrap().clear();
            let journal = dir.join(format!("r{blocks}.jsonl"));
            let (code, said) = run(with_room(blocks, ""), &dir, &journal);
            if said.contains("waiting for a human") {
                continue;
            }
            assert_eq!(code, Some(1), "{blocks}: {said}");
            assert!(!said.contains("panicked"), "{said}");
            if said.contains("-- held: ") {
                held += 1;
                let all = String::from_utf8_lossy(&std::fs::read(&journal).unwrap()).into_owned();
                assert!(!all.contains("\"run.failed\""), "{all}");
            }
            let (_, said) = run(leash(), &dir, &journal);
            assert!(said.contains("waiting for a human"), "{blocks}: {said}");
            assert_eq!(many(&events(&journal), "run.started"), 1);
            once_each(&came, &["/pay/1", "/pay/2"]);
        }
        assert!(held >= 3, "only {held} runs were held");
    }

    struct Server(std::process::Child, String);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn serve(mut c: Command, dir: &Path) -> Server {
        let port = support_port::free_port();
        let child = (c.args(["serve", dir.to_str().unwrap(), "--runs"]))
            .args([dir.join("runs").to_str().unwrap(), "--port"])
            .arg(port.to_string())
            .env("LEASH_SWEEP_SECS", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let s = Server(child, format!("http://127.0.0.1:{port}"));
        until("the server answers", || {
            call(&s, "GET", "/health", None).is_some_and(|(c, _, _)| c == 200)
        });
        s
    }

    fn until(what: &str, mut is: impl FnMut() -> bool) {
        let began = Instant::now();
        while !is() {
            assert!(began.elapsed() < Duration::from_secs(60), "never: {what}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Its status, when to come back, and what it says.
    fn call(
        s: &Server,
        how: &str,
        path: &str,
        body: Option<Value>,
    ) -> Option<(u16, String, Value)> {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(20))
            .build();
        let r = agent.request(how, &format!("{}{path}", s.1));
        let r = match body {
            Some(b) => r.send_string(&b.to_string()),
            None => r.call(),
        };
        let r = match r {
            Ok(r) | Err(ureq::Error::Status(_, r)) => r,
            Err(_) => return None,
        };
        let later = r.header("retry-after").unwrap_or("").to_string();
        let code = r.status();
        let said = r.into_string().unwrap_or_default();
        Some((
            code,
            later,
            serde_json::from_str(&said).unwrap_or(Value::Null),
        ))
    }

    /// A server whose disk is full takes no run that it could not write down,
    /// leaves those it has where they are, and says both.
    #[test]
    fn a_server_whose_disk_is_full_says_so_and_loses_nothing() {
        let (url, came) = shop();
        let dir = folder("server", PAYS, &url);
        let begin = json!({"workflow": "main", "as": "owner", "inputs": {"id": "c1"}});
        {
            let s = serve(with_room(0, ""), &dir);
            let (code, later, said) = call(&s, "POST", "/runs", Some(begin.clone())).unwrap();
            assert_eq!((code, later.as_str()), (503, "30"), "{said}");
            let said = said["error"].as_str().unwrap().to_string();
            assert!(said.contains("nothing was done"), "{said}");
            // The names of its files are nobody's business.
            assert!(!said.contains("runs/"), "{said}");
        }
        assert!(came.lock().unwrap().is_empty());
        let id = {
            // Room for its first lines, and not for the last.
            let s = serve(with_room(5, ""), &dir);
            let (code, _, said) = call(&s, "POST", "/runs", Some(begin)).unwrap();
            assert!(code < 300, "{code}: {said}");
            let id = said["id"].as_str().unwrap().to_string();
            until("the run is held", || {
                let (_, _, said) = call(&s, "GET", &format!("/runs/{id}"), None).unwrap();
                said["held_up"].is_string()
            });
            id
        };
        let s = serve(leash(), &dir);
        until("the run waits for its answer", || {
            let (_, _, said) = call(&s, "GET", &format!("/runs/{id}"), None).unwrap();
            assert!(said["state"] != "failed", "{said}");
            said["state"] == "waiting" && said["held_up"].is_null()
        });
        once_each(&came, &["/pay/1", "/pay/2"]);
        let all = events(&dir.join("runs").join(format!("{id}.jsonl")));
        assert_eq!(many(&all, "run.started"), 1);
    }

    /// A shell gives a process few files to open, and lets it ask for more:
    /// the server does, and serves more callers at once than it began with.
    #[test]
    fn a_server_asks_for_the_files_it_may_open() {
        let dir = folder("files", PAYS, "http://127.0.0.1:9");
        let mut c = Command::new("sh");
        c.args(["-c", "ulimit -Sn 48; exec \"$0\" \"$@\""]);
        c.arg(env!("CARGO_BIN_EXE_leash"));
        let s = serve(c, &dir);
        let at = s.1.trim_start_matches("http://").to_string();
        let open: Vec<_> = (0..90)
            .map(|_| std::net::TcpStream::connect(&at).unwrap())
            .collect();
        let (code, _, _) = call(&s, "GET", "/runs?as=owner", None).expect("no answer");
        assert_eq!(code, 200);
        drop(open);
    }
    /// What the ids of asked runs are made from is kept, or nothing begins:
    /// with one of the process alone, a request sent again after a restart
    /// began a second run, and paid again.
    #[test]
    fn a_request_sent_again_finds_its_run_after_a_restart() {
        let (url, came) = shop();
        let dir = folder("secret", PAYS, &url);
        let begin =
            json!({"workflow": "main", "as": "owner", "inputs": {"id": "c1"}, "key": "k-1"});
        let runs = dir.join("runs");
        // A folder in its place: it cannot be read.
        std::fs::create_dir_all(runs.join(".server-secret")).unwrap();
        {
            let s = serve(leash(), &dir);
            let (code, _, said) = call(&s, "POST", "/runs", Some(begin.clone())).unwrap();
            assert!(code >= 500, "{code}: {said}");
            assert!(came.lock().unwrap().is_empty());
        }
        std::fs::remove_dir(runs.join(".server-secret")).unwrap();
        // Cut off as it was written, on a disk that was full.
        std::fs::write(runs.join(".server-secret"), "").unwrap();
        let ids: BTreeSet<String> = (0..2)
            .map(|_| {
                let s = serve(leash(), &dir);
                let (code, _, said) = call(&s, "POST", "/runs", Some(begin.clone())).unwrap();
                assert!(code < 300, "{code}: {said}");
                said["id"].as_str().unwrap().to_string()
            })
            .collect();
        assert_eq!(ids.len(), 1, "{ids:?}");
        let kept = std::fs::read_to_string(runs.join(".server-secret")).unwrap();
        assert_eq!(kept.len(), 64);
    }

    /// A moment of a schedule that finds the disk full waits for room.
    #[test]
    #[cfg(target_os = "linux")]
    fn a_scheduled_run_begins_once_there_is_room() {
        if Command::new("prlimit").arg("--version").output().is_err() {
            return;
        }
        let dir = folder(
            "schedule",
            r#"
use roles { owner }
workflow wakes() -> Text {
  schedule at start as owner
  access { run: [owner] }
  return "awake"
}
"#,
            "",
        );
        let mut c = Command::new("sh");
        c.args(["-c", "trap '' XFSZ; ulimit -Sf 0; exec \"$0\" \"$@\""]);
        c.arg(env!("CARGO_BIN_EXE_leash"));
        let s = serve(c, &dir);
        let runs = || {
            let (code, _, said) = call(&s, "GET", "/runs?as=owner", None).unwrap();
            assert_eq!(code, 200, "{said}");
            said["runs"].as_array().unwrap().clone()
        };
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(runs().len(), 0);
        let freed = Command::new("prlimit")
            .args([
                "--pid",
                &s.0.id().to_string(),
                "--fsize=unlimited:unlimited",
            ])
            .status()
            .unwrap();
        assert!(freed.success());
        until("the scheduled run is done", || {
            runs().iter().any(|r| r["state"] == "done")
        });
        assert_eq!(runs().len(), 1);
    }
}
