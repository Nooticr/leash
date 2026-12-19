//! Who opens what on `leash serve`: the operator's `LEASH_TOKEN` every route,
//! a tenant's token its own tenant's routes and nothing else.
//!
//! The routes are not listed here by hand. They are read out of the server's
//! own source (`src/serve.rs` and the modules it hands a path to), so a route
//! added there is tried here the day it lands: each one, as another tenant,
//! with that tenant's token, must be refused before it is looked up.

use serde_json::{json, Value};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const OPERATOR: &str = "operator-secret-for-the-access-tests";

const SHOP: &str = r#"
use roles { owner, visitor }

tenant Shop { name: Text = "a shop" }

signal ping: Text

type Fix { store: Text, problem: Text }
queue fixes: Fix by store

workflow main(who: Text = "x") -> Text {
  access { run: [owner]  watch: [owner]  decide: [owner] }
  notes { runs: Int = 0 }
  wait for signal ping where reply == who timeout 1d -> reply
  return "{tenant.name} heard {reply}"
}

workflow quote(item: Text = "x") -> Text {
  expose "/quote" as visitor { key: ACCESS_TEST_DOOR_KEY }
  access { run: [owner, visitor]  decide: [owner] }
  return "{tenant.name}: {item}"
}
"#;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-access-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn s(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

fn wait_for(port: u16) {
    for _ in 0..300 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("the server never listened on {port}");
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Every test of this file sets the same operator token: the variable is the
/// process's, and the servers read it as they start.
fn env() {
    std::env::set_var("LEASH_TOKEN", OPERATOR);
    std::env::remove_var("LEASH_TOKEN_PREVIOUS");
    std::env::set_var("ACCESS_TEST_DOOR_KEY", "door-key");
}

fn serve_program(name: &str) -> (String, PathBuf) {
    env();
    let p = dir(name);
    std::fs::write(p.join("main.leash"), SHOP).unwrap();
    std::fs::create_dir_all(p.join("tenants")).unwrap();
    for t in ["acme", "bolt", "carl"] {
        std::fs::write(
            p.join("tenants").join(format!("{t}.json")),
            format!(r#"{{"name": "{t}"}}"#),
        )
        .unwrap();
    }
    let runs = dir(&format!("{name}-runs"));
    let program = leash::Program::load(&s(&p)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let port = free_port();
    let r = s(&runs);
    std::thread::spawn(move || {
        leash::serve::serve(program, &r, &format!("127.0.0.1:{port}")).unwrap();
    });
    wait_for(port);
    (format!("http://127.0.0.1:{port}"), runs)
}

fn call(
    method: &str,
    url: &str,
    token: Option<&str>,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> (u16, String) {
    let mut req = ureq::request(method, url).timeout(Duration::from_secs(20));
    if let Some(t) = token {
        req = req.set("authorization", &format!("Bearer {t}"));
    }
    for (k, v) in headers {
        req = req.set(k, v);
    }
    let resp = match body {
        Some(b) => req.send_string(&b.to_string()),
        None if method == "POST" || method == "PUT" => req.send_string("{}"),
        None => req.call(),
    };
    let resp = match resp {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => r,
        Err(e) => panic!("{method} {url}: {e}"),
    };
    let status = resp.status();
    (status, resp.into_string().unwrap_or_default())
}

fn json_of(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or(Value::Null)
}

/// Makes the tenants and gives each a token, as the operator does.
fn tenants_with_tokens(base: &str, ids: &[&str]) -> Vec<String> {
    ids.iter()
        .map(|id| {
            let (code, text) = call(
                "PUT",
                &format!("{base}/tenants/{id}"),
                Some(OPERATOR),
                &[],
                None,
            );
            assert_eq!(code, 200, "PUT /tenants/{id}: {text}");
            let (code, text) = call(
                "POST",
                &format!("{base}/tenants/{id}/tokens"),
                Some(OPERATOR),
                &[],
                Some(json!({"label": "test"})),
            );
            assert_eq!(code, 201, "{text}");
            let v = json_of(&text);
            assert_eq!(v["tenant"], *id);
            v["token"].as_str().unwrap().to_string()
        })
        .collect()
}

// ---------------------------------------------------------------------------
// The routes, read out of the server's source

/// The text of `fn <name>(` in a source, to its closing brace at the start of
/// a line.
fn body_of<'a>(src: &'a str, name: &str) -> &'a str {
    let at = src.find(&format!("fn {name}(")).unwrap_or_else(|| {
        panic!("no fn {name} in the server's source: the test reads the routes from it")
    });
    let rest = &src[at..];
    let end = rest.find("\n}\n").expect("a fn ends");
    &rest[..end]
}

/// One element of a slice pattern, as a segment of a path: `"runs"` is
/// `runs`, a name is an id that exists nowhere, `what @ ("a" | "b")` is `a`,
/// `..` and `rest @ ..` are nothing.
fn segment(pat: &str, id: &str) -> Option<String> {
    let pat = pat.trim();
    if pat.is_empty() || pat == ".." || pat.ends_with("@ ..") {
        return None;
    }
    if let Some((_, alts)) = pat.split_once('@') {
        let first = alts
            .trim()
            .trim_start_matches('(')
            .split('|')
            .next()
            .unwrap();
        return Some(
            first
                .trim()
                .trim_end_matches(')')
                .trim()
                .trim_matches('"')
                .to_string(),
        );
    }
    if pat.contains('|') {
        let first = pat.trim_matches(['(', ')']).split('|').next().unwrap();
        return Some(first.trim().trim_matches('"').to_string());
    }
    if pat.starts_with('"') {
        return Some(pat.trim_matches('"').to_string());
    }
    assert!(
        pat.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
        "a pattern the test cannot read: `{pat}`: teach `segment` its shape"
    );
    Some(id.to_string())
}

/// Every (method, path) the arms of a `match (method, segments)` hold: `_`
/// and a name for the method are a GET and a POST.
fn arms(body: &str, id: &str) -> Vec<(String, String)> {
    let re =
        regex::Regex::new(r#"\(\s*("[A-Z]+"|_|m)\s*,\s*((?:\[[^\]]*\]\s*\|?\s*)+)\)"#).unwrap();
    let slice = regex::Regex::new(r#"\[([^\]]*)\]"#).unwrap();
    let mut out = vec![];
    for c in re.captures_iter(body) {
        let methods: Vec<String> = match &c[1] {
            "_" | "m" => vec!["GET".into(), "POST".into()],
            m => vec![m.trim_matches('"').to_string()],
        };
        for sl in slice.captures_iter(&c[2]) {
            // Split at the commas between elements, not inside `( | )`.
            let mut parts = vec![];
            let (mut depth, mut cur) = (0, String::new());
            for ch in sl[1].chars() {
                match ch {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    ',' if depth == 0 => {
                        parts.push(std::mem::take(&mut cur));
                        continue;
                    }
                    _ => {}
                }
                cur.push(ch);
            }
            parts.push(cur);
            let segs: Vec<String> = parts.iter().filter_map(|p| segment(p, id)).collect();
            let path = format!("/{}", segs.join("/"));
            for m in &methods {
                out.push((m.clone(), path.clone()));
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

fn source(file: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(file)).unwrap()
}

/// The routes of a tenant's server: those `handle_request` matches, and
/// those of the modules it hands `notes`, `carried`, `once`, `memory` and
/// `rules` to.
fn tenant_routes() -> Vec<(String, String)> {
    let mut all = arms(body_of(&source("serve.rs"), "handle_request"), "x1");
    for file in ["keep_admin.rs", "memory.rs", "once.rs", "autonomy.rs"] {
        all.extend(arms(body_of(&source(file), "route"), "x1"));
    }
    assert!(all.len() > 30, "too few routes read: {all:?}");
    for must in [
        "/runs",
        "/runs/x1/answers",
        "/notes",
        "/carried/x1",
        "/memory/x1/x1",
        "/rules",
        "/once",
        "/tokens",
    ] {
        assert!(
            all.iter().any(|(_, p)| p == must),
            "{must} not read: {all:?}"
        );
    }
    all.sort();
    all.dedup();
    all
}

fn refused(code: u16) -> bool {
    code == 401 || code == 403
}

/// Refused for who is calling, not for what it asks (a role that may not run
/// a workflow is the program's 403, said in other words).
fn refused_for_the_token(code: u16, text: &str) -> bool {
    code == 401
        || (code == 403 && (text.contains("this token is tenant") || text.contains("operator")))
}

// ---------------------------------------------------------------------------

/// Every route of a tenant, called for tenant `acme` with `bolt`'s token, is
/// refused (403), by the path and by the header; with `acme`'s own token none
/// is refused but the operator's (`/tokens`); and no route of the default
/// tenant, nor one that makes tenants, opens to either.
#[test]
fn a_tenant_token_opens_its_own_tenants_routes_and_no_other() {
    let (base, _) = serve_program("matrix");
    let tokens = tenants_with_tokens(&base, &["acme", "bolt"]);
    let (acme, bolt) = (&tokens[0], &tokens[1]);
    // acme has something to steal: a run that waits, and a note.
    let (code, text) = call(
        "POST",
        &format!("{base}/tenants/acme/runs"),
        Some(acme),
        &[],
        Some(json!({"workflow": "main", "inputs": {"who": "ana"}, "as": "owner"})),
    );
    assert_eq!(code, 201, "acme's own token begins acme's run: {text}");
    let run = json_of(&text)["id"].as_str().unwrap().to_string();
    let (code, text) = call(
        "PUT",
        &format!("{base}/tenants/acme/notes/main/runs"),
        Some(acme),
        &[],
        Some(json!({"value": 7654321})),
    );
    assert_eq!(code, 200, "{text}");

    let routes = tenant_routes();
    for (method, path) in &routes {
        // The id of acme's run where a route takes one, so that a refusal
        // is not an id that exists nowhere.
        let path = path.replace("/runs/x1", &format!("/runs/{run}"));
        let url = format!("{base}/tenants/acme{path}?as=owner");
        let (code, text) = call(method, &url, Some(bolt), &[], None);
        assert!(
            code == 403 && text.contains("tenant `bolt`'s"),
            "{method} {url} with bolt's token: {code} {text}"
        );
        assert!(!text.contains("7654321") && !text.contains(&run), "{text}");
        let header_url = format!("{base}{path}?as=owner");
        let (code, text) = call(
            method,
            &header_url,
            Some(bolt),
            &[("X-Leash-Tenant", "acme")],
            None,
        );
        // (400 where the header cannot go with the path at all.)
        assert!(
            code == 403 || (code == 400 && path.starts_with("/tenants")),
            "{method} {path} with bolt's token and the header: {code} {text}"
        );
        // Without a token: refused as before.
        let (code, _) = call(method, &url, None, &[], None);
        assert_eq!(code, 401, "{method} {url} with no token");
        // acme's own token: never refused, but for the operator's routes.
        let (code, text) = call(method, &url, Some(acme), &[], None);
        if path.starts_with("/tokens") {
            assert_eq!(
                code, 403,
                "{method} {url}: tokens are the operator's: {text}"
            );
        } else {
            assert!(
                !refused_for_the_token(code, &text),
                "{method} {url} with acme's own token: {code} {text}"
            );
        }
        // The default tenant's routes (no /tenants/ in the path), and the
        // routes that make tenants, are the operator's.
        let default_url = format!("{base}{}?as=owner", path.replace("x1", "acme"));
        let (code, text) = call(method, &default_url, Some(acme), &[], None);
        assert_eq!(
            code, 403,
            "{method} {default_url} with acme's token: {code} {text}"
        );
    }
    // The operator opens them all.
    let (code, text) = call(
        "GET",
        &format!("{base}/tenants/acme/runs/{run}?as=owner"),
        Some(OPERATOR),
        &[],
        None,
    );
    assert_eq!(code, 200, "{text}");
    let (code, text) = call(
        "GET",
        &format!("{base}/tenants/acme/notes"),
        Some(acme),
        &[],
        None,
    );
    assert!(
        code == 200 && text.contains("7654321"),
        "acme reads its own note: {code} {text}"
    );
    // The routes that make tenants and read all of them.
    for (method, url) in [
        ("GET", format!("{base}/tenants")),
        ("PUT", format!("{base}/tenants/acme")),
        ("PUT", format!("{base}/tenants/carl")),
        ("GET", format!("{base}/tenants/acme")),
        ("GET", format!("{base}/metrics")),
    ] {
        let (code, text) = call(method, &url, Some(acme), &[], None);
        assert!(
            refused(code),
            "{method} {url} with a tenant's token: {code} {text}"
        );
    }
}

/// A tenant's token is not a door's key: an endpoint keeps its own, and a
/// tenant's token opens no tenant's door, its own or another's.
#[test]
fn a_tenant_token_is_no_key_to_a_door() {
    let (base, _) = serve_program("doors");
    let tokens = tenants_with_tokens(&base, &["acme", "bolt"]);
    let door = arms(body_of(&source("serve.rs"), "exposed"), "x1");
    assert!(
        door.iter().any(|(m, p)| m == "POST" && p == "/"),
        "{door:?}"
    );
    for (method, path) in &door {
        let path = path.trim_end_matches('/');
        for (tenant, token) in [("acme", &tokens[1]), ("acme", &tokens[0])] {
            let url = format!("{base}/tenants/{tenant}/quote{path}");
            let body = (method == "POST").then(|| json!({"inputs": {"item": "mug"}}));
            let (code, text) = call(method, &url, Some(token), &[], body);
            // Describing the door to a caller is open; nothing else is.
            if method == "GET" && (path.is_empty() || path == "/openapi.json") {
                continue;
            }
            assert!(
                refused(code) || code == 404,
                "{method} {url}: {code} {text}"
            );
        }
    }
}

/// Tokens are given, listed and taken back by the operator; one taken back
/// opens nothing, and the store holds digests, never a token.
#[test]
fn a_token_taken_back_opens_nothing_and_none_is_kept_in_the_clear() {
    let (base, runs) = serve_program("revoke");
    let tokens = tenants_with_tokens(&base, &["acme"]);
    let acme = &tokens[0];
    let (code, _) = call(
        "GET",
        &format!("{base}/tenants/acme/runs?as=owner"),
        Some(acme),
        &[],
        None,
    );
    assert_eq!(code, 200);
    let (code, text) = call(
        "GET",
        &format!("{base}/tenants/acme/tokens"),
        Some(OPERATOR),
        &[],
        None,
    );
    assert_eq!(code, 200, "{text}");
    let list = json_of(&text);
    let id = list["tokens"][0]["id"].as_str().unwrap().to_string();
    assert!(
        !text.contains(acme.as_str()),
        "a list shows no token: {text}"
    );
    let kept = std::fs::read_to_string(runs.join(".access/acme.json")).unwrap();
    assert!(!kept.contains(acme.as_str()), "{kept}");
    // Nothing of it in the tenant's own folder.
    let folder = runs.join("tenants/acme");
    for e in std::fs::read_dir(&folder).unwrap().flatten() {
        if e.path().is_file() {
            let t = std::fs::read_to_string(e.path()).unwrap_or_default();
            assert!(!t.contains(acme.as_str()), "{}", e.path().display());
        }
    }
    let (code, text) = call(
        "DELETE",
        &format!("{base}/tenants/acme/tokens/{id}"),
        Some(OPERATOR),
        &[],
        None,
    );
    assert_eq!(code, 200, "{text}");
    let (code, _) = call(
        "GET",
        &format!("{base}/tenants/acme/runs?as=owner"),
        Some(acme),
        &[],
        None,
    );
    assert_eq!(code, 401, "a token taken back");
    // A token made up in the right shape, for the right tenant, opens nothing.
    let forged = format!("lt1.acme.{}", "0".repeat(64));
    let (code, _) = call(
        "GET",
        &format!("{base}/tenants/acme/runs?as=owner"),
        Some(&forged),
        &[],
        None,
    );
    assert_eq!(code, 401);
    // The default tenant has none: its routes are the operator's.
    let (code, text) = call(
        "POST",
        &format!("{base}/tenants/default/tokens"),
        Some(OPERATOR),
        &[],
        None,
    );
    assert!(code == 400 || code == 404, "{code} {text}");
}

/// `leash tenants <program> token <id> --runs <runs>` issues one the server
/// takes, from the same store.
#[test]
fn the_command_line_issues_a_token_the_server_takes() {
    let (base, runs) = serve_program("cli");
    let (code, _) = call(
        "PUT",
        &format!("{base}/tenants/acme"),
        Some(OPERATOR),
        &[],
        None,
    );
    assert_eq!(code, 200);
    let program = runs.parent().unwrap().join("cli");
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args([
            "tenants",
            &s(&program),
            "token",
            "acme",
            "--runs",
            &s(&runs),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let token = String::from_utf8_lossy(&out.stdout).trim().to_string();
    assert!(token.starts_with("lt1.acme."), "{token}");
    let (code, text) = call(
        "GET",
        &format!("{base}/tenants/acme/runs?as=owner"),
        Some(&token),
        &[],
        None,
    );
    assert_eq!(code, 200, "{text}");
    let (code, _) = call(
        "GET",
        &format!("{base}/runs?as=owner"),
        Some(&token),
        &[],
        None,
    );
    assert_eq!(code, 403);
}

// ---------------------------------------------------------------------------
// A workspace

const WS: &str = r#"
workspace pair {
  goal:    "a says, b hears"
  members: ["a", "b"]
  outside: [ping]
}
"#;

const A: &str = r#"
use roles { owner }

public type Note { text: Text }
public signal said: Note
signal ping: Note

workflow relay(n: Note) -> Text {
  on signal ping as owner
  emit said(n)
  return n.text
}
"#;

const B: &str = r#"
use roles { owner }
use a { said }

workflow hear(n: Note) -> Text {
  on signal said as owner
  return n.text
}
"#;

/// In a workspace, a tenant's token opens its tenant's routes of every
/// member, and of the workspace's own routes its own signals only.
#[test]
fn in_a_workspace_a_tenant_token_is_held_to_its_tenant_too() {
    env();
    let d = dir("ws");
    for (f, src) in [
        ("workspace.leash", WS),
        ("a/main.leash", A),
        ("b/main.leash", B),
    ] {
        let p = d.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, src).unwrap();
    }
    let ws = leash::workspace::load(&s(&d)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let runs = dir("ws-runs");
    let port = free_port();
    let r = s(&runs);
    std::thread::spawn(move || {
        leash::serve::serve_workspace(ws, &r, &format!("127.0.0.1:{port}"), false).unwrap();
    });
    wait_for(port);
    let base = format!("http://127.0.0.1:{port}");
    let mut tokens = vec![];
    for t in ["acme", "bolt"] {
        for m in ["a", "b"] {
            let (code, text) = call(
                "PUT",
                &format!("{base}/members/{m}/tenants/{t}"),
                Some(OPERATOR),
                &[],
                None,
            );
            assert_eq!(code, 200, "{text}");
        }
        let (code, text) = call(
            "POST",
            &format!("{base}/members/a/tenants/{t}/tokens"),
            Some(OPERATOR),
            &[],
            None,
        );
        assert_eq!(code, 201, "{text}");
        tokens.push(json_of(&text)["token"].as_str().unwrap().to_string());
    }
    let (acme, bolt) = (&tokens[0], &tokens[1]);
    // One store for the workspace: issued through `a`, taken by `b`.
    for m in ["a", "b"] {
        let (code, text) = call(
            "GET",
            &format!("{base}/members/{m}/tenants/acme/runs?as=owner"),
            Some(acme),
            &[],
            None,
        );
        assert_eq!(code, 200, "{m}: {text}");
        let (code, _) = call(
            "GET",
            &format!("{base}/members/{m}/tenants/acme/runs?as=owner"),
            Some(bolt),
            &[],
            None,
        );
        assert_eq!(code, 403, "{m}");
        let (code, _) = call(
            "GET",
            &format!("{base}/members/{m}/runs?as=owner"),
            Some(acme),
            &[],
            None,
        );
        assert_eq!(code, 403, "{m}");
    }
    // The workspace's own routes, read out of its source.
    let front = arms(body_of(&source("serve.rs"), "front_request"), "x1");
    assert!(front.iter().any(|(_, p)| p == "/org"), "{front:?}");
    for (method, path) in &front {
        if path.starts_with("/members") {
            continue;
        }
        let (code, text) = call(method, &format!("{base}{path}"), Some(acme), &[], None);
        assert_eq!(
            code, 403,
            "{method} {path} with a tenant's token: {code} {text}"
        );
    }
    let ping = json!({"signal": "ping", "value": {"text": "hi"}, "as": "owner"});
    let (code, text) = call(
        "POST",
        &format!("{base}/tenants/acme/signals"),
        Some(acme),
        &[],
        Some(ping.clone()),
    );
    assert!(!refused(code), "acme's own signal: {code} {text}");
    let (code, _) = call(
        "POST",
        &format!("{base}/tenants/acme/signals"),
        Some(bolt),
        &[],
        Some(ping.clone()),
    );
    assert_eq!(code, 403);
    let (code, _) = call(
        "POST",
        &format!("{base}/signals"),
        Some(acme),
        &[("X-Leash-Tenant", "acme")],
        Some(ping),
    );
    assert_eq!(code, 403);
}
