//! Addresses that a call fills in: where a service is signed in to
//! (`oauth { token: "https://{shop}..." }`), a set at `url: "{at}"`, an agent
//! of Agent2Agent, and the forms that a path may take (RFC 6570).

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, Default)]
struct Asked {
    /// The host it was asked at, and the path.
    host: String,
    path: String,
    heads: String,
    body: String,
}

impl Asked {
    fn head(&self, name: &str) -> Option<&str> {
        let line = |l: &'_ str| l.split_once(':').is_some_and(|(k, _)| k == name);
        let l = self.heads.lines().find(|l| line(l))?;
        l.split_once(':').map(|(_, v)| v.trim())
    }
}

type Seen = Arc<Mutex<Vec<Asked>>>;

/// A place that is asked over HTTP, whatever host it is called by: its port,
/// and what it was asked.
fn place(says: impl Fn(&Asked) -> (u16, Value) + Send + 'static) -> (u16, Seen) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let seen: Seen = Default::default();
    let kept = seen.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut r = BufReader::new(s);
            let mut line = String::new();
            if r.read_line(&mut line).unwrap_or(0) == 0 {
                continue;
            }
            let mut a = Asked {
                path: line.split(' ').nth(1).unwrap_or("").to_string(),
                ..Default::default()
            };
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                    break;
                }
                let (k, v) = h.split_once(':').unwrap();
                a.heads += &format!("{}: {}\n", k.to_lowercase(), v.trim());
            }
            let host = a.head("host").unwrap_or("").to_string();
            a.host = host.split(':').next().unwrap_or("").to_string();
            let long = a.head("content-length").map_or(0, |v| v.parse().unwrap());
            let mut body = vec![0; long];
            r.read_exact(&mut body).unwrap();
            a.body = String::from_utf8(body).unwrap();
            let (status, v) = says(&a);
            kept.lock().unwrap().push(a);
            let v = v.to_string();
            let _ = r.get_mut().write_all(format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{v}", v.len()).as_bytes());
        }
    });
    (port, seen)
}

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

fn runs(src: &str, inputs: Value) -> Outcome {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    Engine::live(&p)
        .without_sleeping()
        .run(None, &inputs, &json!({}), "owner")
        .unwrap()
        .outcome
}

fn said(o: Outcome) -> String {
    match o {
        Outcome::Done(v) => v.as_str().unwrap().to_string(),
        other => panic!("{other:?}"),
    }
}

fn failed(o: Outcome) -> String {
    match o {
        Outcome::Failed(why) => why,
        other => panic!("{other:?}"),
    }
}

/// The names the tests sign in with. (Each test reads its own: none is
/// written over.)
fn names() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        std::env::set_var("FILLED_ID", "desk");
        std::env::set_var("FILLED_SECRET", "s3cret-of-the-desk");
        std::env::set_var("FILLED_KEY", "k3y-of-the-desk");
    });
}

/// The token it was sent, said so that the engine lets it be read.
fn who(a: &Asked) -> String {
    let all = a.head("authorization").unwrap_or("nobody");
    all.replace("Bearer ", "").replace('-', ".")
}

/// Signs in whoever comes, with a token that says where it was given.
fn shops() -> (u16, Seen) {
    place(|a| match a.path.as_str() {
        p if p.ends_with("/token") => (
            200,
            json!({"access_token": format!("of-{}{}", a.host.split('.').next().unwrap(), p.replace('/', "-")), "expires_in": 3600}),
        ),
        p if p.ends_with("/.well-known/openid-configuration") => {
            let base = p.trim_end_matches("/.well-known/openid-configuration");
            let at = format!("http://{}{base}", a.head("host").unwrap());
            (
                200,
                json!({"issuer": at, "token_endpoint": format!("{at}/token")}),
            )
        }
        _ => (
            200,
            json!({"id": format!("{} {} {}", a.host, a.path, who(a)), "body": a.body}),
        ),
    })
}

const SHOP: &str = r#"use roles { owner }
type Order { id: Text  body: Text }
api shop {
  url: "http://{shop}.localhost:PORT/admin"
  oauth { token: "http://{shop}.localhost:PORT/in/token"  client: FILLED_ID  secret: FILLED_SECRET }
  tool order(shop: Text, id: Int) -> Order get "/orders/{id}" "One order."
  tool pay(shop: Text, sum: Int) -> Order post "/pay" "Pays."
}
main(shops: List<Text>) -> Text {
  access { run: [owner] }
  let all = for s in shops {
    call order(shop: s, id: 7) -> a: Order
    yield a.id
  }
  call pay(shop: shops.first ?? "", sum: 3) -> p: Order
  return all.join("\n") + "\n" + p.id + " " + p.body
}
"#;

#[test]
fn each_shop_is_signed_in_to_at_its_own_address() {
    names();
    let (port, seen) = shops();
    let src = SHOP.replace("PORT", &port.to_string());
    let out = said(runs(&src, json!({"shops": ["north", "South", "north"]})));
    assert_eq!(
        out,
        "north.localhost /admin/orders/7 of.north.in.token\n\
         south.localhost /admin/orders/7 of.south.in.token\n\
         north.localhost /admin/orders/7 of.north.in.token\n\
         north.localhost /admin/pay of.north.in.token {\"sum\":3}"
    );
    // One token for each place, however many calls.
    let seen = seen.lock().unwrap();
    let asked: Vec<&str> = (seen.iter().filter(|a| a.path == "/in/token"))
        .map(|a| a.host.as_str())
        .collect();
    assert_eq!(asked, ["north.localhost", "south.localhost"]);
    drop(seen);
    let why = failed(runs(&src, json!({"shops": ["evil.example/x"]})));
    assert!(why.contains("`shop` is a part of the host"), "{why}");
}

/// What only says where one signs in is not sent to the service; what the
/// tool says a place for goes there too.
#[test]
fn a_part_of_the_sign_in_alone_stays_with_it() {
    names();
    let (port, _) = shops();
    let src = |tool: &str, call: &str| {
        format!(
            r#"use roles {{ owner }}
type Order {{ id: Text  body: Text }}
api mail {{
  url: "http://mail.localhost:{port}"
  oauth {{ issuer: "http://in.localhost:{port}/{{realm}}/v2"  client: FILLED_ID  secret: FILLED_SECRET }}
  {tool} "Sends."
}}
main() -> Text {{
  access {{ run: [owner] }}
  call send({call}) -> a: Order
  return "{{a.id}} {{a.body}}"
}}"#
        )
    };
    let one = src(
        "tool send(realm: Text, to: Text) -> Order post \"/send\"",
        "realm: \"acme\", to: \"ana\"",
    );
    assert_eq!(
        said(runs(&one, json!({}))),
        "mail.localhost /send of.in.acme.v2.token {\"to\":\"ana\"}"
    );
    let two = src(
        "tool send(realm: Text, to: Text) -> Order post \"/of/{realm}/send\"",
        "realm: \"acme\", to: \"ana\"",
    );
    assert_eq!(
        said(runs(&two, json!({}))),
        "mail.localhost /of/acme/send of.in.acme.v2.token {\"to\":\"ana\"}"
    );
    let three = src(
        "tool send(realm: Text as \"tenant\", to: Text) -> Order post \"/send\"",
        "realm: \"acme\", to: \"ana\"",
    );
    assert_eq!(
        said(runs(&three, json!({}))),
        "mail.localhost /send of.in.acme.v2.token {\"tenant\":\"acme\",\"to\":\"ana\"}"
    );
}

#[test]
fn where_one_signs_in_is_the_programs_to_say() {
    let api = |oauth: &str, tool: &str| {
        format!(
            r#"use roles {{ owner }}
agent clerk {{ provider: anthropic  model: "claude-haiku-5-5" }}
api shop {{
  url: "https://api.shop.example"
  oauth {{ {oauth}  client: FILLED_ID  secret: FILLED_SECRET }}
  {tool}
}}
main(shop: Text untrusted) -> Text {{
  access {{ run: [owner] }}
  TASK
}}"#
        )
    };
    let good = "token: \"https://{shop}.in.example/token\"";
    let tool = "tool order(shop: Text, id: Int) -> Text get \"/orders/{id}\" \"One order.\"";
    let task = |tools: &str| {
        format!("task look -> t: Text {{ by: clerk  goal: \"Look.\"  tools: [{tools}]  ensure t.len > 0 }}\n  return t")
    };
    refused(
        &api(good, tool).replace("TASK", &task("order")),
        "offers `order`, whose `shop` says where its api is signed in to: the program gives it",
    );
    refused(
        &api(good, tool).replace(
            "TASK",
            "call order(shop: shop, id: 1) -> o: Text\n  return o",
        ),
        "its input `shop` says where its api is signed in to, and is untrusted text",
    );
    let calls = "call order(shop: \"a\", id: 1) -> o: Text\n  return o";
    for (oauth, tool, why) in [
        (
            good,
            "tool order(id: Int) -> Text get \"/orders/{id}\" \"One.\"",
            "`{shop}` is in the address where its api is signed in to, and it has no such input",
        ),
        (
            good,
            "tool order(shop: Money, id: Int) -> Text get \"/orders/{id}\" \"One.\"",
            "`shop` is a part of the address where its api is signed in to: a `Text`",
        ),
        (
            "token: \"https://{shop}.example\"",
            tool,
            "after the last part that is filled in, the host goes on with a domain of yours",
        ),
        (
            "token: \"{shop}\"",
            tool,
            "`token` is an address on `https://`: a secret goes there",
        ),
    ] {
        refused(&api(oauth, tool).replace("TASK", calls), why);
    }
    let person = api("token: \"https://{shop}.in.example/token\"  authorize: \"https://in.example/a\"  account: per person", tool);
    refused(
        &person.replace("TASK", calls),
        "has an `account: per person` and an address with a part that a call fills in",
    );
}

/// A resource of MCP is read at an address of the same forms: what is none is
/// left out, and what is given goes where the form says.
#[test]
fn a_resource_takes_the_forms_of_the_standard() {
    let (port, seen) = place(|a| {
        let body: Value = serde_json::from_str(&a.body).unwrap_or(Value::Null);
        let uri = body["params"]["uri"].clone();
        let r = match body["method"].as_str().unwrap_or("") {
            "server/discover" => json!({"supportedVersions": ["2026-07-28"]}),
            _ => {
                json!({"contents": [{"uri": uri, "text": format!("at {}", uri.as_str().unwrap_or(""))}]})
            }
        };
        (
            200,
            json!({"jsonrpc": "2.0", "id": body["id"], "result": r}),
        )
    });
    let src = format!(
        r#"use roles {{ owner }}
tools library {{
  url: "http://127.0.0.1:{port}/mcp"
  tool page(name: Text, version: Int?, lang: Text?) -> Text resource "docs://{{name}}{{?version,lang}}" "A page."
}}
main() -> Text {{
  access {{ run: [owner] }}
  call page(name: "a guide", version: 3, lang: "fr") -> a: Text
  call page(name: "b", version: none, lang: "en") -> b: Text
  call page(name: "c", version: none, lang: none) -> c: Text
  return [a, b, c].join("|")
}}"#
    );
    let out = said(runs(&src, json!({})));
    assert_eq!(
        out,
        "at docs://a%20guide?version=3&lang=fr|at docs://b?lang=en|at docs://c"
    );
    assert!(seen.lock().unwrap().len() >= 3);
}

/// A server of MCP that keeps nothing between two calls, at any path.
fn library() -> (u16, Seen) {
    place(|a| {
        let body: Value = serde_json::from_str(&a.body).unwrap_or(Value::Null);
        let r = match body["method"].as_str().unwrap_or("") {
            "server/discover" => json!({"supportedVersions": ["2026-07-28"]}),
            _ => {
                let args = &body["params"]["arguments"];
                let text = format!("{}{} {} {args}", a.host, a.path, who(a));
                json!({"content": [{"type": "text", "text": text}]})
            }
        };
        (
            200,
            json!({"jsonrpc": "2.0", "id": body["id"], "result": r}),
        )
    })
}

/// `url: "{at}"`: a server, or a service, whose whole address comes with the
/// call. The key goes to the hosts listed alone.
#[test]
fn the_whole_address_of_a_set_comes_with_the_call() {
    names();
    let (port, seen) = library();
    let src = r#"use roles { owner }
policy { egress allow ["east.lib.localhost", "west.lib.localhost", "evil.example"] }
tools library {
  url: "{at}"
  hosts: ["*.lib.localhost"]
  key: FILLED_KEY
  tool find(at: Url, title: Text) -> Text reads "Finds a book."
}
main(all: List<Url>) -> Text {
  access { run: [owner] }
  let said = for one in all {
    call find(at: one, title: "Emma") -> t: Text
    yield t
  }
  return said.join("|")
}"#;

    let at = |name: &str| format!("http://{name}.lib.localhost:{port}/{name}/mcp");
    let out = said(runs(
        src,
        json!({"all": [at("east"), at("west"), at("east")]}),
    ));
    let line =
        |n: &str| format!("{n}.lib.localhost/{n}/mcp [secret:FILLED_KEY] {{\"title\":\"Emma\"}}");
    let held = out.replace("k3y.of.the.desk", "[secret:FILLED_KEY]");
    assert_eq!(held, [line("east"), line("west"), line("east")].join("|"));
    let asked = seen.lock().unwrap().len();
    let why = failed(runs(src, json!({"all": ["https://evil.example/mcp"]})));
    assert!(
        why.contains("`evil.example` is none of the `hosts` of `library` (*.lib.localhost)"),
        "{why}"
    );
    assert_eq!(seen.lock().unwrap().len(), asked);

    // The same of an api, whose tools say their paths.
    let (port, _) = shops();
    let src = r#"use roles { owner }
type Order { id: Text  body: Text }
policy { egress allow ["one.localhost", "two.localhost", "three.localhost"] }
api partner {
  url: "{at}"
  hosts: ["one.localhost", "two.localhost"]
  tool order(at: Url, id: Int) -> Order get "/orders/{id}" "One order."
}
main(at: Url) -> Text {
  access { run: [owner] }
  call order(at: at, id: 5) -> o: Order
  return o.id
}"#;

    let at = |name: &str| json!({"at": format!("http://{name}.localhost:{port}/v1")});
    assert_eq!(
        said(runs(src, at("two"))),
        "two.localhost /v1/orders/5 nobody"
    );
    let why = failed(runs(src, at("three")));
    assert!(why.contains("none of the `hosts` of `partner`"), "{why}");
}

#[test]
fn a_whole_address_is_held_to_hosts() {
    let set = |head: &str, tool: &str| {
        format!(
            r#"use roles {{ owner }}
agent clerk {{ provider: anthropic  model: "claude-haiku-5-5" }}
{head} {{ {tool} "Finds a book." }}
main(at: Url untrusted) -> Text {{
  access {{ run: [owner] }}
  task look -> t: Text {{ by: clerk  goal: "Look."  tools: [find]  ensure t.len > 0 }}
  return t
}}"#
        )
    };
    let tool = "tool find(at: Url, title: Text) -> Text reads";
    let get = "tool find(at: Url, title: Text) -> Text get \"/find\"";
    for (head, tool, why) in [
        (
            "tools library",
            format!("url: \"{{at}}\"  {tool}"),
            "tools `library`: `url: \"{at}\"` is an address that comes with each call: say at which hosts",
        ),
        (
            "api library",
            format!("url: \"{{at}}\"  {get}"),
            "api `library`: `url: \"{at}\"` is an address that comes with each call: say at which hosts",
        ),
        (
            "tools library",
            format!("url: \"{{at}}\"  hosts: [\"*.b.example\"]  key: FILLED_KEY  {tool}"),
            "whose `at` says to which host the key of its server goes: the program gives it, `tools: [find(at: ...)]`, and no agent, unless `hosts` names each host in full",
        ),
        (
            "tools library",
            "url: \"{at}\"  hosts: [\"a.example\"]  tool find(at: Text, title: Text) -> Text reads".into(),
            "tool `find`: `{at}` is the whole address of its server, so `at` is a `Url`",
        ),
        (
            "tools library",
            format!("url: \"https://a.example\"  hosts: [\"a.example\"]  {}", tool.replace("at: Url, ", "")),
            "`hosts` says where the addresses may be that come with a call",
        ),
        (
            "tools library",
            "url: \"{at}\"  hosts: [\"a.example\"]  use: [find] reads".into(),
            "",
        ),
    ] {
        if !why.is_empty() {
            refused(&set(head, &tool), why);
        }
    }
    let good =
        format!("url: \"{{at}}\"  hosts: [\"a.example\", \"b.example\"]  key: FILLED_KEY  {tool}");
    Program::parse(&set("tools library", &good)).unwrap();
}

/// An agent of another company at an address with a part of the call, or
/// whose whole address comes with it: its card is read there.
#[test]
fn an_agent_is_at_the_address_that_the_call_says() {
    names();
    let (port, seen) = place(|a| {
        let base = format!("http://{}", a.head("host").unwrap());
        if a.path.ends_with("/.well-known/agent-card.json") {
            let of = a.path.trim_end_matches("/.well-known/agent-card.json");
            let at = json!([{"url": format!("{base}{of}/rpc"), "protocolBinding": "JSONRPC", "protocolVersion": "1.0"}]);
            return (
                200,
                json!({"name": "Desk", "description": "d", "version": "1", "skills": [], "capabilities": {},
                    "defaultInputModes": ["text/plain"], "defaultOutputModes": ["text/plain"], "supportedInterfaces": at}),
            );
        }
        let body: Value = serde_json::from_str(&a.body).unwrap_or(Value::Null);
        if body["method"] != "SendMessage" {
            return (404, json!({}));
        }
        let text = format!(
            "{}{} heard {}",
            a.host, a.path, body["params"]["message"]["parts"]
        );
        let m = json!({"messageId": "m1", "role": "ROLE_AGENT", "parts": [{"text": text}]});
        (
            200,
            json!({"jsonrpc": "2.0", "id": body["id"], "result": {"message": m}}),
        )
    });
    let src = |url: &str, tool: &str, call: &str| {
        format!(
            r#"use roles {{ owner }}
policy {{ egress allow ["north.localhost", "south.desks.localhost", "evil.example"] }}
api desk {{
  a2a: yes
  {url}
  key: FILLED_KEY
  {tool} rpc "SendMessage" "Asks a desk."
}}
main(at: TYPE) -> Text {{
  access {{ run: [owner] }}
  call ask({call}, text: "hello") -> a: RemoteTask
  return a.text
}}"#
        )
    };
    let parts = src(
        &format!("url: \"http://{{region}}.localhost:{port}/desks/{{desk}}\""),
        "tool ask(region: Text, desk: Int, text: Text) -> RemoteTask",
        "region: at, desk: 7",
    );
    assert_eq!(
        said(runs(&parts.replace("TYPE", "Text"), json!({"at": "north"}))),
        "north.localhost/desks/7/rpc heard [{\"text\":\"hello\"}]"
    );
    let whole = src(
        "url: \"{at}\"  hosts: [\"*.desks.localhost\"]",
        "tool ask(at: Url, text: Text) -> RemoteTask",
        "at: at",
    )
    .replace("TYPE", "Url");
    let at = format!("http://south.desks.localhost:{port}/d");
    assert_eq!(
        said(runs(&whole, json!({"at": at}))),
        "south.desks.localhost/d/rpc heard [{\"text\":\"hello\"}]"
    );
    let asked = seen.lock().unwrap().len();
    let why = failed(runs(&whole, json!({"at": "https://evil.example/d"})));
    assert!(why.contains("none of the `hosts` of `desk`"), "{why}");
    assert_eq!(seen.lock().unwrap().len(), asked);
}

/// The forms of a path that RFC 6570 has, as OpenAPI, Hydra and MCP write
/// them: what may be left out is left out with its name.
#[test]
fn a_path_takes_the_forms_of_the_standard() {
    let (port, seen) = shops();
    let src = |tool: &str, call: &str| {
        format!(
            r#"use roles {{ owner }}
type Order {{ id: Text  body: Text }}
api shop {{
  url: "http://shop.localhost:{port}/v1"
  tool find({tool} "Finds."
}}
main(none_yet: Text? = none) -> Text {{
  access {{ run: [owner] }}
  call find({call}) -> a: Order
  return "{{a.id}} {{a.body}}"
}}"#
        )
    };
    for (tool, call, path) in [
        (
            "q: Text, page: Int? = none, limit: Int = 20) -> Order get \"/find{?q,page,limit}\"",
            "q: \"tea & milk\"",
            "/v1/find?q=tea%20%26%20milk&limit=20",
        ),
        (
            "q: Text? = none, tags: List<Text>) -> Order get \"/find{?q,tags*}\"",
            "tags: [\"a\", \"b/c\"]",
            "/v1/find?tags=a&tags=b%2Fc",
        ),
        (
            "tags: List<Text>) -> Order get \"/find{?tags}\"",
            "tags: [\"a\", \"b,c\"]",
            "/v1/find?tags=a,b%2Cc",
        ),
        (
            "by: Map<Text, Text>) -> Order get \"/find{?by*}\"",
            "by: { \"color\": \"red\", \"size\": \"s&m\" }",
            "/v1/find?color=red&size=s%26m",
        ),
        (
            "page: Int? = none) -> Order get \"/find{?page}\"",
            "page: none",
            "/v1/find",
        ),
        (
            "folders: List<Text>) -> Order get \"/files{/folders*}\"",
            "folders: [\"2026\", \"a b\"]",
            "/v1/files/2026/a%20b",
        ),
        (
            "folder: Text? = none, name: Text) -> Order get \"/files{/folder}/{name}\"",
            "name: \"x\"",
            "/v1/files/x",
        ),
        (
            "id: Text) -> Order get \"/by/{id:2}/{id}\"",
            "id: \"héron\"",
            "/v1/by/h%C3%A9/h%C3%A9ron",
        ),
        (
            "id: Text, kind: Text) -> Order get \"/doc/{id}{.kind}{;id,kind}\"",
            "id: \"7\", kind: \"pdf\"",
            "/v1/doc/7.pdf;id=7;kind=pdf",
        ),
        (
            "q: Text, more: Text? = none) -> Order get \"/find?lang=en{&q,more}\"",
            "q: \"x\", more: none_yet",
            "/v1/find?lang=en&q=x",
        ),
        (
            "page_size: Int as query \"pageSize\") -> Order get \"/find{?page_size}\"",
            "page_size: 5",
            "/v1/find?pageSize=5",
        ),
    ] {
        let out = said(runs(&src(tool, call), json!({"none_yet": null})));
        assert_eq!(out, format!("shop.localhost {path} nobody "), "{tool}");
    }
    // What does not stand in the path goes where it went before.
    let out = said(runs(
        &src(
            "shop: Text, dry: Bool? = none, sum: Int) -> Order post \"/{shop}/pay{?dry}\"",
            "shop: \"a\", dry: true, sum: 3",
        ),
        json!({}),
    ));
    assert_eq!(out, "shop.localhost /v1/a/pay?dry=true nobody {\"sum\":3}");
    // None of them leaves its place in the address.
    seen.lock().unwrap().clear();
    for (tool, call, why) in [
        (
            "folders: List<Text>) -> Order get \"/files{/folders*}\"",
            "folders: [\"a\", \"..\", \"b\"]",
            "`folders`",
        ),
        (
            "folder: Text) -> Order get \"/files{/folder}\"",
            "folder: \"..\"",
            "`folder`",
        ),
        (
            "id: Text) -> Order get \"/files/{id:2}/x\"",
            "id: \"..x\"",
            "`id`",
        ),
    ] {
        let said = failed(runs(&src(tool, call), json!({})));
        assert!(said.contains(why), "{said}");
    }
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn a_form_that_does_not_fit_is_refused() {
    let api = |tool: &str| {
        format!(
            "use roles {{ owner }}\napi shop {{\n  url: \"https://shop.example\"\n  {tool} \"Finds.\"\n}}\nmain() -> Text {{\n  access {{ run: [owner] }}\n  return \"x\"\n}}\n"
        )
    };
    let f = |takes: &str, path: &str| api(&format!("tool f({takes}) -> Text get \"{path}\""));
    for (takes, path, why) in [
        (
            "a: Text",
            "/x/{a*}",
            "`{a*}` is each item of a list, or of a map, and `a` is neither: `{a}`",
        ),
        (
            "a: Text? = none",
            "/x/{a}",
            "where it may be left out, one of `{/x}`, `{?x}`",
        ),
        (
            "a: Text",
            "/x{?b}",
            "its path takes `{b}`, which is not one of its inputs",
        ),
        (
            "a: Text",
            "/x{#a}",
            "`{#a}` is what stands after a `#`, which no request sends",
        ),
        (
            "a: Text",
            "/x{=a}",
            "`=` is kept for later by the standard (RFC 6570)",
        ),
        (
            "a: Text",
            "/x{?a}/y",
            "`{?a}` ends the path, and \"/y\" comes after it",
        ),
        (
            "a: Text",
            "/x{&a}",
            "`{&a}` goes on with a query, and none has begun: `{?a}`",
        ),
        (
            "a: Text",
            "/x?b=1{?a}",
            "begins the query, which has begun before it: `{&a}`",
        ),
        ("a: Text", "/x{?a", "its path: unclosed `{`"),
        (
            "a: Text as header \"X-A\"",
            "/x{?a}",
            "is in the path, or is the whole body",
        ),
    ] {
        refused(&f(takes, path), why);
    }
    // A number's digits are a text too.
    Program::parse(&f("a: Int", "/x/{a:2}")).unwrap();
}
