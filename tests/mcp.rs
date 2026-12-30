//! The Model Context Protocol, both ways and in both its generations: a
//! workflow that is a tool to assistants (`expose { mcp: yes }`), over HTTP
//! on a real server, and a program's own `tools` called on servers that keep
//! nothing between two requests (2026-07-28), played here by stand-ins that
//! say what they were sent.

mod support_port;

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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

fn scratch(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-mcp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    let _ = std::fs::remove_file(&p);
    let _ = std::fs::remove_dir_all(&p);
    p.to_string_lossy().to_string()
}

const SHOP: &str = r#"
use roles { owner, visitor }

type Quote { item: Text, total: Money }

workflow quote(item: Text, count: Int = 1) -> Quote {
  expose "/quote" as visitor {
    describe: "Prices a number of items"
    open:     yes
    mcp:      yes
    wait:     5s
    origins:  ["https://app.example.com"]
  }
  access { run: [visitor, owner]  decide: [owner] }
  let total = 7.00 EUR * count
  say "Pricing {count} x {item}"
  ask visitor -> ok: Approval { label: "Is this price fine?"  show: total }
  ensure total > 0 EUR
  return Quote { item: item, total: total }
}

workflow shout(word: Text) -> Text {
  expose "/say/loud" as visitor { describe: "Says it loudly"  key: MCP_TEST_KEY  mcp: yes }
  access { run: [visitor, owner]  decide: [owner] }
  ensure word.exists
  if word == "bad" { fail "no such word" }
  return word.upper
}

workflow many(why: Text) -> Int {
  expose "/many" as visitor { key: MCP_TEST_KEY  mcp: yes  wait: 5s }
  access { run: [visitor, owner]  decide: [owner] }
  ask visitor -> n: Int { label: "How many?" }
  ask owner -> sure: Approval { label: "Sure?" }
  ensure n > 0
  return n
}

workflow private(word: Text) -> Text {
  expose "/private" as visitor { open: yes }
  access { decide: [owner] }
  ensure word.exists
  return word
}
"#;

/// A server of Leash, on a port of its own, for as long as the tests run.
fn serve(src: &str, runs: &str) -> String {
    std::env::set_var("MCP_TEST_KEY", "s3cret");
    let port = support_port::free_port();
    let (program, runs) = (accepted(src), scratch(runs));
    std::thread::spawn(move || {
        leash::serve::serve(program, &runs, &format!("127.0.0.1:{port}")).unwrap();
    });
    for _ in 0..200 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    format!("http://127.0.0.1:{port}")
}

fn server() -> String {
    static URL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    URL.get_or_init(|| serve(SHOP, "runs")).clone()
}

fn call(method: &str, url: &str, headers: &[(&str, &str)], body: Option<Value>) -> (u16, String) {
    let mut req = ureq::request(method, url).timeout(Duration::from_secs(30));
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
    (resp.status(), resp.into_string().unwrap_or_default())
}

const KEY: (&str, &str) = ("authorization", "Bearer s3cret");

fn door() -> String {
    format!("{}/mcp", server())
}

/// A request of the versions that begin with a greeting.
fn before(key: bool, method: &str, params: Value) -> Value {
    let headers: &[(&str, &str)] = if key { &[KEY] } else { &[] };
    let body = json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params});
    let (code, text) = call("POST", &door(), headers, Some(body));
    assert_eq!(code, 200, "{text}");
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["id"], 7);
    v
}

const VERSION: &str = "io.modelcontextprotocol/protocolVersion";

/// A request that says itself what a greeting would have.
fn alone(forms: bool, method: &str, mut params: Value) -> (u16, Value) {
    let mut able = json!({});
    if forms {
        able["elicitation"] = json!({});
    }
    params["_meta"] = json!({VERSION: "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "desk", "version": "3"},
        "io.modelcontextprotocol/clientCapabilities": able});
    let name = params["name"].as_str().or(params["uri"].as_str());
    let name = name.unwrap_or("").to_string();
    let mut headers = vec![
        KEY,
        ("mcp-protocol-version", "2026-07-28"),
        ("mcp-method", method),
    ];
    if !name.is_empty() {
        headers.push(("mcp-name", &name));
    }
    let body = json!({"jsonrpc": "2.0", "id": "a", "method": method, "params": params});
    let (code, text) = call("POST", &door(), &headers, Some(body));
    (code, serde_json::from_str(&text).unwrap())
}

fn names(list: &Value) -> Vec<&str> {
    list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect()
}

#[test]
fn the_clause_is_read_and_held_to_the_paths() {
    let with = |a: &str, b: &str| {
        format!(
            "use roles {{ owner }}\nworkflow one(w: Text) -> Text {{ expose {a} access {{ decide: [owner] }} ensure w.exists return w }}\nworkflow two(w: Text) -> Text {{ expose {b} access {{ decide: [owner] }} ensure w.exists return w }}\n"
        )
    };
    let plain = r#""/b" as owner { open: yes }"#;
    accepted(&with(r#""/a" as owner { open: yes mcp: yes }"#, plain));
    refused(
        &with(r#""/a" as owner { open: yes mcp: maybe }"#, plain),
        "`mcp` is `yes` or `no`",
    );
    // The tools' own address is taken only where there are tools.
    let at = r#""/mcp" as owner { open: yes }"#;
    accepted(&with(at, plain));
    refused(
        &with(at, r#""/b" as owner { open: yes mcp: yes }"#),
        "`/mcp` is where the program's tools are called",
    );
    refused(
        &with(
            r#""/a/b" as owner { open: yes mcp: yes }"#,
            r#""/a_b" as owner { open: yes mcp: yes }"#,
        ),
        "as a tool it is `a_b`, and so is \"/a/b\"",
    );
    refused(
        &with(r#""/run/look" as owner { open: yes mcp: yes }"#, plain),
        "`run_look` is a tool beside the program's own",
    );
}

#[test]
fn a_client_that_greets_calls_a_workflow_and_answers_it() {
    let hello = |v: &str| before(true, "initialize", json!({"protocolVersion": v}));
    assert_eq!(
        hello("2025-06-18")["result"]["protocolVersion"],
        "2025-06-18"
    );
    let latest = hello("1999-01-01");
    assert_eq!(latest["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(
        latest["result"]["capabilities"],
        json!({"tools": {}, "prompts": {}, "resources": {}})
    );
    // What wants no answer is taken, and gets none.
    let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    assert_eq!(
        call("POST", &door(), &[KEY], Some(note)),
        (202, String::new())
    );
    assert_eq!(before(true, "ping", json!({}))["result"], json!({}));
    assert_eq!(
        before(true, "completion/complete", json!({}))["error"]["code"],
        -32601
    );

    let list = before(true, "tools/list", json!({}));
    assert_eq!(
        names(&list),
        [
            "quote",
            "say_loud",
            "many",
            "run_look",
            "run_answer",
            "run_cancel"
        ]
    );
    let quote = &list["result"]["tools"][0];
    assert_eq!(quote["description"], "Prices a number of items");
    assert_eq!(quote["inputSchema"]["required"], json!(["item"]));
    assert!(quote["outputSchema"]["properties"]["result"].is_object());
    // Only the later version says how long a list may be kept.
    assert!(list["result"].get("ttlMs").is_none());
    assert!(list["result"].get("resultType").is_none());

    let r = before(
        true,
        "tools/call",
        json!({"name": "quote", "arguments": {"item": "cup", "count": 3}}),
    );
    let run = &r["result"]["structuredContent"];
    assert_eq!(run["state"], "waiting", "{r}");
    assert_eq!(run["asks"][0]["message"], "Is this price fine?");
    assert!(run.get("usage").is_none());
    let text = |r: &Value, n: usize| {
        r["result"]["content"][n]["text"]
            .as_str()
            .unwrap()
            .to_string()
    };
    // The same in the text a model reads, and what to do next.
    assert_eq!(serde_json::from_str::<Value>(&text(&r, 0)).unwrap(), *run);
    assert!(text(&r, 1).contains("`run_answer`"), "{r}");
    let r = before(
        true,
        "tools/call",
        json!({"name": "run_answer", "arguments": {"id": run["id"], "ask": run["asks"][0]["ask"], "n": 0, "answer": "approve"}}),
    );
    let done = &r["result"]["structuredContent"];
    assert_eq!(done["state"], "done", "{r}");
    assert_eq!(
        done["result"],
        json!({"item": "cup", "total": {"money": "21.00", "currency": "EUR"}})
    );
    let again = before(
        true,
        "tools/call",
        json!({"name": "run_look", "arguments": {"id": run["id"]}}),
    );
    assert_eq!(again["result"]["structuredContent"], *done);
}

#[test]
fn what_goes_wrong_is_told_to_the_model() {
    let call = |name: &str, args: Value| {
        before(true, "tools/call", json!({"name": name, "arguments": args}))
    };
    let told = |r: &Value| {
        assert_eq!(r["result"]["isError"], true, "{r}");
        r["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert!(told(&call("quote", json!({"item": "cup", "count": "lots"}))).contains("count"));
    assert!(told(&call("quote", json!({}))).contains("item"));
    let failed = call("say_loud", json!({"word": "bad"}));
    assert!(told(&failed).contains("no such word"));
    assert_eq!(failed["result"]["structuredContent"]["state"], "failed");
    // A tool that is not there is the client's mistake, not the model's.
    let none = call("private", json!({"word": "a"}));
    assert_eq!(none["error"]["code"], -32602, "{none}");
    // Nor is a run of an endpoint that is no tool to be seen from here.
    let (_, begun) = self::call(
        "POST",
        &format!("{}/private?wait=5", server()),
        &[],
        Some(json!({"inputs": {"word": "a"}})),
    );
    let begun: Value = serde_json::from_str(&begun).unwrap();
    assert_eq!(begun["state"], "done");
    for tool in ["run_look", "run_cancel"] {
        assert!(told(&call(tool, json!({"id": begun["id"]}))).contains("no such run"));
    }
    // A run stopped by who called it, and one that has ended already.
    let r = call("quote", json!({"item": "pen"}));
    let id = &r["result"]["structuredContent"]["id"];
    let stopped = call("run_cancel", json!({"id": id, "reason": "too dear"}));
    let run = &stopped["result"]["structuredContent"];
    assert_eq!(run["state"], "cancelled", "{stopped}");
    assert_eq!(run["cancelled"]["reason"], "too dear");
}

#[test]
fn a_key_opens_its_tools_and_no_page_the_others() {
    let url = door();
    // Without a key, the tools that are open; and only those.
    assert_eq!(
        names(&before(false, "tools/list", json!({}))),
        ["quote", "run_look", "run_answer", "run_cancel"]
    );
    let shut = before(
        false,
        "tools/call",
        json!({"name": "say_loud", "arguments": {"word": "a"}}),
    );
    assert_eq!(shut["error"]["code"], -32602, "{shut}");
    let list = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
    // A page is let in by the endpoints that name it.
    let from = |origin: &str| {
        let (code, text) = call("POST", &url, &[KEY, ("origin", origin)], Some(list.clone()));
        (code, serde_json::from_str::<Value>(&text).unwrap())
    };
    assert_eq!(from("https://evil.example").0, 403);
    let (code, tools) = from("https://app.example.com");
    assert_eq!(code, 200);
    assert_eq!(names(&tools).len(), 4, "{tools}");
    for method in ["GET", "DELETE"] {
        assert_eq!(call(method, &url, &[KEY], None).0, 405);
    }
    // Where every tool has a key, nothing is said without one.
    let locked = serve(
        r#"use roles { owner }
workflow a(w: Text) -> Text { expose "/a" as owner { key: MCP_TEST_KEY mcp: yes } access { decide: [owner] } ensure w.exists return w }"#,
        "locked",
    );
    let (code, text) = call("POST", &format!("{locked}/mcp"), &[], Some(list.clone()));
    assert_eq!(code, 401, "{text}");
    assert_eq!(
        call("POST", &format!("{locked}/mcp"), &[KEY], Some(list)).0,
        200
    );
}

#[test]
fn a_request_that_stands_alone_says_the_same_twice() {
    let (code, is) = alone(false, "server/discover", json!({}));
    assert_eq!(
        (code, is["result"]["supportedVersions"].clone()),
        (200, json!(["2026-07-28"]))
    );
    assert_eq!(is["result"]["resultType"], "complete");
    let (_, list) = alone(false, "tools/list", json!({}));
    assert_eq!(names(&list).len(), 6);
    assert!(list["result"]["ttlMs"].is_u64());
    assert_eq!(list["result"]["cacheScope"], "private");
    let (code, no) = alone(false, "initialize", json!({}));
    assert_eq!((code, no["error"]["code"].clone()), (404, json!(-32601)));

    let ask = |version: &str, headers: &[(&str, &str)]| {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
            "name": "say_loud", "arguments": {"word": "a"}, "_meta": {VERSION: version,
            "io.modelcontextprotocol/clientCapabilities": {}}}});
        let mut all = vec![KEY];
        all.extend(headers);
        let (code, text) = call("POST", &door(), &all, Some(body));
        (
            code,
            serde_json::from_str::<Value>(&text).unwrap()["error"].clone(),
        )
    };
    let v = ("mcp-protocol-version", "2026-07-28");
    let m = ("mcp-method", "tools/call");
    for headers in [
        &[][..],
        &[v],
        &[v, m],
        &[v, ("mcp-method", "tools/list")],
        &[v, m, ("mcp-name", "quote")],
        &[
            ("mcp-protocol-version", "2025-06-18"),
            m,
            ("mcp-name", "say_loud"),
        ],
    ] {
        let (code, e) = ask("2026-07-28", headers);
        assert_eq!(
            (code, e["code"].clone()),
            (400, json!(-32020)),
            "{headers:?}: {e}"
        );
    }
    let wrapped = ("mcp-name", "=?base64?c2F5X2xvdWQ=?=");
    assert_eq!(ask("2026-07-28", &[v, m, wrapped]).0, 200);
    let (code, e) = ask("2031-01-01", &[("mcp-protocol-version", "2031-01-01")]);
    assert_eq!((code, e["code"].clone()), (400, json!(-32022)));
    assert_eq!(e["data"]["requested"], "2031-01-01");
    assert_eq!(e["data"]["supported"][0], "2026-07-28");
}

/// What a run asks goes to the user of the client that called, and the call
/// made again with what they said goes on with the same run.
#[test]
fn a_question_goes_to_the_callers_user_as_a_form() {
    let quote = json!({"name": "quote", "arguments": {"item": "cup", "count": 2}});
    // A client that cannot ask is told of the question, and is not asked.
    let (_, plain) = alone(false, "tools/call", quote.clone());
    assert_eq!(plain["result"]["resultType"], "complete", "{plain}");
    assert_eq!(plain["result"]["structuredContent"]["state"], "waiting");

    let begin = || {
        let (code, v) = alone(true, "tools/call", quote.clone());
        assert_eq!(
            (code, v["result"]["resultType"].clone()),
            (200, json!("input_required")),
            "{v}"
        );
        let (name, form) = v["result"]["inputRequests"]
            .as_object()
            .unwrap()
            .iter()
            .next()
            .map(|(k, f)| (k.clone(), f.clone()))
            .unwrap();
        (v["result"]["requestState"].clone(), name, form)
    };
    let again = |state: &Value, said: Value| {
        let mut p = quote.clone();
        p["requestState"] = state.clone();
        p["inputResponses"] = said;
        alone(true, "tools/call", p).1["result"].clone()
    };
    let (state, name, form) = begin();
    assert_eq!(form["method"], "elicitation/create");
    // Whoever says yes has seen to what.
    assert_eq!(
        form["params"]["message"],
        "Is this price fine?\n\n14.00 EUR"
    );
    let schema = &form["params"]["requestedSchema"];
    assert_eq!(
        schema["properties"]["answer"]["enum"],
        json!(["approve", "reject"])
    );
    // An answer to another asking of the question answers nothing.
    let late = again(
        &state,
        json!({"1.9#0": {"action": "accept", "content": {"answer": "approve"}}}),
    );
    assert_eq!(late["resultType"], "input_required", "{late}");
    // One that is not among those offered is asked for again, and says why.
    let odd = again(
        &state,
        json!({name.clone(): {"action": "accept", "content": {"answer": "sure"}}}),
    );
    let message = odd["inputRequests"][&name]["params"]["message"]
        .as_str()
        .unwrap();
    assert!(
        message.starts_with("The last answer was not taken: "),
        "{odd}"
    );
    let done = again(
        &state,
        json!({name.clone(): {"action": "accept", "content": {"answer": "approve"}}}),
    );
    assert_eq!(done["resultType"], "complete");
    assert_eq!(done["structuredContent"]["state"], "done", "{done}");
    assert_eq!(done["structuredContent"]["id"], state);

    // To decline is to say no; to put the form away is to say nothing.
    let (state, name, _) = begin();
    let no = again(&state, json!({name: {"action": "decline"}}));
    assert_eq!(no["structuredContent"]["state"], "failed", "{no}");
    let (state, name, _) = begin();
    let away = again(&state, json!({name: {"action": "cancel"}}));
    assert_eq!(away["structuredContent"]["state"], "waiting", "{away}");
    // Of another tool, or nobody's, it is no run.
    let mut other = json!({"name": "say_loud", "arguments": {"word": "a"}});
    other["requestState"] = state;
    let (_, none) = alone(true, "tools/call", other);
    assert_eq!(none["result"]["isError"], true, "{none}");
}

#[test]
fn a_question_for_another_role_is_not_the_callers() {
    let many = json!({"name": "many", "arguments": {"why": "stock"}});
    let (_, v) = alone(true, "tools/call", many.clone());
    let (name, form) = v["result"]["inputRequests"]
        .as_object()
        .unwrap()
        .iter()
        .next()
        .unwrap();
    let schema = &form["params"]["requestedSchema"];
    assert_eq!(schema["properties"]["value"]["type"], "integer", "{v}");
    let mut again = many;
    again["requestState"] = v["result"]["requestState"].clone();
    again["inputResponses"] = json!({name: {"action": "accept", "content": {"value": 4}}});
    // What the owner is asked next is not shown, and not asked here.
    let (_, v) = alone(true, "tools/call", again);
    assert_eq!(v["result"]["resultType"], "complete", "{v}");
    let run = &v["result"]["structuredContent"];
    assert_eq!(run["state"], "waiting", "{v}");
    assert!(run.get("asks").is_none(), "{v}");
}

#[test]
fn a_call_sent_twice_under_one_key_begins_one_run() {
    let ask = |key: &str| {
        let r = before(
            true,
            "tools/call",
            json!({"name": "say_loud", "arguments": {"word": "hey"}, "_meta": {"idempotencyKey": key}}),
        );
        r["result"]["structuredContent"]["id"].clone()
    };
    assert_eq!(ask("k1"), ask("k1"));
    assert_ne!(ask("k1"), ask("k2"));
    // Several at once, as 2025-03-26 had it.
    let two = json!([{"jsonrpc": "2.0", "id": 1, "method": "ping"},
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
        {"jsonrpc": "2.0", "id": 2, "method": "ping"}]);
    let (code, text) = call("POST", &door(), &[KEY], Some(two));
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!((code, v.as_array().unwrap().len()), (200, 2), "{v}");
}

#[test]
fn a_workflow_is_a_prompt_a_person_fills() {
    // Named and described as the tool it has the model call.
    let list = before(true, "prompts/list", json!({}));
    let all = list["result"]["prompts"].as_array().unwrap();
    let names: Vec<&str> = all.iter().map(|p| p["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["quote", "say_loud", "many"]);
    assert_eq!(all[0]["description"], "Prices a number of items");
    assert_eq!(
        all[0]["arguments"],
        json!([{"name": "item", "description": "Text", "required": true},
               {"name": "count", "description": "Int", "required": false}])
    );
    // Its answer may be kept, as the later version has it, and only there.
    assert!(list["result"].get("ttlMs").is_none(), "{list}");
    let (_, list) = alone(false, "prompts/list", json!({}));
    assert_eq!(list["result"]["cacheScope"], "private");
    // Without the key, those that are open.
    let list = before(false, "prompts/list", json!({}));
    assert_eq!(list["result"]["prompts"].as_array().unwrap().len(), 1);

    // A client gives every value as text: each is read as its type.
    let fill = |given: Value| {
        before(
            true,
            "prompts/get",
            json!({"name": "quote", "arguments": given}),
        )
    };
    let v = fill(json!({"item": "cup \"L\"", "count": "3"}));
    let m = &v["result"]["messages"][0];
    assert_eq!(m["role"], "user");
    let words = m["content"]["text"].as_str().unwrap();
    assert!(words.starts_with("Call the tool `quote` once"), "{words}");
    assert!(
        words.contains(r#"{"item":"cup \"L\"","count":3}"#),
        "{words}"
    );
    assert!(words.contains("do not answer for me"), "{words}");
    // A box left empty was not filled: the default holds.
    let v = fill(json!({"item": "cup", "count": ""}));
    let words = v["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap();
    assert!(words.contains(r#"{"item":"cup"}"#), "{words}");
    // What is wrong is told to the person who filled it, before any model.
    for (given, why) in [
        (json!({}), "`quote` needs `item`: Text"),
        (json!({"item": "cup", "count": "many"}), "`count`: "),
        (
            json!({"item": "cup", "size": "L"}),
            "`quote` takes no `size`",
        ),
        (json!(["cup"]), "`arguments` is an object"),
    ] {
        let v = fill(given);
        assert_eq!(v["error"]["code"], -32602, "{v}");
        let said = v["error"]["message"].as_str().unwrap();
        assert!(said.contains(why), "{said}");
    }
    let v = before(true, "prompts/get", json!({"name": "private"}));
    assert_eq!(v["error"]["code"], -32602, "{v}");
}

#[test]
fn a_run_is_a_resource_whoever_may_look_at_it_reads() {
    let (_, begun) = alone(
        false,
        "tools/call",
        json!({"name": "say_loud", "arguments": {"word": "resource"}}),
    );
    let run = &begun["result"]["structuredContent"];
    assert_eq!(run["result"], "RESOURCE", "{begun}");
    let uri = format!("leash://runs/{}", run["id"].as_str().unwrap());

    let v = before(true, "resources/templates/list", json!({}));
    let one = &v["result"]["resourceTemplates"][0];
    assert_eq!(one["uriTemplate"], "leash://runs/{id}", "{v}");

    // Listed to whoever holds the key of its endpoint, and to nobody else.
    let of = |v: &Value| -> Vec<Value> { v["result"]["resources"].as_array().unwrap().clone() };
    let (_, list) = alone(false, "resources/list", json!({}));
    let mine = of(&list).into_iter().find(|r| r["uri"] == uri.as_str());
    let mine = mine.unwrap_or_else(|| panic!("{list}"));
    let title = mine["title"].as_str().unwrap();
    assert!(
        title.starts_with("say_loud, 20") && title.ends_with(" UTC, done"),
        "{title}"
    );
    assert_eq!(list["result"]["ttlMs"], 0, "a run moves on: {list}");
    // With no key there is only an endpoint that anyone may call: it lists
    // nobody's runs.
    let quoted = before(
        false,
        "tools/call",
        json!({"name": "quote", "arguments": {"item": "cup"}}),
    );
    assert_eq!(
        of(&before(false, "resources/list", json!({}))),
        [] as [Value; 0]
    );
    let theirs = quoted["result"]["structuredContent"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let theirs = format!("leash://runs/{theirs}");
    assert!(!of(&before(true, "resources/list", json!({})))
        .iter()
        .any(|r| r["uri"] == theirs.as_str()));

    // Read, it is what `run_look` would say.
    let (code, v) = alone(false, "resources/read", json!({"uri": uri}));
    assert_eq!(code, 200, "{v}");
    let c = &v["result"]["contents"][0];
    assert_eq!(
        (&c["uri"], &c["mimeType"]),
        (&json!(uri), &json!("application/json"))
    );
    let told: Value = serde_json::from_str(c["text"].as_str().unwrap()).unwrap();
    assert_eq!(&told, run);
    assert!(
        v["result"]["ttlMs"].as_u64().unwrap() > 0,
        "it has ended: {v}"
    );
    // Who holds the id of an open endpoint's run holds the run.
    let v = before(false, "resources/read", json!({"uri": theirs}));
    let told = v["result"]["contents"][0]["text"].as_str().unwrap();
    assert!(told.contains("Is this price fine?"), "{told}");

    // Any other address is of nothing, said as each version says it.
    for bad in [
        uri.replace("e", "f"),
        "leash://runs/".into(),
        "leash://runs/../secret".into(),
        "file:///etc/passwd".into(),
    ] {
        let (_, v) = alone(false, "resources/read", json!({"uri": bad}));
        assert_eq!(v["error"]["code"], -32602, "{bad}: {v}");
        assert_eq!(v["error"]["data"]["uri"], bad.as_str());
        let v = before(true, "resources/read", json!({"uri": bad}));
        assert_eq!(v["error"]["code"], -32002, "{bad}: {v}");
    }
    // Nor is a run of an endpoint whose key is not held.
    let v = before(false, "resources/read", json!({"uri": uri}));
    assert_eq!(v["error"]["code"], -32002, "{v}");
}

#[test]
fn a_long_list_of_runs_comes_in_pages() {
    let src = r#"use roles { owner, visitor }
workflow echo(word: Text) -> Text {
  expose "/echo" as visitor { key: MCP_TEST_KEY  mcp: yes }
  access { run: [visitor, owner]  decide: [owner] }
  ensure word.exists
  return word
}"#;
    let door = format!("{}/mcp", serve(src, "pages"));
    let ask = |method: &str, params: Value| {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let (_, text) = call("POST", &door, &[KEY], Some(body));
        serde_json::from_str::<Value>(&text).unwrap()["result"].clone()
    };
    for i in 0..53 {
        ask(
            "tools/call",
            json!({"name": "echo", "arguments": {"word": i.to_string()}}),
        );
    }
    // One begun at the endpoint itself is not among the assistants'.
    let base = door.trim_end_matches("/mcp");
    let (code, _) = call(
        "POST",
        &format!("{base}/echo"),
        &[KEY],
        Some(json!({"inputs": {"word": "x"}})),
    );
    assert!(code < 300, "{code}");
    let first = ask("resources/list", json!({}));
    let second = ask("resources/list", json!({"cursor": first["nextCursor"]}));
    let uris = |v: &Value| -> Vec<String> {
        let all = v["resources"].as_array().unwrap().iter();
        all.map(|r| r["uri"].as_str().unwrap().to_string())
            .collect()
    };
    let (mut a, b) = (uris(&first), uris(&second));
    assert_eq!((a.len(), b.len()), (50, 3), "{second}");
    assert!(second.get("nextCursor").is_none(), "{second}");
    a.extend(b);
    a.sort();
    a.dedup();
    assert_eq!(a.len(), 53, "each once");
}

// ---- a program's tools, on servers that keep nothing ----

type Heard = Arc<Mutex<Vec<(String, Value)>>>;

/// A tool server that keeps nothing: `play` answers a request, from its
/// headers and its body, with a status and a message.
fn stands_alone(play: impl Fn(&str, &Value) -> (u16, Value) + Send + 'static) -> (String, Heard) {
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/mcp", door.local_addr().unwrap().port());
    let heard: Heard = Arc::default();
    let kept = heard.clone();
    std::thread::spawn(move || {
        for mut stream in door.incoming().flatten() {
            let mut r = BufReader::new(stream.try_clone().unwrap());
            let (mut heads, mut size) = (String::new(), 0);
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) < 3 {
                    break;
                }
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                    size = v.trim().parse().unwrap_or(0);
                }
                heads.push_str(&h);
            }
            let mut body = vec![0; size];
            let _ = r.read_exact(&mut body);
            let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            kept.lock().unwrap().push((heads.clone(), body.clone()));
            let (code, mut v) = play(&heads, &body);
            v["jsonrpc"] = json!("2.0");
            v["id"] = body["id"].clone();
            let text = v.to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
                text.len()
            );
        }
    });
    (url, heard)
}

fn runs(src: &str, journal: &str) -> Outcome {
    Engine::live(&accepted(src))
        .journal(&scratch(journal))
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome
}

fn said(o: Outcome) -> String {
    match o {
        Outcome::Done(v) => v.as_str().unwrap().to_string(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_server_that_keeps_nothing_is_told_all_of_it_each_time() {
    let (url, heard) = stands_alone(|heads, body| {
        let meta = &body["params"]["_meta"];
        assert_eq!(meta[VERSION], "2026-07-28", "{body}");
        match body["method"].as_str().unwrap() {
            "server/discover" => (
                200,
                json!({"result": {"supportedVersions": ["2026-07-28"]}}),
            ),
            "tools/list" => (
                200,
                json!({"result": {"tools": [{"name": "where", "inputSchema": {"type": "object", "properties": {
                    "region": {"type": "string", "x-mcp-header": "Region"}}}}]}}),
            ),
            // The arguments its tools say are in the headers are not there.
            _ if !heads.to_ascii_lowercase().contains("mcp-param-region:") => (
                400,
                json!({"error": {"code": -32020, "message": "Mcp-Param-Region is missing"}}),
            ),
            // It gives back where it was, and asks to be reminded of it.
            _ if body["params"]["requestState"] != "half" => (
                200,
                json!({"result": {"resultType": "input_required", "requestState": "half"}}),
            ),
            _ => (
                200,
                json!({"result": {"resultType": "complete", "content": [{"type": "text", "text": "there"}]}}),
            ),
        }
    });
    let src = format!(
        r#"tools far {{ url: "{url}" use: [where] }}
use roles {{ owner }}
workflow main() -> Text {{
  call where(region: "Orléans") -> a: Text
  call where(region: "Lyon") -> b: Text
  return "{{a}} {{b}}"
}}"#
    );
    assert_eq!(said(runs(&src, "alone.jsonl")), "there there");
    let heard = heard.lock().unwrap();
    let methods: Vec<&str> = heard
        .iter()
        .map(|(_, b)| b["method"].as_str().unwrap())
        .collect();
    // Asked once what it is, and once for its tools; greeted never.
    assert_eq!(
        methods,
        [
            "server/discover",
            "tools/call",
            "tools/list",
            "tools/call",
            "tools/call",
            "tools/call",
            "tools/call"
        ]
    );
    let (heads, body) = &heard[3];
    let heads = heads.to_ascii_lowercase();
    for h in [
        "mcp-protocol-version: 2026-07-28",
        "mcp-method: tools/call",
        "mcp-name: where",
        "mcp-param-region: =?base64?t3jsw6lhbnm=?=",
    ] {
        assert!(heads.contains(h), "{h}\n{heads}");
    }
    assert!(!heads.contains("mcp-session-id"));
    // What was said of the call before is still said, beside it.
    assert!(body["params"]["_meta"]["leash"]["run"].is_string());
    assert!(body["params"]["_meta"]["idempotencyKey"].is_string());
}

#[test]
fn a_server_that_cannot_be_spoken_to_or_asks_a_person_is_a_failure_that_says_so() {
    let program = |url: &str| {
        format!(
            "tools far {{ url: \"{url}\" use: [where] }}\nuse roles {{ owner }}\nworkflow main() -> Text {{ call where() -> a: Text return a }}"
        )
    };
    let failed = |o: Outcome| match o {
        Outcome::Failed(why) => why,
        other => panic!("{other:?}"),
    };
    let (url, _) = stands_alone(|_, _| {
        (
            400,
            json!({"error": {"code": -32022, "message": "Unsupported protocol version",
            "data": {"supported": ["2031-01-01"], "requested": "2026-07-28"}}}),
        )
    });
    let why = failed(runs(&program(&url), "later.jsonl"));
    assert!(
        why.contains("it speaks the Model Context Protocol in 2031-01-01"),
        "{why}"
    );

    let (url, _) = stands_alone(|_, body| match body["method"] == "server/discover" {
        true => (
            200,
            json!({"result": {"supportedVersions": ["2026-07-28"]}}),
        ),
        false => (
            200,
            json!({"result": {"resultType": "input_required", "requestState": "x", "inputRequests": {
            "a": {"method": "elicitation/create", "params": {"message": "Your name?"}}}}}),
        ),
    });
    let why = failed(runs(&program(&url), "asks.jsonl"));
    assert!(
        why.contains("a run has nobody to answer for it: Your name?"),
        "{why}"
    );
}

// ---- what a server gives by its address ----

/// Reads `docs://` and one address of a few files.
fn library(_: &str, body: &Value) -> (u16, Value) {
    let uri = body["params"]["uri"].as_str().unwrap_or("");
    let text = |t: &str| json!({"uri": uri, "mimeType": "text/markdown", "text": t});
    let json_of =
        |v: Value| json!({"uri": uri, "mimeType": "application/json", "text": v.to_string()});
    let contents = match (body["method"].as_str().unwrap(), uri) {
        ("server/discover", _) => {
            return (
                200,
                json!({"result": {"supportedVersions": ["2026-07-28"]}}),
            )
        }
        ("resources/read", "docs://guide%20A") => vec![text("# Guide")],
        ("resources/read", "docs://pages/2/a%3Fb/c.md") => vec![text("deep")],
        ("resources/read", "docs://all") => vec![text("one"), text("two")],
        ("resources/read", "docs://alone") => vec![text("one")],
        ("resources/read", "docs://prices") => {
            vec![json_of(json!([{"item": "cup", "cents": 700, "note": "x"}]))]
        }
        ("resources/read", "docs://logo") => {
            vec![json!({"uri": uri, "mimeType": "image/png", "blob": "iVBORw0KGgo="})]
        }
        ("resources/read", "docs://empty") => vec![],
        _ => {
            return (
                200,
                json!({"error": {"code": -32602, "message": "Resource not found"}}),
            )
        }
    };
    (
        200,
        json!({"result": {"resultType": "complete", "contents": contents}}),
    )
}

fn reads(url: &str, tools: &str, body: &str) -> Program {
    accepted(&format!(
        "type Row {{ item: Text, cents: Int }}\ntools lib {{\n  url: \"{url}\"\n{tools}\n}}\nuse roles {{ owner }}\nworkflow main(name: Text = \"guide A\") -> Text {{\n{body}\n}}"
    ))
}

#[test]
fn a_resource_is_read_by_its_address() {
    let (url, heard) = stands_alone(library);
    let p = reads(
        &url,
        r#"  tool guide(name: Text) -> Text resource "docs://{name}" "Read a page of the manual."
  tool page(n: Int, path: Text) -> Text resource "docs://pages/{n}/{+path}" "Read a file of the site."
  tool both() -> Text resource "docs://all" "Read it all."
  tool each() -> List<Text> resource "docs://all" "Read it all, page by page."
  tool one() -> List<Text> resource "docs://alone" "Read it all, page by page."
  tool prices {
    describe: "Read what things cost."
    input {}
    resource "docs://prices"
    output: List<Row>
  }
  tool logo() -> Image resource "docs://logo" "See the logo.""#,
        r#"  call guide(name: name) -> a: Text
  call page(n: 2, path: "a?b/c.md") -> b: Text
  call both() -> c: Text
  call each() -> d: List<Text>
  call one() -> e: List<Text>
  call prices() -> f: List<Row>
  call logo() -> g: Image
  return "{a}|{b}|{c}|{d.len}{e.len}|{f}|{g}""#,
    );
    let out = Engine::live(&p)
        .journal(&scratch("resources.jsonl"))
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    let said = said(out);
    let mut parts = said.split('|');
    let mut next = || parts.next().unwrap();
    assert_eq!(
        (next(), next(), next(), next()),
        ("# Guide", "deep", "one\n\ntwo", "21")
    );
    // Held to what the program says it answers, like any tool's answer.
    assert_eq!(next(), r#"[{"item":"cup","cents":700}]"#);
    // A file is kept, and named by its path.
    let logo = next().replace('\\', "/");
    assert!(
        logo.contains("out/files/") && logo.ends_with(".png"),
        "{logo}"
    );
    // The address is what the call is about, in the header as in the body.
    let heard = heard.lock().unwrap();
    let (heads, body) = heard
        .iter()
        .find(|(_, b)| b["method"] == "resources/read")
        .unwrap();
    assert_eq!(body["params"]["uri"], "docs://guide%20A");
    assert!(
        heads
            .to_ascii_lowercase()
            .contains("mcp-name: docs://guide%20a"),
        "{heads}"
    );
    assert!(
        body["params"]["_meta"]["leash"]["run"].is_string(),
        "{body}"
    );
    // Nothing else was asked of it: not even which tools it has.
    assert!(!heard.iter().any(|(_, b)| b["method"] == "tools/list"));
}

#[test]
fn an_address_that_is_of_nothing_or_climbs_is_a_failure_that_says_so() {
    let (url, heard) = stands_alone(library);
    let p = reads(
        &url,
        r#"  tool guide(name: Text) -> Text resource "docs://{+name}" "Read a page of the manual.""#,
        "  call guide(name: name) -> a: Text\n  return a",
    );
    let failed = |name: &str| {
        let r = Engine::live(&p)
            .journal(&scratch(&format!("no-{}.jsonl", name.len())))
            .run(None, &json!({"name": name}), &json!({}), "owner")
            .unwrap();
        match r.outcome {
            Outcome::Failed(why) => why,
            other => panic!("{other:?}"),
        }
    };
    let why = failed("nowhere");
    assert!(why.contains("Resource not found (docs://nowhere)"), "{why}");
    let why = failed("empty");
    assert!(why.contains("nothing is at docs://empty"), "{why}");
    // What climbs out of the address is not sent at all.
    let sent = heard.lock().unwrap().len();
    for name in ["a/../../secret", "..", "a/%2e%2E/b", "a\\..\\b"] {
        let why = failed(name);
        assert!(why.contains("climbs out of the path"), "{name}: {why}");
    }
    assert_eq!(heard.lock().unwrap().len(), sent);
}

#[test]
fn a_resource_is_held_to_its_address_when_the_program_is_checked() {
    let with = |tool: &str| {
        format!("tools lib {{\n  url: \"https://x.example/mcp\"\n  {tool}\n}}\nuse roles {{ owner }}\nworkflow main() -> Text {{ return \"a\" }}")
    };
    for (tool, why) in [
        (
            r#"tool a(name: Text) -> Text resource "docs/{name}" "Read.""#,
            "is no address of a resource",
        ),
        (
            r#"tool a(name: Text) -> Text resource "{name}" "Read.""#,
            "is no address of a resource",
        ),
        (
            r#"tool a(name: Text) -> Text resource "docs://{nme}" "Read.""#,
            "its address takes `{nme}`, which is not one of its inputs",
        ),
        (
            r#"tool a(name: Text) -> Text resource "docs://{name" "Read.""#,
            "its address: unclosed `{`",
        ),
        (
            r#"tool a(name: Text, lang: Text) -> Text resource "docs://{name}" "Read.""#,
            "takes `lang`, and its address does not",
        ),
        (
            r#"tool a(all: Money) -> Text resource "docs://{all}" "Read.""#,
            "so it is a Text, an Int, a Number, a Bool or one of a few words",
        ),
        (
            r#"tool a(name: Text) -> Text once resource "docs://{name}" "Read.""#,
            "leave out `once`",
        ),
        (
            r#"tool a(name: Text) -> Text acts resource "docs://{name}" "Read.""#,
            "leave out `acts`",
        ),
        (
            r#"tool "b" as a(name: Text) -> Text resource "docs://{name}" "Read.""#,
            "without `as`",
        ),
        (
            r#"tool a(name: Text) -> Text resource "docs://{name}""#,
            "does not say what it does",
        ),
        (
            r#"tool a() -> Text resource "docs://a" resource "docs://b" "Read.""#,
            "has two `resource`",
        ),
        (
            r#"tool a(id: Int) -> Text get "/a/{id}" "Read.""#,
            "a request (`get \"/path\"`) is for a tool of an `api",
        ),
    ] {
        refused(&with(tool), why);
    }
    refused(
        "api lib {\n  url: \"https://x.example\"\n  tool a(id: Int) -> Text resource \"docs://{id}\" \"Read.\"\n}\nuse roles { owner }\nworkflow main() -> Text { return \"a\" }",
        "a `resource` is an MCP server's",
    );
}

/// The lines of a stream that a caller holds open, as they come.
struct Events(BufReader<Box<dyn Read + Send + Sync>>);

impl Events {
    fn open(url: &str, key: bool) -> Events {
        let mut req = ureq::get(url).timeout(Duration::from_secs(30));
        if key {
            req = req.set(KEY.0, KEY.1);
        }
        let resp = req.call().unwrap();
        assert_eq!(resp.content_type(), "text/event-stream");
        Events(BufReader::new(resp.into_reader()))
    }

    /// The next event: its name, and what it holds.
    fn next(&mut self) -> (String, String) {
        let (mut name, mut data) = (String::new(), String::new());
        loop {
            let mut line = String::new();
            assert!(self.0.read_line(&mut line).unwrap() > 0, "the stream ended");
            match line.trim_end().split_once(": ") {
                Some(("event", v)) => name = v.into(),
                Some(("data", v)) => data = v.into(),
                None if !data.is_empty() => return (name, data),
                _ => {}
            }
        }
    }

    fn answer(&mut self) -> Value {
        let (name, data) = self.next();
        assert_eq!(name, "message");
        serde_json::from_str(&data).unwrap()
    }
}

#[test]
fn a_client_of_the_first_version_is_answered_on_its_stream() {
    let at = format!("{}/mcp/sse", server());
    let mut events = Events::open(&at, true);
    let (name, to) = events.next();
    assert_eq!(name, "endpoint");
    assert!(to.starts_with("/mcp/sse?session="), "{to}");
    let to = format!("{}{to}", server());
    let say = |id: u64, method: &str, params: Value| {
        let body = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let taken = call("POST", &to, &[KEY], Some(body));
        assert_eq!(taken, (202, String::new()));
    };
    say(0, "initialize", json!({"protocolVersion": "2024-11-05"}));
    let hello = events.answer();
    assert_eq!(hello["id"], 0);
    assert_eq!(hello["result"]["protocolVersion"], "2024-11-05");
    let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    assert_eq!(call("POST", &to, &[KEY], Some(note)).0, 202);
    say(1, "tools/list", json!({}));
    assert!(names(&events.answer()).contains(&"say_loud"));
    // A call that is held does not hold up the one after it.
    let slow = json!({"name": "many", "arguments": {"why": "stock"}});
    say(2, "tools/call", slow);
    let quick = json!({"name": "say_loud", "arguments": {"word": "hey"}});
    say(3, "tools/call", quick);
    let first = events.answer();
    let texts = |v: &Value| v["result"]["content"][0]["text"].to_string();
    match first["id"] == 3 {
        true => assert!(texts(&first).contains("HEY"), "{first}"),
        false => assert!(texts(&events.answer()).contains("HEY")),
    }
    // Whoever has no key opens what is open, and no more of it.
    let mut other = Events::open(&at, false);
    let to = format!("{}{}", server(), other.next().1);
    let list = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
    assert_eq!(call("POST", &to, &[], Some(list.clone())).0, 202);
    assert!(!names(&other.answer()).contains(&"say_loud"));
    // Of a conversation that is over, or never was, nothing is taken.
    let gone = format!("{at}?session=nobody");
    let (code, why) = call("POST", &gone, &[KEY], Some(list));
    assert_eq!(code, 404);
    assert!(why.contains("open one with `GET /mcp/sse`"), "{why}");
    assert_eq!(call("DELETE", &at, &[KEY], None).0, 405);
    // The later versions open no stream at the tools' own address.
    assert_eq!(call("GET", &door(), &[KEY], None).0, 405);
}

/// A server that speaks MCP as it was first spoken over HTTP and in no other
/// way. It names `at` as where its messages are sent.
fn on_a_stream(at: &'static str) -> (String, Heard) {
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/sse", door.local_addr().unwrap().port());
    let heard: Heard = Arc::default();
    let kept = heard.clone();
    std::thread::spawn(move || {
        let mut open: Vec<TcpStream> = vec![];
        for mut stream in door.incoming().flatten() {
            let mut r = BufReader::new(stream.try_clone().unwrap());
            let (mut heads, mut size) = (String::new(), 0);
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) < 3 {
                    break;
                }
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                    size = v.trim().parse().unwrap_or(0);
                }
                heads.push_str(&h);
            }
            let mut body = vec![0; size];
            let _ = r.read_exact(&mut body);
            let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            kept.lock().unwrap().push((heads.clone(), body.clone()));
            if heads.starts_with("GET /sse ") {
                let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
                let _ = write!(stream, "{head}event: endpoint\r\ndata: {at}\r\n\r\n");
                open.push(stream);
                continue;
            }
            let of = heads.split("session_id=").nth(1).map(|s| &s[..1]);
            let code = match of {
                Some(_) => "202 Accepted",
                None => "405 Method Not Allowed",
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {code}\r\ncontent-length: 8\r\nconnection: close\r\n\r\nAccepted"
            );
            let result = match body["method"].as_str().unwrap_or("") {
                "initialize" => json!({"protocolVersion": "2024-11-05", "capabilities": {}}),
                "tools/call" => json!({"content": [{"type": "text",
                    "text": format!("{}!", body["params"]["arguments"]["who"].as_str().unwrap())}]}),
                _ => continue,
            };
            if let (Some(_), Some(to)) = (of, open.last_mut()) {
                let note =
                    json!({"jsonrpc": "2.0", "method": "notifications/message", "params": {}});
                let v = json!({"jsonrpc": "2.0", "id": body["id"], "result": result});
                let _ = write!(
                    to,
                    ": ping\r\n\r\nevent: message\r\ndata: {note}\r\n\r\nevent: message\r\ndata: {v}\r\n\r\n"
                );
            }
        }
    });
    (url, heard)
}

fn greets(url: &str) -> String {
    format!(
        r#"tools far {{ url: "{url}"  key: MCP_TEST_KEY  use: [greet] }}
use roles {{ owner }}
workflow main() -> Text {{
  call greet(who: "Ann") -> a: Text
  call greet(who: "Bo") -> b: Text
  return "{{a}} {{b}}"
}}"#
    )
}

#[test]
fn a_server_that_answers_on_a_stream_alone_is_called_there() {
    std::env::set_var("MCP_TEST_KEY", "s3cret");
    let (url, heard) = on_a_stream("/messages/?session_id=1");
    assert_eq!(said(runs(&greets(&url), "stream.jsonl")), "Ann! Bo!");
    let heard = heard.lock().unwrap();
    let lines: Vec<String> = heard
        .iter()
        .map(|(h, b)| {
            assert!(h.contains("Bearer s3cret"), "{h}");
            let at = h.lines().next().unwrap().trim_end_matches(" HTTP/1.1");
            format!("{at} {}", b["method"].as_str().unwrap_or(""))
        })
        .collect();
    // Asked once in each of the later ways; then one stream for both calls.
    let to = "POST /messages/?session_id=1";
    assert_eq!(
        lines,
        [
            "POST /sse server/discover".to_string(),
            "POST /sse initialize".into(),
            "GET /sse ".into(),
            format!("{to} initialize"),
            format!("{to} notifications/initialized"),
            format!("{to} tools/call"),
            format!("{to} tools/call"),
        ]
    );
    drop(heard);
    // And a server of Leash's own, called as if it knew nothing later.
    let src = format!(
        r#"tools far {{ url: "{}/mcp/sse"  key: MCP_TEST_KEY  use: [say_loud] }}
use roles {{ owner }}
workflow main() -> Text {{
  call say_loud(word: "hey") -> a: Json
  return a.to_text
}}"#,
        server()
    );
    let loud = runs(&src, "stream-own.jsonl");
    assert!(format!("{loud:?}").contains("HEY"), "{loud:?}");
}

#[test]
fn a_stream_that_names_another_place_is_not_followed_there() {
    std::env::set_var("MCP_TEST_KEY", "s3cret");
    let (url, heard) = on_a_stream("http://localhost:1/messages/?session_id=1");
    let end = runs(&greets(&url), "stream-away.jsonl");
    assert!(matches!(end, Outcome::Failed(_)), "{end:?}");
    assert!(heard
        .lock()
        .unwrap()
        .iter()
        .all(|(h, _)| h.contains(" /sse ")));
}

// ---- a server's prompts, and lists of what it has ----

/// Gives two prompts, and lists of all it has, two pages of its tools.
fn stage(_: &str, body: &Value) -> (u16, Value) {
    let p = &body["params"];
    let said = |v: Value| (200, json!({"result": v}));
    match (body["method"].as_str().unwrap(), p["name"].as_str()) {
        ("server/discover", _) => said(json!({"supportedVersions": ["2026-07-28"]})),
        ("prompts/get", Some("review")) => said(json!({"resultType": "complete",
        "description": "Reviews a piece of code",
        "messages": [
            {"role": "user", "content": {"type": "text", "text": format!("Review this: {}", p["arguments"])}},
            {"role": "assistant", "content": {"type": "text", "text": "I will."}},
            {"role": "user", "content": {"type": "image", "mimeType": "image/png", "data": "iVBORw0KGgo="}},
        ]})),
        ("tools/list", _) => said(match p["cursor"].as_str() {
            None => {
                json!({"tools": [{"name": "add", "description": "Adds.", "inputSchema": {"type": "object"}}], "nextCursor": "2"})
            }
            _ => json!({"tools": [{"name": "sub", "inputSchema": {"type": "object"}}]}),
        }),
        ("prompts/list", _) => said(
            json!({"prompts": [{"name": "review", "arguments": [{"name": "code", "required": true}]}]}),
        ),
        ("resources/list", _) => said(json!({"resources": [{"uri": "docs://a", "name": "A"}]})),
        ("resources/templates/list", _) => {
            said(json!({"resourceTemplates": [{"uriTemplate": "docs://{x}", "name": "Any"}]}))
        }
        _ => (
            200,
            json!({"error": {"code": -32602, "message": "Unknown prompt: nope"}}),
        ),
    }
}

#[test]
fn a_prompt_and_a_list_are_asked_of_a_server() {
    let (url, heard) = stands_alone(stage);
    let p = accepted(&format!(
        r#"type Tone = "kind" | "strict"
type Said {{ role: Text, text: Text, file: Image? }}
type Whole {{ description: Text, messages: List<Said> }}
type Has {{ name: Text, description: Text? }}
type Place {{ uriTemplate: Text }}
tools code {{
  url: "{url}"
  tool words(code: Text, tone: Tone, most: Int as "max lines", note: Text? = none) -> Text prompt "review" "How a review is asked for."
  tool said(code: Text) -> List<Said> prompt "review" "How a review is asked for."
  tool whole(code: Text) -> Whole prompt "review" "How a review is asked for."
  tool nope() -> Text? prompt "nope" "No such prompt."
  tool offered() -> List<Has> list "tools" "What it can do."
  tool asked() -> Json list "prompts" "How it is asked."
  tool files() -> List<Has> list "resources" "What it holds."
  tool places() -> List<Place> list "templates" "Where it holds it."
}}
use roles {{ owner }}
workflow main() -> Text {{
  call words(code: "x = 1", tone: "kind", most: 3) -> a: Text
  call said(code: "y") -> b: List<Said>
  call whole(code: "z") -> c: Whole
  call offered() -> d: List<Has>
  call asked() -> e: Json
  call files() -> f: List<Has>
  call places() -> g: List<Place>
  let last = b.at(3)
  return "{{a}}|{{b.at(2).role}} {{b.at(2).text}}|{{last.file != none}}|{{c.description}} {{c.messages.len}}|{{d.map(x => x.name).join(" ")}}|{{e}}|{{f.at(1).name}} {{g.at(1).uriTemplate}}"
}}"#
    ));
    let out = Engine::live(&p)
        .journal(&scratch("prompts.jsonl"))
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    let said = said(out);
    let parts: Vec<&str> = said.split('|').collect();
    // An argument is a text, under the name the server has for it, and one
    // that is none is not sent.
    assert!(
        parts[0].starts_with(r#"Review this: {"code":"x = 1","tone":"kind","max lines":"3"}"#)
            && parts[0].contains("\n\nI will.\n\n"),
        "{said}"
    );
    assert_eq!(
        parts[1..],
        [
            "assistant I will.",
            "true",
            "Reviews a piece of code 3",
            "add sub",
            r#"[{"name":"review","arguments":[{"name":"code","required":true}]}]"#,
            "A docs://{x}"
        ]
    );
    let heard = heard.lock().unwrap();
    let get = heard.iter().find(|(_, b)| b["method"] == "prompts/get");
    let (heads, _) = get.unwrap();
    assert!(
        heads.to_ascii_lowercase().contains("mcp-name: review"),
        "{heads}"
    );
}

#[test]
fn what_is_said_of_a_prompt_or_a_list_is_checked() {
    let with = |tool: &str| {
        format!("type Row {{ a: Int }}\ntools lib {{\n  url: \"https://x.example/mcp\"\n  {tool}\n}}\nuse roles {{ owner }}\nworkflow main() -> Text {{ return \"a\" }}")
    };
    for (tool, why) in [
        (
            r#"tool a(row: Row) -> Text prompt "x" "Ask.""#,
            "what a prompt is given is text: `row` is `Row`",
        ),
        (
            r#"tool a() -> Text once prompt "x" "Ask.""#,
            "a `prompt` is only read, and does nothing: leave out `once`",
        ),
        (
            r#"tool a(n: Int) -> Json list "tools" "All.""#,
            "a list is asked for whole, and takes no `n`",
        ),
        (
            r#"tool a() -> Text list "tools" "All.""#,
            "it answers a list: `-> List<T>`",
        ),
        (
            r#"tool a() -> Json list "tool" "All.""#,
            "a server lists its \"tools\", its \"prompts\"",
        ),
        (
            r#"tool "x y" as a() -> Text prompt "x" "Ask.""#,
            "its server knows a prompt by the name that `prompt` says",
        ),
        (
            r#"tool a() -> Text prompt "x" list "tools" "Ask.""#,
            "has a `prompt` already",
        ),
    ] {
        let said = Program::parse(&with(tool)).err().unwrap_or_default();
        assert!(said.join("\n").contains(why), "{tool}: {said:?}");
    }
    // A test says what they answer, as of any tool.
    let p = accepted(
        r#"tools lib {
  url: "https://x.example/mcp"
  tool how(code: Text) -> Text prompt "review" "How a review is asked for."
}
use roles { owner }
main() -> Text {
  call how(code: "x") -> words: Text
  return words
}
test "said" {
  tool how returns "Review it."
  run main() as owner
  expect result == "Review it."
}"#,
    );
    for r in p.test() {
        assert!(r.failures.is_empty(), "{:?}", r.failures);
    }
}

/// Over HTTP: `client:` and `protocol:` say who asks, and in which version.
#[test]
fn a_server_is_told_who_asks_and_in_which_version() {
    let (url, heard) = stands_alone(|_, body| match body["method"].as_str().unwrap() {
        "initialize" => (
            200,
            json!({"result": {"protocolVersion": body["params"]["protocolVersion"], "capabilities": {}}}),
        ),
        "notifications/initialized" => (202, json!({})),
        _ => (
            200,
            json!({"result": {"content": [{"type": "text", "text": "ok"}]}}),
        ),
    });
    let play = |name: &str, version: &str| {
        let src = format!(
            r#"tools far {{ url: "{url}"  use: [hey]  client: {{ name: "acme-desk"  version: "3.1" }}  protocol: "{version}" }}
use roles {{ owner }}
workflow main() -> Text {{ call hey() -> a: Text  return a }}"#
        );
        heard.lock().unwrap().clear();
        assert_eq!(said(runs(&src, name)), "ok");
        std::mem::take(&mut *heard.lock().unwrap())
    };
    let methods = |all: &[(String, Value)]| -> Vec<String> {
        let of = |b: &Value| b["method"].as_str().unwrap().to_string();
        all.iter().map(|(_, b)| of(b)).collect()
    };
    let who = json!({"name": "acme-desk", "version": "3.1"});
    let old = play("told-old.jsonl", "2025-03-26");
    assert_eq!(
        methods(&old),
        ["initialize", "notifications/initialized", "tools/call"]
    );
    assert_eq!(old[0].1["params"]["protocolVersion"], "2025-03-26");
    assert_eq!(old[0].1["params"]["clientInfo"], who);
    assert!(
        old[2].0.contains("mcp-protocol-version: 2025-03-26"),
        "{}",
        old[2].0
    );
    let new = play("told-new.jsonl", "2026-07-28");
    assert_eq!(methods(&new), ["tools/call"]);
    assert_eq!(new[0].1["params"]["_meta"][VERSION], "2026-07-28");
    assert_eq!(
        new[0].1["params"]["_meta"]["io.modelcontextprotocol/clientInfo"],
        who
    );
}
