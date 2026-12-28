//! What a program names by an address: `leash fetch` reads it, everything
//! else reads what was fetched (SPEC §1).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

/// A web server of this machine: what it holds, and what it was asked.
struct Web {
    at: String,
    holds: Arc<Mutex<HashMap<String, String>>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Web {
    fn new(files: &[(&str, &str)]) -> Web {
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://127.0.0.1:{}", door.local_addr().unwrap().port());
        let own = files.iter().map(|(p, t)| (p.to_string(), t.to_string()));
        let holds = Arc::new(Mutex::new(own.collect::<HashMap<_, _>>()));
        let asked = Arc::new(Mutex::new(vec![]));
        let (h, a) = (holds.clone(), asked.clone());
        std::thread::spawn(move || {
            for c in door.incoming().flatten() {
                let mut c = c;
                let (mut got, mut buf) = (vec![], [0u8; 4096]);
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    match c.read(&mut buf) {
                        Ok(n) if n > 0 => got.extend(&buf[..n]),
                        _ => break,
                    }
                }
                let got = String::from_utf8_lossy(&got).to_string();
                let path = got.split(' ').nth(1).unwrap_or("").to_string();
                let key = got.lines().find_map(|l| {
                    let (n, v) = l.split_once(':')?;
                    n.eq_ignore_ascii_case("authorization")
                        .then(|| v.trim().to_string())
                });
                a.lock().unwrap().push(match &key {
                    Some(k) => format!("{path} {k}"),
                    None => path.clone(),
                });
                let text = h.lock().unwrap().get(&path).cloned();
                let closed = path.starts_with("/closed/") && key.as_deref() != Some("Bearer k3y");
                let (status, extra, body) = match text {
                    _ if closed => ("401 Unauthorized", String::new(), String::new()),
                    Some(t) if t.starts_with("-> ") => (
                        "302 Found",
                        format!("location: {}\r\n", &t[3..]),
                        String::new(),
                    ),
                    Some(t) => ("200 OK", String::new(), t),
                    None => ("404 Not Found", String::new(), "no".into()),
                };
                let _ = write!(
                    c,
                    "HTTP/1.1 {status}\r\n{extra}content-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        Web { at, holds, asked }
    }

    fn put(&self, path: &str, text: &str) {
        self.holds.lock().unwrap().insert(path.into(), text.into());
    }

    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
}

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    fn new(name: &str) -> Folder {
        let id = format!("leash-documents-{name}-{}", std::process::id());
        let dir = std::env::temp_dir().join(id);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Folder(leash::real::path(&dir).unwrap())
    }

    fn put(&self, name: &str, text: &str) {
        let to = self.0.join(name);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(to, text).unwrap();
    }

    fn leash(&self, args: &[&str]) -> (bool, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_leash"))
            .args(args)
            .current_dir(&self.0)
            .env("DOCS_KEY", "k3y")
            .output()
            .unwrap();
        let said = [&out.stdout[..], &out.stderr[..]].concat();
        (out.status.success(), String::from_utf8_lossy(&said).into())
    }

    fn ok(&self, args: &[&str]) -> String {
        let (ok, said) = self.leash(args);
        assert!(ok, "{args:?}: {said}");
        said
    }

    fn no(&self, args: &[&str]) -> String {
        let (ok, said) = self.leash(args);
        assert!(!ok, "{args:?}: {said}");
        said
    }

    fn kept(&self) -> Vec<String> {
        let all = std::fs::read_dir(self.0.join(".leash/documents"));
        let name = |e: std::fs::DirEntry| e.file_name().to_string_lossy().to_string();
        let mut all: Vec<String> = all.into_iter().flatten().flatten().map(name).collect();
        all.sort();
        all
    }
}

const ORDER: &str = r##"{"$defs":{"Order":{"type":"object","required":["id","lines"],"additionalProperties":false,"properties":{"id":{"type":"string"},"lines":{"type":"array","items":{"$ref":"parts/line.json"}},"to":{"$ref":"parts/address.yaml#/$defs/Address"}}}}}"##;
const LINE: &str = r#"{"title":"Line","type":"object","required":["sku","count"],"properties":{"sku":{"type":"string"},"count":{"type":"integer","minimum":1}}}"#;
const ADDRESS: &str = "$defs:\n  Address:\n    type: object\n    required: [city]\n    properties:\n      city: {type: string}\n";

fn order(web: &Web) -> String {
    format!(
        "use roles {{ owner }}\ntype Order from \"{}/s/order.json#/$defs/Order\"\n\
         main(order: Order) -> Int {{ return order.lines.map(l => l.count).sum }}\n\
         test \"x\" {{\n  run main(order: Order {{ id: \"1\", lines: [Line {{ sku: \"a\", count: 2 }}] }}) as owner\n  expect result == 2\n}}\n",
        web.at
    )
}

fn shop() -> Web {
    Web::new(&[
        ("/s/order.json", ORDER),
        ("/s/parts/line.json", LINE),
        ("/s/parts/address.yaml", ADDRESS),
    ])
}

#[test]
fn a_schema_is_fetched_once_with_those_it_names_and_held_to() {
    let (web, f) = (shop(), Folder::new("schema"));
    f.put("main.leash", &order(&web).replace("Line {", "OrderLine {"));
    // Nothing goes to the network but `leash fetch`.
    let said = f.no(&["check", "."]);
    assert!(
        said.contains("order.json is not fetched: `leash fetch` reads it"),
        "{said}"
    );
    assert!(said.contains("main.leash:2:"), "{said}");
    assert!(web.asked().is_empty());
    let said = f.ok(&["fetch"]);
    assert_eq!(said.matches("  fetched").count(), 3, "{said}");
    assert_eq!(
        web.asked(),
        [
            "/s/order.json",
            "/s/parts/line.json",
            "/s/parts/address.yaml"
        ]
    );
    f.ok(&["test", "."]);
    assert!(f
        .no(&[
            "run",
            ".",
            r#"order={"id":"1","lines":[{"sku":"a","count":0}]}"#,
            "--as",
            "owner"
        ])
        .contains("`count` is at least 1"));
    // Fetched before: nobody is asked.
    assert_eq!(f.ok(&["fetch"]).matches("(fetched before)").count(), 3);
    assert!(web.asked().is_empty());
    // From the lock alone, on another machine.
    std::fs::remove_dir_all(f.0.join(".leash")).unwrap();
    assert!(f
        .no(&["check", "."])
        .contains("and not in .leash/documents: run `leash fetch`"));
    f.ok(&["fetch"]);
    f.ok(&["test", "."]);
    // What was changed since is not read, here or there.
    let name = f
        .kept()
        .into_iter()
        .find(|n| n.ends_with("line.json"))
        .unwrap();
    f.put(
        &format!(".leash/documents/{name}"),
        &LINE.replace("minimum", "maximum"),
    );
    let said = f.no(&["check", "."]);
    assert!(
        said.contains("line.json: the copy in .leash/documents is not what was fetched"),
        "{said}"
    );
    f.ok(&["fetch"]);
    f.ok(&["check", "."]);
    web.put(
        "/s/parts/line.json",
        &LINE.replace("\"minimum\":1", "\"minimum\":3"),
    );
    std::fs::remove_dir_all(f.0.join(".leash")).unwrap();
    let said = f.no(&["fetch"]);
    assert!(
        said.contains("line.json is not what packages.lock says it was"),
        "{said}"
    );
    assert!(said.contains("`leash fetch --update yes`"), "{said}");
    f.ok(&["fetch", "--update", "yes"]);
    assert!(f.no(&["test", "."]).contains("`count` is at least 3"));
    // What nothing names any more goes.
    f.put("main.leash", "main() { return \"x\" }\n");
    assert!(f.ok(&["fetch"]).contains("nothing to fetch"));
    assert_eq!(f.kept(), Vec::<String>::new());
    assert!(!f.0.join("packages.lock").exists());
}

#[test]
fn a_run_keeps_the_documents_it_began_with() {
    let (web, f) = (shop(), Folder::new("kept"));
    let src = order(&web)
        .replace("main(", "signal go: Text\nmain(")
        .replace("{ return", "{ wait for signal go timeout 1d -> g  return");
    let src = src.split("test \"x\"").next().unwrap().to_string();
    f.put("main.leash", &src);
    f.ok(&["fetch"]);
    let input = r#"order={"id":"1","lines":[{"sku":"a","count":2}]}"#;
    let run = [
        "run",
        ".",
        input,
        "--as",
        "owner",
        "--runs",
        "runs",
        "--journal",
        "runs/a.jsonl",
    ];
    let said = f.no(&run);
    assert!(said.contains("waiting for signal"), "{said}");
    let versions = std::fs::read_dir(f.0.join("runs/.versions")).unwrap();
    let tree = versions.flatten().next().unwrap().path().join("tree");
    let there = std::fs::read_dir(tree.join(".leash/documents")).unwrap();
    assert_eq!(there.count(), 3);
    // The program moves on; the kept version is read with its own.
    let (ok, said) = f.leash(&["check", tree.to_str().unwrap()]);
    assert!(ok, "{said}");
}

const COMMON: &str = "syntax = \"proto3\";\npackage shop.v1;\nmessage Money { int32 cents = 1; }\n";
const ORDERS: &str = "syntax = \"proto3\";\npackage shop.v1;\nimport \"shop/v1/common.proto\";\nimport \"google/protobuf/timestamp.proto\";\nservice Orders { rpc Price (Ask) returns (Money); }\nmessage Ask { string id = 1; google.protobuf.Timestamp at = 2; }\n";
const API: &str = "openapi: 3.0.3\ninfo: {title: Shop, version: \"1\"}\nservers: [{url: /v1}]\npaths:\n  /orders/{id}:\n    get:\n      operationId: getOrder\n      parameters: [{name: id, in: path, required: true, schema: {type: integer}}]\n      responses: {\"200\": {description: ok, content: {application/json: {schema: {type: object, required: [id], properties: {id: {type: integer}}}}}}}\n";

#[test]
fn a_service_a_proto_a_prompt_and_a_script_at_an_address() {
    let web = Web::new(&[
        ("/p/shop/v1/orders.proto", ORDERS),
        ("/p/shop/v1/common.proto", COMMON),
        ("/api.yaml", API),
        ("/tone.md", "Write as {who} would.\n"),
        ("/people.json", "[{\"name\": \"Ana\"}]"),
        ("/moved.yaml", "-> /api.yaml"),
    ]);
    let f = Folder::new("others");
    let at = &web.at;
    f.put(
        "main.leash",
        &format!(
            "use roles {{ owner }}\n\
             api calls {{\n  url: \"https://grpc.example\"\n  proto: \"{at}/p/shop/v1/orders.proto\"\n  \
               tool price(id: Text) -> Price rpc \"shop.v1.Orders/Price\" \"What it costs.\"\n}}\n\
             type Price {{ cents: Int }}\n\
             type Ask from \"{at}/p/shop/v1/orders.proto#Ask\"\n\
             api shop {{\n  openapi: \"{at}/moved.yaml\"\n  \
               tool order(id: Int) -> Got operation \"getOrder\" \"One order.\"\n}}\n\
             type Got {{ id: Int }}\n\
             import \"{at}/tone.md\" as tone(who: Text)\n\
             import \"{at}/people.json\" as people: List<Person>\n\
             type Person {{ name: Text }}\n\
             main() -> Text {{\n  call price(id: \"1\") -> p: Price\n  call order(id: 7) -> o: Got\n  \
               return \"{{tone(people.at(1).name)}} {{p.cents}} {{o.id}}\"\n}}\n\
             test \"x\" {{\n  run main() as owner\n  tool price returns Price {{ cents: 5 }}\n  tool order returns Got {{ id: 7 }}\n  \
               expect result == \"Write as Ana would. 5 7\"\n}}\n"
        ),
    );
    let said = f.ok(&["fetch"]);
    assert_eq!(said.matches("  fetched").count(), 5, "{said}");
    f.ok(&["test", "."]);
    // The service is where its document is in the end.
    let said = f.ok(&["doctor", "main.leash"]);
    assert!(said.contains(&format!("{at}/v1")), "{said}");
    // A tool that the document does not have.
    let src = std::fs::read_to_string(f.0.join("main.leash")).unwrap();
    f.put("main.leash", &src.replace("\"getOrder\"", "\"getOrders\""));
    assert!(f.no(&["check", "."]).contains("getOrder"));
}

#[test]
fn a_key_goes_to_the_host_it_is_for() {
    let other = Web::new(&[("/line.json", LINE)]);
    let web = Web::new(&[
        ("/closed/line.json", LINE),
        (
            "/closed/away.json",
            &format!(
                "-> {}/line.json",
                other.at.replace("127.0.0.1", "localhost")
            ),
        ),
    ]);
    let f = Folder::new("key");
    let src = |path: &str| {
        format!(
            "type Line from \"{}{path}\"\nmain() {{ return \"x\" }}\n",
            web.at
        )
    };
    f.put("main.leash", &src("/closed/line.json"));
    let said = f.no(&["fetch"]);
    assert!(
        said.contains("main.leash:1") && said.contains("it answered 401"),
        "{said}"
    );
    // With its port: what else that machine serves is not shown the key.
    let at = web.at.trim_start_matches("http://");
    assert!(
        said.contains(&format!("`leash fetch --key {at}=NAME_OF_A_VARIABLE`")),
        "{said}"
    );
    // The variable may stand in the `.env` beside the program.
    f.put(".env", "KEPT_BESIDE=k3y\n");
    f.ok(&["fetch", "--key", &format!("{at}=KEPT_BESIDE")]);
    std::fs::remove_dir_all(f.0.join(".leash")).unwrap();
    std::fs::remove_file(f.0.join("packages.lock")).unwrap();
    assert!(f
        .no(&["fetch", "--key", "127.0.0.1=NOT_SET_ANYWHERE"])
        .contains("`NOT_SET_ANYWHERE` is not set"));
    assert!(f
        .no(&["fetch", "--key", "k3y"])
        .contains("the host, and the variable"));
    web.asked();
    f.ok(&["fetch", "--key", "127.0.0.1=DOCS_KEY"]);
    assert_eq!(web.asked(), ["/closed/line.json Bearer k3y"]);
    f.ok(&["check", "."]);
    // With its port as well, and one that no document is at is said.
    web.put("/closed/line.json?again", LINE);
    let at = web.at.trim_start_matches("http://").to_string();
    let port = at.rsplit(':').next().unwrap();
    f.put("main.leash", &src("/closed/line.json?again"));
    let to = |at: &str| format!("{at}=DOCS_KEY");
    let said = f.no(&["fetch", "--key", &to(&format!("127.0.0.1:1{port}"))]);
    assert!(said.contains("it answered 401"), "{said}");
    web.asked();
    let said = f.ok(&["fetch", "--key", &to(&at), "--key", &to("docs.example")]);
    assert_eq!(web.asked(), ["/closed/line.json?again Bearer k3y"]);
    assert!(
        said.contains("--key docs.example: no document of this program is at that address"),
        "{said}"
    );
    assert!(!said.contains(&format!("--key {at}")), "{said}");
    // Another host is sent nothing.
    f.put("main.leash", &src("/closed/away.json"));
    f.ok(&["fetch", "--key", "127.0.0.1=DOCS_KEY"]);
    assert_eq!(other.asked(), ["/line.json"]);
    // Nor is a key written in the program.
    f.put(
        "main.leash",
        "type A from \"https://ana:s3cret@s.example/a.json\"\nmain() { return \"x\" }\n",
    );
    let said = f.no(&["fetch"]);
    assert!(
        said.contains("not written in an address") && !said.contains("s3cret"),
        "{said}"
    );
}

#[test]
fn what_is_no_such_document_is_refused() {
    let web = Web::new(&[
        ("/page.json", "<html>Not found</html>"),
        ("/list.json", "[1]"),
        ("/a.proto", "message {"),
        ("/lib.leash", "main() { return \"x\" }"),
        (
            "/far.json",
            r#"{"type":"object","properties":{"a":{"$ref":"gone.json"}}}"#,
        ),
    ]);
    let f = Folder::new("wrong");
    for (line, why) in [
        ("type A from \"{}/page.json\"", "main.leash:1: http"),
        ("type A from \"{}/list.json\"", "a schema is an object"),
        ("type A from \"{}/none.json\"", "it answered 404"),
        ("type A from \"{}/a.proto#A\"", "a.proto"),
        (
            "type A from \"http://s.example/a.json\"",
            "is not `https://`",
        ),
        ("import \"{}/none.md\" as a", "none.md: it answered 404"),
    ] {
        f.put(
            "main.leash",
            &format!(
                "{}\nmain() {{ return \"x\" }}\n",
                line.replace("{}", &web.at)
            ),
        );
        let said = f.no(&["fetch"]);
        assert!(said.contains(why), "{line}: {said}");
    }
    f.put(
        "main.leash",
        &format!(
            "import \"{}/lib.leash\"\nmain() {{ return \"x\" }}\n",
            web.at
        ),
    );
    let said = f.no(&["check", "."]);
    assert!(
        said.contains("the code of another program is a package"),
        "{said}"
    );
    // One that a schema names and nobody has: said now, refused when read.
    f.put(
        "main.leash",
        &format!(
            "type A from \"{}/far.json\"\nmain() {{ return \"x\" }}\n",
            web.at
        ),
    );
    let said = f.ok(&["fetch"]);
    assert!(
        said.contains("gone.json  not fetched: it answered 404 (named by"),
        "{said}"
    );
    let said = f.no(&["check", "."]);
    assert!(
        said.contains("`$ref: gone.json`") && said.contains("is not fetched"),
        "{said}"
    );
}

#[test]
fn programs_that_share_a_folder_share_the_lock() {
    let (web, f) = (shop(), Folder::new("shared"));
    f.put(
        "a.leash",
        "import \"types.leash\"\nmain(l: Line) { return \"{l.count}\" }\n",
    );
    f.put(
        "types.leash",
        &format!("type Line from \"{}/s/parts/line.json\"\n", web.at),
    );
    f.put(
        "b.leash",
        &format!(
            "type B from \"{}/s/parts/address.yaml#/$defs/Address\"\nmain() {{ return \"x\" }}\n",
            web.at
        ),
    );
    f.ok(&["fetch", "a.leash"]);
    f.ok(&["fetch", "b.leash"]);
    f.ok(&["check", "a.leash"]);
    f.ok(&["check", "b.leash"]);
    // A schema of the program's own that names one elsewhere.
    f.put("own.json", &format!("{{\"type\":\"object\",\"properties\":{{\"l\":{{\"$ref\":\"{}/s/parts/line.json\"}}}}}}", web.at));
    f.put(
        "c.leash",
        "type C from \"own.json\"\nmain(c: C) { return \"x\" }\n",
    );
    std::fs::remove_dir_all(f.0.join(".leash")).unwrap();
    f.ok(&["fetch", "c.leash"]);
    f.ok(&["check", "c.leash"]);
}

#[test]
fn a_package_brings_its_documents() {
    let (web, f) = (shop(), Folder::new("package"));
    f.put("lib/main.leash", &format!("public type Line from \"{}/s/parts/line.json\"\npublic fn many(l: Line) -> Int = l.count * 2\n", web.at));
    f.put("app/main.leash", "package lib from \"../lib\"\nuse roles { owner }\nmain(l: lib::Line) -> Int { return lib::many(l) }\ntest \"x\" {\n  run main(l: lib::Line { sku: \"a\", count: 4 }) as owner\n  expect result == 8\n}\n");
    f.ok(&["fetch", "app"]);
    f.ok(&["test", "app"]);
    f.ok(&[
        "run",
        "app",
        r#"l={"sku":"a","count":1}"#,
        "--as",
        "owner",
        "--runs",
        "runs",
    ]);
    let of = |p: &Path| std::fs::read_dir(p).map(|d| d.count()).unwrap_or(0);
    let versions = std::fs::read_dir(f.0.join("runs/.versions")).unwrap();
    let kept = versions.flatten().next().unwrap().path();
    assert_eq!(of(&kept.join("tree/.leash/documents")), 1);
}

/// An address that is not the same everywhere: a variable holds it, or a part
/// of it. `leash fetch` alone reads the variable; what was read is known by
/// what the program says.
#[test]
fn a_variable_says_where_a_document_is() {
    let web = shop();
    let schema = r#"{"type": "object", "properties": {"id": {"type": "string"}, "for": {"$ref": "who.json"}}, "required": ["id", "for"]}"#;
    web.put("/v7/ticket.json", schema);
    web.put(
        "/v7/who.json",
        r#"{"type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]}"#,
    );
    web.put("/v7/tone.md?key=s3cret", "Be kind.");
    let f = Folder::new("variables");
    let main = |at: &str| {
        format!(
            r#"use roles {{ owner }}
type Ticket from "{at}/{{TICKETS_VERSION}}/ticket.json"
type Who from WHO_SCHEMA
import "{{TONE_URL}}" as tone
main(t: Ticket, w: Who) -> Text {{
  access {{ run: [owner] }}
  return t.for.name + w.name + tone
}}
test "reads" {{
  run main(t: {{ id: "a", for: {{ name: "x" }} }}, w: {{ name: "y" }}) as owner
  expect result == "xyBe kind."
}}
"#
        )
    };
    f.put("main.leash", &main(&web.at));
    let said = f.no(&["check", "."]);
    assert!(
        said.contains("/{TICKETS_VERSION}/ticket.json is not fetched"),
        "{said}"
    );
    let said = f.no(&["fetch", "."]);
    assert!(said.contains("TICKETS_VERSION is not set"), "{said}");
    let fetch = |version: &str, more: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_leash"))
            .args(["fetch", "."])
            .args(more)
            .current_dir(&f.0)
            .env("TICKETS_VERSION", version)
            .env("WHO_SCHEMA", format!("{}/v7/who.json", web.at))
            .env("TONE_URL", format!("{}/v7/tone.md?key=s3cret", web.at))
            .output()
            .unwrap();
        let said = [&out.stdout[..], &out.stderr[..]].concat();
        (
            out.status.success(),
            String::from_utf8_lossy(&said).into_owned(),
        )
    };
    let (ok, said) = fetch("v7/../v8", &[]);
    assert!(
        !ok && said.contains("TICKETS_VERSION holds what is no part"),
        "{said}"
    );
    let (ok, said) = fetch("v7", &[]);
    assert!(ok, "{said}");
    assert!(said.contains("{WHO_SCHEMA}  "), "{said}");
    // Without the variables, everything reads what was fetched.
    f.ok(&["check", "."]);
    let said = f.ok(&["test", "."]);
    assert!(said.contains("1 test(s), 0 failed"), "{said}");
    let lock = std::fs::read_to_string(f.0.join("packages.lock")).unwrap();
    assert!(!lock.contains("s3cret"), "{lock}");
    assert!(lock.contains("/v7/who.json"), "{lock}");
    web.asked();
    // It is what was locked, wherever the variable leads now.
    let (ok, said) = fetch("v9", &[]);
    assert!(ok && said.contains("(fetched before)"), "{said}");
    assert!(web.asked().is_empty());
    let (ok, said) = fetch("v9", &["--update", "yes"]);
    assert!(!ok && said.contains("it answered 404"), "{said}");
    // What the call would say is no part of it.
    f.put(
        "main.leash",
        &main(&web.at).replace("TICKETS_VERSION", "version"),
    );
    let said = f.no(&["check", "."]);
    assert!(
        said.contains("is the NAME of a variable that `leash fetch` reads: `{VERSION}`"),
        "{said}"
    );
}

/// The same for the documents of a service, and of a broker.
#[test]
fn a_service_and_a_broker_have_theirs_in_a_variable() {
    let f = Folder::new("service-variable");
    let web = Web::new(&[(
        "/shop.yaml",
        "openapi: 3.0.0\ninfo: {title: s, version: '1'}\npaths:\n  /orders/{id}:\n    get:\n      operationId: getOrder\n      parameters: [{name: id, in: path, required: true, schema: {type: string}}]\n      responses: {'200': {description: ok, content: {application/json: {schema: {type: string}}}}}\n",
    )]);
    f.put(
        "main.leash",
        r#"use roles { owner }
api shop {
  url: SHOP_URL
  openapi: SHOP_DOC
  tool get_order(id: Text) -> Text reads operation "getOrder" "One order."
}
main() -> Text { access { run: [owner] }
  call get_order(id: "a") -> t: Text
  return t
}
"#,
    );
    let said = f.no(&["check", "."]);
    assert!(said.contains("{SHOP_DOC} is not fetched"), "{said}");
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["fetch", "."])
        .current_dir(&f.0)
        .env("SHOP_DOC", format!("{}/shop.yaml", web.at))
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{said}");
    f.ok(&["check", "."]);
    assert_eq!(
        f.ok(&["fmt", "main.leash", "--check", "yes"])
            .lines()
            .count(),
        1
    );
}
