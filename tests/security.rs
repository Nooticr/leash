//! The engine's own security: what it fetches, what it keeps, what it
//! sends, and who may reach it. Stand-ins for the hub and for services are
//! a few lines of sockets; no model, no key, no network beyond this machine.

mod support_port;

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The tests set variables of the process: one at a time.
static ENV: Mutex<()> = Mutex::new(());

fn alone() -> std::sync::MutexGuard<'static, ()> {
    ENV.lock().unwrap_or_else(|e| e.into_inner())
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("leash-security-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A request as the stand-ins see it.
#[derive(Clone, Debug)]
struct Seen {
    first: String,
    headers: HashMap<String, String>,
}

/// A server that answers each request with what `answer` makes of it:
/// (status, extra headers, body).
fn stand_in(
    answer: impl Fn(&Seen) -> (u16, Vec<(String, String)>, Vec<u8>) + Send + 'static,
) -> (String, Arc<Mutex<Vec<Seen>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen = Arc::new(Mutex::new(vec![]));
    let sink = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut first = String::new();
            if reader.read_line(&mut first).unwrap_or(0) == 0 {
                continue;
            }
            let mut headers = HashMap::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                if let Some((k, v)) = line.split_once(':') {
                    headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                }
            }
            let length: usize = headers
                .get("content-length")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let mut body = vec![0u8; length];
            let _ = reader.read_exact(&mut body);
            let req = Seen {
                first: first.trim().to_string(),
                headers,
            };
            sink.lock().unwrap().push(req.clone());
            let (code, extra, reply) = answer(&req);
            let mut out = &stream;
            let mut head = format!(
                "HTTP/1.1 {code} X\r\ncontent-length: {}\r\nconnection: close\r\n",
                reply.len()
            );
            for (k, v) in extra {
                head.push_str(&format!("{k}: {v}\r\n"));
            }
            let _ = write!(out, "{head}\r\n");
            let _ = out.write_all(&reply);
        }
    });
    (url, seen)
}

fn path_of(req: &Seen) -> String {
    req.first
        .split_whitespace()
        .nth(1)
        .unwrap_or_default()
        .to_string()
}

// ---- what is fetched ----

const REVISION: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER_REVISION: &str = "fedcba9876543210fedcba9876543210fedcba98";

/// The models of the hub are fetched at the commit the listing was read at,
/// and kept only if they are what the hub says they are.
#[test]
fn a_model_is_held_to_the_checksum_the_hub_keeps() {
    let _alone = alone();
    let good = b"GGUF the real weights".to_vec();
    let listing = {
        let good = good.clone();
        json!({"sha": REVISION, "siblings": [
            {"rfilename": "README.md", "size": 3},
            {"rfilename": "tiny-q4_k_m.gguf", "size": good.len(),
             "lfs": {"sha256": sha256(&good), "size": good.len(), "pointerSize": 134}},
            {"rfilename": "forged-q4_k_m.gguf", "size": good.len(),
             "lfs": {"sha256": sha256(b"something else"), "size": good.len(), "pointerSize": 134}},
            {"rfilename": "plain-q5.gguf"},
        ]})
        .to_string()
    };
    let (hub, seen) = stand_in(move |req| {
        let path = path_of(req);
        if path.starts_with("/api/models/") {
            (200, vec![], listing.clone().into_bytes())
        } else {
            (200, vec![], b"GGUF the real weights".to_vec())
        }
    });
    let cache = scratch("hub-cache");
    std::env::set_var("LEASH_HUB_URL", &hub);
    std::env::set_var("LEASH_MODELS", &cache);

    let path = leash::hub::download("someone/tiny-GGUF", "tiny-q4_k_m").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), good);
    {
        let all = seen.lock().unwrap();
        let listed = all
            .iter()
            .find(|r| path_of(r).starts_with("/api/"))
            .unwrap();
        assert!(
            path_of(listed).contains("blobs=true"),
            "{}",
            path_of(listed)
        );
        // At the commit the listing was read at, not at `main`.
        let fetched = all
            .iter()
            .find(|r| path_of(r).contains("/resolve/"))
            .unwrap();
        assert_eq!(
            path_of(fetched),
            format!("/someone/tiny-GGUF/resolve/{REVISION}/tiny-q4_k_m.gguf")
        );
    }

    // A file that is not what the hub lists is not kept, nor handed on.
    let why = leash::hub::download("someone/tiny-GGUF", "forged").unwrap_err();
    assert!(
        why.contains("checksum") && why.contains("Nothing of it was kept"),
        "{why}"
    );
    let left: Vec<String> = std::fs::read_dir(cache.join("someone/tiny-GGUF"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(
        left,
        ["tiny-q4_k_m.gguf"],
        "nothing of the forged file stays: {left:?}"
    );

    // A mirror that lists no checksum is taken as it comes, and said so; the
    // hub itself is not (see `hub.rs`).
    let loose = leash::hub::download("someone/tiny-GGUF", "plain-q5").unwrap();
    assert!(std::fs::metadata(loose).is_ok());
}

/// `models.lock`: the file, the commit and the checksum of each model, read
/// at every run.
#[test]
fn a_locked_model_is_the_one_that_was_looked_at() {
    let _alone = alone();
    let content = Arc::new(Mutex::new(b"GGUF version one".to_vec()));
    let revision = Arc::new(Mutex::new(REVISION.to_string()));
    let (hub, seen) = {
        let (content, revision) = (content.clone(), revision.clone());
        stand_in(move |req| {
            let path = path_of(req);
            let bytes = content.lock().unwrap().clone();
            if path.starts_with("/api/models/") {
                let listing = json!({"sha": *revision.lock().unwrap(), "siblings": [
                    {"rfilename": "m-q4.gguf", "size": bytes.len(),
                     "lfs": {"sha256": sha256(&bytes), "size": bytes.len(), "pointerSize": 134}},
                ]});
                (200, vec![], listing.to_string().into_bytes())
            } else {
                (200, vec![], bytes)
            }
        })
    };
    std::env::set_var("LEASH_HUB_URL", &hub);
    let dir = scratch("lock-program");

    // Locked: from the listing alone, nothing downloaded.
    let (key, entry) = leash::hub::lock_entry("someone/m-GGUF", "q4").unwrap();
    assert_eq!(key, "someone/m-GGUF::q4");
    assert_eq!(entry.revision, REVISION);
    assert_eq!(entry.file, "m-q4.gguf");
    let mut lock = leash::hub::Lock::default();
    lock.0.insert(key, entry.clone());
    lock.write(&dir).unwrap();
    assert_eq!(leash::hub::Lock::read(&dir).unwrap(), Some(lock));
    assert!(!seen
        .lock()
        .unwrap()
        .iter()
        .any(|r| path_of(r).contains("/resolve/")));

    // A run on a fresh cache fetches the locked commit, and does not ask for
    // a listing: the lock says which file.
    std::env::set_var("LEASH_MODELS", scratch("lock-cache-1"));
    let asked = seen.lock().unwrap().len();
    let path = leash::hub::download_in("someone/m-GGUF", "q4", Some(&dir)).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"GGUF version one");
    {
        let all = seen.lock().unwrap();
        assert_eq!(all.len(), asked + 1, "{:?}", &all[asked..]);
        assert_eq!(
            path_of(&all[asked]),
            format!("/someone/m-GGUF/resolve/{REVISION}/m-q4.gguf")
        );
    }

    // The repository changes under the program: another commit, other
    // bytes. The lock does not follow it.
    *content.lock().unwrap() = b"GGUF version TWO!".to_vec();
    *revision.lock().unwrap() = OTHER_REVISION.to_string();
    std::env::set_var("LEASH_MODELS", scratch("lock-cache-2"));
    let why = leash::hub::download_in("someone/m-GGUF", "q4", Some(&dir)).unwrap_err();
    assert!(
        why.contains("bytes came") || why.contains("not the file that was asked for"),
        "{why}"
    );
    assert!(!scratch_has_model("lock-cache-2"));
    // Without the lock, the program would have taken it.
    let path = leash::hub::download("someone/m-GGUF", "q4").unwrap();
    assert_eq!(std::fs::read(path).unwrap(), b"GGUF version TWO!");

    // A cache that holds another file under the locked name is not trusted.
    let cache = scratch("lock-cache-3");
    std::env::set_var("LEASH_MODELS", &cache);
    std::fs::create_dir_all(cache.join("someone/m-GGUF")).unwrap();
    std::fs::write(cache.join("someone/m-GGUF/m-q4.gguf"), b"GGUF version one").unwrap();
    // (the right bytes: kept, and no request is made for them)
    let before = seen.lock().unwrap().len();
    leash::hub::download_in("someone/m-GGUF", "q4", Some(&dir)).unwrap();
    assert_eq!(seen.lock().unwrap().len(), before);
    std::fs::write(cache.join("someone/m-GGUF/m-q4.gguf"), b"GGUF tampered!!!").unwrap();
    assert!(leash::hub::download_in("someone/m-GGUF", "q4", Some(&dir)).is_err());

    // A model the lock does not name was let in after it was written.
    let why = leash::hub::download_in("someone/other-GGUF", "q4", Some(&dir)).unwrap_err();
    assert!(
        why.contains("no entry") && why.contains("leash models lock"),
        "{why}"
    );

    // A lock that was edited into nonsense is refused, not skipped.
    std::fs::write(
        dir.join("models.lock"),
        r#"{"models": {"a::b": {"file": "../x", "revision": "main", "sha256": "z", "size": 1}}}"#,
    )
    .unwrap();
    assert!(leash::hub::Lock::read(&dir).is_err());
}

fn scratch_has_model(name: &str) -> bool {
    let dir = std::env::temp_dir()
        .join(format!("leash-security-{}", std::process::id()))
        .join(name);
    fn any(dir: &std::path::Path) -> bool {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| {
                let p = e.path();
                if p.is_dir() {
                    // The notes of what was checked are not models.
                    !p.ends_with(".checked") && any(&p)
                } else {
                    true
                }
            })
    }
    any(&dir)
}

// ---- what is sent ----

fn api_program(url: &str, body: &str) -> Program {
    let src = format!(
        r#"
api crm {{
  url: "{url}"
  key: SECURITY_TEST_CRM_TOKEN
  timeout: 5s
  tool find(id: Text) -> Text get "/contacts/{{id}}" "Find a contact."
}}
use roles {{ owner }}
workflow main(id: Text) -> Text {{
  on fail {{ retry 0 then notify owner "x" then abort }}
{body}
}}"#
    );
    Program::parse(&src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn play(p: &Program, id: &str, journal: Option<&std::path::Path>) -> Outcome {
    let mut e = Engine::live(p);
    if let Some(j) = journal {
        e = e.journal(j.to_str().unwrap());
    }
    e.run(None, &json!({"id": id}), &json!({}), "owner")
        .unwrap()
        .outcome
}

fn failed(o: Outcome) -> String {
    match o {
        Outcome::Failed(m) => m,
        other => panic!("expected a failure, got {other:?}"),
    }
}

#[test]
fn a_key_is_not_followed_by_a_redirect() {
    let _alone = alone();
    std::env::set_var("SECURITY_TEST_CRM_TOKEN", "tok-redirect-0123456789");
    // Where the redirect points: a service that must never see the key.
    let (elsewhere, got) = stand_in(|_| (200, vec![], br#""stolen""#.to_vec()));
    let target = format!("{elsewhere}/collect");
    let (crm, _) = stand_in(move |_| (302, vec![("location".into(), target.clone())], vec![]));
    let p = api_program(&crm, "  call find(id: id) -> out: Text\n  return out");
    let why = failed(play(&p, "7", None));
    assert!(why.contains("redirect is not followed"), "{why}");
    assert!(
        got.lock().unwrap().is_empty(),
        "the other service was reached"
    );
}

#[test]
fn a_value_cannot_climb_out_of_the_path_the_program_wrote() {
    let _alone = alone();
    std::env::set_var("SECURITY_TEST_CRM_TOKEN", "tok-climb-0123456789");
    let (crm, seen) = stand_in(|_| (200, vec![], br#""ok""#.to_vec()));
    let p = api_program(&crm, "  call find(id: id) -> out: Text\n  return out");
    let why = failed(play(&p, "..", None));
    assert!(why.contains("climbs out of the path"), "{why}");
    assert!(seen.lock().unwrap().is_empty(), "the call was made");
    // A value with a slash in it stays one segment; a name stays itself.
    assert!(matches!(play(&p, "a/b", None), Outcome::Done(_)));
    assert_eq!(path_of(&seen.lock().unwrap()[0]), "/contacts/a%2Fb");
    assert!(matches!(play(&p, "ana.roy", None), Outcome::Done(_)));
}

#[test]
fn what_a_service_echoes_of_the_key_and_the_address_is_not_passed_on() {
    let _alone = alone();
    let key = "tok-echo-0123456789abcdef";
    std::env::set_var("SECURITY_TEST_CRM_TOKEN", key);
    let (crm, _) = stand_in(move |req| {
        let said = format!(
            r#"{{"error": "invalid token {}"}}"#,
            req.headers
                .get("authorization")
                .map(|a| a.trim_start_matches("Bearer ").to_string())
                .unwrap_or_default()
        );
        (401, vec![], said.into_bytes())
    });
    let p = api_program(&crm, "  call find(id: id) -> out: Text\n  return out");
    let journal = scratch("echo").join("run.jsonl");
    let why = failed(play(&p, "7", Some(&journal)));
    assert!(why.contains("HTTP 401"), "{why}");
    assert!(!why.contains(key), "{why}");
    assert!(why.contains("[secret:SECURITY_TEST_CRM_TOKEN]"), "{why}");
    // Nor does the journal hold it.
    let text = std::fs::read_to_string(&journal).unwrap();
    assert!(!text.contains(key), "the journal holds the key");
}

#[test]
fn a_key_is_never_sent_in_the_clear_to_another_machine() {
    let _alone = alone();
    std::env::set_var("SECURITY_TEST_CRM_TOKEN", "tok-clear-0123456789");
    let p = api_program(
        "http://crm.example.invalid/v2",
        "  call find(id: id) -> out: Text\n  return out",
    );
    let why = failed(play(&p, "7", None));
    assert!(
        why.contains("plain http") && why.contains("https://"),
        "{why}"
    );
    assert!(!why.contains("tok-clear"), "{why}");
}

#[cfg(unix)]
#[test]
fn a_journal_is_the_owners_alone_and_holds_no_key() {
    let _alone = alone();
    use std::os::unix::fs::PermissionsExt;
    let key = "tok-journal-0123456789abcdef";
    std::env::set_var("SECURITY_TEST_JOURNAL_API_KEY", key);
    let p = Program::parse(
        r#"
use roles { owner }
workflow main(note: Text) -> Text {
  let kept = "noted: {note}"
  ensure kept.exists
  return kept
}"#,
    )
    .unwrap();
    let dir = scratch("journal");
    let runs = dir.join("runs");
    leash::private::create_dir_all(&runs).unwrap();
    let journal = runs.join("r.jsonl");
    let o = Engine::live(&p)
        .journal(journal.to_str().unwrap())
        .run(
            None,
            &json!({"note": format!("the key is {key}")}),
            &json!({}),
            "owner",
        )
        .unwrap();
    assert!(matches!(o.outcome, Outcome::Done(_)), "{:?}", o.outcome);
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&journal), 0o600);
    assert_eq!(mode(&runs), 0o700);
    let text = std::fs::read_to_string(&journal).unwrap();
    assert!(!text.contains(key), "{text}");
    assert!(
        text.contains("the key is [secret:SECURITY_TEST_JOURNAL_API_KEY]"),
        "{text}"
    );
}

// ---- who may reach the server ----

fn call(method: &str, url: &str, headers: &[(&str, &str)], body: Option<&str>) -> u16 {
    let mut req = ureq::request(method, url).timeout(Duration::from_secs(20));
    for (k, v) in headers {
        req = req.set(k, v);
    }
    let r = match body {
        Some(b) => req.send_string(b),
        None => req.call(),
    };
    match r {
        Ok(r) => r.status(),
        Err(ureq::Error::Status(c, _)) => c,
        Err(e) => panic!("{url}: {e}"),
    }
}

#[test]
fn a_page_in_a_browser_cannot_use_a_server_that_has_no_token() {
    let _alone = alone();
    std::env::remove_var("LEASH_TOKEN");
    let src = r#"
use roles { owner }
workflow main() -> Text {
  let hello = "hello"
  ensure hello.exists
  return hello
}"#;
    let port = support_port::free_port();
    let runs = scratch("serve-runs");
    let program = Program::parse(src).unwrap();
    {
        let runs = runs.to_str().unwrap().to_string();
        std::thread::spawn(move || {
            leash::serve::serve(program, &runs, &format!("127.0.0.1:{port}")).unwrap();
        });
    }
    for _ in 0..200 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let base = format!("http://127.0.0.1:{port}");
    // An application on this machine: let in.
    assert_eq!(call("GET", &format!("{base}/workflows"), &[], None), 200);
    // A page of any site, posting a form it can send without asking:
    // a browser says where the page came from.
    let evil = [("origin", "https://evil.example")];
    assert_eq!(call("GET", &format!("{base}/workflows"), &evil, None), 401);
    let started = call(
        "POST",
        &format!("{base}/runs"),
        &[
            ("origin", "https://evil.example"),
            ("content-type", "text/plain"),
        ],
        Some(r#"{"workflow": "main"}"#),
    );
    assert_eq!(started, 401);
    assert_eq!(
        call(
            "GET",
            &format!("{base}/runs"),
            &[("sec-fetch-site", "cross-site")],
            None
        ),
        401
    );
    assert_eq!(
        std::fs::read_dir(&runs).unwrap().flatten().count(),
        0,
        "a run began"
    );
    // Another name for this address (a DNS rebinding): not this machine's.
    assert_eq!(
        call(
            "GET",
            &format!("{base}/workflows"),
            &[("host", "rebound.example")],
            None
        ),
        401
    );
    assert_eq!(
        call(
            "GET",
            &format!("{base}/workflows"),
            &[("host", "localhost:7700")],
            None
        ),
        200
    );
}

#[test]
fn a_server_beyond_this_machine_has_a_token_or_says_it_is_meant() {
    let _alone = alone();
    std::env::remove_var("LEASH_TOKEN");
    std::env::remove_var("LEASH_OPEN");
    let src = r#"
use roles { owner }
workflow main() -> Text {
  let hello = "hello"
  ensure hello.exists
  return hello
}"#;
    let runs = scratch("serve-open");
    let why = leash::serve::serve(
        Program::parse(src).unwrap(),
        runs.to_str().unwrap(),
        "0.0.0.0:0",
    )
    .unwrap_err();
    assert!(
        why.contains("LEASH_TOKEN") && why.contains("--open yes"),
        "{why}"
    );
}

// ---- how long a journal lives ----

#[test]
fn the_policy_says_how_long_journals_live_and_prune_does_it() {
    let _alone = alone();
    let dir = scratch("prune");
    std::fs::write(
        dir.join("main.leash"),
        r#"
use roles { owner }
policy {
  keep journals 30d
  redact emails, cards after 7d
}
workflow main(to: Text) -> Text {
  let kept = "to {to}"
  ensure kept.exists
  return kept
}"#,
    )
    .unwrap();
    let p = Program::load(dir.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let runs = dir.join("runs");
    std::fs::create_dir_all(&runs).unwrap();
    let journal = runs.join("r1.jsonl");
    let o = Engine::live(&p)
        .journal(journal.to_str().unwrap())
        .run(None, &json!({"to": "ada@example.org"}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(o.outcome, Outcome::Done(_)));
    assert!(std::fs::read_to_string(&journal)
        .unwrap()
        .contains("ada@example.org"));

    // Too young for any of it: nothing happens.
    let bin = env!("CARGO_BIN_EXE_leash");
    let run = |args: &[&str]| {
        let o = std::process::Command::new(bin)
            .args(args)
            .current_dir(&dir)
            .output()
            .unwrap();
        (
            o.status.success(),
            String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr),
        )
    };
    let (ok, said) = run(&["prune", dir.to_str().unwrap()]);
    assert!(ok, "{said}");
    assert!(said.contains("nothing is old enough"), "{said}");
    assert!(std::fs::read_to_string(&journal)
        .unwrap()
        .contains("ada@example.org"));

    // Ten days old: the data goes, the run stays.
    let set_age = |days: u64| {
        let t = std::time::SystemTime::now() - Duration::from_secs(days * 86400);
        std::fs::File::options()
            .write(true)
            .open(&journal)
            .unwrap()
            .set_modified(t)
            .unwrap();
    };
    set_age(10);
    let (ok, said) = run(&["prune", dir.to_str().unwrap(), "--dry-run", "yes"]);
    assert!(ok && said.contains("would scrub"), "{said}");
    assert!(std::fs::read_to_string(&journal)
        .unwrap()
        .contains("ada@example.org"));
    let (ok, said) = run(&["prune", dir.to_str().unwrap()]);
    assert!(ok && said.contains("scrubbed"), "{said}");
    let text = std::fs::read_to_string(&journal).unwrap();
    assert!(!text.contains("ada@example.org"), "{text}");
    assert!(text.contains("[email]"));
    let last: Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
    assert_eq!(last["kind"], "run.done");

    // Forty days old: gone.
    set_age(40);
    let (ok, said) = run(&["prune", dir.to_str().unwrap()]);
    assert!(ok && said.contains("deleted"), "{said}");
    assert!(!journal.exists());
}

#[test]
fn the_policy_says_how_many_journals_of_a_workflow_are_kept() {
    let _alone = alone();
    let dir = scratch("prune-last");
    std::fs::write(
        dir.join("main.leash"),
        r#"
use roles { owner }
policy { keep journals last 2 }
workflow main(to: Text) -> Text { return "to {to}" }
workflow other(to: Text) -> Text {
  ask owner -> ok: Bool { label: "Go on?" show: to }
  return "asked {to}"
}"#,
    )
    .unwrap();
    let p = Program::load(dir.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let runs = dir.join("runs");
    std::fs::create_dir_all(runs.join("acme")).unwrap();
    let play = |name: &str, workflow: &str, old: u64| {
        let at = runs.join(name);
        Engine::live(&p)
            .journal(at.to_str().unwrap())
            .run(Some(workflow), &json!({"to": "ada"}), &json!({}), "owner")
            .unwrap();
        let t = std::time::SystemTime::now() - Duration::from_secs(old * 60);
        let f = std::fs::File::options().write(true).open(&at).unwrap();
        f.set_modified(t).unwrap();
    };
    for (name, old) in [("a", 9), ("b", 1), ("c", 5), ("d", 7)] {
        play(&format!("{name}.jsonl"), "main", old);
    }
    // Another workflow, still going; and another customer's folder.
    for name in ["w1", "w2", "w3"] {
        play(&format!("{name}.jsonl"), "other", 60);
    }
    play("acme/z.jsonl", "main", 90);
    let there = || {
        let mut all: Vec<String> = std::fs::read_dir(&runs)
            .unwrap()
            .map(|f| f.unwrap().file_name().to_string_lossy().to_string())
            .filter(|n| n.ends_with(".jsonl"))
            .collect();
        all.sort();
        all.join(" ")
    };
    let rules = leash::retention::Rules::of(&p.file);
    let r = leash::retention::sweep_at(&runs, &rules, true, std::time::SystemTime::now());
    assert_eq!(r.deleted.len(), 2, "{r:?}");
    assert_eq!(
        there(),
        "a.jsonl b.jsonl c.jsonl d.jsonl w1.jsonl w2.jsonl w3.jsonl"
    );
    let o = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["prune", dir.to_str().unwrap()])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "{o:?}");
    assert_eq!(there(), "b.jsonl c.jsonl w1.jsonl w2.jsonl w3.jsonl");
    assert!(runs.join("acme/z.jsonl").exists());
    let e = match Program::parse("policy { keep journals last 0 }\nmain() -> Text { return \"x\" }")
    {
        Ok(_) => panic!("none is not a number of journals"),
        Err(e) => e.join("\n"),
    };
    assert!(e.contains("`keep journals last 100`"), "{e}");
}

#[test]
fn a_policy_that_names_what_the_engine_cannot_find_is_refused() {
    let _alone = alone();
    let refused = |policy: &str, why: &str| {
        let src = format!(
            "use roles {{ owner }}\npolicy {{ {policy} }}\nworkflow main() -> Text {{ let x = \"x\"\n return x }}"
        );
        match Program::parse(&src) {
            Ok(_) => panic!("accepted: {policy}"),
            Err(e) => assert!(
                e.iter().any(|m| m.contains(why)),
                "{policy}: {}",
                e.join("\n")
            ),
        }
    };
    refused("redact names after 7d", "the engine knows emails");
    refused("redact emails", "after how long");
    refused("keep journals 5m", "an hour or more");
}
