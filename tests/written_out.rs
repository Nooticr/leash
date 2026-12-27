//! `body { query: "...", variables: { id: id } }` and `headers { "X-Run":
//! "run-{id}" }`: what a tool's request is made of, worked out from its inputs.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// The first line, the headers in small letters, and the body.
type Asked = Arc<Mutex<Vec<(String, String, String)>>>;

/// A service that keeps what it is sent, and answers `{"ok": true}`.
fn service() -> (u16, Asked) {
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    let asked: Asked = Default::default();
    let kept = asked.clone();
    std::thread::spawn(move || {
        for s in at.incoming().flatten() {
            let mut r = BufReader::new(&s);
            let (mut first, mut said, mut length) = (String::new(), String::new(), 0);
            r.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                let (name, value) = line.trim_end().split_once(':').unwrap();
                let name = name.to_ascii_lowercase();
                if name == "content-length" {
                    length = value.trim().parse().unwrap();
                }
                said += &format!("{name}:{value}\n");
            }
            let mut body = vec![0u8; length];
            r.read_exact(&mut body).unwrap();
            let first = first.trim().trim_end_matches(" HTTP/1.1").to_string();
            let body = String::from_utf8(body).unwrap();
            kept.lock().unwrap().push((first, said, body));
            let _ = (&s).write_all(b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 11\r\nconnection: close\r\n\r\n{\"ok\":true}");
        }
    });
    (port, asked)
}

fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-written-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn api(port: u16, tools: &str, steps: &str) -> String {
    format!("use roles {{ owner }}\ntype Kind = \"a\" | \"b\"\ntype Ref {{ kind: Kind, n: Int }}\napi t {{\n  url: \"http://127.0.0.1:{port}\"\n  headers {{ \"X-All\": \"1\" }}\n  {tools}\n}}\nmain(token: Secret) -> Text {{\n{steps}\n  return \"ok\"\n}}\n")
}

/// Plays it, and gives the outcome with all that its journal holds.
fn play(name: &str, src: &str) -> (Outcome, String) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    let journal = folder(name).join("run.jsonl").display().to_string();
    let out = Engine::live(&p)
        .without_sleeping()
        .journal(&journal)
        .run(None, &json!({"token": "s3cret-9"}), &json!({}), "owner")
        .unwrap()
        .outcome;
    (out, std::fs::read_to_string(&journal).unwrap())
}

fn refused(tool: &str, why: &str) {
    let src = api(9, tool, "");
    let said = match Program::parse(&src) {
        Ok(_) => panic!("accepted:\n{tool}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "{tool}\n{said}\nnot: {why}");
}

#[test]
fn a_body_is_written_out() {
    let (port, asked) = service();
    let src = api(
        port,
        r#"tool issue(id: Text, after: Text? = none, cursor: Text?) -> Json reads post "/graphql"
    body { query: r"query($id: ID!) { issue(id: $id) { title } }", variables: { id: id, after: after, cursor: cursor, fixed: none } }
    "One issue."
  tool all(ids: List<Text>) -> Json delete "/all" body ids.map(i => { id: i }) "All of them."
  tool charge(order: Text, cents: Int) -> Json once post "/charges/{order}" body { amount: cents, meta: { order: order } } as form "Charges."
  tool note(words: Text) -> Json post "/notes" body { words: words, by: "leash" } as xml "note" "Notes."
  tool raw(words: Text) -> Json post "/raw?of={words}" body "<n>{words.escape_html}</n>" as "application/xml" "Notes."
  tool plain(r: Ref, dry: Bool as query "dry") -> Json post "/plain" body r.kind "A word.""#,
        r#"  call issue(id: "7", cursor: none) -> a: Json
  call issue(id: "7", after: "c", cursor: "d") -> b: Json
  call all(ids: ["1", "2"]) -> c: Json
  call charge(order: "o1", cents: 1200) -> d: Json
  call note(words: "a < b") -> e: Json
  call raw(words: "a < b") -> f: Json
  call plain(r: { kind: "a", n: 1 }, dry: true) -> g: Json"#,
    );
    let (out, _) = play("body", &src);
    assert!(matches!(&out, Outcome::Done(v) if v == "ok"), "{out:?}");
    let sent = asked.lock().unwrap().clone();
    let of = |n: usize| (sent[n].0.as_str(), sent[n].2.as_str());
    let kind = |n: usize, k: &str| {
        assert!(
            sent[n].1.contains(&format!("content-type: {k}\n")),
            "{:?}",
            sent[n]
        );
    };
    let query = r#""query":"query($id: ID!) { issue(id: $id) { title } }""#;
    // One that was left out is no field, and one that is none is null.
    assert_eq!(
        of(0),
        (
            "POST /graphql",
            &*format!(r#"{{{query},"variables":{{"id":"7","cursor":null,"fixed":null}}}}"#)
        )
    );
    assert_eq!(
        of(1),
        (
            "POST /graphql",
            &*format!(
                r#"{{{query},"variables":{{"id":"7","after":"c","cursor":"d","fixed":null}}}}"#
            )
        )
    );
    kind(0, "application/json");
    assert_eq!(of(2), ("DELETE /all", r#"[{"id":"1"},{"id":"2"}]"#));
    assert_eq!(
        of(3),
        ("POST /charges/o1", "amount=1200&meta%5Border%5D=o1")
    );
    kind(3, "application/x-www-form-urlencoded");
    let (line, xml) = of(4);
    assert_eq!(line, "POST /notes");
    assert!(
        xml.contains("<note><words>a &lt; b</words><by>leash</by></note>"),
        "{xml}"
    );
    assert_eq!(of(5), ("POST /raw?of=a%20%3C%20b", "<n>a &lt; b</n>"));
    kind(5, "application/xml");
    assert_eq!(of(6), ("POST /plain?dry=true", "a"));
    kind(6, "text/plain; charset=utf-8");
}

#[test]
fn a_header_is_made_of_the_inputs() {
    let (port, asked) = service();
    let tools = r#"tool look(id: Text, page: Int, token: Secret) -> Json get "/look"
    headers { "X-Run": "run-{id}", "X-Token": "t {token}", "X-Page": page + 1 }
    "Looks."
  tool send(id: Text, note: Text, first: Text?) -> Json post "/send" headers { "X-Run": "run-{id}", "X-First": first } "Sends."
  tool both(id: Text, token: Secret) -> Json { headers { "X-Run": id } post "/both" body { key: token, id: id } }"#
        .replace("tool both(id: Text, token: Secret) -> Json {", "tool both { input { id: Text, token: Secret } output: Json");
    let src = api(
        port,
        &tools,
        r#"  call look(id: "7", page: 1, token: token) -> a: Json
  call send(id: "8", note: "hi", first: none) -> b: Json
  call both(id: "9", token: token) -> c: Json"#,
    );
    let (out, journal) = play("headers", &src);
    assert!(matches!(&out, Outcome::Done(v) if v == "ok"), "{out:?}");
    let sent = asked.lock().unwrap().clone();
    let has =
        |n: usize, h: &str| assert!(sent[n].1.contains(&format!("{h}\n")), "{h}\n{:?}", sent[n]);
    // What a header is made of goes there, and nowhere else by itself.
    assert_eq!((sent[0].0.as_str(), sent[0].2.as_str()), ("GET /look", ""));
    for h in [
        "x-run: run-7",
        "x-token: t s3cret-9",
        "x-page: 2",
        "x-all: 1",
    ] {
        has(0, h);
    }
    assert_eq!(
        (sent[1].0.as_str(), sent[1].2.as_str()),
        ("POST /send", r#"{"note":"hi"}"#)
    );
    has(1, "x-run: run-8");
    assert!(!sent[1].1.contains("x-first"), "{:?}", sent[1]);
    assert_eq!(sent[2].2, r#"{"key":"s3cret-9","id":"9"}"#);
    has(2, "x-run: 9");
    // The service was given the secret, and the record was not.
    assert!(!journal.contains("s3cret-9"), "{journal}");

    // One that is no line of plain letters fails the call: nothing is sent.
    let n = sent.len();
    for (said, is) in [
        ("a\\nX-Other: b", false),
        ("caf\u{e9}", false),
        ("cafe", true),
    ] {
        let src = api(
            port,
            &tools,
            &format!("  call look(id: \"{said}\", page: 1, token: token) -> a: Json"),
        );
        let (out, _) = play("lines", &src);
        match &out {
            Outcome::Done(_) => assert!(is, "{said}"),
            Outcome::Failed(why) => {
                assert!(
                    !is && why.contains(
                        "its header \"X-Run\" is one line of plain letters, digits and signs"
                    ),
                    "{why}"
                );
                assert!(!why.contains("s3cret"), "{why}");
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(asked.lock().unwrap().len(), n + 1);
}

/// The query of a GraphQL service in a file of its own, in a module.
#[test]
fn a_body_reads_a_file_of_the_program() {
    let (port, asked) = service();
    let d = folder("file");
    std::fs::create_dir_all(d.join("desk")).unwrap();
    std::fs::write(
        d.join("desk/one.graphql"),
        "query One($id: ID!) { issue(id: $id) { title } }",
    )
    .unwrap();
    std::fs::write(
        d.join("desk/desk.leash"),
        format!("import \"one.graphql\" as one_issue\n\nfn wrap(id: Text) -> Json = {{ id: id }}\n\npublic api tracker {{\n  url: \"http://127.0.0.1:{port}\"\n  tool issue(id: Text) -> Json reads post \"/graphql\" body {{ query: one_issue, variables: wrap(id) }} \"One issue.\"\n  tool wrapped(id: Text) -> Json post \"/w\" body wrap(id) \"Wrapped.\"\n}}\n"),
    )
    .unwrap();
    std::fs::write(d.join("main.leash"), "use roles { owner }\nmain() -> Text {\n  call issue(id: \"7\") -> a: Json\n  call wrapped(id: \"8\") -> b: Json\n  return \"ok\"\n}\n").unwrap();
    let p = Program::load(d.join("main.leash").to_str().unwrap())
        .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let out = Engine::live(&p)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    assert!(matches!(&out, Outcome::Done(v) if v == "ok"), "{out:?}");
    let sent = asked.lock().unwrap().clone();
    let body: Value = serde_json::from_str(&sent[0].2).unwrap();
    assert_eq!(
        body,
        json!({"query": "query One($id: ID!) { issue(id: $id) { title } }", "variables": {"id": "7"}})
    );
    assert_eq!(sent[1].2, r#"{"id":"8"}"#);
}

/// `method "{verb}"`: what each call says, of those the program names.
#[test]
fn a_method_comes_with_the_call() {
    let (port, asked) = service();
    let tool = r#"tool ask(verb: Verb, id: Text, note: Text? = none, n: Int as header "X-N" = 1) -> Json method "{verb}" "/notes/{id}" "A note."
  tool clear(verb: Verb, id: Text) -> Json method "{verb}" "/clear/{id}" "Clears it."
  tool made(verb: Loud, id: Text) -> Json method "{verb}" "/made" body { id: id } headers { "X-Verb": verb } "Made.""#;
    let types = "type Verb = \"GET\" | \"POST\" | \"delete\" | \"PURGE\"\ntype Loud = \"PUT\" | \"PATCH\"\n";
    let src = types.to_string()
        + &api(
            port,
            tool,
            r#"  let all: List<Verb> = ["GET", "POST", "delete", "PURGE"]
  for v in all { call ask(verb: v, id: "7", note: "a b") -> a: Json }
  call ask(verb: "PURGE", id: "8") -> b: Json
  call clear(verb: "PURGE", id: "8") -> d: Json
  call made(verb: "PATCH", id: "9") -> c: Json"#,
        );
    let (out, _) = play("method", &src);
    assert!(matches!(&out, Outcome::Done(v) if v == "ok"), "{out:?}");
    let sent = asked.lock().unwrap().clone();
    let of: Vec<_> = (sent.iter())
        .map(|s| (s.0.as_str(), s.2.as_str()))
        .collect();
    assert_eq!(
        of,
        [
            ("GET /notes/7?note=a%20b", ""),
            ("POST /notes/7", r#"{"note":"a b"}"#),
            ("DELETE /notes/7?note=a%20b", ""),
            ("PURGE /notes/7", r#"{"note":"a b"}"#),
            ("PURGE /notes/8", "{}"),
            ("PURGE /clear/8", ""),
            ("PATCH /made", r#"{"id":"9"}"#),
        ]
    );
    assert!(sent[6].1.contains("x-verb: PATCH\n"), "{:?}", sent[6]);

    for (tool, why) in [
        (r#"tool s(verb: Text) -> Json method "{verb}" "/x" "S.""#, "`verb` is one of the methods that the program names, `type Verb = \"GET\" | \"DELETE\"`"),
        (r#"tool s(verb: Kind) -> Json method "{verbs}" "/x" "S.""#, "it has no input `verbs` (did you mean `verb`?)"),
        (r#"tool s(verb: Kind) -> Json method "{verb}{verb}" "/x" "S.""#, "is no method of a request: one word"),
        (r#"tool s(verb: Tunnel) -> Json method "{verb}" "/x" "S.""#, "`verb` may be \"CONNECT\", which is a word between a client and a proxy"),
        (r#"tool s(verb: Verb, b: Json) -> Json method "{verb}" "/x" body b "S.""#, "a `get` has no body (where `verb` is \"GET\")"),
        (r#"tool s(verb: Verb, b: Int) -> Json method "{verb}" "/x" body { b: b } "S.""#, "where `verb` is \"GET\" its request has no body, and this one is written out"),
        (r#"tool s(verb: Head) -> Json method "{verb}" "/x" "S.""#, "a `head` is answered with no body"),
    ] {
        let src = types.to_string() + "type Tunnel = \"GET\" | \"CONNECT\"\ntype Head = \"GET\" | \"HEAD\"\n" + &api(9, tool, "");
        let said = Program::parse(&src).err().unwrap_or_else(|| panic!("accepted: {tool}")).join("\n");
        assert!(said.contains(why), "{tool}\n{said}\nnot: {why}");
    }
}

#[test]
fn a_query_with_braces_of_its_own_is_raw() {
    let src = api(9, "tool s(id: Text) -> Json post \"/x\" body { q: \"query($id: ID!) { issue(id: $id) { title } }\", v: id } \"S.\"", "");
    let said = Program::parse(&src).err().unwrap().join("\n");
    assert!(said.contains("is raw: `r\"...\"`"), "{said}");
}

#[test]
fn what_cannot_be_sent_is_refused() {
    let tool = |rest: &str| format!("tool s(id: Text) -> Json {rest} \"S.\"");
    for (rest, why) in [
        (
            r#"get "/x" body { a: id }"#,
            "a `get` has no body: what it asks for goes in its path",
        ),
        (
            r#"post "/x" body { a: ido }"#,
            "`ido` is read before anything produces it (did you mean `id`?)",
        ),
        (
            r#"post "/x" body { a: 1 }"#,
            "`id` goes nowhere: neither the path nor the body names it",
        ),
        (
            r#"post "/x" body { a: id } as parts"#,
            "`as parts`: each part is an input of the tool",
        ),
        (
            r#"delete "/x" body { a: id } as json"#,
            "leave `as json` out",
        ),
        (
            r#"post "/x" body { a: id } as "text/csv""#,
            "a value is sent as JSON, and that is none",
        ),
        (
            r#"post "/x" body "a {id}" as xml "o""#,
            "a text that is XML already is sent `as \"application/xml\"`",
        ),
        (
            r#"post "/x" body [id] as xml "o""#,
            "puts what has fields into one element of that name, and `body [id]` is a List<Text>",
        ),
        (
            r#"post "/x" body [id] as form"#,
            "`as form` sends fields with names, and `body [id]` is a List<Text>",
        ),
        (
            r#"post "/x" headers { "Authorization": "Bearer {id}" }"#,
            "the engine writes that one: a key is `key: VARIABLE`",
        ),
        (
            r#"post "/x" headers { "Cookie": "a={id}" }"#,
            "the engine writes that one",
        ),
        (
            r#"post "/x" headers { "X-All": id }"#,
            "`t` says that one in every request already",
        ),
        (
            r#"post "/x" headers { "X-A": id, "x-a": id }"#,
            "it is there twice",
        ),
        (
            r#"post "/x" headers { "X A": id }"#,
            "that is no name of a header",
        ),
        (
            r#"post "/x" headers { "X-A": [id] }"#,
            "a header is one line of text, and this is a List<Text>",
        ),
        (
            r#"post "/x" headers { X-A: id }"#,
            "the name of a header is in quotes",
        ),
        (
            r#"post "/x" headers { "X-Org": ORG_ID }"#,
            "it stands beside the `url`, `headers { \"X-Org\": ORG_ID }`",
        ),
        (
            r#"post "/x" header "X-A": id"#,
            "`headers { \"X-Run\": \"run-{id}\" }`",
        ),
        (
            r#"post "/x" headers { "X-A": id } body { a: id }"#,
            "a body stands right after the path of its request",
        ),
    ] {
        refused(&tool(rest), why);
    }
    for (tool, why) in [
        (
            r#"tool s(id: Text as "ident") -> Json post "/x" body { a: id } "S.""#,
            "names a field of the body, and this one is written out: `body { \"ident\": id }`",
        ),
        (
            r#"tool s(f: File) -> Json post "/x" body { a: f } "S.""#,
            "`f` is a file, which no body that is written out holds",
        ),
        (
            r#"tool s(id: Text, b: Text as header "X-A") -> Json post "/x" headers { "x-a": id } "S.""#,
            "one of its inputs is that header already",
        ),
    ] {
        refused(tool, why);
    }
}

/// Words of a call in a text that is XML or JSON.
#[test]
fn a_text_put_in_a_document_as_it_is_is_remarked() {
    let d = folder("remark");
    let said = |body: &str| {
        let src = api(
            9,
            &format!("tool s(id: Text, n: Int) -> Json post \"/x\" body {body} \"S.\""),
            "  call s(id: \"1\", n: 2) -> a: Json",
        );
        let at = d.join("main.leash");
        std::fs::write(&at, src).unwrap();
        let r = leash::analyze::analyze(at.to_str().unwrap());
        (r.diagnostics.iter())
            .filter(|f| f.code == "text-in-a-body")
            .map(|f| f.message.clone())
            .collect::<Vec<_>>()
    };
    let all = said(r#""<a n=\"{n}\">{id}</a>" as "application/xml""#);
    assert_eq!(all.len(), 1, "{all:?}");
    assert!(
        all[0].contains("`{id.escape_html}`") && all[0].contains("as xml \"note\""),
        "{all:?}"
    );
    let all = said(r#""\{ \"id\": {id}, \"n\": {n} \}" as "application/json""#);
    assert!(
        all.len() == 1 && all[0].contains("`{id.to_json}`"),
        "{all:?}"
    );
    assert!(said(r#""<a n=\"{n}\">{id.escape_html}</a>" as "application/xml""#).is_empty());
    assert!(said(r#""{id} {n}""#).is_empty());
    assert!(said(r#"{ id: id, n: n }"#).is_empty());
}

#[test]
fn its_lines_are_laid_out_under_the_tool() {
    let src = "api t {\n  url: \"https://t.example\"\n  tool s(id: Text) -> Json post \"/x\"\n        body {\n     a: id,\n         b: { c: 1 }\n      } as xml \"o\"\n      headers {\n   \"X-I\": id\n    }\n        \"S.\"\n  tool u(id: Text) -> Json get \"/y\" \"U.\"\n}\n";
    let want = "api t {\n  url: \"https://t.example\"\n  tool s(id: Text) -> Json post \"/x\"\n    body {\n      a: id,\n      b: { c: 1 }\n    } as xml \"o\"\n    headers {\n      \"X-I\": id\n    }\n    \"S.\"\n  tool u(id: Text) -> Json get \"/y\" \"U.\"\n}\n";
    assert_eq!(leash::format::format(src).unwrap(), want);
    assert_eq!(leash::format::format(want).unwrap(), want);
}
