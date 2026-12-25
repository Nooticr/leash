//! `leash org`: how the whole organization works, on one page. Who its
//! employees are (their agents, models and roles), what each does and when,
//! the signals that pass between them, where a person is asked, and which
//! rules the owner may adjust. As text for a person, as a Mermaid graph for a
//! page, or as JSON for a tool.

use crate::ast::{Policy, Step};
use crate::workspace::{Member, Workspace};
use serde_json::{json, Value};

fn member_json(m: &Member) -> Value {
    let f = &m.program.file;
    let agents: Vec<Value> = f
        .agents
        .iter()
        .map(|a| json!({"name": a.name, "provider": a.provider, "model": a.model_here()}))
        .collect();
    // Which agent can start which workflow, as a tool of its task.
    let starts = crate::offered::starts(f);
    let workflows: Vec<Value> = f
        .workflows
        .iter()
        .map(|w| {
            let mut agents: Vec<String> = m
                .facts
                .agents
                .get(&w.name)
                .cloned()
                .unwrap_or_default();
            if agents.is_empty() && has_task(&w.body.steps) {
                if let Some(a) = f.agents.first() {
                    agents.push(a.name.clone());
                }
            }
            json!({
                "name": w.name,
                "label": w.body.label,
                "agents": agents,
                "schedules": w.body.schedules.iter().map(|s| s.src()).collect::<Vec<_>>(),
                "listens": m.facts.hears.iter().filter(|h| h.workflow == w.name).map(|h| json!({
                    "signal": h.signal, "how": h.how, "as": h.role,
                })).collect::<Vec<_>>(),
                "says": m.facts.says.iter().filter(|s| s.workflow == w.name).map(|s| s.signal.clone()).collect::<Vec<_>>(),
                "asks": m.facts.asks.iter().filter(|a| a.workflow == w.name).map(|a| json!({
                    "role": a.role, "label": a.label,
                })).collect::<Vec<_>>(),
                "exposes": w.body.exposes.iter().chain(w.body.routes.iter().map(|r| &r.door)).map(|e| json!({"path": e.path, "as": e.role})).collect::<Vec<_>>(),
                "shares": w.body.shared,
                "urgent": w.body.listens.iter().filter_map(|l| l.urgent.as_ref().map(|(_, _, src)| json!({"signal": l.signal, "when": src}))).collect::<Vec<_>>(),
                "runs": m.facts.runs.get(&w.name).cloned().unwrap_or_default(),
                "starts": starts.iter().filter(|(wf, _, _)| *wf == w.name).map(|(_, agent, target)| json!({
                    "agent": agent, "workflow": target,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let approvals: Vec<Value> = f
        .policy
        .iter()
        .filter_map(|p| match p {
            Policy::Approve(tool, role, timeout, _) => {
                Some(json!({"tool": tool, "by": role, "timeout": timeout}))
            }
            _ => None,
        })
        .collect();
    let rules: Vec<Value> = f
        .autonomy_rules
        .iter()
        .map(|r| {
            json!({
                "name": r.name,
                "target": r.target,
                "arms": r.arms.iter().map(|a| format!("{} {}", a.level.word(), a.src())).collect::<Vec<_>>(),
                "may_change": r.bounds.iter().map(|b| format!(
                    "{} up to {}{}",
                    b.role,
                    b.up_to.word(),
                    b.when.as_ref().map(|w| format!(" when {}", w.1)).unwrap_or_default()
                )).collect::<Vec<_>>(),
            })
        })
        .collect();
    let public: Vec<&String> = f.public.iter().collect();
    json!({
        "name": m.name,
        "path": m.written,
        "library": m.is_library(),
        "goal": f.team.as_ref().and_then(|t| t.goal.clone()),
        "agents": agents,
        "roles": f.roles,
        "workflows": workflows,
        "approvals": approvals,
        "rules": rules,
        "public": {
            "signals": f.signals.iter().filter(|s| public.contains(&&s.name) && !f.borrowed.iter().any(|b| b.signal && b.name == s.name)).map(|s| s.name.clone()).collect::<Vec<_>>(),
            "types": f.types.iter().filter(|t| public.contains(&&t.name) && !f.borrowed.iter().any(|b| !b.signal && b.name == t.name)).map(|t| t.name.clone()).collect::<Vec<_>>(),
        },
        "uses": f.uses.iter().map(|u| json!({"member": u.member, "names": u.names})).collect::<Vec<_>>(),
        "tests": f.tests.len(),
        // Where other services say that something happened, and as what.
        "webhooks": f.webhooks.iter().filter(|h| h.heard.is_none()).map(|h| json!({
            "path": h.path, "from": h.from, "as": h.role,
            "says": h.lines.iter().map(|l| l.signal.clone()).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        // Work carried between runs, and whose it is.
        "queues": f.queues.iter().map(|q| json!({
            "name": q.name, "type": crate::expr::type_name(&q.ty), "by": q.by, "owner": q.owner,
        })).collect::<Vec<_>>(),
        // What one run does at a time.
        "locks": f.locks.iter().map(|l| json!({
            "name": l.name,
            // One of the workspace: the member whose it is, and whether that
            // is this one, which lends it to the others.
            "of": l.of.as_ref().map(|o| o.member.clone()),
            "public": l.public && !f.borrowed.iter().any(|b| b.name == l.name),
            "key": l.params.iter().map(|(n, t)| json!([n, crate::expr::type_name(t)])).collect::<Vec<_>>(),
            "at_most": l.most,
        })).collect::<Vec<_>>(),
        // Notes several workflows keep, and which read them.
        "shared_notes": f.shared_notes.iter().map(|n| json!({
            "name": n.name,
            "per_run": n.per_run,
            "notes": n.notes.iter().map(|x| x.name.clone()).collect::<Vec<_>>(),
            "read_by": f.workflows.iter().filter(|w| w.body.shared.contains(&n.name)).map(|w| w.name.clone()).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

fn has_task(steps: &[Step]) -> bool {
    steps.iter().any(|s| {
        matches!(s, Step::Task(_))
            || matches!(s, Step::Workflow(w) if has_task(&w.body.steps))
            || s.blocks().iter().any(|b| has_task(b))
    })
}

/// The organization as data.
pub fn json(ws: &Workspace) -> Value {
    json!({
        "workspace": ws.name(),
        "goal": ws.layout.decl.goal,
        "outside": ws.layout.decl.outside.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>(),
        "members": ws.members.iter().map(member_json).collect::<Vec<_>>(),
        "signals": ws.signals().iter().map(|s| json!({
            "name": s.name,
            "type": s.ty,
            "declared_in": s.declared_in,
            "public": s.public,
            "outside": s.outside,
            "said_by": s.said_by.iter().map(|(m, w)| json!({"member": m, "workflow": w})).collect::<Vec<_>>(),
            "heard_by": s.heard_by.iter().map(|h| json!({
                "member": h.member, "workflow": h.workflow, "how": h.how, "as": h.role,
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

fn names(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

/// The organization, for a person.
pub fn text(ws: &Workspace) -> String {
    let o = json(ws);
    let mut out = String::new();
    out.push_str(&format!(
        "organization {}  ({} member(s), {})\n",
        ws.name(),
        ws.members.len(),
        ws.layout.dir.display()
    ));
    if let Some(g) = o["goal"].as_str() {
        out.push_str(&format!("goal: {g}\n"));
    }
    for m in o["members"].as_array().into_iter().flatten() {
        let name = m["name"].as_str().unwrap_or("");
        out.push_str(&format!(
            "\n{name}  ({}){}\n",
            m["path"].as_str().unwrap_or(""),
            if m["library"] == true {
                "  shared: no workflow, only what the others read"
            } else {
                ""
            }
        ));
        if let Some(g) = m["goal"].as_str() {
            out.push_str(&format!("  goal: {g}\n"));
        }
        let agents: Vec<String> = m["agents"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|a| {
                format!(
                    "{} ({} {})",
                    a["name"].as_str().unwrap_or(""),
                    a["provider"].as_str().unwrap_or(""),
                    a["model"].as_str().unwrap_or("")
                )
            })
            .collect();
        if !agents.is_empty() {
            out.push_str(&format!("  agents:    {}\n", agents.join(", ")));
        }
        let roles = names(&m["roles"]);
        if !roles.is_empty() {
            out.push_str(&format!("  roles:     {}\n", roles.join(", ")));
        }
        let pub_s = names(&m["public"]["signals"]);
        let pub_t = names(&m["public"]["types"]);
        if !pub_s.is_empty() || !pub_t.is_empty() {
            out.push_str(&format!(
                "  public:    {}\n",
                pub_s
                    .iter()
                    .map(|s| format!("signal {s}"))
                    .chain(pub_t.iter().map(|t| format!("type {t}")))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        for u in m["uses"].as_array().into_iter().flatten() {
            out.push_str(&format!(
                "  uses:      {} from {}\n",
                names(&u["names"]).join(", "),
                u["member"].as_str().unwrap_or("")
            ));
        }
        for q in m["queues"].as_array().into_iter().flatten() {
            out.push_str(&format!(
                "  queue:     {} ({} by {}){}\n",
                q["name"].as_str().unwrap_or(""),
                q["type"].as_str().unwrap_or(""),
                q["by"].as_str().unwrap_or(""),
                q["owner"]
                    .as_str()
                    .map(|o| format!(", owned by {o}"))
                    .unwrap_or_default()
            ));
        }
        for l in m["locks"].as_array().into_iter().flatten() {
            let key: Vec<&str> = l["key"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|k| k[0].as_str())
                .collect();
            let taken = l["of"].as_str().filter(|_| l["public"] != true);
            out.push_str(&format!(
                "  lock:      {}{}{}{}{}\n",
                taken.map(|m| format!("{m}::")).unwrap_or_default(),
                l["name"].as_str().unwrap_or(""),
                if key.is_empty() {
                    String::new()
                } else {
                    format!(" (by {})", key.join(", "))
                },
                l["at_most"]
                    .as_i64()
                    .map(|n| format!(", at most {n}"))
                    .unwrap_or_default(),
                if l["public"] == true {
                    ", for every member"
                } else {
                    ""
                }
            ));
        }
        for n in m["shared_notes"].as_array().into_iter().flatten() {
            out.push_str(&format!(
                "  notes:     {} ({}), {} {}\n",
                n["name"].as_str().unwrap_or(""),
                names(&n["notes"]).join(", "),
                match n["per_run"] == true {
                    true => "each run's own, in",
                    false => "shared by",
                },
                match names(&n["read_by"]) {
                    r if r.is_empty() => "no workflow".to_string(),
                    r => r.join(", "),
                }
            ));
        }
        for w in m["workflows"].as_array().into_iter().flatten() {
            out.push_str(&format!("  workflow {}", w["name"].as_str().unwrap_or("")));
            if let Some(l) = w["label"].as_str() {
                out.push_str(&format!("  \"{l}\""));
            }
            out.push('\n');
            let wa = names(&w["agents"]);
            if !wa.is_empty() {
                out.push_str(&format!("    agent:    {}\n", wa.join(", ")));
            }
            for s in names(&w["schedules"]) {
                out.push_str(&format!("    schedule: {s}\n"));
            }
            for l in w["listens"].as_array().into_iter().flatten() {
                out.push_str(&format!(
                    "    hears:    {} ({}{})\n",
                    l["signal"].as_str().unwrap_or(""),
                    l["how"].as_str().unwrap_or(""),
                    l["as"]
                        .as_str()
                        .map(|r| format!(" as {r}"))
                        .unwrap_or_default()
                ));
            }
            for u in w["urgent"].as_array().into_iter().flatten() {
                out.push_str(&format!(
                    "    urgent:   {} when {}\n",
                    u["signal"].as_str().unwrap_or(""),
                    u["when"].as_str().unwrap_or("")
                ));
            }
            let mut says = names(&w["says"]);
            says.dedup();
            if !says.is_empty() {
                out.push_str(&format!("    says:     {}\n", says.join(", ")));
            }
            for a in w["asks"].as_array().into_iter().flatten() {
                out.push_str(&format!(
                    "    asks:     {}{}\n",
                    a["role"].as_str().unwrap_or(""),
                    match a["label"].as_str() {
                        Some(l) if !l.is_empty() => format!("  \"{l}\""),
                        _ => String::new(),
                    }
                ));
            }
            for st in w["starts"].as_array().into_iter().flatten() {
                out.push_str(&format!(
                    "    starts:   agent {} can start workflow {}\n",
                    st["agent"]
                        .as_str()
                        .filter(|a| !a.is_empty())
                        .unwrap_or("(the task's)"),
                    st["workflow"].as_str().unwrap_or("")
                ));
            }
            for e in w["exposes"].as_array().into_iter().flatten() {
                out.push_str(&format!(
                    "    exposed:  {} as {}\n",
                    e["path"].as_str().unwrap_or(""),
                    e["as"].as_str().unwrap_or("")
                ));
            }
        }
        for a in m["approvals"].as_array().into_iter().flatten() {
            out.push_str(&format!(
                "  approval:  {} by {}{}\n",
                a["tool"].as_str().unwrap_or(""),
                a["by"].as_str().unwrap_or(""),
                a["timeout"]
                    .as_str()
                    .map(|t| format!(" (timeout {t})"))
                    .unwrap_or_default()
            ));
        }
        for r in m["rules"].as_array().into_iter().flatten() {
            out.push_str(&format!(
                "  rule {} for {}: {}; may change: {}\n",
                r["name"].as_str().unwrap_or(""),
                r["target"].as_str().unwrap_or(""),
                names(&r["arms"]).join(", "),
                names(&r["may_change"]).join(", ")
            ));
        }
    }
    out.push_str("\nsignals (who says it -> who hears it)\n");
    for s in o["signals"].as_array().into_iter().flatten() {
        let said: Vec<String> = s["said_by"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|x| {
                format!(
                    "{}.{}",
                    x["member"].as_str().unwrap_or(""),
                    x["workflow"].as_str().unwrap_or("")
                )
            })
            .collect();
        let heard: Vec<String> = s["heard_by"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|x| {
                format!(
                    "{}.{}{}",
                    x["member"].as_str().unwrap_or(""),
                    x["workflow"].as_str().unwrap_or(""),
                    match (x["how"].as_str(), x["as"].as_str()) {
                        (Some("on signal"), Some(r)) => format!(" (as {r})"),
                        (Some(how), _) => format!(" ({how})"),
                        _ => String::new(),
                    }
                )
            })
            .collect();
        let from = if s["outside"] == true {
            let mut v = vec!["outside".to_string()];
            v.extend(said.clone());
            v.join(", ")
        } else if said.is_empty() {
            "nobody".to_string()
        } else {
            said.join(", ")
        };
        out.push_str(&format!(
            "  {} : {}  [{}{}]\n    {from} -> {}\n",
            s["name"].as_str().unwrap_or(""),
            s["type"].as_str().unwrap_or(""),
            s["declared_in"].as_str().unwrap_or(""),
            if s["public"] == true { ", public" } else { "" },
            if heard.is_empty() {
                "nobody listens".to_string()
            } else {
                heard.join(", ")
            }
        ));
    }
    out
}

fn id(member: &str, workflow: &str) -> String {
    let clean = |s: &str| -> String {
        s.chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect()
    };
    format!("{}__{}", clean(member), clean(workflow))
}

fn label(s: &str) -> String {
    s.replace('"', "'")
}

/// The organization as a Mermaid graph: one box for each member, one node for
/// each workflow, and an arrow, named by the signal, wherever one says what
/// another hears.
pub fn mermaid(ws: &Workspace) -> String {
    let o = json(ws);
    let mut out = String::from("graph LR\n");
    let outside_used = ws.signals().iter().any(|s| s.outside);
    if outside_used {
        out.push_str("  outside((\"outside\"))\n");
    }
    for m in o["members"].as_array().into_iter().flatten() {
        let name = m["name"].as_str().unwrap_or("");
        let workflows = m["workflows"].as_array().cloned().unwrap_or_default();
        if workflows.is_empty() {
            continue;
        }
        out.push_str(&format!(
            "  subgraph {}[\"{}\"]\n",
            id(name, "member"),
            label(name)
        ));
        for w in &workflows {
            let wn = w["name"].as_str().unwrap_or("");
            let mut text = wn.to_string();
            for s in names(&w["schedules"]) {
                text.push_str(&format!("<br/>{}", label(&s)));
            }
            for a in w["asks"].as_array().into_iter().flatten() {
                text.push_str(&format!(
                    "<br/>asks {}",
                    label(a["role"].as_str().unwrap_or(""))
                ));
            }
            out.push_str(&format!("    {}[\"{text}\"]\n", id(name, wn)));
        }
        // Work carried, with its owner.
        for q in m["queues"].as_array().into_iter().flatten() {
            let qn = q["name"].as_str().unwrap_or("");
            let mut text = format!("queue {}", label(qn));
            if let Some(o) = q["owner"].as_str() {
                text.push_str(&format!("<br/>owned by {}", label(o)));
            }
            out.push_str(&format!(
                "    {}[(\"{text}\")]\n",
                id(name, &format!("queue_{qn}"))
            ));
        }
        out.push_str("  end\n");
    }
    // An agent that can start another workflow as a tool: a dotted arrow,
    // named by the agent.
    for m in o["members"].as_array().into_iter().flatten() {
        let name = m["name"].as_str().unwrap_or("");
        for w in m["workflows"].as_array().into_iter().flatten() {
            let from = id(name, w["name"].as_str().unwrap_or(""));
            for st in w["starts"].as_array().into_iter().flatten() {
                out.push_str(&format!(
                    "  {from} -. \"{} can start\" .-> {}\n",
                    label(st["agent"].as_str().unwrap_or("")),
                    id(name, st["workflow"].as_str().unwrap_or(""))
                ));
            }
        }
    }
    for s in ws.signals() {
        for h in &s.heard_by {
            let to = id(&h.member, &h.workflow);
            // A run begun by the signal is an arrow; one that waits for it, a
            // dotted one.
            let (open, close) = if h.how == "on signal" {
                ("--", "-->")
            } else {
                ("-.", ".->")
            };
            if s.outside {
                out.push_str(&format!(
                    "  outside {open} \"{}\" {close} {to}\n",
                    label(&s.name)
                ));
            }
            for (m, w) in &s.said_by {
                out.push_str(&format!(
                    "  {} {open} \"{}\" {close} {to}\n",
                    id(m, w),
                    label(&s.name)
                ));
            }
        }
    }
    out
}
