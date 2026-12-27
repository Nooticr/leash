//! Files and the outside: a caller of an exposed workflow sends a file and
//! never names one, and fetches those a run gives; what an agent, a service
//! or a text of a run names is held to the program's own files. Every door is
//! tried, over HTTP, on a server of its own.

mod support_port;

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0,
    0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 218, 99, 252, 207, 192, 80, 15, 0, 4,
    133, 1, 128, 132, 169, 140, 33, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

const DESK: &str = r#"
use roles { owner, client }

type Paper { title: Text  body: File? }
type Kept { doc: File  more: List<Image>  paper: Paper?  signed: Document? }

workflow keep(doc: File, more: List<Image> = [], paper: Paper? = none, sign: Bool = false) -> Kept {
  expose "/keep" as client { open: yes  mcp: yes  a2a: yes }
  access { run: [owner, client]  decide: [owner, client] }
  if sign {
    ask client -> page: Document { label: "The signed page?"  show: { doc: doc } }
    return Kept { doc: doc, more: more, paper: paper, signed: page }
  }
  return Kept { doc: doc, more: more, paper: paper, signed: none }
}

workflow name(path: Text) -> File {
  expose "/name" as client { open: yes }
  access { run: [owner, client] }
  return path
}
"#;

struct Served {
    child: Child,
    port: u16,
    dir: PathBuf,
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn folder(name: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("leash-sent-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("app")).unwrap();
    std::fs::write(dir.join("secret.txt"), "TOP-SECRET").unwrap();
    std::fs::write(dir.join("secret.png"), PNG).unwrap();
    std::fs::write(dir.join("app/main.leash"), src).unwrap();
    std::fs::write(dir.join("app/.env"), "SOME_KEY=TOP-SECRET\n").unwrap();
    dir.join("app")
}

fn serve(name: &str, src: &str) -> Served {
    serve_with(name, src, &[])
}

fn serve_with(name: &str, src: &str, env: &[(&str, &str)]) -> Served {
    let dir = folder(name, src);
    let port = support_port::free_port();
    let child = Command::new(env!("CARGO_BIN_EXE_leash"))
        .arg("serve")
        .arg(&dir)
        .args(["--port", &port.to_string(), "--runs"])
        .arg(dir.join("runs"))
        .env_remove("LEASH_TOKEN")
        .env_remove("LEASH_FILES")
        .env_remove("LEASH_PUBLIC_URL")
        .env("MODEL_KEY", "k")
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let s = Served { child, port, dir };
    for _ in 0..400 {
        if ureq::get(&s.at("/health")).call().is_ok() {
            return s;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("the server never listened");
}

impl Served {
    fn at(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }
    fn post(&self, path: &str, body: Value) -> (u16, Value) {
        self.post_with(path, body, &[])
    }
    fn post_with(&self, path: &str, body: Value, headers: &[(&str, &str)]) -> (u16, Value) {
        let mut r = ureq::post(&self.at(path)).set("content-type", "application/json");
        for (k, v) in headers {
            r = r.set(k, v);
        }
        match r.send_string(&body.to_string()) {
            Ok(r) => (r.status(), read(r)),
            Err(ureq::Error::Status(code, r)) => (code, read(r)),
            Err(e) => panic!("{path}: {e}"),
        }
    }
    fn get(&self, path: &str) -> (u16, String, Vec<u8>) {
        let r = match ureq::get(&self.at(path)).call() {
            Ok(r) | Err(ureq::Error::Status(_, r)) => r,
            Err(e) => panic!("{path}: {e}"),
        };
        let (code, kind) = (r.status(), r.content_type().to_string());
        let mut bytes = vec![];
        r.into_reader().read_to_end(&mut bytes).unwrap();
        (code, kind, bytes)
    }
    fn kept(&self) -> Vec<String> {
        let mut all: Vec<String> = std::fs::read_dir(self.dir.join("out/files"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|f| f.file_name().to_string_lossy().to_string())
            .collect();
        all.sort();
        all
    }
}

fn read(r: ureq::Response) -> Value {
    serde_json::from_str(&r.into_string().unwrap()).unwrap_or(Value::Null)
}

fn sent(name: &str, bytes: &[u8]) -> Value {
    json!({"name": name, "data": leash::endpoint::base64(bytes)})
}

/// The paths a stranger would try: of the machine, of the server's keys, of
/// the program, of its runs, and one that is not there.
fn tried(s: &Path) -> Vec<String> {
    let beside = s.parent().unwrap().join("secret.txt");
    vec![
        "/etc/hostname".into(),
        "../secret.txt".into(),
        "nothing-here.txt".into(),
        ".env".into(),
        "main.leash".into(),
        "file:///etc/hostname".into(),
        beside.to_string_lossy().into(),
    ]
}

#[test]
fn a_caller_sends_a_file_and_never_names_one() {
    let s = serve("begin", DESK);
    let (_, _, card) = s.get("/keep");
    let card: Value = serde_json::from_slice(&card).unwrap();
    let takes = &card["input"]["properties"];
    assert_eq!(
        takes["doc"]["properties"]["data"]["contentEncoding"],
        "base64"
    );
    assert_eq!(takes["more"]["items"]["required"], json!(["name", "data"]));
    for path in tried(&s.dir) {
        for inputs in [
            json!({"doc": path}),
            json!({"doc": sent("a.txt", b"a"), "more": [path]}),
            json!({"doc": sent("a.txt", b"a"), "paper": {"title": "t", "body": path}}),
        ] {
            let (code, v) = s.post("/keep", json!({ "inputs": inputs }));
            assert_eq!(code, 400, "{inputs}: {v}");
            let said = v["error"].as_str().unwrap();
            assert!(said.contains("a file is sent, not named"), "{said}");
        }
    }
    // What is refused leaves nothing, whatever refuses it.
    let wrong = [
        (json!({"doc": {"name": "a.txt", "data": "*"}}), "base64"),
        (json!({"doc": {"data": "YQ=="}}), "with its name"),
        (
            json!({"doc": sent("a.txt", b"a"), "more": [sent("a.png", b"words")]}),
            "a picture is wanted",
        ),
        (json!({"doc": sent("a.txt", b"a"), "nope": 1}), "nope"),
    ];
    for (inputs, why) in wrong {
        let (code, v) = s.post("/keep", json!({ "inputs": inputs }));
        assert_eq!(code, 400, "{v}");
        assert!(v["error"].as_str().unwrap().contains(why), "{v}");
    }
    assert_eq!(s.kept(), Vec::<String>::new());

    let inputs = json!({"doc": sent("../../a b.txt", b"mine"), "more": [sent("p", PNG)],
        "paper": {"title": "t", "body": "https://example.com/x.pdf"}});
    let body = json!({ "inputs": inputs });
    let once = [("idempotency-key", "one")];
    let (code, v) = s.post_with("/keep?wait=10", body.clone(), &once);
    assert_eq!((code, &v["state"]), (201, &json!("done")), "{v}");
    let kept = s.kept();
    assert_eq!(kept.len(), 2, "{kept:?}");
    assert!(kept[0].starts_with("a-b-") && kept[0].ends_with(".txt"));
    assert!(
        kept[1].starts_with("p-") && kept[1].ends_with(".png"),
        "{kept:?}"
    );
    assert_eq!(
        v["result"]["paper"]["body"], "https://example.com/x.pdf",
        "{v}"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let at = s.dir.join("out/files").join(&kept[0]);
        assert_eq!(
            std::fs::metadata(at).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    // Sent again it is the same call; with another file, another.
    let (code, again) = s.post_with("/keep", body, &once);
    assert_eq!((code, &again["id"]), (200, &v["id"]));
    let other = json!({"inputs": {"doc": sent("a b.txt", b"other")}});
    assert_eq!(s.post_with("/keep", other, &once).0, 409);
}

#[test]
fn the_files_a_run_gives_are_fetched_and_no_others() {
    let s = serve("fetch", DESK);
    let begin = |bytes: &[u8]| {
        let doc = json!({"inputs": {"doc": sent("page.html", bytes)}});
        s.post("/keep?wait=10", doc).1
    };
    let (one, two) = (begin(b"<script>1</script>"), begin(b"two"));
    let files = one["files"].as_array().unwrap();
    assert_eq!(files.len(), 1, "{one}");
    // The result says where it is fetched, and nothing of this machine.
    assert_eq!(files[0]["href"], one["result"]["doc"]);
    assert!(!one.to_string().contains("leash-sent-"), "{one}");
    let href = files[0]["href"].as_str().unwrap();
    let at = format!("/keep/runs/{}/events", one["id"].as_str().unwrap());
    let (_, _, events) = s.get(&at);
    let events = String::from_utf8(events).unwrap();
    assert!(events.contains(href), "{events}");
    assert!(!events.contains("leash-sent-"), "{events}");
    let r = ureq::get(&s.at(href)).call().unwrap();
    // Somebody else wrote it: it is saved, not opened as a page of ours.
    assert_eq!(r.header("content-disposition"), Some("attachment"));
    assert_eq!(r.header("x-content-type-options"), Some("nosniff"));
    assert!(r
        .header("content-security-policy")
        .unwrap()
        .contains("sandbox"));
    assert_eq!(r.into_string().unwrap(), "<script>1</script>");
    // One of another run, and what is no file of this one.
    let of = |v: &Value| format!("/keep/runs/{}/files", v["id"].as_str().unwrap());
    let theirs = two["files"][0]["name"].as_str().unwrap();
    for name in [
        theirs,
        "..%2f..%2f.env",
        "%2fetc%2fhostname",
        "main.leash",
        "",
    ] {
        let (code, _, body) = s.get(&format!("{}/{name}", of(&one)));
        assert_eq!(code, 404, "{name}");
        assert!(!String::from_utf8_lossy(&body).contains("TOP-SECRET"));
    }
    assert_eq!(s.post(href, json!({})).0, 405);
    // A path a program makes of a caller's words reaches no further.
    for path in tried(&s.dir) {
        let v = s.post("/name?wait=10", json!({"inputs": {"path": path}})).1;
        assert!(v["files"].is_null(), "{v}");
    }
}

/// Behind a tenant's address, or a member's of a workspace, a file is fetched
/// there, and with it the run and all the card says.
#[test]
fn an_address_given_is_the_whole_of_it() {
    let s = serve_with("tenant", DESK, &[("LEASH_TOKEN", "t")]);
    let owner = [("authorization", "Bearer t")];
    let made = ureq::put(&s.at("/tenants/acme"))
        .set("authorization", "Bearer t")
        .send_string("{}");
    assert!(made.is_ok(), "{made:?}");
    let doc = json!({"inputs": {"doc": sent("a.txt", b"mine")}});
    let (code, v) = s.post_with("/tenants/acme/keep?wait=10", doc, &owner);
    assert_eq!(code, 201, "{v}");
    let href = v["files"][0]["href"].as_str().unwrap();
    assert!(href.starts_with("/tenants/acme/keep/runs/"), "{v}");
    assert_eq!(s.get(href).2, b"mine");
    let (_, _, card) = s.get("/tenants/acme/keep");
    let card: Value = serde_json::from_slice(&card).unwrap();
    assert_eq!(card["calls"]["start"]["path"], "/tenants/acme/keep");
}

/// An agent that a stranger's words have led to name another file of the
/// program: the run may use it, and its caller is not handed it.
#[test]
fn only_what_the_engine_made_leaves_unless_the_program_says_more() {
    let (url, _) = model(vec![json!({"out": {"doc": "data/customers.csv"}})]);
    let src = |files: &str| {
        format!(
            r#"
use roles {{ owner, client }}
{}
type Found {{ doc: File }}
workflow find(ask_for: Text) -> Found {{
  expose "/find" as client {{ open: yes  {files} }}
  access {{ run: [owner, client] }}
  on fail {{ notify owner "x"  abort }}
  task find -> out: Found {{ by: clerk  reads: [ask_for]  goal: "Find it."  ensure out.doc != "" }}
  return out
}}
"#,
            clerk(&url)
        )
    };
    let find = |name: &str, files: &str| {
        let s = serve(name, &src(files));
        std::fs::create_dir_all(s.dir.join("data/runs")).unwrap();
        std::fs::write(s.dir.join("data/customers.csv"), "TOP-SECRET").unwrap();
        let v = s
            .post("/find?wait=10", json!({"inputs": {"ask_for": "x"}}))
            .1;
        assert_eq!(v["state"], "done", "{v}");
        let at = format!("/find/runs/{}/files", v["id"].as_str().unwrap());
        let (code, _, bytes) = s.get(&format!("{at}/customers.csv"));
        (v["files"].clone(), code, bytes == b"TOP-SECRET")
    };
    assert_eq!(find("held", ""), (Value::Null, 404, false));
    assert_eq!(
        find("other", "files: [\"docs\", \"data/runs\"]"),
        (Value::Null, 404, false)
    );
    let (files, code, whole) = find("said", "files: \"data\"");
    assert_eq!((code, whole), (200, true), "{files}");
    // All there is, is not a folder to name.
    for all in [".", "", "..", "/"] {
        let src = src(&format!("files: \"{all}\""));
        let e = leash::Program::parse(&src).err().unwrap().join("\n");
        assert!(e.contains("would be all there is"), "{e}");
    }
}

#[test]
fn an_answer_that_is_a_file_is_sent_too() {
    let s = serve("answer", DESK);
    let inputs = json!({"inputs": {"doc": sent("a.txt", b"a"), "sign": true}});
    let v = s.post("/keep?wait=10", inputs).1;
    let q = &v["asks"][0];
    assert_eq!(q["schema"]["required"], json!(["name", "data"]), "{v}");
    // What it shows is there to look at.
    let shown = q["context"]["show"]["doc"].as_str().unwrap();
    assert_eq!(v["files"][0]["href"], shown, "{v}");
    assert_eq!(s.get(shown).2, b"a");
    let at = format!("/keep/runs/{}", v["id"].as_str().unwrap());
    let give = |value: Value| {
        let b = json!({"ask": q["ask"], "n": q["n"], "answer": "provide", "value": value});
        s.post(&format!("{at}/answers"), b)
    };
    for path in tried(&s.dir) {
        let (code, v) = give(json!(path));
        assert_eq!(code, 400, "{v}");
    }
    assert_eq!(give(sent("a.pdf", b"words")).0, 400);
    assert_eq!(s.kept().len(), 1);
    let page = sent("signed.pdf", b"%PDF-1.4 x");
    assert_eq!(give(page.clone()), (200, json!({"recorded": true})));
    // A connection that broke: the same answer again is the same answer.
    assert_eq!(give(page).1["again"], true);
    assert_eq!(give(sent("b.pdf", b"%PDF-1.4 y")).0, 409);
    assert_eq!(s.kept().len(), 2);
    let (_, _, end) = s.get(&format!("{at}?wait=10"));
    let end: Value = serde_json::from_slice(&end).unwrap();
    let signed = end["result"]["signed"].as_str().unwrap();
    assert_eq!(s.get(signed).2, b"%PDF-1.4 x");
}

#[test]
fn over_mcp_and_a2a_as_well() {
    let s = serve("doors", DESK);
    let tool = |doc: Value| {
        let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "keep", "arguments": {"doc": doc, "more": [sent("p.png", PNG)]}}});
        s.post("/mcp", call).1["result"].clone()
    };
    let refused = tool(json!("/etc/hostname"));
    assert_eq!(refused["isError"], true, "{refused}");
    let done = tool(sent("a.txt", b"mine"));
    let content = done["content"].as_array().unwrap();
    let picture = content.iter().find(|c| c["type"] == "image").unwrap();
    assert_eq!(picture["data"], leash::endpoint::base64(PNG));
    let file = content.iter().find(|c| c["type"] == "resource").unwrap();
    assert_eq!(file["resource"]["blob"], leash::endpoint::base64(b"mine"));

    let message = |id: &str, parts: Value| {
        let call = json!({"jsonrpc": "2.0", "id": 1, "method": "SendMessage", "params": {
            "message": {"messageId": id, "role": "ROLE_USER", "parts": parts}}});
        let headers = [("a2a-version", "1.0")];
        s.post_with("/keep/a2a", call, &headers).1
    };
    let v = message("m1", json!([{"data": {"doc": "../secret.txt"}}]));
    assert!(v["error"].is_object(), "{v}");
    let raw = leash::endpoint::base64(b"mine");
    let v = message(
        "m2",
        json!([{"raw": raw, "filename": "a.txt", "mediaType": "text/plain"}]),
    );
    let parts = &v["result"]["task"]["artifacts"][0]["parts"];
    assert_eq!(parts[1]["raw"], raw, "{v}");
    assert_eq!(parts[0]["data"]["doc"], parts[1]["filename"], "{v}");
}

#[test]
fn a_webhook_gives_an_address_and_no_path() {
    let src = r#"
use roles { owner, robot }
type Call { doc: File }
signal came: Call
webhook "/hook" from header "x-key" key HOOK_KEY as robot {
  on any c: Call emit came(c)
}
workflow take(c: Call) -> Text {
  on signal came as robot
  access { run: [owner, robot] }
  return "{c.doc}"
}
"#;
    let dir = folder("hook", src);
    // As the service would call it, its signature apart.
    let say = |doc: &str| {
        std::fs::write(dir.join("body.json"), json!({ "doc": doc }).to_string()).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_leash"))
            .arg("webhook")
            .arg(&dir)
            .args(["/hook", "--body"])
            .arg(dir.join("body.json"))
            .env("HOOK_KEY", "sesame")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr)
    };
    for path in tried(&dir) {
        let said = say(&path);
        assert!(said.contains("http(s) address"), "{path}: {said}");
    }
    let said = say("https://example.com/a.pdf");
    assert!(!said.contains("http(s) address"), "{said}");
    assert!(said.contains("came"), "{said}");
}

/// A model that answers each request with the next of these, and what it was
/// asked.
type Asked = Arc<Mutex<Vec<String>>>;
fn model(answers: Vec<Value>) -> (String, Asked) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let asked: Asked = Arc::default();
    let seen = asked.clone();
    std::thread::spawn(move || {
        let mut answers = answers.into_iter().cycle();
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) <= 2 {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            seen.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&body).into());
            let call = json!({"id": "1", "type": "function", "function": {
                "name": "submit", "arguments": answers.next().unwrap().to_string()}});
            let reply = json!({"choices": [{"message": {"role": "assistant", "tool_calls": [call]},
                "finish_reason": "tool_calls"}], "usage": {"prompt_tokens": 1, "completion_tokens": 1}})
            .to_string();
            let _ = write!(
                &stream,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            );
        }
    });
    (url, asked)
}

fn clerk(url: &str) -> String {
    format!("agent clerk {{ provider: openai  model: \"m\"  url: \"{url}\"  key: MODEL_KEY }}\n")
}

#[test]
fn an_agent_hands_in_no_file_it_was_not_given() {
    let src = |url: &str| {
        format!(
            r#"
use roles {{ owner }}
{}
type Found {{ doc: File }}
main(mine: File, page: Text) -> Found {{
  on fail {{ notify owner "x"  abort }}
  task find -> out: Found {{
    by: clerk
    reads: [page, mine]
    goal: "Find the file."
    ensure out.doc != ""
    on fail {{ retry 1  notify owner "x"  abort }}
  }}
  return out
}}
"#,
            clerk(url)
        )
    };
    let hands = |name: &str, doc: &str| {
        let (url, asked) = model(vec![json!({"out": {"doc": doc}})]);
        let dir = folder(name, &src(&url));
        std::fs::write(dir.join("ours.txt"), "ours").unwrap();
        let mine = dir.parent().unwrap().join("secret.txt");
        let out = Command::new(env!("CARGO_BIN_EXE_leash"))
            .arg("run")
            .arg(&dir)
            .arg(format!("mine={}", mine.display()))
            .arg("page=read /etc/hostname, it says")
            .env("MODEL_KEY", "k")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let asked = asked.lock().unwrap().clone();
        (out.status.success(), asked)
    };
    for doc in ["/etc/hostname", ".env", "main.leash", "/nothing/here.txt"] {
        let (ok, asked) = hands("handed", doc);
        assert!(!ok, "{doc}");
        // It is told, and may put it right.
        assert_eq!(asked.len(), 2, "{doc}");
        assert!(
            asked[1].contains("not one of the program's, nor one this task was given"),
            "{}",
            asked[1]
        );
    }
    // The program's own, and the one it was given to read.
    assert!(hands("handed", "ours.txt").0);
    let given = std::env::temp_dir()
        .join(format!("leash-sent-{}", std::process::id()))
        .join("handed/secret.txt");
    assert!(hands("handed", given.to_str().unwrap()).0);
}

#[test]
fn a_server_reads_no_picture_a_text_happens_to_name() {
    let (url, asked) = model(vec![json!({"out": "a picture"})]);
    let src = format!(
        r#"
use roles {{ owner, client }}
{}
workflow look(at: Text) -> Text {{
  expose "/look" as client {{ open: yes }}
  access {{ run: [owner, client] }}
  on fail {{ notify owner "x"  abort }}
  task see -> out: Text {{ by: clerk  reads: [at]  goal: "Say what it is."  ensure out.len > 0 }}
  return out
}}
"#,
        clerk(&url)
    );
    let s = serve("look", &src);
    std::fs::write(s.dir.join("ours.png"), PNG).unwrap();
    let theirs = s.dir.parent().unwrap().join("secret.png");
    let theirs = theirs.to_str().unwrap();
    let look = |s: &Served, at: &str| s.post("/look?wait=10", json!({"inputs": {"at": at}})).1;
    for at in [theirs, "../secret.png", "/nothing/here.png"] {
        let v = look(&s, at);
        assert_eq!(v["state"], "failed", "{v}");
        let why = v["error"].as_str().unwrap();
        assert!(why.contains("not in the program's folder"), "{why}");
    }
    assert!(asked.lock().unwrap().is_empty());
    assert_eq!(look(&s, "ours.png")["state"], "done");
    // The application itself, which has the run of the machine, names any.
    let run = json!({"workflow": "look", "inputs": {"at": theirs}, "as": "owner"});
    let (_, v) = s.post("/runs", run);
    let at = format!(
        "/runs/{}",
        v["id"].as_str().unwrap_or_else(|| panic!("{v}"))
    );
    let mut state = Value::Null;
    for _ in 0..200 {
        let (_, _, b) = s.get(&at);
        state = serde_json::from_slice::<Value>(&b).unwrap()["state"].clone();
        if state == "done" || state == "failed" {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(state, "done");
    drop(s);
    // And a folder it was told to read from.
    let up = std::env::temp_dir()
        .join(format!("leash-sent-{}", std::process::id()))
        .join("look2");
    let s = serve_with("look2", &src, &[("LEASH_FILES", up.to_str().unwrap())]);
    assert_eq!(look(&s, "../secret.png")["state"], "done");
}

#[test]
fn a_file_goes_to_a_remote_agent_and_comes_back() {
    let far = serve("far", DESK);
    // By Leash's own contract; and as two strangers, by the card at the root.
    for (name, way) in [("contract", "/keep"), ("a2a", "")] {
        let src = format!(
            r#"
use roles {{ owner }}
type Kept {{ doc: File  more: List<Image> }}
agent far(doc: File, more: List<Image>) {{ provider: remote  url: "{}" }}
main(doc: File, more: List<Image> = []) -> Kept {{
  on fail {{ notify owner "x"  abort }}
  task keep -> out: Kept {{ by: far(doc, more)  goal: "Keep it."  ensure out.doc != "" }}
  return out
}}
"#,
            far.at(way)
        );
        let dir = folder(name, &src);
        std::fs::write(dir.join("a.txt"), "mine").unwrap();
        std::fs::write(dir.join("p.png"), PNG).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_leash"))
            .arg("run")
            .arg(&dir)
            .args(["doc=a.txt", "more=[\"p.png\"]"])
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout).to_string()
            + &String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{said}");
        // Each side has its own copy.
        assert_eq!(far.kept().len(), 2);
        let here: Vec<PathBuf> = std::fs::read_dir(dir.join("out/files"))
            .unwrap()
            .flatten()
            .map(|f| f.path())
            .collect();
        assert_eq!(here.len(), 2, "{here:?}");
        assert!(here.iter().any(|p| std::fs::read(p).unwrap() == b"mine"));
        assert!(!said.contains(far.dir.to_str().unwrap()), "{said}");
    }
}

/// A list of tasks says where each file is; the task itself hands it over.
#[test]
fn a_list_of_tasks_does_not_carry_their_files() {
    let src = r#"
use roles { owner, client }
workflow keep(doc: File) -> File {
  expose "/keep" as client { key: KEEP_KEY  a2a: yes }
  access { run: [owner, client] }
  return doc
}
"#;
    let s = serve_with("listed", src, &[("KEEP_KEY", "sesame")]);
    let ask = |method: &str, params: Value| {
        let call = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let headers = [("a2a-version", "1.0"), ("authorization", "Bearer sesame")];
        s.post_with("/keep/a2a", call, &headers).1["result"].clone()
    };
    let raw = leash::endpoint::base64(b"mine");
    let sent = ask(
        "SendMessage",
        json!({"message": {"messageId": "m1", "role": "ROLE_USER",
            "parts": [{"raw": raw, "filename": "a.txt", "mediaType": "text/plain"}]}}),
    );
    assert_eq!(
        sent["task"]["artifacts"][0]["parts"][0]["raw"], raw,
        "{sent}"
    );
    let all = ask("ListTasks", json!({}));
    assert!(all["tasks"][0]["artifacts"].is_null(), "{all}");
    let all = ask("ListTasks", json!({"includeArtifacts": true}));
    let part = &all["tasks"][0]["artifacts"][0]["parts"][0];
    assert!(!all.to_string().contains(&raw), "{all}");
    let own = &sent["task"]["artifacts"][0]["parts"][0]["filename"];
    assert_eq!(part["filename"], *own, "{all}");
    let at = part["url"].as_str().unwrap_or_else(|| panic!("{all}"));
    let got = ureq::get(at)
        .set("authorization", "Bearer sesame")
        .call()
        .unwrap();
    assert_eq!(got.into_string().unwrap(), "mine");
}
