//! A call whose approval is queued (`queued` on an `approve` line or on an
//! `ask` arm of a rule): the run that asks for it does not wait. The call,
//! with its exact inputs, is handed to a run of its own, begun as `spawn`
//! begins one, which asks the person, makes the call on a yes, and makes
//! none on a no or when nobody answered in time. It never calls a model.
//!
//! - The child's id is made from the parent's id and the call (tool and
//!   inputs): the same call queued twice by one run, or by the run played
//!   again from its journal, begins one child.
//! - Across runs, the board keeps the calls still waiting, by tool and by
//!   what names the call (the `once by` input when the tool has one, its
//!   inputs otherwise): a later run that asks for the same call while one
//!   waits is told so, and begins nothing.
//! - When it is decided, the child writes `approval.decided` and raises the
//!   signal `approval_decided`, when the program declares one.
//! - A call a person refused (that tool, those very inputs) is not queued
//!   again for 7 days: the run that asks for it is told it was refused, and
//!   begins nothing. A call nobody answered is no refusal, and is asked again.

use super::*;

/// What the board keeps the calls still waiting under.
const SECTION: &str = "queued_calls";
/// What the board keeps the calls a person refused under, by tool and inputs.
const REFUSED: &str = "refused_calls";
/// How long the very call a person refused is not asked again.
const REFUSED_FOR_MS: u64 = 7 * 86_400_000;

/// The text an agent is given for a call that was queued.
pub(super) fn told(name: &str, q: &Queued) -> String {
    let (roles, child) = (&q.roles, &q.child);
    if let Some(when) = &q.refused {
        return format!(
            "`{name}` with these very inputs was refused by {roles} {when} (id {child}): it is not asked again for 7 days, and was not made. Do not call it again with the same inputs: propose something different, or say in what you hand in why it is still needed."
        );
    }
    if q.collapsed {
        format!(
            "`{name}` already waits for the approval of {roles} (id {child}), queued by an earlier run: it is not queued twice. It will be made if they approve. Do not call it again."
        )
    } else {
        format!(
            "Queued for the approval of {roles} (id {child}): `{name}` will be made if they approve. Do not call it again."
        )
    }
}

/// How long ago a refusal was, in the words an agent is told.
fn refused_when(now: u64, at: u64) -> String {
    match now.saturating_sub(at) / 86_400_000 {
        0 => "today".to_string(),
        1 => "yesterday".to_string(),
        n => format!("{n} days ago"),
    }
}

fn need_json(n: &crate::policy_scope::Need) -> Value {
    json!({"tag": n.tag, "roles": n.roles, "people": n.people, "not_starter": n.not_starter,
        "timeout": n.timeout, "backup": n.backup.as_ref().map(|(t, a)| json!([t, a])),
        "skip": n.skip, "rule": n.rule, "line": n.line})
}

fn need_of(v: &Value) -> crate::policy_scope::Need {
    let s = |k: &str| v[k].as_str().map(String::from);
    crate::policy_scope::Need {
        tag: s("tag").unwrap_or_default(),
        roles: v["roles"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r.as_str().map(String::from))
            .collect(),
        people: v["people"].as_u64().unwrap_or(1) as usize,
        not_starter: v["not_starter"] == true,
        timeout: s("timeout"),
        backup: v["backup"][0]
            .as_str()
            .zip(v["backup"][1].as_str())
            .map(|(t, a)| (t.to_string(), a.to_string())),
        skip: s("skip"),
        // Asked here, by the run the call was handed to: not queued again.
        queued: false,
        rule: s("rule"),
        line: v["line"].as_u64().unwrap_or(0) as usize,
    }
}

/// Whether a rule over this call, for this agent, has an arm that queues.
pub(super) fn rule_may_queue(file: &File, full: &str, agent: Option<&str>) -> bool {
    crate::autonomy::rules_for_agent(file, full, agent)
        .iter()
        .any(|r| crate::policy_scope::deciding_arms(&r.arms, full).any(|a| a.queued))
}

/// What names a call among the calls still waiting, across runs: the tool
/// and its `pending: [... by input]`, else its `once by` input, when it has
/// one, else the tool and its inputs.
fn board_key(file: &File, full: &str, args: &Value) -> String {
    if let Some(by) = file.pending_of(full) {
        if let Some(v) = crate::once::value_text(&args[by]) {
            return format!("{full} {by}={v}");
        }
    }
    match file
        .once_of(full)
        .flatten()
        .and_then(|by| crate::once::value_text(&args[by]).map(|v| (by, v)))
    {
        Some((by, v)) => format!("{full} {by}={v}"),
        None => format!("{full} {}", canonical(args)),
    }
}

fn digest(parts: &[&str]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0]);
    }
    h.finalize()
        .iter()
        .take(6)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// What the child decided, as the run that asked for it reads it.
pub struct Queued {
    pub child: String,
    pub collapsed: bool,
    pub roles: String,
    /// When the very call (tool and inputs) was refused, in words, if a
    /// person refused it in the last 7 days: then nothing was queued.
    pub refused: Option<String>,
}

impl<'a, 'h> Runtime<'a, 'h> {
    /// The run that waits for this call to be approved, if this run, or an
    /// earlier one, already queued it.
    fn queued_before(&self, call: &str) -> Option<Value> {
        self.journal.with(|j| {
            j.events
                .iter()
                .find(|e| e["kind"] == "approval.queued" && e["data"]["call"] == call)
                .map(|e| e["data"].clone())
        })
    }

    /// Hands a call to a run of its own, which asks the people `needs` and
    /// the rule `rule` name, and makes it on their yes. This run goes on.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn queue_call(
        &mut self,
        a: &str,
        p: &str,
        key: &str,
        full: &str,
        args: &Value,
        needs: &[crate::policy_scope::Need],
        rule: Option<&Value>,
        asked: Option<&str>,
        agent: Option<&str>,
        task: &str,
    ) -> Result<Queued, String> {
        let mut roles: Vec<String> = needs.iter().flat_map(|n| n.roles.clone()).collect();
        if let Some(r) = rule.and_then(|d| d["level"].as_str()) {
            if let Some(crate::ast::Level::Ask(role)) = crate::ast::Level::parse(r) {
                roles.push(role);
            }
        }
        roles.dedup();
        let roles = roles.join(", ");
        let call = digest(&[full, &canonical(args)]);
        // Queued already by this run: the same child, and nothing begun.
        if let Some(d) = self.queued_before(&call) {
            return Ok(Queued {
                child: d["child"].as_str().unwrap_or("").to_string(),
                collapsed: d["collapsed"] == true,
                roles,
                refused: d["refused_when"].as_str().map(String::from),
            });
        }
        let child = format!("{}-q-{call}", self.run_id);
        let bkey = board_key(self.file, full, args);
        let now = self.clock();
        // The very call a person refused lately (same tool, same inputs):
        // not asked again. A model told "no" proposes the same thing the
        // next morning; a person who said no should not be asked it twice.
        if let Some(board) = self.board.clone() {
            let refused = board.keep(&mut |doc| {
                let r = &doc[REFUSED][&call];
                if r["until"].as_u64().is_some_and(|u| u > now) {
                    return Ok(r.clone());
                }
                Ok(Value::Null)
            });
            if let Ok(Value::Object(r)) = refused {
                let at = r.get("at").and_then(Value::as_u64).unwrap_or(now);
                let when = refused_when(now, at);
                let earlier = r
                    .get("child")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let mut data = json!({"tool": full, "args": args, "key": key, "call": call,
                    "roles": roles, "task": task, "child": earlier, "collapsed": true,
                    "refused_before": true, "refused_at": at, "refused_when": when});
                if let Some(ag) = agent {
                    data["agent"] = json!(ag);
                }
                self.emit_new(a, p, "approval.queued", key_of(&[key, "queued"]), data);
                return Ok(Queued {
                    child: earlier,
                    collapsed: true,
                    roles,
                    refused: Some(when),
                });
            }
        }
        let until = needs
            .iter()
            .filter_map(|n| n.timeout.as_deref())
            .chain(rule.and_then(|d| d["timeout"].as_str()))
            .filter_map(expr::duration_ms)
            .max()
            // A question with no timeout is held for 90 days at most, so
            // that a run gone for good does not hold the call for ever.
            .unwrap_or(90 * 86_400_000) as u64;
        // Waiting already, queued by another run: not queued twice.
        let mut collapsed: Option<String> = None;
        if let Some(board) = self.board.clone() {
            let me = child.clone();
            let run = self.run_id.clone();
            let held = board.keep(&mut |doc| {
                if !doc.is_object() {
                    *doc = json!({});
                }
                let open = &doc[SECTION][&bkey];
                if open["child"].is_string()
                    && open["child"] != me.as_str()
                    && open["until"].as_u64().is_none_or(|u| u > now)
                {
                    return Ok(open["child"].clone());
                }
                doc[SECTION][&bkey] =
                    json!({"child": me, "run": run, "at": now, "until": now + until});
                Ok(Value::Null)
            });
            if let Ok(Value::String(other)) = held {
                collapsed = Some(other);
            }
        }
        let mut data = json!({"tool": full, "args": args, "key": key, "call": call,
            "roles": roles, "task": task});
        if let Some(a) = agent {
            data["agent"] = json!(a);
        }
        if let Some(d) = rule {
            data["rule"] = d["rule"].clone();
            if d["untrusted"] == true {
                data["untrusted"] = json!(true);
            }
        }
        if let Some(other) = collapsed {
            data["child"] = json!(other);
            data["collapsed"] = json!(true);
            self.emit_new(a, p, "approval.queued", key_of(&[key, "queued"]), data);
            return Ok(Queued {
                child: other,
                collapsed: true,
                roles,
                refused: None,
            });
        }
        let spec = json!({"tool": full, "args": args, "key": key, "needs": needs.iter().map(need_json).collect::<Vec<_>>(),
            "rule": rule.cloned().unwrap_or(Value::Null), "asked": asked, "agent": agent, "task": task,
            "board": bkey, "child": child, "parent": self.run_id, "untrusted": rule.is_some_and(|d| d["untrusted"] == true)});
        let req = Spawn {
            id: child.clone(),
            workflow: self.kept_wf.clone(),
            inputs: json!({}),
            role: self.role.clone(),
            origin: json!({"run": self.run_id, "step": a, "queued": spec}),
        };
        let begun = match &self.spawner {
            Some(begin) => begin(&req),
            None => Err("nothing here can begin the run a queued call is handed to".to_string()),
        };
        if let Err(m) = begun {
            if let Some(board) = self.board.clone() {
                let _ = board.keep(&mut |doc| {
                    if doc[SECTION][&bkey]["child"] == child.as_str() {
                        if let Some(m) = doc[SECTION].as_object_mut() {
                            m.remove(&bkey);
                        }
                    }
                    Ok(Value::Null)
                });
            }
            return Err(format!("`{full}` could not be queued: {m}"));
        }
        data["child"] = json!(child);
        self.emit_new(a, p, "approval.queued", key_of(&[key, "queued"]), data);
        Ok(Queued {
            child,
            collapsed: false,
            roles,
            refused: None,
        })
    }

    /// Plays a run a queued call was handed to: asks, then makes the call
    /// on a yes. Its output says what was decided.
    pub(super) fn play_queued(&mut self, wf: &Workflow, spec: &Value) -> R<Value> {
        let a = "1.q";
        let full = spec["tool"].as_str().unwrap_or("").to_string();
        let p = format!("{}/{full}", wf.name);
        let args = spec["args"].clone();
        let key = spec["key"].as_str().unwrap_or("").to_string();
        if let Some(ev) = self.journal.recorded(a, "approval.decided", 0) {
            return self.decided_out(&ev["data"]);
        }
        let mut context = json!({"queued": spec["parent"], "task": spec["task"]});
        if spec["untrusted"] == true {
            context["untrusted"] = json!(true);
        }
        if let Some(src) = crate::made::shown(&full, &args) {
            context["show"] = json!(src);
        }
        self.expire_approvals(a);
        let mut needs: Vec<crate::policy_scope::Need> = spec["needs"]
            .as_array()
            .into_iter()
            .flatten()
            .map(need_of)
            .collect();
        // The rule's question, unless the policy's line already asks it of
        // the same role.
        let d = &spec["rule"];
        if let Some(crate::ast::Level::Ask(role)) =
            d["level"].as_str().and_then(crate::ast::Level::parse)
        {
            if spec["asked"].as_str() != Some(role.as_str()) {
                let rule = d["rule"].as_str().unwrap_or("").to_string();
                needs.push(crate::policy_scope::Need {
                    tag: rule.clone(),
                    roles: vec![role],
                    people: 1,
                    not_starter: false,
                    timeout: d["timeout"].as_str().map(String::from),
                    backup: d["backup"]["to"]
                        .as_str()
                        .zip(d["backup"]["after"].as_str())
                        .map(|(t, a)| (t.to_string(), a.to_string())),
                    skip: d["skip"].as_str().map(String::from),
                    queued: false,
                    rule: Some(rule),
                    line: usize::MAX,
                });
            }
        }
        for need in &needs {
            let mut ctx = context.clone();
            if need.line == usize::MAX {
                ctx["rule"] = d["rule"].clone();
                ctx["arm"] = d["arm"].clone();
            }
            match self.need_yes(a, &p, &key, &full, &args, &ctx, "", need) {
                Ok(None) => {}
                Ok(Some(why)) => return self.decide_queued(a, &p, spec, "skipped", json!(why)),
                Err(Held::Refused(m)) if m.contains("nobody answered") => {
                    return self.decide_queued(a, &p, spec, "skipped", json!(m))
                }
                Err(Held::Refused(m)) | Err(Held::Shut(m)) => {
                    return self.decide_queued(a, &p, spec, "refused", json!(m))
                }
                Err(Held::Stop(s)) => return Err(s),
            }
        }
        self.stop_here()?;
        // Done once by an input: the child honours it as any call does.
        let name = full.rsplit('.').next().unwrap_or(&full).to_string();
        let mut key = key;
        let mut once: Option<(String, String)> = None;
        if let Some(by) = self.file.once_of(&full).flatten().map(String::from) {
            match self.once_ahead(a, &p, 0, &name, &full, &by, &args) {
                once::Ahead::Send { key: k, by, value } => {
                    match self.once_take(a, &p, 0, &name, &full, &by, &value, &k, &args) {
                        once::Ahead::Send { key: k, by, value } => {
                            key = k;
                            once = Some((by, value));
                        }
                        once::Ahead::Done { answer, .. } => {
                            return self.decide_queued(a, &p, spec, "made", json!(answer))
                        }
                        once::Ahead::Refused(why) => {
                            return self.decide_queued(a, &p, spec, "failed", json!(why))
                        }
                    }
                }
                once::Ahead::Done { answer, .. } => {
                    return self.decide_queued(a, &p, spec, "made", json!(answer))
                }
                once::Ahead::Refused(why) => {
                    return self.decide_queued(a, &p, spec, "failed", json!(why))
                }
            }
        }
        // Made once: a child played again after the call went reads what it
        // answered.
        let result = match self.journal.recorded(a, "tool.returned", 0) {
            Some(ev) if ev["data"]["ok"] == true => Ok(ev["data"]["answer"].clone()),
            Some(ev) => Err(ev["data"]["result"].as_str().unwrap_or("").to_string()),
            None => {
                self.emit(
                    a,
                    &p,
                    "tool.called",
                    0,
                    json!({"tool": full, "args": args, "key": key, "queued": true}),
                );
                let began = Instant::now();
                let own = if self.host.answers_for(&full) {
                    None
                } else {
                    crate::builtin::call_reading_in(
                        &full,
                        &args,
                        &Value::Null,
                        self.file.root.as_deref(),
                        self.host.writes_files(),
                        self.file.sandbox.as_ref(),
                    )
                };
                let result = match own {
                    Some(own) => own,
                    None => {
                        let agent = spec["agent"].as_str().map(String::from);
                        self.tool_from(a, agent.as_deref(), &full, &args, &key)
                    }
                };
                let ms = began.elapsed().as_millis() as i64;
                self.charge(0, ms);
                let text = |v: &Value| match v {
                    Value::String(t) => t.clone(),
                    other => other.to_string(),
                };
                let mut returned = match &result {
                    Ok(v) => json!({"tool": full, "ok": true, "result": expr::short(v, 400),
                        "answer": text(v).chars().take(20_000).collect::<String>(), "ms": ms}),
                    Err(m) => json!({"tool": full, "ok": false, "result": m, "ms": ms}),
                };
                if let Some((by, value)) = &once {
                    let said = match &result {
                        Ok(v) => self.once_settle(&full, value, Ok((&text(v), true))),
                        Err(m) => self.once_settle(&full, value, Err(m)),
                    };
                    returned["once"] = json!({"input": by, "value": value, "version": said});
                }
                self.emit(a, &p, "tool.returned", 0, returned);
                result.map(|v| json!(text(&v)))
            }
        };
        match result {
            Ok(v) => self.decide_queued(a, &p, spec, "made", v),
            Err(m) => self.decide_queued(a, &p, spec, "failed", json!(m)),
        }
    }

    /// What was decided, on record; the call let go of on the board; the
    /// signal `approval_decided` raised, when the program declares it.
    fn decide_queued(
        &mut self,
        a: &str,
        p: &str,
        spec: &Value,
        decision: &str,
        result: Value,
    ) -> R<Value> {
        let full = spec["tool"].as_str().unwrap_or("");
        let data = json!({"tool": full, "args": spec["args"], "decision": decision,
            "result": result, "run": spec["parent"], "agent": spec["agent"], "task": spec["task"]});
        self.emit(a, p, "approval.decided", 0, data.clone());
        if decision == "refused" {
            if let Some(board) = self.board.clone() {
                let call = digest(&[full, &canonical(&spec["args"])]);
                let now = self.clock();
                let child = spec["child"].clone();
                let _ = board.keep(&mut |doc| {
                    if !doc.is_object() {
                        *doc = json!({});
                    }
                    // Old refusals leave as new ones come.
                    if let Some(m) = doc[REFUSED].as_object_mut() {
                        m.retain(|_, v| v["until"].as_u64().is_some_and(|u| u > now));
                    }
                    doc[REFUSED][&call] =
                        json!({"child": child, "at": now, "until": now + REFUSED_FOR_MS});
                    Ok(Value::Null)
                });
            }
        }
        if let (Some(board), Some(bkey)) = (self.board.clone(), spec["board"].as_str()) {
            // The child's name as the board holds it: the one it was begun
            // under, whatever id the run that plays it was given.
            let me = spec["child"]
                .as_str()
                .map_or_else(|| self.run_id.clone(), str::to_string);
            let _ = board.keep(&mut |doc| {
                if doc[SECTION][bkey]["child"] == me.as_str() {
                    if let Some(m) = doc[SECTION].as_object_mut() {
                        m.remove(bkey);
                    }
                }
                Ok(Value::Null)
            });
        }
        if let Some(sig) = self.file.signal("approval_decided") {
            let v = decided_value(self.file, &sig.ty, &data, &self.run_id);
            self.send_signal("1.q.s", p, "approval_decided", v, 0)?;
        }
        self.decided_out(&data)
    }

    fn decided_out(&self, d: &Value) -> R<Value> {
        if d["decision"] == "failed" {
            return Err(Stop::Failed(format!(
                "the queued call to {} was approved and failed: {}",
                d["tool"].as_str().unwrap_or(""),
                d["result"].as_str().unwrap_or("")
            )));
        }
        Ok(json!({"decision": d["decision"], "tool": d["tool"], "result": d["result"]}))
    }
}

/// The value of the signal `approval_decided`, in the shape the program
/// declares: each field it names among `tool`, `inputs`, `decision`,
/// `result`, `run` (the run that queued it), `id` (the run that asked),
/// `agent` and `task` (who asked for the call, and in which task), as a
/// value of the field's type, or as text. `agent` and `task` are there
/// because one tool is often offered to several agents: a listener that
/// keeps what a person refused must know whose proposal it was.
fn decided_value(file: &File, ty: &Type, d: &Value, me: &str) -> Value {
    let fields = match ty {
        Type::Named(n) => file
            .type_decl(n)
            .map(|t| t.fields.clone())
            .unwrap_or_default(),
        _ => vec![],
    };
    let text = |v: &Value| match v {
        Value::String(t) => t.clone(),
        Value::Null => String::new(),
        other => canonical(other),
    };
    let mut out = serde_json::Map::new();
    for (name, fty) in fields {
        let v = match name.as_str() {
            "tool" => d["tool"].clone(),
            "inputs" => d["args"].clone(),
            "decision" => d["decision"].clone(),
            "result" => d["result"].clone(),
            "run" => d["run"].clone(),
            "id" => json!(me),
            "agent" => d["agent"].clone(),
            "task" => d["task"].clone(),
            _ => continue,
        };
        let v = if conform(&v, &fty, file).is_ok() {
            v
        } else {
            json!(text(&v))
        };
        out.insert(name, v);
    }
    Value::Object(out)
}
