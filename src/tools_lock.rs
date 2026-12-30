//! `tools.lock`: what each MCP tool's server said of it the day a person
//! looked and said yes.
//!
//! A tool on an MCP server is described by the server, and the server can
//! change that any day: another argument, or a description rewritten to say
//! something to the model. The lock holds a fingerprint of each tool's name,
//! description and arguments as served. A run does not begin while a locked
//! tool no longer matches: a person reads what changed and locks again.

use crate::ast::{ApiTool, File};
use crate::live::LiveHost;
use crate::Program;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

/// A lock as it is read: the fingerprint of each tool locked, by its name.
pub type Lock = BTreeMap<String, String>;

pub const FILE: &str = "tools.lock";

/// The lock beside a program, if it has one.
pub fn read(root: &Path) -> Result<Option<Lock>, String> {
    let path = root.join(FILE);
    // (Through what an editor holds: a rename is tried on the lock too.)
    let text = match crate::read_source(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let v: Value =
        serde_json::from_str(&text).map_err(|e| format!("{}: not JSON: {e}", path.display()))?;
    let Some(tools) = v["tools"].as_object() else {
        return Err(format!(
            "{}: no `tools`: write it again with `leash tools lock`",
            path.display()
        ));
    };
    let mut lock = BTreeMap::new();
    for (name, entry) in tools {
        let sha = entry["sha256"]
            .as_str()
            .filter(|s| s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit()));
        let Some(sha) = sha else {
            return Err(format!(
                "{}: `{name}` has no fingerprint: write it again with `leash tools lock`",
                path.display()
            ));
        };
        lock.insert(name.clone(), sha.to_string());
    }
    Ok(Some(lock))
}

/// Keys in order at every depth, so the same tool has the same fingerprint
/// however its server happens to write it.
fn canonical(v: &Value) -> String {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            let fields: Vec<String> = keys
                .iter()
                .map(|k| format!("{}:{}", Value::from(k.as_str()), canonical(&m[*k])))
                .collect();
            format!("{{{}}}", fields.join(","))
        }
        Value::Array(items) => {
            let all: Vec<String> = items.iter().map(canonical).collect();
            format!("[{}]", all.join(","))
        }
        other => other.to_string(),
    }
}

/// A tool as its server lists it, reduced to what a model is told of it.
pub fn fingerprint(tool: &Value) -> String {
    use sha2::{Digest, Sha256};
    let told = json!({
        "name": tool["name"],
        "description": tool["description"],
        "inputSchema": tool["inputSchema"],
    });
    let mut h = Sha256::new();
    h.update(canonical(&told).as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether a tool is one that a server let in whole (`use: all`) has gained
/// since the lock: it is not offered until it is locked too, and stops
/// nothing.
pub fn is_new(file: &File, s: &Seen) -> bool {
    let set = s.full.split_once('.').map(|(set, _)| set);
    s.locked.is_none()
        && crate::whole::sets(file).iter().any(|x| Some(*x) == set)
        && file.contract(&s.full).is_none()
}

/// The names of the tools a server lists.
pub fn names_of(listed: &[Value]) -> Vec<String> {
    let names = listed.iter().filter_map(|t| t["name"].as_str());
    names.map(String::from).collect()
}

/// The kinds of JSON a schema takes, as far as it says: none where it is
/// written in a way this does not follow, and then nothing is held to it.
fn kinds(schema: &Value, whole: &Value, deep: usize) -> Option<Vec<String>> {
    let of = |v: &Value| {
        let kind = match v {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(n) if n.is_f64() => "number",
            Value::Number(_) => "integer",
            Value::String(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        };
        kind.to_string()
    };
    if let Some(at) = schema["$ref"].as_str() {
        let to = at.strip_prefix('#').and_then(|p| whole.pointer(p))?;
        return (deep < 8).then(|| kinds(to, whole, deep + 1)).flatten();
    }
    for any in ["anyOf", "oneOf"] {
        if let Some(each) = schema[any].as_array().filter(|_| deep < 8) {
            let all: Option<Vec<_>> = (each.iter().map(|s| kinds(s, whole, deep + 1))).collect();
            return all.map(|k| k.concat());
        }
    }
    match &schema["type"] {
        Value::String(k) => Some(vec![k.clone()]),
        Value::Array(ks) => ks.iter().map(|k| k.as_str().map(String::from)).collect(),
        _ => match schema.get("const") {
            Some(v) => Some(vec![of(v)]),
            None => Some(schema["enum"].as_array()?.iter().map(of).collect()),
        },
    }
}

/// Where no value of the one schema is one of the other: what it is called,
/// what is given there, and what is taken. A number may be a whole one, so
/// the two are not told apart.
fn unlike(
    name: &str,
    (ours, us): (&Value, &Value),
    (theirs, them): (&Value, &Value),
    deep: usize,
) -> Option<String> {
    let number = |k: &str| match k {
        "integer" => "number".to_string(),
        k => k.to_string(),
    };
    let (given, taken) = (kinds(ours, us, 0)?, kinds(theirs, them, 0)?);
    let same = |k: &String| k != "null" && taken.iter().any(|t| number(t) == number(k));
    if !given.iter().any(same) {
        let said = |ks: &[String]| {
            let ks: Vec<String> = (ks.iter().filter(|k| *k != "null"))
                .map(|k| match k.as_str() {
                    "integer" => "a whole number (`integer`)".to_string(),
                    "number" => "a number".to_string(),
                    "string" => "a text (`string`)".to_string(),
                    "boolean" => "a yes or no (`boolean`)".to_string(),
                    "array" => "a list (`array`)".to_string(),
                    "object" => "a record (`object`)".to_string(),
                    k => format!("`{k}`"),
                })
                .collect();
            ks.join(" or ")
        };
        return Some(format!(
            "the program gives it `{name}` as {}, and the server's tool takes {}",
            said(&given),
            said(&taken)
        ));
    }
    if deep >= 8 {
        return None;
    }
    if let (true, true) = (ours["items"].is_object(), theirs["items"].is_object()) {
        let (o, t) = ((&ours["items"], us), (&theirs["items"], them));
        return unlike(&format!("{name}[]"), o, t, deep + 1);
    }
    let (o, t) = (
        ours["properties"].as_object()?,
        theirs["properties"].as_object()?,
    );
    o.iter().find_map(|(n, s)| {
        let its = t.get(n)?;
        unlike(&format!("{name}.{n}"), (s, us), (its, them), deep + 1)
    })
}

/// Where a contract and what the server lists do not say the same thing
/// about a tool's arguments: their names, those it needs, and their types
/// where nothing that is given could be taken.
fn disagreement(file: &File, contract: &ApiTool, served: &Value) -> Option<String> {
    // `body args`: what it is given is known at the call.
    if contract.whole.is_some() {
        return None;
    }
    // A header of the request is not for the tool.
    let sent = |n: &str| contract.sent(n).is_none();
    let props = served["inputSchema"]["properties"].as_object();
    // A server that names no argument takes whatever it is given.
    let has = |n: &str| props.is_none_or(|p| p.contains_key(n));
    if let Some((name, _)) = contract.inputs.iter().find(|(n, _)| sent(n) && !has(n)) {
        return Some(format!(
            "the program gives it `{name}`, which the server's tool does not take"
        ));
    }
    let required = served["inputSchema"]["required"].as_array();
    let needs = || required.into_iter().flatten().filter_map(Value::as_str);
    let missing = needs().find(|r| !contract.inputs.iter().any(|(n, _)| n == r && sent(n)));
    if let Some(r) = missing {
        return Some(format!(
            "the server's tool needs `{r}`, which the program's `input` leaves out"
        ));
    }
    let open = |n: &str| {
        (contract.optional.iter().any(|o| o == n)) && !contract.defaults.iter().any(|(d, _)| d == n)
    };
    if let Some(r) = needs().find(|r| open(r)) {
        return Some(format!(
            "the server's tool needs `{r}`, which a call of the program may leave out"
        ));
    }
    let all = &served["inputSchema"];
    contract.inputs.iter().find_map(|(n, ty)| {
        // How a file goes is the engine's to say.
        if !sent(n) || crate::sent::holds_a_file(ty, file) {
            return None;
        }
        let ours = crate::expr::schema(ty, file);
        unlike(n, (&ours, &ours), (&all["properties"][n], all), 0)
    })
}

/// One MCP tool the program lets in, as found on its server.
#[derive(Debug)]
pub struct Seen {
    pub full: String,
    pub sha: String,
    pub description: String,
    /// What is wrong with it, when something is.
    pub problem: Option<String>,
    /// The fingerprint in the lock, when it has one.
    pub locked: Option<String>,
}

/// Every MCP tool the program lets in, asked of its server now. The host
/// keeps each listing: what it goes on to tell an agent of a tool is what
/// was looked at here.
pub fn look(file: &File, host: &mut LiveHost) -> Result<Vec<Seen>, String> {
    look_by(file, file.lock.as_ref(), host, Which::Every)
}

/// Whose servers are asked. One whose calls act on people's own accounts
/// lists its tools to who is signed in there.
#[derive(Clone, Copy)]
enum Which<'s> {
    /// All, as the person the host was told of (`leash tools lock . --for`).
    Every,
    /// Those that need no person, as a run begins.
    Ours,
    /// This one, on the account the run is about to use.
    One(&'s str),
}

/// Whether the engine asks an MCP server for the tools of this set.
/// (One whose address differs from call to call is no one server.)
pub fn listed_by_server(e: &crate::ast::Endpoint) -> bool {
    !crate::hosts::differs(e)
        && e.apis.is_empty()
        && e.header.is_none()
        && !e.builtin
        && !e.workflows
        && !e.cli
        && !e.hub
}

/// The same, held to a lock other than the one the program was read with.
fn look_by(
    file: &File,
    lock: Option<&Lock>,
    host: &mut LiveHost,
    which: Which,
) -> Result<Vec<Seen>, String> {
    let mut seen = vec![];
    for e in file.tools.iter().filter(|e| listed_by_server(e)) {
        let each = crate::accounts::is_own(e);
        match which {
            Which::Ours if each => continue,
            Which::One(set) if e.name != set => continue,
            Which::Every if each => host.asks_as_person(&e.name)?,
            _ => {}
        }
        // `use: all`: whatever its server lists, and whatever was locked.
        let spelled = match e.all {
            false => None,
            true => {
                let listed = host.listed(&e.name).map_err(|m| {
                    format!("tools `{}`: its server could not be asked: {m}", e.name)
                })?;
                let mut e = e.clone();
                let named = crate::whole::named(file, &e.name, &names_of(&listed));
                crate::whole::grown(&mut e, &named);
                let locked = lock.iter().flat_map(|l| l.keys());
                for full in locked {
                    let own = full.strip_prefix(&format!("{}.", e.name));
                    if let Some(own) = own.filter(|n| !e.names.iter().any(|x| x == n)) {
                        e.names.push(own.to_string());
                    }
                }
                Some(e)
            }
        };
        let e = spelled.as_ref().unwrap_or(e);
        // A resource is read by its address, which the program says, and a
        // prompt or a list likewise: nothing
        // its server says of it reaches an agent, so there is nothing to hold
        // it to.
        let resource = |n: &String| e.contracts.iter().any(|c| &c.name == n && c.is_asked());
        let tools: Vec<&String> = e.names.iter().filter(|n| !resource(n)).collect();
        if tools.is_empty() {
            continue;
        }
        let listed = host
            .listed(&e.name)
            .map_err(|m| format!("tools `{}`: its server could not be asked: {m}", e.name))?;
        host.keep(&e.name, &listed);
        for name in tools {
            let full = format!("{}.{name}", e.name);
            let locked = lock.and_then(|l| l.get(&full).cloned());
            let remote = e.remote_name(name);
            let Some(tool) = listed.iter().find(|t| t["name"] == remote) else {
                seen.push(Seen {
                    full,
                    sha: String::new(),
                    description: String::new(),
                    problem: Some(if remote == name {
                        "its server has no tool of that name".into()
                    } else {
                        format!("its server has no tool \"{remote}\"")
                    }),
                    locked,
                });
                continue;
            };
            let contract = e.contracts.iter().find(|t| &t.name == name);
            seen.push(Seen {
                full,
                sha: fingerprint(tool),
                description: tool["description"].as_str().unwrap_or("").to_string(),
                problem: contract.and_then(|c| disagreement(file, c, tool)),
                locked,
            });
        }
    }
    Ok(seen)
}

/// Writes the lock: every MCP tool the program lets in, as served now.
/// Nothing is written if one of them is missing or disagrees with its
/// contract.
pub fn lock(program: &Program) -> Result<Vec<Seen>, String> {
    lock_as(program, &mut LiveHost::new(&program.file))
}

/// The same, the servers asked by this host: it may ask as a person.
pub fn lock_as(program: &Program, host: &mut LiveHost) -> Result<Vec<Seen>, String> {
    let seen = look(&program.file, host)?;
    let wrong: Vec<String> = seen
        .iter()
        .filter_map(|s| s.problem.as_ref().map(|p| format!("`{}`: {p}", s.full)))
        .collect();
    if !wrong.is_empty() {
        return Err(format!("nothing was locked:\n  {}", wrong.join("\n  ")));
    }
    // Nothing to lock: no file is written that would say otherwise.
    if seen.is_empty() {
        return Ok(seen);
    }
    let mut tools = serde_json::Map::new();
    let mut sorted: Vec<&Seen> = seen.iter().collect();
    sorted.sort_by(|a, b| a.full.cmp(&b.full));
    for s in sorted {
        // The description is kept beside the fingerprint for the person who
        // reads the diff of this file: it is what changed, in words.
        tools.insert(
            s.full.clone(),
            json!({"sha256": s.sha, "description": s.description}),
        );
    }
    let path = program.root.join(FILE);
    let text = serde_json::to_string_pretty(&json!({"version": 1, "tools": tools}))
        .map_err(|e| e.to_string())?;
    crate::durable::rewrite(&path, (text + "\n").as_bytes())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(seen)
}

/// The tools that are no longer what was locked, each with why. Once a
/// program has a lock, a tool it lets in that the lock does not hold is one
/// nobody read: it counts.
pub fn drift(file: &File, lock: &Lock, host: &mut LiveHost) -> Result<Vec<String>, String> {
    drifted(file, lock, host, Which::Ours)
}

/// The same of one set, on the account a run is about to use.
pub fn drift_of(
    file: &File,
    lock: &Lock,
    set: &str,
    host: &mut LiveHost,
) -> Result<Vec<String>, String> {
    drifted(file, lock, host, Which::One(set))
}

fn drifted(
    file: &File,
    lock: &Lock,
    host: &mut LiveHost,
    which: Which,
) -> Result<Vec<String>, String> {
    let seen = look_by(file, Some(lock), host, which)?;
    Ok(seen
        .iter()
        .filter(|s| !is_new(file, s))
        .filter_map(|s| match (&s.problem, &s.locked) {
            (Some(p), Some(_)) => Some(format!("`{}`: {p}", s.full)),
            (None, Some(l)) if l != &s.sha => Some(format!(
                "`{}` is not the tool that was locked: its server now describes it differently",
                s.full
            )),
            (_, None) => Some(format!(
                "`{}` is not in tools.lock: it was let in after the lock was written",
                s.full
            )),
            _ => None,
        })
        .collect())
}
