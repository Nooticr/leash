//! Each tenant calls a service with its own key. A service that answers for
//! whoever its key is (Nooticr's MCP server answers for the workspace of the
//! token) must never be called for one tenant with another's key, nor with the
//! shared one: `key: X per tenant` gives each tenant its own, kept in its
//! folder by `PUT /tenants/{id}`, and a tenant with none gets an error. In a
//! binary of its own, since it sets the process's variables.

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
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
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
