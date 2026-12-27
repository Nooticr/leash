//! What a tenant chooses for the program's agents: `choices { model:
//! ["claude-a", "claude-b"]  thinking: [low, medium, high] }`.
//!
//! The program says, agent by agent, which models and which depths of
//! thinking may stand in place of its own; the operator then sets, for one
//! tenant, one of them (`PUT /tenants/{id}/agents`). A tenant never names a
//! provider, an address or a key: only a word of a list the program wrote.
//!
//! It is kept in the tenant's folder and read as a run begins, which writes
//! it on its first line: a run resumed, played again or audited has the model
//! it began with, whatever was chosen since. What each turn cost is counted at
//! the price of the model really asked.

use crate::ast::{AgentDecl, File};
use serde_json::{json, Map, Value};
use std::path::Path;

/// The file of a tenant's folder that keeps what it chose.
pub const FILE: &str = ".agents.json";

const LEVELS: [&str; 6] = ["off", "low", "medium", "high", "xhigh", "max"];

/// What the program lets a tenant choose for an agent.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Offered {
    pub models: Vec<String>,
    pub thinking: Vec<String>,
}

type Price = (Option<(i64, i64, String)>, Option<i64>, Option<i64>);

/// What a model costs, as the program's own agent on it says: another model
/// is another price, and one no agent gives would count its tokens at the
/// wrong rate, or none.
fn price_of(file: &File, provider: &str, model: &str) -> Option<Price> {
    file.agents
        .iter()
        .find(|a| a.provider == provider && a.model == model && a.price.is_some())
        .map(|a| (a.price.clone(), a.cached_price, a.search_price))
}

/// What is wrong with the `choices` of the program's agents.
pub fn check(file: &File) -> Vec<String> {
    let mut errs = vec![];
    for a in &file.agents {
        let Some((o, line)) = &a.choices else {
            continue;
        };
        let mut say = |m: String| {
            // Said where it is written, once, not for each agent that starts
            // from the one that writes it.
            let m = format!("line {line}: agent `choices`: {m}");
            if !errs.contains(&m) {
                errs.push(m);
            }
        };
        if !matches!(a.provider.as_str(), "anthropic" | "openai") || a.does.is_some() {
            say(format!(
                "`{}` asks no provider's model (anthropic, openai): there is none to choose",
                a.name
            ));
            continue;
        }
        if o.models.is_empty() && o.thinking.is_empty() {
            say("nothing to choose: write `model: [...]`, `thinking: [...]` or both".into());
        }
        for m in &o.models {
            if m.trim().is_empty() {
                say("a model has a name".into());
            } else if a.price.is_some() && m != &a.model && price_of(file, &a.provider, m).is_none()
            {
                say(format!(
                    "no agent of the program is on `{m}` with a `price`, so what it spends would be counted at another model's: give one"
                ));
            }
        }
        for l in &o.thinking {
            if !LEVELS.contains(&l.as_str()) {
                say(format!(
                    "`{l}` is not a depth of thinking: {}",
                    LEVELS.join(", ")
                ));
            }
        }
        if o.thinking.iter().any(|l| l == "off") {
            if let Some(m) = std::iter::once(&a.model)
                .chain(&o.models)
                .find(|m| crate::live::always_thinks(m))
            {
                say(format!("`off` cannot be kept: {m} thinks on every call"));
            }
        }
    }
    errs
}

/// The choices of `{"agents": {"writer": {"model": "...", "thinking": "low"}}}`,
/// or what is wrong with their shape. Whether the program offers them is asked
/// as each run begins, of the version it begins on.
pub fn read(body: &Value) -> Result<Value, String> {
    let Some(Value::Object(all)) = body.get("agents") else {
        return Err(
            "the body is {\"agents\": {\"<name>\": {\"model\": \"...\", \"thinking\": \"low\"}}}"
                .into(),
        );
    };
    for (name, own) in all {
        let Value::Object(own) = own else {
            return Err(format!(
                "agent `{name}`: it is an object: {{\"model\": \"...\"}}"
            ));
        };
        for (k, v) in own {
            if !matches!(k.as_str(), "model" | "thinking") {
                return Err(format!(
                    "agent `{name}`: a tenant chooses its `model` and its `thinking`, not its `{k}`"
                ));
            }
            if !v.as_str().is_some_and(|v| !v.is_empty() && v.len() <= 200) {
                return Err(format!("agent `{name}`: `{k}` is a text"));
            }
        }
    }
    Ok(Value::Object(all.clone()))
}

/// Keeps what a tenant chose in its folder, in place of what was there.
pub fn keep(folder: &Path, chosen: &Value) -> Result<(), String> {
    let said = |e: std::io::Error| format!("agents: cannot keep them: {e}");
    std::fs::create_dir_all(folder).map_err(said)?;
    let tmp = folder.join(format!("{FILE}.tmp"));
    crate::private::write(&tmp, json!({ "agents": chosen }).to_string()).map_err(said)?;
    std::fs::File::open(&tmp)
        .and_then(|f| f.sync_all())
        .map_err(said)?;
    std::fs::rename(&tmp, folder.join(FILE)).map_err(said)
}

/// What the tenant's folder keeps, as it was given.
pub fn given(folder: &Path) -> Result<Value, String> {
    let path = folder.join(FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(json!({})),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    serde_json::from_str(&text)
        .map_err(|e| e.to_string())
        .and_then(|v| read(&v))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// What of `chosen` this program offers, and the names of what it does not:
/// an agent it does not have, a word that is not in its list.
pub fn offered(file: &File, chosen: &Value) -> (Value, Vec<String>) {
    let (mut out, mut not) = (Map::new(), vec![]);
    for (name, own) in chosen.as_object().into_iter().flatten() {
        let offer = file
            .agents
            .iter()
            .find(|a| &a.name == name)
            .and_then(|a| a.choices.as_ref());
        let mut kept = Map::new();
        for (k, v) in own.as_object().into_iter().flatten() {
            let list = offer.map(|(o, _)| if k == "model" { &o.models } else { &o.thinking });
            if list.is_some_and(|l| l.iter().any(|x| Some(x.as_str()) == v.as_str())) {
                kept.insert(k.clone(), v.clone());
            } else {
                not.push(format!("{name}.{k}"));
            }
        }
        if !kept.is_empty() {
            out.insert(name.clone(), Value::Object(kept));
        }
    }
    (Value::Object(out), not)
}

/// What a run that begins now in this folder is played with: what its tenant
/// chose and the program offers. A choice it does not offer changes nothing.
pub fn kept(file: &File, folder: &Path) -> Result<Value, String> {
    if file.agents.iter().all(|a| a.choices.is_none()) {
        return Ok(Value::Null);
    }
    Ok(offered(file, &given(folder)?).0)
}

/// The agent as the run's tenant chose it.
pub fn put(file: &File, agent: &mut AgentDecl, own: &Value) {
    if let Some(m) = own["model"].as_str().filter(|m| *m != agent.model) {
        let priced = price_of(file, &agent.provider, m);
        agent.model = m.to_string();
        agent.model_ref = None;
        // Its old price is another model's.
        (agent.price, agent.cached_price, agent.search_price) = priced.unwrap_or_default();
    }
    if let Some(l) = own["thinking"].as_str() {
        agent.thinking = Some(l.to_string());
    }
}

/// `GET /agents`: the agents a tenant may choose for, with what it chose.
pub fn shown(file: &File, folder: &Path) -> Value {
    let (chosen, why) = match given(folder) {
        Ok(v) => (v, None),
        Err(m) => (json!({}), Some(m)),
    };
    let (used, not) = offered(file, &chosen);
    let list: Vec<Value> = file
        .agents
        .iter()
        .filter_map(|a| {
            let (o, _) = a.choices.as_ref()?;
            Some(json!({
                "name": a.name, "model": a.model_here(), "thinking": a.thinking,
                "choices": {"model": o.models, "thinking": o.thinking},
                "own": used.get(&a.name),
            }))
        })
        .collect();
    let mut v = json!({"agents": list, "not_offered": not});
    if let Some(why) = why {
        v["error"] = json!(why);
    }
    v
}
