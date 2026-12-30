//! The power goes, at each change of a file that a run or a server makes. What
//! was flushed is there when the machine starts again; what was not may be
//! gone, or be there in part. Whatever it is, nothing is paid under a second
//! key, nothing that was promised is missing, and the run ends as it would
//! have.
//!
//! `tests/stand_in/power.c` keeps what the disk is sure to hold and stops
//! every process of the machine at the change it is told.
#![cfg(target_os = "linux")]

mod support_port;

use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What was paid, by what it was for: the number the run gave it, and the
/// idempotency key.
type Paid = Arc<Mutex<BTreeMap<String, BTreeSet<(String, String)>>>>;

fn shop() -> (String, Paid) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let paid = Paid::default();
    let kept = paid.clone();
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let mut r = BufReader::new(c);
            let (mut first, mut key, mut len) = (String::new(), String::new(), 0);
            // One whose sender was gone before it had said anything.
            if !matches!(r.read_line(&mut first), Ok(n) if n > 0) {
                continue;
            }
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                    break;
                }
                let (name, v) = h.trim().split_once(':').unwrap_or(("", ""));
                match name.to_ascii_lowercase().as_str() {
                    "content-length" => len = v.trim().parse().unwrap(),
                    "idempotency-key" => key = v.trim().to_string(),
                    _ => {}
                }
            }
            let _ = r.read_exact(&mut vec![0; len]);
            let mut parts = first.split(' ').nth(1).unwrap_or("").split('/').skip(2);
            let (what, of) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            let mut kept = kept.lock().unwrap();
            let one = kept.entry(what.to_string()).or_default();
            one.insert((of.to_string(), key));
            drop(kept);
            let _ = r.get_mut().write_all(
                b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 11\r\nconnection: close\r\n\r\n{\"ok\":true}",
            );
        }
    });
    (url, paid)
}

/// How much of what was not flushed is there all the same.
#[derive(Clone, Copy, Debug)]
enum Left {
    /// Nothing: not a line, not a name.
    Nothing,
    /// The names are there, and the first half of what was written.
    Half,
    /// The names are there, and zeros where something was written.
    Zeros,
    /// All of it: the process was stopped, and the machine was not.
    All,
}

/// A folder on the disk of a machine whose power goes.
struct Disk {
    at: PathBuf,
    store: PathBuf,
}

impl Disk {
    fn new(place: &Path) -> Disk {
        let d = Disk {
            at: place.join("disk"),
            store: place.join("store"),
        };
        for x in [&d.at, &d.store] {
            let _ = std::fs::remove_dir_all(x);
            std::fs::create_dir_all(x).unwrap();
        }
        d
    }

    /// The binary, on this machine: its power goes at that change.
    fn on(&self, mut c: Command, lib: &Path, cut: u64) -> Command {
        c.env("LD_PRELOAD", lib)
            .env("POWER_DIR", &self.at)
            .env("POWER_STORE", &self.store)
            .env("POWER_AT", cut.to_string());
        c
    }

    /// Where the power went, or nothing where all was over before.
    fn cut(&self) -> Option<String> {
        std::fs::read_to_string(self.store.join("cut")).ok()
    }

    fn number(&self, m: &std::fs::Metadata) -> String {
        use std::os::unix::fs::MetadataExt;
        let of = self.store.join(format!("g-{}", m.ino()));
        let of = std::fs::read_to_string(of).unwrap_or_else(|_| "0".into());
        format!("{}.{of}", m.ino())
    }

    fn flushed(&self, number: &str) -> Vec<u8> {
        std::fs::read(self.store.join(format!("f-{number}"))).unwrap_or_default()
    }

    /// What the machine finds when it starts again.
    fn after(&self, left: Left, to: &Path) {
        let _ = std::fs::remove_dir_all(to);
        match left {
            Left::Nothing => {
                let top = self.number(&std::fs::metadata(&self.at).unwrap());
                self.sure(&top, to);
            }
            _ => self.likely(&self.at, left, to),
        }
    }

    fn sure(&self, number: &str, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        let names = std::fs::read_to_string(self.store.join(format!("d-{number}")));
        for l in names.unwrap_or_default().lines() {
            let mut of = l.splitn(3, ' ');
            let (n, kind, name) = (of.next().unwrap(), of.next().unwrap(), of.next().unwrap());
            match kind {
                "d" => self.sure(n, &to.join(name)),
                _ => aged(&to.join(name), &self.flushed(n)),
            }
        }
    }

    fn likely(&self, from: &Path, left: Left, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let (m, to) = (e.metadata().unwrap(), to.join(e.file_name()));
            if m.is_dir() {
                self.likely(&e.path(), left, &to);
                continue;
            }
            let now = std::fs::read(e.path()).unwrap();
            let mut there = self.flushed(&self.number(&m));
            if !now.starts_with(&there) {
                there.clear();
            }
            let more = &now[there.len()..];
            match left {
                Left::Half => there.extend(&more[..more.len() / 2]),
                Left::All => there = now,
                _ => there.resize(now.len(), 0),
            }
            aged(&to, &there);
        }
    }
}

/// A file of before the power went: a machine takes a while to start again.
fn aged(path: &Path, text: &[u8]) {
    std::fs::write(path, text).unwrap();
    let f = std::fs::File::options().write(true).open(path).unwrap();
    f.set_modified(std::time::SystemTime::now() - Duration::from_secs(60))
        .unwrap();
}

fn place(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-power-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The machine, made of `tests/stand_in/power.c`.
fn machine(d: &Path) -> PathBuf {
    let lib = d.join("power.so");
    let src = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/stand_in/power.c");
    let made = Command::new("cc")
        .args(["-shared", "-fPIC", "-O1", "-o"])
        .arg(&lib)
        .args([src, "-ldl", "-lpthread"])
        .status();
    assert!(made.unwrap().success(), "{src} does not compile");
    lib
}

fn leash() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
    c.env("LEASH_PLAIN_HTTP", "allow")
        .env("NO_PROXY", "127.0.0.1")
        .env("LEASH_TOKEN", "t")
        .env("LEASH_SWEEP_SECS", "1")
        .env_remove("LD_PRELOAD")
        .stdin(Stdio::null());
    c
}

/// Until no process has this folder in its words: a run that another began
/// goes on in a process of its own.
fn over(dir: &Path) {
    let dir = format!("{}/", dir.display());
    let until = Instant::now() + Duration::from_secs(60);
    while Instant::now() < until {
        let all = std::fs::read_dir("/proc").unwrap().flatten();
        let mut said = all.filter_map(|p| std::fs::read(p.path().join("cmdline")).ok());
        if !said.any(|c| String::from_utf8_lossy(&c).contains(&dir)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("something still runs in {dir}");
}

/// Each was paid, and under one number and one key.
fn once_each(paid: &Paid, whats: &[&str], when: &str) {
    let paid = paid.lock().unwrap();
    for (what, how) in paid.iter() {
        assert_eq!(how.len(), 1, "{when}: `{what}` paid {how:?}");
    }
    let all: Vec<&str> = paid.keys().map(String::as_str).collect();
    assert_eq!(all, whats, "{when}");
}

fn intact(program: &Path, runs: &Path, when: &str) {
    for e in std::fs::read_dir(runs).unwrap().flatten() {
        if e.path().extension().is_some_and(|x| x == "jsonl") {
            let a = (leash().arg("audit").arg(program).arg(e.path()))
                .arg("--verify")
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&a.stdout).into_owned();
            let whole = said.contains("chain: intact") && !said.contains("CUT SHORT");
            assert!(whole, "{when}: {}: {said}", e.path().display());
        }
    }
}

const RUN: &str = r#"
use roles { owner }
type Got { ok: Bool }
type Item { id: Text  round: Int }
api shop { url: "SHOP"
  tool pay(what: Text, of: Text) -> Got once post "/pay/{what}/{of}" "Pays."
}
queue jobs: Item by id
lock till
main(id: Text, round: Int = 1) -> Text {
  access { run: [owner] }
  let of = uuid()
  call pay(what: "a{round}", of: of) -> a: Got
  add jobs Item { id: "{round}-{of}"  round: round }
  for j in jobs.ready limit 1 {
    call pay(what: "b{j.round}", of: j.id) -> b: Got
    close jobs j done
  }
  hold till { call pay(what: "c{round}", of: of) -> c: Got }
  if round < 2 { begin again(id: id, round: round + 1) }
  return "ok"
}
"#;

/// A run from a terminal that goes over into a second one, in the background:
/// the power goes at every one of its changes, and the same command goes on.
#[test]
fn a_run_goes_on_after_a_power_cut_and_pays_nothing_twice() {
    let d = place("run");
    let lib = machine(&d);
    const LANES: u64 = 4;
    let most = std::thread::scope(|s| {
        let lanes: Vec<_> = (0..LANES)
            .map(|lane| {
                let (d, lib) = (d.join(lane.to_string()), &lib);
                s.spawn(move || {
                    let (url, paid) = shop();
                    let program = d.join("p");
                    std::fs::create_dir_all(&program).unwrap();
                    std::fs::write(program.join("main.leash"), RUN.replace("SHOP", &url)).unwrap();
                    let play = |c: Command, runs: &Path, journal: &str| {
                        let mut c = c;
                        c.arg("run").arg(&program).args(["--as", "owner"]);
                        let out = (c.arg("--journal").arg(runs.join(journal)))
                            .arg("id=c1")
                            .output();
                        over(runs);
                        out.unwrap()
                    };
                    for cut in (lane + 1..).step_by(LANES as usize) {
                        let disk = Disk::new(&d);
                        paid.lock().unwrap().clear();
                        play(disk.on(leash(), lib, cut), &disk.at, "r.jsonl");
                        let Some(what) = disk.cut() else {
                            return cut;
                        };
                        let before = paid.lock().unwrap().clone();
                        // Every way for some cuts, one way for the others.
                        let ways = [Left::Nothing, Left::Half, Left::Zeros];
                        for (n, left) in ways.into_iter().enumerate() {
                            if n > 0 && (cut / LANES) % 2 != n as u64 - 1 {
                                continue;
                            }
                            let when = format!("cut at {what}, {left:?} left");
                            let runs = d.join("after");
                            disk.after(left, &runs);
                            *paid.lock().unwrap() = before.clone();
                            let out = play(leash(), &runs, "r.jsonl");
                            let said = [out.stdout, out.stderr].concat();
                            let said = String::from_utf8_lossy(&said).into_owned();
                            assert!(out.status.success(), "{when}: {said}");
                            // The second run, where it had begun: gone on with
                            // as any that was cut off.
                            for e in std::fs::read_dir(&runs).unwrap().flatten() {
                                let name = e.file_name().to_string_lossy().to_string();
                                let ends = std::fs::read_to_string(e.path())
                                    .is_ok_and(|t| t.contains("\"kind\":\"run.done\""));
                                if name.ends_with(".jsonl") && !ends {
                                    let mut c = leash();
                                    c.arg("run").arg(&program).args(["--as", "owner"]);
                                    let out = c.arg("--journal").arg(e.path()).output().unwrap();
                                    let said = String::from_utf8_lossy(&out.stderr).into_owned();
                                    assert!(out.status.success(), "{when}: {name}: {said}");
                                }
                            }
                            once_each(&paid, &["a1", "a2", "b1", "b2", "c1", "c2"], &when);
                            intact(&program, &runs, &when);
                        }
                    }
                    unreachable!()
                })
            })
            .collect();
        lanes.into_iter().map(|l| l.join().unwrap()).max().unwrap()
    });
    assert!(most > 100, "only {most} changes: is the machine there?");
    let _ = std::fs::remove_dir_all(&d);
}

const WRITES: &str = r#"
use roles { owner }
use tools { write_file, edit_file, append_file, move_file, delete_file }
type Got { ok: Bool }
api shop { url: "SHOP"
  tool pay(what: Text, of: Text) -> Got once post "/pay/{what}/{of}" "Pays."
}
main(id: Text) -> Text {
  access { run: [owner] }
  call write_file(path: "out/{id}/draft.md", text: "one two three four") -> a: Text
  call edit_file(path: "out/{id}/draft.md", old_text: "two", new_text: "2") -> b: Text
  for i in range(1, 2) {
    call append_file(path: "out/{id}/log.md", text: "- one more line\n") -> c: Text
  }
  call write_file(path: "out/{id}/old.md", text: "old") -> o: Text
  call delete_file(path: "out/{id}/old.md") -> r: Text
  call move_file(from: "out/{id}/draft.md", to: "out/{id}/kept/letter.md") -> e: Text
  call pay(what: "a", of: id) -> g: Got
  return "ok"
}
"#;

/// What a run wrote is there where its record says so, and an edit whose
/// answer was lost is not made a second time.
#[test]
fn a_file_that_a_run_wrote_is_whole_after_a_power_cut() {
    let d = place("files");
    let lib = machine(&d);
    let (url, paid) = shop();
    let text = WRITES.replace("SHOP", &url);
    let play = |c: Command, at: &Path| {
        std::fs::write(at.join("main.leash"), &text).unwrap();
        let mut c = c;
        c.arg("run").arg(at).args(["--as", "owner"]);
        c.arg("--journal").arg(at.join("runs/r.jsonl")).arg("id=c1");
        c.output().unwrap()
    };
    for cut in 1.. {
        let disk = Disk::new(&d);
        paid.lock().unwrap().clear();
        play(disk.on(leash(), &lib, cut), &disk.at);
        let Some(what) = disk.cut() else {
            assert!(cut > 30, "only {cut} changes: is the machine there?");
            break;
        };
        let before = paid.lock().unwrap().clone();
        for left in [Left::Nothing, Left::Half, Left::Zeros, Left::All] {
            let when = format!("cut at {what}, {left:?} left");
            let at = d.join("after");
            disk.after(left, &at);
            *paid.lock().unwrap() = before.clone();
            let out = play(leash(), &at);
            let said = String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned();
            assert!(out.status.success(), "{when}: {said}");
            let read = |p: &str| std::fs::read_to_string(at.join("out/c1").join(p));
            let letter = read("kept/letter.md").unwrap_or_else(|e| panic!("{when}: {e}"));
            assert_eq!(letter, "one 2 three four", "{when}");
            let log = read("log.md").unwrap_or_else(|e| panic!("{when}: {e}"));
            let both = "- one more line\n".repeat(2);
            assert_eq!(log, both, "{when}");
            assert!(read("old.md").is_err(), "{when}: `old.md` is there");
            once_each(&paid, &["a"], &when);
        }
    }
    let _ = std::fs::remove_dir_all(&d);
}

const SERVED: &str = r#"
use roles { owner }
type Got { ok: Bool }
type Order { id: Text }
signal order: Order
signal go: Order
api shop { url: "SHOP"
  tool pay(what: Text, of: Text) -> Got once post "/pay/{what}/{of}" "Pays."
}
main(id: Text) -> Text {
  access { run: [owner] }
  let of = uuid()
  call pay(what: "a", of: of) -> a: Got
  wait for signal go where g.id == id timeout 1h -> g
  call pay(what: "b", of: of) -> b: Got
  return "ok"
}
workflow taken(o: Order) -> Text {
  on signal order as owner
  access { run: [owner] }
  let of = uuid()
  call pay(what: "o", of: of) -> a: Got
  spawn small(id: o.id) -> s
  return "ok"
}
workflow small(id: Text) -> Text {
  access { run: [owner] }
  let of = uuid()
  call pay(what: "s", of: of) -> a: Got
  return "ok"
}
"#;

struct Server(Child, String);

impl Server {
    fn begin(mut c: Command, program: &Path, runs: &Path) -> Server {
        let port = support_port::free_port();
        c.arg("serve").arg(program).arg("--runs").arg(runs);
        c.args(["--port", &port.to_string()]);
        let child = c.stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        let mut s = Server(child.unwrap(), format!("http://127.0.0.1:{port}"));
        for _ in 0..2000 {
            if !s.lives() || s.ask("GET", "/health", None, "").0 == 200 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        s
    }

    fn lives(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(None))
    }

    fn ask(&self, how: &str, path: &str, body: Option<Value>, key: &str) -> (u16, Value) {
        let mut r = ureq::request(how, &format!("{}{path}", self.1))
            .timeout(Duration::from_secs(20))
            .set("Authorization", "Bearer t");
        if !key.is_empty() {
            r = r.set("Idempotency-Key", key);
        }
        let got = match body {
            Some(b) => r.send_json(b),
            None => r.call(),
        };
        match got {
            Ok(r) | Err(ureq::Error::Status(_, r)) => {
                (r.status(), r.into_json().unwrap_or(Value::Null))
            }
            Err(_) => (0, Value::Null),
        }
    }

    /// Whether that came about before the server was gone.
    fn until(&mut self, mut f: impl FnMut(&Server) -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(30);
        while self.lives() && Instant::now() < end {
            if f(self) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// What a client asks, each under a name of its own, and what it was answered
/// so far: after the server is back it asks again only what had no answer.
/// Whether all came about.
fn client(s: &mut Server, told: &mut BTreeMap<&'static str, Value>) -> bool {
    let run = json!({"workflow": "main", "as": "owner", "inputs": {"id": "x"}});
    let sig =
        |n: &str, id: &str| json!({"signal": n, "value": {"id": "x"}, "as": "owner", "id": id});
    for (name, path, body) in [
        ("run", "/runs", run),
        ("order", "/signals", sig("order", "e1")),
        ("go", "/signals", sig("go", "e2")),
    ] {
        if told.contains_key(name) {
            continue;
        }
        let key = if name == "run" { "one" } else { "" };
        let mut got = Value::Null;
        let taken = s.until(|s| {
            let (code, v) = s.ask("POST", path, Some(body.clone()), key);
            got = v;
            (200..300).contains(&code)
        });
        if !taken {
            return false;
        }
        told.insert(name, got);
    }
    let id = told["run"]["id"].as_str().unwrap().to_string();
    s.until(|s| {
        let mine = s.ask("GET", &format!("/runs/{id}"), None, "").1;
        let all = s.ask("GET", "/runs", None, "").1;
        let all = all["runs"].as_array().or(all.as_array());
        let done = |v: &Vec<Value>| v.len() == 3 && v.iter().all(|r| r["state"] == "done");
        mine["state"] == "done" && all.is_some_and(done)
    })
}

/// What a server answered with a 2xx is there after the power went: the run it
/// accepted, the signals it took, and what they begin. What it did not answer
/// is asked again, and is done once.
#[test]
fn a_server_loses_nothing_it_said_yes_to() {
    let d = place("server");
    let lib = machine(&d);
    const LANES: u64 = 4;
    // One change in so many: all of them take minutes.
    const EACH: u64 = 5;
    let most = std::thread::scope(|s| {
        let lanes: Vec<_> = (0..LANES)
            .map(|lane| {
                let (d, lib) = (d.join(lane.to_string()), &lib);
                s.spawn(move || {
                    let (url, paid) = shop();
                    let program = d.join("p");
                    std::fs::create_dir_all(&program).unwrap();
                    std::fs::write(program.join("main.leash"), SERVED.replace("SHOP", &url))
                        .unwrap();
                    for cut in (lane * EACH + 1..).step_by((LANES * EACH) as usize) {
                        let disk = Disk::new(&d);
                        paid.lock().unwrap().clear();
                        let mut told = BTreeMap::new();
                        {
                            let on = disk.on(leash(), lib, cut);
                            let mut s = Server::begin(on, &program, &disk.at);
                            client(&mut s, &mut told);
                        }
                        let Some(what) = disk.cut() else {
                            return cut;
                        };
                        let before = paid.lock().unwrap().clone();
                        for left in [Left::Nothing, Left::Half] {
                            let had: Vec<_> = told.keys().collect();
                            let when = format!("cut at {what}, {left:?} left, answered {had:?}");
                            let runs = d.join("after");
                            disk.after(left, &runs);
                            *paid.lock().unwrap() = before.clone();
                            let mut told = told.clone();
                            let mut s = Server::begin(leash(), &program, &runs);
                            let all = client(&mut s, &mut told);
                            let now = s.ask("GET", "/runs", None, "").1;
                            assert!(all, "{when}: {now}");
                            drop(s);
                            once_each(&paid, &["a", "b", "o", "s"], &when);
                            intact(&program, &runs, &when);
                        }
                    }
                    unreachable!()
                })
            })
            .collect();
        lanes.into_iter().map(|l| l.join().unwrap()).max().unwrap()
    });
    assert!(most > 100, "only {most} changes: is the machine there?");
    let _ = std::fs::remove_dir_all(&d);
}
