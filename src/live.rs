//! The live host: real models, real tools, real handlers, all reached by HTTP.
//! An agent is whatever its declaration says. Three ways in cover the field:
//! `anthropic`, `openai` (any endpoint that speaks that protocol) and `http`
//! (any agent behind a URL that answers one turn at a time).

mod a2a;
pub mod accounts;
pub(crate) mod hosted;
pub(crate) mod oracle;
mod responses;
mod rpc;

use crate::ast::{AgentDecl, ApiTool, Endpoint, File, KeyVar, Login, OAuth, Place, Repeats, Type};
use crate::failure::unsent;
use crate::host::{
    open_spec, Call, EarlierCall, Host, Msg, ToolCall, ToolResult, ToolSpec, Turn, TurnRequest,
};
use crate::quiet::{attended, watched, Quiet, Racing, LOST};
use crate::wire::Wire;
use crate::work::Handing;
use responses::Wait;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

#[derive(Clone)]
pub struct LiveHost {
    tools: HashMap<String, Endpoint>,
    handlers: Vec<Endpoint>,
    specs: HashMap<String, Vec<ToolSpec>>,
    /// The sets whose server was asked for its list just now and did not
    /// give it, and why: it is asked again at the next task.
    unlisted: HashMap<String, String>,
    /// What was paid for the call being made, until the engine asks (`paid`).
    payment: std::cell::RefCell<Option<Value>>,
    /// How often the last call was sent, if more than once.
    sent_again: std::cell::RefCell<Option<Value>>,
    /// How long the last turn waited for its place, in milliseconds.
    waited: i64,
    /// The scopes that the last refusal said were lacking.
    lacks: std::cell::RefCell<Vec<String>>,
    /// Who said yes to the call about to be made (`agreed`), what the call
    /// just made signed for (`signed_for`), and the proof of each call that
    /// is signed for, by its key, with the checkout it is of: a call sent
    /// again is the same call to the last byte.
    yes: Value,
    signed: Option<Value>,
    proofs: HashMap<String, (String, Value, Value)>,
    /// The keys a shop signs with, by the address of its profile, and when
    /// they were read.
    shop_keys: HashMap<String, (std::time::Instant, Vec<Value>)>,
    /// What each MCP server that is greeted answered to it, by set, as the
    /// headers every later request carries: the session, and the version.
    sessions: HashMap<String, Vec<(&'static str, String)>>,
    /// The conversations with servers that speak MCP as it was first spoken
    /// over HTTP, by set: each has its own stream, which no fork shares.
    talks: HashMap<String, std::sync::Arc<crate::mcp_sse::Talk>>,
    /// What a tool asks to be repeated in the headers of its calls, by set
    /// and tool: read when a server says that it misses them.
    repeats: HashMap<(String, String), crate::mcp::Repeated>,
    /// The tenant the calls are for, and its folder (`act_for`): where a set
    /// that takes a key per tenant finds it.
    tenant: String,
    tenant_folder: Option<std::path::PathBuf>,
    /// The call it makes now is given a secret of the run.
    opened: bool,
    /// Whose account the call being made acts on (`on_account`), and whose
    /// each open session of a tool server was begun for.
    acting: Option<crate::host::Acting>,
    session_of: HashMap<String, String>,
    /// The address that each session is at, of a set whose address differs
    /// from call to call (`placed`).
    stands_at: HashMap<String, String>,
    /// The sets whose tools were held to `tools.lock` on somebody's account.
    held_to: std::collections::HashSet<String>,
    /// Who asks such a server for its tools, outside of a run, and where
    /// their account is kept.
    person: Option<(String, std::path::PathBuf)>,
    http: ureq::Agent,
    /// What the program says of its connections to some hosts (`tls`).
    certs: crate::tls::Certs,
    /// For what no proxy is asked for: this machine's own addresses, and the
    /// hosts that `NO_PROXY` names.
    local: ureq::Agent,
    next_id: u64,
    /// What the last judge's turn took.
    judged: (u64, u64),
    /// Why the last judge did not answer.
    unanswered: Option<String>,
    /// The program: shared with every fork, never copied.
    file: std::sync::Arc<File>,
    /// The servers of the agents whose model runs on this machine.
    servers: std::sync::Arc<crate::serve_local::Servers>,
    /// For each model server, how far it goes in holding a reply to a
    /// shape: found out once, by asking, and shared by every fork.
    shapes: std::sync::Arc<std::sync::Mutex<HashMap<String, u8>>>,
    /// The MCP servers started on this machine (`command:`), by set: one
    /// for the run and its forks.
    stdio: crate::mcp_stdio::Servers,
    /// For each endpoint a `remote` agent hands its tasks to, the card it
    /// answered: read once, and shared by every fork.
    cards: std::sync::Arc<std::sync::Mutex<HashMap<String, Value>>>,
    /// Where the pieces of an answer go as they come, when they are asked for.
    stream: Option<crate::host::Sink>,
    /// In a test: time is said, not spent. The engine's own waits between
    /// tries of a busy service return at once.
    quick: bool,
    /// In a test: a first call is streamed to any server, not to Anthropic's
    /// own address alone.
    stream_ahead: bool,
    /// The program has an `on fail quota`: a service that asks for a long
    /// wait (`Retry-After` past the engine's own limit) is not waited for
    /// here, the failure is the program's to handle.
    hold_waits: bool,
    /// The processes this run started (`start_process`), shared by every
    /// fork, and stopped when the last of them is let go: when the run ends.
    procs: std::sync::Arc<crate::process::Processes>,
    /// The containers of this run's programs, shared in the same way.
    boxes: std::sync::Arc<crate::contained::Boxes>,
    /// Of the next call to one of them.
    boxed: crate::contained::Of,
    /// The run, step and agent the next tool call is for (`called_from`),
    /// sent with an MCP call as `_meta.leash`.
    from: Value,
}

/// The longest the engine itself waits between two tries of a busy service.
const OWN_WAIT_SECS: u64 = 20;

/// The one address an answer holds, as a text or as a JSON text.
fn address_in(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes.get(..bytes.len().min(8192))?)
        .ok()?
        .trim();
    let text = serde_json::from_str::<String>(text).unwrap_or_else(|_| text.to_string());
    let web = text.starts_with("https://") || text.starts_with("http://");
    (web && !text.contains(char::is_whitespace)).then_some(text)
}

/// The most an `api` tool may answer as one file.
const MOST_FILE_ANSWER: u64 = 512 * 1024 * 1024;

pub(crate) struct Reply {
    ctype: String,
    pub(crate) body: String,
    session: Option<String>,
}

/// An answer whole, for a tool `-> HttpReply`: its status, what it says,
/// what kind of thing that is and its headers. A key that a service sends
/// back is masked. One that is no text (a picture, a PDF) is kept under
/// `out/files/`: its `file` is the path, and its `body` is empty.
fn whole_reply(
    r: ureq::Response,
    tool: &str,
    root: Option<&std::path::Path>,
) -> Result<Value, String> {
    use std::io::Read;
    let head = Head::of(&r);
    let kind = r.header("content-type").unwrap_or("").to_string();
    let mut bytes = vec![];
    r.into_reader()
        .take(MOST_FILE_ANSWER + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if no_text(&bytes, &kind) {
        if bytes.len() as u64 > MOST_FILE_ANSWER {
            return Err("answered a file of more than 512 MB".into());
        }
        let path = crate::seen::keep(root, tool, &bytes, &kind)?;
        let mut whole = head.with("");
        whole["file"] = Value::String(path);
        return Ok(whole);
    }
    if bytes.len() > crate::amount::STEP {
        return Err(crate::quiet::TOO_LONG.into());
    }
    Ok(head.with(&crate::web::decoded(bytes, &kind)))
}

/// Whether what a service sent is no text: a picture, an archive.
fn no_text(bytes: &[u8], kind: &str) -> bool {
    if kind.to_ascii_lowercase().contains("charset") {
        return false;
    }
    let zero = bytes.contains(&0);
    match std::str::from_utf8(bytes) {
        Ok(_) => zero,
        // (A page in an older alphabet is a text.)
        Err(_) => {
            zero || crate::seen::is_file_type(kind)
                || crate::seen::what("", bytes).0 != crate::seen::Kind::Other
        }
    }
}

/// The part of an answer that comes before its body.
struct Head {
    status: u16,
    location: Value,
    kind: Value,
    headers: serde_json::Map<String, Value>,
}

impl Head {
    fn of(r: &ureq::Response) -> Head {
        let of = |h: &str| r.header(h).map_or(Value::Null, |v| json!(v));
        let mut headers = serde_json::Map::new();
        for name in r.headers_names() {
            // A cookie signs its bearer in: it is no part of a record.
            if name == "set-cookie" {
                continue;
            }
            let said = crate::redact::text(&r.all(&name).join(", "));
            headers.insert(name, Value::String(said));
        }
        Head {
            status: r.status(),
            location: of("location"),
            kind: of("content-type"),
            headers,
        }
    }

    fn with(self, body: &str) -> Value {
        json!({"status": self.status, "body": crate::redact::text(body), "location": self.location,
            "type": self.kind, "headers": self.headers})
    }
}

/// `note: Text? = none`: not said is not in what is sent either. One with no
/// such default that is none is sent as `null`, which erases a field.
fn without_the_unsaid(tool: &ApiTool, given: &mut serde_json::Map<String, Value>, f: &File) {
    for (name, d) in &tool.defaults {
        let called = tool.sent(name).map_or(name.as_str(), |(_, n)| n);
        let unsaid = given.get(called).is_some_and(Value::is_null);
        if unsaid && crate::expr::plain_value(d, f).is_ok_and(|v| v.is_null()) {
            given.shift_remove(called);
        }
    }
}

/// `more: Map<Text, Text> as headers`: whatever it holds, but what the
/// program or the engine says itself.
fn headers_of_a_map(
    ep: &Endpoint,
    tool: &ApiTool,
    input: &str,
    v: Value,
    lined: &mut Vec<(String, String)>,
) -> Result<(), String> {
    let Value::Object(all) = v else {
        return Err(format!("`{}`: `{input}` is no map of names", tool.name));
    };
    for (name, v) in all.into_iter().filter(|(_, v)| !v.is_null()) {
        let same = |h: &str| h.eq_ignore_ascii_case(&name);
        let said = crate::parser::a_header_of_ours(&name)
            || crate::endpoint::holds_a_key(&name)
            || ep.header.as_deref().is_some_and(same)
            || ep.headers.iter().any(|h| same(&h.name))
            || lined.iter().any(|(n, _)| same(n));
        if said || !crate::endpoint::header_name(&name) {
            return Err(format!(
                "`{}`: `{input}` holds \"{name}\", which is not its to say as a header",
                tool.name
            ));
        }
        let text = in_a_header(tool, input, &name, &v)?;
        lined.push((name, text));
    }
    Ok(())
}

/// The body of an answer as the value it is: JSON where it is that, else a
/// text. A tool that answers a `Text` is given the words as they came, and
/// not JSON read and written anew; one text sent as JSON is that text.
fn value_of(text: String, kind: &str, tool: &ApiTool, f: &File) -> Result<Value, String> {
    let output = tool.output.as_ref();
    if output.map(|t| f.solid(t)) != Some(&Type::Text) {
        return Ok(match (serde_json::from_str(&text), output) {
            (Ok(v), _) => v,
            // XML, for a tool that says what of it is wanted.
            (Err(_), Some(ty))
                if crate::xml::values::is_its_type(kind) && !text.trim().is_empty() =>
            {
                crate::xml::values::of_type(&text, ty, f)
                    .map_err(|why| format!("`{}` answered XML: {why}", tool.name))?
            }
            _ => Value::String(text),
        });
    }
    Ok(match serde_json::from_str(&text) {
        Ok(Value::String(only)) if kind.contains("json") => Value::String(only),
        // "There is none", of a tool that may give nothing.
        Ok(Value::Null) if output.is_some_and(|t| matches!(f.under(t), Type::Optional(_))) => {
            Value::Null
        }
        _ => Value::String(text),
    })
}

impl Reply {
    /// The message it holds, alone or at the end of a stream of them.
    fn message(&self, url: &str) -> Result<Value, String> {
        if !self.ctype.contains("text/event-stream") {
            return serde_json::from_str(&self.body)
                .map_err(|e| format!("{}: not JSON ({e})", crate::net::hide(url)));
        }
        self.body
            .lines()
            .filter_map(|l| l.strip_prefix("data:"))
            .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
            .find(|v| v.get("result").is_some() || v.get("error").is_some())
            .ok_or_else(|| format!("{}: no answer in the event stream", crate::net::hide(url)))
    }
}

/// A model that will not do it, as OpenAI's API says so: in words of its own
/// (`refusal`), or by a filter that kept the answer back. Asked again in the
/// same words it says the same, so the attempt ends there.
fn declined(choice: &Value) -> Result<(), String> {
    let why = choice["message"]["refusal"].as_str().unwrap_or("").trim();
    if !why.is_empty() {
        let why = crate::expr::short(&Value::from(why), 300);
        return Err(format!("the model declined: {why}"));
    }
    if choice["finish_reason"] == "content_filter" {
        return Err("the model declined (a filter of the provider kept its answer back)".into());
    }
    Ok(())
}

/// A request a service refused, with what it said and how long it asks to be
/// left alone.
struct Turned {
    code: u16,
    text: String,
    wait: Option<u64>,
    /// The scopes that the token it was sent lacks (`insufficient_scope`).
    lacks: Vec<String>,
}

impl Turned {
    fn words(&self, url: &str) -> String {
        let after = self
            .wait
            .map(|w| format!(" (retry after {w}s)"))
            .unwrap_or_default();
        let short = cut(&self.text);
        let lacks = not_allowed(&self.lacks);
        crate::redact::text(&format!(
            "HTTP {} from {}: {short}{lacks}{after}",
            self.code,
            crate::net::hide(url)
        ))
    }
}

/// The scopes that a service says a token lacks for what it was asked.
fn lacking(code: u16, r: &ureq::Response) -> Vec<String> {
    let asks = r.all("www-authenticate");
    let asks: Vec<String> = asks.into_iter().map(String::from).collect();
    let asked = crate::accounts::leads::challenge(&asks);
    match asked.too_little && code == 403 {
        true => asked.scopes,
        false => vec![],
    }
}

fn not_allowed(scopes: &[String]) -> String {
    match scopes {
        [] => String::new(),
        all => format!(" (it is not allowed `{}`)", all.join("`, `")),
    }
}

/// Which MCP servers keep nothing between two requests, by address, and
/// which are greeted first: found out once by this process, by asking, and
/// again when a server answers as if it were the other kind.
static ALONE: std::sync::Mutex<std::collections::BTreeMap<String, bool>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Those that answer on a stream of events, by address (`mcp_sse.rs`).
static STREAMED: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

/// Whether a refusal may be that of a server which takes no greeting at the
/// address it was sent to: not one that wants a key, or a moment.
fn not_asked_so(refusal: &str) -> bool {
    let code = refusal.strip_prefix("HTTP ").and_then(|r| r.get(..3));
    code.is_some_and(|c| c.starts_with('4') && !["401", "403", "408", "429"].contains(&c))
}

/// A schema as Anthropic's API holds an answer to one: every object closed,
/// and none of the bounds it does not take (lengths, ranges, counts above
/// one), which the engine checks on what is handed in whatever was sent.
/// `None` where a type has no such form: a tuple, a type that holds itself,
/// a type left open.
fn strict_shape(schema: &Value) -> Option<Value> {
    let o = schema.as_object()?;
    let mut out = serde_json::Map::new();
    if let Some(d) = o.get("description") {
        out.insert("description".into(), d.clone());
    }
    if let Some(any) = o.get("anyOf").and_then(Value::as_array) {
        let each: Option<Vec<Value>> = any.iter().map(strict_shape).collect();
        out.insert("anyOf".into(), Value::Array(each?));
        return Some(Value::Object(out));
    }
    let kind = o.get("type")?.as_str()?;
    out.insert("type".into(), json!(kind));
    match kind {
        "object" => {
            let mut props = serde_json::Map::new();
            for (name, p) in o.get("properties")?.as_object()? {
                props.insert(name.clone(), strict_shape(p)?);
            }
            out.insert("properties".into(), Value::Object(props));
            out.insert(
                "required".into(),
                o.get("required").cloned().unwrap_or(json!([])),
            );
            out.insert("additionalProperties".into(), json!(false));
        }
        "array" => {
            out.insert("items".into(), strict_shape(o.get("items")?)?);
            if o.get("minItems")
                .and_then(Value::as_u64)
                .is_some_and(|n| n >= 1)
            {
                out.insert("minItems".into(), json!(1));
            }
        }
        "string" | "integer" | "number" | "boolean" | "null" => {
            if let Some(e) = o.get("enum") {
                out.insert("enum".into(), e.clone());
            }
        }
        _ => return None,
    }
    Some(Value::Object(out))
}

/// What reads the words of the result as they come, where it is one text.
fn handing(req: &TurnRequest) -> Option<Handing> {
    let submit = req.tools.iter().find(|t| t.name == "submit")?;
    let parts = submit.schema["properties"].as_object()?;
    let a_text = |p: &Value| {
        // `Text?`: a text, or null.
        let both = p["anyOf"].as_array();
        p["type"] == "string"
            || both
                .is_some_and(|b| b.len() == 2 && b[0]["type"] == "string" && b[1]["type"] == "null")
    };
    let text = parts.len() == 1 && parts.values().all(a_text);
    text.then(Handing::default)
}

/// A server on this machine that refuses the connection: it is not coming
/// back in a few seconds, so waiting for it only hides that it is not there.
fn nobody_home(url: &str, e: &ureq::Error) -> bool {
    let here = ["://127.0.0.1", "://localhost", "://[::1]"]
        .iter()
        .any(|h| url.contains(h));
    here && e.to_string().to_lowercase().contains("connection refused")
}

/// Who answers there is not who the address says, or does not take this
/// program for one it knows: the next request ends the same way.
fn no_stranger(e: &ureq::Error) -> bool {
    let said = e.to_string().to_lowercase();
    let alert = said.contains("received fatal alert: ");
    said.contains("invalid peer certificate")
        || said.contains("invalidcontenttype")
        || alert && (said.contains("certificate") || said.contains("unknownca"))
        || alert && (said.contains("accessdenied") || said.contains("protocolversion"))
}

/// Whether it is worth asking there once more.
fn asks_on(url: &str, e: &ureq::Error) -> bool {
    !nobody_home(url, e) && !no_stranger(e)
}

/// An address that could not be reached, in words that say what to do: the
/// address once (the transport's own words repeat it), and the usual cause.
pub(crate) fn unreachable(url: &str, e: &ureq::Error) -> String {
    let said = e.to_string();
    let said = said.strip_prefix(&format!("{url}: ")).unwrap_or(&said);
    let shown = crate::net::hide(url);
    could_not(&shown, &said.replace(url, &shown))
}

/// The same of what the transport said by itself.
fn could_not(shown: &str, said: &str) -> String {
    let lower = said.to_lowercase();
    let cause = if lower.contains("connection refused") {
        ": nothing is listening there. Start the server, or correct the address (`url:` of the agent or the tool set)"
    } else if lower.contains("dns") || lower.contains("lookup") || lower.contains("not known") {
        ": the host name is not found. Check the address and the network"
    } else if lower.contains("timed out") {
        ": no answer in time. Is the server up, and is the address right?"
    } else if lower.contains("invalidcontenttype") {
        ": what answers there speaks no TLS. Is its address `http://`, or its port another?"
    } else if lower.contains("unknownissuer") {
        ": its certificate is signed by an authority this machine does not know. A company's proxy or a service of your own has one of its own: name its certificate, a PEM file, in the variable `SSL_CERT_FILE` (it takes the place of the machine's list: a file with both keeps the web's)"
    } else {
        ""
    };
    format!("{shown} could not be reached ({said}){cause}")
}

/// The connection was closed before the server said that its answer was
/// whole. What had come reads as an answer, and is half of one.
fn broke_off(url: &str) -> String {
    format!(
        "{}: the connection closed before the end of the answer: what had come is not kept as one",
        crate::net::hide(url)
    )
}

/// Why the newest Claude models stop where what they write never fits the
/// shape asked for.
const UNSHAPED: &str = "schema_enforcement_failed";

/// OpenAI's own service, which refuses a field it does not know.
fn hosted(a: &AgentDecl) -> bool {
    let own = |u: &str| u.contains("api.openai.com");
    a.provider == "openai" && a.url.as_deref().is_none_or(own)
}

/// A server that knows no chat template refused the request for what is said
/// to it: that is taken out, and the request may go again.
fn no_template(body: &mut Value, e: &str) -> bool {
    let word = "chat_template_kwargs";
    let refused = ["HTTP 400 ", "HTTP 422 "].iter().any(|c| e.contains(c));
    refused && e.contains(word) && (body.as_object_mut()).is_some_and(|m| m.remove(word).is_some())
}

/// An answer that stopped at the model's limit is not an answer: what is
/// missing is its end, and nothing in it says so.
fn cut_short(a: &AgentDecl) -> String {
    let limit = match a.max_tokens {
        Some(n) => format!("`max_tokens: {n}`"),
        None => "the model's own limit".to_string(),
    };
    format!(
        "the model's answer was cut at {limit}, before its end: raise `max_tokens` on agent `{}`, or ask for less in one task (a long text is made in parts, one task a part)",
        a.name
    )
}

fn key_of(name: &Option<String>, default: &str) -> Option<String> {
    let var = name.as_deref().unwrap_or(default);
    if var.is_empty() {
        return None;
    }
    std::env::var(var).ok().filter(|v| !v.is_empty())
}

thread_local! {
    static DOOR: std::cell::RefCell<Option<Endpoint>> = const { std::cell::RefCell::new(None) };
}

/// While it stands, a request that this thread sends to the host of this set
/// is let in as the set says: signed by itself (`digest`, `aws`, `oci`), or
/// sent again with another token once the one it had is refused.
struct Door(Option<Endpoint>);

impl Door {
    /// `url`: where the set is, now.
    fn of(ep: Option<&Endpoint>, url: Option<&str>) -> Door {
        let its = ep.map(|e| Endpoint {
            name: e.name.clone(),
            url: url.map(String::from),
            oauth: e.oauth.clone(),
            login: e.login.clone(),
            signed: e.signed.clone(),
            signed_by: e.signed_by.clone(),
            ..Default::default()
        });
        Door(DOOR.replace(its))
    }

    /// Of a set of tools, whose tokens are its callers' to renew.
    fn signs(ep: &Endpoint) -> Door {
        Door::of(Some(ep).filter(|e| e.each_signed()), ep.url.as_deref())
    }

    fn at(url: &str) -> Option<Endpoint> {
        let host = |u: &str| url::Url::parse(u).ok()?.host_str().map(String::from);
        let its = DOOR.with(|d| d.borrow().clone())?;
        let same = host(its.url.as_deref()?) == host(url);
        same.then_some(its)
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        DOOR.set(self.0.take());
    }
}

/// The key an agent's model is asked with (`AgentDecl::key_var`).
fn key_held(a: &AgentDecl) -> Option<String> {
    let var = a.key_var().filter(|v| !v.is_empty())?;
    std::env::var(var).ok().filter(|v| !v.is_empty())
}

/// What the program says beside in every request to an agent's model, or to
/// the agent itself when it is a remote one: `headers { "X-Team": TEAM }`.
pub(crate) fn beside(a: &AgentDecl) -> Result<Vec<(&str, String)>, String> {
    let said = |h: &crate::ast::Header| match &h.var {
        None => h.text.clone(),
        Some(var) => std::env::var(var).ok().map(|v| v.trim().to_string()),
    };
    a.headers
        .iter()
        .map(|h| {
            let var = h.var.as_deref().unwrap_or("");
            let text = said(h).filter(|t| !t.is_empty());
            let text = text.ok_or_else(|| {
                format!(
                    "its header \"{}\" is what `{var}` holds, and `{var}` is not set",
                    h.name
                )
            })?;
            Ok((h.name.as_str(), text))
        })
        .collect()
}

/// What several runs one after the other may keep between them: the model
/// servers they started (a model is loaded once, not once a run) and what
/// was found out of how far each goes in holding a reply to a shape.
#[derive(Clone, Default)]
pub struct Shared {
    servers: std::sync::Arc<crate::serve_local::Servers>,
    shapes: std::sync::Arc<std::sync::Mutex<HashMap<String, u8>>>,
}

impl Shared {
    pub fn new() -> Shared {
        Shared::default()
    }
    /// Stops every model server started for the runs that shared this.
    pub fn stop(&self) {
        self.servers.stop_all();
    }
}

impl LiveHost {
    /// A host whose model servers are those of `shared`: they stay up until
    /// `shared.stop()` (or until the last holder is dropped).
    pub fn sharing(file: &std::sync::Arc<File>, shared: &Shared) -> LiveHost {
        let mut host = LiveHost::new(file);
        host.servers = shared.servers.clone();
        host.shapes = shared.shapes.clone();
        host
    }

    pub fn new(file: &std::sync::Arc<File>) -> LiveHost {
        // What the program names as keys is never written to a journal.
        crate::redact::register(
            file.tools
                .iter()
                .chain(&file.handler_sets)
                .chain(file.doors())
                // (A region, or whose account it is, may well be in a text.)
                .flat_map(|e| e.keys().into_iter().filter(|v| !e.is_plain(v)))
                .chain(file.events.iter().filter_map(|d| d.key.as_deref()))
                .map(str::to_string)
                .chain(
                    (file.tools.iter().chain(&file.handler_sets))
                        .flat_map(|e| &e.headers)
                        .chain(file.agents.iter().flat_map(|a| &a.headers))
                        .filter(|h| crate::net::carries_a_key(&[(&h.name, String::new())]))
                        .filter_map(|h| h.var.clone()),
                )
                .chain(
                    (file.tools.iter())
                        .flat_map(|e| {
                            let own = e.env_set.iter().filter_map(|h| h.var.as_ref());
                            e.env.iter().chain(own)
                        })
                        .filter(|v| crate::net::names_a_secret(v))
                        .cloned(),
                )
                .chain(file.agents.iter().filter_map(|a| a.key.clone()))
                .chain(file.screens.iter().filter_map(|s| s.key.clone())),
        );
        let at = (file.tools.iter().chain(&file.handler_sets)).map(|e| &e.url_var);
        let at = at
            .chain(file.agents.iter().map(|a| &a.url_var))
            .chain(file.screens.iter().map(|s| &s.url_var));
        for var in at.flatten() {
            if let Ok(url) = std::env::var(var) {
                crate::net::held(&url);
            }
        }
        // An address kept in a variable of the machine (`url: SERVICE_URL`)
        // is read here, once: where a service lives is the machine's to say.
        let placed = |e: &Endpoint| {
            let mut e = e.clone();
            if let Some(var) = &e.url_var {
                e.url = std::env::var(var).ok().filter(|v| !v.trim().is_empty());
            }
            for h in &mut e.headers {
                if let Some(var) = &h.var {
                    h.text = std::env::var(var).ok().map(|v| v.trim().to_string());
                }
            }
            e
        };
        LiveHost {
            payment: Default::default(),
            lacks: Default::default(),
            sent_again: Default::default(),
            waited: 0,
            yes: Value::Null,
            signed: None,
            proofs: HashMap::new(),
            shop_keys: HashMap::new(),
            from: json!({}),
            tools: file
                .tools
                .iter()
                .map(|e| (e.name.clone(), placed(e)))
                .collect(),
            handlers: file.handler_sets.iter().map(placed).collect(),
            // An api's tools are described in the program, not asked for.
            specs: file
                .tools
                .iter()
                .filter(|e| !e.apis.is_empty())
                .map(|e| {
                    let specs = e
                        .apis
                        .iter()
                        .map(|t| {
                            let mut props = serde_json::Map::new();
                            for (name, ty) in &t.inputs {
                                props.insert(name.clone(), crate::expr::schema(ty, file));
                            }
                            let names: Vec<&String> = t.inputs.iter().map(|(n, _)| n).collect();
                            ToolSpec {
                                name: t.name.clone(),
                                description: if t.describe.is_empty() {
                                    match &t.method_in {
                                        Some(_) => format!("{} {}", t.method, t.path),
                                        None => format!("{} {}", t.method.to_uppercase(), t.path),
                                    }
                                } else {
                                    t.describe.clone()
                                },
                                schema: json!({"type": "object", "properties": props, "required": names}),
                            }
                        })
                        .collect();
                    (e.name.clone(), specs)
                })
                .collect(),
            sessions: HashMap::new(),
            talks: HashMap::new(),
            repeats: HashMap::new(),
            tenant: crate::tenant::DEFAULT.to_string(),
            tenant_folder: None,
            opened: false,
            acting: None,
            session_of: HashMap::new(),
            stands_at: HashMap::new(),
            held_to: Default::default(),
            unlisted: HashMap::new(),
            person: None,
            // No redirect is followed: a key goes where the program
            // addressed it, and the service that answered does not get to
            // say where it goes next (`net.rs`).
            http: crate::net::proxied(ureq::AgentBuilder::new())
                .redirects(0)
                .timeout(Duration::from_secs(600))
                .build(),
            local: ureq::AgentBuilder::new()
                .resolver(crate::net::found)
                .redirects(0)
                .timeout(Duration::from_secs(600))
                .build(),
            certs: crate::tls::Certs::of(file),
            next_id: 0,
            judged: (0, 0),
            unanswered: None,
            file: file.clone(),
            servers: Default::default(),
            shapes: Default::default(),
            stdio: Default::default(),
            cards: Default::default(),
            stream: None,
            quick: false,
            stream_ahead: false,
            hold_waits: false,
            procs: crate::process::Processes::new(),
            boxes: Default::default(),
            boxed: Default::default(),
        }
    }

    /// The call that was just sent for the `nth` time goes out once more.
    fn goes_again(&self, nth: u64, why: &str) {
        let why = crate::redact::text(why);
        *self.sent_again.borrow_mut() = Some(json!({"times": nth + 1, "why": why}));
    }

    /// The engine's own wait between two tries (a test spends none).
    fn nap(&self, secs: u64) {
        if !self.quick {
            std::thread::sleep(Duration::from_secs(secs));
        }
    }

    /// One request of an `api` tool. What the path names goes into the path;
    /// the rest goes in the query for `get` and `delete`, in a JSON body
    /// otherwise. The key that names the call travels as `Idempotency-Key`,
    /// the header payment and messaging services read to do a thing once.
    fn request(
        &self,
        ep: &Endpoint,
        tool: &ApiTool,
        args: &Value,
        key: &str,
        purse: Option<&crate::x402::Purse>,
    ) -> Result<Value, String> {
        if ep.a2a.is_some() {
            return self.by_a2a(ep, tool, args, key, purse);
        }
        if tool.method == "rpc" {
            return self.by_grpc(ep, tool, args, key);
        }
        let mut left = args.as_object().cloned().unwrap_or_default();
        // `method "{verb}"`: from here on, a tool of that method.
        let by_word = match &tool.method_in {
            None => None,
            Some(name) => match left.get(name) {
                Some(Value::String(word)) if crate::endpoint::no_method(word).is_none() => {
                    Some(tool.with_method(word))
                }
                _ => return Err(format!("`{}` needs `{name}`, its method", tool.name)),
            },
        };
        let tool = by_word.as_ref().unwrap_or(tool);
        // `body { ... }` and `headers { ... }`: worked out from all it takes.
        let mut shaped = None;
        let mut made = vec![];
        for (header, v) in crate::expr::made(tool, &left, &self.file)? {
            match header {
                Some(_) if v.is_null() => {}
                Some(name) => made.push((name.to_string(), made_header(tool, name, &v)?)),
                None => shaped = Some(v),
            }
        }
        // An address may end in a query of its own (`...?api_key=K`): the
        // path goes before it, and what the call adds after.
        let service = crate::hosts::filled(ep, tool, &mut left)?;
        let (base, own) = match service.split_once('?') {
            Some((base, own)) => (base, own.trim_end_matches('&')),
            None => (service.as_str(), ""),
        };
        let base = base.trim_end_matches('/');
        // `post "{to}"`: the address comes with the call.
        let given = match tool.addressed_by() {
            Some(to) => match left.remove(to) {
                Some(Value::String(u)) => match crate::hosts::refusal(ep, &u) {
                    Some(why) => return Err(unsent(format!("egress: {why}"))),
                    None => Some(u),
                },
                _ => return Err(format!("`{}` needs `{to}`", tool.name)),
            },
            None => None,
        };
        let path = match given {
            Some(_) => String::new(),
            None => filled(tool, &mut left).map_err(unsent)?,
        };
        // `as header "If-Match"`, `as "page[size]"`: where the program says,
        // under the name it says.
        let ty_of = |name: &str| tool.inputs.iter().find(|(n, _)| n == name).map(|(_, t)| t);
        let mut lined = vec![];
        let mut asked = vec![];
        let mut maps = vec![];
        let mut cookies: Vec<(String, String)> = vec![];
        let mut inputs = tool.inputs.clone();
        // What is said there goes there, unless it says another place too.
        left.retain(|k, _| !tool.told(k) || tool.sent(k).is_some());
        lined.extend(made);
        if !tool.sent_as.is_empty() {
            for (k, v) in std::mem::take(&mut left) {
                match tool.sent(&k) {
                    None => {
                        left.insert(k, v);
                    }
                    Some((Place::Own, name)) => {
                        (inputs.iter_mut().filter(|(n, _)| *n == k))
                            .for_each(|i| i.0 = name.to_string());
                        left.insert(name.to_string(), v);
                    }
                    Some((Place::Query, name)) => {
                        asked.extend(in_an_address(name, &v, ty_of(&k)));
                    }
                    Some((Place::Header | Place::Headers | Place::Queries | Place::Cookie, _))
                        if v.is_null() => {}
                    Some((Place::Cookie, name)) => {
                        let text = crate::expr::text(&v);
                        if !crate::endpoint::cookie_value(&text) {
                            return Err(unsent(format!(
                                "`{}`: `{k}` goes in the cookie \"{name}\", which holds plain letters, digits and signs, and no space, quote, comma, semicolon or backslash: {}",
                                tool.name,
                                crate::expr::short(&v, 80)
                            )));
                        }
                        cookies.push((name.to_string(), text));
                    }
                    Some((Place::Header, name)) => {
                        let line = in_a_header(tool, &k, name, &v).map_err(unsent)?;
                        lined.push((name.to_string(), line));
                    }
                    Some((place, _)) => maps.push((place, k, v)),
                }
            }
        }
        // `more: Map<Text, Text> as query`: whatever it holds, but what the
        // program or the engine says itself.
        for (place, k, v) in maps {
            if place == Place::Headers {
                headers_of_a_map(ep, tool, &k, v, &mut lined).map_err(unsent)?;
                continue;
            }
            let Value::Object(all) = v else {
                return Err(format!("`{}`: `{k}` is no map of names", tool.name));
            };
            for (name, v) in all.into_iter().filter(|(_, v)| !v.is_null()) {
                let its = |n: &String| tool.sent(n).map_or(n.as_str(), |(_, c)| c).to_string();
                let said = ep.query.as_deref() == Some(&name)
                    || tool.inputs.iter().any(|(n, _)| {
                        its(n) == name
                            && !matches!(tool.sent(n), Some((Place::Header | Place::Cookie, _)))
                    });
                if said || name.trim().is_empty() {
                    return Err(unsent(format!(
                        "`{}`: `{k}` holds \"{name}\", which is not its to say in the query",
                        tool.name
                    )));
                }
                let list = Type::List(Box::new(Type::Text));
                let ty = v.is_array().then_some(&list);
                asked.extend(in_an_address(&name, &v, ty));
            }
        }
        without_the_unsaid(tool, &mut left, &self.file);
        // `body payload`: that input, as it is, is what is sent.
        let whole = match &tool.whole {
            Some(name) => match left.remove(name) {
                Some(v) => Some(v),
                None => return Err(format!("`{}` needs `{name}`", tool.name)),
            },
            None => shaped,
        };
        // A text goes as a text, and any other value as the JSON it is.
        let of = |name: &String| tool.inputs.iter().find(|(n, _)| n == name);
        let ty = tool
            .whole
            .as_ref()
            .and_then(of)
            .map(|(_, ty)| self.file.under(ty));
        let as_text = match ty {
            Some(ty) => matches!(ty, crate::ast::Type::Text | crate::ast::Type::Url),
            None => matches!(whole, Some(Value::String(_))),
        };
        // A file is sent itself: its path is one of this machine's.
        let alone = match (&whole, ty) {
            (Some(Value::String(path)), Some(t)) if crate::sent::is_file(t) => {
                if crate::sent::is_address(path) {
                    return Err(unsent(format!(
                        "`{}` sends a file, and this is the address of one: {path}",
                        tool.name
                    )));
                }
                Some(crate::form::file(path, t, &self.file).map_err(unsent)?)
            }
            _ => None,
        };
        let method = tool.method.to_uppercase();
        let in_query = whole.is_some() || tool.bodiless();
        let mut url = given.clone().unwrap_or_else(|| {
            let joined = if path.contains('?') { "&" } else { "?" };
            match own {
                "" => format!("{base}{path}"),
                _ => format!("{base}{path}{joined}{own}"),
            }
        });
        if in_query {
            let ty = |name: &str| inputs.iter().find(|(n, _)| n == name).map(|(_, t)| t);
            asked.extend(left.iter().flat_map(|(k, v)| in_an_address(k, v, ty(k))));
        }
        if !asked.is_empty() {
            let q: Vec<String> = (asked.iter())
                .map(|(k, v)| format!("{}={}", encoded(k), encoded(v)))
                .collect();
            url.push_str(if url.contains('?') { "&" } else { "?" });
            url.push_str(&q.join("&"));
        }
        let form = |lists: Repeats| -> Result<_, String> {
            let text = match &whole {
                None => crate::form::fields(&left, lists),
                Some(Value::Object(all)) => crate::form::fields(all, lists),
                // Written as a form already.
                Some(Value::String(text)) if as_text => text.clone(),
                Some(_) => {
                    return Err(format!(
                        "`{}` sends a form, which is made of fields with names, and what it was given has none",
                        tool.name
                    ))
                }
            };
            Ok((
                Some(text.into_bytes()),
                "application/x-www-form-urlencoded".to_string(),
            ))
        };
        // With a file among them, its inputs are the parts of a form, under
        // the names that `as form` writes where it stands there.
        let in_parts = match &whole {
            None if !in_query => crate::form::of(&left, &inputs, tool.form, tool.parts, &self.file)
                .map_err(unsent)?,
            _ => None,
        };
        let media = tool.media.clone();
        let (body, kind): (Option<Vec<u8>>, String) = match (alone, &whole) {
            _ if in_parts.is_some() => {
                let (kind, body) = in_parts.unwrap_or_default();
                (Some(body), kind)
            }
            _ if tool.form.is_some() => form(tool.form.unwrap_or(Repeats::Name))?,
            (Some(f), _) => (Some(f.bytes), media.unwrap_or(f.mime)),
            (None, Some(Value::String(text))) if as_text => (
                Some(text.clone().into_bytes()),
                media.unwrap_or("text/plain; charset=utf-8".into()),
            ),
            (_, said) if tool.xml.is_some() => {
                let root = tool.xml.as_deref().unwrap_or("");
                let all = Value::Object(left.clone());
                let text = crate::xml::values::document(root, said.as_ref().unwrap_or(&all))
                    .map_err(|why| format!("`{}` sends XML: {why}", tool.name))?;
                (Some(text.into_bytes()), "application/xml".into())
            }
            (None, Some(v)) => (
                Some(v.to_string().into_bytes()),
                media.unwrap_or("application/json".into()),
            ),
            (None, None) if in_query => (None, String::new()),
            (None, None) => (
                Some(Value::Object(left.clone()).to_string().into_bytes()),
                media.unwrap_or("application/json".into()),
            ),
        };
        let body: Option<std::sync::Arc<[u8]>> = body.map(Into::into);
        let mut key_set = self.key_for(ep)?;
        let mut renewed = false;
        let mut payment: Option<String> = None;
        let named: Vec<_> = (ep.headers.iter())
            .map(|h| (h.name.as_str(), String::new()))
            .collect();
        // A cookie is most often what says who asks.
        let keyed = key_set.is_some() || !cookies.is_empty() || self.opened;
        crate::net::guard(&url, keyed || crate::net::carries_a_key(&named))?;
        let shown = crate::net::hide(&url);
        let watch = watched();
        // One that may be given up is given up at the other end too.
        let wire = watch.as_ref().filter(|w| w.ends()).map(|_| Wire::default());
        let given_up = |m: String| {
            if let Some(w) = &wire {
                w.cut();
            }
            of_whom(&shown, m)
        };
        let rules = given
            .is_some()
            .then(|| crate::web::rules_for(&self.file, &format!("{}.{}", ep.name, tool.name)));
        let mut agent = match (&rules, &wire) {
            (None, None) => self.agent_for(&url)?,
            (None, Some(w)) => through(w, &url, &self.certs)?,
            (Some(rules), _) => {
                crate::web::agent_for(rules, &url, call_limit(ep), wire.as_ref(), &self.certs)?
            }
        };
        let mut hops = 0;
        // Who is sent XML answers in it.
        let mut other_too = tool.xml.is_some()
            || (tool.media.as_deref()).is_some_and(crate::xml::values::is_its_type);
        let says_accept = (ep.headers.iter().map(|h| &h.name))
            .chain(lined.iter().map(|(n, _)| n))
            .any(|n| n.eq_ignore_ascii_case("accept"));
        // A busy service is asked again so often, one that broke off half as
        // often: it may have done what it was asked.
        let most = ep.tries.unwrap_or(6);
        let mut tries = 0;
        loop {
            tries += 1;
            // The key of a service that takes it in the address is put there
            // as the request leaves: no message has that address.
            let keyed = match (&ep.query, &key_set) {
                (Some(name), Some(k)) => {
                    let joined = if url.contains('?') { '&' } else { '?' };
                    Some(format!("{url}{joined}{}={}", encoded(name), encoded(k)))
                }
                _ => None,
            };
            let to = keyed.as_deref().unwrap_or(&url);
            let mut req = agent.request(&method, to).timeout(call_limit(ep));
            // What the program says it takes; else JSON, or the file that
            // the tool answers.
            if !says_accept {
                // A page is read as the text it is.
                let any = match tool.output.as_ref().map(|t| self.file.solid(t)) {
                    Some(t) if crate::sent::is_file(t) => true,
                    Some(Type::Text) => given.is_some(),
                    _ => false,
                };
                req = req.set(
                    "accept",
                    match (any, other_too, tool.accept.as_deref()) {
                        (true, ..) => "*/*",
                        (_, true, _) => {
                            "application/xml, text/xml;q=0.9, application/json;q=0.8, */*;q=0.5"
                        }
                        (_, _, Some(its)) => its,
                        _ => "application/json",
                    },
                );
            }
            let mut jar = cookies.clone();
            if let Some(k) = key_set.as_ref().filter(|_| keyed.is_none()) {
                req = match (&ep.header, &ep.cookie) {
                    (Some(h), _) => req.set(h, k),
                    (None, Some(c)) if crate::endpoint::cookie_value(k) => {
                        jar.push((c.clone(), k.clone()));
                        req
                    }
                    (None, Some(c)) => {
                        return Err(format!("the key of `{}` cannot be a cookie (\"{c}\"): it holds a space, a quote, a comma, a semicolon or a backslash", ep.name))
                    }
                    (None, None) => req.set("authorization", &carried(ep, k)),
                };
            }
            if !jar.is_empty() {
                let said: Vec<String> = jar.iter().map(|(n, v)| format!("{n}={v}")).collect();
                req = req.set("cookie", &said.join("; "));
            }
            for h in &ep.headers {
                req = req.set(&h.name, h.text.as_deref().unwrap_or_default());
            }
            for (name, text) in &lined {
                req = req.set(name, text);
            }
            if !key.is_empty() {
                req = req.set("idempotency-key", key);
            }
            if let Some(p) = &payment {
                req = req.set("payment-signature", p);
            }
            if body.is_some() {
                req = req.set("content-type", &kind);
            }
            // What is signed is this very request, whole.
            req = self.signs(ep, req, (&method, to), body.as_deref().unwrap_or_default())?;
            let body = body.clone();
            let to_hold = matches!(method.as_str(), "POST" | "PUT" | "PATCH");
            let send = move || {
                Box::new(match body {
                    // Said to be empty, where a body is looked for: some
                    // servers refuse a `POST` that does not say how long.
                    None if to_hold => req.send_bytes(&[]),
                    None => req.call(),
                    Some(b) => req.send_bytes(&b),
                })
            };
            // What only reads is not waited for once its race is over, nor
            // anything that says nothing for longer than the program allows.
            let sent = match &watch {
                None => send(),
                Some(w) => attended(w, |_| send()).map_err(given_up)?,
            };
            match *sent {
                Ok(r) => {
                    if let Some(why) = crate::net::redirected(&url, &r) {
                        // What only reads an address that came with the call
                        // follows it, each address held to the rules of the
                        // first; it carries no key to anyone.
                        let alone = ep.hosts.is_empty() || !crate::hosts::keyed(ep);
                        let next = rules
                            .as_ref()
                            .filter(|_| alone && method == "GET" && hops < crate::web::MOST_HOPS)
                            .and_then(|r2| Some((r2, r.header("location")?)));
                        let Some((held, to)) = next else {
                            // Not followed, and read: the program takes the
                            // whole reply, or says that this one is fine.
                            if crate::endpoint::gives_reply(tool.output.as_ref()) {
                                return whole_reply(r, &tool.name, self.file.root.as_deref())
                                    .map_err(|e| format!("{shown}: {e}"));
                            }
                            let code = r.status();
                            let kind = r.header("content-type").unwrap_or("").to_string();
                            let text = r.into_string().unwrap_or_default();
                            if crate::failure::done(Some(code), &text, &tool.fails) {
                                let text = crate::redact::text(&text);
                                return value_of(text, &kind, tool, &self.file);
                            }
                            return Err(why);
                        };
                        let host = |u: &str| url::Url::parse(u).ok().map(|u| u.origin());
                        let from = host(&url);
                        url = crate::web::next(held, &url, to)?;
                        // A cookie is of the place it was given for.
                        if host(&url) != from {
                            cookies.clear();
                        }
                        if let Some(why) = crate::hosts::refusal(ep, &url) {
                            return Err(format!("egress: {why}"));
                        }
                        let (most, w) = (call_limit(ep), wire.as_ref());
                        agent = crate::web::agent_for(held, &url, most, w, &self.certs)?;
                        (hops, tries) = (hops + 1, 0);
                        continue;
                    }
                    if payment.is_some() {
                        self.settled(settlement(&r).as_ref());
                    }
                    if crate::endpoint::gives_reply(tool.output.as_ref()) {
                        return whole_reply(r, &tool.name, self.file.root.as_deref())
                            .map_err(|e| format!("{shown}: {e}"));
                    }
                    // A file (a picture, a PDF, a recording...) is kept under
                    // `out/files/`, and its path is the answer.
                    let ctype = r.content_type().to_string();
                    let a_file = match &tool.output {
                        Some(Type::Optional(t)) => **t == Type::File,
                        t => *t == Some(Type::File),
                    };
                    if crate::seen::is_file_type(&ctype) || a_file {
                        use std::io::Read;
                        let mut bytes = vec![];
                        r.into_reader()
                            .take(MOST_FILE_ANSWER + 1)
                            .read_to_end(&mut bytes)
                            .map_err(|e| format!("{shown}: {e}"))?;
                        if bytes.len() as u64 > MOST_FILE_ANSWER {
                            return Err(format!("{shown}: answered a file of more than 512 MB"));
                        }
                        // Words, whatever their sender calls them; a picture
                        // is none, and its path here would say nothing.
                        if tool.output.as_ref().map(|t| self.file.solid(t)) == Some(&Type::Text) {
                            let words = String::from_utf8(bytes).ok().filter(|t| !t.contains('\0'));
                            return words.map(Value::String).ok_or_else(|| {
                                format!("{shown}: answered {ctype}, and `{}` answers a Text: say `-> Image`, `-> Document` or `-> File` to keep what it answers", tool.name)
                            });
                        }
                        // The address of a file, given in place of it.
                        if let Some(at) = a_file.then(|| address_in(&bytes)).flatten() {
                            return Ok(Value::String(at));
                        }
                        let root = self.file.root.clone();
                        let path = crate::seen::keep(root.as_deref(), &tool.name, &bytes, &ctype)?;
                        return Ok(Value::String(path));
                    }
                    let text = match &watch {
                        None => crate::quiet::body_of(r),
                        Some(w) => {
                            attended(w, |pulse| crate::quiet::body(r, pulse)).map_err(given_up)?
                        }
                    };
                    let text = text.map_err(|e| format!("{shown}: {e}"))?;
                    return value_of(text, &ctype, tool, &self.file);
                }
                // Busy or briefly down: asked again, under the same key.
                Err(ureq::Error::Status(code, r))
                    if matches!(code, 429 | 500 | 502 | 503 | 529)
                        && tries < most
                        && !(self.hold_waits
                            && r.header("retry-after")
                                .and_then(|v| v.parse::<u64>().ok())
                                .is_some_and(|w| w > OWN_WAIT_SECS)) =>
                {
                    let wait = r.header("retry-after").and_then(|v| v.parse::<u64>().ok());
                    self.goes_again(tries, &format!("HTTP {code}"));
                    self.nap(wait.unwrap_or(tries * 2).min(OWN_WAIT_SECS));
                    if let Some(why) = watch.as_ref().and_then(crate::quiet::Watch::ended) {
                        return Err(if why == LOST {
                            why
                        } else {
                            of_whom(&shown, why)
                        });
                    }
                }
                // The token ran out before its time, or was taken back: it
                // was not let in, so nothing was done, and it asks again
                // once with another.
                Err(ureq::Error::Status(401, _))
                    if !renewed && key_set.as_ref().is_some_and(|k| self.signed_out(ep, k)) =>
                {
                    renewed = true;
                    key_set = self.key_for(ep)?;
                }
                // It has no JSON to give. What only reads is asked again for
                // XML, or for whatever it has: another may have done what it
                // was asked first.
                Err(ureq::Error::Status(406, _))
                    if !other_too
                        && !says_accept
                        && tool.only_asks()
                        && !crate::endpoint::gives_reply(tool.output.as_ref()) =>
                {
                    other_too = true;
                }
                // The service gives a number to answer with, or another in
                // place of one it has had enough of.
                Err(ureq::Error::Status(401, r))
                    if !renewed && ep.login.as_ref().is_some_and(|l| l.digest) =>
                {
                    renewed = true;
                    let lines = r.all("www-authenticate");
                    let asked = crate::login::Asked::of(&lines).ok_or_else(|| {
                        format!("HTTP 401 from {method} {shown}: it does not ask for a `digest` that can be answered (MD5 or SHA-256)")
                    })?;
                    crate::login::hold(&self.service(ep), asked);
                }
                // The service asks to be paid for this request.
                Err(ureq::Error::Status(402, r))
                    if r.header("payment-required").is_some() || payment.is_some() =>
                {
                    let terms = r
                        .header("payment-required")
                        .and_then(crate::x402::from_header);
                    if payment.is_some() {
                        let answer = settlement(&r);
                        self.settled(answer.as_ref());
                        return Err(format!(
                            "HTTP 402 from {method} {shown}: {}",
                            crate::x402::refusal(answer.as_ref(), terms.as_ref())
                        ));
                    }
                    let terms = terms.unwrap_or(Value::Null);
                    let signed = self.pay(ep, purse, &terms, key)?;
                    payment = Some(crate::x402::to_header(&signed));
                }
                // A tool that may give nothing (`-> Company?`): "there is no
                // such thing" is its answer, not a failure of the run.
                Err(ureq::Error::Status(404 | 410, _))
                    if matches!(tool.output, Some(Type::Optional(_))) =>
                {
                    return Ok(Value::Null);
                }
                // A tool that answers with the whole reply: a refusal is one
                // too, with its status. What passes (429, 5xx) was asked
                // again above, and is a failure.
                Err(ureq::Error::Status(code @ 400..=499, r))
                    if code != 429 && crate::endpoint::gives_reply(tool.output.as_ref()) =>
                {
                    return whole_reply(r, &tool.name, self.file.root.as_deref())
                        .map_err(|e| format!("{shown}: {e}"));
                }
                Err(ureq::Error::Status(code, r)) => {
                    let after = r
                        .header("retry-after")
                        .and_then(|v| v.parse::<u64>().ok())
                        .map(|w| format!(" (retry after {w}s)"))
                        .unwrap_or_default();
                    let head = Head::of(&r);
                    let lacks = lacking(code, &r);
                    self.wants_more(ep, &lacks);
                    let text = r.into_string().unwrap_or_default();
                    // `fails 409 as ok`: that is the answer, whole.
                    if crate::failure::done(Some(code), &text, &tool.fails) {
                        if crate::endpoint::gives_reply(tool.output.as_ref()) {
                            return Ok(head.with(&text));
                        }
                        let text = crate::redact::text(&text);
                        let kind = head.kind.as_str().unwrap_or("");
                        return value_of(text, kind, tool, &self.file);
                    }
                    let short = cut(&text);
                    // Services echo the key they were given, and the address
                    // with it.
                    let lacks = not_allowed(&lacks);
                    return Err(crate::redact::text(&format!(
                        "HTTP {code} from {method} {shown}: {short}{lacks}{after}"
                    )));
                }
                Err(e) if tries < most.min(3) && asks_on(&url, &e) => {
                    self.goes_again(tries, &crate::net::hide_in(&unreachable(to, &e)));
                    self.nap(tries * 2)
                }
                Err(e) => {
                    // It names the address, with the key that is in it.
                    let why = crate::net::hide_in(&unreachable(to, &e));
                    return Err(crate::redact::text(&why));
                }
            }
        }
    }

    /// `leash.moderate` and `leash.injection_scan`: the text goes to the
    /// backend the program configures (`moderation { ... }`), and the answer
    /// is `ok`, or `flagged` and what was found.
    fn screen(&mut self, which: &str, args: &Value) -> Result<Value, String> {
        let text = args["text"].as_str().unwrap_or("").to_string();
        // The tool is `moderate`; the program declares `moderation`.
        let declared = if which == "moderate" {
            "moderation"
        } else {
            which
        };
        let Some(cfg) = self
            .file
            .screens
            .iter()
            .find(|s| s.which == declared)
            .cloned()
        else {
            return Err(format!(
                "`{which}` has no backend: declare `{declared} {{ url: \"https://…\" key: NAME }}` or `{declared} {{ tool: set.tool }}` in the program"
            ));
        };
        let answer = if let Some(tool) = &cfg.tool {
            let full = self.file.full_tool(tool).unwrap_or_else(|| tool.clone());
            self.tool(&full, &json!({"text": text}))?
        } else {
            let url = cfg
                .url
                .clone()
                .or_else(|| {
                    cfg.url_var
                        .as_ref()
                        .and_then(|v| std::env::var(v).ok())
                        .filter(|v| !v.trim().is_empty())
                })
                .ok_or_else(|| {
                    format!(
                        "`{which}`: its address is not set (`url: {}`)",
                        cfg.url_var.as_deref().unwrap_or("…")
                    )
                })?;
            let ep = Endpoint {
                name: declared.to_string(),
                url: Some(url),
                key: cfg.key.clone(),
                timeout: cfg.timeout.clone(),
                ..Default::default()
            };
            let call = ApiTool {
                name: which.to_string(),
                method: "post".into(),
                path: String::new(),
                has_input: true,
                ..Default::default()
            };
            let protocol = cfg.protocol.as_deref().unwrap_or(if which == "moderate" {
                "openai"
            } else {
                "json"
            });
            let mut body = json!({"input": text});
            if protocol == "openai" {
                if let Some(m) = &cfg.model {
                    body["model"] = json!(m);
                }
            }
            self.request(&ep, &call, &body, "", None)?
        };
        crate::house::verdict(&answer).map(Value::String)
    }

    /// `leash.fetch_page`, `leash.download_file` and `leash.web_search`
    /// (`web.rs`): the search goes to the service the program names, as an
    /// `api` call does, the key by its header and no redirect followed.
    fn web(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        if let Some(answer) = crate::web::call(&self.file, name, args, true) {
            return answer;
        }
        let query = args["query"].as_str().unwrap_or("").trim().to_string();
        if query.is_empty() {
            return Err("give the words to search for".into());
        }
        // `web_search { tool: set.tool }`: a search server the program
        // imported answers, as it would if called by name.
        if let Some(t) = self
            .file
            .screens
            .iter()
            .find(|s| s.which == "web_search")
            .and_then(|s| s.tool.clone())
        {
            let full = self.file.full_tool(&t).unwrap_or(t);
            return self.tool(&full, &json!({ "query": query }));
        }
        let (ep, tool, body, protocol) = crate::web::search_request(&self.file, &query)?;
        let url = ep.url.clone().unwrap_or_default();
        let _pin = crate::web::search_place(&self.file, &url, true)?;
        let answer = self.request(&ep, &tool, &body, "", None)?;
        crate::web::search_results(&self.file, &protocol, &query, &answer).map(Value::String)
    }

    fn post(&self, url: &str, headers: &[(&str, String)], body: &Value) -> Result<Reply, String> {
        self.post_within(url, headers, body, None)
    }

    /// Asked once, with no waiting and asking again: for a request the
    /// server may simply not understand.
    fn post_json_once(
        &self,
        url: &str,
        headers: &[(&str, String)],
        body: &Value,
    ) -> Result<Value, String> {
        let r = self.post_tries(url, headers, body, None, 1)?;
        serde_json::from_str(&r.body)
            .map_err(|e| format!("{}: not JSON ({e})", crate::net::hide(url)))
    }

    fn post_within(
        &self,
        url: &str,
        headers: &[(&str, String)],
        body: &Value,
        limit: Option<Duration>,
    ) -> Result<Reply, String> {
        self.post_tries(url, headers, body, limit, crate::quiet::tries())
    }

    /// `limit` bounds one try, connection and answer together. A tool server
    /// that accepts a call and never answers must not hold a run for the ten
    /// minutes a model is allowed: found on a real server, one call in 1143
    /// runs, which kept its run from ending.
    pub(crate) fn post_tries(
        &self,
        url: &str,
        headers: &[(&str, String)],
        body: &Value,
        limit: Option<Duration>,
        most: u64,
    ) -> Result<Reply, String> {
        let resp = self.send(url, headers, body, limit, most)?;
        self.whole(url, resp)
    }

    /// An answer read to its end.
    fn whole(&self, url: &str, resp: ureq::Response) -> Result<Reply, String> {
        let ctype = resp.header("content-type").unwrap_or("").to_string();
        let session = resp.header("mcp-session-id").map(String::from);
        let body = match watched() {
            None => crate::quiet::body_of(resp),
            Some(w) => attended(&w, |pulse| crate::quiet::body(resp, pulse))
                .map_err(|m| of_whom(&crate::net::hide(url), m))?,
        };
        let body = body.map_err(|e| format!("{}: {e}", crate::net::hide(url)))?;
        Ok(Reply {
            ctype,
            body,
            session,
        })
    }

    /// The request, asked again while the service is busy or briefly away;
    /// the answer is not read yet.
    fn send(
        &self,
        url: &str,
        headers: &[(&str, String)],
        body: &Value,
        limit: Option<Duration>,
        most: u64,
    ) -> Result<ureq::Response, String> {
        self.sent(url, headers, body, limit, most)?
            .map_err(|r| r.words(url))
    }

    /// The same, for who reads what a refusal says.
    fn sent(
        &self,
        url: &str,
        headers: &[(&str, String)],
        body: &Value,
        limit: Option<Duration>,
        most: u64,
    ) -> Result<Result<ureq::Response, Turned>, String> {
        let door = Door::at(url);
        let keyed = door.is_some() || crate::net::carries_a_key(headers);
        crate::net::guard(url, self.opened || keyed)?;
        let shown = crate::net::hide(url);
        let agent = self.agent_for(url)?;
        let watch = watched();
        let mut req = agent.post(url).set("content-type", "application/json");
        if let Some(limit) = limit {
            req = req.timeout(limit);
        }
        for (k, v) in headers {
            req = req.set(k, v);
        }
        // A busy or briefly unreachable service is not a failed attempt:
        // wait and ask again before the runtime ever hears of it.
        let text = body.to_string();
        let mut tries = 0;
        let mut again_in = door.is_some();
        let resp = loop {
            tries += 1;
            let this = match &door {
                None => req.clone(),
                Some(ep) => self.signs(ep, req.clone(), ("POST", url), text.as_bytes())?,
            };
            let said = this.header("authorization").map(String::from);
            let sent = match &watch {
                None => this.send_string(&text),
                Some(w) => {
                    let text = text.clone();
                    *attended(w, move |_| Box::new(this.send_string(&text)))
                        .map_err(|m| of_whom(&shown, m))?
                }
            };
            let again = match sent {
                Ok(r) => match crate::net::redirected(url, &r) {
                    Some(why) => return Err(why),
                    None => break r,
                },
                // Not let in, so nothing was done: once more, with another
                // token or with the number that `digest` was given.
                Err(ureq::Error::Status(401, r))
                    if std::mem::take(&mut again_in)
                        && self.in_again(door.as_ref(), said.as_deref(), &r) =>
                {
                    let ep = door.as_ref().filter(|e| e.oauth.is_some());
                    if let Some((ep, k)) = ep.and_then(|e| Some((e, self.key_for(e).ok()??))) {
                        req = req.set("authorization", &carried(ep, &k));
                    }
                    continue;
                }
                Err(ureq::Error::Status(code, r)) => {
                    let wait = r.header("retry-after").and_then(|v| v.parse::<u64>().ok());
                    let long = self.hold_waits && wait.is_some_and(|w| w > OWN_WAIT_SECS);
                    if matches!(code, 429 | 500 | 502 | 503 | 529) && tries < most && !long {
                        self.goes_again(tries, &format!("HTTP {code}"));
                        wait.unwrap_or(tries * 2).min(OWN_WAIT_SECS)
                    } else {
                        let lacks = lacking(code, &r);
                        *self.lacks.borrow_mut() = lacks.clone();
                        return Ok(Err(Turned {
                            code,
                            text: r.into_string().unwrap_or_default(),
                            wait,
                            lacks,
                        }));
                    }
                }
                Err(e) if tries < most.saturating_sub(1) && asks_on(url, &e) => {
                    self.goes_again(tries, &crate::net::hide_in(&unreachable(url, &e)));
                    tries * 2
                }
                Err(e) => return Err(crate::redact::text(&unreachable(url, &e))),
            };
            self.nap(again);
            if let Some(why) = watch.as_ref().and_then(crate::quiet::Watch::ended) {
                return Err(if why == LOST {
                    why
                } else {
                    of_whom(&shown, why)
                });
            }
        };
        Ok(Ok(resp))
    }

    /// A request answered as server-sent events: each `data:` line is
    /// handed to `each` as JSON, in order, until the stream ends. A server
    /// that does not stream answers whole, as JSON: `each` is handed that.
    /// Whether the server said that this was all: a connection that drops
    /// looks like an end too, and what came before it is not an answer.
    fn post_events(
        &self,
        url: &str,
        headers: &[(&str, String)],
        body: &Value,
        mut each: impl FnMut(&str, Value) -> Result<(), String>,
    ) -> Result<bool, String> {
        use std::io::BufRead;
        let resp = self.send(url, headers, body, None, crate::quiet::tries())?;
        if resp.content_type().contains("json") {
            let whole = self.whole(url, resp)?;
            let v = serde_json::from_str(&whole.body)
                .map_err(|e| format!("{}: the answer is not JSON ({e})", crate::net::hide(url)))?;
            each("", v)?;
            return Ok(true);
        }
        let reader = std::io::BufReader::new(resp.into_reader());
        let mut event = String::new();
        let lines: Box<dyn Iterator<Item = std::io::Result<String>>> = match watched() {
            None => Box::new(reader.lines()),
            Some(w) => Box::new(crate::quiet::lines(w, reader)),
        };
        for line in lines {
            let line = line.map_err(|e| match e.get_ref() {
                Some(why) => of_whom(url, why.to_string()),
                None => format!("{}: the stream broke off ({e})", crate::net::hide(url)),
            })?;
            if let Some(name) = line.strip_prefix("event:") {
                event = name.trim().to_string();
            } else if let Some(data) = line.strip_prefix("data:") {
                let data = data.trim();
                if data == "[DONE]" {
                    return Ok(true);
                }
                let v: Value = serde_json::from_str(data).map_err(|e| {
                    format!(
                        "{}: a piece of the stream is not JSON ({e})",
                        crate::net::hide(url)
                    )
                })?;
                each(&event, v)?;
            } else if line.is_empty() {
                event.clear();
            }
        }
        Ok(false)
    }

    /// Whether an answer is asked for in pieces: somebody watches it come, a
    /// silence is to be told from a long answer, or the program reads what
    /// had been written when the agent is stopped.
    pub(crate) fn in_pieces(&self, req: &TurnRequest) -> bool {
        self.stream.is_some() || req.begun.is_some() || crate::quiet::limit().is_some()
    }

    /// What has come so far, kept for a program that reads it.
    pub(crate) fn begun(&self, req: &TurnRequest, with: impl FnOnce(&mut crate::work::Partial)) {
        if let Some(mut p) = req.begun.and_then(|b| b.lock().ok()) {
            with(&mut p);
        }
    }

    pub(crate) fn piece(&self, req: &TurnRequest, kind: &'static str, text: &str) {
        if let (Some(sink), false) = (&self.stream, text.is_empty()) {
            sink(&crate::host::Piece {
                path: req.path.to_string(),
                task: req.task.to_string(),
                attempt: req.attempt,
                turn: req.turn,
                kind,
                text: text.to_string(),
                unrecorded: req.agent.unrecorded,
            });
        }
    }

    /// The name of a tool the model begins to call. The one it hands its
    /// result in with is not said where the result is a text: its words are.
    fn piece_tool(&self, req: &TurnRequest, name: &str, words: &Option<Handing>) {
        if name != "submit" || words.is_none() {
            self.piece(req, "tool", name);
        }
    }

    /// The words of what a model says to everyone: of the result alone, where
    /// that is what it says, as JSON.
    fn piece_said(&self, req: &TurnRequest, said: &mut Option<Handing>, t: Option<&str>) -> bool {
        let text = match (said, t) {
            (Some(h), Some(t)) => h.spoken(t),
            (Some(h), None) => h.left(),
            (None, t) => t.unwrap_or("").to_string(),
        };
        self.piece(req, "text", &text);
        !text.is_empty()
    }

    /// The words of the result that came with this much of its JSON.
    /// `after`: whether the model had said something before.
    fn piece_words(&self, req: &TurnRequest, words: &mut Option<Handing>, json: &str, after: bool) {
        if let Some(h) = words {
            let first = !h.began();
            let text = h.more(json);
            if first && after && !text.is_empty() {
                self.piece(req, "text", "\n\n");
            }
            self.piece(req, "text", &text);
        } else {
            self.piece(req, "part", json);
        }
    }

    /// An Anthropic answer asked for as a stream, put back together into
    /// the answer it would have been whole, each piece handed on as it came.
    fn anthropic_streamed(
        &self,
        req: &TurnRequest,
        url: &str,
        headers: &[(&str, String)],
        body: &Value,
        begun: &dyn Fn(),
        goes_on: bool,
    ) -> Result<Value, String> {
        let mut body = body.clone();
        body["stream"] = json!(true);
        // What had come is kept where this is the rest of a turn that paused.
        let afresh = || {
            if !goes_on {
                self.begun(req, |p| *p = Default::default());
            }
        };
        let mut blocks: Vec<Value> = vec![];
        let mut partial: HashMap<usize, String> = HashMap::new();
        let mut whole = json!({"content": [], "usage": {}});
        let (mut words, mut said, mut spoke) = (handing(req), handing(req), false);
        let mut ended = false;
        let told = self.post_events(url, headers, &body, |_, v| {
            match v["type"].as_str().unwrap_or("") {
                "message_stop" => ended = true,
                // The whole of it at once.
                "message" => {
                    begun();
                    afresh();
                    blocks = v["content"].as_array().cloned().unwrap_or_default();
                    for b in &blocks {
                        if let Some(t) = b["text"].as_str() {
                            self.begun(req, |p| p.text.push_str(t));
                            spoke |= self.piece_said(req, &mut said, Some(t));
                            spoke |= self.piece_said(req, &mut said, None);
                            said = handing(req);
                        } else if b["type"] == "tool_use" {
                            self.piece_tool(req, b["name"].as_str().unwrap_or(""), &words);
                            if b["name"] == "submit" {
                                let t = b["input"].to_string();
                                self.begun(req, |p| p.submitted.push_str(&t));
                                self.piece_words(req, &mut words, &t, spoke);
                            }
                        }
                    }
                    for k in ["usage", "stop_reason", "stop_details"] {
                        if !v[k].is_null() {
                            whole[k] = v[k].clone();
                        }
                    }
                }
                "message_start" => {
                    begun();
                    afresh();
                    for k in READ_TOKENS {
                        whole["usage"][k] = v["message"]["usage"][k].clone();
                    }
                }
                "content_block_start" => {
                    let i = v["index"].as_u64().unwrap_or(blocks.len() as u64) as usize;
                    while blocks.len() <= i {
                        blocks.push(Value::Null);
                    }
                    let b = v["content_block"].clone();
                    match b["type"].as_str() {
                        // One the provider makes is shown as any other.
                        Some("tool_use" | "server_tool_use") => {
                            self.piece_tool(req, b["name"].as_str().unwrap_or(""), &words)
                        }
                        // What it says from here is said with the results read.
                        Some("web_search_tool_result") => {
                            self.begun(req, |p| p.text.clear());
                        }
                        _ => {}
                    }
                    blocks[i] = b;
                }
                "content_block_delta" => {
                    let i = v["index"].as_u64().unwrap_or(0) as usize;
                    let d = &v["delta"];
                    let Some(b) = blocks.get_mut(i) else {
                        return Ok(());
                    };
                    match d["type"].as_str().unwrap_or("") {
                        "text_delta" => {
                            let t = d["text"].as_str().unwrap_or("");
                            let had = b["text"].as_str().unwrap_or("").to_string();
                            b["text"] = json!(had + t);
                            self.begun(req, |p| p.text.push_str(t));
                            spoke |= self.piece_said(req, &mut said, Some(t));
                        }
                        "thinking_delta" => {
                            let t = d["thinking"].as_str().unwrap_or("");
                            let had = b["thinking"].as_str().unwrap_or("").to_string();
                            b["thinking"] = json!(had + t);
                            self.piece(req, "thinking", t);
                        }
                        "signature_delta" => b["signature"] = d["signature"].clone(),
                        "citations_delta" => match b["citations"].as_array_mut() {
                            Some(all) => all.push(d["citation"].clone()),
                            None => b["citations"] = json!([d["citation"]]),
                        },
                        "input_json_delta" => {
                            let t = d["partial_json"].as_str().unwrap_or("");
                            if b["name"] == "submit" {
                                self.begun(req, |p| p.submitted.push_str(t));
                                self.piece_words(req, &mut words, t, spoke);
                            }
                            partial.entry(i).or_default().push_str(t);
                        }
                        _ => {}
                    }
                }
                "content_block_stop" => {
                    let i = v["index"].as_u64().unwrap_or(0) as usize;
                    if blocks.get(i).is_some_and(|b| b["type"] == "text") {
                        spoke |= self.piece_said(req, &mut said, None);
                        said = handing(req);
                    }
                    if let (Some(b), Some(text)) = (blocks.get_mut(i), partial.remove(&i)) {
                        b["input"] = if text.trim().is_empty() {
                            json!({})
                        } else {
                            crate::host::arguments(&text)
                        };
                    }
                }
                "message_delta" => {
                    whole["stop_reason"] = v["delta"]["stop_reason"].clone();
                    if !v["delta"]["stop_details"].is_null() {
                        whole["stop_details"] = v["delta"]["stop_details"].clone();
                    }
                    whole["usage"]["output_tokens"] = v["usage"]["output_tokens"].clone();
                    // Where the provider searched meanwhile, what the model read
                    // is known only now.
                    for k in READ_TOKENS {
                        if v["usage"][k].is_u64() {
                            whole["usage"][k] = v["usage"][k].clone();
                        }
                    }
                }
                "error" => {
                    return Err(format!(
                        "the model's stream ended in an error: {}",
                        v["error"]["message"].as_str().unwrap_or("unknown")
                    ))
                }
                _ => {}
            }
            Ok(())
        })?;
        if !told && !ended && whole["stop_reason"].is_null() {
            return Err(broke_off(url));
        }
        whole["content"] = Value::Array(blocks.into_iter().filter(|b| !b.is_null()).collect());
        Ok(whole)
    }

    /// The same for a server that speaks OpenAI's API.
    fn openai_streamed(
        &self,
        req: &TurnRequest,
        url: &str,
        headers: &[(&str, String)],
        body: &Value,
        shown: bool,
    ) -> Result<Value, String> {
        let mut body = body.clone();
        body["stream"] = json!(true);
        body["stream_options"] = json!({"include_usage": true});
        self.chat_streamed(req, url, headers, &body, shown, Ok)
    }

    /// An answer put together from its pieces, each told as it comes. `turned`
    /// puts a piece into the form of a chat completion.
    fn chat_streamed(
        &self,
        req: &TurnRequest,
        url: &str,
        headers: &[(&str, String)],
        body: &Value,
        shown: bool,
        mut turned: impl FnMut(Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        let mut text = String::new();
        let mut refusal = String::new();
        let mut calls: Vec<Value> = vec![];
        let mut finish = Value::Null;
        let mut usage = json!({});
        let mut timings = Value::Null;
        self.begun(req, |p| *p = Default::default());
        let (mut words, mut said, mut spoke) = (handing(req), handing(req), false);
        let told = self.post_events(url, headers, body, |_, v| {
            let v = turned(v)?;
            if v["usage"].is_object() {
                usage = v["usage"].clone();
            }
            // llama.cpp's server says here how much of the prompt it held.
            if v["timings"].is_object() {
                timings = v["timings"].clone();
            }
            if v["error"].is_object() {
                return Err(format!(
                    "the model's answer ended in an error: {}",
                    v["error"]["message"].as_str().unwrap_or("unknown")
                ));
            }
            let Some(c) = v["choices"].get(0) else { return Ok(()) };
            let d = if c["delta"].is_object() { &c["delta"] } else { &c["message"] };
            if let Some(t) = d["content"].as_str() {
                text.push_str(t);
                self.begun(req, |p| match shown {
                    true => p.text.push_str(t),
                    false => p.submitted.push_str(t),
                });
                // An answer asked for as one JSON object is shown only where
                // it is a text, and then its words are.
                if shown {
                    spoke |= self.piece_said(req, &mut said, Some(t));
                } else {
                    self.piece_words(req, &mut words, t, false);
                }
            }
            if let (Some(t), true) = (d["reasoning_content"].as_str(), shown) {
                self.piece(req, "thinking", t);
            }
            if let Some(t) = d["refusal"].as_str() {
                refusal.push_str(t);
            }
            for tc in d["tool_calls"].as_array().into_iter().flatten() {
                let i = tc["index"].as_u64().unwrap_or(calls.len() as u64) as usize;
                while calls.len() <= i {
                    calls.push(json!({"id": "", "type": "function", "function": {"name": "", "arguments": ""}}));
                }
                let call = &mut calls[i];
                if let Some(id) = tc["id"].as_str() {
                    call["id"] = json!(id);
                }
                if let Some(n) = tc["function"]["name"].as_str() {
                    let had = call["function"]["name"].as_str().unwrap_or("").to_string();
                    call["function"]["name"] = json!(had + n);
                    self.piece_tool(req, n, &words);
                }
                if let Some(a) = tc["function"]["arguments"].as_str() {
                    let had = call["function"]["arguments"].as_str().unwrap_or("").to_string();
                    call["function"]["arguments"] = json!(had + a);
                    if call["function"]["name"] == "submit" {
                        self.begun(req, |p| p.submitted.push_str(a));
                        self.piece_words(req, &mut words, a, spoke);
                    }
                }
            }
            if !c["finish_reason"].is_null() {
                finish = c["finish_reason"].clone();
            }
            Ok(())
        })?;
        if !told && finish.is_null() {
            return Err(broke_off(url));
        }
        if shown {
            self.piece_said(req, &mut said, None);
        }
        let mut msg = json!({"role": "assistant", "content": if text.is_empty() { Value::Null } else { json!(text) }});
        if !calls.is_empty() {
            msg["tool_calls"] = Value::Array(calls);
        }
        if !refusal.is_empty() {
            msg["refusal"] = json!(refusal);
        }
        Ok(
            json!({"choices": [{"message": msg, "finish_reason": finish}], "usage": usage, "timings": timings}),
        )
    }

    fn post_json(
        &self,
        url: &str,
        headers: &[(&str, String)],
        body: &Value,
    ) -> Result<Value, String> {
        let r = self.post(url, headers, body)?;
        serde_json::from_str(&r.body)
            .map_err(|e| format!("{}: not JSON ({e})", crate::net::hide(url)))
    }

    // ---- models that hear, speak and draw ----

    /// One task of a model that does not answer in words: one request to
    /// the address of its kind, and what comes back handed in as the
    /// task's result. A recording or a picture is written to a file first,
    /// and it is the file's path that is handed in.
    fn media(&mut self, req: &TurnRequest, kind: crate::catalogue::Kind) -> Result<Turn, String> {
        use crate::catalogue::Kind;
        use crate::media;
        let a = req.agent;
        let Some(out) = req
            .tools
            .iter()
            .find(|t| t.name == "submit")
            .and_then(|t| t.schema["required"][0].as_str())
        else {
            return Err(format!(
                "it {}: it performs tasks, and cannot be asked anything else",
                kind.says()
            ));
        };
        let wanted = req.wants.solid();
        let (base, key) = match a.provider.as_str() {
            "local" => (self.servers.start(a, self.file.pin_root())?, vec![]),
            "openai" => (
                a.url
                    .clone()
                    .unwrap_or_else(|| "https://api.openai.com/v1".into()),
                self.lets_in(a)?,
            ),
            other => {
                return Err(format!(
                    "it {}, which a `local` or an `openai` agent does, not `{other}`",
                    kind.says()
                ))
            }
        };
        let base = base.trim_end_matches('/').to_string();
        let mut headers = beside(a)?;
        headers.extend(key);
        let own = base.contains("://api.openai.com");
        let http = self.agent_for(&base)?;
        let root = self.file.root.clone();
        let value = match kind {
            Kind::Text => unreachable!("an agent that answers in words is asked in words"),
            Kind::Embedding => {
                return Err(
                    "it turns texts into numbers for a knowledge source or a memory: it performs no task".into(),
                )
            }
            Kind::SpeechToText => {
                let text = crate::ast::Type::Text;
                if *wanted != text && *wanted != Type::Optional(Box::new(text)) {
                    return Err(format!(
                        "it writes down what a recording says, so its task hands in a text: `-> {out}: Text`"
                    ));
                }
                let file = media::recording(req.reads, req.inputs, root.as_deref())?;
                let heard = media::hear(
                    &http,
                    &base,
                    &headers,
                    &a.model,
                    &file,
                    a.language.as_deref(),
                    req.goal.trim(),
                )?;
                Value::String(heard)
            }
            Kind::TextToSpeech => {
                if *wanted != crate::ast::Type::Audio {
                    return Err(format!(
                        "it reads a text aloud, so its task hands in a recording: `-> {out}: Audio`"
                    ));
                }
                if req.goal.trim().is_empty() {
                    return Err("it reads its task's `goal` aloud, and the goal is empty".into());
                }
                // A voice of its own for the one service that asks for one.
                let voice = a.voice.as_deref().or(own.then_some("alloy"));
                let to = media::place(root.as_deref(), req.key, req.task)?;
                let path = media::speak(
                    &http,
                    &base,
                    &headers,
                    &a.model,
                    req.goal.trim(),
                    voice,
                    &to,
                )?;
                Value::String(path)
            }
            Kind::TextToImage => {
                if *wanted != crate::ast::Type::Image {
                    return Err(format!(
                        "it draws, so its task hands in a picture: `-> {out}: Image`"
                    ));
                }
                if req.goal.trim().is_empty() {
                    return Err(
                        "it draws what its task's `goal` describes, and the goal is empty".into(),
                    );
                }
                let to = media::place(root.as_deref(), req.key, req.task)?;
                let path = media::draw(
                    &http,
                    &base,
                    &headers,
                    &a.model,
                    req.goal.trim(),
                    a.size.as_deref(),
                    &to,
                )?;
                Value::String(path)
            }
        };
        let args = json!({ out: value });
        Ok(Turn {
            text: String::new(),
            raw: json!({"role": "assistant", "content": args.to_string()}),
            calls: vec![ToolCall {
                id: "handed_in".into(),
                name: "submit".into(),
                args,
            }],
            ..Default::default()
        })
    }

    /// The way to an address: through the proxy, or directly.
    fn agent_for(&self, url: &str) -> Result<ureq::Agent, String> {
        // The address was looked up and checked before the call
        // (`egress deny private`): the connection goes to that address, not
        // to whatever the name says a moment later. (Behind a proxy it is
        // the proxy that resolves the name; there it is only checked.)
        if let Some(addrs) = crate::egress::pinned(url) {
            if !crate::egress::proxied(url) {
                let client = ureq::AgentBuilder::new()
                    .redirects(0)
                    .timeout(Duration::from_secs(600))
                    .resolver(move |_: &str| Ok(addrs.clone()));
                return Ok(self.certs.client(url, client)?.build());
            }
        }
        let far = crate::net::by_proxy(url).is_some();
        let its = self.certs.agent(url, || {
            let client = match far {
                true => crate::net::proxied(ureq::AgentBuilder::new()),
                false => ureq::AgentBuilder::new().resolver(crate::net::found),
            };
            client.redirects(0).timeout(Duration::from_secs(600))
        })?;
        Ok(match (its, far) {
            (Some(client), _) => client,
            (None, false) => self.local.clone(),
            (None, true) => self.http.clone(),
        })
    }

    // ---- models ----

    fn anthropic(&self, req: &TurnRequest) -> Result<Turn, String> {
        let a = req.agent;
        // `ANTHROPIC_BASE_URL`, as Anthropic's own SDKs read it, stands in
        // for an agent that names no `url`: a gateway, or the scripted model
        // of a test stack, without a copy of the program that names it.
        let from_env = std::env::var("ANTHROPIC_BASE_URL")
            .ok()
            .filter(|v| !v.trim().is_empty());
        let base = a
            .url
            .as_deref()
            .or(from_env.as_deref())
            .unwrap_or(ANTHROPIC)
            .trim_end_matches('/');
        // A task with no tool of its own has one thing to produce. It is
        // asked for under its shape, not through a tool to hand it in:
        // measured on Claude Haiku 5.5, the tool costs 375 tokens a call
        // before a word of the task, the shape 188. Where the shape cannot
        // be written for the API, the tool is used as before; and so it is
        // from then on where a server behind `url` refuses a shape, or
        // where the model declines to answer under this one. (Found with
        // the same model: a shape with a field named `thoughts` was
        // declined as "reasoning_extraction" three runs in five, and the
        // same result asked for through the tool not once in five.)
        let known = format!("anthropic {base} {}", a.model);
        // `calc`, which every task is offered, goes beside the shape: the
        // model may work a figure out, and then answer under the shape.
        let submit = req.tools.iter().find(|t| t.name == "submit");
        let shape = match submit {
            Some(s)
                if req
                    .tools
                    .iter()
                    .all(|t| t.name == "submit" || t.name == "calc") =>
            {
                strict_shape(&s.schema)
            }
            _ => None,
        };
        let this = shape.as_ref().map(|s| format!("{known} {s}"));
        let barred = {
            let no = self.shapes.lock().unwrap();
            no.get(&known) == Some(&0) || this.as_ref().is_some_and(|k| no.get(k) == Some(&0))
        };
        let shape = shape.filter(|_| !barred);
        let first = !req
            .messages
            .iter()
            .any(|m| matches!(m, Msg::Assistant { .. }));
        match (self.anthropic_as(req, base, shape.as_ref()), this) {
            (Err(e), Some(this)) if shape.is_some() && first => {
                let key = if e.starts_with("HTTP 400") {
                    known
                } else if e.starts_with("the model declined") || e.contains(UNSHAPED) {
                    this
                } else {
                    return Err(e);
                };
                self.shapes.lock().unwrap().insert(key, 0);
                self.anthropic_as(req, base, None)
            }
            (other, _) => other,
        }
    }

    fn anthropic_as(
        &self,
        req: &TurnRequest,
        base: &str,
        shape: Option<&Value>,
    ) -> Result<Turn, String> {
        let a = req.agent;
        // How the message begins for every item of a loop is a block of its
        // own, so that it can be marked to be kept without what follows. It
        // is one on every turn: the conversation is sent as it was sent.
        let opens = crate::history::opens_at(req.messages);
        let opening = match req.messages.get(opens) {
            Some(Msg::User(t))
                if req.media.is_empty()
                    && req.same.opening.len() >= WORTH_KEEPING
                    && req.same.opening.len() < t.len()
                    && t.starts_with(req.same.opening) =>
            {
                req.same.opening
            }
            _ => "",
        };
        // Calls are sent as calls only beside the tools of the request: the
        // API refuses them where it has none.
        let tooled = req
            .tools
            .iter()
            .any(|t| shape.is_none() || t.name != "submit");
        let messages: Vec<Value> = req
            .messages
            .iter()
            .enumerate()
            .map(|(i, m)| match m {
                Msg::Earlier { agent, text, calls } if calls.is_empty() || !tooled => {
                    let text = crate::history::whole(text, calls);
                    json!({"role": crate::history::side(*agent), "content": text})
                }
                // What it called to answer then goes back as the calls they
                // were, each with its answer: three messages.
                Msg::Earlier { agent, text, calls } => {
                    let id = |n: usize| crate::history::id_of(i, n);
                    let made = |(n, c): (usize, &EarlierCall)| json!({"type": "tool_use", "id": id(n), "name": crate::history::name_of(&c.tool), "input": c.args});
                    let had = |(n, c): (usize, &EarlierCall)| json!({"type": "tool_result", "tool_use_id": id(n), "content": c.answer, "is_error": c.failed});
                    let mut made: Vec<Value> = calls.iter().enumerate().map(made).collect();
                    let had: Vec<Value> = calls.iter().enumerate().map(had).collect();
                    let mut out = vec![];
                    match agent {
                        false => out.push(json!({"role": "user", "content": text})),
                        // Its own words stand beside the calls it made.
                        true if text.trim().is_empty() => {}
                        true => made.insert(0, json!({"type": "text", "text": text})),
                    }
                    out.push(json!({"role": "assistant", "content": made}));
                    out.push(json!({"role": "user", "content": had}));
                    Value::Array(out)
                }
                Msg::User(t) if i == opens && !opening.is_empty() => json!({"role": "user", "content": [
                    {"type": "text", "text": opening},
                    {"type": "text", "text": &t[opening.len()..]},
                ]}),
                Msg::User(t) if i == opens && !req.media.is_empty() => {
                    let mut blocks: Vec<Value> = req.media.iter().map(anthropic_part).collect();
                    blocks.push(json!({"type": "text", "text": t}));
                    json!({"role": "user", "content": blocks})
                }
                Msg::User(t) => json!({"role": "user", "content": t}),
                // The model's own blocks, reasoning included, go back unchanged.
                // An assistant turn with nothing in it is refused on replay.
                Msg::Assistant { raw, .. } if raw.as_array().is_none_or(|a| a.is_empty()) => {
                    json!({"role": "assistant", "content": [{"type": "text", "text": "(nothing)"}]})
                }
                Msg::Assistant { raw, .. } => json!({"role": "assistant", "content": raw}),
                // Under a shape the answer was not a call: what the engine
                // says of it is said in words. (What `calc` answered is the
                // answer to a call, and goes back as one.)
                Msg::ToolResults(rs) if shape.is_some() && rs.iter().any(|r| r.id == "handed_in") => json!({"role": "user", "content": format!(
                    "{}\n\nAnswer again, in the same shape.",
                    rs.iter().map(|r| r.content.as_str()).collect::<Vec<_>>().join("\n\n")
                )}),
                Msg::ToolResults(rs) => json!({"role": "user", "content": rs.iter().map(|r| {
                    // What the tool handed back as a file is shown with its
                    // answer: a tool's result holds pictures and documents.
                    let content = if r.media.is_empty() {
                        json!(r.content)
                    } else {
                        let mut blocks = vec![json!({"type": "text", "text": r.content})];
                        blocks.extend(r.media.iter().map(anthropic_part));
                        json!(blocks)
                    };
                    json!({"type": "tool_result", "tool_use_id": r.id, "content": content, "is_error": r.is_error})
                }).collect::<Vec<_>>()}),
            })
            .flat_map(|m| match m {
                Value::Array(several) => several,
                one => vec![one],
            })
            .collect();
        // Where the task's own message stands among them: an earlier turn
        // with its calls is three.
        let opens = opens + messages.len() - req.messages.len();
        let mut body = json!({
            "model": a.model,
            "max_tokens": a.max_tokens.unwrap_or(16000),
            "messages": messages,
        });
        let tool = |t: &ToolSpec| match crate::by_provider::is(t) {
            true => t.schema.clone(),
            false => {
                json!({"name": t.name, "description": t.description, "input_schema": t.schema})
            }
        };
        // What every call of a task sends first (its tools, the system text
        // and the result's shape) is the same for every item the task is
        // played on: it is marked to be kept, and read back at a tenth of
        // the price or less. Where it is under the provider's least length,
        // it is not kept, and costs nothing more.
        let kept = json!({"type": "ephemeral"});
        match shape {
            Some(schema) => {
                body["output_config"] =
                    json!({"format": {"type": "json_schema", "schema": schema}});
                let beside: Vec<Value> = req
                    .tools
                    .iter()
                    .filter(|t| t.name != "submit")
                    .map(tool)
                    .collect();
                if !beside.is_empty() {
                    body["tools"] = json!(beside);
                }
            }
            // One that is put as it is written, with no tool: none is sent.
            None if req.tools.is_empty() => {}
            None => {
                body["tools"] = req.tools.iter().map(tool).collect();
            }
        }
        // Looked for, not named: `body["tools"]` would put a `null` there.
        let tools = body.get_mut("tools").and_then(Value::as_array_mut);
        if let Some(last) = tools.and_then(|t| t.last_mut()) {
            last["cache_control"] = kept.clone();
        }
        if !req.system.is_empty() {
            body["system"] = json!([{"type": "text", "text": req.system}]);
            // One that holds a value of this item is read by no other.
            if !req.same.own_system {
                body["system"][0]["cache_control"] = kept.clone();
            }
        }
        let first_turn = !req
            .messages
            .iter()
            .any(|m| matches!(m, Msg::Assistant { .. }));
        if let Some(messages) = body["messages"].as_array_mut() {
            keep_conversation(messages, req.messages, req.tools);
            // What was said before is said again on the next turn of the
            // conversation, before what is added to it.
            if first_turn && opens > 0 && opening.is_empty() && !req.same.own_system {
                keep_message(&mut messages[opens - 1]);
            }
            crate::by_provider::answers_alone(messages);
        }
        // Depth is an effort level; the model decides when to think. Unset
        // leaves the model's own default in place; `off` turns thinking off,
        // or fails the call on a model that always thinks.
        let (thinking, effort, room) =
            thinking_fields(&a.model, a.thinking.as_deref(), a.max_tokens)?;
        if let Some(t) = thinking {
            body["thinking"] = t;
        }
        if let Some(e) = effort {
            body["output_config"]["effort"] = json!(e);
        }
        if let Some(r) = room {
            body["max_tokens"] = json!(r);
        }
        crate::house::sampling(&mut body, a, crate::house::Door::Anthropic);
        // The newest version of the API refuses these three of every model; the
        // one before leaves it to the model.
        let sampled = ["temperature", "top_p", "top_k"]
            .iter()
            .any(|k| body.get(*k).is_some());
        let version = match sampled {
            true => "2023-06-01",
            false => "2026-10-21",
        };
        let mut headers = vec![("anthropic-version", version.to_string())];
        headers.extend(self.lets_in(a)?);
        headers.extend(beside(a)?);
        let url = format!("{base}/v1/messages");
        // A task's first turn begins as the first turn of every other item
        // does. The call that sends that start first goes ahead of the rest
        // of a `parallel` loop, which then read it back instead of each
        // writing it (SPEC §11).
        let mut ahead = None;
        if first_turn {
            let starts = STARTS.get_or_init(Default::default);
            let mut key = start_of(&url, &headers, &body, "");
            // Marked where it is about to be read again: in a loop, or when
            // this process has sent this very start in the last minutes (a
            // served program). Written for nobody, it costs a quarter more.
            let with_opening = start_of(&url, &headers, &body, opening);
            if !opening.is_empty() {
                if req.same.looped || starts.knows(with_opening) {
                    body["messages"][opens]["content"][0]["cache_control"] = kept.clone();
                }
                key = with_opening;
            }
            if !req.same.own_system && likely_tokens(&body, opening) >= crate::kept::least(&a.model)
            {
                let wait = if self.quick {
                    Duration::ZERO
                } else {
                    crate::kept::AHEAD
                };
                ahead = starts.take(key, wait);
            }
        }
        let begun = || {
            if let Some(first) = &ahead {
                first.begun();
            }
        };
        let whole = || self.post_json(&url, &headers, &body);
        let mut v = if self.in_pieces(req) {
            self.anthropic_streamed(req, &url, &headers, &body, &begun, false)?
        } else if ahead.is_some() && req.same.looped && (base == ANTHROPIC || self.stream_ahead) {
            // Others wait for this answer to begin, which only a stream
            // tells. (Another server behind `url` may not stream: there
            // they wait for the whole answer, within the same two seconds.)
            // An answer that began and breaks off is asked for again, whole.
            let began = || ahead.as_ref().is_some_and(|first| first.has_begun());
            match self.anthropic_streamed(req, &url, &headers, &body, &begun, false) {
                Err(_) if began() => whole()?,
                Ok(v) if v["stop_reason"].is_null() => whole()?,
                other => other?,
            }
        } else {
            whole()?
        };
        begun();
        // A turn in which the provider searches for long may pause: it is sent
        // back as it stands, and goes on from there. It is one turn.
        let mut pauses = 0;
        while v["stop_reason"] == "pause_turn" {
            pauses += 1;
            if pauses > crate::by_provider::PAUSES {
                return Err(format!(
                    "the model paused {} times in one turn, and did not end it",
                    crate::by_provider::PAUSES
                ));
            }
            let so_far = v["content"].as_array().cloned().unwrap_or_default();
            let mut body = body.clone();
            if let Some(messages) = body["messages"].as_array_mut() {
                messages.push(json!({"role": "assistant", "content": so_far}));
            }
            let mut next = match self.in_pieces(req) {
                true => self.anthropic_streamed(req, &url, &headers, &body, &|| {}, true)?,
                false => self.post_json(&url, &headers, &body)?,
            };
            let mut content = so_far;
            content.extend(next["content"].as_array().cloned().unwrap_or_default());
            next["content"] = json!(content);
            for k in READ_TOKENS.iter().chain(&["output_tokens"]) {
                let of = |v: &Value| v["usage"][*k].as_u64().unwrap_or(0);
                next["usage"][*k] = json!(of(&v) + of(&next));
            }
            v = next;
        }
        match v["stop_reason"].as_str() {
            Some("refusal") => {
                return Err(format!(
                    "the model declined ({})",
                    v["stop_details"]["category"]
                ))
            }
            Some("max_tokens") => return Err(cut_short(a)),
            // (Room is made, and it is asked again.)
            Some(s @ "model_context_window_exceeded") => {
                return Err(format!(
                    "the model's answer was cut where its context window ended ({s})"
                ))
            }
            // What it wrote is cut off, or nothing: no call in it is made.
            Some(UNSHAPED) => {
                return Err(format!(
                    "the model gave no answer in the shape it was asked for ({UNSHAPED})"
                ))
            }
            _ => {}
        }
        let mut turn = Turn {
            raw: v["content"].clone(),
            input_tokens: v["usage"]["input_tokens"].as_u64().unwrap_or(0),
            output_tokens: v["usage"]["output_tokens"].as_u64().unwrap_or(0),
            cache_read: v["usage"]["cache_read_input_tokens"].as_u64().unwrap_or(0),
            cache_write: v["usage"]["cache_creation_input_tokens"]
                .as_u64()
                .unwrap_or(0),
            ..Default::default()
        };
        let mut announced = String::new();
        for block in v["content"]
            .as_array()
            .ok_or("the model returned no content")?
        {
            match block["type"].as_str() {
                Some("text") => turn.text.push_str(block["text"].as_str().unwrap_or("")),
                Some("tool_use") => turn.calls.push(ToolCall {
                    id: block["id"].as_str().unwrap_or("").to_string(),
                    name: block["name"].as_str().unwrap_or("").to_string(),
                    args: block["input"].clone(),
                }),
                // What it said before it searched ("I will look for ...") is
                // no more its answer than what it says before it calls a tool.
                Some("web_search_tool_result") if !turn.text.is_empty() => {
                    announced = std::mem::take(&mut turn.text)
                }
                _ => {}
            }
        }
        if turn.text.trim().is_empty() && !announced.is_empty() {
            turn.text = announced;
        }
        if shape.is_some() && turn.calls.is_empty() {
            // The answer is the result: it is handed in as it is.
            let args: Value = serde_json::from_str(turn.text.trim())
                .map_err(|e| format!("the model's answer is not the JSON asked for ({e})"))?;
            turn.text.clear();
            turn.calls = vec![ToolCall {
                id: "handed_in".into(),
                name: "submit".into(),
                args,
            }];
        }
        Ok(turn)
    }

    fn openai(&self, req: &TurnRequest) -> Result<Turn, String> {
        let a = req.agent;
        if a.answers_json() {
            return self.openai_json(req);
        }
        // The Responses API, and Oracle's: the same request, and its answer,
        // in their form.
        let newer = a.interface.as_deref() == Some("responses");
        let oracle = a.interface.as_deref() == Some("oci");
        let mut messages = vec![];
        if !req.system.is_empty() {
            messages.push(json!({"role": "system", "content": req.system}));
        }
        let opens = crate::history::opens_at(req.messages);
        for (i, m) in req.messages.iter().enumerate() {
            match m {
                Msg::Earlier { agent, text, calls } => {
                    // The words an agent said as it called go with the calls.
                    if calls.is_empty() || !agent {
                        messages
                            .push(json!({"role": crate::history::side(*agent), "content": text}));
                    }
                    if calls.is_empty() {
                        continue;
                    }
                    let beside = match *agent && !text.trim().is_empty() {
                        true => json!(text),
                        false => Value::Null,
                    };
                    // What it called to answer then, as the calls they were.
                    let id = |n: usize| crate::history::id_of(i, n);
                    let made = |(n, c): (usize, &EarlierCall)| {
                        json!({"id": id(n), "type": "function",
                        "function": {"name": crate::history::name_of(&c.tool), "arguments": c.args.to_string()}})
                    };
                    let calls = calls.iter().enumerate();
                    messages.push(json!({"role": "assistant", "content": beside,
                        "tool_calls": calls.clone().map(made).collect::<Vec<_>>()}));
                    messages.extend(calls.map(|(n, c)| json!({"role": "tool", "tool_call_id": id(n), "content": c.answer})));
                }
                Msg::User(t) if i == opens && !req.media.is_empty() => {
                    let mut blocks = vec![json!({"type": "text", "text": t})];
                    blocks.extend(req.media.iter().map(openai_part));
                    messages.push(json!({"role": "user", "content": blocks}));
                }
                Msg::User(t) => messages.push(json!({"role": "user", "content": t})),
                Msg::Assistant { raw, .. } if newer => messages.push(raw.clone()),
                Msg::Assistant { raw, .. } => messages.push(responses::plain(raw)),
                Msg::ToolResults(rs) => {
                    for r in rs {
                        messages.push(
                            json!({"role": "tool", "tool_call_id": r.id, "content": r.content}),
                        );
                    }
                    // A tool's message holds words only: what the tools
                    // handed back as files follows, in a message of its own.
                    let shown: Vec<&ToolResult> =
                        rs.iter().filter(|r| !r.media.is_empty()).collect();
                    if !shown.is_empty() {
                        let mut blocks = vec![];
                        for r in shown {
                            blocks.push(json!({"type": "text", "text": format!(
                                "What `{}` handed back (call {}): {}",
                                r.name,
                                r.id,
                                r.media.iter().map(|m| m.name().to_string()).collect::<Vec<_>>().join(", ")
                            )}));
                            blocks.extend(r.media.iter().map(openai_part));
                        }
                        messages.push(json!({"role": "user", "content": blocks}));
                    }
                }
            }
        }
        let tools: Vec<Value> = req
            .tools
            .iter()
            .map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.schema}}))
            .collect();
        let mut body = json!({"model": a.model, "messages": messages});
        if !tools.is_empty() {
            body["tools"] = json!(tools);
        }
        match a.thinking.as_deref() {
            None => {}
            Some("off") if oracle => body["reasoning_effort"] = json!("none"),
            // As a server of one's own is told it: its chat template.
            Some("off") if !newer && !hosted(a) => {
                body["chat_template_kwargs"] = json!({"enable_thinking": false});
            }
            Some("off") => {}
            Some(level) => body["reasoning_effort"] = json!(level),
        }
        if let Some(n) = a.max_tokens {
            body["max_completion_tokens"] = json!(n);
        }
        crate::house::sampling(&mut body, a, crate::house::Door::OpenAi);
        let base = a
            .url
            .as_deref()
            .unwrap_or("https://api.openai.com/v1")
            .trim_end_matches('/');
        if base.contains("//api.openai.com") {
            body["prompt_cache_key"] = json!(cache_key(a, req.task));
        }
        let mut headers = self.lets_in(a)?;
        headers.extend(beside(a)?);
        let url = format!("{base}/chat/completions");
        let pieces = self.in_pieces(req);
        let ask = |body: &Value| match pieces {
            true if newer => self.responded(req, base, &headers, body, true, Wait::Pieces),
            false if newer => self.responded(req, base, &headers, body, true, Wait::Whole),
            true if oracle => self.oracle(req, base, &headers, body, true, Wait::Pieces),
            false if oracle => self.oracle(req, base, &headers, body, true, Wait::Whole),
            true => self.openai_streamed(req, &url, &headers, body, true),
            false => self.post_json(&url, &headers, body),
        };
        let v = match ask(&body) {
            Err(e) if no_template(&mut body, &e) => ask(&body)?,
            said => said?,
        };
        let msg = &v["choices"][0]["message"];
        if !msg.is_object() {
            return Err("the model returned no message".into());
        }
        if v["choices"][0]["finish_reason"] == "length" {
            return Err(cut_short(a));
        }
        declined(&v["choices"][0])?;
        let (fresh, held) = prompt_tokens(&v);
        let mut turn = Turn {
            raw: msg.clone(),
            text: answer_of(msg["content"].as_str().unwrap_or("")).to_string(),
            input_tokens: fresh,
            cache_read: held,
            output_tokens: v["usage"]["completion_tokens"].as_u64().unwrap_or(0),
            ..Default::default()
        };
        for c in msg["tool_calls"].as_array().into_iter().flatten() {
            let raw_args = c["function"]["arguments"].as_str().unwrap_or("{}");
            turn.calls.push(ToolCall {
                id: c["id"].as_str().unwrap_or("").to_string(),
                name: c["function"]["name"].as_str().unwrap_or("").to_string(),
                args: crate::host::arguments(raw_args),
            });
        }
        Ok(turn)
    }

    /// For models and servers with no tool calls of their own. The tools are
    /// described in the system prompt, the model answers with one JSON object,
    /// `{"tool": name, "args": {...}}`, and the engine reads it. Everything
    /// after that is the same: the allowlist, the gates, the `ensure`.
    fn openai_json(&self, req: &TurnRequest) -> Result<Turn, String> {
        let a = req.agent;
        let mut system = String::from(req.system);
        // A task with no tool has one thing to produce, so the model is asked
        // for that thing and nothing else. Asked to "call submit" instead, a
        // small model goes looking for a tool to do the work (`search`,
        // `classify`, `calculator`) and spends every turn on names that do
        // not exist.
        let submit = req.tools.iter().find(|t| t.name == "submit");
        let alone = match submit {
            Some(t) if req.tools.len() == 1 => t.schema["properties"]
                .as_object()
                .and_then(|o| o.iter().next())
                .map(|(name, schema)| (name.clone(), schema.clone())),
            _ => None,
        };
        if let Some((name, schema)) = &alone {
            // Said short, and with no `<text>` to fill in where the result
            // is one text: the smallest models hand in the `<text>`.
            let plain = schema["type"] == "string" && !schema["enum"].is_array();
            if plain {
                system.push_str(&format!(
                    "\n\nDo what the task says and answer with the result itself, \
                     as one JSON object: {{\"{name}\": ...}}. No tools, nothing to look up."
                ));
            } else {
                system.push_str(&format!(
                    "\n\nDo what the task says and answer with the result itself, \
                     as one JSON object, in exactly this shape:\n\
                     {{\"{name}\": {}}}\n\
                     Each <...> is a place for you to fill in; keep the keys as they are. \
                     No tools, nothing to look up.",
                    shape_of(schema)
                ));
            }
        } else if !req.tools.is_empty() {
            system.push_str(
                "\n\nYou act only by replying with ONE JSON object and nothing else:\n\
                 {\"tool\": \"<tool name>\", \"args\": {<arguments>}}\n\
                 You cannot do anything yourself: to read, fetch or look something up, use a tool.\n\
                 The tools you may use, and no other:\n",
            );
            for t in req.tools {
                system.push_str(&format!(
                    "- {}: {} Arguments: {}\n",
                    t.name,
                    t.description,
                    brief(&t.schema)
                ));
            }
        }
        let mut messages = vec![];
        if !system.is_empty() {
            messages.push(json!({"role": "system", "content": system}));
        }
        for m in req.messages {
            match m {
                Msg::Earlier { agent, text, calls } => {
                    let text = crate::history::whole(text, calls);
                    let side = crate::history::side(*agent);
                    // Such a model is often made to read the sides in turn.
                    match messages.last_mut().filter(|m| m["role"] == side) {
                        Some(before) => {
                            let all = before["content"].as_str().unwrap_or("");
                            before["content"] = json!(format!("{all}\n\n{text}"));
                        }
                        None => messages.push(json!({"role": side, "content": text})),
                    }
                }
                Msg::User(t) => messages.push(json!({"role": "user", "content": t})),
                Msg::Assistant { text, .. } => {
                    messages.push(json!({"role": "assistant", "content": text}))
                }
                Msg::ToolResults(rs) => {
                    let said: Vec<String> = rs
                        .iter()
                        .map(|r| {
                            format!(
                                "{} `{}`:\n{}",
                                if r.is_error {
                                    "Error from"
                                } else {
                                    "Result of"
                                },
                                r.name,
                                r.content
                            )
                        })
                        .collect();
                    messages.push(json!({"role": "user", "content": format!("{}\n\nReply with the next JSON object.", said.join("\n\n"))}));
                }
            }
        }
        // The shape of the one object the model may write. A server that
        // decodes under a schema cannot write anything else: no `{}` for a
        // text, no tool that does not exist, no word outside a type's
        // choices. Asking for JSON in the prompt only makes these less
        // likely; this makes them impossible, where the server can do it.
        let shape = match &alone {
            Some((name, schema)) => json!({
                "type": "object",
                "properties": {name.clone(): schema},
                "required": [name],
                "additionalProperties": false,
            }),
            None => json!({"anyOf": req.tools.iter().map(|t| json!({
                "type": "object",
                "properties": {"tool": {"const": t.name}, "args": t.schema},
                "required": ["tool", "args"],
                "additionalProperties": false,
            })).collect::<Vec<_>>()}),
        };
        let mut body = json!({"model": a.model, "messages": messages});
        if let Some(n) = a.max_tokens {
            body["max_tokens"] = json!(n);
        }
        crate::house::sampling(&mut body, a, crate::house::Door::OpenAi);
        // A model that thinks before it answers (Qwen3, on llama.cpp's server
        // or vLLM) is told through its chat template: `off` keeps its
        // thinking out, any level lets it in. Measured with Qwen3 1.7B on four
        // cores: a sorting turn wrote 280 tokens of thinking before a 50-token
        // answer, 44 seconds where it takes 10. OpenAI's own API refuses a
        // field it does not know, so it is not sent there.
        let hosted = hosted(a);
        let newer = a.interface.as_deref() == Some("responses");
        let oracle = a.interface.as_deref() == Some("oci");
        match a.thinking.as_deref() {
            Some("off") if hosted || newer => {}
            Some("off") if oracle => body["reasoning_effort"] = json!("none"),
            Some(level) if hosted || newer || oracle => body["reasoning_effort"] = json!(level),
            Some(level) => {
                body["chat_template_kwargs"] = json!({"enable_thinking": level != "off"});
            }
            None => {}
        }
        // Stuck on the same failing call: asked with more variety, so the
        // next reply is not the last one again.
        if req.stuck > 0 {
            body["temperature"] = json!((0.6 + 0.3 * req.stuck as f64).min(1.5));
        }
        let base = a
            .url
            .as_deref()
            .unwrap_or("https://api.openai.com/v1")
            .trim_end_matches('/');
        let mut headers = self.lets_in(a)?;
        headers.extend(beside(a)?);
        // Servers say it three ways. Which one this server takes, for this
        // model, is found by asking, and settled by the first reply that
        // comes back: from then on a refusal is an error like any other, not
        // a reason to ask for less.
        //   0  `json_schema` (OpenAI, Ollama, llama.cpp's server)
        //   1  `json_object` with a `schema` (llama-cpp-python)
        //   2  `json_object` alone: the shape is only asked for in words
        //   3  none of them: that it is JSON is only asked for in words too
        let url = format!("{base}/chat/completions");
        let server = format!("{base} {}", a.model);
        let settled = self
            .shapes
            .lock()
            .ok()
            .and_then(|m| m.get(&server).copied());
        let said = |level: u8| match level {
            0 => {
                json!({"type": "json_schema", "json_schema": {"name": "reply", "strict": true, "schema": shape}})
            }
            1 => json!({"type": "json_object", "schema": shape}),
            _ => json!({"type": "json_object"}),
        };
        let asked_as = |body: &mut Value, level: u8| match level {
            0..=2 => body["response_format"] = said(level),
            _ => {
                body.as_object_mut().map(|m| m.remove("response_format"));
            }
        };
        // A refusal of the request as it is written: not a key that is
        // wrong, not a server that is busy.
        let refused = |e: &str| {
            [
                "HTTP 400 ",
                "HTTP 404 ",
                "HTTP 415 ",
                "HTTP 422 ",
                "HTTP 500 ",
                "HTTP 501 ",
            ]
            .iter()
            .any(|c| e.contains(c))
        };
        // A silence is told from a long answer by the pieces it comes in, and
        // so is what had been written of one that is stopped.
        // Words asked for as they are go to who listens as they come.
        let worded = req.tools.is_empty();
        let pieces = match worded {
            true => self.in_pieces(req),
            false => req.begun.is_some() || crate::quiet::limit().is_some(),
        };
        let ask = |body: &Value| match pieces {
            true if newer => self.responded(req, base, &headers, body, worded, Wait::Pieces),
            false if newer => self.responded(req, base, &headers, body, worded, Wait::Whole),
            true if oracle => self.oracle(req, base, &headers, body, worded, Wait::Pieces),
            false if oracle => self.oracle(req, base, &headers, body, worded, Wait::Whole),
            true => self.openai_streamed(req, &url, &headers, body, worded),
            false => self.post_json(&url, &headers, body),
        };
        let v = match settled {
            // Asked in words, and answered in words: no shape is asked for.
            _ if worded => ask(&body)?,
            Some(level) => {
                asked_as(&mut body, level);
                match ask(&body) {
                    Err(e) if no_template(&mut body, &e) => ask(&body)?,
                    // A server that does not take a temperature: asked
                    // again without one, rather than failing the attempt on
                    // a help it did not need.
                    Err(e) if e.contains("HTTP 400 ") && body.get("temperature").is_some() => {
                        if let Some(m) = body.as_object_mut() {
                            m.remove("temperature");
                        }
                        ask(&body)?
                    }
                    other => other?,
                }
            }
            None => {
                let mut level = 0u8;
                let mut first: Option<String> = None;
                let v = loop {
                    asked_as(&mut body, level);
                    // Asked once: a refusal here is an answer. Anything
                    // else (busy, not reached) is asked again patiently.
                    // A limit on silence asks as it always does: what fell
                    // silent is not asked again here, the program says.
                    let asked = match pieces {
                        true => ask(&body),
                        false => match match newer {
                            true => self.responded(req, base, &headers, &body, worded, Wait::Once),
                            _ if oracle => {
                                self.oracle(req, base, &headers, &body, worded, Wait::Once)
                            }
                            false => self.post_json_once(&url, &headers, &body),
                        } {
                            Err(e) if !refused(&e) => ask(&body),
                            other => other,
                        },
                    };
                    match asked {
                        Ok(v) => break v,
                        Err(e) if no_template(&mut body, &e) => {}
                        Err(e) if level < 3 && refused(&e) => {
                            first.get_or_insert(e);
                            level += 1;
                        }
                        // Refused however it is said: the trouble is not
                        // the shape. Nothing is settled, and the first
                        // refusal is the one worth reading.
                        Err(e) => return Err(first.unwrap_or(e)),
                    }
                };
                if let Ok(mut m) = self.shapes.lock() {
                    m.insert(server, level);
                }
                v
            }
        };
        if v["choices"][0]["finish_reason"] == "length" {
            return Err(cut_short(a));
        }
        declined(&v["choices"][0])?;
        // What the model said, without what it thought first: a server
        // that does not take the thinking apart (vLLM without a reasoning
        // parser, a server of its own on an accelerator) leaves it in the
        // answer, where a brace of the thinking would be read as the object.
        let text =
            answer_of(v["choices"][0]["message"]["content"].as_str().unwrap_or("")).to_string();
        let (fresh, held) = prompt_tokens(&v);
        let mut turn = Turn {
            raw: v["choices"][0]["message"].clone(),
            text: text.clone(),
            input_tokens: fresh,
            cache_read: held,
            output_tokens: v["usage"]["completion_tokens"].as_u64().unwrap_or(0),
            ..Default::default()
        };
        if worded {
            return Ok(turn);
        }
        // The object may come wrapped in a few words: take what is between
        // the first `{` and the last `}`.
        let object = match (text.find('{'), text.rfind('}')) {
            (Some(i), Some(j)) if j > i => serde_json::from_str::<Value>(&text[i..=j]).ok(),
            _ => None,
        };
        if let Some(o) = object {
            // The shape asked for, or the ones models fall back on.
            let name = o["tool"]
                .as_str()
                .or(o["name"].as_str())
                .or(o["function"].as_str());
            let args = [&o["args"], &o["arguments"], &o["parameters"]]
                .into_iter()
                .find(|x| !x.is_null());
            // `{"record_entry": {...}}`: the tool as the key, its arguments
            // under it. Another way small models spell a call.
            let keyed = o.as_object().filter(|m| m.len() == 1).and_then(|m| {
                let (k, v) = m.iter().next()?;
                (v.is_object() && req.tools.iter().any(|t| &t.name == k)).then_some((k, v))
            });
            // What the result is made of, when it is a record: its fields.
            let fields = submit
                .and_then(|t| t.schema["properties"].as_object())
                .and_then(|p| p.values().next())
                .and_then(|out| out["properties"].as_object());
            if let Some((tool, given)) = keyed {
                // Unless that one key is the result's own name, or one of
                // its fields: then it is the result, as asked for.
                // (A field only where the task has no tool: with tools, the
                // result comes wrapped in its name, and this is a call.)
                let is_out = alone.as_ref().is_some_and(|(n, _)| n == tool)
                    || (alone.is_some() && fields.is_some_and(|f| f.contains_key(tool.as_str())));
                if !is_out {
                    turn.calls.push(ToolCall {
                        id: format!("json_{}", req.turn),
                        name: tool.clone(),
                        args: given.clone(),
                    });
                    return Ok(turn);
                }
            }
            let out = submit
                .and_then(|t| t.schema["properties"].as_object())
                .and_then(|p| p.keys().next().cloned());
            // A call names a tool and gives it arguments. An object that
            // does not is the result itself, even when one of its fields is
            // called `name`: a record of a company has one.
            // In a task with no tool, an object made only of the result's own
            // fields is the result: a record of a command has a `name` and
            // `arguments` too.
            let bare = alone.is_some()
                && o.as_object().is_some_and(|m| {
                    !m.is_empty() && fields.is_some_and(|f| m.keys().all(|k| f.contains_key(k)))
                });
            let a_call = !bare && (o["tool"].is_string() || (name.is_some() && args.is_some()));
            let is_result =
                !a_call && (alone.is_some() || out.as_deref().is_some_and(|k| o.get(k).is_some()));
            let id = format!("json_{}", req.turn);
            if is_result {
                // The result itself, with no call around it: handed in as it
                // is, and judged like any other.
                turn.calls.push(ToolCall {
                    id,
                    name: "submit".into(),
                    args: o.clone(),
                });
            } else if let Some(name) = name {
                // Whatever tool it names, real or not: the engine decides.
                turn.calls.push(ToolCall {
                    id,
                    name: name.to_string(),
                    args: args.cloned().unwrap_or(json!({})),
                });
            }
        }
        Ok(turn)
    }

    /// Any agent at all: it receives the turn as JSON and answers with
    /// `{"text": "...", "calls": [{"id", "name", "args"}]}`.
    fn custom(&self, req: &TurnRequest) -> Result<Turn, String> {
        let a = req.agent;
        let opens = crate::history::opens_at(req.messages);
        let messages: Vec<Value> = req
            .messages
            .iter()
            .enumerate()
            .map(|(i, m)| match m {
                Msg::Earlier { agent, text, calls } => {
                    let text = crate::history::whole(text, calls);
                    json!({"role": crate::history::side(*agent), "text": text, "earlier": true})
                }
                // The files the agent is shown (`takes:`), each with its
                // type, size, digest and bytes in base64.
                Msg::User(t) if i == opens && !req.media.is_empty() => json!({"role": "user", "text": t,
                    "files": req.media.iter().map(custom_file).collect::<Vec<_>>()}),
                Msg::User(t) => json!({"role": "user", "text": t}),
                Msg::Assistant { text, calls, .. } => json!({"role": "assistant", "text": text,
                    "calls": calls.iter().map(|c| json!({"id": c.id, "name": c.name, "args": c.args})).collect::<Vec<_>>()}),
                Msg::ToolResults(rs) => json!({"role": "tool_results", "results": rs.iter().map(|r| {
                    let mut one = json!({"id": r.id, "name": r.name, "content": r.content, "is_error": r.is_error});
                    if !r.media.is_empty() {
                        one["files"] = r.media.iter().map(custom_file).collect();
                    }
                    one
                }).collect::<Vec<_>>()}),
            })
            .collect();
        let mut body = json!({
            "agent": a.name, "model": a.model, "thinking": a.thinking,
            "task": req.task, "path": req.path, "attempt": req.attempt, "turn": req.turn,
            "system": req.system, "messages": messages, "inputs": req.inputs,
            "tools": req.tools.iter().map(|t| json!({"name": t.name, "description": t.description, "schema": t.schema})).collect::<Vec<_>>(),
        });
        crate::house::sampling(&mut body, a, crate::house::Door::Custom);
        let mut headers = self.lets_in(a)?;
        headers.extend(beside(a)?);
        let v = self.post_json(a.url.as_deref().unwrap_or(""), &headers, &body)?;
        // Beside the text, or in a `usage`, as the models' own services have it.
        let used = |k: &str| (v[k].as_u64().or(v["usage"][k].as_u64())).unwrap_or(0);
        let mut turn = Turn {
            raw: v.clone(),
            text: v["text"].as_str().unwrap_or("").to_string(),
            input_tokens: used("input_tokens"),
            output_tokens: used("output_tokens"),
            ..Default::default()
        };
        for (i, c) in v["calls"].as_array().into_iter().flatten().enumerate() {
            turn.calls.push(ToolCall {
                id: c["id"]
                    .as_str()
                    .map(String::from)
                    .unwrap_or_else(|| format!("call_{i}")),
                name: c["name"].as_str().unwrap_or("").to_string(),
                args: c["args"].clone(),
            });
        }
        Ok(turn)
    }

    /// One POST of these bytes: the status it was answered with, the first
    /// words of the answer, and how long it says to wait.
    pub(crate) fn post_bytes(
        &self,
        url: &str,
        headers: &[(String, String)],
        with_key: bool,
        body: &[u8],
        limit: Duration,
    ) -> Result<Said, String> {
        self.asks_bytes("POST", url, headers, with_key, body, limit)
    }

    /// The same with another method: a GET sends no body.
    fn asks_bytes(
        &self,
        method: &str,
        url: &str,
        headers: &[(String, String)],
        with_key: bool,
        body: &[u8],
        limit: Duration,
    ) -> Result<Said, String> {
        crate::net::guard(url, with_key)?;
        let mut req = self.agent_for(url)?.request(method, url).timeout(limit);
        for (k, v) in headers {
            req = req.set(k, v);
        }
        let said = match method {
            "GET" => req.call(),
            _ => req.send_bytes(body),
        };
        let r = match said {
            Ok(r) | Err(ureq::Error::Status(_, r)) => r,
            Err(e) => return Err(unreachable(url, &e)),
        };
        if let Some(why) = crate::net::redirected(url, &r) {
            return Err(why);
        }
        let wait = r
            .header("retry-after")
            .and_then(|v| v.trim().parse().ok())
            .map(Duration::from_secs);
        let code = r.status();
        let asks = r.all("www-authenticate");
        let asks = asks.into_iter().map(str::to_string).collect();
        let mut said = vec![];
        // An answer that is no yes says why; that of a yes is not read.
        if !(200..300).contains(&code) {
            use std::io::Read;
            let _ = r.into_reader().take(4_000).read_to_end(&mut said);
        }
        Ok(Said {
            code,
            words: String::from_utf8_lossy(&said).into_owned(),
            wait,
            asks,
        })
    }

    /// One GET, answered in JSON, with the status it came under.
    pub(crate) fn get_json(
        &self,
        url: &str,
        headers: &[(&str, String)],
        limit: Duration,
    ) -> Result<(u16, Value), String> {
        let door = Door::at(url);
        crate::net::guard(url, door.is_some() || crate::net::carries_a_key(headers))?;
        let agent = self.agent_for(url)?;
        let mut req = agent.get(url).timeout(limit);
        for (k, v) in headers {
            req = req.set(k, v);
        }
        let ask = |ep: &Option<Endpoint>| match ep {
            None => Ok(req.clone().call()),
            Some(ep) => Ok(self.signs(ep, req.clone(), ("GET", url), &[])?.call()),
        };
        let digest = door.as_ref().filter(|e| e.login.is_some());
        let answer = match ask(&door)? {
            Err(ureq::Error::Status(401, r)) if self.in_again(digest, None, &r) => ask(&door),
            other => Ok::<_, String>(other),
        };
        let (code, text) = match answer? {
            Ok(r) => (r.status(), r.into_string().unwrap_or_default()),
            Err(ureq::Error::Status(code, r)) => (code, r.into_string().unwrap_or_default()),
            Err(e) => {
                return Err(crate::redact::text(&format!(
                    "{}: {e}",
                    crate::net::hide(url)
                )))
            }
        };
        let v = serde_json::from_str(&text).unwrap_or(Value::Null);
        Ok((code, v))
    }

    pub fn program(&self) -> &File {
        &self.file
    }

    /// A file of another server's, whole.
    fn fetch(&self, url: &str, headers: &[(&str, String)]) -> Result<Vec<u8>, String> {
        crate::net::guard(url, crate::net::carries_a_key(headers))?;
        let agent = self.agent_for(url)?;
        let mut req = agent.get(url).timeout(Duration::from_secs(120));
        for (k, v) in headers {
            req = req.set(k, v);
        }
        let shown = crate::net::hide(url);
        let got = req
            .call()
            .map_err(|e| crate::redact::text(&format!("{shown}: {e}")))?;
        crate::media::bytes_of(&shown, got)
    }

    /// A whole task handed to a workflow another engine exposes
    /// (`provider: remote`), over the endpoint contract: the run is begun
    /// under a key, so that asking twice begins it once, and followed until
    /// it ends. What it answers is the task's result, checked here like any
    /// other. The agent's inputs are the workflow's, by name; an input of
    /// the workflow named `goal` is given the task itself, as it would be
    /// put to a model.
    ///
    /// Or to an agent of another kind, whose card says it speaks
    /// Agent2Agent (`a2a/client.rs`).
    fn remote(&self, req: &TurnRequest) -> Result<Turn, String> {
        let a = req.agent;
        let url = a.url.as_deref().unwrap_or("").trim_end_matches('/');
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(match &a.url_var {
                Some(var) => format!(
                    "its `url` is what `{var}` holds, and `{var}` is not set to an http(s) address"
                ),
                None => format!("its `url` is an http(s) address, and \"{url}\" is not one"),
            });
        }
        let hosted = a.hosted();
        let its_own = |n: &str| hosted || n == "submit" || req.asked.is_some_and(|q| q.tool == n);
        if let Some(extra) = req.tools.iter().find(|t| !its_own(&t.name)) {
            return Err(format!(
                "it is a remote agent and works with its own tools: `{}` cannot be handed over",
                extra.name
            ));
        }
        let out = req
            .tools
            .iter()
            .find(|t| t.name == "submit")
            .and_then(|t| t.schema["required"][0].as_str())
            .ok_or("a remote agent hands in a result and is asked for nothing else")?
            .to_string();
        let lets_in = self.lets_in(a)?;
        let mut headers = lets_in.clone();
        if let (Some(var), true) = (&a.key, headers.is_empty()) {
            return Err(format!("its key `{var}` is not set"));
        }
        headers.extend(beside(a)?);
        // What the other side takes, as it says itself.
        let known = self.cards.lock().ok().and_then(|c| c.get(url).cloned());
        let card = match known {
            Some(card) => card,
            None if hosted => Value::Null,
            None => {
                let (code, card) = self.get_json(url, &headers, Duration::from_secs(30))?;
                let card = if card["contract"] == crate::endpoint::CONTRACT {
                    card
                } else if let Some(card) = crate::a2a::client::find(self, url, &headers, &card) {
                    card
                } else if code == 401 || code == 403 {
                    return Err(format!(
                        "{url} does not let it in (HTTP {code}): see the agent's `{}`",
                        (a.door.iter().find_map(|d| d.way_in())).map_or("key", |(w, _)| w)
                    ));
                } else {
                    return Err(format!(
                        "{url} is not a workflow a Leash server exposes (HTTP {code}, no card of `{}`), nor an agent that speaks Agent2Agent (no card at {url}/{})",
                        crate::endpoint::CONTRACT,
                        crate::a2a::CARD
                    ));
                };
                if let Ok(mut cards) = self.cards.lock() {
                    cards.insert(url.to_string(), card.clone());
                }
                card
            }
        };
        // The task as a model would be put it, without the engine's own
        // words about how a model hands in.
        let the_task = || {
            let how = format!(
                "\n\nWhen `{out}` is ready, call `submit` with it. Nothing else counts as finishing."
            );
            let mut told = vec![];
            if !req.system.trim().is_empty() {
                told.push(req.system.trim().to_string());
            }
            for m in req.messages {
                match m {
                    // Another program is handed one text: who said what is
                    // said in it.
                    Msg::Earlier { agent, text, calls } => {
                        let text = crate::history::whole(text, calls);
                        told.push(match agent {
                            true => format!("Before this, you answered:\n{text}"),
                            false => format!("Before this, the user said:\n{text}"),
                        })
                    }
                    Msg::User(t) => told.push(
                        t.replace(&how, "")
                            .replace("\n\nWhat you can read:\n{}", ""),
                    ),
                    Msg::ToolResults(rs) => {
                        for r in rs.iter().filter(|r| r.is_error) {
                            told.push(format!("Your last result was refused: {}", r.content));
                        }
                    }
                    Msg::Assistant { .. } => {}
                }
            }
            told.join("\n\n")
        };
        if hosted {
            return hosted::turn(self, req, url, &headers, &the_task(), &out);
        }
        // Begun under a name of its own: a process that died while it
        // waited asks again and finds the run it had begun.
        use sha2::{Digest, Sha256};
        let key: String = Sha256::digest(format!("{}:{}", a.name, req.key))
            .iter()
            .take(16)
            .map(|b| format!("{b:02x}"))
            .collect();
        if card["contract"] != crate::endpoint::CONTRACT {
            let held = key_of(&a.key, "");
            return crate::a2a::client::hand_over(
                self,
                req,
                url,
                &card,
                (held.as_deref(), &lets_in),
                &the_task(),
                &out,
                &key,
            );
        }
        if req.conversation.is_some() {
            return Err(format!(
                "{url} is a workflow of another Leash program, and each task begins a run of its own there: it goes on in no conversation (`conversation:`). What was said before is given to it as one of its inputs"
            ));
        }
        let takes: Vec<&String> = card["input"]["properties"]
            .as_object()
            .map(|m| m.keys().collect())
            .unwrap_or_default();
        // Between two answers: never held longer than a few seconds, for it
        // looks whether its own run was told to stop.
        let hold = (card["wait_ms"].as_u64().unwrap_or(30_000) / 1000).clamp(1, 5);
        let went_on = crate::questions::answer(req.messages, req.asked);
        let mut inputs = serde_json::Map::new();
        for (name, value) in req.given.as_object().into_iter().flatten() {
            if went_on.is_some() {
                break;
            }
            if !takes.contains(&name) {
                let known: Vec<&str> = takes.iter().map(|s| s.as_str()).collect();
                return Err(format!(
                    "it is given `{name}`, which {url} does not take (it takes: {})",
                    known.join(", ")
                ));
            }
            // A file goes whole: its path says nothing over there.
            let ty = a.params.iter().find(|p| p.name == *name).map(|p| &p.ty);
            let taken = &card["input"]["properties"][name.as_str()];
            let value = match ty {
                Some(ty) if crate::sent::takes_files(taken) => {
                    crate::sent::to_send(value, ty, &self.file)
                        .map_err(|m| format!("`{name}`: {m}"))?
                }
                _ => value.clone(),
            };
            inputs.insert(name.clone(), value);
        }
        if takes.iter().any(|t| *t == "goal") && !inputs.contains_key("goal") {
            inputs.insert("goal".into(), Value::String(the_task()));
        }
        let limit = Duration::from_millis(
            a.timeout
                .as_deref()
                .and_then(crate::expr::fine_ms)
                .unwrap_or(600_000) as u64,
        );
        let began = std::time::Instant::now();
        let post = |at: &str, headers: &[(&str, String)], body: &Value| {
            let reply =
                self.post_within(at, headers, body, Some(Duration::from_secs(hold + 30)))?;
            let v: Value = serde_json::from_str(&reply.body)
                .map_err(|e| format!("{}: not JSON ({e})", crate::net::hide(url)))?;
            Ok::<_, String>((v, reply.body))
        };
        let (mut view, body) = match &went_on {
            // The run that asked: looked at first, for whoever died after it
            // had answered would answer again.
            Some((raw, _)) => {
                let at = format!("{url}/runs/{}", crate::expr::text(&raw["run"]));
                let (_, v) = self.get_json(&at, &headers, Duration::from_secs(30))?;
                let said = v.to_string();
                (v, said)
            }
            None => {
                let mut sent = headers.clone();
                sent.push(("idempotency-key", key));
                post(
                    &format!("{url}?wait={hold}"),
                    &sent,
                    &json!({"inputs": inputs}),
                )?
            }
        };
        let id = view["id"]
            .as_str()
            .ok_or_else(|| {
                format!(
                    "{url} began no run: {}",
                    body.chars().take(200).collect::<String>()
                )
            })?
            .to_string();
        // The run on the other side is let go of when this side stops
        // waiting for it, whatever the reason: it is not left to work, and
        // to spend, for a caller that is gone. A server that has no such
        // call (an older one) is asked in vain, and nothing is made of it.
        let let_go = |why: &str| {
            if card["calls"]["cancel"].is_null() {
                return;
            }
            let _ = self.post_within(
                &format!("{url}/runs/{id}/cancel"),
                &headers,
                &json!({"reason": why}),
                Some(Duration::from_secs(10)),
            );
        };
        let mut answered = None;
        if let Some((raw, answer)) = went_on {
            let same = |a: &&Value| a["ask"] == raw["ask"] && a["n"] == raw["n"];
            let open = view["asks"].as_array().cloned().unwrap_or_default();
            if let Some(ask) = open.iter().find(same) {
                let answer = answer.map_err(|why| {
                    let_go("its caller could not answer what it asks");
                    format!(
                        "what the run it began at {url} ({id}) asks could not be answered: {why}"
                    )
                })?;
                let said = crate::a2a::answered(
                    std::slice::from_ref(ask),
                    &json!({"parts": [{"text": answer}]}),
                )
                .map_err(|f| {
                    let_go("its caller's answer is none it takes");
                    format!(
                        "the run it began at {url} ({id}) asks its caller \"{}\", and was answered \"{}\": {}",
                        crate::expr::text(&ask["message"]),
                        crate::expr::short(&json!(answer), 200),
                        f.why
                    )
                })?;
                post(&format!("{url}/runs/{id}/answers"), &headers, &said)?;
                answered = Some((ask["ask"].clone(), ask["n"].clone()));
                let at = format!("{url}/runs/{id}?wait={hold}");
                view = (self.get_json(&at, &headers, Duration::from_secs(hold + 30))?).1;
            }
        }
        let heard = |ask: &Value| {
            let its = Some((ask["ask"].clone(), ask["n"].clone()));
            answered.is_some() && its == answered
        };
        loop {
            match view["state"].as_str().unwrap_or("") {
                "done" => break,
                "failed" => {
                    return Err(format!(
                        "the run it began at {url} ({id}) failed: {}",
                        crate::expr::text(&view["error"])
                    ))
                }
                "cancelled" => {
                    let by = view["cancelled"]["by"].as_str().unwrap_or("");
                    let why = view["cancelled"]["reason"].as_str().unwrap_or("");
                    return Err(format!(
                        "the run it began at {url} ({id}) was stopped there{}{}",
                        if by.is_empty() {
                            String::new()
                        } else {
                            format!(" by {by}")
                        },
                        if why.is_empty() {
                            String::new()
                        } else {
                            format!(": {why}")
                        },
                    ));
                }
                // It asks whoever called it, and a task has nobody to
                // answer: waiting would only be waiting for the end.
                // Answered a moment ago, and not read there yet.
                "waiting" if heard(&view["asks"][0]) => {}
                "waiting" if view["asks"].as_array().is_some_and(|a| !a.is_empty()) => {
                    if let Some(by) = req.asked {
                        if let Some(why) = crate::questions::too_many(req.messages, by) {
                            let_go("it asks its caller too much");
                            return Err(format!("the run it began at {url} ({id}) {why}"));
                        }
                        let ask = &view["asks"][0];
                        let said = crate::a2a::question(ask);
                        let named = crate::expr::text(&ask["ask"]);
                        let raw =
                            json!({"endpoint": url, "run": id, "ask": ask["ask"], "n": ask["n"]});
                        return Ok(crate::questions::turn(
                            by,
                            said[0]["text"].as_str().unwrap_or(""),
                            crate::a2a::words(ask),
                            &format!("{id}-{named}-{}", ask["n"]),
                            raw,
                        ));
                    }
                    let asked = crate::expr::text(&view["asks"][0]["message"]);
                    let_go(
                        "its caller is a task of another program, which cannot answer what it asks",
                    );
                    return Err(format!(
                        "the run it began at {url} ({id}) asks its caller \"{asked}\", and this task says nobody who answers: `questions: reply`, a workflow of the program (the run was told to stop)"
                    ));
                }
                _ => {}
            }
            // This side was told to stop: so is the other.
            if let Some(who) = req.halt.asked() {
                let_go(&format!("the run that asked for it was {}", who.told()));
                return Err(format!(
                    "the run it began at {url} ({id}) was told to stop, as this one was"
                ));
            }
            if let Some(why) = crate::quiet::overdue() {
                let_go("its caller stopped waiting: the time it had for this was over");
                return Err(format!("{} ({id}): {why}", crate::net::hide(url)));
            }
            if began.elapsed() >= limit {
                let waited = a.timeout.as_deref().unwrap_or("10m");
                let_go(&format!(
                    "its caller waited {waited} for it and stopped waiting"
                ));
                return Err(format!(
                    "the run it began at {url} ({id}) was still {} after {waited}: it was told to stop",
                    view["state"].as_str().unwrap_or("running"),
                ));
            }
            let left = limit
                .saturating_sub(began.elapsed())
                .as_secs()
                .clamp(1, hold);
            // (It holds the question so long itself: a silence is counted
            // from there.)
            let more = crate::quiet::limit().map_or(30_000, |q| q.as_millis() as u64);
            let (code, next) = crate::quiet::looked(
                began + limit,
                || {
                    self.get_json(
                        &format!("{url}/runs/{id}?wait={left}"),
                        &headers,
                        Duration::from_millis(left * 1000 + more),
                    )
                },
                // No answer at all: one that says no is heard.
                |_| true,
            )?;
            if next["state"].is_null() {
                return Err(format!(
                    "{url} no longer knows the run it began ({id}, HTTP {code})"
                ));
            }
            // A run that waits on a person of its own side is waited for,
            // without asking the server again at once.
            if next["state"] == "waiting" {
                std::thread::sleep(
                    Duration::from_secs(1).min(limit.saturating_sub(began.elapsed())),
                );
            }
            view = next;
        }
        // The files it gives are fetched, and are this side's from then on.
        let mut result = view["result"].clone();
        if crate::sent::holds_a_file(req.wants, &self.file) {
            let origin = crate::a2a::client::origin(url);
            for f in view["files"].as_array().into_iter().flatten() {
                let (Some(name), Some(href)) = (f["name"].as_str(), f["href"].as_str()) else {
                    continue;
                };
                if !crate::sent::says(&result, href) {
                    continue;
                }
                let bytes = self.fetch(&format!("{origin}{href}"), &headers)?;
                let kept = crate::seen::keep(self.file.root.as_deref(), name, &bytes, "")?;
                result = crate::sent::renamed(&result, href, &kept);
            }
        }
        Ok(Turn {
            text: String::new(),
            calls: vec![ToolCall {
                id: id.clone(),
                name: "submit".into(),
                args: json!({out: result}),
            }],
            input_tokens: view["usage"]["input_tokens"].as_u64().unwrap_or(0),
            output_tokens: view["usage"]["output_tokens"].as_u64().unwrap_or(0),
            raw: json!({"endpoint": url, "run": id}),
            ..Default::default()
        })
    }

    // ---- tools: MCP over HTTP ----

    /// One MCP call. A server that no longer knows our session (it was
    /// restarted, or our greeting never reached it) is greeted again, once.
    /// The tools an MCP server lists, as it lists them.
    pub fn listed(&mut self, set: &str) -> Result<Vec<Value>, String> {
        self.pages(set, "tools/list", "tools")
    }

    /// What an MCP server gives by its address, as it lists it: resources,
    /// then the templates of addresses to fill in. Many give none, and some
    /// do not know the question: that is none too.
    pub fn given(&mut self, set: &str) -> Vec<Value> {
        let mut all = self
            .pages(set, "resources/list", "resources")
            .unwrap_or_default();
        all.extend(
            self.pages(set, "resources/templates/list", "resourceTemplates")
                .unwrap_or_default(),
        );
        all
    }

    /// The prompts of an MCP server, as it lists them: none, of most.
    pub fn prompts(&mut self, set: &str) -> Vec<Value> {
        self.pages(set, "prompts/list", "prompts")
            .unwrap_or_default()
    }

    /// A list a server gives, which it may give a page at a time.
    fn pages(&mut self, set: &str, method: &str, of: &str) -> Result<Vec<Value>, String> {
        let mut all = vec![];
        let mut cursor: Option<String> = None;
        for _ in 0..50 {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let list = self.rpc(set, method, params)?;
            all.extend(list[of].as_array().cloned().unwrap_or_default());
            cursor = list["nextCursor"].as_str().map(str::to_string);
            if cursor.is_none() {
                break;
            }
        }
        Ok(all)
    }

    /// Keeps a listing as what this host knows of a set's tools: a run then
    /// describes them from the very answer that was checked against the
    /// lock, and does not ask the server a second time.
    pub fn keep(&mut self, set: &str, listed: &[Value]) {
        // A tool is known by the program's name for it (`"notion-fetch" as
        // notion_fetch`): that is the name an agent is offered and calls.
        let ep = self.tools.get(set);
        let specs = listed
            .iter()
            .map(spec_of)
            .filter_map(|mut s| {
                if let Some(ep) = ep {
                    s.name = ep.program_name(&s.name)?.to_string();
                }
                Some(s)
            })
            .collect();
        self.specs.insert(set.to_string(), specs);
    }

    /// One call to a server started on this machine; started at the first.
    fn rpc_stdio(
        &mut self,
        set: &str,
        command: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        let ep = self
            .tools
            .get(set)
            .ok_or_else(|| format!("no tool set `{set}`"))?
            .clone();
        let limit = call_limit(&ep);
        let server = {
            let mut all = self
                .stdio
                .lock()
                .map_err(|_| "a tool server failed".to_string())?;
            let dead = all
                .get(set)
                .is_some_and(|s| s.lock().map(|mut s| !s.alive()).unwrap_or(true));
            if dead {
                all.remove(set);
            }
            if let Some(s) = all.get(set) {
                s.clone()
            } else {
                let base = self.file.root.clone().unwrap_or_default();
                let root = ep.root.as_deref().unwrap_or(".");
                if crate::machine::arguments_in(&json!({ "args": [root] }), Some(&base)).is_err() {
                    return Err(format!(
                        "`tools {set}`: its `root` goes through a link; give a folder of the program's directory"
                    ));
                }
                let s =
                    std::sync::Arc::new(std::sync::Mutex::new(crate::mcp_stdio::Server::start(
                        set,
                        command,
                        &ep.args,
                        &ep.env,
                        &ep.env_set,
                        &ep.speaks,
                        &base.join(root),
                        limit.max(Duration::from_secs(60)),
                    )?));
                all.insert(set.to_string(), s.clone());
                s
            }
        };
        let mut s = server
            .lock()
            .map_err(|_| "a tool server failed".to_string())?;
        s.request(method, params, limit)
    }

    /// One call to a tool of an MCP server, by the server's name for it.
    fn mcp(
        &mut self,
        set: &str,
        name: &str,
        remote: &str,
        args: &Value,
        key: &str,
        purse: Option<&crate::x402::Purse>,
    ) -> Result<Value, String> {
        // Where MCP carries what is about the call and not part of it: the
        // run and step that made it, so that a server which charges or
        // audits its calls knows whose they are, and the key that makes a
        // second sending of it the same call.
        let mut params = json!({"name": remote, "arguments": args, "_meta": {"leash": self.from}});
        if !key.is_empty() {
            params["_meta"]["idempotencyKey"] = json!(key);
        }
        // A server that says how far it has got is not silent.
        if crate::quiet::limit().is_some() {
            params["_meta"]["progressToken"] = json!(format!("leash-{}", self.next_id + 1));
        }
        let mut r = self.tool_call(set, &mut params)?;
        // The server asks to be paid for this call: it is made again, paid.
        if let Some(terms) = crate::x402::from_result(&r) {
            let ep = self.tools.get(set).cloned().unwrap_or_default();
            params["_meta"]["x402/payment"] = self.pay(&ep, purse, &terms, key)?;
            r = self.tool_call(set, &mut params)?;
            let answer = Some(&r["_meta"]["x402/payment-response"]).filter(|a| a.is_object());
            self.settled(answer);
            let again = crate::x402::from_result(&r);
            if again.is_some() {
                return Err(format!(
                    "HTTP 402 from {set}: {}",
                    crate::x402::refusal(answer, again.as_ref())
                ));
            }
        }
        let text: Vec<&str> = r["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["text"].as_str())
            .collect();
        if r["isError"] == true {
            return Err(text.join("\n"));
        }
        // A server built on the official SDKs wraps a tool that returns a
        // plain value as `{"result": value}`: the value is what the tool said.
        match &r["structuredContent"] {
            Value::Null => {}
            Value::Object(m) if m.len() == 1 && m.contains_key("result") => {
                return Ok(m["result"].clone())
            }
            other => return Ok(other.clone()),
        }
        // A picture, a recording or a file in the answer is kept under
        // `out/files/`: the answer names it by its path, and the agent that
        // called the tool is shown it.
        let root = self.file.root.clone();
        let files = crate::seen::mcp_parts(&r["content"], root.as_deref(), name)?;
        let words = text.join("\n");
        Ok(match (files.len(), words.trim().is_empty()) {
            (0, _) => Value::String(words),
            (1, true) => Value::String(files[0].clone()),
            (_, true) => json!(files),
            _ => json!({"text": words, "files": files}),
        })
    }

    /// What an MCP server gives by its address (`resource "docs://{name}"`):
    /// a text, or a file, kept under `out/files/`. A server may give several
    /// at one address: a contract that answers a list has each of them.
    fn resource(&mut self, set: &str, tool: &ApiTool, args: &Value) -> Result<Value, String> {
        let uri = filled(tool, &mut args.as_object().cloned().unwrap_or_default())?;
        let mut params = json!({"uri": uri, "_meta": {"leash": self.from}});
        let r = self
            .answered(set, "resources/read", &mut params)
            .map_err(|m| match m.contains(&uri) {
                true => m,
                false => format!("{m} ({uri})"),
            })?;
        let root = self.file.root.clone();
        let mut all = vec![];
        for c in r["contents"].as_array().into_iter().flatten() {
            let mime = c["mimeType"].as_str().unwrap_or("");
            all.push(match (c["text"].as_str(), c["blob"].as_str()) {
                (Some(t), _) => t.to_string(),
                (None, Some(data)) => {
                    let bytes = crate::media::decode64(data)
                        .map_err(|e| format!("{set}: what is at {uri} is {e}"))?;
                    crate::seen::keep(root.as_deref(), &tool.name, &bytes, mime)?
                }
                (None, None) => continue,
            });
        }
        // One text may be a list itself, written in JSON.
        let list = |t: &String| matches!(serde_json::from_str(t), Ok(Value::Array(_)));
        Ok(match (&all[..], &tool.output) {
            ([], _) => return Err(format!("{set}: nothing is at {uri}")),
            ([one], Some(Type::List(_))) if list(one) => json!(one),
            (_, Some(Type::List(of))) => {
                let one = |t: String| crate::expr::conform_answer(&json!(t), of, &self.file);
                Value::Array(all.into_iter().map(one).collect::<Result<_, _>>()?)
            }
            _ => json!(all.join("\n\n")),
        })
    }

    /// What an MCP server lists, each as it says it.
    fn list(&mut self, set: &str, what: &str) -> Result<Value, String> {
        let (method, of) = match what {
            "templates" => ("resources/templates/list".to_string(), "resourceTemplates"),
            what => (format!("{what}/list"), what),
        };
        self.pages(set, &method, of).map(Value::Array)
    }

    /// A prompt of an MCP server (`prompt "greet"`), filled in with what the
    /// tool is given: its words, for a contract that answers a text; each
    /// message of it, with who says it, for one that answers a list; and
    /// both with what it is for, for any other.
    fn prompt(&mut self, set: &str, tool: &ApiTool, args: &Value) -> Result<Value, String> {
        let args = tool.whole.as_ref().map_or(args, |whole| &args[whole]);
        let given: serde_json::Map<String, Value> = (args.as_object().into_iter().flatten())
            .filter(|(_, v)| !v.is_null())
            .map(|(k, v)| {
                let name = tool.sent(k).map_or(k.as_str(), |(_, called)| called);
                (name.to_string(), json!(crate::expr::text(v)))
            })
            .collect();
        let mut params =
            json!({"name": tool.path, "arguments": given, "_meta": {"leash": self.from}});
        let r = self.answered(set, "prompts/get", &mut params)?;
        let root = self.file.root.clone();
        let mut all = vec![];
        for m in r["messages"].as_array().into_iter().flatten() {
            let part = &m["content"];
            let files = crate::seen::mcp_parts(&json!([part]), root.as_deref(), &tool.name)?;
            let text = (part["text"].as_str())
                .or(part["resource"]["text"].as_str())
                .or(part["uri"].as_str())
                .or(files.first().map(String::as_str))
                .unwrap_or("");
            let mut one = json!({"role": m["role"], "text": text});
            if let Some(f) = files.first() {
                one["file"] = json!(f);
            }
            all.push(one);
        }
        let words =
            |all: &[Value]| -> Vec<Value> { all.iter().map(|m| m["text"].clone()).collect() };
        Ok(match tool.output.as_ref().map(|t| self.file.solid(t)) {
            None | Some(Type::Text) => {
                let words = words(&all);
                let words: Vec<&str> = words.iter().filter_map(Value::as_str).collect();
                json!(words.join("\n\n"))
            }
            Some(Type::List(of)) if *self.file.solid(of) == Type::Text => json!(words(&all)),
            Some(Type::List(_)) => Value::Array(all),
            _ => json!({"description": r["description"], "messages": all}),
        })
    }

    fn tool_call(&mut self, set: &str, params: &mut Value) -> Result<Value, String> {
        self.answered(set, "tools/call", params)
    }

    /// A tool called (or a resource or a prompt read), and called again while the server,
    /// which keeps nothing, asks to be reminded of where it was. What it asks
    /// of a person has nobody to answer it here.
    fn answered(&mut self, set: &str, method: &str, params: &mut Value) -> Result<Value, String> {
        for go in 0u64.. {
            let r = self.rpc(set, method, params.clone())?;
            let state = r["requestState"].as_str();
            match r["resultType"].as_str() {
                None | Some("complete") => return Ok(r),
                Some("input_required") => {
                    let asks: Vec<&str> = r["inputRequests"]
                        .as_object()
                        .into_iter()
                        .flatten()
                        .map(|(_, a)| a["params"]["message"].as_str().or(a["method"].as_str()))
                        .map(|m| m.unwrap_or("something"))
                        .collect();
                    if !asks.is_empty() {
                        return Err(format!(
                            "{set}: the tool asks its caller, and a run has nobody to answer for it: {}. What a person decides is an `ask` of the program, given to the tool as an input",
                            asks.join("; ")
                        ));
                    }
                    let Some(state) = state.filter(|_| go < 5) else {
                        return Err(format!("{set}: the tool never came to an answer"));
                    };
                    params["requestState"] = json!(state);
                    self.nap(go);
                }
                Some(other) => {
                    return Err(format!(
                        "{set}: the tool answered with `{other}`, which this client did not say it takes"
                    ))
                }
            }
        }
        unreachable!()
    }

    /// One call to a shop (`ucp:`): with who buys and the call's key, and a
    /// checkout completed only for what was agreed.
    fn shop(
        &mut self,
        set: &str,
        name: &str,
        remote: &str,
        profile: &str,
        args: &Value,
        key: &str,
    ) -> Result<Value, String> {
        let mut args = args.clone();
        let mandate = self.tools.get(set).and_then(|e| e.mandate.clone());
        // Good for the one call it was told of.
        let yes = std::mem::take(&mut self.yes);
        let mut signed = None;
        if remote == crate::ucp::COMPLETE {
            let mut own = |input: &str| {
                args.as_object_mut()
                    .and_then(|m| m.shift_remove(input))
                    .unwrap_or(Value::Null)
            };
            let agreed = crate::money::Money::read(&own(crate::ucp::TOTAL))?;
            let shown = match &mandate {
                Some(_) => own(crate::ap2::TERMS),
                None => Value::Null,
            };
            if mandate.is_some() && yes.as_array().is_none_or(Vec::is_empty) {
                return Err(crate::ap2::NOBODY.into());
            }
            let asked = crate::ucp::stamped(&json!({"id": args["id"]}), profile, "");
            let mut now = self.mcp(set, name, crate::ucp::GET, &asked, "", None)?;
            if let Some(why) = crate::ucp::refused(&now) {
                return Err(why);
            }
            if crate::ucp::ready(&now, &agreed)? == crate::ucp::Ready::Placed {
                if let Some((_, _, proof)) = self.proofs.get(key) {
                    with_proof(&mut now, proof);
                }
                return Ok(now);
            }
            if let Some(m) = &mandate {
                let of = |why: String| format!("nothing was paid: {why}");
                let jwt = self.of_the_shop(m, &now).map_err(of)?;
                if !shown["line_items"].is_array() {
                    return Err(of(
                        "`terms` shows no `line_items`: whoever approves sees what is bought"
                            .into(),
                    ));
                }
                if let Some(why) = crate::ap2::differs(&shown, &now, "") {
                    return Err(of(format!(
                        "what was approved is not what the shop sells now: {why}"
                    )));
                }
                let kept = self.proofs.get(key).filter(|(of, _, _)| *of == jwt);
                let (with, proof) = match kept.cloned() {
                    Some((_, with, proof)) => (with, proof),
                    None => {
                        let p = self.prove(set, m, profile, (&now, &jwt), &agreed, &args, &yes)?;
                        let proof = json!({"record": p.record, "checkout_mandate": p.checkout_mandate,
                            "payment_mandate": p.payment_mandate});
                        let made = (jwt, p.args.clone(), proof.clone());
                        self.proofs.insert(key.to_string(), made);
                        (p.args, proof)
                    }
                };
                args = with;
                signed = Some(proof);
            }
        }
        let sent = crate::ucp::stamped(&args, profile, key);
        let answer = self.mcp(set, name, remote, &sent, key, None);
        if let Some(proof) = &signed {
            let mut record = proof["record"].clone();
            record["state"] = json!(match &answer {
                Ok(v) if crate::ucp::refused(v).is_none() => "taken",
                Ok(_) => "refused",
                Err(_) => "unknown",
            });
            self.signed = Some(record);
        }
        let mut answer = answer?;
        if let Some(why) = crate::ucp::refused(&answer) {
            return Err(why);
        }
        match (&signed, &mandate) {
            (Some(proof), _) => with_proof(&mut answer, proof),
            // What a person will be shown is the shop's, or is not shown.
            (None, Some(m)) if remote.ends_with("_checkout") && remote != "cancel_checkout" => {
                self.of_the_shop(m, &answer)?;
            }
            _ => {}
        }
        Ok(answer)
    }

    /// Checks that a checkout is signed by the shop, with a key its profile
    /// lists: read once and kept a while, and read again for a key that is
    /// not among those kept.
    fn of_the_shop(&mut self, m: &crate::ast::Mandate, checkout: &Value) -> Result<String, String> {
        const KEPT: Duration = Duration::from_secs(300);
        let kept = self.shop_keys.get(&m.shop);
        let fresh = kept.filter(|(at, _)| at.elapsed() < KEPT).cloned();
        if let Some((_, keys)) = fresh {
            match crate::ap2::signed_checkout(checkout, &keys) {
                Err(crate::ap2::Unsigned::NoKey(_)) => {}
                other => return other.map_err(|e| not_the_shops(e.why())),
            }
        }
        let shown = crate::net::hide(&m.shop);
        let profile = match self.get_json(&m.shop, &[], Duration::from_secs(30))? {
            (200, v) if v.is_object() => v,
            (200, _) => return Err(format!("{shown}: the shop's profile is not JSON")),
            (code, _) => return Err(format!("HTTP {code} from {shown}: the shop's profile, which lists its keys, could not be read")),
        };
        let keys = crate::ap2::keys_of(&profile);
        self.shop_keys
            .insert(m.shop.clone(), (std::time::Instant::now(), keys.clone()));
        crate::ap2::signed_checkout(checkout, &keys).map_err(|e| not_the_shops(e.why()))
    }

    /// Signs that the people of `yes` agreed to a purchase.
    #[allow(clippy::too_many_arguments)]
    fn prove(
        &self,
        set: &str,
        m: &crate::ast::Mandate,
        profile: &str,
        checkout: (&Value, &str),
        total: &crate::money::Money,
        args: &Value,
        yes: &Value,
    ) -> Result<crate::ap2::Proof, String> {
        let ep = &self.tools[set];
        let key = self
            .own_key(ep, &m.key.var, m.key.per_tenant)?
            .ok_or_else(|| {
                format!(
                    "nothing was paid: `{set}` signs with {}, which is not set",
                    m.key.var
                )
            })?;
        let signer = crate::ap2::Signer::read(&key, &m.key.var, &m.kid, profile)?;
        let payee = crate::ap2::Payee {
            name: m.payee.clone(),
            shop: m.shop.clone(),
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        crate::ap2::prove(&signer, &payee, checkout, total, args, yes, now)
    }

    fn rpc(&mut self, set: &str, method: &str, params: Value) -> Result<Value, String> {
        let said = self.tools.get(set).and_then(|e| e.tries);
        let _tries = said.map(|n| crate::quiet::Tries::of(Some(n)));
        let _door = self.tools.get(set).map(Door::signs);
        match self.rpc_once(set, method, params.clone()) {
            Err(e) if e.contains("HTTP 404 ") || e.contains("HTTP 400 ") => {
                self.talks.remove(set);
                let kept = self.sessions.remove(set).unwrap_or_default();
                if kept.iter().any(|(name, _)| *name == "mcp-session-id") {
                    // A session it no longer knows: another is begun.
                    match self.rpc_once(set, method, params.clone()) {
                        Err(e) if e.contains("HTTP 404 ") || e.contains("HTTP 400 ") => {}
                        done => return done,
                    }
                    self.sessions.remove(set);
                }
                // Or it is not, or no more, of the kind it was taken for.
                let url = self.tools.get(set).and_then(|e| e.url.as_ref());
                if let (Some(url), Ok(mut kinds)) = (url, ALONE.lock()) {
                    kinds.remove(url);
                }
                self.rpc_once(set, method, params)
            }
            Err(e) if e.contains("HTTP 401 ") => {
                let ep = self.tools.get(set).filter(|e| e.oauth.is_some()).cloned();
                match ep.map(|ep| (self.key_for(&ep), ep)) {
                    Some((Ok(Some(k)), ep)) if self.signed_out(&ep, &k) => {
                        self.sessions.remove(set);
                        self.talks.remove(set);
                        self.rpc_once(set, method, params)
                    }
                    _ => Err(e),
                }
            }
            Err(e) if e.contains("HTTP 403 ") => {
                let lacks = std::mem::take(&mut *self.lacks.borrow_mut());
                if let Some(ep) = self.tools.get(set) {
                    self.wants_more(ep, &lacks);
                }
                Err(e)
            }
            other => other,
        }
    }

    fn rpc_once(&mut self, set: &str, method: &str, params: Value) -> Result<Value, String> {
        let ep = self
            .tools
            .get(set)
            .ok_or_else(|| format!("no tool set `{set}`"))?;
        if let Some(command) = ep.command.clone() {
            return self.rpc_stdio(set, &command, method, params);
        }
        let url = ep
            .url
            .clone()
            .ok_or_else(|| format!("tools `{set}` has no `url`"))?;
        let limit = Some(call_limit(ep));
        let mut headers = vec![("accept", "application/json, text/event-stream".to_string())];
        if let Some(k) = self.key_for(ep)? {
            headers.push(("authorization", carried(ep, &k)));
        }
        // Theirs, held: the sessions are written to while they are sent.
        let (fixed, speaks) = (ep.headers.clone(), ep.speaks.clone());
        headers
            .extend((fixed.iter()).map(|h| (h.name.as_str(), h.text.clone().unwrap_or_default())));
        if let Some(talk) = self.talking(set, &url, &headers, limit)? {
            return self.rpc_said(set, &url, &talk, &headers, method, params, limit);
        }
        if !self.sessions.contains_key(set) {
            let alone = match speaks.known() {
                Some(known) => Ok(known),
                None => self.stands_alone(&url, &headers, &speaks),
            };
            if alone.map_err(|m| format!("{set}: {m}"))? {
                return self.rpc_alone(set, &url, headers, method, params, limit);
            }
            // Greet the server once. One that needs no greeting just errors here.
            self.sessions.insert(set.to_string(), vec![]);
            let hello = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize",
                "params": speaks.greeting()});
            let greeted = self.post_within(&url, &headers, &hello, limit);
            if greeted.as_ref().is_err_and(|e| not_asked_so(e)) {
                // One that answers on a stream, as they did at first?
                let within = Duration::from_secs(10);
                if let Ok(talk) = self.open_stream(&url, &headers, within) {
                    if let Ok(mut all) = STREAMED.lock() {
                        all.insert(url.clone());
                    }
                    self.sessions.remove(set);
                    let talk = self.greeted_on(set, &url, talk, &headers, limit)?;
                    return self.rpc_said(set, &url, &talk, &headers, method, params, limit);
                }
            }
            if let Ok(r) = greeted {
                let answer = r.message(&url).unwrap_or_default();
                if let Err(m) = speaks.held(&answer) {
                    self.sessions.remove(set);
                    return Err(format!("{set}: {m}"));
                }
                let version = answer["result"]["protocolVersion"]
                    .as_str()
                    .map(|v| ("mcp-protocol-version", v.to_string()));
                let kept: Vec<_> = r
                    .session
                    .map(|s| ("mcp-session-id", s))
                    .into_iter()
                    .chain(version)
                    .collect();
                let mut h = headers.clone();
                h.extend(kept.iter().cloned());
                let _ = self.post_within(
                    &url,
                    &h,
                    &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
                    limit,
                );
                self.sessions.insert(set.to_string(), kept);
            }
        }
        headers.extend(self.sessions.get(set).into_iter().flatten().cloned());
        self.next_id += 1;
        let body =
            json!({"jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params});
        let r = self.post_within(&url, &headers, &body, limit)?;
        let v = r.message(&url)?;
        if let Some(e) = v.get("error") {
            return Err(format!(
                "{set}: {}",
                e["message"].as_str().unwrap_or("error")
            ));
        }
        Ok(v["result"].clone())
    }

    /// Opens the stream on which a server answers that speaks as MCP was
    /// first spoken over HTTP.
    fn open_stream(
        &self,
        url: &str,
        headers: &[(&str, String)],
        limit: Duration,
    ) -> Result<crate::mcp_sse::Talk, String> {
        crate::net::guard(url, crate::net::carries_a_key(headers))?;
        // The stream outlives the call it is opened for.
        let open = Duration::from_secs(600) + limit;
        let mut req = self.agent_for(url)?.get(url).timeout(open);
        for (k, v) in headers.iter().filter(|(k, _)| *k != "accept") {
            req = req.set(k, v);
        }
        if let Some(ep) = Door::at(url) {
            req = self.signs(&ep, req, ("GET", url), &[])?;
        }
        let url_of = url.to_string();
        let opened = move || {
            let resp = req
                .set("accept", "text/event-stream")
                .call()
                .map_err(|e| crate::redact::text(&unreachable(&url_of, &e)))?;
            if let Some(why) = crate::net::redirected(&url_of, &resp) {
                return Err(why);
            }
            crate::mcp_sse::Talk::read(&url_of, resp, limit).ok_or_else(|| {
                format!(
                    "{}: its stream names no address of its own to send to",
                    crate::net::hide(&url_of)
                )
            })
        };
        // A server that takes the question and says nothing is not one.
        let (say, heard) = std::sync::mpsc::channel();
        std::thread::spawn(move || say.send(opened()));
        heard
            .recv_timeout(limit)
            .unwrap_or_else(|_| Err(format!("{}: no answer", crate::net::hide(url))))
    }

    /// The conversation with a server that is known to answer on a stream,
    /// begun and greeted. `None`: it is of another kind, or none is known.
    fn talking(
        &mut self,
        set: &str,
        url: &str,
        headers: &[(&str, String)],
        limit: Option<Duration>,
    ) -> Result<Option<std::sync::Arc<crate::mcp_sse::Talk>>, String> {
        if !STREAMED.lock().is_ok_and(|all| all.contains(url)) {
            return Ok(None);
        }
        if let Some(talk) = self.talks.get(set).filter(|t| t.stands()) {
            return Ok(Some(talk.clone()));
        }
        let within = limit.unwrap_or(Duration::from_secs(60));
        let Ok(talk) = self.open_stream(url, headers, within) else {
            // Away, or no more of that kind: it is asked again what it is.
            if let Ok(mut all) = STREAMED.lock() {
                all.remove(url);
            }
            return Ok(None);
        };
        self.greeted_on(set, url, talk, headers, limit).map(Some)
    }

    /// What the program says of how a server is spoken to.
    fn speaks(&self, set: &str) -> crate::mcp::Speaks {
        self.tools
            .get(set)
            .map(|e| e.speaks.clone())
            .unwrap_or_default()
    }

    /// Greets such a server on a stream that was opened to it, and keeps the
    /// conversation for the calls that follow.
    fn greeted_on(
        &mut self,
        set: &str,
        url: &str,
        talk: crate::mcp_sse::Talk,
        headers: &[(&str, String)],
        limit: Option<Duration>,
    ) -> Result<std::sync::Arc<crate::mcp_sse::Talk>, String> {
        let talk = std::sync::Arc::new(talk);
        let speaks = self.speaks(set);
        let hello = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": speaks.greeting()});
        let answer = self.said(url, &talk, headers, &hello, limit)?;
        speaks.held(&answer).map_err(|m| format!("{set}: {m}"))?;
        let ready = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        self.post_within(&talk.post, headers, &ready, limit)?;
        self.talks.insert(set.to_string(), talk.clone());
        Ok(talk)
    }

    /// One message of a conversation, and the answer that comes on its stream.
    fn said(
        &self,
        url: &str,
        talk: &std::sync::Arc<crate::mcp_sse::Talk>,
        headers: &[(&str, String)],
        message: &Value,
        limit: Option<Duration>,
    ) -> Result<Value, String> {
        self.post_within(&talk.post, headers, message, limit)?;
        let (id, within) = (
            message["id"].as_u64().unwrap_or(0),
            limit.unwrap_or(Duration::from_secs(60)),
        );
        let answer = match watched() {
            None => talk.answer(id, within),
            Some(w) => {
                let talk = talk.clone();
                attended(&w, move |_| talk.answer(id, within))
                    .map_err(|m| of_whom(&crate::net::hide(url), m))?
            }
        };
        answer.map_err(|m| format!("{}: {m}", crate::net::hide(url)))
    }

    #[allow(clippy::too_many_arguments)]
    fn rpc_said(
        &mut self,
        set: &str,
        url: &str,
        talk: &std::sync::Arc<crate::mcp_sse::Talk>,
        headers: &[(&str, String)],
        method: &str,
        params: Value,
        limit: Option<Duration>,
    ) -> Result<Value, String> {
        self.next_id += 1;
        let body =
            json!({"jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params});
        let v = self.said(url, talk, headers, &body, limit)?;
        match v.get("error") {
            Some(e) => Err(format!(
                "{set}: {}",
                e["message"].as_str().unwrap_or("error")
            )),
            None => Ok(v["result"].clone()),
        }
    }

    /// Whether a server keeps nothing between two requests, asked of it once.
    /// One that does not know the question is of those that are greeted.
    fn stands_alone(
        &self,
        url: &str,
        headers: &[(&str, String)],
        speaks: &crate::mcp::Speaks,
    ) -> Result<bool, String> {
        use crate::mcp;
        if let Some(known) = ALONE.lock().ok().and_then(|k| k.get(url).copied()) {
            return Ok(known);
        }
        let method = "server/discover";
        let ask = json!({"jsonrpc": "2.0", "id": method, "method": method,
            "params": speaks.alone(json!({}))});
        let mut headers = headers.to_vec();
        headers.push(("mcp-protocol-version", mcp::NOW.to_string()));
        headers.push(("mcp-method", method.to_string()));
        // It is a small question: one that hangs on it does not know it.
        let limit = Some(Duration::from_secs(10));
        let answer = match self.sent(url, &headers, &ask, limit, 1) {
            Ok(Ok(r)) => self.whole(url, r)?.message(url).unwrap_or_default(),
            Ok(Err(no))
                if (400..=501).contains(&no.code) && ![401, 408, 429].contains(&no.code) =>
            {
                serde_json::from_str(&no.text).unwrap_or_default()
            }
            // Away, busy, or not letting us in: nothing was learnt of it.
            Ok(Err(_)) => return Ok(false),
            Err(e) if e == LOST => return Err(e),
            Err(_) => return Ok(false),
        };
        let alone = mcp::stands(&answer)?;
        if let Ok(mut kinds) = ALONE.lock() {
            kinds.insert(url.to_string(), alone);
        }
        Ok(alone)
    }

    /// One request to a server that keeps nothing: it says itself which
    /// version it is in and who asks, and its headers repeat what it is for.
    fn rpc_alone(
        &mut self,
        set: &str,
        url: &str,
        mut headers: Vec<(&str, String)>,
        method: &str,
        params: Value,
        limit: Option<Duration>,
    ) -> Result<Value, String> {
        use crate::mcp;
        headers.push(("mcp-protocol-version", mcp::NOW.to_string()));
        headers.push(("mcp-method", method.to_string()));
        let tool = matches!(method, "tools/call" | "prompts/get")
            .then(|| params["name"].as_str().unwrap_or("").to_string());
        let of = match method {
            "resources/read" => params["uri"].as_str(),
            _ => tool.as_deref(),
        };
        if let Some(of) = of {
            headers.push(("mcp-name", mcp::in_header(of)));
        }
        let args = params["arguments"].clone();
        let params = self.speaks(set).alone(params);
        let mut again = false;
        loop {
            self.next_id += 1;
            let body =
                json!({"jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params});
            let known = tool
                .as_ref()
                .and_then(|t| self.repeats.get(&(set.to_string(), t.clone())));
            let repeated = known.map_or_else(Vec::new, |of| mcp::repeating(of, &args));
            let mut with = headers.clone();
            with.extend(repeated.iter().map(|(k, v)| (k.as_str(), v.clone())));
            let v = match self.sent(url, &with, &body, limit, crate::quiet::tries())? {
                Ok(r) => self.whole(url, r)?.message(url)?,
                Err(no) => {
                    let v: Value = serde_json::from_str(&no.text).unwrap_or_default();
                    match (v["error"]["code"].as_i64(), &tool) {
                        // It misses, in the headers, arguments its tools say
                        // are repeated there: read which, and ask again.
                        (Some(mcp::MISMATCH), Some(tool)) if !again => {
                            again = true;
                            let all = self.listed(set)?;
                            let schema = all
                                .iter()
                                .find(|t| t["name"] == tool.as_str())
                                .map(|t| t["inputSchema"].clone())
                                .unwrap_or_default();
                            self.repeats
                                .insert((set.to_string(), tool.clone()), mcp::repeated(&schema));
                            continue;
                        }
                        // What is wrong with the request, said in the
                        // protocol's own words: asking again changes nothing.
                        (Some(mcp::MISMATCH | -32021 | -32603..=-32600), _) => v,
                        _ => return Err(no.words(url)),
                    }
                }
            };
            if let Some(e) = v.get("error") {
                return Err(format!(
                    "{set}: {}",
                    e["message"].as_str().unwrap_or("error")
                ));
            }
            return Ok(v["result"].clone());
        }
    }
}

/// What a place answered that was sent something (`post_bytes`).
pub(crate) struct Said {
    pub code: u16,
    /// Why, where it is no yes.
    pub words: String,
    /// When it may be asked again.
    pub wait: Option<Duration>,
    /// Its `WWW-Authenticate`: how it wants to be signed in to.
    pub asks: Vec<String>,
}

/// What `Authorization` says for a set: a key or a token, or a name and a
/// password, which say themselves what they are.
fn carried(ep: &Endpoint, k: &str) -> String {
    match ep.login {
        Some(_) => k.to_string(),
        None => format!("Bearer {k}"),
    }
}

impl LiveHost {
    /// The key a call to this set carries. A set that takes a key per tenant
    /// (`key: X per tenant`) carries the tenant's own (`tenant::key`), and for
    /// a tenant that has none, no call is made: with the shared key, the
    /// service would answer for whoever that key is, not for this tenant. The
    /// default tenant, and every other set, carry the variable's.
    fn key_for(&self, ep: &Endpoint) -> Result<Option<String>, String> {
        if let Some(o) = ep.oauth.as_ref().filter(|_| ep.per_run()) {
            // For this run alone, and in no file: what it is had for is gone
            // when the run is.
            let asks = self.sign_in(ep, o)?;
            let post = |form: &str, basic: Option<&str>| self.post_form(asks.to(), form, basic);
            let token = crate::oauth::token(&asks, &[], post)?;
            crate::redact::register_tenant_key(&format!("{} token", ep.name), &token);
            return Ok(Some(token));
        }
        if let Some(o) = ep.oauth.as_ref().filter(|o| o.each) {
            let (runs, whose) = self.account_of(ep)?;
            if let Some(token) = crate::accounts::fresh(runs, ep.account(), whose) {
                crate::redact::register_tenant_key(&format!("{} token", ep.name), &token);
                return Ok(Some(token));
            }
            let o = &*self.kept_at(ep, o, whose, runs)?;
            let asks = self.sign_in(ep, o)?;
            let at = asks.renews.clone().unwrap_or_else(|| asks.at.clone());
            let token = crate::accounts::token(asks, runs, ep.account(), whose, |form, basic| {
                self.post_form(&at, form, basic)
            })?;
            crate::redact::register_tenant_key(&format!("{} token", ep.name), &token);
            return Ok(Some(token));
        }
        if let Some(o) = &ep.oauth {
            if let Some(token) = self.of_the_machine(ep, o)? {
                crate::redact::register_tenant_key(&format!("{} token", ep.name), &token);
                return Ok(Some(token));
            }
            let asks = self.sign_in(ep, o)?;
            // With the program, for whichever run comes next, and with the
            // runs, which may outlive this copy of it. A tenant's is in the
            // tenant's folder alone.
            let ours = self.tenant == crate::tenant::DEFAULT;
            let beside = self.file.root.iter().filter(|_| ours);
            let beside = beside.map(|r| r.join(".leash"));
            let folders: Vec<_> = beside.chain(self.tenant_folder.clone()).collect();
            let token = crate::oauth::token(&asks, &folders, |form, basic| {
                self.post_form(asks.to(), form, basic)
            })?;
            crate::redact::register_tenant_key(&format!("{} token", ep.name), &token);
            return Ok(Some(token));
        }
        if let Some(l) = ep.login.as_ref().filter(|l| !l.digest) {
            let (user, password) = self.named(ep, l)?;
            let both = crate::login::basic(&user, &password)?;
            crate::redact::register_tenant_key(&format!("{} password", ep.name), &both[6..]);
            return Ok(Some(both));
        }
        match ep.key.as_deref().filter(|v| !v.is_empty()) {
            Some(var) => self.own_key(ep, var, ep.key_per_tenant),
            None => Ok(None),
        }
    }

    /// What is asked of a place the program itself speaks to, and no run: for
    /// this tenant, whose own keys and tokens are kept in this folder.
    pub(crate) fn of_tenant(&mut self, tenant: &str, folder: Option<&std::path::Path>) {
        self.tenant = tenant.to_string();
        self.tenant_folder = folder.map(std::path::Path::to_path_buf);
    }

    /// The headers that a request signed in to this way has, now, beside
    /// those it has already: none where `digest` has no number to answer with
    /// yet.
    pub(crate) fn enters(
        &self,
        ep: &Endpoint,
        to: (&str, &str),
        headers: &[(String, String)],
        body: &[u8],
    ) -> Result<Vec<(String, String)>, String> {
        let said = match () {
            _ if ep.signed.is_some() => return self.by_itself(ep, to, headers, body),
            _ if ep.each_signed() => self.digested(ep, to.0, to.1, body)?,
            _ => self.key_for(ep)?.map(|k| carried(ep, &k)),
        };
        Ok((said.into_iter())
            .map(|h| ("authorization".to_string(), h))
            .collect())
    }

    /// What signs one request for a cloud (`src/clouds.rs`).
    fn by_itself(
        &self,
        ep: &Endpoint,
        to: (&str, &str),
        headers: &[(String, String)],
        body: &[u8],
    ) -> Result<Vec<(String, String)>, String> {
        use crate::ast::Written;
        use crate::clouds::Held;
        let Some(s) = &ep.signed else {
            return Ok(vec![]);
        };
        crate::net::guard(to.1, true)?;
        let get = |setting: &str| match s.says.iter().find(|(k, _)| *k == setting) {
            None => Ok(None),
            Some((_, Written::Text(t))) => Ok(Some(t.clone())),
            Some((_, Written::Var(k))) if crate::clouds::must(setting) => {
                self.held(ep, k).map(Some)
            }
            Some((_, Written::Var(k))) => self.own_key(ep, &k.var, k.per_tenant),
        };
        let all = |setting: &str| get(setting).map(Option::unwrap_or_default);
        // The keys of the machine, or of its cloud's own tools.
        let far = |url: &str, headers: &[(String, String)], body: &[u8]| {
            self.asks_cloud(ep, url, headers, body)
        };
        let its_own = crate::clouds::of_machine(s);
        let hides = |what: &str, held: &str| {
            crate::redact::register_tenant_key(&format!("{} {what}", ep.name), held);
        };
        let by = match s.word {
            "aws" if its_own => {
                let (profile, region) = (get("profile")?, get("region")?);
                let k = crate::identity::aws(profile.as_deref(), region.as_deref(), &far);
                let k = k.map_err(|why| format!("`{}`: {why}", ep.name))?;
                hides("secret", &k.secret);
                k.session.iter().for_each(|s| hides("session", s));
                Held::Aws {
                    id: k.id,
                    secret: k.secret,
                    session: k.session,
                    region,
                    service: get("service")?,
                }
            }
            "oci" if its_own => {
                let (id, key) = crate::identity::oci(get("profile")?.as_deref(), &far)
                    .map_err(|why| format!("`{}`: {why}", ep.name))?;
                id.strip_prefix("ST$")
                    .into_iter()
                    .for_each(|t| hides("token", t));
                Held::Oci {
                    id,
                    key: crate::login::Key::read(&key, "the key of this machine")?,
                }
            }
            "aws" => Held::Aws {
                id: all("id")?,
                secret: all("secret")?,
                session: get("session")?,
                region: get("region")?,
                service: get("service")?,
            },
            _ => {
                let own = s.told().find(|(k, _)| *k == "key");
                let var = own.map_or("key", |(_, k)| k.var.as_str());
                let key = match own {
                    Some((_, k)) => self.private(all("key")?, k)?,
                    None => all("key")?,
                };
                let token = s.told().find(|(k, _)| *k == "token");
                Held::Oci {
                    id: match token {
                        Some((_, k)) => crate::identity::shows(&self.private(all("token")?, k)?),
                        None => [all("tenancy")?, all("user")?, all("fingerprint")?].join("/"),
                    },
                    key: crate::login::Key::read(&key, var)?,
                }
            }
        };
        crate::clouds::signed(&by, to, headers, body, chrono::Utc::now())
    }

    /// `id:secret` or `id:secret:session`, as a queue of Amazon's is told.
    pub(crate) fn keys_of(&self, ep: &Endpoint) -> Result<String, String> {
        if let Some(s) = ep.signed.as_ref().filter(|s| crate::clouds::of_machine(s)) {
            let far = |url: &str, headers: &[(String, String)], body: &[u8]| {
                self.asks_cloud(ep, url, headers, body)
            };
            let (profile, region) = (
                crate::clouds::said(s, "profile"),
                crate::clouds::said(s, "region"),
            );
            let k = crate::identity::aws(profile.as_deref(), region.as_deref(), &far)?;
            crate::redact::register_tenant_key(&format!("{} secret", ep.name), &k.secret);
            let all = [Some(k.id), Some(k.secret), k.session];
            return Ok(all.into_iter().flatten().collect::<Vec<_>>().join(":"));
        }
        let mut all = vec![];
        for setting in ["id", "secret", "session"] {
            let told = ep.signed.iter().flat_map(|s| s.told());
            for (_, k) in told.filter(|(s, _)| *s == setting) {
                match crate::clouds::must(setting) {
                    true => all.push(self.held(ep, k)?),
                    false => all.extend(self.own_key(ep, &k.var, k.per_tenant)?),
                }
            }
        }
        Ok(all.join(":"))
    }

    /// A request with what it is signed with, where each is by itself.
    fn signs(
        &self,
        ep: &Endpoint,
        req: ureq::Request,
        to: (&str, &str),
        body: &[u8],
    ) -> Result<ureq::Request, String> {
        if !ep.each_signed() {
            return Ok(req);
        }
        let all = req.header_names();
        let all = all.into_iter();
        let said: Vec<(String, String)> = all
            .filter_map(|n| Some((req.header(&n)?.to_string(), n)))
            .map(|(v, n)| (n, v))
            .collect();
        let more = self.enters(ep, to, &said, body)?;
        Ok(more.iter().fold(req, |r, (k, v)| r.set(k, v)))
    }

    /// Whether what was not let in (401) may be when it is asked again.
    fn in_again(&self, ep: Option<&Endpoint>, said: Option<&str>, r: &ureq::Response) -> bool {
        let asks = r.all("www-authenticate");
        let asks: Vec<String> = asks.into_iter().map(String::from).collect();
        ep.is_some_and(|ep| self.asks_again(ep, said, &asks))
    }

    /// What lets a request to an agent's model in: its key, or its sign-in.
    fn lets_in(&self, a: &AgentDecl) -> Result<Vec<(&'static str, String)>, String> {
        if let Some(ep) = &a.door {
            let k = self.key_for(ep)?;
            return Ok(k
                .map(|k| ("authorization", carried(ep, &k)))
                .into_iter()
                .collect());
        }
        let key = match a.provider.as_str() {
            "anthropic" => key_held(a).map(|k| ("x-api-key", k)),
            "openai" => key_held(a).map(|k| ("authorization", format!("Bearer {k}"))),
            _ => key_of(&a.key, "").map(|k| ("authorization", format!("Bearer {k}"))),
        };
        Ok(key.into_iter().collect())
    }

    /// The request that said this was not let in (401), and these are the
    /// `WWW-Authenticate` of its answer. Whether it may be let in when it is
    /// asked again: with another token, or with an answer to the number that
    /// `digest` was given.
    pub(crate) fn asks_again(&self, ep: &Endpoint, said: Option<&str>, asks: &[String]) -> bool {
        if ep.login.as_ref().is_some_and(|l| l.digest) {
            let lines: Vec<&str> = asks.iter().map(String::as_str).collect();
            let asked = crate::login::Asked::of(&lines);
            return asked
                .map(|a| crate::login::hold(&self.service(ep), a))
                .is_some();
        }
        let token = said.and_then(|s| s.strip_prefix("Bearer "));
        token.is_some_and(|t| self.signed_out(ep, t))
    }

    /// The value of a variable that a set is signed in to with.
    fn held(&self, ep: &Endpoint, k: &KeyVar) -> Result<String, String> {
        self.own_key(ep, &k.var, k.per_tenant)?
            .ok_or_else(|| format!("`{}` signs in with {}, which is not set", ep.name, k.var))
    }

    /// The name and the password a service is asked with.
    fn named(&self, ep: &Endpoint, l: &Login) -> Result<(String, String), String> {
        let password = self.held(ep, &l.password)?;
        let both = match &l.name {
            Some(n) => (n.clone(), password),
            None if l.user.var == crate::ast::PER_RUN => match password.split_once(':') {
                Some((user, password)) => (user.to_string(), password.to_string()),
                None => {
                    return Err(format!(
                        "`{}` is asked with a name and a password that the run is given, and its secret is not both, `name:password`",
                        ep.name
                    ))
                }
            },
            None => (self.held(ep, &l.user)?, password),
        };
        match [&both.0, &both.1]
            .iter()
            .any(|s| s.contains(char::is_control))
        {
            true => Err(format!(
                "`{}`: a name or a password holds a line break, or a character that is none",
                ep.name
            )),
            false => Ok(both),
        }
    }

    /// One service, as whoever this copy of the engine works for.
    fn service(&self, ep: &Endpoint) -> String {
        format!(
            "{} {} {}",
            self.tenant,
            ep.name,
            ep.url.as_deref().unwrap_or("")
        )
    }

    /// What `digest` sends with a request, once the service gave a number.
    fn digested(
        &self,
        ep: &Endpoint,
        method: &str,
        url: &str,
        body: &[u8],
    ) -> Result<Option<String>, String> {
        let Some(l) = ep.login.as_ref().filter(|l| l.digest) else {
            return Ok(None);
        };
        let (user, password) = self.named(ep, l)?;
        crate::net::guard(url, true)?;
        let Some((asked, nth)) = crate::login::held(&self.service(ep)) else {
            return Ok(None);
        };
        let at = url::Url::parse(url).map_err(|e| format!("{}: {e}", crate::net::hide(url)))?;
        let target = match at.query() {
            Some(q) => format!("{}?{q}", at.path()),
            None => at.path().to_string(),
        };
        let own = crate::login::own_number();
        Ok(Some(asked.answer(
            &user, &password, method, &target, body, nth, &own,
        )))
    }

    /// What a call may pay with, when its set is paid by the call and the tool
    /// says what it may cost: that input is taken out of what is sent.
    fn purse(&self, ep: &Endpoint, args: &mut Value) -> Result<Option<crate::x402::Purse>, String> {
        let Some(x) = &ep.x402 else {
            return Ok(None);
        };
        let Some(pay) = args
            .as_object_mut()
            .and_then(|m| m.shift_remove(crate::x402::PAY))
        else {
            return Ok(None);
        };
        let wallet = self
            .own_key(ep, &x.wallet.var, x.wallet.per_tenant)?
            .ok_or_else(|| format!("`{}` pays with {}, which is not set", ep.name, x.wallet.var))?;
        let purse = crate::x402::Purse {
            network: x.network.clone(),
            asset: x.asset.clone(),
            decimals: x.decimals,
            currency: x.currency.clone(),
            wallet,
            most: crate::money::Money::read(&pay)?,
        };
        purse.ready()?;
        Ok(Some(purse))
    }

    /// Signs what a service asks for a call, and notes it for the journal.
    fn pay(
        &self,
        ep: &Endpoint,
        purse: Option<&crate::x402::Purse>,
        terms: &Value,
        key: &str,
    ) -> Result<Value, String> {
        let Some(purse) = purse else {
            return Err(format!(
                "{}: {}",
                crate::x402::asks(terms),
                if ep.x402.is_some() {
                    "this tool does not say what a call may cost (`pay: Money`)"
                } else {
                    "the program does not say with what (`x402 { ... }`)"
                }
            ));
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let signed = purse.sign(terms, key, now)?;
        *self.payment.borrow_mut() = Some(signed.record);
        Ok(signed.payload)
    }

    /// What the service said became of the payment of this call.
    fn settled(&self, answer: Option<&Value>) {
        if let Some(record) = self.payment.borrow_mut().as_mut() {
            crate::x402::settled(record, answer);
        }
    }

    /// `leash tools lock . --for u-7`: the servers that are asked by a person
    /// are asked as this one.
    pub fn for_person(&mut self, whose: &str, runs: &std::path::Path) {
        self.person = Some((whose.to_string(), runs.to_path_buf()));
    }

    pub(crate) fn asks_as_person(&mut self, set: &str) -> Result<(), String> {
        let Some((whose, runs)) = self.person.clone() else {
            return Err(format!(
                "tools `{set}`: its server lists them to who is signed in: say as whom it is asked, `--for u-7`, once `leash connect . {set} --for u-7` has signed them in"
            ));
        };
        let its = crate::accounts::of(&self.file, set).unwrap_or(set);
        self.on_account(Some(&crate::host::Acting {
            set: its.to_string(),
            whose,
            runs: Some(runs),
        }));
        Ok(())
    }

    /// The tools of a server that only people may ask are held to
    /// `tools.lock` as a run first uses them, since no run asks before.
    fn held_to_lock(&mut self, set: &str) -> Result<(), String> {
        let asked =
            |e: &Endpoint| crate::tools_lock::listed_by_server(e) && crate::accounts::is_own(e);
        if self.held_to.contains(set) || !self.tools.get(set).is_some_and(asked) {
            return Ok(());
        }
        self.held_to.insert(set.to_string());
        let lock = match self.file.pin_root() {
            Some(root) => crate::tools_lock::read(root)?,
            None => self.file.lock.clone(),
        };
        let Some(lock) = lock else {
            return Ok(());
        };
        let file = self.file.clone();
        let done = crate::tools_lock::drift_of(&file, &lock, set, self);
        let why = match done {
            Ok(drift) if drift.is_empty() => return Ok(()),
            Ok(drift) => not_as_locked(&drift),
            Err(why) => why,
        };
        self.held_to.remove(set);
        Err(why)
    }

    /// Whose account this call to the set is made on, and where it is kept.
    fn account_of(&self, ep: &Endpoint) -> Result<(&std::path::Path, &str), String> {
        let its = self.acting.as_ref().filter(|a| a.set == ep.account());
        let its = its.and_then(|a| Some((a.runs.as_deref()?, a.whose.as_str())));
        its.ok_or_else(|| {
            format!(
                "`{}` acts on a person's own account, and this call is made for nobody: `connect {} for ...` says whose",
                ep.name, ep.name
            )
        })
    }

    /// Whether what this variable holds was put there by whoever runs the
    /// program, and not by one of its tenants: only that may name a file.
    fn of_machine(&self, k: &KeyVar) -> bool {
        !k.per_tenant || self.tenant == crate::tenant::DEFAULT
    }

    /// A private key, or the path of the file it is in.
    fn private(&self, held: String, k: &KeyVar) -> Result<String, String> {
        let path = std::path::Path::new(held.trim());
        let named = !held.contains("-----") && self.of_machine(k) && path.is_file();
        if !named {
            return Ok(held);
        }
        std::fs::read_to_string(path)
            .map_err(|e| format!("the file that {} says holds the key: {e}", k.var))
    }

    /// The token that the cloud gives this machine, where the program says that
    /// it goes by that. None: it signs in, and `sign_in` says how.
    fn of_the_machine(&self, ep: &Endpoint, o: &OAuth) -> Result<Option<String>, String> {
        use crate::identity;
        let far = |url: &str, headers: &[(String, String)], body: &[u8]| {
            self.asks_cloud(ep, url, headers, body)
        };
        let said = |r: Result<String, String>| {
            r.map(Some)
                .map_err(|why| format!("`{}` signs in as this machine: {why}", ep.name))
        };
        match o.identity {
            Some("azure") => {
                let of = o.resource.as_ref().or(o.scopes.first());
                let of = of.map_or("", |r| r.strip_suffix("/.default").unwrap_or(r));
                let client = match o.client.var.is_empty() {
                    true => None,
                    false => Some(self.held(ep, &o.client)?),
                };
                said(identity::azure(of, client.as_deref(), &far))
            }
            Some(_) if identity::google_here()?.is_none() => said(identity::google(&o.scopes)),
            _ => Ok(None),
        }
    }

    /// How the account of a file of Google's signs in.
    fn by_google(&self, ep: &Endpoint, o: &OAuth) -> Result<crate::oauth::Asks, String> {
        use crate::identity::Google;
        use crate::oauth::{Asks, Behalf};
        let (text, what) = match &o.file {
            Some(k) => (self.private(self.held(ep, k)?, k)?, format!("`{}`", k.var)),
            None => crate::identity::google_here()?.unwrap_or_default(),
        };
        let user = o.user.as_ref().map(|k| self.held(ep, k)).transpose()?;
        let mut asks = Asks {
            scopes: o.scopes.clone(),
            ..Default::default()
        };
        match crate::identity::google_file(&text, &what)? {
            Google::Account {
                email,
                kid,
                key,
                at,
            } => {
                asks.at = at;
                asks.to = Some(crate::identity::GOOGLE);
                asks.client = email;
                asks.kid = kid;
                asks.signs = Some((key, format!("the `private_key` of {what}")));
                asks.behalf = Behalf::Signed(user);
            }
            Google::Person {
                client,
                secret,
                refresh,
                at,
            } => {
                if user.is_some() {
                    return Err(format!("{what} is of somebody who signed in, and only the account of a service acts for a `user`"));
                }
                asks.at = at;
                asks.client = client;
                asks.secret = Some(secret);
                asks.secret_in = crate::ast::SecretIn::Form;
                asks.behalf = Behalf::Refresh(refresh);
            }
        }
        self.lets_out(ep, &asks.at)?;
        Ok(asks)
    }

    /// Whether the policy lets this set's sign-in go where no program wrote
    /// that it goes.
    fn lets_out(&self, ep: &Endpoint, url: &str) -> Result<(), String> {
        let rules = crate::egress::rules(&self.file, None);
        let looked = || {
            let look = rules
                .deny_private
                .then(|| crate::egress::resolve_public(url));
            look.and_then(Result::err)
        };
        match rules.refuses_url(url).or_else(looked) {
            Some(why) => Err(format!(
                "`{}` signs in at {}: {why}",
                ep.name,
                crate::net::hide(url)
            )),
            None => Ok(()),
        }
    }

    /// Asks a cloud, outside of this machine, who the machine is there.
    fn asks_cloud(
        &self,
        ep: &Endpoint,
        url: &str,
        headers: &[(String, String)],
        body: &[u8],
    ) -> Result<(u16, String), String> {
        crate::net::guard(url, true)?;
        self.lets_out(ep, url)?;
        let mut tries = 0;
        loop {
            tries += 1;
            let mut req = self.agent_for(url)?.post(url);
            for (k, v) in headers {
                req = req.set(k, v);
            }
            let r = match req.timeout(Duration::from_secs(30)).send_bytes(body) {
                Err(ureq::Error::Status(429 | 500 | 502 | 503 | 504, _)) if tries < 4 => {
                    self.nap(tries);
                    continue;
                }
                Ok(r) | Err(ureq::Error::Status(_, r)) => r,
                Err(e) if tries < 3 && asks_on(url, &e) => {
                    self.nap(tries);
                    continue;
                }
                Err(e) => return Err(unreachable(url, &e)),
            };
            if let Some(why) = crate::net::redirected(url, &r) {
                return Err(why);
            }
            let status = r.status();
            let shown = crate::net::hide(url);
            let body = crate::quiet::body_of(r).map_err(|e| format!("{shown}: {e}"))?;
            return Ok((status, body));
        }
    }

    /// What the engine signs in to a set with, for the tenant it works for.
    fn sign_in(&self, ep: &Endpoint, o: &OAuth) -> Result<crate::oauth::Asks, String> {
        use crate::oauth::Behalf;
        if o.of_a_cloud() {
            return self.by_google(ep, o);
        }
        let held = |k: &KeyVar| self.held(ep, k);
        let token = |(k, kind): &(KeyVar, String)| held(k).map(|t| (t, kind.clone()));
        let user = o.user.as_ref().map(held).transpose()?;
        let behalf = match (&o.refresh, &o.password, &o.subject) {
            (Some(r), ..) => Behalf::Refresh(held(r)?),
            (_, Some(p), _) => Behalf::Person {
                user: user.unwrap_or_default(),
                password: held(p)?,
            },
            (_, _, Some(s)) => Behalf::Exchange {
                subject: token(s)?,
                actor: o.actor.as_ref().map(token).transpose()?,
            },
            _ if o.assertion => Behalf::Signed(user),
            _ => Behalf::Own,
        };
        Ok(crate::oauth::Asks {
            at: match &o.issuer {
                Some(_) => {
                    let issuer = self.signs_in_at(ep, o.at())?;
                    self.may_lead(ep, &issuer)?;
                    let at = self.sign_in_of(&issuer)?;
                    self.may_lead(ep, &at)?;
                    at
                }
                None => self.signs_in_at(ep, &o.token)?,
            },
            renews: (o.renew.as_ref())
                .map(|t| {
                    let at = self.signs_in_at(ep, t)?;
                    self.may_lead(ep, &at).map(|()| at)
                })
                .transpose()?,
            to: None,
            // The name it was given there is kept with each account.
            client: match o.registers {
                true => String::new(),
                false => held(&o.client)?,
            },
            secret: o.secret.as_ref().map(held).transpose()?,
            secret_in: o.secret_in,
            signs: match &o.signs {
                Some(k) => Some((self.private(held(k)?, k)?, k.var.clone())),
                None => None,
            },
            kid: o.kid.clone(),
            given: match &o.given {
                Some(k) => Some(crate::oauth::given(held(k)?, k, self.of_machine(k))?),
                None => None,
            },
            passed: (o.given.iter()).any(|k| k.var == crate::ast::PER_RUN),
            json: o.json,
            issued_by: o.issued_by.clone(),
            behalf,
            scopes: o.scopes.clone(),
            audience: o.audience.clone(),
            // An MCP server's token is asked for that server (its
            // authorization, RFC 8707): no other can use it.
            resource: o
                .resource
                .clone()
                .or_else(|| ep.url.clone().filter(|_| ep.apis.is_empty())),
        })
    }

    /// The address of a sign-in, as the program or its variable says it, or
    /// the tenant this copy of the engine works for.
    fn signs_in_at(&self, ep: &Endpoint, told: &crate::ast::Told) -> Result<String, String> {
        let crate::ast::Told::Own(var) = told else {
            return crate::oauth::address(told, &ep.name);
        };
        let at = self.held(
            ep,
            &KeyVar {
                var: var.clone(),
                per_tenant: true,
            },
        )?;
        let at = crate::oauth::address_in(at.trim(), var, &ep.name)?;
        // No policy has read it before.
        let rules = crate::egress::rules(&self.file, None);
        let looked = || {
            let look = rules
                .deny_private
                .then(|| crate::egress::resolve_public(&at));
            look.and_then(Result::err)
        };
        match rules.refuses_below(&at).or_else(looked) {
            Some(why) => Err(format!(
                "`{}` signs in at {}: {why}",
                ep.name,
                crate::net::hide(&at)
            )),
            None => Ok(at),
        }
    }

    /// Where a place that one signs in at says that its sign-in is. The
    /// policy's `egress` holds that address as one the program wrote.
    fn sign_in_of(&self, issuer: &str) -> Result<String, String> {
        type Known = HashMap<String, (std::time::Instant, String)>;
        static KNOWN: std::sync::OnceLock<std::sync::Mutex<Known>> = std::sync::OnceLock::new();
        let known = || {
            let all = KNOWN.get_or_init(Default::default).lock();
            all.unwrap_or_else(|e| e.into_inner())
        };
        let fresh = |(when, at): &(std::time::Instant, String)| {
            (when.elapsed() < Duration::from_secs(600)).then(|| at.clone())
        };
        let had = known().get(issuer).and_then(fresh);
        let at = match had {
            Some(at) => at,
            None => {
                let said = crate::signed::describes(issuer, &|url| {
                    crate::signed::request(&self.certs, url, None, None)
                })?;
                let shown = crate::net::hide(issuer);
                let at = said["token_endpoint"]
                    .as_str()
                    .ok_or_else(|| format!("{shown} does not say where its sign-in is"))?;
                if !(at.starts_with("https://")
                    || at.starts_with("http://")
                        && crate::net::is_local(at)
                        && crate::net::is_local(issuer))
                {
                    return Err(format!("the sign-in of {shown} is not on https://"));
                }
                let entry = (std::time::Instant::now(), at.to_string());
                known().insert(issuer.to_string(), entry);
                at.to_string()
            }
        };
        let rules = crate::egress::rules(&self.file, None);
        let refused = rules.refuses_url(&at).or_else(|| {
            let looked = rules
                .deny_private
                .then(|| crate::egress::resolve_public(&at));
            looked.and_then(Result::err)
        });
        match refused {
            Some(why) => Err(format!(
                "{} signs in at {}: {why}",
                crate::net::hide(issuer),
                crate::net::hide(&at)
            )),
            None => Ok(at),
        }
    }

    /// The service answered that it does not know the token it was sent.
    /// Whether there is another to be had.
    fn signed_out(&self, ep: &Endpoint, token: &str) -> bool {
        if ep.oauth.as_ref().is_some_and(|o| o.each) {
            let its = self.account_of(ep);
            return its.is_ok_and(|(runs, whose)| {
                crate::accounts::refused(runs, ep.account(), whose, token)
            });
        }
        if ep.as_the_machine().is_some() && crate::identity::forget(token) {
            return true;
        }
        let Some(asks) = ep.oauth.as_ref().and_then(|o| self.sign_in(ep, o).ok()) else {
            return false;
        };
        crate::oauth::forget(&asks, token);
        true
    }

    /// A form sent to a sign-in address: what it answered, whatever it is.
    fn post_form(&self, url: &str, form: &str, basic: Option<&str>) -> crate::oauth::Answer {
        crate::net::guard(url, true)?;
        let shown = crate::net::hide(url);
        let mut tries = 0;
        loop {
            tries += 1;
            let mut req = self
                .agent_for(url)?
                .post(url)
                .timeout(Duration::from_secs(30))
                .set("accept", "application/json")
                .set("content-type", crate::oauth::kind(form));
            if let Some(b) = basic {
                req = req.set("authorization", b);
            }
            let r = match req.send_string(form) {
                Ok(r) => r,
                Err(ureq::Error::Status(429 | 500 | 502 | 503 | 504, _)) if tries < 4 => {
                    self.nap(tries);
                    continue;
                }
                Err(ureq::Error::Status(_, r)) => r,
                Err(e) if tries < 3 && asks_on(url, &e) => {
                    self.nap(tries);
                    continue;
                }
                Err(e) => return Err(crate::redact::text(&unreachable(url, &e))),
            };
            if let Some(why) = crate::net::redirected(url, &r) {
                return Err(why);
            }
            let status = r.status();
            let body = crate::quiet::body_of(r).map_err(|e| format!("{shown}: {e}"))?;
            return Ok((status, body));
        }
    }

    /// The value of a key's variable, or the tenant's own.
    fn own_key(
        &self,
        ep: &Endpoint,
        var: &str,
        per_tenant: bool,
    ) -> Result<Option<String>, String> {
        if var == crate::ast::PER_RUN {
            let its = self.acting.as_ref().filter(|a| a.set == ep.account());
            let its = its.ok_or_else(|| {
                format!(
                    "`{}` is asked with a key that the run is given (`per run`), and none is here: `connect {} with token` gives it",
                    ep.name, ep.name
                )
            })?;
            return crate::secrets::read(its.runs.as_deref(), &its.whose).map(Some);
        }
        let what = match ep.name.starts_with("events ") || ep.name.starts_with("agent ") {
            true => ep.name.clone(),
            false => format!("tools `{}`", ep.name),
        };
        self.key_in(&what, var, per_tenant)
    }

    /// The key in a variable, for whoever this copy of the engine works for.
    fn key_in(&self, what: &str, var: &str, per_tenant: bool) -> Result<Option<String>, String> {
        if !per_tenant || self.tenant == crate::tenant::DEFAULT {
            return Ok(key_of(&Some(var.to_string()), ""));
        }
        match crate::tenant::key(self.tenant_folder.as_deref(), &self.tenant, var) {
            Some(k) => {
                crate::redact::register_tenant_key(var, &k);
                Ok(Some(k))
            }
            None => Err(format!(
                "{what}: tenant `{}` has no key of its own for {var} (`{var} per tenant`): give it one with PUT /tenants/{}, {{\"keys\": {{\"{var}\": ...}}}}{}; the shared {var} is never used for a tenant",
                self.tenant,
                self.tenant,
                crate::tenant::key_var(
                    self.tenant_folder.as_deref().map(crate::tenant::root_of).as_deref(),
                    &self.tenant,
                    var
                )
                .map(|v| format!(", or the variable {v}"))
                .unwrap_or_default()
            )),
        }
    }
}

/// What each text was turned into, by the server, the model and the text's
/// hash (`LiveHost::embed`).
type Embedded = std::collections::HashMap<(String, String, String), Vec<f32>>;
static EMBEDDED: std::sync::OnceLock<std::sync::Mutex<Embedded>> = std::sync::OnceLock::new();

fn not_as_locked(drift: &[String]) -> String {
    format!(
        "{} tool(s) changed since tools.lock was written:\n  {}\nRead what changed (`leash tools check`), then `leash tools lock` to accept it.",
        drift.len(),
        drift.join("\n  ")
    )
}

/// The answer of a shop, with the mandates it was given beside its own
/// signature: the program keeps them, if its type for the answer has them.
fn with_proof(answer: &mut Value, proof: &Value) {
    if !answer["ap2"].is_object() {
        answer["ap2"] = json!({});
    }
    for k in ["checkout_mandate", "payment_mandate"] {
        if !proof[k].is_null() {
            answer["ap2"][k] = proof[k].clone();
        }
    }
}

fn not_the_shops(why: String) -> String {
    format!("the checkout is not taken for the shop's: {why}")
}

impl LiveHost {
    /// One turn of an agent whose address and model are known.
    fn turn_at(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        if let Some(kind) = req.agent.does {
            return self.media(req, kind);
        }
        // A model that answers another way's question when a race is won is
        // not waited for, nor one whose run was told to stop. (A run begun on
        // another server is: it is told.)
        let _race = match req.agent.provider == "remote" {
            true => Racing::with(req.halt),
            false => Racing::words(req.halt),
        };
        let _quiet = Quiet::of(req.agent.quiet.as_deref());
        let _tries = crate::quiet::Tries::of(req.agent.tries);
        let _door = Door::of(req.agent.door.as_deref(), req.agent.url.as_deref());
        // (Of a remote agent it is how long its run is waited for.)
        let whole = req.agent.timeout.as_deref();
        let _whole = crate::quiet::Answer::of(whole.filter(|_| req.agent.provider != "remote"));
        let keyless = |m: String| {
            let none = req.agent.key_var().is_none() && req.agent.door.is_none();
            match m.contains("HTTP 401 ") && none {
            true => format!("{m}. No key was sent: this agent has a `url:` of its own, and `key: NAME` names the variable that holds the key for it"),
            false => m,
        }
        };
        match req.agent.provider.as_str() {
            "anthropic" => self.anthropic(req).map_err(keyless),
            "openai" => self.openai(req).map_err(keyless),
            "http" => self.custom(req),
            "remote" => self.remote(req),
            // A model on this machine: its server started by the engine, then
            // spoken to as any server of that kind, one JSON object a turn.
            "local" => {
                let url = self.servers.start(req.agent, self.file.pin_root())?;
                let mut agent = req.agent.clone();
                agent.provider = "openai".into();
                agent.url = Some(url);
                agent.tool_calls = Some("json".into());
                agent.key = None;
                let asked = TurnRequest {
                    agent: &agent,
                    path: req.path,
                    task: req.task,
                    attempt: req.attempt,
                    turn: req.turn,
                    system: req.system,
                    goal: req.goal,
                    reads: req.reads,
                    wants: req.wants,
                    asked: None,
                    conversation: None,
                    messages: req.messages,
                    tools: req.tools,
                    inputs: req.inputs,
                    scope: req.scope,
                    stuck: req.stuck,
                    given: req.given,
                    key: req.key,
                    halt: req.halt,
                    begun: req.begun,
                    media: req.media,
                    same: req.same,
                };
                self.openai_json(&asked)
            }
            other => Err(format!("unknown provider `{other}`")),
        }
    }
}

impl LiveHost {
    /// One call of a tool, with everything it is given in hand. Its answer
    /// does not say back what it was opened with. (The rows of a database are
    /// what they are.)
    fn call_keyed(&mut self, full: &str, args: &Value, key: &str) -> Result<Value, String> {
        let mut answer = self.call_open(full, args, key)?;
        let set = full.split_once('.').map_or("", |(set, _)| set);
        if let Some(ep) = self.tools.get(set).filter(|e| !e.db && !e.builtin) {
            crate::redact::said_back(&mut answer, set, &ep.secrets());
        }
        Ok(answer)
    }

    fn call_open(&mut self, full: &str, args: &Value, key: &str) -> Result<Value, String> {
        let (set, name) = full.split_once('.').unwrap_or(("", full));
        let _quiet = Quiet::of(self.tools.get(set).and_then(|e| e.quiet.as_deref()));
        self.held_to_lock(set)?;
        // The engine's screens answer through the backend the program names.
        if set == crate::builtin::SET && matches!(name, "moderate" | "injection_scan") {
            return self.screen(name, args);
        }
        // The web: fetched here, by the host that reaches the network.
        if set == crate::builtin::SET && crate::web::NAMES.contains(&name) {
            return self.web(name, args);
        }
        // A program of the machine that keeps running, for this run.
        if set == crate::builtin::SET {
            let boxes = (&*self.boxes, &self.boxed);
            if let Some(answer) = self.procs.call(name, args, &self.file, key, boxes) {
                return answer;
            }
        }
        // A program of this machine, run directly, in the set's directory.
        if let Some(ep) = self.tools.get(set).filter(|e| e.cli) {
            let base = self.file.root.as_deref();
            let limit = ep
                .timeout
                .as_deref()
                .and_then(crate::expr::fine_ms)
                .map(|ms| Duration::from_millis(ms as u64))
                .unwrap_or(Duration::from_secs(60));
            if let Some(img) = &ep.image {
                let program = ep.program(name);
                return (self.boxes).run(ep, img, base, program, args, limit, key, &self.boxed);
            }
            // The folder itself is reached through no link: written inside,
            // it must be inside.
            let dir = crate::process::set_dir(base, ep)?;
            return crate::machine::run(&dir, ep.remote_name(name), args, limit, key, ep);
        }
        // A model from the hub, fetched once.
        if self.tools.get(set).is_some_and(|e| e.hub) {
            let repo = args["repo"].as_str().unwrap_or("");
            let file = args["file"].as_str().unwrap_or("gguf");
            return crate::hub::download_in(repo, file, self.file.pin_root()).map(Value::from);
        }
        // A query on a database: read only unless its tool says it changes
        // rows, its inputs bound, its answer shaped as its output says.
        if let Some(ep) = self.tools.get(set).filter(|e| e.db) {
            let tool = ep
                .apis
                .iter()
                .find(|t| t.name == name)
                .ok_or_else(|| format!("db `{set}` has no tool `{name}`"))?;
            let dsn = self.database(set, ep)?;
            // The database the program said it is: its queries were checked
            // as that one reads them, so a connection string to another is
            // not one they may run on.
            if let Some(named) = ep.db_kind.as_deref().and_then(crate::db::kind_named) {
                let is = crate::db::kind(&dsn).map_err(|m| format!("db `{set}`: {m}"))?;
                if is != named {
                    return Err(format!(
                        "db `{set}` is `kind: {}`, and its connection string is {}'s",
                        ep.db_kind.as_deref().unwrap_or(""),
                        crate::db::name(is)
                    ));
                }
            }
            return crate::db::query(
                (&dsn, &self.certs),
                self.file.root.as_deref(),
                tool,
                args,
                &self.tenant,
                call_limit(ep),
                &self.file,
                (full, key),
            );
        }
        if let Some(ep) = self.tools.get(set).filter(|e| !e.apis.is_empty()) {
            let tool = ep
                .apis
                .iter()
                .find(|t| t.name == name)
                .ok_or_else(|| format!("api `{set}` has no tool `{name}`"))?;
            let mut args = args.clone();
            let here = match &mut args {
                Value::Object(args) => crate::hosts::signed_in(ep, tool, args)?,
                _ => None,
            };
            let ep = here.as_ref().unwrap_or(ep);
            let purse = self.purse(ep, &mut args)?;
            return self.request(ep, tool, &args, key, purse.as_ref());
        }
        let contract = self
            .tools
            .get(set)
            .and_then(|e| e.contracts.iter().find(|c| c.name == name))
            .cloned();
        let mut args = args.clone();
        let was = match &contract {
            Some(tool) => self.placed(set, tool, &mut args)?,
            None => None,
        };
        let answer = self.asked_of_a_server(set, name, contract.as_ref(), &args, key);
        if let Some(was) = was {
            self.tools.insert(set.to_string(), was);
        }
        answer
    }

    /// Where this call goes and what its headers say, for a tool that differs
    /// in them from call to call: the set is of that address until it is
    /// answered. The set as it was, to be put back.
    fn placed(
        &mut self,
        set: &str,
        tool: &ApiTool,
        args: &mut Value,
    ) -> Result<Option<Endpoint>, String> {
        let Some(ep) = self.tools.get(set) else {
            return Ok(None);
        };
        let (Value::Object(args), Some(url)) = (args, &ep.url) else {
            return Ok(None);
        };
        let lined = |p: Place| matches!(p, Place::Header | Place::Headers);
        let any = tool.sent_as.iter().any(|(_, p, _)| lined(*p));
        let signs = crate::hosts::signed_in(ep, tool, args)?;
        if !any && !url.contains('{') && signs.is_none() {
            return Ok(None);
        }
        let door = signs
            .as_ref()
            .and_then(|e| e.oauth.as_ref())
            .map(|o| o.place());
        let mut here = signs.unwrap_or_else(|| ep.clone());
        let url = crate::hosts::filled(ep, tool, args)?;
        // Who signed in elsewhere is somebody else to the server.
        let at = match door {
            Some(door) => format!("{url} {door}"),
            None => url.clone(),
        };
        let (mut said, mut maps) = (vec![], vec![]);
        for (input, place, name) in tool.sent_as.iter().filter(|(_, p, _)| lined(*p)) {
            match args.remove(input) {
                None | Some(Value::Null) => {}
                Some(v) if *place == Place::Headers => maps.push((input, v)),
                Some(v) => said.push((name.clone(), in_a_header(tool, input, name, &v)?)),
            }
        }
        for (input, v) in maps {
            headers_of_a_map(ep, tool, input, v, &mut said)?;
        }
        here.headers.extend(said.into_iter().map(|(name, text)| {
            let text = Some(text);
            let var = None;
            crate::ast::Header { name, text, var }
        }));
        here.url = Some(url);
        // Each address is a server of its own, with a session of its own: the
        // one at hand stands under the name of the set, the others beside it.
        let was = self.stands_at.insert(set.to_string(), at.clone());
        if let Some(was) = was.filter(|was| *was != at) {
            let of = |at: &str| format!("{set} {at}");
            let beside = |k: &String| k.strip_prefix(set).is_some_and(|k| k.starts_with(' '));
            if self.sessions.keys().filter(|k| beside(k)).count() > 100 {
                self.sessions.retain(|k, _| !beside(k));
                self.talks.retain(|k, _| !beside(k));
            }
            if let Some(s) = self.sessions.remove(set) {
                self.sessions.insert(of(&was), s);
            }
            if let Some(t) = self.talks.remove(set) {
                self.talks.insert(of(&was), t);
            }
            if let Some(s) = self.sessions.remove(&of(&at)) {
                self.sessions.insert(set.to_string(), s);
            }
            if let Some(t) = self.talks.remove(&of(&at)) {
                self.talks.insert(set.to_string(), t);
            }
        }
        Ok(self.tools.insert(set.to_string(), here))
    }

    fn asked_of_a_server(
        &mut self,
        set: &str,
        name: &str,
        contract: Option<&ApiTool>,
        args: &Value,
        key: &str,
    ) -> Result<Value, String> {
        if let Some(tool) = contract.filter(|c| c.is_asked()) {
            return match tool.method.as_str() {
                "prompt" => self.prompt(set, tool, args),
                "list" => self.list(set, &tool.path),
                _ => self.resource(set, tool, args),
            };
        }
        // The server's own name for the tool, which may not be the program's.
        let remote = self
            .tools
            .get(set)
            .map(|e| e.remote_name(name).to_string())
            .unwrap_or_else(|| name.to_string());
        if let Some(profile) = self.tools.get(set).and_then(|e| e.ucp.clone()) {
            return self.shop(set, name, &remote, &profile, args, key);
        }
        let mut args = args.clone();
        let purse = match self.tools.get(set) {
            Some(ep) => self.purse(ep, &mut args)?,
            None => None,
        };
        if let (Some(tool), Value::Object(given)) = (contract, &mut args) {
            without_the_unsaid(tool, given, &self.file);
        }
        // `body given`: that input is all that the server's tool is given.
        if let Some(whole) = contract.and_then(|c| c.whole.as_ref()) {
            args = args[whole].take();
            if !args.is_object() {
                return Err(format!("`{name}`: `{whole}` has no fields, and is all that its server is given: a record, a map or a JSON object"));
            }
        }
        self.mcp(set, name, &remote, &args, key, purse.as_ref())
    }
}

impl LiveHost {
    /// The connection string of a `db`.
    fn database(&self, set: &str, ep: &Endpoint) -> Result<String, String> {
        if let Some(k) = self.key_for(ep)? {
            return Ok(k);
        }
        match (&ep.url, &ep.key) {
            (Some(u), _) => Ok(u.clone()),
            (None, Some(var)) => Err(format!(
                "db `{set}`: the variable {var} is not set: it holds the database's connection string"
            )),
            (None, None) => Err(format!("db `{set}` has no `url`")),
        }
    }
}

impl Host for LiveHost {
    fn in_database(&mut self, full: &str, key: &str) -> Option<bool> {
        let (set, _) = full.split_once('.')?;
        let ep = self.tools.get(set).filter(|e| e.db)?;
        let dsn = self.database(set, ep).ok()?;
        let root = self.file.root.as_deref();
        let of = (dsn.as_str(), &self.certs);
        // One that does not answer is asked by the call itself, which fails
        // as any call of it does.
        let done = crate::db::done(of, root, &self.tenant, call_limit(ep), (full, key));
        Some(done.unwrap_or(false))
    }
    fn live(&self) -> bool {
        true
    }
    fn key(&mut self, k: &KeyVar) -> Result<String, String> {
        self.key_in("the program", &k.var, k.per_tenant)?
            .ok_or_else(|| format!("{} is not set", k.var))
    }
    fn no_sleep(&mut self) {
        self.quick = true;
    }
    fn hold_long_waits(&mut self, on: bool) {
        self.hold_waits = on;
    }
    fn hears_as_written(&self) -> bool {
        true
    }
    fn fork(&self) -> Option<Box<dyn Host + '_>> {
        // Its own connections and its own tool sessions; nothing is shared.
        let mut own = self.clone();
        own.talks.clear();
        Some(Box::new(own))
    }

    fn in_a_container(&mut self, cut_off: bool, resumed: bool) {
        (self.boxed.cut_off, self.boxed.resumed) = (cut_off, resumed);
    }

    fn run_over(&mut self, run: &str, sets: &[String]) {
        self.boxes.over(&self.file, run, sets);
    }

    fn called_from(&mut self, run: &str, addr: &str, agent: Option<&str>) {
        self.boxed.run = run.to_string();
        self.from = json!({"run": run, "addr": addr});
        if let Some(agent) = agent {
            self.from["agent"] = json!(agent);
        }
    }
    fn on_account(&mut self, of: Option<&crate::host::Acting>) {
        if let Some(a) = of {
            // A session is of whoever it was begun for.
            let was = self.session_of.insert(a.set.clone(), a.whose.clone());
            if was.is_some_and(|w| w != a.whose) {
                for e in self.file.tools.iter().filter(|e| e.account() == a.set) {
                    let of = |k: &String| k.split(' ').next() == Some(&e.name);
                    self.sessions.retain(|k, _| !of(k));
                    self.talks.retain(|k, _| !of(k));
                }
            }
        }
        self.acting = of.cloned();
    }
    fn act_for(&mut self, tenant: &str, folder: Option<&std::path::Path>) {
        if tenant != self.tenant {
            // A session greeted with another tenant's key is not this one's.
            self.sessions.clear();
            self.talks.clear();
        }
        crate::redact::act_for(tenant, folder);
        self.tenant = tenant.to_string();
        self.tenant_folder = folder.map(std::path::Path::to_path_buf);
    }

    /// A program with a `tools.lock` does not run on tools that are no
    /// longer the ones that were locked.
    fn preflight(&mut self) -> Result<(), String> {
        // The lock as it is on disk now: a person may have locked again
        // since this program was read.
        let lock = match self.file.pin_root() {
            Some(root) => crate::tools_lock::read(root)?,
            None => self.file.lock.clone(),
        };
        let Some(lock) = lock else {
            return Ok(());
        };
        let file = self.file.clone();
        let drift = crate::tools_lock::drift(&file, &lock, self)?;
        if drift.is_empty() {
            return Ok(());
        }
        Err(not_as_locked(&drift))
    }

    fn prepare(&mut self, agent: &AgentDecl) -> Result<(), String> {
        if agent.provider == "local" {
            self.servers.start(agent, self.file.pin_root())?;
        }
        Ok(())
    }

    fn stream_to(&mut self, sink: crate::host::Sink) {
        self.stream = Some(sink);
    }

    /// OpenAI's `/embeddings`, which `llama-server --embeddings`, Ollama
    /// and OpenAI itself answer: the texts in, one vector each out, in order.
    fn embed(&mut self, a: &AgentDecl, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        // Where it is, and which model, may be kept in variables: with one
        // not set, nothing is sent, least of all to somebody else.
        if let Some(why) = crate::agent_lacks(a, self.file.agents_chosen.contains(&a.name)) {
            return Err(format!("agent `{}`: {why}", a.name));
        }
        let a = &a.here();
        let (base, key) = match a.provider.as_str() {
            "local" => (self.servers.start(a, self.file.pin_root())?, vec![]),
            "openai" => (
                a.url
                    .clone()
                    .unwrap_or_else(|| "https://api.openai.com/v1".into()),
                self.lets_in(a)?,
            ),
            other => {
                return Err(format!(
                    "agent `{}` turns texts into numbers, which a `local` or an `openai` agent does, not `{other}`",
                    a.name
                ))
            }
        };
        let base = base.trim_end_matches('/').to_string();
        let url = format!("{base}/embeddings");
        let model = a.model.clone();
        // A source is embedded once a process, not once a task: each text by
        // the server, the model and its hash.
        let slot = |t: &String| {
            (
                url.clone(),
                model.clone(),
                crate::knowledge::sha(t.as_bytes()),
            )
        };
        let cache = EMBEDDED.get_or_init(Default::default);
        let todo: Vec<String> = {
            let held = cache.lock().unwrap_or_else(|e| e.into_inner());
            let mut todo: Vec<String> = texts
                .iter()
                .filter(|t| !held.contains_key(&slot(t)))
                .cloned()
                .collect();
            todo.dedup();
            todo
        };
        if todo.is_empty() {
            let held = cache.lock().unwrap_or_else(|e| e.into_inner());
            return Ok(texts.iter().map(|t| held[&slot(t)].clone()).collect());
        }
        let texts_all = texts;
        let texts = &todo[..];
        let mut req = self
            .agent_for(&base)?
            .post(&url)
            .timeout(std::time::Duration::from_secs(600));
        for (name, k) in &key {
            req = req.set(name, k);
        }
        let said = beside(a)?;
        crate::net::guard(&url, !key.is_empty() || crate::net::carries_a_key(&said))?;
        for (name, text) in &said {
            req = req.set(name, text);
        }
        let body = json!({"model": model, "input": texts});
        let answer: Value = match req.send_json(body) {
            Ok(r) => r
                .into_json()
                .map_err(|e| format!("agent `{}`: {e}", a.name))?,
            Err(ureq::Error::Status(code, r)) => {
                let text: String = r
                    .into_string()
                    .unwrap_or_default()
                    .chars()
                    .take(300)
                    .collect();
                return Err(crate::redact::text(&format!(
                    "agent `{}`: HTTP {code} from {}: {text}",
                    a.name,
                    crate::net::hide(&url)
                )));
            }
            Err(e) => return Err(crate::redact::text(&unreachable(&url, &e))),
        };
        // Each vector by its `index`, in case a server answers out of order.
        let mut out: Vec<Option<Vec<f32>>> = vec![None; texts.len()];
        for (n, d) in answer["data"].as_array().into_iter().flatten().enumerate() {
            let at = d["index"].as_u64().map(|i| i as usize).unwrap_or(n);
            let v: Vec<f32> = d["embedding"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| x.as_f64().map(|f| f as f32))
                .collect();
            if let Some(slot) = out.get_mut(at) {
                *slot = Some(v);
            }
        }
        let made: Vec<Vec<f32>> = out
            .into_iter()
            .enumerate()
            .map(|(i, v)| {
                v.filter(|v| !v.is_empty()).ok_or_else(|| {
                    format!(
                        "agent `{}` gave no vector for text {} of {}",
                        a.name,
                        i + 1,
                        texts.len()
                    )
                })
            })
            .collect::<Result<_, _>>()?;
        let mut held = cache.lock().unwrap_or_else(|e| e.into_inner());
        for (t, v) in texts.iter().zip(made) {
            held.insert(slot(t), v);
        }
        Ok(texts_all.iter().map(|t| held[&slot(t)].clone()).collect())
    }

    fn waited(&mut self) -> i64 {
        std::mem::take(&mut self.waited)
    }

    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        self.waited = 0;
        if let Some(why) =
            crate::agent_lacks(req.agent, self.file.agents_chosen.contains(&req.agent.name))
        {
            return Err(why);
        }
        let place = {
            let _race = Racing::with(req.halt);
            crate::at_once::place(req.agent, self.file.pin_root(), crate::quiet::ended)?
        };
        self.waited = place.waited.as_millis() as i64;
        if req.agent.as_written() {
            let agent = req.agent.here();
            if let (Some(var), None) = (&agent.url_var, &agent.url) {
                return Err(format!(
                    "its `url` is what `{var}` holds, and `{var}` is not set: nothing was sent"
                ));
            }
            return self.turn_at(&TurnRequest {
                agent: &agent,
                ..*req
            });
        }
        self.turn_at(req)
    }

    fn every_tool(&mut self, set: &str) -> Result<Vec<crate::whole::Named>, String> {
        let listed = self.listed(set)?;
        let served = crate::tools_lock::names_of(&listed);
        let mut names = crate::whole::named(&self.file, set, &served);
        // With a lock, all that were locked: what a server has added since,
        // nobody has read.
        let lock = match self.file.pin_root() {
            Some(root) => crate::tools_lock::read(root)?,
            None => self.file.lock.clone(),
        };
        if let Some(lock) = lock {
            names.retain(|(own, _)| lock.contains_key(&format!("{set}.{own}")));
        }
        self.knows(set, &names);
        self.keep(set, &listed);
        Ok(names)
    }

    fn knows(&mut self, set: &str, names: &[crate::whole::Named]) {
        let Some(ep) = self.tools.get_mut(set) else {
            return;
        };
        if names.iter().any(|(n, _)| !ep.names.contains(n)) {
            crate::whole::grown(ep, names);
            self.specs.remove(set);
        }
    }

    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        let (set, name) = full.split_once('.').unwrap_or(("", full));
        if self.tools.get(set).is_some_and(crate::hosts::differs) {
            return open_spec(full);
        }
        if !self.specs.contains_key(set) {
            let listed = self.held_to_lock(set).and_then(|()| self.listed(set));
            // Where nobody is signed in, the next to ask may be.
            if listed.is_err() && self.tools.get(set).is_some_and(|e| e.oauth.is_some()) {
                return open_spec(full);
            }
            match listed {
                Ok(listed) => self.keep(set, &listed),
                // One that gives no list at all is taken at its word.
                Err(why) if why.to_lowercase().contains("method not found") => {
                    return open_spec(full);
                }
                Err(why) => {
                    self.unlisted.insert(set.to_string(), why);
                    return open_spec(full);
                }
            }
        }
        self.unlisted.remove(set);
        self.specs[set]
            .iter()
            .find(|s| s.name == name)
            .cloned()
            .unwrap_or_else(|| open_spec(full))
    }

    fn lacks(&mut self, full: &str) -> bool {
        self.tool_spec(full);
        let Some((set, name)) = full.split_once('.') else {
            return false;
        };
        let ep = self.tools.get(set);
        ep.is_some_and(|ep| without(ep, self.specs.get(set), name).is_some())
    }

    fn not_listed(&mut self, full: &str) -> Option<String> {
        let (set, name) = full.split_once('.')?;
        if let Some(why) = self.unlisted.get(set) {
            return Some(format!(
                "tools `{set}`: its server did not say which tools it has: {why}"
            ));
        }
        let ep = self.tools.get(set)?;
        let known = without(ep, self.specs.get(set), name)?;
        let has: Vec<&str> = known.iter().map(|s| s.name.as_str()).collect();
        let near = crate::check::near(name, has.into_iter());
        // Asked again, it may have it.
        self.specs.remove(set);
        Some(format!(
            "tools `{set}`: its server is not able to give `{}`: it lists no tool of that name{near}",
            ep.remote_name(name)
        ))
    }

    fn tool(&mut self, full: &str, args: &Value) -> Result<Value, String> {
        self.tool_keyed(full, args, "")
    }

    fn tool_keyed(&mut self, full: &str, args: &Value, key: &str) -> Result<Value, String> {
        // The secrets it is given, themselves, from here to the service.
        let its = (self.file.contract(full)).filter(|t| crate::secrets::takes(&self.file, t));
        let Some(its) = its else {
            return self.call_keyed(full, args, key);
        };
        let given = crate::secrets::opened(&self.file, its, args, self.tenant_folder.as_deref())?;
        self.opened = true;
        let answer = self.call_keyed(full, &given, key);
        self.opened = false;
        answer
    }

    fn resent(&mut self) -> Option<Value> {
        self.sent_again.borrow_mut().take()
    }

    fn paid(&mut self) -> Option<Value> {
        self.payment.borrow_mut().take()
    }

    fn agreed(&mut self, yes: Value) {
        self.yes = yes;
    }

    fn signed_for(&mut self) -> Option<Value> {
        self.signed.take()
    }

    fn judge(
        &mut self,
        agent: &AgentDecl,
        task: &str,
        prompt: &str,
        output: &Value,
    ) -> Option<bool> {
        self.judge_why(agent, task, prompt, output).map(|v| v.0)
    }

    fn judge_why(
        &mut self,
        agent: &AgentDecl,
        task: &str,
        prompt: &str,
        output: &Value,
    ) -> Option<(bool, String)> {
        let question = format!(
            "Judge this result.\n\nCriterion: {prompt}\n\nResult:\n{}\n\nCall `verdict` with pass true or false. When the answer is no, say in `why` in one short sentence what is wrong and what to change, so that whoever wrote the result can put it right.",
            serde_json::to_string_pretty(output).unwrap_or_default()
        );
        let tools = [ToolSpec {
            name: "verdict".into(),
            description: "Give the verdict.".into(),
            schema: json!({"type": "object", "properties": {"pass": {"type": "boolean"}, "why": {"type": "string"}}, "required": ["pass"]}),
        }];
        let turn = self
            .turn(&TurnRequest {
                agent,
                path: task,
                task,
                attempt: 1,
                turn: 0,
                system: &told_as(
                    agent,
                    "You check a result against one criterion. Be strict.",
                ),
                goal: prompt,
                reads: &[],
                wants: &crate::ast::Type::Bool,
                asked: None,
                conversation: None,
                messages: &[Msg::User(question)],
                tools: &tools,
                inputs: &Value::Null,
                scope: &Value::Null,
                stuck: 0,
                given: &Value::Null,
                key: "",
                halt: &Default::default(),
                begun: None,
                media: &[],
                same: Default::default(),
            })
            .map_err(|why| self.unanswered = Some(why))
            .ok()?;
        self.judged = (turn.input_tokens, turn.output_tokens);
        turn.calls
            .iter()
            .find(|c| c.name == "verdict")
            .and_then(|c| {
                let why = c.args["why"].as_str().unwrap_or("").trim().to_string();
                c.args["pass"].as_bool().map(|b| (b, why))
            })
    }

    fn judge_kit(
        &mut self,
        agent: &AgentDecl,
        task: &str,
        prompt: &str,
        output: &Value,
        kit: &crate::host::JudgeKit,
    ) -> Option<crate::host::Said> {
        let seen = if kit.media.is_empty() {
            String::new()
        } else {
            format!(
                "\n\nYou are shown {} picture(s) with this message, in this order: {}. They are part of what is judged.",
                kit.media.len(),
                kit.media.iter().map(|m| m.name().to_string()).collect::<Vec<_>>().join(", ")
            )
        };
        let sure = if kit.sure {
            " Also say in `sure` whether you are sure of your verdict: false when the result could reasonably be taken either way, or you cannot tell from what you are given."
        } else {
            ""
        };
        let question = format!(
            "Judge this result.\n\nCriterion: {prompt}\n\nResult:\n{}{seen}\n\nCall `verdict` with pass true or false. When the answer is no, say in `why` in one short sentence what is wrong and what to change, so that whoever wrote the result can put it right.{sure}",
            serde_json::to_string_pretty(output).unwrap_or_default()
        );
        let mut props = json!({"pass": {"type": "boolean"}, "why": {"type": "string"}});
        if kit.sure {
            props["sure"] = json!({"type": "boolean"});
        }
        let tools = [ToolSpec {
            name: "verdict".into(),
            description: "Give the verdict.".into(),
            schema: json!({"type": "object", "properties": props, "required": ["pass"]}),
        }];
        let turn = self
            .turn(&TurnRequest {
                agent,
                path: task,
                task,
                attempt: 1,
                turn: 0,
                system: &told_as(
                    agent,
                    "You check a result against one criterion. Be strict.",
                ),
                goal: prompt,
                reads: &[],
                wants: &crate::ast::Type::Bool,
                asked: None,
                conversation: None,
                messages: &[Msg::User(question)],
                tools: &tools,
                inputs: &kit.inputs,
                scope: &Value::Null,
                stuck: 0,
                given: &Value::Null,
                key: "",
                halt: &Default::default(),
                begun: None,
                media: &kit.media,
                same: Default::default(),
            })
            .map_err(|why| self.unanswered = Some(why))
            .ok()?;
        self.judged = (turn.input_tokens, turn.output_tokens);
        turn.calls
            .iter()
            .find(|c| c.name == "verdict")
            .and_then(|c| {
                let why = c.args["why"].as_str().unwrap_or("").trim().to_string();
                c.args["pass"].as_bool().map(|b| crate::host::Said {
                    pass: b,
                    why,
                    sure: c.args["sure"].as_bool(),
                })
            })
    }

    fn pick_one(
        &mut self,
        agent: &AgentDecl,
        task: &str,
        prompt: &str,
        candidates: &[Value],
    ) -> Option<(usize, String)> {
        let mut listed = String::new();
        for (i, c) in candidates.iter().enumerate() {
            listed.push_str(&format!(
                "\nCandidate {}:\n{}\n",
                i + 1,
                serde_json::to_string_pretty(c).unwrap_or_default()
            ));
        }
        let question = format!(
            "Several candidates were written for the same task. Choose the best one.\n\nWhat makes one better: {prompt}\n{listed}\nCall `pick` with `choice`, the number of the best candidate (1 to {}), and `why`, one short sentence on what makes it better than the others.",
            candidates.len()
        );
        let tools = [ToolSpec {
            name: "pick".into(),
            description: "Name the best candidate.".into(),
            schema: json!({"type": "object", "properties": {"choice": {"type": "integer"}, "why": {"type": "string"}}, "required": ["choice"]}),
        }];
        let turn = self
            .turn(&TurnRequest {
                agent,
                path: task,
                task,
                attempt: 1,
                turn: 0,
                system: &told_as(
                    agent,
                    "You choose the best of several candidates against one criterion. Be strict.",
                ),
                goal: prompt,
                reads: &[],
                wants: &crate::ast::Type::Int,
                asked: None,
                conversation: None,
                messages: &[Msg::User(question)],
                tools: &tools,
                inputs: &Value::Null,
                scope: &Value::Null,
                stuck: 0,
                given: &Value::Null,
                key: "",
                halt: &Default::default(),
                begun: None,
                media: &[],
                same: Default::default(),
            })
            .map_err(|why| self.unanswered = Some(why))
            .ok()?;
        self.judged = (turn.input_tokens, turn.output_tokens);
        turn.calls.iter().find(|c| c.name == "pick").and_then(|c| {
            let why = c.args["why"].as_str().unwrap_or("").trim().to_string();
            let n = c.args["choice"].as_u64().or_else(|| {
                c.args["choice"]
                    .as_str()
                    .and_then(|s| s.trim().parse().ok())
            })?;
            Some((n as usize, why))
        })
    }

    fn judge_silent(&mut self) -> Option<String> {
        self.unanswered.take()
    }

    fn judge_tokens(&mut self) -> (u64, u64) {
        std::mem::take(&mut self.judged)
    }

    fn handler(&mut self, call: &Call) -> Result<(), String> {
        let Some(ep) = self
            .handlers
            .iter()
            .find(|e| e.names.contains(&call.handler))
        else {
            return Err("no such handler".into());
        };
        let Some(url) = &ep.url else {
            return Err(format!("handlers `{}` has no `url`", ep.name));
        };
        let mut headers = vec![];
        if let Some(k) = key_of(&ep.key, "") {
            headers.push(("authorization", format!("Bearer {k}")));
        }
        let mut body = json!({
            "handler": call.handler, "hook": call.hook, "addr": call.addr, "path": call.path,
            "status": call.status, "reason": call.reason, "output": call.output, "scope": call.scope,
        });
        if let Some(event) = &call.event {
            body["event"] = event.clone();
        }
        self.post_within(url, &headers, &body, Some(call_limit(ep)))
            .map(|_| ())
    }
}

/// What a paid answer says of its payment.
fn settlement(r: &ureq::Response) -> Option<Value> {
    r.header("payment-response")
        .and_then(crate::x402::from_header)
}

/// Whether a Claude model sets its thinking by a token budget: the ones
/// released before adaptive thinking, which refuse the newer form.
/// Takes the model's reasoning out of a turn it took, once something said
/// before that turn has changed: a reasoning is good only for the very
/// conversation it was written in, and a model that holds it to that refuses
/// the whole request. All of it goes or none: a gap makes what follows it bad.
/// The older models that think by a budget do not look, and want the last one
/// back.
pub fn without_thinking(agent: &AgentDecl, raw: &mut Value) {
    if thinks_by_budget(&agent.model) {
        return;
    }
    if let Some(blocks) = raw.as_array_mut() {
        blocks.retain(|b| b["type"] != "thinking" && b["type"] != "redacted_thinking");
    }
    // Of the Responses API: what else it wrote is no longer named by an id,
    // which would be looked for beside its reasoning.
    if let Some(items) = raw.get_mut("items").and_then(Value::as_array_mut) {
        let had = items.len();
        items.retain(|i| i["type"] != "reasoning");
        if items.len() < had {
            responses::nameless(items);
        }
    }
}

fn thinks_by_budget(model: &str) -> bool {
    ["claude-3", "-4-0", "-4-1", "-4-5", "sonnet-4-2", "opus-4-2"]
        .iter()
        .any(|old| model.contains(old))
}

/// An answer without the thinking a server left in it: Qwen3's and
/// DeepSeek's `<think>…</think>` (or only its end, where the template
/// opened it), Gemma 4's `<|channel>thought…<channel|>`. Thinking cut off
/// before its end is left as it is: there is no answer after it to take.
pub fn answer_of(content: &str) -> &str {
    if let Some(at) = content.find("</think>") {
        return content[at + "</think>".len()..].trim_start();
    }
    if let Some(open) = content.find("<|channel>") {
        if let Some(close) = content[open..].find("<channel|>") {
            let after = &content[open + close + "<channel|>".len()..];
            return after.trim_start();
        }
    }
    content
}

/// The Claude models that think on every call: they refuse a request that
/// turns thinking off, whatever its effort.
pub fn always_thinks(model: &str) -> bool {
    ["opus-5-5", "opus-5-6", "sonnet-5-6", "fable-5", "mythos-5"]
        .iter()
        .any(|m| model.contains(m))
}

/// The Claude models that sample by their own default alone (from 4.7 on):
/// they refuse a request with a `temperature`, a `top_p` or a `top_k`.
/// Nothing is known of a name that is not one of theirs: a gateway's own.
pub fn samples_by_default(model: &str) -> bool {
    let older = ["claude-2", "claude-instant", "-4-6"];
    model.contains("claude")
        && !thinks_by_budget(model)
        && !older.iter().any(|old| model.contains(old))
}

/// The `thinking` field, the effort and the raised `max_tokens` of a request.
pub type ThinkingFields = (Option<Value>, Option<&'static str>, Option<u64>);

/// What a request to an Anthropic model carries for an agent's `thinking`:
/// the `thinking` field, the effort, and a `max_tokens` raised to leave room
/// for a token budget. `off` sends the form each model accepts, since some
/// models think when nothing is said.
pub fn thinking_fields(
    model: &str,
    level: Option<&str>,
    max_tokens: Option<i64>,
) -> Result<ThinkingFields, String> {
    let Some(level) = level else {
        return Ok((None, None, None));
    };
    if level == "off" {
        if thinks_by_budget(model) {
            // These think only when asked to.
            return Ok((None, None, None));
        }
        if always_thinks(model) {
            return Err(format!(
                "`thinking: off` cannot be kept: {model} thinks on every call; use `thinking: low` for the least thinking"
            ));
        }
        let off = if model.contains("sonnet-5-5") {
            "between_tools"
        } else {
            "disabled"
        };
        return Ok((Some(json!({"type": off})), None, None));
    }
    let effort: &'static str = match level {
        "low" => "low",
        "medium" => "medium",
        "high" => "high",
        "xhigh" => "xhigh",
        _ => "max",
    };
    if thinks_by_budget(model) {
        // The models from before adaptive thinking take a number of
        // tokens, which must stay under `max_tokens`.
        let budget: u64 = match level {
            "low" => 1024,
            "medium" => 4000,
            "high" => 10000,
            _ => 16000,
        };
        let room = max_tokens.unwrap_or(16000).max(0) as u64;
        return Ok((
            Some(json!({"type": "enabled", "budget_tokens": budget})),
            None,
            Some(room.max(budget + 2000)),
        ));
    }
    Ok((Some(json!({"type": "adaptive"})), Some(effort), None))
}

/// How long one call to a tool server or a handler may take.
/// What an OpenAI-shaped answer says of the prompt: the tokens worked
/// through afresh, and those the server already held from a call before.
/// The prompt's count holds both; the held part is said in
/// `prompt_tokens_details` by OpenAI and most servers of its shape (vLLM,
/// Groq, Gemini's), in `prompt_cache_hit_tokens` by DeepSeek, and in
/// `timings.cache_n` by llama.cpp's server.
fn prompt_tokens(v: &Value) -> (u64, u64) {
    let all = v["usage"]["prompt_tokens"].as_u64().unwrap_or(0);
    let held = [
        &v["usage"]["prompt_tokens_details"]["cached_tokens"],
        &v["usage"]["prompt_cache_hit_tokens"],
        &v["timings"]["cache_n"],
    ]
    .iter()
    .filter_map(|n| n.as_u64())
    .max()
    .unwrap_or(0)
    .min(all);
    (all - held, held)
}

/// What OpenAI is told so that the calls of one agent on one task go where
/// their common beginning is already held: the same for every call of it,
/// and saying nothing of the program.
fn cache_key(a: &AgentDecl, task: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (&a.name, &a.model, task).hash(&mut h);
    format!("leash-{:016x}", h.finish())
}

/// Why an answer was not waited for, and whose it was.
fn of_whom(shown: &str, why: String) -> String {
    match why == LOST {
        true => why,
        false => format!("{shown}: {why}"),
    }
}

/// A client of its own for one call, whose connection can be cut. As
/// `agent_for`, it goes to the address that was looked up and checked, and
/// past no proxy but to this machine.
fn through(wire: &Wire, url: &str, certs: &crate::tls::Certs) -> Result<ureq::Agent, String> {
    let addrs = crate::egress::pinned(url).filter(|_| !crate::egress::proxied(url));
    let client = crate::net::on_its_way(ureq::AgentBuilder::new(), url)
        .redirects(0)
        .timeout(Duration::from_secs(600));
    Ok(certs.client(url, wire.carry(client, addrs))?.build())
}

pub(crate) fn call_limit(ep: &Endpoint) -> Duration {
    let ms = ep
        .timeout
        .as_deref()
        .and_then(crate::expr::fine_ms)
        .unwrap_or(60_000);
    Duration::from_millis(ms.max(1) as u64)
}

/// The path of a request, or the address of a resource, with what the tool
/// was given in its places; what went there is taken out of `args`.
/// The path of a call, for whoever holds it to a rule before it is made.
pub(crate) fn path_of(tool: &ApiTool, args: &Value) -> Result<String, String> {
    filled(tool, &mut args.as_object().cloned().unwrap_or_default())
}

fn filled(tool: &ApiTool, args: &mut serde_json::Map<String, Value>) -> Result<String, String> {
    if let Some(name) = tool.whole_address() {
        let of = args.remove(name).unwrap_or_default();
        return address_as_given(tool, name, &of);
    }
    use crate::uri_template::{self as template, No};
    let pieces = template::read(&tool.path).map_err(|why| format!("`{}`: {why}", tool.name))?;
    let holes = tool.holes().unwrap_or_default();
    if let Some(h) = holes.iter().find(|h| !args.contains_key(h.name)) {
        if !h.op.leaves_out() {
            return Err(format!("`{}` needs `{}`", tool.name, h.name));
        }
    }
    let value = |name: &str| args.get(name).cloned().unwrap_or_default();
    let called = |name: &str| match tool.sent(name) {
        Some((crate::ast::Place::Query | crate::ast::Place::Own, called)) => encoded(called),
        _ => name.to_string(),
    };
    let path = template::fill(&pieces, value, called).map_err(|no| match no {
        No::None(name) => format!(
            "`{}`: `{name}` is {}, and the path `{}` needs it",
            tool.name,
            match value(name).is_null() {
                true => "none",
                false => "empty",
            },
            tool.path
        ),
        No::Climbs(name, given) => format!(
            "`{}`: `{name}` is `{given}`, which climbs out of the path `{}`",
            tool.name, tool.path
        ),
    })?;
    for h in &holes {
        args.remove(h.name);
    }
    Ok(path)
}

/// An address that a server gave (`resource "{+uri}"`), sent as it is.
fn address_as_given(tool: &ApiTool, name: &str, v: &Value) -> Result<String, String> {
    let said = crate::expr::text(v);
    let why = if v.is_null() || said.is_empty() {
        "is none"
    } else if !crate::net::has_a_scheme(&said) {
        "begins with no scheme (`docs://...`), as an address that a server lists does"
    } else if said.contains(|c: char| c.is_control() || c.is_whitespace()) {
        "holds a space or a line break, which an address does not"
    } else if said.split(['/', '\\']).any(crate::net::climbs) {
        "climbs with `..`, which no address that a server lists does"
    } else {
        return Ok(said);
    };
    let shown = crate::expr::short(v, 80);
    let tool = &tool.name;
    Err(format!("`{tool}`: `{name}` is {shown}, which {why}"))
}

/// An input as a header says it.
fn in_a_header(tool: &ApiTool, input: &str, name: &str, v: &Value) -> Result<String, String> {
    let text = crate::expr::text(v);
    match text.chars().all(|c| c == ' ' || c.is_ascii_graphic()) {
        true => Ok(text),
        false => Err(format!(
            "`{}`: `{input}` goes in the header \"{name}\", which is one line of plain letters, digits and signs: {}",
            tool.name,
            crate::expr::short(v, 80)
        )),
    }
}

/// What `headers { "X-Run": "run-{id}" }` gives, as one line. It may hold a
/// secret: what it is is not said.
fn made_header(tool: &ApiTool, name: &str, v: &Value) -> Result<String, String> {
    let text = crate::expr::text(v);
    match text.chars().all(|c| c == ' ' || c.is_ascii_graphic()) {
        true => Ok(text),
        false => Err(format!(
            "`{}`: its header {name:?} is one line of plain letters, digits and signs, and what it was made of holds something else",
            tool.name
        )),
    }
}

/// An input as the query says it: a list of plain values once for each of
/// them (`tag=a&tag=b`), and any other value as the text it is. One that is
/// none is not asked for: `?cursor=none` would be the word.
fn in_an_address(name: &str, v: &Value, ty: Option<&Type>) -> Vec<(String, String)> {
    let one = |v: &Value| (name.to_string(), crate::expr::text(v));
    match (v, ty.map(Type::solid)) {
        (Value::Null, _) => vec![],
        (Value::Array(all), Some(Type::List(of)))
            if !matches!(of.solid(), Type::Json | Type::List(_) | Type::Map(_))
                && !(all.iter())
                    .any(|v| v.is_object() && crate::money::Money::read(v).is_err()) =>
        {
            all.iter().filter(|v| !v.is_null()).map(one).collect()
        }
        _ => vec![one(v)],
    }
}

/// A text as it may stand in a path or a query.
pub(crate) fn encoded(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// A schema drawn as the value it describes, with a place to fill in for each
/// leaf. A small model shown `{"type": "string"}` hands in `{"type": "string"}`;
/// shown `"<text>"`, it writes the text.
fn shape_of(schema: &Value) -> String {
    let drawn = drawn_as(schema);
    // What the program says of a field, said where it is filled in.
    match schema["description"].as_str() {
        Some(d) if drawn.ends_with('>') || drawn.ends_with(">\"") => {
            let at = drawn.rfind('>').unwrap_or(drawn.len());
            format!("{}: {d}{}", &drawn[..at], &drawn[at..])
        }
        _ => drawn,
    }
}

fn drawn_as(schema: &Value) -> String {
    if let Some(options) = schema["enum"].as_array() {
        // A range of whole numbers said as its values: said as a range.
        if let (true, Some(lo), Some(hi)) = (
            options.len() > 12,
            schema["minimum"].as_i64(),
            schema["maximum"].as_i64(),
        ) {
            return format!("<whole number from {lo} to {hi}>");
        }
        let all: Vec<String> = options.iter().map(Value::to_string).collect();
        return format!("<one of {}>", all.join(", "));
    }
    match schema["type"].as_str() {
        Some("string") => "\"<text>\"".into(),
        Some("integer") => "<whole number>".into(),
        Some("number") => "<number>".into(),
        Some("boolean") => "<true or false>".into(),
        Some("array") => format!("[{}, ...]", shape_of(&schema["items"])),
        Some("object") => {
            let fields: Vec<String> = schema["properties"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(k, v)| format!("\"{k}\": {}", shape_of(v)))
                .collect();
            format!("{{{}}}", fields.join(", "))
        }
        _ => "<value>".into(),
    }
}

fn spec_of(t: &Value) -> ToolSpec {
    ToolSpec {
        name: t["name"].as_str().unwrap_or("").to_string(),
        description: t["description"].as_str().unwrap_or("").to_string(),
        schema: if t["inputSchema"].is_object() {
            t["inputSchema"].clone()
        } else {
            json!({"type": "object"})
        },
    }
}

/// A schema as it is written into a prompt: a range of whole numbers said as
/// its values (for the server that writes under the shape) is said to the
/// model as its least and its most, not as four hundred numbers.
fn brief(schema: &Value) -> Value {
    match schema {
        Value::Object(m) => {
            let long = m
                .get("enum")
                .and_then(Value::as_array)
                .is_some_and(|e| e.len() > 12)
                && m.contains_key("minimum")
                && m.contains_key("maximum");
            Value::Object(
                m.iter()
                    .filter(|(k, _)| !(long && k.as_str() == "enum"))
                    .map(|(k, v)| (k.clone(), brief(v)))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.iter().map(brief).collect()),
        other => other.clone(),
    }
}

#[cfg(test)]
mod thinking_tests {
    use super::*;

    #[test]
    fn off_turns_thinking_off_where_the_model_thinks_by_default() {
        let (t, e, _) = thinking_fields("claude-haiku-5-5", Some("off"), None).unwrap();
        assert_eq!(t, Some(json!({"type": "disabled"})));
        assert_eq!(e, None);
        let (t, _, _) = thinking_fields("claude-sonnet-5-5", Some("off"), None).unwrap();
        assert_eq!(t, Some(json!({"type": "between_tools"})));
        let (t, _, _) = thinking_fields("claude-opus-4-8", Some("off"), None).unwrap();
        assert_eq!(t, Some(json!({"type": "disabled"})));
    }

    #[test]
    fn off_is_refused_where_the_model_always_thinks() {
        for m in ["claude-opus-5-5", "claude-fable-5-2", "claude-mythos-5-1"] {
            let err = thinking_fields(m, Some("off"), None).unwrap_err();
            assert!(err.contains("thinks on every call"), "{err}");
        }
    }

    #[test]
    fn unset_says_nothing_and_old_models_take_a_budget() {
        assert_eq!(
            thinking_fields("claude-haiku-5-5", None, None).unwrap(),
            (None, None, None)
        );
        assert_eq!(
            thinking_fields("claude-haiku-4-5", Some("off"), None).unwrap(),
            (None, None, None)
        );
        let (t, e, room) = thinking_fields("claude-haiku-4-5", Some("medium"), Some(1000)).unwrap();
        assert_eq!(t, Some(json!({"type": "enabled", "budget_tokens": 4000})));
        assert_eq!((e, room), (None, Some(6000)));
        let (t, e, room) = thinking_fields("claude-opus-5-5", Some("high"), None).unwrap();
        assert_eq!(
            (t, e, room),
            (Some(json!({"type": "adaptive"})), Some("high"), None)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_server_held_is_read_in_its_own_words() {
        let held = |usage: Value, timings: Value| {
            prompt_tokens(&json!({"usage": usage, "timings": timings}))
        };
        let openai =
            json!({"prompt_tokens": 1200, "prompt_tokens_details": {"cached_tokens": 1024}});
        assert_eq!(held(openai, Value::Null), (176, 1024));
        let deepseek = json!({"prompt_tokens": 900, "prompt_cache_hit_tokens": 640, "prompt_cache_miss_tokens": 260});
        assert_eq!(held(deepseek, Value::Null), (260, 640));
        let llama = json!({"prompt_tokens": 500});
        assert_eq!(
            held(llama, json!({"cache_n": 420, "prompt_n": 80})),
            (80, 420)
        );
        // Nothing said: all of it was sent afresh; more said than sent: no
        // more than was sent.
        assert_eq!(held(json!({"prompt_tokens": 70}), Value::Null), (70, 0));
        let odd = json!({"prompt_tokens": 70, "prompt_tokens_details": {"cached_tokens": 99}});
        assert_eq!(held(odd, Value::Null), (0, 70));
    }

    #[test]
    fn the_cache_key_is_one_for_an_agent_on_a_task_and_says_nothing_of_it() {
        let mut a = AgentDecl {
            name: "desk".into(),
            model: "a-model".into(),
            ..Default::default()
        };
        let k = cache_key(&a, "sort");
        assert_eq!(k, cache_key(&a, "sort"));
        assert_ne!(k, cache_key(&a, "reply"));
        assert!(
            !k.contains("desk") && !k.contains("sort") && k.len() <= 64,
            "{k}"
        );
        a.name = "other".into();
        assert_ne!(k, cache_key(&a, "sort"));
    }

    #[test]
    fn a_turn_after_the_first_marks_where_it_ends_and_where_the_last_one_ended() {
        let tool = |n: &str| ToolSpec {
            name: n.into(),
            description: String::new(),
            schema: json!({}),
        };
        let said = |calls: usize| Msg::Assistant {
            raw: json!([]),
            text: String::new(),
            calls: vec![ToolCall {
                id: format!("c{calls}"),
                name: "fetch".into(),
                args: json!({}),
            }],
        };
        let results = || Msg::ToolResults(vec![]);
        let wire = |sent: &[Msg]| -> Vec<Value> {
            sent.iter()
                .map(|m| match m {
                    Msg::User(t) | Msg::Earlier { text: t, .. } => json!({"role": "user", "content": t}),
                    Msg::Assistant { .. } => json!({"role": "assistant", "content": [{"type": "thinking", "thinking": ""}]}),
                    Msg::ToolResults(_) => json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": "c", "content": "r"}]}),
                })
                .collect()
        };
        let marked = |m: &[Value]| -> Vec<usize> {
            m.iter()
                .enumerate()
                .filter(|(_, m)| m.to_string().contains("cache_control"))
                .map(|(i, _)| i)
                .collect()
        };
        let working = [tool("submit"), tool("calc"), tool("fetch")];
        // A first turn with a tool to work with: its message is kept, and
        // becomes a block to carry the mark.
        let sent = [Msg::User("the task".into())];
        let mut m = wire(&sent);
        keep_conversation(&mut m, &sent, &working);
        assert_eq!(marked(&m), vec![0]);
        assert_eq!(
            m[0]["content"],
            json!([{"type": "text", "text": "the task", "cache_control": {"type": "ephemeral"}}])
        );
        // A judge's one turn, or a task with nothing but `calc`: not kept.
        for tools in [vec![tool("verdict")], vec![tool("submit"), tool("calc")]] {
            let mut m = wire(&sent);
            keep_conversation(&mut m, &sent, &tools);
            assert_eq!(marked(&m), Vec::<usize>::new());
        }
        // Later turns: two marks, on the engine's own messages only.
        let sent = [
            Msg::User("the task".into()),
            said(1),
            results(),
            said(2),
            results(),
            said(3),
            Msg::User("Answer again.".into()),
        ];
        let mut m = wire(&sent);
        keep_conversation(&mut m, &sent, &working);
        assert_eq!(marked(&m), vec![4, 6]);
        assert_eq!(
            m[4]["content"][0]["cache_control"],
            json!({"type": "ephemeral"})
        );
        assert_eq!(m[6]["content"][0]["text"], "Answer again.");
    }

    /// A request, when it came, and when its answer ended.
    type Asked = (Value, std::time::Instant, std::time::Instant);

    /// A model server that streams: each answer begins at once and ends
    /// after `takes`; its first one breaks off before the end if `breaks`.
    /// What it was sent, with when it came and when its answer ended.
    fn streams(
        takes: Duration,
        breaks: bool,
    ) -> (String, std::sync::Arc<std::sync::Mutex<Vec<Asked>>>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let heard: std::sync::Arc<std::sync::Mutex<Vec<_>>> = Default::default();
        let sink = heard.clone();
        std::thread::spawn(move || {
            for (i, stream) in listener.incoming().flatten().enumerate() {
                let sink = sink.clone();
                std::thread::spawn(move || {
                    let came = std::time::Instant::now();
                    let mut reader = BufReader::new(&stream);
                    let mut length = 0;
                    loop {
                        let mut line = String::new();
                        reader.read_line(&mut line).unwrap();
                        if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                            length = v.trim().parse().unwrap();
                        }
                        if line.trim().is_empty() {
                            break;
                        }
                    }
                    let mut body = vec![0u8; length];
                    reader.read_exact(&mut body).unwrap();
                    let body: Value = serde_json::from_slice(&body).unwrap();
                    let mut out = &stream;
                    let text = json!({"kind": "other"}).to_string();
                    if body["stream"] == true {
                        write!(out, "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n").unwrap();
                        let mut say = |v: Value| write!(out, "data: {v}\n\n").unwrap();
                        say(
                            json!({"type": "message_start", "message": {"usage": {"input_tokens": 9}}}),
                        );
                        std::thread::sleep(takes);
                        if !(breaks && i == 0) {
                            say(
                                json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
                            );
                            say(
                                json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}}),
                            );
                            say(
                                json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 3}}),
                            );
                        }
                    } else {
                        std::thread::sleep(takes);
                        let v = json!({"content": [{"type": "text", "text": text}], "stop_reason": "end_turn",
                            "usage": {"input_tokens": 9, "output_tokens": 3}})
                        .to_string();
                        write!(
                            out,
                            "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{v}",
                            v.len()
                        )
                        .unwrap();
                    }
                    sink.lock()
                        .unwrap()
                        .push((body, came, std::time::Instant::now()));
                });
            }
        });
        (url, heard)
    }

    /// Plays the first turn of three items of a loop, side by side.
    fn three_items(url: &str) -> Vec<Result<Turn, String>> {
        let p = crate::Program::parse(&format!(
            r#"agent a {{ provider: anthropic url: "{url}" model: "claude-haiku-5-5" system: "You sort letters." }}
main() {{ return "x" }}"#
        ))
        .unwrap();
        let mut host = LiveHost::new(&p.file);
        host.stream_ahead = true;
        let agent = p.file.agent("a").unwrap();
        let tools = [ToolSpec {
            name: "submit".into(),
            description: String::new(),
            schema: json!({"type": "object", "properties": {"kind": {"type": "string"}}, "required": ["kind"]}),
        }];
        let opening = "Sort this letter. ".repeat(80);
        std::thread::scope(|s| {
            let all: Vec<_> = (0..3)
                .map(|i| {
                    let (mut host, tools, opening) = (host.clone(), &tools, &opening);
                    s.spawn(move || {
                        // They leave in this order, and close together.
                        std::thread::sleep(Duration::from_millis(40 * i));
                        host.turn(&TurnRequest {
                            agent,
                            path: "main/sort",
                            task: "sort",
                            attempt: 1,
                            turn: 0,
                            system: "You sort letters.",
                            goal: "",
                            reads: &[],
                            wants: &crate::ast::Type::Text,
                            asked: None,
                            conversation: None,
                            messages: &[Msg::User(format!("{opening}Letter {i}"))],
                            tools,
                            inputs: &Value::Null,
                            scope: &Value::Null,
                            stuck: 0,
                            given: &Value::Null,
                            key: "k",
                            halt: &Default::default(),
                            begun: None,
                            media: &[],
                            same: crate::host::Same {
                                opening,
                                looped: true,
                                own_system: false,
                            },
                        })
                    })
                })
                .collect();
            all.into_iter().map(|t| t.join().unwrap()).collect()
        })
    }

    /// The items that follow leave as soon as the first answer has begun,
    /// well before it has ended; and only the call that goes ahead streams.
    #[test]
    fn the_rest_of_a_loop_leaves_when_the_first_answer_begins() {
        let (url, heard) = streams(Duration::from_millis(900), false);
        for turn in three_items(&url) {
            let turn = turn.unwrap();
            assert_eq!((turn.input_tokens, turn.output_tokens), (9, 3));
        }
        // An answer is read before the one who gave it has written it down.
        while heard.lock().unwrap().len() < 3 {
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut heard = heard.lock().unwrap();
        heard.sort_by_key(|h| h.1);
        let streamed: Vec<bool> = heard.iter().map(|h| h.0["stream"] == true).collect();
        assert_eq!(streamed, [true, false, false]);
        assert!(heard[1..].iter().all(|h| h.1 < heard[0].2));
    }

    /// A stream that breaks off is no failed attempt: the call is made again
    /// and answered whole.
    #[test]
    fn a_first_answer_that_breaks_off_is_asked_for_again() {
        let (url, heard) = streams(Duration::ZERO, true);
        assert!(three_items(&url).iter().all(Result::is_ok));
        // As above: the last answer is read before it is written down.
        let since = std::time::Instant::now();
        while heard.lock().unwrap().len() < 4 && since.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let heard = heard.lock().unwrap();
        assert_eq!(heard.len(), 4);
        assert_eq!(heard.iter().filter(|h| h.0["stream"] == true).count(), 1);
    }

    #[test]
    fn a_field_is_drawn_with_what_the_program_says_of_it() {
        let s = json!({"type": "object", "properties": {
            "vendor": {"type": "string", "description": "as printed at the top"},
            "days": {"type": "integer"},
        }});
        assert_eq!(
            shape_of(&s),
            r#"{"vendor": "<text: as printed at the top>", "days": <whole number>}"#
        );
    }
}

/// Anthropic's own address.
const ANTHROPIC: &str = "https://api.anthropic.com";

/// The starts of the calls this process has sent, whichever run they are of.
static STARTS: std::sync::OnceLock<crate::kept::Starts> = std::sync::OnceLock::new();

/// The shortest beginning of a message, in bytes, that is kept apart: under
/// it, a mark saves next to nothing.
const WORTH_KEEPING: usize = 200;

/// What a provider keeps of a first turn, as a fingerprint: whom it is sent
/// to and under which key, the model, the tools, the system text, the shape
/// of the result, and how the message begins.
fn start_of(url: &str, headers: &[(&str, String)], body: &Value, opening: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (url, headers).hash(&mut h);
    for part in ["model", "tools", "system", "output_config", "thinking"] {
        body[part].to_string().hash(&mut h);
    }
    opening.hash(&mut h);
    h.finish()
}

/// About how many tokens the start of a first turn comes to: five
/// characters for two tokens (checks and shapes are dense: two characters a
/// token on the fourth race, as Claude Haiku 5.5 counted them), and what the
/// API adds of its own to a call with tools and to one under a shape. Taken
/// for too long, a short start costs a wait of a second or two once; for too
/// short, a long one is written by every call that leaves with the first.
fn likely_tokens(body: &Value, opening: &str) -> usize {
    let words = |v: &Value| match v {
        Value::Null => 0,
        v => v.to_string().len(),
    };
    let shape = words(&body["output_config"]["format"]["schema"]);
    (words(&body["tools"]) + words(&body["system"]) + shape + opening.len()) * 2 / 5
        + if body["tools"].is_null() { 0 } else { 250 }
        + if shape == 0 { 0 } else { 100 }
}

/// What a judge is told: its own `system` text, as in every turn it takes,
/// then what this turn is for.
fn told_as(agent: &AgentDecl, what: &str) -> String {
    match agent.system.as_deref().map(str::trim) {
        Some(own) if !own.is_empty() => format!("{own}\n\n{what}"),
        _ => what.to_string(),
    }
}

/// Within a task, every turn sends the whole conversation again: the task's
/// message, a skill the model loaded, every tool's answer. The last message
/// of each turn is marked to be kept, so the next turn reads everything
/// before its own new part from the provider's cache (at a twentieth or a
/// tenth of the price) instead of sending it afresh; the message the turn
/// before ended on is marked too, where the provider already holds it, so
/// that a long turn in between (many blocks) does not lose the place it
/// reads back from. With the tools and the system text, that is four marks
/// at most, the most the API takes. Only messages the engine writes are
/// marked: the model's own turns go back untouched.
///
/// A first turn is marked only where the model has a tool to work with
/// besides the one it answers through (`submit`, a judge's `verdict`) and
/// `calc`: without one, it mostly answers in that one turn, and what is
/// written to the cache there would never be read back (writing costs a
/// quarter more).
fn keep_conversation(messages: &mut [Value], sent: &[Msg], tools: &[ToolSpec]) {
    let first_turn = !sent.iter().any(|m| matches!(m, Msg::Assistant { .. }));
    let works = tools.iter().filter(|t| t.name != "calc").count() > 1;
    if first_turn && !works {
        return;
    }
    let mut marks = vec![messages.len().wrapping_sub(1)];
    // Where the turn before ended: just before the model's last answer.
    if let Some(i) = sent
        .iter()
        .rposition(|m| matches!(m, Msg::Assistant { .. }))
    {
        if i > 0 {
            // (An earlier turn with its calls is several messages.)
            marks.push(i - 1 + messages.len().saturating_sub(sent.len()));
        }
    }
    for i in marks {
        if let Some(m) = messages.get_mut(i).filter(|m| m["role"] == "user") {
            keep_message(m);
        }
    }
}

/// How much of what a service says when it refuses is kept and passed on.
const SAID: usize = 1000;

fn cut(said: &str) -> String {
    match said.char_indices().nth(SAID) {
        Some((at, _)) => format!("{}…", &said[..at]),
        None => said.to_string(),
    }
}

/// What the usage of an answer says the model read.
const READ_TOKENS: [&str; 3] = [
    "input_tokens",
    "cache_read_input_tokens",
    "cache_creation_input_tokens",
];

/// Marks a message to be kept, with all that stands before it.
fn keep_message(m: &mut Value) {
    if let Some(t) = m["content"].as_str() {
        m["content"] = json!([{"type": "text", "text": t}]);
    }
    if let Some(last) = m["content"].as_array_mut().and_then(|b| b.last_mut()) {
        last["cache_control"] = json!({"type": "ephemeral"});
    }
}

/// Whether an address is that of a PDF.
fn a_pdf(u: &str) -> bool {
    u.split(['?', '#'])
        .next()
        .unwrap_or(u)
        .to_ascii_lowercase()
        .ends_with(".pdf")
}

/// A file as Anthropic's messages take it: a picture as an image block, a
/// PDF as a document block; its bytes in base64, or its address for the
/// provider to fetch.
fn anthropic_part(m: &crate::host::Attachment) -> Value {
    use crate::host::Attachment;
    match m {
        Attachment::File { name, mime, bytes } if mime == "application/pdf" => json!({
            "type": "document", "title": name, "source": {
            "type": "base64", "media_type": mime, "data": crate::endpoint::base64(bytes)}}),
        Attachment::File { mime, bytes, .. } => json!({"type": "image", "source": {
            "type": "base64", "media_type": mime, "data": crate::endpoint::base64(bytes)}}),
        Attachment::Url(u) if a_pdf(u) => {
            json!({"type": "document", "source": {"type": "url", "url": u}})
        }
        Attachment::Url(u) => json!({"type": "image", "source": {"type": "url", "url": u}}),
    }
}

/// A file as chat completions take it: a picture as `image_url` (a data
/// address, or its own), a PDF as a `file` part, a recording as
/// `input_audio` (WAV or MP3).
fn openai_part(m: &crate::host::Attachment) -> Value {
    use crate::host::Attachment;
    match m {
        Attachment::File { name, mime, bytes }
            if !mime.starts_with("image/") && !mime.starts_with("audio/") =>
        {
            json!({"type": "file", "file": {"filename": name,
                "file_data": format!("data:{mime};base64,{}", crate::endpoint::base64(bytes))}})
        }
        Attachment::File { mime, bytes, .. } if mime.starts_with("audio/") => json!({
            "type": "input_audio", "input_audio": {"data": crate::endpoint::base64(bytes),
            "format": if mime == "audio/mpeg" { "mp3" } else { "wav" }}}),
        Attachment::File { mime, bytes, .. } => json!({"type": "image_url", "image_url": {
            "url": format!("data:{mime};base64,{}", crate::endpoint::base64(bytes))}}),
        Attachment::Url(u) => json!({"type": "image_url", "image_url": {"url": u}}),
    }
}

/// A file as Leash's own turn contract carries it (`provider: http`).
fn custom_file(m: &crate::host::Attachment) -> Value {
    use crate::host::Attachment;
    match m {
        Attachment::File { name, mime, bytes } => json!({"name": name, "mime": mime,
            "size": bytes.len(), "sha256": crate::seen::sha256(bytes),
            "data": crate::endpoint::base64(bytes)}),
        Attachment::Url(u) => json!({"name": m.name(), "url": u}),
    }
}

/// What the server of a set lists, where it is asked and the tool is not on
/// it. One with a contract is described by the program, and not looked for.
fn without<'s>(
    ep: &Endpoint,
    listed: Option<&'s Vec<ToolSpec>>,
    name: &str,
) -> Option<&'s Vec<ToolSpec>> {
    let its =
        crate::tools_lock::listed_by_server(ep) && ep.contracts.iter().all(|c| c.name != name);
    listed.filter(|l| its && !l.iter().any(|s| s.name == name))
}
