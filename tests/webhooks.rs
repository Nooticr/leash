//! What another service says happened: a `webhook` on a real server, called
//! as each service calls it, signed by the hand of this test and not by the
//! engine's; and what the compiler refuses of one.

mod support_port;

use leash::Program;
use ring::hmac;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_leash");

fn refused(src: &str, why: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}",
            errs.join("\n")
        ),
    }
}

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

/// A folder of its own, with these files in it.
fn folder(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-webhooks-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    for (at, text) in files {
        let p = d.join(at);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    d
}

struct Served {
    child: Child,
    port: u16,
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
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
    let served = Served { child, port };
    for _ in 0..500 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    served
}

impl Served {
    /// One call: its status and its body as it came.
    fn call(
        &self,
        method: &str,
        at: &str,
        headers: &[(&str, String)],
        body: &[u8],
    ) -> (u16, String) {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let mut head = format!(
            "{method} {at} HTTP/1.1\r\nhost: 127.0.0.1:{}\r\nconnection: close\r\ncontent-length: {}\r\n",
            self.port,
            body.len()
        );
        for (k, v) in headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        s.write_all(head.as_bytes()).unwrap();
        s.write_all(b"\r\n").unwrap();
        s.write_all(body).unwrap();
        let mut got = String::new();
        s.read_to_string(&mut got).unwrap();
        let (head, body) = got.split_once("\r\n\r\n").unwrap();
        let code = head.split(' ').nth(1).unwrap().parse().unwrap();
        (code, body.to_string())
    }

    fn github(&self, at: &str, key: &str, event: &str, id: &str, body: &Value) -> (u16, Value) {
        let body = body.to_string();
        let (code, said) = self.call(
            "POST",
            at,
            &[
                ("Content-Type", "application/json".into()),
                ("X-GitHub-Event", event.into()),
                ("X-GitHub-Delivery", id.into()),
                (
                    "X-Hub-Signature-256",
                    format!("sha256={}", signed(key, body.as_bytes())),
                ),
            ],
            body.as_bytes(),
        );
        (
            code,
            serde_json::from_str(&said).unwrap_or(Value::String(said)),
        )
    }

    /// The runs of a workflow, once `n` of them have ended (or stand still).
    fn runs(&self, at: &str, workflow: &str, n: usize) -> Vec<Value> {
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            let (_, body) = self.call("GET", at, &[], b"");
            let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            let its: Vec<Value> = v["runs"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|r| r["workflow"] == workflow)
                .filter(|r| matches!(r["state"].as_str(), Some("done" | "failed" | "waiting")))
                .cloned()
                .collect();
            if its.len() >= n || Instant::now() > until {
                return its;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn signed(key: &str, text: &[u8]) -> String {
    let k = hmac::Key::new(hmac::HMAC_SHA256, key.as_bytes());
    hmac::sign(&k, text)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

const HEAD: &str = r#"
use roles { robot, lead }

type Pull { number: Int, title: Text untrusted, draft: Bool }
type Repo { full_name: Text }
type PullEvent { action: Text, pull_request: Pull, repository: Repo }
type Opened { repo: Text, number: Int, title: Text untrusted }
type Command { text: Text, user_name: Text }

signal pr_opened: Opened
signal pr_closed: Int
signal asked: Text
"#;

const HOOKS: &str = r#"
webhook "/github" from github key WH_GITHUB as robot {
  on "pull_request" p: PullEvent where p.action == "opened" && !p.pull_request.draft
    emit pr_opened(Opened { repo: p.repository.full_name, number: p.pull_request.number, title: p.pull_request.title })
  on "pull_request" p: PullEvent where p.action == "closed" emit pr_closed(p.pull_request.number)
}

webhook "/slack" from slack key WH_SLACK as robot {
  on "/deploy" c: Command emit asked("{c.user_name} asks for {c.text}")
}

workflow follow(pr: Opened) -> Text {
  on signal pr_opened as robot
  wait for signal pr_closed where n == pr.number timeout 1h -> n
  let out = if n == none { "still open" } else { "{pr.repo} {pr.number}: {pr.title}" }
  return out
}

workflow deploy(what: Text) -> Text {
  on signal asked as robot
  return what
}
"#;

fn pull(action: &str, draft: bool) -> Value {
    json!({
        "action": action, "number": 7,
        "pull_request": {"number": 7, "title": "Fix the till", "draft": draft, "user": {"login": "eve"}},
        "repository": {"full_name": "acme/shop", "private": true},
    })
}

#[test]
fn a_service_begins_a_run_and_wakes_it_and_a_call_sent_again_does_neither() {
    let dir = folder("github", &[("main.leash", &format!("{HEAD}{HOOKS}"))]);
    let s = serve(&dir, &[("WH_GITHUB", "gh"), ("WH_SLACK", "sl")]);
    let (code, said) = s.github(
        "/github",
        "gh",
        "pull_request",
        "d-1",
        &pull("opened", false),
    );
    assert_eq!((code, &said["duplicate"]), (200, &json!(false)), "{said}");
    assert_eq!(said["begun"][0]["workflow"], "follow");
    // The service heard nothing back in time, and sends the call again.
    let (code, said) = s.github(
        "/github",
        "gh",
        "pull_request",
        "d-1",
        &pull("opened", false),
    );
    assert_eq!((code, &said["duplicate"]), (200, &json!(true)), "{said}");
    let runs = s.runs("/runs?as=robot", "follow", 1);
    assert_eq!(runs.len(), 1, "one delivery is one run: {runs:?}");
    // It waits for the pull request to be closed, and is told.
    let (code, said) = s.github(
        "/github",
        "gh",
        "pull_request",
        "d-2",
        &pull("closed", false),
    );
    assert_eq!(code, 200, "{said}");
    let until = Instant::now() + Duration::from_secs(30);
    let last = loop {
        let runs = s.runs("/runs?as=robot", "follow", 1);
        if runs[0]["state"] == "done" || Instant::now() > until {
            break runs[0].clone();
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(last["state"], "done", "{last}");
    let journal = std::fs::read_dir(dir.join("runs"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .unwrap();
    let text = std::fs::read_to_string(&journal).unwrap();
    assert!(text.contains("acme/shop 7: Fix the till"), "{text}");
    // What began it is on its journal, and is said of it.
    assert!(
        text.contains(r#""webhook":"/github","event":"pull_request""#),
        "{text}"
    );
    let out = Command::new(BIN)
        .arg("status")
        .arg(&journal)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.contains("from webhook /github (pull_request)"), "{out}");
}

#[test]
fn what_is_not_signed_with_the_key_is_not_let_in_and_begins_nothing() {
    let dir = folder("unsigned", &[("main.leash", &format!("{HEAD}{HOOKS}"))]);
    let s = serve(
        &dir,
        &[
            ("WH_GITHUB", "new"),
            ("WH_GITHUB_PREVIOUS", "old"),
            ("WH_SLACK", "sl"),
        ],
    );
    let opened = pull("opened", false);
    assert_eq!(
        s.github("/github", "wrong", "pull_request", "a", &opened).0,
        401
    );
    assert_eq!(s.github("/github", "", "pull_request", "a", &opened).0, 401);
    let text = opened.to_string();
    assert_eq!(s.call("POST", "/github", &[], text.as_bytes()).0, 401);
    // Signed, then changed on the way.
    let sig = (
        "X-Hub-Signature-256",
        format!("sha256={}", signed("new", text.as_bytes())),
    );
    let other = text.replace("Fix the till", "Pay the bill");
    let (code, said) = s.call(
        "POST",
        "/github",
        std::slice::from_ref(&sig),
        other.as_bytes(),
    );
    assert_eq!(code, 401, "{said}");
    // The bytes are what is signed, however the JSON in them is written.
    let spaced = format!(" {}\n", text.replace(':', " : "));
    let mut heads = vec![
        (
            "X-Hub-Signature-256",
            format!("sha256={}", signed("new", spaced.as_bytes())),
        ),
        ("X-GitHub-Event", "ping".to_string()),
    ];
    assert_eq!(
        s.call("POST", "/github", &heads, spaced.as_bytes()),
        (200, r#"{"event":"ping","heard":false}"#.to_string())
    );
    heads[0].1 = heads[0].1.replace("sha256=", "sha1=");
    assert_eq!(s.call("POST", "/github", &heads, spaced.as_bytes()).0, 401);
    assert_eq!(s.call("GET", "/github", &[], b"").0, 405);
    assert!(s.runs("/runs?as=robot", "follow", 0).is_empty());
    assert!(
        !dir.join("runs/signals").exists(),
        "nothing was kept of them"
    );
    // The key it replaces still opens, until it is taken away.
    assert_eq!(
        s.github("/github", "old", "pull_request", "b", &opened).0,
        200
    );
}

#[test]
fn a_call_no_line_hears_is_answered_and_one_of_another_shape_is_said() {
    let dir = folder("shapes", &[("main.leash", &format!("{HEAD}{HOOKS}"))]);
    let s = serve(&dir, &[("WH_GITHUB", "gh"), ("WH_SLACK", "sl")]);
    let unheard = |event: &str| json!({"event": event, "heard": false});
    assert_eq!(
        s.github("/github", "gh", "ping", "p", &json!({"zen": "x"})),
        (200, unheard("ping"))
    );
    assert_eq!(
        s.github("/github", "gh", "pull_request", "q", &pull("opened", true)),
        (200, unheard("pull_request")),
        "a draft is not heard"
    );
    let (code, said) = s.github(
        "/github",
        "gh",
        "pull_request",
        "r",
        &json!({"action": "opened"}),
    );
    assert_eq!(code, 422);
    assert!(
        said["error"]
            .as_str()
            .unwrap()
            .contains("PullEvent has no `pull_request`"),
        "{said}"
    );
}

#[test]
fn slack_asks_for_its_address_types_a_command_and_is_held_to_the_minute() {
    let dir = folder("slack", &[("main.leash", &format!("{HEAD}{HOOKS}"))]);
    let s = serve(&dir, &[("WH_GITHUB", "gh"), ("WH_SLACK", "sl")]);
    let call = |body: &str, kind: &str, at: u64| {
        let mut text = format!("v0:{at}:").into_bytes();
        text.extend_from_slice(body.as_bytes());
        s.call(
            "POST",
            "/slack",
            &[
                ("Content-Type", kind.into()),
                ("X-Slack-Request-Timestamp", at.to_string()),
                ("X-Slack-Signature", format!("v0={}", signed("sl", &text))),
            ],
            body.as_bytes(),
        )
    };
    let ask = r#"{"type":"url_verification","challenge":"3eZbrw1aB"}"#;
    assert_eq!(
        call(ask, "application/json", now()),
        (200, "3eZbrw1aB".to_string())
    );
    let form = "command=%2Fdeploy&text=api+to+prod&user_name=ana&trigger_id=1.2";
    let kind = "application/x-www-form-urlencoded";
    // An old call sent again by someone who kept it.
    assert_eq!(call(form, kind, now() - 900).0, 401);
    // What it answers is shown to whoever typed the command: nothing.
    assert_eq!(call(form, kind, now()), (200, String::new()));
    let runs = s.runs("/runs?as=robot", "deploy", 1);
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(runs[0]["state"], "done");
}

#[test]
fn a_server_does_not_begin_without_the_key() {
    let dir = folder("keyless", &[("main.leash", &format!("{HEAD}{HOOKS}"))]);
    let out = Command::new(BIN)
        .args(["serve", ".", "--runs", "runs", "--port", "0"])
        .current_dir(&dir)
        .env("WH_SLACK", "sl")
        .env_remove("WH_GITHUB")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(!out.status.success());
    assert!(said.contains("`WH_GITHUB` is not set"), "{said}");
}

/// Each tenant's service signs with that tenant's own key, at the tenant's own
/// address.
#[test]
fn a_tenant_has_a_door_by_its_own_key_and_by_no_other() {
    let dir = folder("tenants", &[("main.leash", &format!("{HEAD}{HOOKS}"))]);
    let s = serve(
        &dir,
        &[
            ("WH_GITHUB", "gh"),
            ("WH_SLACK", "sl"),
            ("WH_GITHUB__ACME", "acme-key"),
        ],
    );
    let at = "/tenants/acme/github";
    let opened = pull("opened", false);
    let (code, said) = s.github(at, "acme-key", "pull_request", "t-1", &opened);
    let (shared, _) = s.github(at, "gh", "pull_request", "t-2", &opened);
    let (other, _) = s.github("/tenants/bolt/github", "gh", "pull_request", "t-3", &opened);
    assert_eq!((code, shared, other), (200, 401, 404), "{said}");
    assert_eq!(s.runs("/tenants/acme/runs?as=robot", "follow", 1).len(), 1);
    // Or it gives its key, which is kept in its folder.
    let given = json!({"keys": {"WH_GITHUB": "bolt-key"}}).to_string();
    let (code, said) = s.call("PUT", "/tenants/bolt", &[], given.as_bytes());
    assert!(code < 300, "{code} {said}");
    let (its, _) = s.github(
        "/tenants/bolt/github",
        "bolt-key",
        "pull_request",
        "t-4",
        &opened,
    );
    let (shared, _) = s.github("/tenants/bolt/github", "gh", "pull_request", "t-5", &opened);
    assert_eq!((its, shared), (200, 401));
    assert!(
        s.runs("/runs?as=robot", "follow", 0).is_empty(),
        "nor is it another's"
    );
}

/// The member that is called says the signal to the others that hear it.
#[test]
fn what_one_member_is_told_reaches_the_others_of_its_workspace() {
    let dir = folder(
        "workspace",
        &[
            (
                "workspace.leash",
                "workspace shop {\n  members: [\"door\", \"desk\"]\n}\n",
            ),
            (
                "door/main.leash",
                r#"
use roles { robot }
public type Paid { order: Text, cents: Int }
type Invoice { id: Text, amount_paid: Int }
type Data { object: Invoice }
type Event { data: Data }
public signal paid: Paid
webhook "/stripe" from stripe key WH_STRIPE as robot {
  on "invoice.paid" e: Event emit paid(Paid { order: e.data.object.id, cents: e.data.object.amount_paid })
}
main() -> Text { return "the door" }
"#,
            ),
            (
                "desk/main.leash",
                r#"
use door { paid, Paid }
use roles { robot }
workflow thank(p: Paid) -> Text {
  on signal paid as robot
  return "{p.order}: {p.cents}"
}
"#,
            ),
        ],
    );
    let s = serve(&dir, &[("WH_STRIPE", "st")]);
    let body = json!({"id": "evt_1", "type": "invoice.paid", "data": {"object": {"id": "in_9", "amount_paid": 1200, "currency": "eur"}}}).to_string();
    for _ in 0..2 {
        let t = now();
        let (code, said) = s.call(
            "POST",
            "/members/door/stripe",
            &[(
                "Stripe-Signature",
                format!(
                    "t={t},v1={},v0=00",
                    signed("st", format!("{t}.{body}").as_bytes())
                ),
            )],
            body.as_bytes(),
        );
        assert_eq!(code, 200, "{said}");
    }
    let runs = s.runs("/members/desk/runs?as=robot", "thank", 1);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(
        s.runs("/members/desk/runs?as=robot", "thank", 1).len(),
        1,
        "once, though it was sent twice"
    );
}

#[test]
fn a_webhook_is_tried_with_no_service() {
    let dir = folder(
        "tried",
        &[
            ("main.leash", &format!("{HEAD}{HOOKS}")),
            ("opened.json", &pull("opened", false).to_string()),
            ("draft.json", &pull("opened", true).to_string()),
        ],
    );
    let run = |args: &[&str]| {
        let o = Command::new(BIN)
            .args(["webhook", "."])
            .args(args)
            .current_dir(&dir)
            .env("WH_GITHUB", "gh")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        (
            o.status.code().unwrap(),
            String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr),
        )
    };
    let (code, said) = run(&[
        "/github",
        "--event",
        "pull_request",
        "--body",
        "opened.json",
    ]);
    assert_eq!(code, 0, "{said}");
    assert!(
        said.contains(r#"signal pr_opened {"repo":"acme/shop","number":7,"title":"Fix the till"}"#),
        "{said}"
    );
    assert!(said.contains("begins follow as robot"), "{said}");
    let (code, said) = run(&["/github", "--event", "pull_request", "--body", "draft.json"]);
    assert_eq!(code, 2, "{said}");
    let (code, said) = run(&["/github", "--body", "draft.json"]);
    assert_eq!(code, 1);
    assert!(said.contains("X-GitHub-Event"), "{said}");
    // A type that speaks of what one field of the body holds, and the call
    // Slack makes once: each is said for what it is.
    let slack = folder(
        "tried-slack",
        &[
            (
                "main.leash",
                r#"use roles { slack }
type User { email: Text }
type Join { user: User }
signal joined: User
webhook "/slack" from slack key WH_SLACK as slack {
  on "team_join" e: Join emit joined(e.user)
}
workflow hear(u: User) -> Text { on signal joined as slack  return u.email }
"#,
            ),
            (
                "join.json",
                r#"{"type":"event_callback","event_id":"E1","event":{"type":"team_join","user":{"email":"a@b.example"}}}"#,
            ),
            (
                "verify.json",
                r#"{"type":"url_verification","challenge":"3eZb"}"#,
            ),
        ],
    );
    let tried = |body: &str| {
        let o = Command::new(BIN)
            .args(["webhook", ".", "/slack", "--body", body])
            .current_dir(&slack)
            .output()
            .unwrap();
        String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr)
    };
    let said = tried("join.json");
    assert!(
        said.contains("which holds `user` under `event`: `type Call { event: Join }`"),
        "{said}"
    );
    let said = tried("verify.json");
    assert!(said.contains("answers it with `3eZb` by itself"), "{said}");
    // Signed as the service would, and sent.
    let s = serve(&dir, &[("WH_GITHUB", "gh"), ("WH_SLACK", "sl")]);
    let to = format!("http://127.0.0.1:{}", s.port);
    let (code, said) = run(&[
        "/github",
        "--event",
        "pull_request",
        "--body",
        "opened.json",
        "--to",
        &to,
    ]);
    assert_eq!(code, 0, "{said}");
    assert_eq!(s.runs("/runs?as=robot", "follow", 1).len(), 1);
}

#[test]
fn what_a_webhook_must_say_is_asked_for_by_the_compiler() {
    let with = |hook: &str| {
        format!("{HEAD}{hook}\nworkflow w(n: Int) -> Int {{\n  on signal pr_closed as robot\n  return n\n}}\n")
    };
    let one =
        |head: &str, line: &str| with(&format!("webhook \"/hook\" {head} {{\n  {line}\n}}\n"));
    let good = "from github key K as robot";
    let line = "on \"pull_request\" p: PullEvent emit pr_closed(p.pull_request.number)";
    accepted(&one(good, line));
    accepted(&one(
        "from header \"X-Acme-Signature\" key K as robot",
        &format!("event: \"X-Acme-Event\"\n  id: \"X-Acme-Id\"\n  {line}"),
    ));
    accepted(&one("from token \"X-Acme-Token\" key K as robot", line));
    accepted(&one("from telegram key K as robot", line));
    accepted(&one("from gitlab key K as robot", line));
    refused(
        &one("from token key K as robot", line),
        "`from token` names the header the key itself is in",
    );
    refused(
        &one("from githib key K as robot", line),
        "did you mean `github`?",
    );
    refused(
        &one("key K as robot", line),
        "a webhook says who calls (`from`)",
    );
    refused(
        &one("from github key K as nobody", line),
        "role `nobody` is not declared",
    );
    refused(
        &one("from github key secret as robot", line),
        "`key` is the NAME of a variable",
    );
    refused(&one(good, ""), "it hears nothing");
    refused(
        &one(
            good,
            "event: \"X\"\n  on any p: PullEvent emit pr_closed(1)",
        ),
        "are for `from header`",
    );
    refused(
        &one(good, "on \"x\" p: PullEvent emit pr_close(1)"),
        "did you mean `pr_closed`?",
    );
    refused(
        &one(good, "on \"x\" p: PullEvent emit pr_closed(p.action)"),
        "what the webhook emits as `pr_closed`",
    );
    refused(
        &one(
            good,
            "on \"x\" p: PullEvent where p.pull_request.number emit pr_closed(1)",
        ),
        "`where p.pull_request.number`",
    );
    refused(
        &one(
            good,
            "on \"x\" p: PullEvent where q.action == \"a\" emit pr_closed(1)",
        ),
        "`q`",
    );
    refused(
        &one(good, &format!("{line}\n  {line}")),
        "a line above hears everything this one would",
    );
    refused(&with("webhook \"/runs\" from github key K as robot { on any p: PullEvent emit pr_closed(1) }"), "is the server's own");
    let two =
        "webhook \"/a\" from github key K as robot { on any p: PullEvent emit pr_closed(1) }\n";
    refused(&with(&two.repeat(2)), "another webhook is already there");
}

/// The service signs that it sent the call, not that nobody else wrote what
/// is in it: a title of a pull request is a stranger's.
#[test]
fn what_a_stranger_wrote_does_not_reach_what_acts() {
    let program = |of: &str, given: &str| {
        format!(
            r#"
use roles {{ robot }}
tools web {{
  tool post_note(text: Text) -> Text acts "Posts a note."
}}
type Issue {{ {of} }}
signal opened: Text
webhook "/github" from github key K as robot {{
  on "issues" i: Issue emit opened({given})
}}
workflow note(text: Text) -> Text {{
  on signal opened as robot
  call post_note(text: text) -> r: Text
  return r
}}
"#
        )
    };
    // A type that says nothing of its fields: all of it is taken for theirs.
    refused(
        &program("title: Text", "i.title"),
        "what the webhook \"/github\" hears",
    );
    // One that marks a field has said which are, and which are the service's.
    refused(
        &program("title: Text untrusted, url: Text", "i.title"),
        "marked untrusted",
    );
    accepted(&program("title: Text untrusted, url: Text", "i.url"));
    // Or the program vouches for it, in words that `leash check` lists.
    accepted(&program(
        "title: Text",
        "i.title.vouch(\"only our own staff can open an issue there\")",
    ));
}

const IN_TESTS: &str = r#"
use roles { robot, till }

type Issue { number: Int, title: Text untrusted }
type IssueEvent { action: Text, issue: Issue }
type Object { id: Text, amount_paid: Int }
type Data { object: Object }
type Paid { data: Data }

signal issue_opened: Issue
signal invoice_paid: Object

webhook "/github" from github key GITHUB_WEBHOOK_SECRET as robot {
  on "issues" e: IssueEvent where e.action == "opened" emit issue_opened(e.issue)
}

webhook "/stripe" from stripe key STRIPE_WEBHOOK_SECRET as till {
  on "invoice.paid" p: Paid where p.data.object.amount_paid > 0 emit invoice_paid(p.data.object)
}

workflow greet(it: Issue) -> Text {
  on signal issue_opened as robot
  say "Issue {it.number}: {it.title}"
  return "seen"
}

workflow order(id: Text) -> Text {
  wait for signal invoice_paid where paid.id == id timeout 7d -> paid
  return if paid == none { "not paid" } else { "paid {paid.amount_paid}" }
}

"#;

/// A test has the service call: a run begins by it, or hears it while it waits.
#[test]
fn a_test_plays_the_call_of_a_service() {
    let dir = folder(
        "played",
        &[
            (
                "main.leash",
                &(IN_TESTS.to_string()
                    + r#"
test "an issue that is opened is greeted" {
  run greet from webhook "/github" "issues" {
    action: "opened", sender: { login: "ana" },
    issue: { number: 7, title: "It crashes", state: "open" }
  }
  expect said "Issue 7: It crashes"
}

test "as GitHub sent it" {
  run greet from webhook "/github" "issues" "calls/issue.json"
  expect said "Issue 7: From a file"
}

test "one that is closed begins nothing" {
  run greet from webhook "/github" "issues" { action: "closed", issue: { number: 7, title: "x" } }
  expect refused
}

test "the order goes on once it is paid" {
  run order(id: "in_1") as till
  webhook "/stripe" { id: "evt_0", type: "invoice.paid", data: { object: { id: "in_1", amount_paid: 0 } } }
  webhook "/stripe" { id: "evt_1", type: "invoice.paid", data: { object: { id: "in_2", amount_paid: 5 } } }
  webhook "/stripe" { id: "evt_2", type: "invoice.paid", data: { object: { id: "in_1", amount_paid: 900 } } }
  expect result == "paid 900"
}
"#),
            ),
            (
                "calls/issue.json",
                r#"{"action": "opened", "issue": {"number": 7, "title": "From a file"}}"#,
            ),
        ],
    );
    let p = Program::load(dir.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let all = p.test();
    assert_eq!(all.len(), 4);
    for t in all {
        assert!(t.failures.is_empty(), "{}: {:?}", t.name, t.failures);
    }
}

#[test]
fn a_call_that_could_not_come_is_refused_before_the_run() {
    for (line, why) in [
        (
            r#"run greet from webhook "/gitlab" "issues" { action: "x" }"#,
            r#"no webhook at "/gitlab""#,
        ),
        (
            r#"run greet from webhook "/github" { action: "opened" }"#,
            r#"`/github` is told what happened in the header `X-GitHub-Event`"#,
        ),
        (
            r#"run greet from webhook "/github" "issue" { action: "opened" }"#,
            r#"no line of webhook "/github" hears `issue` (did you mean `issues`?)"#,
        ),
        (
            r#"run order from webhook "/github" "issues" { action: "opened" }"#,
            r#"`order` listens for no signal that webhook "/github" says (issue_opened)"#,
        ),
        (
            r#"run greet from webhook "/github" "issues" { action: "opened" } as robot"#,
            "leave the `as` out",
        ),
        (
            r#"run greet from webhook "/github" "issues""#,
            r#"there is no file "issues" in the program's folder"#,
        ),
        (
            r#"run greet from webhook "/github" "issues" "../secret.json""#,
            "in the program's folder",
        ),
        (
            r#"run greet from webhook "/github" "issues" { action: opened }"#,
            "`opened`",
        ),
    ] {
        let src = format!("{IN_TESTS}test \"t\" {{\n  {line}\n}}\n");
        refused(&src, why);
    }
}

/// What is wrong with the call itself is said of the test that sends it.
#[test]
fn a_call_that_does_not_fit_fails_its_test() {
    for (test, why) in [
        (
            r#"run greet from webhook "/github" "issues" { action: "opened" }"#,
            "`issues` is not read as IssueEvent",
        ),
        (
            r#"run greet from webhook "/github" "issues" { action: "closed", issue: { number: 1, title: "x" } }"#,
            "no line's `where` holds for it",
        ),
        (
            r#"run order(id: "a") as till  webhook "/stripe" { type: "invoice.payd" }"#,
            r#"no line of webhook "/stripe" hears `invoice.payd`"#,
        ),
        (
            r#"run greet(it: Issue { number: 1, title: "x" }) as robot  webhook "/stripe" { type: "invoice.paid" }"#,
            r#"`webhook "/stripe"` was never sent"#,
        ),
    ] {
        let p = accepted(&format!(
            "{IN_TESTS}test \"t\" {{\n  {test}\n  expect result == \"seen\"\n}}\n"
        ));
        let said = p.test().remove(0).failures.join("\n");
        assert!(said.contains(why), "{test}\n{said}\nnot: {why}");
    }
}
