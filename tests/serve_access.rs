//! Who opens what on `leash serve`: the operator's `LEASH_TOKEN` every route,
//! a tenant's token its own tenant's routes and nothing else.
//!
//! The routes are not listed here by hand. They are read out of the server's
//! own source (`src/serve.rs` and the modules it hands a path to), so a route
//! added there is tried here the day it lands: each one, as another tenant,
//! with that tenant's token, must be refused before it is looked up.

mod support_port;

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

workflow price(item: Text) -> Text {
  route get "/price/{item}" as visitor { key: ACCESS_TEST_DOOR_KEY }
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
    support_port::free_port()
}

/// Every test of this file sets the same operator token: the variable is the
/// process's, and the servers read it as they start.
fn env() {
    std::env::set_var("LEASH_TOKEN", OPERATOR);
    std::env::remove_var("LEASH_TOKEN_PREVIOUS");
    std::env::set_var("ACCESS_TEST_DOOR_KEY", "door-key");
    std::env::set_var("ACCESS_TEST_DOOR_KEY__ACME", "acme-door-key");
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
    let re = regex::Regex::new(
        r#"\(\s*("[A-Z]+"(?:\s*\|\s*"[A-Z]+")*|_|m)\s*,\s*((?:\[[^\]]*\]\s*\|?\s*)+),?\s*\)"#,
    )
    .unwrap();
    let slice = regex::Regex::new(r#"\[([^\]]*)\]"#).unwrap();
    // Every `(<method>, [` of the body is an arm this reads, or the test
    // stops: a route written in a shape it does not know is not passed over.
    let stringly = regex::Regex::new(r#"\(\s*("[A-Z]+"|_|m)\s*,\s*"[^"]*"\s*\)"#).unwrap();
    if let Some(m) = stringly.find(body) {
        panic!(
            "a route arm matched on a whole path (`{}`): this test reads arms over segments; teach `arms` its shape",
            m.as_str()
        );
    }
    let any = regex::Regex::new(r#"\(\s*([^,()\[\]]+?)\s*,\s*\["#).unwrap();
    let seen: Vec<&str> = any
        .captures_iter(body)
        .map(|c| c.get(1).unwrap().as_str())
        .collect();
    let read = re.captures_iter(body).count();
    assert_eq!(
        seen.len(),
        read,
        "a route arm the test cannot read (its method is bound as one of {seen:?}): teach `arms` its shape"
    );
    let mut out = vec![];
    for c in re.captures_iter(body) {
        let methods: Vec<String> = match &c[1] {
            "_" | "m" => vec!["GET".into(), "POST".into()],
            m => m
                .split('|')
                .map(|m| m.trim().trim_matches('"').to_string())
                .collect(),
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

/// The modules `handle_request` hands a path to (`crate::<module>::route(`,
/// or `<module>::route(` for one of the server's own), found in its source
/// and not listed here.
fn route_modules() -> Vec<String> {
    let re = regex::Regex::new(r"\b(\w+)::route\(").unwrap();
    let mut out: Vec<String> = re
        .captures_iter(body_of(&source("serve.rs"), "handle_request"))
        .map(|c| c[1].to_string())
        .collect();
    out.sort();
    out.dedup();
    assert!(out.len() >= 4, "too few modules read: {out:?}");
    // And every `fn route(` of the source is one of them: a module reached
    // another way (an alias, a path of its own) is not passed over.
    let has_route = regex::Regex::new(r"\bfn route\(").unwrap();
    for file in rust_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src")) {
        let text = std::fs::read_to_string(&file).unwrap();
        if !has_route.is_match(&text) {
            continue;
        }
        let name = match file.file_stem().unwrap().to_str().unwrap() {
            "mod" => file
                .parent()
                .unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string(),
            n => n.to_string(),
        };
        assert!(
            out.contains(&name),
            "{} has a `fn route(` that `handle_request` does not hand a path to as `crate::{name}::route(`: this test cannot read its routes",
            file.display()
        );
    }
    out
}

fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(rust_files(&p));
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
    out
}

/// The routes of a tenant's server: those `handle_request` matches, and
/// those of every module it hands a path to (`notes`, `carried`, `once`,
/// `memory`, `rules`, ...).
fn tenant_routes() -> Vec<(String, String)> {
    let mut all = arms(body_of(&source("serve.rs"), "handle_request"), "x1");
    for m in route_modules() {
        // The server's own are in its folder, and may have a namesake beside.
        let own = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("src/serve/{m}.rs"));
        let file = match own.is_file() {
            true => format!("serve/{m}.rs"),
            false => format!("{m}.rs"),
        };
        all.extend(arms(body_of(&source(&file), "route"), "x1"));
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

/// The paths the server answers by their whole text rather than by a match
/// of segments (`req.path == "/metrics"`, a probe's `"health" =>`), in every
/// function that answers before or around the routes. Each must be one this
/// test knows what to expect of (`FIXED`).
fn fixed_paths() -> Vec<String> {
    let src = source("serve.rs");
    let literal = regex::Regex::new(r#"path[^=;\n]*==\s*"([^"]+)""#).unwrap();
    let probe = regex::Regex::new(r#"(?m)^\s*"([a-z][a-z./-]*)"\s*(?:if [^=]*)?=>"#).unwrap();
    let mut out = vec![];
    for f in ["handle_request", "front_request", "operations"] {
        for c in literal.captures_iter(body_of(&src, f)) {
            out.push(c[1].trim_matches('/').to_string());
        }
    }
    for c in probe.captures_iter(body_of(&src, "probe")) {
        out.push(c[1].to_string());
    }
    // A path told apart another way (`starts_with`, `matches!` over the
    // path or its segments) must be one this test knows of.
    let prefix =
        regex::Regex::new(r#"(?:starts_with|strip_prefix|ends_with)\(\s*"([^"]*)""#).unwrap();
    let matched = regex::Regex::new(r#"matches!\(\s*([^,]+),"#).unwrap();
    for f in ["handle_request", "front_request", "operations", "probe"] {
        let body = body_of(&src, f);
        if let Some(c) = prefix
            .captures_iter(body)
            .find(|c| !NOT_PATHS.contains(&&c[1]))
        {
            panic!(
                "`{f}` tells a path by `{}`: add it to the paths this test knows",
                &c[0]
            );
        }
        for c in matched.captures_iter(body) {
            let subject = c[1].trim();
            if !["path", "rest", "segments"]
                .iter()
                .any(|w| subject.contains(w))
            {
                continue;
            }
            assert!(
                MATCHED.iter().any(|(g, s, _)| *g == f && *s == subject),
                "`{f}` tells a path by `matches!({subject}, ...)`: add it to MATCHED with what covers it"
            );
        }
    }
    out.sort();
    out.dedup();
    for p in &out {
        assert!(
            FIXED.iter().any(|(f, _)| f == p),
            "`/{p}` is answered by the server and this test does not know who may call it: add it to FIXED"
        );
    }
    out
}

/// Literals a request handler may test a prefix or suffix of that are not
/// a path: a header's value, so a check on one does not read as a route.
const NOT_PATHS: [&str; 1] = ["Bearer "];

/// The paths told apart by a `matches!` and not by an arm, and what covers
/// each.
const MATCHED: [(&str, &str, &str); 2] = [
    // Whether a POST to a tenant that is not there yet makes it: the routes
    // themselves are arms, tried in the matrix.
    ("handle_request", "rest.trim_matches('/')", "the matrix"),
    // A tenant token's one route of a workspace: `POST /tenants/{own}/signals`,
    // tried in the workspace test.
    ("front_request", "segments.as_slice()", "the workspace test"),
];

/// What a tenant's token gets of each path answered whole, and why.
const FIXED: [(&str, &str); 4] = [
    // An orchestrator's probe carries no token and is told nothing of runs.
    ("health", "public"),
    ("ready", "public"),
    // Lists the endpoints the token presented would open: a tenant token is
    // no door's key, so the keyed doors are not listed to it.
    (".well-known/leash.json", "doors"),
    // Every tenant's figures: the operator's.
    ("metrics", "operator"),
];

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

/// Who a tenant is, the operator says: a stranger who makes a name up at a door
/// that is open to anyone has no new folder, and no new count of its limit.
#[test]
fn a_stranger_at_an_open_door_makes_no_tenant() {
    env();
    let p = dir("open-door");
    let src = r#"
use roles { owner, visitor }
workflow hello() -> Text {
  route get "/hello" as visitor { open: yes  reply: text  limit: 2 per hour }
  access { run: [visitor, owner] }
  return "hello"
}
workflow quote() -> Text {
  expose "/quote" as visitor { key: ACCESS_TEST_DOOR_KEY }
  access { run: [visitor, owner] }
  return "quote"
}
"#;
    std::fs::write(p.join("main.leash"), src).unwrap();
    let runs = dir("open-door-runs");
    let program = leash::Program::load(&s(&p)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let port = free_port();
    let r = s(&runs);
    std::thread::spawn(move || {
        leash::serve::serve(program, &r, &format!("127.0.0.1:{port}")).unwrap();
    });
    wait_for(port);
    let base = format!("http://127.0.0.1:{port}");
    let get = |at: &str| call("GET", &format!("{base}{at}"), None, &[], None).0;
    assert_eq!(
        [get("/hello"), get("/hello"), get("/hello")],
        [200, 200, 429]
    );
    assert_eq!(get("/tenants/new/hello"), 404);
    let named = [("x-leash-tenant", "new")];
    let (code, _) = call("GET", &format!("{base}/hello"), None, &named, None);
    assert_eq!(code, 404);
    let quote = |t: &str, key: &str| {
        let at = format!("{base}/tenants/{t}/quote");
        call("POST", &at, Some(key), &[], None).0
    };
    assert_eq!(quote("other", "door-key"), 404);
    assert!(!runs.join("tenants").exists());
    // The key that the operator set for it says that there is such a tenant.
    assert_eq!(quote("acme", "wrong"), 404);
    assert_eq!(quote("acme", "acme-door-key"), 201);
    // And one that the operator made is there for everybody.
    let made = call(
        "PUT",
        &format!("{base}/tenants/new"),
        Some(OPERATOR),
        &[],
        None,
    );
    assert_eq!(made.0, 200, "{}", made.1);
    assert_eq!(get("/tenants/new/hello"), 200);
}

/// The paths answered whole (probes, `/metrics`, the endpoints' list) give
/// a tenant's token what `FIXED` says, on the server and on a tenant's path.
#[test]
fn the_paths_answered_whole_give_a_tenant_token_nothing_of_the_operators() {
    let (base, _) = serve_program("fixed");
    let acme = tenants_with_tokens(&base, &["acme"]).remove(0);
    let paths = fixed_paths();
    assert_eq!(paths.len(), FIXED.len(), "{paths:?}");
    for (path, what) in FIXED {
        for url in [
            format!("{base}/{path}"),
            format!("{base}/tenants/acme/{path}"),
        ] {
            let (code, text) = call("GET", &url, Some(&acme), &[], None);
            match what {
                "public" => {
                    if url.contains("/tenants/") {
                        continue;
                    }
                    assert!(code == 200 || code == 503, "{url}: {code} {text}");
                    assert!(!text.contains("acme"), "{url}: {text}");
                }
                "doors" => {
                    assert!(
                        refused(code) || !text.contains("/quote"),
                        "{url}: a keyed door listed to a tenant token: {code} {text}"
                    );
                }
                _ => assert!(refused(code) || code == 404, "{url}: {code} {text}"),
            }
        }
    }
    // The door's own key does see its door listed: the list is not empty
    // for want of a door.
    let (code, text) = call(
        "GET",
        &format!("{base}/.well-known/leash.json"),
        Some("door-key"),
        &[],
        None,
    );
    assert!(code == 200 && text.contains("/quote"), "{code} {text}");
    let (code, text) = call("GET", &format!("{base}/metrics"), Some(OPERATOR), &[], None);
    assert!(code == 200 || code == 404, "{code} {text}");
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
    // Nor of a plain address, on its own server or on the operator's: the key
    // a tenant has there is what opens it, and the shared one does not.
    for token in [&tokens[0], &tokens[1]] {
        for at in ["/tenants/acme/price/mug", "/price/mug"] {
            let (code, text) = call("GET", &format!("{base}{at}"), Some(token), &[], None);
            assert!(refused(code) || code == 404, "{at}: {code} {text}");
        }
    }
    let at = format!("{base}/tenants/acme/price/mug");
    let (code, text) = call("GET", &at, Some("door-key"), &[], None);
    assert_eq!(code, 401, "{text}");
    let (code, text) = call("GET", &at, Some("acme-door-key"), &[], None);
    assert!(code == 200 && text.contains("mug"), "{code} {text}");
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

/// A feed of a run opened with a tenant's token is closed once the token is
/// taken back: a revoke is not only for the calls after it.
#[test]
fn a_feed_opened_with_a_token_taken_back_is_closed() {
    use std::io::{Read, Write};
    let (base, _) = serve_program("feed");
    let acme = tenants_with_tokens(&base, &["acme"]).remove(0);
    let (code, text) = call(
        "POST",
        &format!("{base}/tenants/acme/runs"),
        Some(&acme),
        &[],
        Some(json!({"workflow": "main", "as": "owner", "inputs": {}})),
    );
    assert_eq!(code, 201, "{text}");
    let run = json_of(&text)["id"].as_str().unwrap().to_string();
    let port = base.rsplit(':').next().unwrap().to_string();
    let mut feed = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
    // Read for ten seconds at most: a feed that is never closed keeps
    // sending its `: waiting`, and must fail the test, not hang it.
    feed.set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    write!(
        feed,
        "GET /tenants/acme/runs/{run}/events?as=owner HTTP/1.1\r\nhost: localhost\r\nauthorization: Bearer {acme}\r\n\r\n"
    )
    .unwrap();
    let opened = std::time::Instant::now();
    let reader = std::thread::spawn(move || {
        let mut got = Vec::new();
        let mut buf = [0u8; 4096];
        while opened.elapsed() < Duration::from_secs(10) {
            match feed.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => got.extend_from_slice(&buf[..n]),
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(_) => break,
            }
        }
        String::from_utf8_lossy(&got).to_string()
    });
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!reader.is_finished(), "the feed closed before the revoke");
    let (code, text) = call(
        "DELETE",
        &format!("{base}/tenants/acme/tokens"),
        Some(OPERATOR),
        &[],
        None,
    );
    assert_eq!(code, 200, "{text}");
    let began = std::time::Instant::now();
    let got = reader.join().unwrap();
    assert!(began.elapsed() < Duration::from_secs(5), "{got}");
    assert!(got.contains("run.started"), "{got}");
    assert!(got.contains("event: revoked"), "{got}");
}

/// Two processes giving tokens out at once, the server and `leash tenants`,
/// lose none of each other's; a store that cannot be read is not written
/// over (an issue would keep only its own token, the others gone).
#[test]
fn the_token_store_is_written_by_one_process_at_a_time_and_never_over_a_bad_one() {
    let (base, runs) = serve_program("store");
    let (code, _) = call(
        "PUT",
        &format!("{base}/tenants/acme"),
        Some(OPERATOR),
        &[],
        None,
    );
    assert_eq!(code, 200);
    let program = runs.parent().unwrap().join("store");
    let children: Vec<_> = (0..6)
        .map(|_| {
            Command::new(env!("CARGO_BIN_EXE_leash"))
                .args([
                    "tenants",
                    &s(&program),
                    "token",
                    "acme",
                    "--runs",
                    &s(&runs),
                ])
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap()
        })
        .collect();
    let mut served = vec![];
    for _ in 0..12 {
        served.push(std::thread::spawn({
            let base = base.clone();
            move || {
                call(
                    "POST",
                    &format!("{base}/tenants/acme/tokens"),
                    Some(OPERATOR),
                    &[],
                    None,
                )
                .0
            }
        }));
    }
    for mut c in children {
        assert!(c.wait().unwrap().success());
    }
    for t in served {
        assert_eq!(t.join().unwrap(), 201);
    }
    let (code, text) = call(
        "GET",
        &format!("{base}/tenants/acme/tokens"),
        Some(OPERATOR),
        &[],
        None,
    );
    assert_eq!(code, 200, "{text}");
    assert_eq!(
        json_of(&text)["tokens"].as_array().unwrap().len(),
        18,
        "{text}"
    );

    let store = runs.join(".access/acme.json");
    std::fs::write(&store, "{\"tokens\": [ half written").unwrap();
    let (code, text) = call(
        "POST",
        &format!("{base}/tenants/acme/tokens"),
        Some(OPERATOR),
        &[],
        None,
    );
    assert_eq!(code, 400, "{text}");
    assert!(text.contains("not a token store"), "{text}");
    assert_eq!(
        std::fs::read_to_string(&store).unwrap(),
        "{\"tokens\": [ half written"
    );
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

    // Every token of a tenant goes only when that is said.
    let leash = |extra: &[&str]| {
        let mut args = vec![
            "tenants".to_string(),
            s(&program),
            "revoke".into(),
            "acme".into(),
        ];
        args.extend(extra.iter().map(|a| a.to_string()));
        args.extend(["--runs".to_string(), s(&runs)]);
        Command::new(env!("CARGO_BIN_EXE_leash"))
            .args(&args)
            .output()
            .unwrap()
    };
    let out = leash(&[]);
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("--all"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let (code, _) = call(
        "GET",
        &format!("{base}/tenants/acme/runs?as=owner"),
        Some(&token),
        &[],
        None,
    );
    assert_eq!(code, 200, "a revoke that was refused took the token back");
    let out = leash(&["--all"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let (code, _) = call(
        "GET",
        &format!("{base}/tenants/acme/runs?as=owner"),
        Some(&token),
        &[],
        None,
    );
    assert_eq!(code, 401);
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
    assert!(front.iter().any(|(_, p)| p == "/members"), "{front:?}");
    for (method, path) in &front {
        // A member's own routes are tried above, each as its tenant.
        if path.starts_with("/members/") {
            continue;
        }
        let (code, text) = call(method, &format!("{base}{path}"), Some(acme), &[], None);
        assert_eq!(
            code, 403,
            "{method} {path} with a tenant's token: {code} {text}"
        );
    }
    for (path, what) in FIXED {
        let (code, text) = call("GET", &format!("{base}/{path}"), Some(acme), &[], None);
        match what {
            "public" => assert!(code == 200 || code == 503, "/{path}: {code} {text}"),
            "doors" => assert!(code == 200, "/{path}: {code} {text}"),
            _ => assert!(refused(code) || code == 404, "/{path}: {code} {text}"),
        }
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

/// No program takes a path of the server for its own page: every first word
/// the server answers under is refused in a `route`.
#[test]
fn a_route_takes_no_path_of_the_servers() {
    let mut own: Vec<String> = tenant_routes().into_iter().map(|(_, p)| p).collect();
    own.extend(fixed_paths());
    let first = |p: &String| {
        let p = p
            .trim_matches('/')
            .strip_prefix("tenants/acme/")
            .unwrap_or(p.trim_matches('/'));
        p.split('/').next().unwrap_or("").to_string()
    };
    let mut words: Vec<String> = own.iter().map(first).filter(|w| !w.is_empty()).collect();
    words.sort();
    words.dedup();
    assert!(words.len() > 15, "{words:?}");
    // One where people sign in to a service: a server has pages of its own
    // for that, and only then.
    let signs_in = "api calendar {\n  url: \"https://cal.example.com\"\n  oauth { account: per person  issuer: \"https://id.example.com\"  client: CAL_CLIENT  secret: CAL_SECRET }\n  tool events() -> Json reads get \"/events\" \"What is on.\"\n}\n";
    for w in words {
        let src = format!(
            "use roles {{ owner, visitor }}\n{signs_in}workflow w() -> Text {{\n  route get \"/{w}\" as visitor {{ open: yes }}\n  access {{ run: [owner, visitor] }}\n  return \"x\"\n}}\n"
        );
        let said = match leash::Program::parse(&src) {
            Ok(_) => panic!("`/{w}` is the server's, and a program may take it"),
            Err(e) => e.join("\n"),
        };
        let dotted = w.starts_with('.') && said.contains("each part of a path");
        assert!(
            dotted || said.contains(&format!("`/{w}` is the server's own")),
            "{said}"
        );
    }
}
