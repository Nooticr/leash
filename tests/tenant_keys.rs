//! Each tenant calls a service with its own key. A service that answers for
//! whoever its key is (Nooticr's MCP server answers for the workspace of the
//! token) must never be called for one tenant with another's key, nor with the
//! shared one: `key: X per tenant` gives each tenant its own, kept in its
//! folder by `PUT /tenants/{id}`, and a tenant with none gets an error. In a
//! binary of its own, since it sets the process's variables.

mod support_port;

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-tenant-keys-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

const SHARED: &str = "shared-token-of-the-operator";
const ACME_KEY: &str = "acme-own-key-0001";
const BOLT_KEY: &str = "bolt-own-key-0002";

/// Who a token is, as the service sees it.
fn whose(token: &str) -> Option<&'static str> {
    match token {
        SHARED => Some("operator"),
        ACME_KEY => Some("acme"),
        BOLT_KEY => Some("bolt"),
        _ => None,
    }
}

/// An MCP server that answers for the owner of the token it is called with,
/// and refuses a `profile` asked for anyone else, as Nooticr's does. Every
/// call is written down as `<method> by <who>`.
fn service() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/mcp",
        listener.local_addr().unwrap().port()
    );
    let seen = Arc::new(Mutex::new(vec![]));
    let sink = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let (mut length, mut token) = (0, String::new());
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                let lower = line.to_ascii_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap_or(0);
                }
                if lower.starts_with("authorization:") {
                    token = line
                        .split_once(':')
                        .map(|(_, v)| v.trim().trim_start_matches("Bearer ").to_string())
                        .unwrap_or_default();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0u8; length];
            if reader.read_exact(&mut body).is_err() {
                continue;
            }
            let req: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let method = req["method"].as_str().unwrap_or("").to_string();
            let who = whose(&token).unwrap_or("nobody");
            let tool = req["params"]["name"].as_str().unwrap_or("").to_string();
            if method == "tools/call" {
                sink.lock().unwrap().push(format!("{tool} by {who}"));
            }
            let result = match method.as_str() {
                "initialize" => json!({"protocolVersion": "2025-06-18", "capabilities": {},
                    "serverInfo": {"name": "crm", "version": "0"}}),
                "tools/list" => json!({"tools": [
                    {"name": "profile", "description": "the caller's profile",
                     "inputSchema": {"type": "object", "properties": {"tenant": {"type": "string"}}}},
                    {"name": "whoami", "description": "who the caller is",
                     "inputSchema": {"type": "object", "properties": {}}}]}),
                "tools/call" => {
                    let asked = req["params"]["arguments"]["tenant"].as_str().unwrap_or("");
                    match tool.as_str() {
                        "profile" if asked != who => json!({"isError": true,
                            "content": [{"type": "text", "text": format!("Workspace not yours: {asked}")}]}),
                        "profile" => json!({"isError": false,
                            "content": [{"type": "text", "text": ""}],
                            "structuredContent": {"name": format!("Shop {who}")}}),
                        _ => json!({"isError": false,
                            "content": [{"type": "text", "text": who}],
                            "structuredContent": {"result": who}}),
                    }
                }
                _ => Value::Null,
            };
            let text = if result.is_null() {
                String::new()
            } else {
                json!({"jsonrpc": "2.0", "id": req["id"], "result": result}).to_string()
            };
            let status = if text.is_empty() {
                "202 Accepted"
            } else {
                "200 OK"
            };
            let mut out = &stream;
            let _ = write!(
                out,
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
                text.len()
            );
        }
    });
    (url, seen)
}

const PROGRAM: &str = r#"
use roles { owner }

tenant Shop {
  name: Text
  from tool crm.profile
}

tools crm {
  url: CRM_URL
  key: CRM_TOKEN per tenant
  use: [profile, whoami]
}

workflow main() -> Text {
  access { run: [owner]  watch: [owner] }
  call whoami() -> who: Text
  return "{tenant.name} as {who}"
}
"#;

fn call(method: &str, url: &str, body: Option<Value>) -> (u16, Value) {
    let req = ureq::request(method, url).timeout(Duration::from_secs(20));
    let resp = match body {
        Some(b) => req.send_string(&b.to_string()),
        None => req.call(),
    };
    let resp = match resp {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => r,
        Err(e) => panic!("{url}: {e}"),
    };
    let status = resp.status();
    let text = resp.into_string().unwrap_or_default();
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

/// The state of a run once it has ended, or what it says after 20 seconds.
fn ended(base: &str, tenant: &str, id: &str) -> Value {
    let url = format!("{base}/tenants/{tenant}/runs/{id}?as=owner");
    for _ in 0..200 {
        let (_, v) = call("GET", &url, None);
        if matches!(v["state"].as_str(), Some("done" | "failed" | "cancelled")) {
            return v;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    call("GET", &url, None).1
}

fn begin(base: &str, tenant: &str) -> (u16, Value) {
    call(
        "POST",
        &format!("{base}/tenants/{tenant}/runs"),
        Some(json!({"workflow": "main", "inputs": {}, "as": "owner"})),
    )
}

fn everything_in(folder: &Path) -> String {
    let mut all = String::new();
    for e in std::fs::read_dir(folder).unwrap().flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "jsonl") {
            all.push_str(&std::fs::read_to_string(&p).unwrap_or_default());
        }
    }
    all
}

#[test]
fn each_tenant_calls_with_its_own_key_and_never_with_the_shared_one() {
    let (url, seen) = service();
    std::env::set_var("CRM_URL", &url);
    std::env::set_var("CRM_TOKEN", SHARED);
    std::env::set_var("CRM_TOKEN__BOLT", BOLT_KEY);
    let d = dir("program");
    std::fs::write(d.join("main.leash"), PROGRAM).unwrap();
    let program = leash::Program::load(&d.join("main.leash").to_string_lossy()).unwrap();
    let runs = dir("runs");
    let port = support_port::free_port();
    let r = runs.to_string_lossy().to_string();
    std::thread::spawn(move || {
        leash::serve::serve(program, &r, &format!("127.0.0.1:{port}")).unwrap();
    });
    for _ in 0..300 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let base = format!("http://127.0.0.1:{port}");

    // Acme is given its key when it is provisioned; it is kept, not shown.
    let (code, v) = call(
        "PUT",
        &format!("{base}/tenants/acme"),
        Some(json!({"keys": {"CRM_TOKEN": ACME_KEY}})),
    );
    assert_eq!(code, 200, "{v}");
    assert_eq!(v["keys"], json!(["CRM_TOKEN"]), "{v}");
    assert!(
        !v.to_string().contains(ACME_KEY),
        "a key is never shown back: {v}"
    );
    let kept = runs.join("tenants/acme/.keys.json");
    assert!(std::fs::read_to_string(&kept).unwrap().contains(ACME_KEY));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&kept).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode & 0o077, 0, "readable by this user alone: {mode:o}");
    }
    // A key that is not one is refused.
    let (code, _) = call(
        "PUT",
        &format!("{base}/tenants/acme"),
        Some(json!({"keys": {"crm token": "x"}})),
    );
    assert_eq!(code, 400);

    // Acme's run reads its profile and calls the service as Acme.
    let (code, v) = begin(&base, "acme");
    assert_eq!(code, 201, "{v}");
    let st = ended(&base, "acme", v["id"].as_str().unwrap());
    assert_eq!(st["state"], "done", "{st}");
    assert_eq!(st["output"], json!("Shop acme as acme"), "{st}");

    // Bolt's own key is in the machine's variable CRM_TOKEN__BOLT.
    let (code, v) = begin(&base, "bolt");
    assert_eq!(code, 201, "{v}");
    let st = ended(&base, "bolt", v["id"].as_str().unwrap());
    assert_eq!(st["output"], json!("Shop bolt as bolt"), "{st}");

    // Cove has no key of its own: nothing is called for it, and above all not
    // with the shared key, which would read the operator's data as Cove's.
    let before = seen.lock().unwrap().len();
    let (code, v) = begin(&base, "cove");
    let said = v.to_string();
    if code == 201 {
        let st = ended(&base, "cove", v["id"].as_str().unwrap());
        assert_ne!(st["state"], "done", "{st}");
    } else {
        assert!(said.contains("no key of its own"), "{code} {said}");
    }
    let calls = seen.lock().unwrap().clone();
    assert!(
        !calls.iter().any(|c| c.ends_with("by operator")),
        "the shared key was used for a tenant: {calls:?}"
    );
    assert_eq!(
        calls.len(),
        before,
        "nothing was called for cove: {calls:?}"
    );

    // Every call was its tenant's, and no key is written in a journal.
    assert_eq!(
        calls,
        vec![
            "profile by acme",
            "whoami by acme",
            "profile by bolt",
            "whoami by bolt"
        ]
    );
    for t in ["acme", "bolt"] {
        let text = everything_in(&runs.join("tenants").join(t));
        assert!(
            !text.contains(ACME_KEY) && !text.contains(BOLT_KEY),
            "{t}: a key in a journal"
        );
    }
}

// ---------------------------------------------------------------------------
// Accepted before the key came

/// `leash serve` on the program with a signal and a schedule beside `main`,
/// in a process of its own.
struct Served {
    child: std::process::Child,
    base: String,
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn serve(program: &Path, runs: &Path, url: &str, sweep: u32, within: u32) -> Served {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let child = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .arg("serve")
        .arg(program)
        .args(["--port", &port.to_string(), "--runs"])
        .arg(runs)
        .env("CRM_URL", url)
        .env("CRM_TOKEN", SHARED)
        .env("LEASH_SWEEP_SECS", sweep.to_string())
        .env("LEASH_BEGIN_WITHIN_SECS", within.to_string())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    for _ in 0..300 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Served {
        child,
        base: format!("http://127.0.0.1:{port}"),
    }
}

/// The program, its runs folder, and the folder of the tenant `acme`, who has
/// no key yet.
fn keyless(name: &str, more: &str) -> (PathBuf, PathBuf, PathBuf) {
    let d = dir(&format!("{name}-program"));
    std::fs::write(d.join("main.leash"), format!("{PROGRAM}{more}")).unwrap();
    let runs = dir(&format!("{name}-runs"));
    let folder = runs.join("tenants/acme");
    std::fs::create_dir_all(&folder).unwrap();
    (d, runs, folder)
}

fn key_kept(folder: &Path) {
    std::fs::write(
        folder.join(".keys.json"),
        json!({ "CRM_TOKEN": ACME_KEY }).to_string(),
    )
    .unwrap();
}

/// How many runs of the folder are done.
fn done(folder: &Path) -> usize {
    std::fs::read_dir(folder)
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .filter(|e| leash::status(&e.path().to_string_lossy()).is_ok_and(|s| s["state"] == "done"))
        .count()
}

#[test]
fn what_was_accepted_before_the_key_begins_when_it_comes_and_is_counted_once() {
    // A client's first hire, and "Run now" at once: the run was accepted
    // before the client's key had come, and never began, its row "running"
    // for good. The same for a run a signal or a schedule begins.
    let (url, _) = service();
    let was = chrono::Utc::now() - chrono::Duration::minutes(1);
    let (d, runs, folder) = keyless(
        "comes",
        &format!(
            r#"
quota {{ runs 50 per day }}
signal nudge: Text
workflow on_nudge(n: Text) -> Text {{
  on signal nudge as owner
  return n
}}
workflow daily() -> Text {{
  schedule cron "{} * * *" as owner
  return "made"
}}
"#,
            was.format("%M %H")
        ),
    );
    std::fs::write(
        runs.join(".clock"),
        (was.timestamp_millis() - 120_000).to_string(),
    )
    .unwrap();
    // No sweep comes in time: it is the key that begins them.
    let s = serve(&d, &runs, &url, 600, 900);
    let (code, v) = begin(&s.base, "acme");
    assert_eq!(code, 201, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    let (code, v) = call(
        "POST",
        &format!("{}/tenants/acme/signals", s.base),
        Some(json!({"signal": "nudge", "value": "n", "as": "owner"})),
    );
    assert_eq!(code, 201, "{v}");
    std::thread::sleep(Duration::from_secs(8));
    let (code, v) = call(
        "GET",
        &format!("{}/tenants/acme/runs/{id}?as=owner", s.base),
        None,
    );
    assert_eq!((code, &v["state"]), (200, &json!("starting")), "{v}");
    let (code, v) = call(
        "PUT",
        &format!("{}/tenants/acme", s.base),
        Some(json!({"keys": {"CRM_TOKEN": ACME_KEY}})),
    );
    assert_eq!(code, 200, "{v}");
    let st = ended(&s.base, "acme", &id);
    assert_eq!(st["output"], json!("Shop acme as acme"), "{st}");
    for _ in 0..100 {
        if done(&folder) == 3 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(done(&folder), 3, "asked for, by a signal, by a schedule");
    let starts = std::fs::read_to_string(folder.join("quota.starts")).unwrap();
    assert_eq!(starts.lines().count(), 3, "{starts}");
}

#[test]
fn what_could_not_begin_is_tried_again_by_the_clock() {
    let (url, _) = service();
    let (d, runs, folder) = keyless("clock", "");
    let s = serve(&d, &runs, &url, 1, 900);
    let (code, v) = begin(&s.base, "acme");
    assert_eq!(code, 201, "{v}");
    std::thread::sleep(Duration::from_secs(3));
    // The key comes by another way than this server's.
    key_kept(&folder);
    let st = ended(&s.base, "acme", v["id"].as_str().unwrap());
    assert_eq!(st["state"], "done", "{st}");
}

#[test]
fn a_kept_start_with_no_journal_begins_at_a_restart() {
    // As the version before this one left it: what the run was begun with,
    // and no journal beside it.
    let (url, _) = service();
    let (d, runs, folder) = keyless("restart", "");
    std::fs::write(
        folder.join("k1.jsonl.launch"),
        json!({"workflow": "main", "inputs": {}, "context": {}, "as": "owner", "origin": null, "who": null}).to_string(),
    )
    .unwrap();
    key_kept(&folder);
    let s = serve(&d, &runs, &url, 600, 900);
    let st = ended(&s.base, "acme", "k1");
    assert_eq!(st["output"], json!("Shop acme as acme"), "{st}");
    assert!(!folder.join("k1.jsonl.launch").exists());
}

#[test]
fn a_start_that_can_never_begin_ends_as_failed_with_why() {
    let (url, seen) = service();
    let (d, runs, _) = keyless("never", "");
    let s = serve(&d, &runs, &url, 1, 3);
    let (code, v) = begin(&s.base, "acme");
    assert_eq!(code, 201, "{v}");
    let id = v["id"].as_str().unwrap();
    let st = ended(&s.base, "acme", id);
    assert_eq!(st["state"], "failed", "{st}");
    let why = st["reason"].as_str().unwrap_or("");
    assert!(
        why.contains("could not begin for 3 seconds") && why.contains("no key of its own"),
        "{st}"
    );
    assert!(seen.lock().unwrap().is_empty(), "nothing was called");
}

/// An `api` takes a key per tenant like an MCP server does; and no key of a
/// tenant is on record, wherever in the run the service repeated it.
#[test]
fn a_tenants_key_is_not_on_record_wherever_it_was_used() {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut sent = String::new();
            for line in BufReader::new(&stream).lines().map_while(Result::ok) {
                if line.is_empty() {
                    break;
                }
                if line.to_ascii_lowercase().starts_with("authorization:") {
                    sent = line;
                }
            }
            let body = json!(format!("I was sent {sent}")).to_string();
            let _ = write!(&stream, "HTTP/1.1 200 X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        }
    });
    let d = std::env::temp_dir().join(format!("leash-their-key-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let src = format!(
        r#"
use roles {{ owner }}
api shop {{
  url: "{at}"
  key: THEIR_TOKEN per tenant
  tool who(n: Int) -> Text reads get "/who" "Who."
}}
workflow main(note: Text) -> Text {{
  parallel {{
    call who(n: 1) -> a: Text
    call who(n: 2) -> b: Text
  }}
  for n in [3, 4] parallel 2 {{ call who(n: n) -> c: Text  say c }}
  ask owner -> ok: Approval {{ label: "Go on?" }}
  return "{{a}} {{b}} {{note}}"
}}
"#
    );
    std::fs::write(d.join("main.leash"), src).unwrap();
    let leash = |args: &[&str]| {
        let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_leash"));
        c.current_dir(&d).args(args);
        c.env("THEIR_TOKEN", "shared-key-1");
        c.env("THEIR_TOKEN__ACME", "acme-key-12345");
        let out = c.output().unwrap();
        String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned()
    };
    let at = ["--tenant", "acme", "--runs", "runs", "--journal", "r.jsonl"];
    let begun = leash(&[&["run", ".", "note=it is acme-key-12345"], &at[..]].concat());
    assert!(begun.contains("waiting for a human"), "{begun}");
    let path = d.join("runs/tenants/acme/r.jsonl");
    let kept = || std::fs::read_to_string(&path).unwrap();
    assert!(!kept().contains("acme-key-12345"), "{}", kept());
    assert!(kept().matches("[secret:THEIR_TOKEN]").count() >= 4);
    // The run that goes on has it back: its own, and not the machine's.
    let id = kept()
        .split("\"kind\":\"ask.waiting\"")
        .next()
        .unwrap()
        .to_string();
    let id = id
        .rsplit("\"addr\":\"")
        .next()
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_string();
    let answer = ["answer", path.to_str().unwrap(), &id, "approve"];
    let said = leash(&[&answer[..], &["--as", "owner", "--program", "."]].concat());
    assert!(said.contains("recorded"), "{said}");
    let ended = leash(&[&["run", "."], &at[..]].concat());
    assert!(ended.contains("-- done"), "{ended}");
    assert!(!ended.contains("shared-key-1"), "{ended}");
    // What the service said back of it was never the run's; what was given
    // to the run is, as it was.
    let result = ended.rsplit("-- done").next().unwrap();
    assert_eq!(result.matches("[secret:THEIR_TOKEN]").count(), 2, "{ended}");
    assert_eq!(result.matches("it is acme-key-12345").count(), 1, "{ended}");
    assert!(!kept().contains("acme-key-12345"), "{}", kept());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_program_of_the_machine_has_no_variable_per_tenant() {
    let src =
        "tools cli { allow: [python3] root: \".\" env: [THEIRS per tenant] }\nmain { say \"x\" }";
    let why = leash::Program::parse(src).err().unwrap().join("\n");
    assert!(why.contains("`key: THEIRS per tenant`"), "{why}");
}

/// Each tenant's own place to sign in, kept with its keys: nobody signs in at
/// another's, nor at the house's.
#[test]
fn each_tenant_signs_in_at_its_own_address() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", l.local_addr().unwrap());
    let seen: Arc<Mutex<Vec<String>>> = Default::default();
    let kept = seen.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut r = BufReader::new(s);
            let mut line = String::new();
            if r.read_line(&mut line).unwrap_or(0) == 0 {
                continue;
            }
            let path = line.split(' ').nth(1).unwrap_or("").to_string();
            let (mut long, mut auth) = (0, String::new());
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) < 3 {
                    break;
                }
                let (k, v) = h.split_once(':').unwrap();
                match k.to_ascii_lowercase().as_str() {
                    "content-length" => long = v.trim().parse().unwrap(),
                    "authorization" => auth = v.trim().to_string(),
                    _ => {}
                }
            }
            let mut body = vec![0; long];
            r.read_exact(&mut body).unwrap();
            kept.lock().unwrap().push(path.clone());
            let whose = path.trim_start_matches('/').split('/').next().unwrap();
            let v = match path.ends_with("/token") {
                true => json!({"access_token": format!("token-of-{whose}"), "expires_in": 3600}),
                // (A token is cut out of what is read: it is said otherwise.)
                false => json!(auth.replace("Bearer token-of-", "signed in at ")),
            }
            .to_string();
            let _ = write!(r.get_mut(), "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{v}", v.len());
        }
    });
    let d = dir("signs-in-program");
    let main = r#"use roles { owner }
api crm {
  url: CRM_URL
  oauth { token: CRM_LOGIN per tenant  client: CRM_ID  secret: CRM_TOKEN per tenant }
  tool whoami() -> Text get "/me" "Who is asking."
}
workflow main() -> Text {
  access { run: [owner] }
  call whoami() -> who: Text
  return who
}
"#;
    std::fs::write(d.join("main.leash"), main).unwrap();
    let runs = dir("signs-in-runs");
    // The house has its own, in its variables.
    std::env::set_var("CRM_LOGIN", format!("{at}/house/token"));
    std::env::set_var("CRM_ID", "desk");
    let s = serve(&d, &runs, &at, 1, 60);
    for (tenant, keys) in [
        (
            "acme",
            json!({"CRM_LOGIN": format!("{at}/acme/token"), "CRM_TOKEN": "acme-s3cret"}),
        ),
        (
            "bolt",
            json!({"CRM_LOGIN": format!("{at}/bolt/token"), "CRM_TOKEN": "bolt-s3cret"}),
        ),
        // One that never said where: it is asked for at no other's.
        ("cove", json!({"CRM_TOKEN": "cove-s3cret"})),
        // An address that would send the secret in the clear.
        (
            "dune",
            json!({"CRM_LOGIN": "http://in.example/token", "CRM_TOKEN": "dune-s3cret"}),
        ),
    ] {
        let url = format!("{}/tenants/{tenant}", s.base);
        let (code, v) = call("PUT", &url, Some(json!({ "keys": keys })));
        assert_eq!(code, 200, "{v}");
    }
    let out = |tenant: &str| {
        let (code, v) = begin(&s.base, tenant);
        match code {
            201 => ended(&s.base, tenant, v["id"].as_str().unwrap()),
            _ => v,
        }
    };
    assert_eq!(out("acme")["output"], "signed in at acme");
    assert_eq!(out("bolt")["output"], "signed in at bolt");
    let before = seen.lock().unwrap().clone();
    assert_eq!(before, ["/acme/token", "/me", "/bolt/token", "/me"]);
    for (tenant, why) in [("cove", "CRM_LOGIN"), ("dune", "https://")] {
        let v = out(tenant);
        assert!(v.to_string().contains(why), "{tenant}: {v}");
    }
    assert_eq!(*seen.lock().unwrap(), before);
    let (_, v) = call(
        "POST",
        &format!("{}/runs", s.base),
        Some(json!({"workflow": "main", "inputs": {}, "as": "owner"})),
    );
    let id = v["id"].as_str().unwrap();
    let mut v = Value::Null;
    for _ in 0..200 {
        v = call("GET", &format!("{}/runs/{id}?as=owner", s.base), None).1;
        if v["state"] == "done" || v["state"] == "failed" {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(v["output"], "signed in at house", "{v}");
}
