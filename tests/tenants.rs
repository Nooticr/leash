//! One program serving many client businesses: a tenant's state is a folder,
//! and nothing a tenant does reaches another's. These tests try to read one
//! tenant's data from another through every path there is (the server's
//! routes, the header, the command line, the inbox, the engine, the log
//! between members) and must fail; they also play two tenants of one program
//! at once, with signals interleaved, and a noisy tenant at its quota beside
//! a quiet one.

mod support_port;

use leash::host::{open_spec, Call, Host, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::Write;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

// ---------------------------------------------------------------------------
// Scaffolding

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-tenants-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn s(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

/// A program folder: `main.leash` and the profile files.
fn program_dir(name: &str, src: &str, profiles: &[(&str, &str)]) -> PathBuf {
    let d = dir(name);
    std::fs::write(d.join("main.leash"), src).unwrap();
    std::fs::create_dir_all(d.join("tenants")).unwrap();
    for (id, json) in profiles {
        std::fs::write(d.join("tenants").join(format!("{id}.json")), json).unwrap();
    }
    d
}

/// A shop: waits for a `ping` that names it, keeps a note and a queue.
const SHOP: &str = r#"
use roles { owner }

tenant Shop {
  name:  Text
  limit: Int = 5000
}

signal ping: Text

type Fix { store: Text, problem: Text }
queue fixes: Fix by store

workflow main(who: Text = "x") -> Text {
  access { run: [owner]  watch: [owner]  decide: [owner] }
  notes { runs: Int = 0 }
  wait for signal ping where reply == who timeout 1d -> reply
  return "{tenant.name} heard {reply} (limit {tenant.limit})"
}
"#;

const ACME: &str = r#"{"name": "Acme", "limit": 8000}"#;
const BOLT: &str = r#"{"name": "Bolt"}"#;

struct Nothing;
impl Host for Nothing {
    fn turn(&mut self, _: &TurnRequest) -> Result<Turn, String> {
        panic!("a model was asked")
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, full: &str, _: &Value) -> Result<Value, String> {
        panic!("tool {full} was called")
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        panic!("a judge was asked")
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

fn serve(program: Program, runs: &Path) -> String {
    let port = support_port::free_port();
    let runs = s(runs);
    std::thread::spawn(move || {
        leash::serve::serve(program, &runs, &format!("127.0.0.1:{port}")).unwrap();
    });
    for _ in 0..300 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    format!("http://127.0.0.1:{port}")
}

fn call(method: &str, url: &str, headers: &[(&str, &str)], body: Option<Value>) -> (u16, Value) {
    let mut req = ureq::request(method, url).timeout(Duration::from_secs(20));
    for (k, v) in headers {
        req = req.set(k, v);
    }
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

fn get(url: &str) -> (u16, Value) {
    call("GET", url, &[], None)
}

fn post(url: &str, body: Value) -> (u16, Value) {
    call("POST", url, &[], Some(body))
}

/// Begins a run of `main` for a tenant, as the server sees a call.
fn begin(base: &str, tenant: &str, who: &str) -> String {
    let (code, v) = post(
        &format!("{base}/tenants/{tenant}/runs"),
        json!({"workflow": "main", "inputs": {"who": who}, "as": "owner"}),
    );
    assert_eq!(code, 201, "{tenant}: {v}");
    v["id"].as_str().unwrap().to_string()
}

fn state(base: &str, tenant: &str, id: &str) -> Value {
    get(&format!("{base}/tenants/{tenant}/runs/{id}?as=owner")).1
}

fn until(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..400 {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("never: {what}");
}

fn waits(base: &str, tenant: &str, id: &str) {
    until(&format!("{tenant}/{id} waits"), || {
        state(base, tenant, id)["state"] == "waiting"
    });
}

fn ping(base: &str, tenant: &str, who: &str, id: &str) -> (u16, Value) {
    post(
        &format!("{base}/tenants/{tenant}/signals"),
        json!({"signal": "ping", "value": who, "as": "owner", "id": id}),
    )
}

fn leash(args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .env_remove("LEASH_TENANTS")
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

fn first_line(journal: &Path) -> Value {
    let text = std::fs::read_to_string(journal).unwrap();
    serde_json::from_str(text.lines().next().unwrap()).unwrap()
}

// ---------------------------------------------------------------------------
// The identity of a tenant

#[test]
fn an_id_is_a_safe_identifier_wherever_it_comes_in() {
    for ok in ["acme", "shop-1", "a_b", "0x", "default"] {
        assert!(leash::tenant::valid(ok), "{ok}");
    }
    for bad in [
        "",
        "Acme",
        "..",
        "a/b",
        "a.b",
        "-a",
        "a b",
        "a\\b",
        "é",
        "x\0y",
        &"a".repeat(64),
    ] {
        assert!(!leash::tenant::valid(bad), "{bad:?}");
        assert!(
            leash::tenant::dir_of(Path::new("runs"), bad).is_err(),
            "{bad:?}"
        );
    }
    // The folder is derived from the id, and no id leaves the runs folder.
    let d = leash::tenant::dir_of(Path::new("runs"), "acme").unwrap();
    assert_eq!(d, Path::new("runs/tenants/acme"));
    assert_eq!(
        leash::tenant::dir_of(Path::new("runs"), "default").unwrap(),
        Path::new("runs")
    );

    let p = program_dir("ids", SHOP, &[("acme", ACME)]);
    let base = serve(Program::load(&s(&p)).unwrap(), &dir("ids-runs"));
    for bad in ["a.b", "A", "acme%2f..%2fbolt", "a%00b"] {
        let (code, v) = post(
            &format!("{base}/tenants/{bad}/runs"),
            json!({"workflow": "main", "as": "owner"}),
        );
        assert!(code == 400 || code == 404, "{bad}: {code} {v}");
    }
    // The header is checked as the path is.
    let (code, _) = call(
        "POST",
        &format!("{base}/runs"),
        &[("X-Leash-Tenant", "../acme")],
        Some(json!({"workflow": "main", "as": "owner"})),
    );
    assert_eq!(code, 400);
    // A call that names two tenants is refused.
    let (code, v) = call(
        "GET",
        &format!("{base}/tenants/acme/runs"),
        &[("X-Leash-Tenant", "bolt")],
        None,
    );
    assert_eq!(code, 400, "{v}");
    // Looking at a tenant that is not there makes nothing of it.
    let (code, _) = get(&format!("{base}/tenants/ghost/runs"));
    assert_eq!(code, 404);
    assert!(!dir("ids-runs").join("tenants").join("ghost").exists());
}

#[test]
fn the_engine_will_not_keep_a_tenants_run_in_another_folder() {
    let p = Program::load(&s(&program_dir(
        "misplaced",
        SHOP,
        &[("acme", ACME), ("bolt", BOLT)],
    )))
    .unwrap();
    let runs = dir("misplaced-runs");
    // A journal beside the others is the default tenant's.
    let there = s(&runs.join("r1.jsonl"));
    let e = Engine::new(&p, Nothing)
        .journal(&there)
        .tenant("acme")
        .run(Some("main"), &json!({}), &json!({}), "owner")
        .expect_err("refused");
    assert!(
        e.contains("tenant `acme`") && e.contains("tenants/acme"),
        "{e}"
    );
    // In the folder of another tenant.
    let bolt = runs.join("tenants").join("bolt");
    std::fs::create_dir_all(&bolt).unwrap();
    let e = Engine::new(&p, Nothing)
        .journal(&s(&bolt.join("r1.jsonl")))
        .tenant("acme")
        .run(Some("main"), &json!({}), &json!({}), "owner")
        .expect_err("refused");
    assert!(e.contains("tenant `bolt`'s"), "{e}");
    // An id that is no identifier.
    let e = Engine::new(&p, Nothing)
        .tenant("../x")
        .run(Some("main"), &json!({}), &json!({}), "owner")
        .expect_err("refused");
    assert!(e.contains("not a tenant id"), "{e}");
}

#[test]
fn a_run_keeps_its_tenant_and_the_audit_says_when_a_journal_was_moved() {
    let p = Program::load(&s(&program_dir(
        "audit",
        SHOP,
        &[("acme", ACME), ("bolt", BOLT)],
    )))
    .unwrap();
    let runs = dir("audit-runs");
    let acme = runs.join("tenants").join("acme");
    std::fs::create_dir_all(&acme).unwrap();
    let journal = s(&acme.join("r1.jsonl"));
    let run = Engine::new(&p, Nothing)
        .journal(&journal)
        .run(Some("main"), &json!({"who": "a"}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(run.outcome, Outcome::Waiting));
    // Said once, on the first line, with the profile; the folder was enough.
    let first = first_line(&acme.join("r1.jsonl"));
    assert_eq!(first["data"]["tenant"], "acme");
    assert_eq!(
        first["data"]["profile"],
        json!({"name": "Acme", "limit": 8000})
    );
    assert!(p.audit(&journal).unwrap().problems.is_empty());

    // Resumed as another tenant: not played.
    let e = Engine::new(&p, Nothing)
        .journal(&journal)
        .tenant("bolt")
        .run(Some("main"), &json!({}), &json!({}), "owner")
        .expect_err("refused");
    assert!(
        e.contains("tenant `acme`") || e.contains("tenant `bolt`"),
        "{e}"
    );

    // Moved to the default tenant's folder, or to bolt's: the audit says so.
    let moved = runs.join("r1.jsonl");
    std::fs::copy(&journal, &moved).unwrap();
    let a = p.audit(&s(&moved)).unwrap();
    assert!(
        a.problems
            .iter()
            .any(|m| m.contains("tenant `acme`") && m.contains("tenant `default`")),
        "{:?}",
        a.problems
    );
    let bolt = runs.join("tenants").join("bolt");
    std::fs::create_dir_all(&bolt).unwrap();
    std::fs::copy(&journal, bolt.join("r1.jsonl")).unwrap();
    let a = p.audit(&s(&bolt.join("r1.jsonl"))).unwrap();
    assert!(
        a.problems.iter().any(|m| m.contains("tenant `bolt`")),
        "{:?}",
        a.problems
    );
    // ... and the engine will not play it there.
    let e = Engine::new(&p, Nothing)
        .journal(&s(&bolt.join("r1.jsonl")))
        .run(Some("main"), &json!({}), &json!({}), "owner")
        .expect_err("refused");
    assert!(e.contains("belongs to tenant `acme`"), "{e}");
}

// ---------------------------------------------------------------------------
// The profile

#[test]
fn the_profile_is_held_to_its_declaration_before_a_run_begins() {
    let p = program_dir(
        "profile",
        SHOP,
        &[
            ("acme", ACME),
            ("nameless", r#"{"limit": 1}"#),
            ("wrong", r#"{"name": "W", "limit": "lots"}"#),
            ("extra", r#"{"name": "E", "colour": "red"}"#),
            ("notjson", "{"),
        ],
    );
    let program = Program::load(&s(&p)).unwrap();
    let file = &program.file;
    // Defaults fill in what is left out.
    let ok = leash::tenant::from_file(file, "acme").unwrap();
    assert_eq!(ok, json!({"name": "Acme", "limit": 8000}));
    let no_limit = leash::tenant::resolve(file, "x", &json!({"name": "X"})).unwrap();
    assert_eq!(no_limit["limit"], 5000);
    for (id, why) in [
        ("nameless", "lacks `name`"),
        ("wrong", "field `limit`"),
        ("extra", "`colour`, which `tenant Shop` does not declare"),
        ("notjson", "not JSON"),
        ("missing", "no profile"),
    ] {
        let e = leash::tenant::from_file(file, id).unwrap_err();
        assert!(
            e.contains(&format!("tenant `{id}`")) && e.contains(why),
            "{id}: {e}"
        );
    }
    // The engine refuses the run, with that message, and writes nothing.
    let runs = dir("profile-runs");
    let folder = runs.join("tenants").join("nameless");
    std::fs::create_dir_all(&folder).unwrap();
    let journal = folder.join("r.jsonl");
    let e = Engine::new(&program, Nothing)
        .journal(&s(&journal))
        .run(Some("main"), &json!({}), &json!({}), "owner")
        .expect_err("refused");
    assert!(e.contains("lacks `name`"), "{e}");
    assert!(!journal.exists() || std::fs::read_to_string(&journal).unwrap().is_empty());
    // `leash check` holds every file of `tenants/` to the declaration.
    let (code, out) = leash(&["check", &s(&p)]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("lacks `name`") && out.contains("colour"),
        "{out}"
    );
    let (code, out) = leash(&["tenants", &s(&p), "check"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("ok: tenant `acme`"), "{out}");
    let good = program_dir("profile-good", SHOP, &[("acme", ACME), ("bolt", BOLT)]);
    let (code, out) = leash(&["check", &s(&good)]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("2 profile(s) hold"), "{out}");
}

#[test]
fn a_run_played_again_reads_its_profile_from_its_first_line() {
    let p = program_dir("replay", SHOP, &[("acme", ACME)]);
    let program = Program::load(&s(&p)).unwrap();
    let runs = dir("replay-runs");
    let folder = runs.join("tenants").join("acme");
    std::fs::create_dir_all(&folder).unwrap();
    let journal = s(&folder.join("r.jsonl"));
    let run = Engine::new(&program, Nothing)
        .journal(&journal)
        .run(Some("main"), &json!({"who": "a"}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(run.outcome, Outcome::Waiting));
    // The operator changes the profile while the run waits: it is not read.
    std::fs::write(
        p.join("tenants/acme.json"),
        r#"{"name": "Renamed", "limit": 1}"#,
    )
    .unwrap();
    leash::receive_signal(&program, &folder, "ping", &json!("a"), "owner", Some("p1")).unwrap();
    let run = Engine::new(&program, Nothing)
        .journal(&journal)
        .run(Some("main"), &json!({}), &json!({}), "owner")
        .unwrap();
    match run.outcome {
        Outcome::Done(v) => assert_eq!(v, "Acme heard a (limit 8000)"),
        other => panic!("{other:?}"),
    }
    assert!(program.audit(&journal).unwrap().problems.is_empty());
}

#[test]
fn a_profile_may_come_from_a_tool() {
    let src = SHOP.replace(
        "limit: Int = 5000\n}",
        "limit: Int = 5000\n  from tool crm.client\n}",
    );
    let src = format!("api crm {{\n  url: \"http://crm.invalid\"\n  tool client(tenant: Text) -> Text  get \"/clients/{{tenant}}\"  \"One client.\"\n}}\n{src}");
    let program = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    struct Crm(std::sync::Arc<std::sync::Mutex<Vec<String>>>);
    impl Host for Crm {
        fn turn(&mut self, _: &TurnRequest) -> Result<Turn, String> {
            panic!("a model was asked")
        }
        fn tool_spec(&mut self, full: &str) -> ToolSpec {
            open_spec(full)
        }
        fn tool(&mut self, full: &str, args: &Value) -> Result<Value, String> {
            self.0.lock().unwrap().push(format!("{full} {args}"));
            Ok(json!({"name": "FromTool"}))
        }
        fn judge(
            &mut self,
            _: &leash::ast::AgentDecl,
            _: &str,
            _: &str,
            _: &Value,
        ) -> Option<bool> {
            None
        }
        fn handler(&mut self, _: &Call) -> Result<(), String> {
            Ok(())
        }
    }
    let calls = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let runs = dir("tool-runs");
    let folder = runs.join("tenants").join("zed");
    std::fs::create_dir_all(&folder).unwrap();
    let journal = s(&folder.join("r.jsonl"));
    let play = || {
        Engine::new(&program, Crm(calls.clone()))
            .journal(&journal)
            .run(Some("main"), &json!({"who": "z"}), &json!({}), "owner")
            .unwrap()
    };
    assert!(matches!(play().outcome, Outcome::Waiting));
    assert_eq!(
        first_line(&folder.join("r.jsonl"))["data"]["profile"],
        json!({"name": "FromTool", "limit": 5000})
    );
    // Read once: played again, it calls nothing.
    assert!(matches!(play().outcome, Outcome::Waiting));
    assert_eq!(
        calls.lock().unwrap().len(),
        1,
        "{:?}",
        calls.lock().unwrap()
    );
    assert!(calls.lock().unwrap()[0].contains("\"tenant\":\"zed\""));
}

// ---------------------------------------------------------------------------
// Two tenants, one server

#[test]
fn two_tenants_run_the_same_program_at_once_with_interleaved_signals() {
    let p = program_dir("two", SHOP, &[("acme", ACME), ("bolt", BOLT)]);
    let runs = dir("two-runs");
    let base = serve(Program::load(&s(&p)).unwrap(), &runs);

    // Interleaved: a1, b1, a2, b2 begin, each for a person of its own.
    let (a1, b1) = (begin(&base, "acme", "ana"), begin(&base, "bolt", "ben"));
    let (a2, b2) = (begin(&base, "acme", "ann"), begin(&base, "bolt", "bob"));
    for (t, id) in [("acme", &a1), ("bolt", &b1), ("acme", &a2), ("bolt", &b2)] {
        waits(&base, t, id);
    }
    // The ids are ids of the tenant's own folder: said once, at the start.
    assert!(runs
        .join("tenants/acme")
        .join(format!("{a1}.jsonl"))
        .exists());
    assert!(runs
        .join("tenants/bolt")
        .join(format!("{b1}.jsonl"))
        .exists());
    assert!(!runs.join(format!("{a1}.jsonl")).exists());

    // A signal of acme's, named for a person of bolt's: wakes nothing there.
    assert!(ping(&base, "acme", "ben", "s1").0 < 300);
    // The same id, for bolt: its own signal, not a repeat of acme's.
    let (code, v) = ping(&base, "bolt", "ben", "s1");
    assert!(code < 300, "{v}");
    until("b1 done", || state(&base, "bolt", &b1)["state"] == "done");
    assert_eq!(
        state(&base, "bolt", &b1)["output"],
        "Bolt heard ben (limit 5000)"
    );
    // acme's runs still wait: nothing of bolt's reached them.
    assert_eq!(state(&base, "acme", &a1)["state"], "waiting");
    assert_eq!(state(&base, "acme", &a2)["state"], "waiting");
    assert_eq!(state(&base, "bolt", &b2)["state"], "waiting");

    assert!(ping(&base, "acme", "ana", "s2").0 < 300);
    until("a1 done", || state(&base, "acme", &a1)["state"] == "done");
    assert_eq!(
        state(&base, "acme", &a1)["output"],
        "Acme heard ana (limit 8000)"
    );
    // The other of acme's, and the other of bolt's, are still waiting.
    assert_eq!(state(&base, "acme", &a2)["state"], "waiting");
    assert_eq!(state(&base, "bolt", &b2)["state"], "waiting");
    assert!(ping(&base, "bolt", "bob", "s2").0 < 300);
    assert!(ping(&base, "acme", "ann", "s3").0 < 300);
    until("a2 and b2 done", || {
        state(&base, "acme", &a2)["state"] == "done" && state(&base, "bolt", &b2)["state"] == "done"
    });
    assert_eq!(
        state(&base, "bolt", &b2)["output"],
        "Bolt heard bob (limit 5000)"
    );

    // Each journal names its tenant, and the audits pass.
    let program = Program::load(&s(&p)).unwrap();
    for (t, id) in [("acme", &a1), ("acme", &a2), ("bolt", &b1), ("bolt", &b2)] {
        let j = runs.join("tenants").join(t).join(format!("{id}.jsonl"));
        assert_eq!(first_line(&j)["data"]["tenant"], t);
        let a = program.audit(&s(&j)).unwrap();
        assert!(a.problems.is_empty(), "{t}: {:?}", a.problems);
    }
    // What the server says of them.
    let (_, list) = get(&format!("{base}/tenants"));
    let ids: Vec<&str> = list["tenants"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert!(
        ids.contains(&"acme") && ids.contains(&"bolt") && ids.contains(&"default"),
        "{list}"
    );
    let (_, one) = get(&format!("{base}/tenants/acme"));
    assert_eq!(one["runs"]["total"], 2);
    assert_eq!(one["profile"]["values"]["name"], "Acme");
}

#[test]
fn nothing_of_a_tenant_is_reached_from_another_by_any_route() {
    let p = program_dir("walls", SHOP, &[("acme", ACME), ("bolt", BOLT)]);
    let runs = dir("walls-runs");
    let base = serve(Program::load(&s(&p)).unwrap(), &runs);
    let a = begin(&base, "acme", "ana");
    let b = begin(&base, "bolt", "ben");
    // Two tenants' runs never share an id, even begun in one millisecond.
    assert_ne!(a, b);
    waits(&base, "acme", &a);
    waits(&base, "bolt", &b);
    // Something of acme's, kept: a note and a carried item.
    let (code, v) = call(
        "PUT",
        &format!("{base}/tenants/acme/notes/main/runs"),
        &[],
        Some(json!({"value": 7654321})),
    );
    assert_eq!(code, 200, "{v}");
    let (code, v) = post(
        &format!("{base}/tenants/acme/carried/fixes"),
        json!({"item": {"store": "north", "problem": "acme's secret"}}),
    );
    assert!(code < 300, "{v}");

    // Run ids: the other tenant, the default tenant, and the header, see none.
    let routes = ["", "/events", "/answers", "/cancel"];
    for who in ["bolt", "default", "nobody"] {
        for tail in routes {
            let url = match who {
                "default" => format!("{base}/runs/{a}{tail}?as=owner"),
                t => format!("{base}/tenants/{t}/runs/{a}{tail}?as=owner"),
            };
            let (code, _) = if tail == "/answers" || tail == "/cancel" {
                post(
                    &url,
                    json!({"ask": "x", "answer": "approve", "as": "owner"}),
                )
            } else {
                get(&url)
            };
            assert!(code == 404, "{who} {tail}: {code}");
        }
        // Listed? No.
        let url = match who {
            "default" => format!("{base}/runs?as=owner"),
            t => format!("{base}/tenants/{t}/runs?as=owner"),
        };
        let (code, v) = get(&url);
        if code == 200 {
            let text = v.to_string();
            assert!(!text.contains(&a), "{who} lists acme's run: {text}");
        }
    }
    let (code, _) = call(
        "GET",
        &format!("{base}/runs/{a}?as=owner"),
        &[("X-Leash-Tenant", "bolt")],
        None,
    );
    assert_eq!(code, 404);
    // Cancelling it from bolt's side leaves it waiting.
    let (code, _) = call(
        "DELETE",
        &format!("{base}/tenants/bolt/runs/{a}?as=owner"),
        &[],
        None,
    );
    assert_eq!(code, 404);
    assert_eq!(state(&base, "acme", &a)["state"], "waiting");

    // Notes, queue, memory, rules, team, follows, versions: bolt's are its own.
    for tail in [
        "notes",
        "carried/fixes",
        "carried",
        "memory",
        "rules",
        "versions",
        "follows",
    ] {
        for who in ["bolt", "default"] {
            let url = match who {
                "default" => format!("{base}/{tail}"),
                t => format!("{base}/tenants/{t}/{tail}"),
            };
            let (_, v) = get(&url);
            let text = v.to_string();
            assert!(
                !text.contains("acme's secret") && !text.contains(&a) && !text.contains("7654321"),
                "{who} /{tail}: {text}"
            );
        }
    }
    let (_, mine) = get(&format!("{base}/tenants/acme/notes"));
    assert!(mine.to_string().contains("7654321"), "{mine}");
    let (_, mine) = get(&format!("{base}/tenants/acme/carried/fixes"));
    assert!(mine.to_string().contains("acme's secret"), "{mine}");

    // A signal for bolt, naming acme's person: acme's run does not take it.
    assert!(ping(&base, "bolt", "ana", "x1").0 < 300);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(state(&base, "acme", &a)["state"], "waiting");
    // ... nor one for the default tenant.
    let (code, _) = post(
        &format!("{base}/signals"),
        json!({"signal": "ping", "value": "ana", "as": "owner"}),
    );
    assert!(code < 500, "{code}");
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(state(&base, "acme", &a)["state"], "waiting");
    // Its own tenant's does.
    assert!(ping(&base, "acme", "ana", "x2").0 < 300);
    until("acme done", || state(&base, "acme", &a)["state"] == "done");

    // On the disk: three boards, and what is acme's is only in acme's.
    let board_of =
        |sub: &str| std::fs::read_to_string(runs.join(sub).join("board.json")).unwrap_or_default();
    assert!(board_of("tenants/acme").contains("acme's secret"));
    assert!(!board_of("tenants/bolt").contains("acme's secret"));
    assert!(!board_of("").contains("acme's secret"));
    // The inbox, too: acme's signals are in acme's folder only.
    let inbox = |sub: &str| {
        std::fs::read_dir(runs.join(sub).join("signals"))
            .map(|d| d.count())
            .unwrap_or(0)
    };
    assert!(inbox("tenants/acme") >= 1);
    assert!(inbox("tenants/bolt") >= 1);
    assert!(!runs
        .join("tenants/bolt")
        .join(format!("{a}.jsonl"))
        .exists());
}

#[test]
fn the_door_of_an_endpoint_is_the_tenants_own() {
    let src = r#"
use roles { owner, visitor }
tenant Shop { name: Text }
workflow quote(item: Text = "x") -> Text {
  expose "/quote" as visitor { key: TENANT_TEST_KEY }
  access { run: [owner, visitor]  decide: [owner] }
  return "{tenant.name}: {item}"
}
"#;
    std::env::set_var("TENANT_TEST_KEY", "shared");
    std::env::set_var("TENANT_TEST_KEY__ACME", "acme-key");
    let p = program_dir(
        "door",
        src,
        &[
            ("acme", r#"{"name": "Acme"}"#),
            ("bolt", r#"{"name": "Bolt"}"#),
        ],
    );
    let base = serve(Program::load(&s(&p)).unwrap(), &dir("door-runs"));
    let auth = |k: &str| [("authorization", format!("Bearer {k}"))];
    let go = |tenant: &str, key: &str| {
        let h = auth(key);
        call(
            "POST",
            &format!("{base}/tenants/{tenant}/quote"),
            &[("authorization", h[0].1.as_str())],
            Some(json!({"inputs": {"item": "mug"}})),
        )
    };
    // acme's key opens acme's door.
    let (code, v) = go("acme", "acme-key");
    assert_eq!(code, 201, "{v}");
    // The shared key opens no tenant's door, nor does acme's open bolt's.
    assert!(matches!(go("acme", "shared").0, 401 | 403 | 404));
    assert!(matches!(go("bolt", "acme-key").0, 401 | 403 | 404));
    assert!(matches!(go("bolt", "shared").0, 401 | 403 | 404));
    // And the default tenant has the key it always had.
    let (code, _) = call(
        "POST",
        &format!("{base}/quote"),
        &[("authorization", "Bearer shared")],
        Some(json!({"inputs": {}})),
    );
    assert!(code == 201 || code == 422, "{code}");
    // A run begun at acme's door is not at bolt's: the id answers nowhere else.
    let id = v["id"].as_str().unwrap().to_string();
    let (code, _) = call(
        "GET",
        &format!("{base}/tenants/bolt/quote/runs/{id}"),
        &[("authorization", "Bearer acme-key")],
        None,
    );
    assert!(matches!(code, 401 | 403 | 404));
}

// ---------------------------------------------------------------------------
// Quotas and fairness

#[test]
fn a_noisy_tenant_at_its_quota_does_not_block_another() {
    let src = SHOP.replacen("signal ping", "quota { runs 2 per day }\nsignal ping", 1);
    let p = program_dir(
        "quota",
        &src,
        &[("noisy", r#"{"name": "N"}"#), ("quiet", r#"{"name": "Q"}"#)],
    );
    let runs = dir("quota-runs");
    let base = serve(Program::load(&s(&p)).unwrap(), &runs);
    let start = |t: &str, who: &str| {
        post(
            &format!("{base}/tenants/{t}/runs"),
            json!({"workflow": "main", "inputs": {"who": who}, "as": "owner"}),
        )
    };
    assert_eq!(start("noisy", "1").0, 201);
    assert_eq!(start("noisy", "2").0, 201);
    let (code, v) = start("noisy", "3");
    assert_eq!(code, 429, "{v}");
    assert!(
        v["error"].as_str().unwrap().contains("tenant `noisy`")
            && v["error"].as_str().unwrap().contains("quota"),
        "{v}"
    );
    // Over and over: still refused, and no run was made of it.
    for _ in 0..5 {
        assert_eq!(start("noisy", "x").0, 429);
    }
    let count = |t: &str| {
        std::fs::read_dir(runs.join("tenants").join(t))
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
            .count()
    };
    assert_eq!(count("noisy"), 2);
    // The quiet tenant has its own two.
    assert_eq!(start("quiet", "1").0, 201);
    assert_eq!(start("quiet", "2").0, 201);
    assert_eq!(start("quiet", "3").0, 429);
    // And the noisy one's refusals did not cost the quiet one its runs: both
    // keep what they began.
    assert_eq!(count("quiet"), 2);
    // The default tenant is not either's: it has its own count.
    // (A program that declares a profile needs `tenants/default.json`.)
    let (code, v) = post(
        &format!("{base}/runs"),
        json!({"workflow": "main", "as": "owner"}),
    );
    assert_eq!(code, 422, "{v}");
    assert!(
        v["error"].as_str().unwrap().contains("tenant `default`"),
        "{v}"
    );
}

#[test]
fn concurrent_and_windowed_quotas_are_counted_per_tenant() {
    let p = Program::parse(
        r#"
use roles { owner }
tenant Shop { name: Text }
quota { runs 3 per hour  concurrent 2 }
workflow main() -> Text { return "x" }
"#,
    )
    .unwrap();
    let a = dir("q-a");
    let b = dir("q-b");
    let now = leash::inbox::now_ms();
    for _ in 0..3 {
        leash::tenant::admit(&p.file, "acme", &a, now, 0).unwrap();
    }
    let e = leash::tenant::admit(&p.file, "acme", &a, now, 0).unwrap_err();
    assert!(
        e.contains("tenant `acme`") && e.contains("quota is 3"),
        "{e}"
    );
    // Another tenant's folder, another count.
    leash::tenant::admit(&p.file, "bolt", &b, now, 0).unwrap();
    // A next hour begins again.
    leash::tenant::admit(&p.file, "acme", &a, now + 3_600_000, 0).unwrap();
    // Concurrency: what is playing now.
    let e = leash::tenant::admit(&p.file, "bolt", &b, now, 2).unwrap_err();
    assert!(e.contains("2 run(s) are being played"), "{e}");
    leash::tenant::admit(&p.file, "bolt", &b, now, 1).unwrap();
}

#[test]
fn a_run_past_its_tenants_concurrent_waits_its_turn_and_lets_the_others_go_by() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    // No limit on the server: only acme's own `concurrent 1` holds anyone.
    let gate = Arc::new(leash::tenant::Gate::new(None));
    let first = gate.take_within("acme", 1, Some(1));
    let second_went = Arc::new(AtomicBool::new(false));
    let (g, went) = (gate.clone(), second_went.clone());
    let second = std::thread::spawn(move || {
        let _p = g.take_within("acme", 1, Some(1));
        went.store(true, Ordering::SeqCst);
    });
    std::thread::sleep(Duration::from_millis(80));
    assert!(
        !second_went.load(Ordering::SeqCst),
        "acme's second run waits while its first plays"
    );
    assert_eq!(gate.load("acme"), (1, 1));
    // bolt is not kept behind acme's waiting run.
    let bolt = gate.take_within("bolt", 1, Some(1));
    drop(bolt);
    drop(first);
    second.join().unwrap();
    assert!(
        second_went.load(Ordering::SeqCst),
        "and plays once it ended"
    );
}

#[test]
fn a_burst_past_concurrent_is_accepted_by_the_server_not_refused() {
    // Each run sleeps a second, played: with `concurrent 1`, the second signal
    // comes while the first plays. It was refused (429) and the caller had to
    // send it again; it waits its turn now.
    let p = Program::parse(
        r#"
use roles { owner }
quota { runs 50 per hour  concurrent 1 }
signal nudge: Text
workflow on_nudge(n: Text) -> Text {
  on signal nudge as owner
  wait 1s
  return n
}
"#,
    )
    .unwrap();
    let runs = dir("burst-runs");
    let base = serve(p, &runs);
    let mut begun = vec![];
    for i in 0..3 {
        let (code, v) = post(
            &format!("{base}/signals"),
            json!({"signal": "nudge", "value": format!("n{i}"), "as": "owner"}),
        );
        assert_eq!(code, 201, "a run past `concurrent 1` waits its turn: {v}");
        begun.push(v["begun"][0]["id"].as_str().unwrap().to_string());
    }
    // Each plays in its turn, and all end.
    let end = std::time::Instant::now() + Duration::from_secs(30);
    for id in &begun {
        loop {
            let (_, v) = get(&format!("{base}/runs/{id}?as=owner"));
            if v["state"] == "done" {
                break;
            }
            assert!(std::time::Instant::now() < end, "{id} never ended: {v}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

#[test]
fn a_run_that_waits_for_its_place_is_counted_against_the_quota_once() {
    // The clock begins a batch of gathered signals at every tick until the
    // run has written its first line. While the run waited for a place, each
    // tick counted another start: live, 62 runs used up a quota of 150 an
    // hour, and everything else of that tenant was refused until the next.
    // The place is held by short waits: a run that waits longer than five
    // seconds gives its place up.
    let p = Program::parse(
        r#"
use roles { owner }
quota { runs 50 per hour  concurrent 1 }
signal hold: Text
signal nudge: Text
workflow on_hold(n: Text) -> Text {
  on signal hold as owner
  wait 4s
  wait 4s
  wait 4s
  wait 4s
  return n
}
workflow on_nudges(batch: List<Text>) -> Int {
  on signal nudge as owner gather 1s
  return batch.len
}
"#,
    )
    .unwrap();
    let runs = dir("counted-once-runs");
    let base = serve(p, &runs);
    for (signal, value) in [("hold", "h"), ("nudge", "n")] {
        let (code, v) = post(
            &format!("{base}/signals"),
            json!({"signal": signal, "value": value, "as": "owner"}),
        );
        assert!((200..300).contains(&code), "{v}");
    }
    let gathered = || {
        std::fs::read_dir(&runs)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                let n = p.file_name().unwrap().to_string_lossy();
                n.starts_with("gather-") && n.ends_with(".jsonl")
            })
    };
    let end = std::time::Instant::now() + Duration::from_secs(60);
    let mut waited = false;
    loop {
        if let Some(j) = gathered() {
            if std::fs::metadata(&j).is_ok_and(|m| m.len() == 0) {
                waited = true;
            } else if state_of(&s(&j)) == "done" {
                break;
            }
        }
        assert!(std::time::Instant::now() < end, "the batch never ran");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(waited, "the batch's run waited for its place");
    let starts = std::fs::read_to_string(runs.join("quota.starts")).unwrap();
    assert_eq!(starts.lines().count(), 2, "two runs, two starts: {starts}");
}

#[test]
fn a_going_run_is_read_by_the_id_it_names_itself_by_in_its_calls() {
    // A run a signal begins is listed by its journal (`sig-…`) and names
    // itself by the id on its first line in the calls it makes
    // (`_meta.leash.run`). The application that is asked whose a call is
    // reads the run by that id: it was "no such run" while the run went on,
    // so a call made in its first seconds was nobody's (found live: an
    // employee's own tools "unknown" to the event runs of a burst).
    let p = Program::parse(
        r#"
use roles { owner }
signal nudge: Text
workflow on_nudge(n: Text) -> Text {
  on signal nudge as owner
  wait 3s
  return n
}
"#,
    )
    .unwrap();
    let runs = dir("own-id-runs");
    let base = serve(p, &runs);
    let (code, v) = post(
        &format!("{base}/signals"),
        json!({"signal": "nudge", "value": "n", "as": "owner"}),
    );
    assert_eq!(code, 201, "{v}");
    let listed = v["begun"][0]["id"].as_str().unwrap().to_string();
    let journal = std::path::Path::new(&runs).join(format!("{listed}.jsonl"));
    let end = std::time::Instant::now() + Duration::from_secs(10);
    let own = loop {
        let first = std::fs::read_to_string(&journal)
            .ok()
            .and_then(|t| t.lines().next().map(String::from))
            .and_then(|l| serde_json::from_str::<Value>(&l).ok());
        if let Some(id) = first.as_ref().and_then(|f| f["data"]["id"].as_str()) {
            break id.to_string();
        }
        assert!(std::time::Instant::now() < end, "{listed} never began");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_ne!(
        own, listed,
        "the run is listed by another name than its own id"
    );
    let (code, v) = get(&format!("{base}/runs/{own}?as=owner"));
    assert_eq!(code, 200, "read by its own id while it goes: {v}");
    assert_eq!(v["workflow"], "on_nudge", "{v}");
    assert_eq!(v["id"], json!(listed), "it says the name it is listed by");
    // A made-up id is still no run.
    let (code, _) = get(&format!("{base}/runs/1a00000000-1-1?as=owner"));
    assert_eq!(code, 404);
}

#[test]
fn the_fair_queue_gives_the_next_place_to_who_has_had_the_least_for_its_weight() {
    use std::sync::{Arc, Mutex};
    let gate = Arc::new(leash::tenant::Gate::new(Some(1)));
    let order = Arc::new(Mutex::new(vec![]));
    let held = gate.take("heavy", 1);
    let mut threads = vec![];
    // heavy has six runs ready, light has two, and then heavy's weight is 3.
    for (i, (t, w)) in [
        ("heavy", 3),
        ("heavy", 3),
        ("heavy", 3),
        ("heavy", 3),
        ("heavy", 3),
        ("heavy", 3),
        ("light", 1),
        ("light", 1),
    ]
    .iter()
    .enumerate()
    {
        let (g, o) = (gate.clone(), order.clone());
        let t = t.to_string();
        let w = *w;
        threads.push(std::thread::spawn(move || {
            let _p = g.take(&t, w);
            o.lock().unwrap().push(t);
            std::thread::sleep(Duration::from_millis(15));
        }));
        std::thread::sleep(Duration::from_millis(30 + i as u64));
    }
    drop(held);
    for t in threads {
        t.join().unwrap();
    }
    let order = order.lock().unwrap().clone();
    // `light` is not kept behind all six of heavy's: it has a run in the
    // first four places.
    let first_light = order.iter().position(|t| t == "light").unwrap();
    assert!(first_light <= 1, "{order:?}");
    let second_light = order.iter().rposition(|t| t == "light").unwrap();
    assert!(second_light < order.len() - 1, "{order:?}");
}

/// A plan sold with a bigger share: the profile says it, and a change of it
/// counts from the next run.
#[test]
fn a_tenants_profile_says_its_weight() {
    let src = r#"
tenant Shop { name: Text  share: Int = 1 }
quota { concurrent 4  weight tenant.share }
main() -> Int { return 1 }
"#;
    let dir = program_dir(
        "weights",
        src,
        &[
            ("big", r#"{"name": "Big", "share": 5}"#),
            ("small", r#"{"name": "Small"}"#),
            ("odd", r#"{"name": "Odd", "share": 0}"#),
        ],
    );
    let program = Program::load(&s(&dir)).unwrap();
    let share = |id: &str| leash::tenant::share(&program.file, id);
    assert_eq!((share("big"), share("small"), share("odd")), (5, 1, 1));
    let profile = dir.join("tenants/small.json");
    std::fs::write(profile, r#"{"name": "Small", "share": 3}"#).unwrap();
    assert_eq!(share("small"), 3);
    // A plain number is every tenant's.
    let all = src.replace("weight tenant.share", "weight 2");
    let all = Program::parse(&all).unwrap();
    assert_eq!(leash::tenant::share(&all.file, "big"), 2);
}

// ---------------------------------------------------------------------------
// The command line

#[test]
fn the_command_line_keeps_tenants_apart() {
    let p = program_dir("cli", SHOP, &[("acme", ACME), ("bolt", BOLT)]);
    let runs = dir("cli-runs");
    let (r, p) = (s(&runs), s(&p));
    let (code, out) = leash(&[
        "run",
        &p,
        "--tenant",
        "acme",
        "--runs",
        &r,
        "--as",
        "owner",
        "who=ana",
        "--journal",
        "a.jsonl",
        "--quiet",
        "yes",
    ]);
    assert_eq!(code, 2, "{out}");
    // A journal named with no folder is in the tenant's.
    let journal = runs.join("tenants/acme/a.jsonl");
    assert!(journal.exists(), "{out}");
    assert_eq!(first_line(&journal)["data"]["tenant"], "acme");
    // One named elsewhere is refused.
    let (code, out) = leash(&[
        "run",
        &p,
        "--tenant",
        "acme",
        "--as",
        "owner",
        "--journal",
        &s(&runs.join("elsewhere.jsonl")),
        "--quiet",
        "yes",
    ]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("tenants/acme"), "{out}");
    // A tenant with no profile: refused, and no run is begun.
    let (code, out) = leash(&[
        "run",
        &p,
        "--tenant",
        "ghost",
        "--runs",
        &r,
        "--as",
        "owner",
        "--journal",
        "g.jsonl",
        "--quiet",
        "yes",
    ]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("tenant `ghost`") && out.contains("no profile"),
        "{out}"
    );

    // `status`, `audit` and `answer` of another tenant's run: refused.
    let j = s(&journal);
    let (code, out) = leash(&["status", &j, "--tenant", "acme"]);
    assert_eq!(code, 0, "{out}");
    let (code, out) = leash(&["status", &j, "--tenant", "bolt"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("not a run of tenant `bolt`"), "{out}");
    let (code, out) = leash(&["audit", &p, &j, "--tenant", "bolt"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("not a run of tenant `bolt`"), "{out}");
    let (code, out) = leash(&["audit", &p, &j, "--tenant", "acme"]);
    assert!(code == 0 || code == 2, "{out}");
    assert!(!out.contains("tenant `default`"), "{out}");
    let (code, out) = leash(&["cancel", &p, &j, "--as", "owner", "--tenant", "bolt"]);
    assert_eq!(code, 1, "{out}");

    // `emit --tenant bolt` does not wake acme's run; `--tenant acme` does.
    let (code, out) = leash(&[
        "emit", &p, "ping", "--as", "owner", "--value", "\"ana\"", "--tenant", "bolt", "--runs", &r,
    ]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(state_of(&j), "waiting");
    let (code, out) = leash(&[
        "emit", &p, "ping", "--as", "owner", "--value", "\"ana\"", "--tenant", "acme", "--runs", &r,
    ]);
    assert_eq!(code, 0, "{out}");
    until("the run took it", || state_of(&j) == "done");
    assert!(runs.join("tenants/bolt/signals").exists());
    assert!(runs.join("tenants/acme/signals").exists());
    assert!(!runs.join("signals").exists());

    // `leash tenants`.
    let (code, out) = leash(&["tenants", &p, "list", "--runs", &r, "--format", "json"]);
    assert_eq!(code, 0, "{out}");
    let v: Value = serde_json::from_str(&out).unwrap();
    let ids: Vec<&str> = v["tenants"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"acme") && ids.contains(&"bolt"), "{ids:?}");
    let (code, out) = leash(&[
        "tenants", &p, "show", "acme", "--runs", &r, "--format", "json",
    ]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("\"Acme\"") && out.contains("\"total\": 1"),
        "{out}"
    );
    let (code, out) = leash(&["tenants", &p, "show", "acme", "--runs", &r]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.starts_with("tenant acme\n") && out.contains("runs     1: 1 done"),
        "{out}"
    );
    let (code, out) = leash(&["tenants", &p, "show", "ghost", "--runs", &r]);
    assert_eq!(code, 1, "{out}");
    // `leash steps --tenant` reads one tenant's folder (and the default's
    // is empty of the runs).
    let (code, out) = leash(&["steps", &p, "--tenant", "acme", "--runs", &r]);
    assert!(code == 0 || code == 1, "{out}");
    let (code, out) = leash(&["serve", &p, "--tenant", "acme"]);
    assert_eq!(code, 1, "{out}");
}

fn state_of(journal: &str) -> String {
    leash::status(journal).unwrap()["state"]
        .as_str()
        .unwrap()
        .to_string()
}

// ---------------------------------------------------------------------------
// Between members, over a transport

#[test]
fn a_signal_over_the_log_is_for_its_tenants_subject_alone() {
    use leash::transport::{self, MemoryTransport, Transport};
    assert_eq!(
        transport::subject_for("ws", "default", "said"),
        "leash.ws.signal.said"
    );
    assert_eq!(
        transport::subject_for("ws", "acme", "said"),
        "leash.ws.signal.said.acme"
    );
    assert_eq!(
        transport::dead_subject_for("ws", "acme", "said"),
        "leash.ws.dead.said.acme"
    );
    assert_eq!(
        transport::tenant_of_subject("leash.ws.signal.said"),
        "default"
    );
    assert_eq!(
        transport::tenant_of_subject("leash.ws.signal.said.acme"),
        "acme"
    );
    assert_ne!(
        transport::durable_for("a", "said", "acme"),
        transport::durable_for("a", "said", "bolt")
    );
    // The filter of a tenant's consumer matches its subject and no other's.
    for (filter, subject, yes) in [
        (
            "leash.ws.signal.said.acme",
            "leash.ws.signal.said.acme",
            true,
        ),
        (
            "leash.ws.signal.said.acme",
            "leash.ws.signal.said.bolt",
            false,
        ),
        ("leash.ws.signal.said.acme", "leash.ws.signal.said", false),
        ("leash.ws.signal.said", "leash.ws.signal.said.acme", false),
    ] {
        assert_eq!(
            transport::subject_matches(filter, subject),
            yes,
            "{filter} {subject}"
        );
    }

    // What acme's journals say is published to acme's subject; bolt's consumer
    // is given nothing, and a message that comes by the wrong subject is buried.
    let log = MemoryTransport::new();
    let runs = dir("log-acme");
    std::fs::write(
        runs.join("r1.jsonl"),
        format!(
            "{}\n",
            json!({"kind": "signal.emitted", "addr": "1/2", "ts": 1,
                   "data": {"signal": "said", "value": {"text": "hi"}}})
        ),
    )
    .unwrap();
    let records = transport::Records::open_for(&runs, "acme");
    let n = records
        .publish_all(log.as_ref(), "ws", "a", &runs, &|_| true)
        .unwrap();
    assert_eq!(n, 1);
    assert_eq!(log.messages("leash.ws.signal.said.acme").len(), 1);
    assert!(log.messages("leash.ws.signal.said.bolt").is_empty());
    assert!(log.messages("leash.ws.signal.said").is_empty());
    let id = &log.messages("leash.ws.signal.said.acme")[0].1;
    assert!(id.starts_with("acme~"), "{id}");

    // Bolt's consumer, however it was made, takes nothing of acme's.
    let mut bolt = log
        .consumer("ws", "b-said-bolt", "leash.ws.signal.said.bolt")
        .unwrap();
    let bolt_records = transport::Records::open_for(&dir("log-bolt"), "bolt");
    let taken = std::cell::Cell::new(0);
    let take = |_: &transport::Envelope| {
        taken.set(taken.get() + 1);
        Ok(vec![])
    };
    let got = transport::pump(
        bolt.as_mut(),
        Duration::from_millis(50),
        log.as_ref(),
        &bolt_records,
        "ws",
        "b",
        &take,
    )
    .unwrap();
    assert!(!got);
    // A consumer with a wide filter (a mistake) meets acme's message, and
    // refuses it.
    let mut wide = log
        .consumer("ws", "b-wide", "leash.ws.signal.said.*")
        .unwrap();
    let got = transport::pump(
        wide.as_mut(),
        Duration::from_millis(50),
        log.as_ref(),
        &bolt_records,
        "ws",
        "b",
        &take,
    )
    .unwrap();
    assert!(got);
    assert_eq!(taken.get(), 0);
    assert_eq!(bolt_records.dead(), 1);
}

// ---------------------------------------------------------------------------
// The example

#[test]
fn the_tenants_example_holds() {
    let p = Program::load("examples/tenants").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = p.test();
    assert!(reports.len() >= 3, "the example lost tests");
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
    let (code, out) = leash(&["check", "examples/tenants"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("2 profile(s) hold"), "{out}");
    // A test of a program with a profile says which tenant it is for.
    let src = std::fs::read_to_string("examples/tenants/main.leash")
        .unwrap()
        .replace("  tenant acme\n", "");
    let q = Program::parse(&src).unwrap();
    assert!(q
        .test()
        .iter()
        .any(|r| r.failures.iter().any(|f| f.contains("say which tenant"))));
    let _ = std::io::stdout().flush();
}
