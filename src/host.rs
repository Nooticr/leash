//! The host is everything Aether does not know: the agent that performs a
//! task, the tools, the judge model, the context values. The language only
//! sees this trait, which is what keeps it free of any one product.

use serde_json::{Map, Value};

/// What an agent hands back for one attempt at a task.
pub struct Attempt {
    /// The tool calls it made, by short name, in order.
    pub calls: Vec<(String, Value)>,
    pub output: Value,
    pub cost: i64,
}

/// What an agent is handed for one attempt, and nothing else: no plan, no
/// other task.
pub struct TaskCall<'c> {
    pub path: &'c str,
    pub name: &'c str,
    pub attempt: u32,
    /// The system prompts of the enclosing workflows, outermost first, then
    /// the task's own.
    pub system: &'c str,
    pub goal: &'c str,
    /// Everything the task may read.
    pub inputs: &'c Value,
    /// The only tools it may call.
    pub tools: &'c [String],
}

pub trait Host {
    /// One attempt at a task.
    fn perform(&mut self, call: &TaskCall) -> Attempt;
    /// A tool the runtime calls itself, for `ensure check tool(...)`.
    fn tool(&mut self, name: &str, args: &[Value]) -> Result<Value, String>;
    /// A model's verdict for `ensure judge "..."`. None: no judge available.
    fn judge(&mut self, path: &str, name: &str, prompt: &str, output: &Value) -> Option<bool>;
    fn context(&self, name: &str) -> Option<Value>;
}

/// A host read from a JSON file: scripted agent answers, canned tool results.
/// It stands in for real agents so a workflow can be run and watched end to
/// end; the runtime treats it exactly as it would a live one.
pub struct ScriptHost {
    script: Value,
}

impl ScriptHost {
    pub fn load(path: &str) -> Result<ScriptHost, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        let script = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
        Ok(ScriptHost { script })
    }
}

fn lookup(inputs: &Value, path: &str) -> Value {
    let mut v = inputs;
    for seg in path.trim().split('.') {
        match v.get(seg) {
            Some(x) => v = x,
            None => return Value::Null,
        }
    }
    v.clone()
}

/// `"{contacts}"` becomes the value itself; `"Bonjour {lead.name}"` becomes text.
fn subst(v: &Value, inputs: &Value) -> Value {
    match v {
        Value::String(s) => {
            if s.starts_with('{') && s.ends_with('}') && s.matches('{').count() == 1 {
                return lookup(inputs, &s[1..s.len() - 1]);
            }
            let mut out = String::new();
            let mut rest = s.as_str();
            while let Some(i) = rest.find('{') {
                out.push_str(&rest[..i]);
                let Some(j) = rest[i..].find('}') else { break };
                match lookup(inputs, &rest[i + 1..i + j]) {
                    Value::String(t) => out.push_str(&t),
                    other => out.push_str(&other.to_string()),
                }
                rest = &rest[i + j + 1..];
            }
            out.push_str(rest);
            Value::String(out)
        }
        Value::Array(a) => Value::Array(a.iter().map(|x| subst(x, inputs)).collect()),
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, x)| (k.clone(), subst(x, inputs)))
                .collect::<Map<_, _>>(),
        ),
        other => other.clone(),
    }
}

impl Host for ScriptHost {
    fn perform(&mut self, call: &TaskCall) -> Attempt {
        let (path, name, attempt, inputs) = (call.path, call.name, call.attempt, call.inputs);
        // The exact path wins over the task name, so one iteration can misbehave.
        let entries = self.script["agent"]
            .get(path)
            .or_else(|| self.script["agent"].get(name));
        let Some(list) = entries.and_then(|e| e.as_array()).filter(|l| !l.is_empty()) else {
            return Attempt {
                calls: vec![],
                output: Value::Null,
                cost: 1,
            };
        };
        let entry = &list[((attempt as usize).saturating_sub(1)).min(list.len() - 1)];
        let calls = entry["calls"]
            .as_array()
            .map(|cs| {
                cs.iter()
                    .map(|c| {
                        (
                            c[0].as_str().unwrap_or("").to_string(),
                            subst(&c[1], inputs),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        Attempt {
            calls,
            output: subst(&entry["output"], inputs),
            cost: entry["cost"].as_i64().unwrap_or(1),
        }
    }

    fn tool(&mut self, name: &str, args: &[Value]) -> Result<Value, String> {
        let t = &self.script["tools"][name];
        let key = args.first().and_then(|a| a.as_str()).unwrap_or("*");
        t.get(key)
            .or_else(|| t.get("*"))
            .cloned()
            .ok_or_else(|| format!("the host has no tool `{name}`"))
    }

    fn judge(&mut self, path: &str, name: &str, _prompt: &str, _output: &Value) -> Option<bool> {
        let j = &self.script["judge"];
        j.get(path)
            .or_else(|| j.get(name))
            .and_then(|v| v.as_bool())
    }

    fn context(&self, name: &str) -> Option<Value> {
        self.script["context"].get(name).cloned()
    }
}
