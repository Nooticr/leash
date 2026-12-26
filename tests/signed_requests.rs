//! Requests that are signed one by one (`aws { ... }`, `oci { ... }`,
//! `digest { ... }`), of whatever a program asks: an `api`, an MCP server, an
//! agent of another program, the documents it names, an agent's own model. And
//! a model that is signed in to (`oauth`, `basic`), whose token is renewed.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, Default)]
struct Asked {
    method: String,
    path: String,
    heads: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Asked {
    fn head(&self, name: &str) -> &str {
        let one = self.heads.iter().find(|(k, _)| k == name);
        one.map_or("", |(_, v)| v)
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
}

type Seen = Arc<Mutex<Vec<Asked>>>;

/// What a place answers: a status, more header lines, and a body.
type Says = (u16, String, Value);

fn ok(v: Value) -> Says {
    (200, String::new(), v)
}

/// A place that is asked over HTTP: where it is, and what it was asked.
fn place(says: impl Fn(&Asked) -> Says + Send + 'static) -> (String, Seen) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", l.local_addr().unwrap());
    let seen: Seen = Default::default();
    let kept = seen.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut r = BufReader::new(s);
            let mut line = String::new();
            if r.read_line(&mut line).unwrap_or(0) == 0 {
                continue;
            }
            let mut words = line.split(' ');
            let mut a = Asked {
                method: words.next().unwrap_or("").into(),
                path: words.next().unwrap_or("").into(),
                ..Default::default()
            };
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                    break;
                }
                let (k, v) = h.split_once(':').unwrap();
                a.heads.push((k.to_lowercase(), v.trim().into()));
            }
            let mut body = vec![0; a.head("content-length").parse().unwrap_or(0)];
            r.read_exact(&mut body).unwrap();
            a.body = body;
            let (status, more, v) = says(&a);
            kept.lock().unwrap().push(a);
            let v = v.to_string();
            let _ = r.get_mut().write_all(format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n{more}\r\n{v}", v.len()).as_bytes());
        }
    });
    (at, seen)
}

fn load(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn runs(src: &str, inputs: Value) -> Outcome {
    let program = load(src);
    let engine = Engine::live(&program).without_sleeping();
    let run = engine.run(None, &inputs, &json!({}), "owner");
    run.unwrap().outcome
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

/// What the tests sign with. (Set once, before anything reads it.)
fn names() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        for (k, v) in [
            ("SIGNS_ID", "AKIDEXAMPLE"),
            ("SIGNS_SECRET", "a/secret+of-the-desk"),
            ("SIGNS_SESSION", "session/of+the=desk"),
            ("SIGNS_USER", "desk"),
            ("SIGNS_PASSWORD", "pa ssé&1"),
            ("SIGNS_CLIENT", "desk"),
            ("SIGNS_CLIENT_SECRET", "s3cret-of-the-desk"),
        ] {
            std::env::set_var(k, v);
        }
        std::env::remove_var("SIGNS_NO_SESSION");
    });
}

const AWS: &str =
    r#"aws { id: SIGNS_ID  secret: SIGNS_SECRET  region: "eu-west-1"  service: "execute-api" }"#;

/// Whether a request is signed as Amazon's Signature Version 4 says, worked
/// out from what came.
fn is_signed(a: &Asked, region: &str, service: &str) -> Result<(), String> {
    let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let auth = a.head("authorization");
    let auth = auth.strip_prefix("AWS4-HMAC-SHA256 ").ok_or("unsigned")?;
    let said: HashMap<&str, &str> = auth.split(", ").filter_map(|p| p.split_once('=')).collect();
    let date = a.head("x-amz-date");
    let scope = format!("{}/{region}/{service}/aws4_request", &date[..8]);
    if said["Credential"] != format!("AKIDEXAMPLE/{scope}") {
        return Err(format!("another credential: {}", said["Credential"]));
    }
    let names = said["SignedHeaders"];
    let lines: String = names
        .split(';')
        .map(|n| format!("{n}:{}\n", a.head(n)))
        .collect();
    for must in a.heads.iter().map(|(k, _)| k.as_str()) {
        let must_be = must == "host" || must == "content-type" || must.starts_with("x-amz-");
        if must_be && !names.split(';').any(|n| n == must) {
            return Err(format!("`{must}` is not signed"));
        }
    }
    let (path, query) = a.path.split_once('?').unwrap_or((&a.path, ""));
    let mut parts: Vec<&str> = query.split('&').filter(|p| !p.is_empty()).collect();
    parts.sort();
    let sum = hex(&Sha256::digest(&a.body));
    let what = format!(
        "{}\n{}\n{}\n{lines}\n{names}\n{sum}",
        a.method,
        // (No service but S3 reads it as it was sent.)
        path.replace('%', "%25"),
        parts.join("&")
    );
    let text = format!(
        "AWS4-HMAC-SHA256\n{date}\n{scope}\n{}",
        hex(&Sha256::digest(&what))
    );
    let mut key = b"AWS4a/secret+of-the-desk".to_vec();
    for part in scope.split('/').chain([text.as_str()]) {
        let k = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, &key);
        key = ring::hmac::sign(&k, part.as_bytes()).as_ref().to_vec();
    }
    match hex(&key) == said["Signature"] {
        true => Ok(()),
        false => Err(format!("another signature over\n{what}")),
    }
}

fn by_amazon(a: &Asked, region: &str, service: &str, or: impl Fn() -> Value) -> Says {
    match is_signed(a, region, service) {
        Ok(()) => ok(or()),
        Err(why) => (403, String::new(), json!({ "message": why })),
    }
}

/// Lets in who answers its `digest`, and says the number to answer with to who
/// does not.
fn by_digest(a: &Asked, or: impl Fn() -> Value) -> Says {
    let md5 = |s: String| {
        let all = md5::Md5::digest(s.as_bytes());
        all.iter().map(|b| format!("{b:02x}")).collect::<String>()
    };
    let auth = a.head("authorization");
    let said: HashMap<&str, &str> = (auth.strip_prefix("Digest ").unwrap_or(""))
        .split(", ")
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k, v.trim_matches('"')))
        .collect();
    let get = |k: &str| said.get(k).copied().unwrap_or("");
    if get("nonce") != "n1" {
        let line = "WWW-Authenticate: Digest realm=\"r\", qop=\"auth\", nonce=\"n1\"\r\n";
        return (401, line.into(), json!("who?"));
    }
    let all = format!(
        "{}:n1:{}:{}:auth:{}",
        md5("desk:r:pa ssé&1".into()),
        get("nc"),
        get("cnonce"),
        md5(format!("{}:{}", a.method, a.path))
    );
    match get("response") == md5(all) {
        true => ok(or()),
        false => (403, String::new(), json!("wrong")),
    }
}

fn api(at: &str, how: &str, top: &str) -> String {
    format!(
        r#"use roles {{ owner }}
type Item {{ id: Text }}
{top}
api shop {{
  url: "{at}"
  {how}
  headers {{ "X-Amz-Target": "Shop.Do", "X-Team": "desk" }}
  tool look(id: Text, tag: Text) -> Item get "/items/{{id}}{{?tag}}" "One item."
  tool keep(id: Text, note: Text) -> Item post "/items/{{id}}" "Keeps a note."
  tool drop(id: Text) -> Item delete "/items/{{id}}" "Drops one."
}}
workflow main() -> Text {{
  call look(id: "a b/é", tag: "x&y") -> one: Item
  call keep(id: "7", note: "ça va") -> two: Item
  call drop(id: "7") -> three: Item
  return "{{one.id}} {{two.id}} {{three.id}}"
}}
"#
    )
}

#[test]
fn a_request_is_signed_for_amazon() {
    names();
    let (at, seen) = place(|a| {
        by_amazon(
            a,
            "eu-west-1",
            "execute-api",
            || json!({"id": a.method.to_lowercase()}),
        )
    });
    assert_eq!(said(runs(&api(&at, AWS, ""), json!({}))), "get post delete");
    assert_eq!(seen.lock().unwrap()[0].head("x-amz-security-token"), "");
    // With a name, and keys that last an hour.
    let named = AWS
        .replace("aws {", "aws cloud {")
        .replace("region:", "session: SIGNS_SESSION  region:");
    let src = api(&at, "aws: cloud", &named);
    assert_eq!(said(runs(&src, json!({}))), "get post delete");
    let all = seen.lock().unwrap();
    assert_eq!(all[3].head("x-amz-security-token"), "session/of+the=desk");
    // The secret is not what is sent.
    assert!(all.iter().all(|a| !format!("{a:?}").contains("a/secret")));
}

/// A session that is not set is none: keys that last have no other.
#[test]
fn a_session_may_lack_and_a_secret_may_not() {
    names();
    let (at, seen) = place(|a| by_amazon(a, "eu-west-1", "execute-api", || json!({"id": "x"})));
    let how = AWS.replace("region:", "session: SIGNS_NO_SESSION  region:");
    assert_eq!(said(runs(&api(&at, &how, ""), json!({}))), "x x x");
    let p = load(&api(&at, &how, ""));
    let needs: Vec<(String, bool)> = (p.needs().into_iter())
        .map(|n| (n.var, n.required))
        .collect();
    for (name, must) in [("SIGNS_ID", true), ("SIGNS_NO_SESSION", false)] {
        assert!(needs.contains(&(name.into(), must)), "{needs:?}");
    }
    let n = seen.lock().unwrap().len();
    let how = AWS.replace("SIGNS_SECRET", "SIGNS_NOT_SET");
    let why = failed(runs(&api(&at, &how, ""), json!({})));
    assert!(why.contains("SIGNS_NOT_SET"), "{why}");
    assert_eq!(seen.lock().unwrap().len(), n);
}

/// What Oracle's library makes of the same request was held against this by
/// hand (`src/clouds.rs`); here a key of this moment checks what is sent.
#[test]
fn a_request_is_signed_for_oracle() {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use ring::signature::{
        KeyPair as _, RsaKeyPair, UnparsedPublicKey, RSA_PKCS1_2048_8192_SHA256,
    };
    names();
    let made = std::process::Command::new("openssl")
        .args([
            "genpkey",
            "-algorithm",
            "RSA",
            "-pkeyopt",
            "rsa_keygen_bits:2048",
        ])
        .output();
    let Some(made) = made.ok().filter(|o| o.status.success()) else {
        eprintln!("not played: no `openssl` here to make a key");
        return;
    };
    let pem = String::from_utf8(made.stdout).unwrap();
    let der: String = pem.lines().filter(|l| !l.starts_with("--")).collect();
    let pair = RsaKeyPair::from_pkcs8(&STANDARD.decode(der).unwrap()).unwrap();
    let public = pair.public_key().as_ref().to_vec();
    std::env::set_var("SIGNS_ORACLE_KEY", &pem);
    let (at, seen) = place(move |a| {
        let auth = a.head("authorization");
        let auth = auth.strip_prefix("Signature ").unwrap_or("");
        let said: HashMap<&str, &str> = (auth.split("\","))
            .filter_map(|p| p.split_once("=\""))
            .map(|(k, v)| (k, v.trim_end_matches('"')))
            .collect();
        let target = format!("{} {}", a.method.to_lowercase(), a.path);
        let lines: Vec<String> = (said["headers"].split(' '))
            .map(|n| match n {
                "(request-target)" => format!("{n}: {target}"),
                n => format!("{n}: {}", a.head(n)),
            })
            .collect();
        let sig = STANDARD.decode(said["signature"]).unwrap();
        let by = UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, &public);
        by.verify(lines.join("\n").as_bytes(), &sig).unwrap();
        assert_eq!(said["keyId"], "ocid1.tenancy.a/ocid1.user.b/20:3b");
        if a.method == "POST" {
            let sum = STANDARD.encode(Sha256::digest(&a.body));
            assert_eq!(a.head("x-content-sha256"), sum);
            assert!(said["headers"].contains("content-length content-type x-content-sha256"));
        }
        ok(json!({"id": a.method.to_lowercase()}))
    });
    let how = r#"oci { tenancy: "ocid1.tenancy.a"  user: "ocid1.user.b"  fingerprint: "20:3b"  key: SIGNS_ORACLE_KEY }"#;
    assert_eq!(said(runs(&api(&at, how, ""), json!({}))), "get post delete");
    assert_eq!(seen.lock().unwrap().len(), 3);
    // A key of another kind is none that signs there.
    std::env::set_var(
        "SIGNS_OTHER_KEY",
        std::fs::read_to_string("tests/fixtures/tls/key.pem").unwrap(),
    );
    let how = how.replace("SIGNS_ORACLE_KEY", "SIGNS_OTHER_KEY");
    let why = failed(runs(&api(&at, &how, ""), json!({})));
    assert!(why.contains("RSA"), "{why}");
}

/// An MCP server asked by requests that are each signed.
fn library(lets: impl Fn(&Asked, &dyn Fn() -> Value) -> Says + Send + 'static) -> (String, Seen) {
    place(move |a| {
        let v = a.json();
        let result = match v["method"].as_str() {
            Some("initialize") => {
                json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                    "serverInfo": {"name": "library", "version": "1"}})
            }
            Some("tools/list") => {
                json!({"tools": [{"name": "page", "description": "A page.",
                    "inputSchema": {"type": "object", "properties": {"n": {"type": "integer"}}, "required": ["n"]}}]})
            }
            Some("tools/call") => {
                json!({"content": [{"type": "text", "text": format!("page {}", v["params"]["arguments"]["n"])}]})
            }
            _ => json!({}),
        };
        lets(
            a,
            &|| json!({"jsonrpc": "2.0", "id": v["id"], "result": result}),
        )
    })
}

#[test]
fn a_server_of_tools_is_asked_with_signed_requests() {
    names();
    let src = |at: &str, how: &str| {
        format!(
            r#"use roles {{ owner }}
tools books {{ url: "{at}/mcp"  {how}  use: [page]  reads: [page] }}
workflow main() -> Text {{
  let all = for n in range(1, 3) {{ call page(n: n) -> p: Text  yield "{{p}}" }}
  return all.join(", ")
}}
"#
        )
    };
    let (at, seen) = library(|a, or| by_digest(a, or));
    let digest = "digest { user: SIGNS_USER  password: SIGNS_PASSWORD }";
    let got = said(runs(&src(&at, digest), json!({})));
    assert_eq!(got, "page 1, page 2, page 3");
    // Turned away once: the number it was given is answered from then on.
    let all = seen.lock().unwrap().clone();
    let bare = all.iter().filter(|a| a.head("authorization").is_empty());
    assert_eq!(bare.count(), 1, "{all:#?}");

    let (at, _) = library(|a, or| by_amazon(a, "eu-west-1", "execute-api", or));
    let got = said(runs(&src(&at, AWS), json!({})));
    assert_eq!(got, "page 1, page 2, page 3");
}

/// An agent of another program (Agent2Agent), whose card and calls are both
/// asked for with a request that is let in by itself.
#[test]
fn an_agent_of_another_program_is_asked_with_signed_requests() {
    names();
    let play = |a: &Asked| match a.method.as_str() {
        "GET" => json!({"name": "clerk", "description": "Answers.", "version": "1",
            "capabilities": {}, "defaultInputModes": ["text/plain"], "defaultOutputModes": ["text/plain"],
            "skills": [], "supportedInterfaces": [{"url": "/rpc", "protocolBinding": "JSONRPC", "protocolVersion": "1.0"}]}),
        _ => {
            let v = a.json();
            let text = v["params"]["message"]["parts"][0]["text"].clone();
            let one = json!({"id": "t1", "contextId": "c1", "status": {"state": "TASK_STATE_COMPLETED"},
                "artifacts": [{"artifactId": "a", "parts": [{"text": format!("heard {}", text.as_str().unwrap_or("").len())}]}]});
            json!({"jsonrpc": "2.0", "id": v["id"], "result": {"task": one}})
        }
    };
    let (by_number, seen) = place(move |a| by_digest(a, || play(a)));
    let (by_key, _) = place(move |a| by_amazon(a, "eu-west-1", "execute-api", || play(a)));
    let digest = "digest { user: SIGNS_USER  password: SIGNS_PASSWORD }";
    for (at, how) in [(&by_number, digest), (&by_key, AWS)] {
        // As an `api` of the program, and as an agent that does a task.
        let src = format!(
            r#"use roles {{ owner }}
api clerk {{
  url: "{at}"
  a2a: yes
  {how}
  tool ask(text: Text) -> RemoteTask rpc "SendMessage" "Asks it."
}}
workflow main() -> Text {{
  call ask(text: "four") -> t: RemoteTask
  return t.text
}}
"#
        );
        assert_eq!(said(runs(&src, json!({}))), "heard 4", "{how}");
        let src = format!(
            r#"use roles {{ owner }}
agent clerk {{ provider: remote  url: "{at}"  {how} }}
workflow main() -> Text {{
  agent: clerk
  task say -> answer: Text {{ goal: "Say it"  ensure !answer.is_blank }}
  return answer
}}
"#
        );
        let got = said(runs(&src, json!({})));
        assert!(got.starts_with("heard "), "{got}");
    }
    assert!(seen.lock().unwrap().len() >= 4);
}

/// Answers as Anthropic's Messages does, or as Chat Completions.
fn model(a: &Asked, word: &str) -> Value {
    let v = a.json();
    let asked = format!("{}{}", v["tools"], v["output_config"]);
    let name = if asked.contains("\"second\"") {
        "second"
    } else {
        "answer"
    };
    let given = json!({ name: word });
    if a.path.ends_with("/messages") {
        return match v["tools"].is_null() || v["output_config"].is_object() {
            true => {
                json!({"content": [{"type": "text", "text": given.to_string()}],
                "stop_reason": "end_turn", "usage": {"input_tokens": 9, "output_tokens": 4}})
            }
            false => {
                json!({"content": [{"type": "tool_use", "id": "c1", "name": "submit", "input": given}],
                "stop_reason": "tool_use", "usage": {"input_tokens": 9, "output_tokens": 4}})
            }
        };
    }
    let call = json!({"id": "c1", "type": "function", "function": {"name": "submit", "arguments": given.to_string()}});
    json!({"choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [call]}, "finish_reason": "tool_calls"}],
        "usage": {"prompt_tokens": 9, "completion_tokens": 4}})
}

fn writer(provider: &str, at: &str, how: &str, top: &str) -> String {
    format!(
        r#"use roles {{ owner }}
{top}
agent writer {{ provider: {provider}  model: "m"  url: "{at}"  {how} }}
workflow main() -> Text {{
  agent: writer
  task word -> answer: Text {{ goal: "Say a word"  ensure !answer.is_blank }}
  task more -> second: Text {{ goal: "Say another"  ensure !second.is_blank }}
  return "{{answer}} {{second}}"
}}
"#
    )
}

#[test]
fn a_model_is_asked_with_signed_requests() {
    names();
    for provider in ["anthropic", "openai"] {
        let at_amazon =
            |a: &Asked| by_amazon(a, "us-east-1", "bedrock-mantle", || model(a, "well"));
        let (at, seen) = place(at_amazon);
        let how = r#"aws { id: SIGNS_ID  secret: SIGNS_SECRET  region: "us-east-1"  service: "bedrock-mantle" }"#;
        let got = said(runs(&writer(provider, &at, how, ""), json!({})));
        assert_eq!(got, "well well", "{provider}");
        // Nothing is asked with a key beside.
        let all = seen.lock().unwrap();
        assert!(all.iter().all(|a| a.head("x-api-key").is_empty()));
    }
}

/// Signed in to with a token that runs out before it said: it is given back,
/// and the model is asked with another.
#[test]
fn a_model_is_signed_in_to_and_a_token_is_renewed() {
    names();
    for provider in ["anthropic", "openai"] {
        let given = Arc::new(Mutex::new(0));
        let count = given.clone();
        let (at, seen) = place(move |a| {
            if a.path == "/token" {
                let mut n = count.lock().unwrap();
                *n += 1;
                return ok(
                    json!({"access_token": format!("t-{n}-of-the-desk"), "expires_in": 3600}),
                );
            }
            match a.head("authorization") {
                "Bearer t-2-of-the-desk" => ok(model(a, "well")),
                _ => (
                    401,
                    String::new(),
                    json!({"error": {"message": "no longer"}}),
                ),
            }
        });
        let how = format!(
            r#"oauth {{ token: "{at}/token"  client: SIGNS_CLIENT  secret: SIGNS_CLIENT_SECRET }}"#
        );
        let got = said(runs(&writer(provider, &at, &how, ""), json!({})));
        assert_eq!(got, "well well", "{provider}");
        assert_eq!(*given.lock().unwrap(), 2, "{provider}");
        let all = seen.lock().unwrap();
        assert!(all.iter().all(|a| a.head("x-api-key").is_empty()));
    }
}

/// What is kept in a private bucket is fetched with the same signature.
#[test]
fn a_document_is_fetched_with_a_signed_request() {
    let (at, seen) = place(|a| {
        by_amazon(a, "eu-west-1", "s3", || {
            assert_eq!(a.head("x-amz-content-sha256").len(), 64);
            json!({"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]})
        })
    });
    let host = at.trim_start_matches("http://").split(':').next().unwrap();
    let dir = std::env::temp_dir().join(format!("leash-signed-fetch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let main = format!(
        r#"use roles {{ owner }}
aws store {{ id: SIGNS_ID  secret: SIGNS_SECRET  region: "eu-west-1"  service: "s3"  documents: ["{host}"] }}
type Item from "{at}/shapes/item.json"
workflow main(i: Item) -> Text {{ return i.id }}
"#
    );
    std::fs::write(dir.join("main.leash"), main).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .arg("fetch")
        .arg(&dir)
        .env("SIGNS_ID", "AKIDEXAMPLE")
        .env("SIGNS_SECRET", "a/secret+of-the-desk")
        .output()
        .unwrap();
    let words = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(out.status.success(), "{words}");
    assert_eq!(seen.lock().unwrap().len(), 1);
    let p = Program::load(dir.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    assert!(p.file.type_decl("Item").is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A variant is let in as its base is, until it says how itself.
#[test]
fn a_variant_is_let_in_as_its_base() {
    let src = |own: &str| {
        format!(
            r#"use roles {{ owner }}
agent base {{ provider: openai  model: "m"  url: "https://models.example/v1"  oauth {{ token: "https://in.example/token"  client: BASE_ID  secret: BASE_SECRET }} }}
agent small from base {{ model: "s"  {own} }}
workflow main() -> Text {{
  agent: small
  return task "Say a word"
}}
"#
        )
    };
    let names = |own: &str| -> Vec<String> {
        let p = load(&src(own));
        let own = p.needs().into_iter().filter(|n| n.what.contains("small"));
        own.map(|n| n.var).collect()
    };
    assert_eq!(names(""), ["BASE_ID", "BASE_SECRET"]);
    assert_eq!(names("key: SMALL_KEY"), ["SMALL_KEY"]);
    assert_eq!(
        names("basic { user: SMALL_USER  password: SMALL_PASSWORD }"),
        ["SMALL_USER", "SMALL_PASSWORD"]
    );
}

#[test]
fn what_cannot_be_signed_is_refused_before_a_run() {
    let at = "https://shop.example";
    let api = |how: &str| api(at, how, "");
    refused(&api("aws { id: A_ID }"), "`secret`");
    refused(&api(r#"aws { id: A_ID  secret: "abc" }"#), "secret");
    refused(
        &api("aws { id: A_ID  secret: A_SECRET  secrets: B }"),
        "`aws` holds `id`, `secret`",
    );
    refused(
        &api("aws { id: A_ID  secret: A_SECRET }"),
        "say `region` and `service`",
    );
    refused(
        &api(&format!("{AWS}  key: SHOP_KEY")),
        "`shop` has both `aws` and `key`",
    );
    refused(
        &api(&AWS.replace("SIGNS_SECRET", "per run")),
        "does not come with a run",
    );
    refused(
        &api("oci { tenancy: A_TENANCY  user: A_USER  key: A_KEY }"),
        "`fingerprint`",
    );
    // A host of Amazon's own says which it is.
    let own = "aws { id: A_ID  secret: A_SECRET }";
    for host in [
        "https://a1b2.execute-api.eu-west-1.amazonaws.com",
        "https://things.s3.eu-west-1.amazonaws.com",
    ] {
        load(&api(own).replace(at, host));
    }
    let agent = |provider: &str, more: &str| {
        writer(provider, at, more, "").replace(
            "model: \"m\"",
            if provider == "remote" {
                ""
            } else {
                "model: \"m\""
            },
        )
    };
    refused(&agent("openai", own), "agent `writer`: its host is none");
    refused(
        &agent("openai", &format!("{AWS}  key: SHOP_KEY")),
        "agent `writer` has both `key` and `aws`",
    );
    refused(
        &agent(
            "openai",
            &format!("{AWS}  basic {{ user: A_USER  password: A_PASSWORD }}"),
        ),
        "sign",
    );
    refused(
        &agent("anthropic", AWS).replace(&format!("url: \"{at}\""), ""),
        "agent `writer` has `aws` and no `url`",
    );
    refused(
        &agent("openai", "basic { user: per run  password: per run }"),
        "per run",
    );
    refused(
        &agent("remote", "oauth { account: per person  authorize: \"https://in.example/a\"  token: \"https://in.example/t\"  client: A_ID }"),
        "in the program's name",
    );
}
