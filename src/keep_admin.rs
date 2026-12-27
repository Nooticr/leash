//! What a person does with notes, carried work and locks: `leash notes`,
//! `leash carried`, `leash locks`, and the server's `/notes`, `/carried` and
//! `/locks` routes. Both go
//! through the same few functions, so that they cannot disagree.

use crate::ast::{File, Type};
use crate::board::{kept, Board};
use crate::keep::{show, Op};
use crate::meet::Meet;
use serde_json::{json, Value};

fn now() -> u64 {
    chrono::Utc::now().timestamp_millis().max(0) as u64
}

/// The notes of each workflow: what is declared (with what is kept, or the
/// version 0 it starts as) and what is kept that no program declares. A
/// workflow that is `one per` something has those of each: `account("ana")`.
pub fn notes(file: &File, board: &dyn Board, only: Option<&str>) -> Result<Value, String> {
    let mut holders: Vec<(String, &[crate::ast::NoteDecl])> = vec![];
    let every = |w: &crate::ast::Workflow| -> Result<Vec<String>, String> {
        let workflow = w.name.clone();
        let all = kept(board, "", &Op::Holders { workflow }, now())?;
        let all = all.as_array().into_iter().flatten();
        Ok(all.filter_map(|h| h.as_str().map(String::from)).collect())
    };
    // Each workflow's own notes, then the shared ones, each set under its
    // name: the board keeps both the same way.
    match only {
        Some(o) => match (file.workflow(o), file.shared(o)) {
            (Some(w), _) if w.body.one_per.is_some() => {
                holders.extend(every(w)?.into_iter().map(|h| (h, &w.body.notes[..])))
            }
            (Some(w), _) => holders.push((w.name.clone(), &w.body.notes)),
            (None, Some(s)) if s.per_run => return Err(of_each_run(o)),
            (None, Some(s)) => holders.push((s.name.clone(), &s.notes)),
            (None, None) => match crate::others::holder_named(file, o)? {
                Some((w, holder)) => holders.push((holder, &w.body.notes)),
                None => return Err(format!("no workflow and no shared notes `{o}`")),
            },
        },
        None => {
            for w in &file.workflows {
                match w.body.one_per {
                    Some(_) => {
                        holders.extend(every(w)?.into_iter().map(|h| (h, &w.body.notes[..])))
                    }
                    None => holders.push((w.name.clone(), &w.body.notes)),
                }
            }
            let shared = file.shared_notes.iter().filter(|s| !s.per_run);
            holders.extend(shared.map(|s| (s.name.clone(), &s.notes[..])));
        }
    }
    let mut out = serde_json::Map::new();
    for (holder, decls) in holders {
        let held = kept(
            board,
            "",
            &Op::Notes {
                workflow: holder.clone(),
            },
            now(),
        )?;
        let mut list = serde_json::Map::new();
        for n in decls {
            let h = held.get(&n.name);
            // Not written yet: what a run that reads it is given.
            let start = || {
                let env = crate::expr::Env {
                    file,
                    globals: &Default::default(),
                    scopes: &[],
                    agents: &[],
                };
                let v = crate::expr::eval(&n.default, &env, &[], &mut crate::host::NoHost);
                v.unwrap_or(Value::Null)
            };
            list.insert(
                n.name.clone(),
                json!({
                    "type": crate::expr::type_name(&n.ty),
                    "declared": true,
                    "kept": h.is_some(),
                    "value": h.map(|h| h["value"].clone()).unwrap_or_else(start),
                    "version": h.map(|h| h["version"].clone()).unwrap_or(json!(0)),
                    "at": h.and_then(|h| h["at"].as_u64()).map(show),
                    "by": h.map(|h| h["by"].clone()),
                }),
            );
        }
        for (name, h) in held.as_object().into_iter().flatten() {
            if !list.contains_key(name) {
                list.insert(
                    name.clone(),
                    json!({"declared": false, "kept": true, "value": h["value"], "version": h["version"],
                        "at": h["at"].as_u64().map(show), "by": h["by"]}),
                );
            }
        }
        if !list.is_empty() {
            out.insert(holder, Value::Object(list));
        }
    }
    Ok(Value::Object(out))
}

fn of_each_run(set: &str) -> String {
    format!("each run has `{set}` of its own (`notes {set} per run`), on its journal: `leash status RUN.jsonl` shows it")
}

pub fn note_set(
    file: &File,
    board: &dyn Board,
    workflow: &str,
    name: &str,
    value: &Value,
) -> Result<Value, String> {
    let (decls, holder) = match (
        crate::others::holder_named(file, workflow)?,
        file.shared(workflow),
    ) {
        (Some((w, holder)), _) => (&w.body.notes, holder),
        (None, Some(s)) if s.per_run => return Err(of_each_run(workflow)),
        (None, Some(s)) => (&s.notes, s.name.clone()),
        (None, None) => return Err(format!("no workflow and no shared notes `{workflow}`")),
    };
    let n = decls
        .iter()
        .find(|n| n.name == name)
        .ok_or_else(|| format!("`{workflow}` keeps no note `{name}`"))?;
    let value = &crate::expr::whole(value.clone(), &n.ty, file);
    crate::expr::conform(value, &n.ty, file)
        .map_err(|m| format!("not a {}: {m}", crate::expr::type_name(&n.ty)))?;
    kept(
        board,
        "",
        &Op::NoteSet {
            workflow: holder,
            name: name.into(),
            value: value.clone(),
        },
        now(),
    )
}

pub fn note_clear(
    file: &File,
    board: &dyn Board,
    workflow: &str,
    name: Option<&str>,
) -> Result<Value, String> {
    // What a program no longer declares can still be cleared.
    let holder = match crate::others::holder_named(file, workflow)? {
        Some((_, holder)) => holder,
        None => workflow.to_string(),
    };
    kept(
        board,
        "",
        &Op::NoteClear {
            workflow: holder,
            name: name.map(String::from),
        },
        now(),
    )
}

fn item_json(i: &Value, owner: &str) -> Value {
    let assignee = i["assignee"].as_str().unwrap_or("");
    let handoff = match i["handoff"].as_object() {
        Some(h) => {
            let at = |k: &str| h.get(k).and_then(|v| v.as_u64()).map(show);
            json!({"from": h.get("from"), "by": h.get("by"), "at": at("at"),
                "accept_by": at("accept_by"), "done_by": at("done_by"), "accepted": at("accepted_at"),
                "notify": h.get("notify"), "escalated": h.get("escalated"), "refused": h.get("refused")})
        }
        None => Value::Null,
    };
    let aside = crate::keep::is_aside(i);
    // In a person's hands before its day, it says the day still.
    let until = match &i["until"] {
        Value::Null => &i["not_before"],
        until => until,
    };
    json!({"id": i["id"], "state": if aside { json!("aside") } else { i["state"].clone() }, "value": i["value"], "attempts": i["attempts"],
        "reason": i["reason"], "until": until_text(until), "taken_by": i["taken_by"], "by": i["by"],
        "in_hand": match i["person"].is_object() {
            true => json!({"by": i["person"]["by"], "who": i["person"]["who"], "from": i["person"]["from"],
                "at": i["person"]["at"].as_u64().map(show), "begun": i["person"]["begun"].as_u64().map(show),
                "with": i["person"]["with"], "suspended": i["person"]["suspended"].as_u64().map(show)}),
            false => Value::Null,
        },
        "draft": i["draft"],
        "priority": i["priority"].as_str().unwrap_or("normal"),
        "due": i["due"].as_u64().map(show), "overdue": crate::keep::overdue(i, now()),
        "expires": i["expires"].as_u64().map(show),
        "assignee": assignee, "responsible": if assignee.is_empty() { owner } else { assignee },
        "stage": i["stage"].as_str().unwrap_or(""), "next": i["next"].as_str().unwrap_or(""),
        "evidence": i.get("evidence").cloned().unwrap_or(json!([])),
        "reopened": i["reopened"].as_u64().unwrap_or(0), "handoff": handoff, "late": i["late"],
        "failed": i["failed"].as_u64().unwrap_or(0), "failure": i["failure"],
        "aside": i["aside"]["at"].as_u64().map(show),
        "created": i["created"].as_u64().map(show), "updated": i["updated"].as_u64().map(show),
        "newer": i["newer"]["value"], "history": i["history"]})
}

/// The work figures of each queue, and of each owner over the queues it
/// owns (`leash carried <program> --figures`, `GET /carried/figures`); with
/// `runs`, how long approvals waited, by the agent whose run asked and by
/// the role that answered.
pub fn figures(
    file: &File,
    board: &dyn Board,
    runs: Option<&std::path::Path>,
) -> Result<Value, String> {
    let now = now();
    let mut queues = serde_json::Map::new();
    let mut owned: std::collections::BTreeMap<String, Vec<Value>> = Default::default();
    for q in &file.queues {
        let items = kept(
            board,
            "",
            &Op::Items {
                queue: q.name.clone(),
            },
            now,
        )?;
        let list = items.as_array().cloned().unwrap_or_default();
        let mut f = crate::keep::figures(&list, now);
        if let Some(o) = &q.owner {
            f["owner"] = json!(o);
            owned.entry(o.clone()).or_default().extend(list);
        }
        queues.insert(q.name.clone(), f);
    }
    let owners: serde_json::Map<String, Value> = owned
        .into_iter()
        .map(|(o, l)| (o, crate::keep::figures(&l, now)))
        .collect();
    let mut out = json!({"queues": queues, "owners": owners});
    if let Some(dir) = runs {
        out["approvals"] = approval_delays(file, dir);
    }
    Ok(out)
}

/// How long the questions of the policy (a person says yes to a call) and
/// of `ask` steps waited for an answer, over the journals of a folder: the
/// count, the mean and the longest, in minutes, by the agent whose workflow
/// asked and by the role that answered; and how many went to a backup.
pub fn approval_delays(file: &File, dir: &std::path::Path) -> Value {
    use std::collections::BTreeMap;
    let mut by_agent: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    let mut by_role: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    let (mut open, mut backup, mut unanswered) = (0u64, 0u64, 0u64);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return json!({});
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "jsonl") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&p) else {
            continue;
        };
        let lines: Vec<Value> = text
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        let wf = lines
            .first()
            .and_then(|l| l["data"]["workflow"].as_str())
            .unwrap_or("")
            .to_string();
        let agents: Vec<String> = file
            .workflow(&wf)
            .map(|w| {
                w.body
                    .agents
                    .iter()
                    .filter(|a| !a.handed)
                    .map(|a| a.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        let agent = agents.first().cloned().unwrap_or_else(|| format!("({wf})"));
        let mut asked: std::collections::HashMap<String, u64> = Default::default();
        for l in &lines {
            let d = &l["data"];
            match l["kind"].as_str() {
                Some("ask.waiting") => {
                    let at = d["at"].as_u64().or(l["ts"].as_u64()).unwrap_or(0);
                    asked.insert(d["id"].as_str().unwrap_or("").to_string(), at);
                }
                Some("ask.escalated") => backup += 1,
                Some("ask.answered") => {
                    let id = d["id"].as_str().unwrap_or("");
                    let Some(at) = asked.remove(id) else { continue };
                    if d["by"] == "timeout" {
                        unanswered += 1;
                        continue;
                    }
                    let when = l["ts"].as_u64().unwrap_or(at);
                    let waited = when.saturating_sub(at);
                    by_agent.entry(agent.clone()).or_default().push(waited);
                    by_role
                        .entry(d["by"].as_str().unwrap_or("").to_string())
                        .or_default()
                        .push(waited);
                }
                _ => {}
            }
        }
        open += asked.len() as u64;
    }
    let sum = |m: BTreeMap<String, Vec<u64>>| -> serde_json::Map<String, Value> {
        m.into_iter()
            .map(|(k, v)| {
                let mean = v.iter().sum::<u64>() / v.len().max(1) as u64 / 60_000;
                let most = v.iter().max().copied().unwrap_or(0) / 60_000;
                (
                    k,
                    json!({"answered": v.len(), "mean_minutes": mean, "longest_minutes": most}),
                )
            })
            .collect()
    };
    json!({"by_agent": sum(by_agent), "by_role": sum(by_role), "open": open,
        "to_backup": backup, "unanswered": unanswered})
}

/// What an item waits for, in words.
pub fn until_text(u: &Value) -> Value {
    if u["aside"] == true {
        json!("until a person makes it ready")
    } else if let Some(at) = u["at"].as_u64() {
        json!(format!("until {}", show(at)))
    } else if let Some(r) = u["rule"].as_str() {
        let args: Vec<String> = u["args"]
            .as_array()
            .map(|a| a.iter().map(crate::expr::text).collect())
            .unwrap_or_default();
        json!(format!("until {r}({})", args.join(", ")))
    } else {
        Value::Null
    }
}

/// How many items of each queue are in each state.
pub fn counts(file: &File, board: &dyn Board) -> Result<Value, String> {
    let mut out = serde_json::Map::new();
    for q in &file.queues {
        let items = kept(
            board,
            "",
            &Op::Items {
                queue: q.name.clone(),
            },
            now(),
        )?;
        let mut c = serde_json::Map::new();
        for s in ["ready", "deferred", "taken", "done", "blocked"] {
            let n = items
                .as_array()
                .into_iter()
                .flatten()
                .filter(|i| i["state"] == s && !crate::keep::is_aside(i))
                .count();
            c.insert(s.into(), json!(n));
        }
        // The agent whose workflows take its items, when one owns it.
        if let Some(o) = &q.owner {
            c.insert("owner".into(), json!(o));
        }
        if !q.helpers.is_empty() {
            c.insert("helpers".into(), json!(q.helpers));
        }
        if !q.people.is_empty() {
            c.insert("for".into(), json!(q.people));
        }
        if let Some(w) = q.wip {
            c.insert("at_most_taken".into(), json!(w));
        }
        if let Some(n) = q.tries {
            c.insert("at_most_attempts".into(), json!(n));
        }
        let list = items.as_array().cloned().unwrap_or_default();
        let aside = list.iter().filter(|i| crate::keep::is_aside(i)).count();
        c.insert("aside".into(), json!(aside));
        let late = list
            .iter()
            .filter(|i| crate::keep::overdue(i, now()))
            .count();
        c.insert("overdue".into(), json!(late));
        let escalated = list
            .iter()
            .filter(|i| !matches!(i["state"].as_str(), Some("done" | "blocked")))
            .filter(|i| crate::keep::has_escalated(i))
            .count();
        c.insert("escalated".into(), json!(escalated));
        out.insert(q.name.clone(), Value::Object(c));
    }
    Ok(Value::Object(out))
}

pub fn items(
    file: &File,
    board: &dyn Board,
    queue: &str,
    state: Option<&str>,
) -> Result<Value, String> {
    let Some(q) = file.queue(queue) else {
        return Err(format!("no queue `{queue}`"));
    };
    let owner = q.owner.clone().unwrap_or_default();
    let items = kept(
        board,
        "",
        &Op::Items {
            queue: queue.into(),
        },
        now(),
    )?;
    Ok(Value::Array(
        items
            .as_array()
            .into_iter()
            .flatten()
            .filter(|i| match state {
                None => true,
                Some("overdue") => crate::keep::overdue(i, now()),
                Some("aside") => crate::keep::is_aside(i),
                Some(s) => i["state"] == s && !crate::keep::is_aside(i),
            })
            .map(|i| item_json(i, &owner))
            .collect(),
    ))
}

/// Who does something with an item, and with what words: the body of a
/// request, the flags of a command.
#[derive(Default, Clone, Copy)]
pub struct Hand<'a> {
    pub role: &'a str,
    pub who: &'a str,
    pub to: &'a str,
    /// Why it was closed, or what is noted.
    pub said: &'a str,
    pub blocked: bool,
    pub evidence: Option<&'a Value>,
    /// What there is of the work so far.
    pub draft: Option<&'a Value>,
    /// With no draft of whoever had it.
    pub fresh: bool,
}

/// What a person may do with an item: what an operator may (`release`,
/// `ready`, `close`, `drop`), and, on a queue that is `for` people, what
/// those may (`take`, `pass`, `release`, `close`, `note`).
pub fn act(
    file: &File,
    board: &dyn Board,
    queue: &str,
    id: &str,
    what: &str,
    hand: &Hand,
) -> Result<Value, String> {
    act_at(file, board, queue, id, what, hand, now())
}

/// `act`, at that time.
pub fn act_at(
    file: &File,
    board: &dyn Board,
    queue: &str,
    id: &str,
    what: &str,
    hand: &Hand,
    now: u64,
) -> Result<Value, String> {
    let q = file
        .queue(queue)
        .ok_or_else(|| format!("no queue `{queue}`"))?;
    let (who, said) = (hand.who.trim(), hand.said.trim());
    let theirs = crate::people::ON_ITEM.contains(&what);
    if !theirs && !["ready", "drop"].contains(&what) {
        return Err(format!("`{what}` is not something to do with an item"));
    }
    if what == "close" && hand.blocked && said.is_empty() {
        return Err("an item closed blocked says why: `reason`".into());
    }
    if what == "note" && said.is_empty() {
        return Err("`note` says something: `note`".into());
    }
    if ["pass", "share"].contains(&what) && hand.to.trim().is_empty() {
        return Err(format!("`{what}` says to whom: `to`"));
    }
    if what == "draft" && hand.draft.is_none_or(Value::is_null) {
        return Err("`draft` keeps what there is of the work: `value`".into());
    }
    let evidence = match hand.evidence {
        None => json!({}),
        Some(e) => {
            let ty = q.evidence.clone().unwrap_or(Type::Text);
            let e = &crate::expr::whole(e.clone(), &ty, file);
            crate::expr::conform(e, &ty, file)
                .map_err(|m| format!("the evidence is a {}: {m}", crate::expr::type_name(&ty)))?;
            json!({"evidence": e})
        }
    };
    let mut to_role = String::new();
    if !q.people.is_empty() {
        let roles = q.people.join(", ");
        if hand.role.is_empty() {
            return Err(format!(
                "`{queue}` is worked by people ({roles}): say as whom you `{what}` it (`as`), and who you are (`who`)"
            ));
        }
        let of_these: Vec<&str> = q.people.iter().map(String::as_str).collect();
        // One of another role who was asked for help writes on it.
        let helps = ["note", "draft"].contains(&what);
        if !helps && !of_these.contains(&hand.role) {
            return Err(format!(
                "role `{}` may not {what} an item of `{queue}`: it is for {roles}",
                hand.role
            ));
        }
        if crate::people::Person::new(hand.role, Some(who))
            .who
            .is_empty()
        {
            return Err(format!("say who you are (`who`): `{what}` is a person's"));
        }
        crate::staff::says(file, hand.role, who)?;
        if ["pass", "share"].contains(&what) {
            let to = crate::people::handed_to(Some(file), &of_these, what, hand.to)?;
            if what == "pass" {
                let role = crate::people::as_whom(Some(file), &of_these, &to);
                to_role = role.as_str().unwrap_or("").into();
                crate::away::not_there(&crate::away::all(board, now), &to)?;
            }
        }
    } else if theirs && !["release", "close"].contains(&what) {
        return Err(format!(
            "`{queue}` is worked by the program alone: a queue whose items people take themselves says so, `queue {queue}: {} by {} for {}`",
            crate::expr::type_name(&q.ty),
            q.by,
            file.roles.first().map_or("clerk", String::as_str)
        ));
    }
    let (queue, id) = (queue.to_string(), id.to_string());
    let op = if theirs && !q.people.is_empty() {
        Op::Person(crate::people::OnItem {
            queue,
            id,
            what: what.into(),
            role: hand.role.into(),
            who: who.into(),
            to: hand.to.trim().into(),
            to_role,
            note: said.into(),
            done: !hand.blocked,
            work: evidence,
            wip: q.wip.map(|w| w as usize),
            draft: hand.draft.cloned().unwrap_or_default(),
            counted: file.asked.contains(crate::staff::WORKED),
            outside: !q.people.iter().any(|r| r == hand.role),
            fresh: hand.fresh,
            at_once: q.at_once,
            lapse: crate::people::lapse(q),
            ..Default::default()
        })
    } else {
        let who = match who {
            "" => "a person".to_string(),
            who => who.to_string(),
        };
        match what {
            "release" => Op::ItemRelease { queue, id, who },
            "ready" => Op::ItemReady { queue, id, who },
            "close" => Op::ItemClose {
                queue,
                id,
                done: !hand.blocked,
                reason: said.into(),
                who,
            },
            _ => Op::ItemDrop { queue, id },
        }
    };
    kept(board, "", &op, now)
}

/// Every item of a queue dropped, open and closed: the queue starts again
/// empty. An item is named by its key in a path, which a key with a space or
/// a `/` cannot be; this names none. With a condition, those of which it
/// holds: it reads the fields of the item, and `state`, `reason`, `by`,
/// `attempts` where the item has none of that name.
pub fn empty(
    file: &File,
    board: &dyn Board,
    queue: &str,
    only: Option<&str>,
) -> Result<Value, String> {
    let Some(q) = file.queue(queue) else {
        return Err(format!("no queue `{queue}`"));
    };
    let only = only.map(crate::worklist::condition).transpose()?;
    let fields = |i: &Value| {
        let mut fields = crate::expr::whole(i["value"].clone(), &q.ty, file);
        for k in ["state", "reason", "by", "attempts"] {
            if fields[k].is_null() && fields.is_object() {
                fields[k] = i[k].clone();
            }
        }
        fields
    };
    let queue = queue.to_string();
    let now = now();
    let items = kept(
        board,
        "",
        &Op::Items {
            queue: queue.clone(),
        },
        now,
    )?;
    let items = items.as_array().map_or(&[][..], Vec::as_slice);
    let read: Vec<Value> = items.iter().map(fields).collect();
    if let Some(e) = &only {
        crate::worklist::readable(e, &read)?;
    }
    let fits = |v: &Value| {
        only.as_ref()
            .is_none_or(|e| crate::worklist::fits(file, e, v))
    };
    let mut dropped = 0;
    for id in items
        .iter()
        .zip(&read)
        .filter(|(_, v)| fits(v))
        .filter_map(|(i, _)| i["id"].as_str())
    {
        let op = Op::ItemDrop {
            queue: queue.clone(),
            id: id.into(),
        };
        dropped += kept(board, "", &op, now)?["dropped"].as_u64().unwrap_or(0);
    }
    Ok(json!({"dropped": dropped}))
}

/// What may be said of an item from outside, beside the item itself.
const OF_AN_ITEM: [&str; 3] = ["priority", "due", "expires"];

/// `{"priority": "high", "due": "2027-01-04", "expires": "..."}`, as a step's
/// `add` keeps it. What is neither one of these nor `known` is refused.
fn work_of(file: &File, said: &Value, known: &[&str]) -> Result<Value, String> {
    let mut work = json!({});
    for (k, v) in said.as_object().into_iter().flatten() {
        if known.contains(&k.as_str()) {
            continue;
        }
        if !OF_AN_ITEM.contains(&k.as_str()) {
            let all = known.iter().chain(&OF_AN_ITEM);
            let all = all.filter(|w| !["as", "who"].contains(w));
            let all: Vec<String> = all.map(|w| format!("`{w}`")).collect();
            return Err(format!(
                "`{k}` is not said of an item: it is one of {}, and the item's own fields stand in `item`",
                all.join(", ")
            ));
        }
        let text = v.as_str().unwrap_or("");
        work[k] = match k.as_str() {
            "priority" if crate::ast::PRIORITIES.contains(&text) => v.clone(),
            "priority" => {
                return Err(format!(
                    "`priority` is one of {}, and was {v}",
                    crate::ast::PRIORITIES.join(", ")
                ))
            }
            _ if v.is_null() => continue,
            _ => json!(moment(file, k, text)?),
        };
    }
    Ok(work)
}

fn moment(file: &File, what: &str, t: &str) -> Result<u64, String> {
    crate::keep::moment(t, crate::zone::of_run(file, &Value::Null).as_deref()).ok_or_else(|| {
        format!("`{what}`: {t:?} is not a date (2027-01-04) or a moment (2027-01-04T09:00:00Z)")
    })
}

/// Work handed to a queue from outside: the application says there is
/// something to do. Held to the queue's type, named as every item is.
pub fn add(
    file: &File,
    board: &dyn Board,
    queue: &str,
    item: &Value,
    until: Option<&str>,
    reason: &str,
    replacing: bool,
) -> Result<Value, String> {
    add_with(
        file,
        board,
        queue,
        item,
        until,
        reason,
        replacing,
        json!({}),
    )
}

/// As `add`, with what is said of the item as work (`work_of`).
#[allow(clippy::too_many_arguments)]
fn add_with(
    file: &File,
    board: &dyn Board,
    queue: &str,
    item: &Value,
    until: Option<&str>,
    reason: &str,
    replacing: bool,
    mut work: Value,
) -> Result<Value, String> {
    let q = file
        .queue(queue)
        .ok_or_else(|| format!("no queue `{queue}`"))?;
    let item = &crate::expr::whole(item.clone(), &q.ty, file);
    crate::expr::conform(item, &q.ty, file)
        .map_err(|m| format!("not a {}: {m}", crate::expr::type_name(&q.ty)))?;
    let id = crate::keep::identity(item, &q.by)?;
    let until = match until {
        None => Value::Null,
        Some(t) => json!({"at": moment(file, "until", t)?}),
    };
    crate::keep::as_the_queue_says(q, &mut work);
    kept(
        board,
        "",
        &Op::Put {
            queue: queue.into(),
            id,
            value: item.clone(),
            until,
            reason: reason.into(),
            run: "a person".into(),
            by: "a person".into(),
            work,
            replacing,
        },
        now(),
    )
}

fn may_look(file: &File, queue: &str, query: &str) -> bool {
    let role = crate::serve::query_value(query, "as").unwrap_or("");
    file.queue(queue)
        .is_none_or(|q| q.seen.is_empty() || q.people.iter().chain(&q.seen).any(|r| r == role))
}

fn failed(m: String) -> (u16, Value) {
    (400, json!({"error": m}))
}

/// The server's routes: `GET /notes`, `GET /notes/{workflow}`, `PUT
/// /notes/{workflow}/{name}` `{"value": ...}`, `DELETE /notes/{workflow}`
/// (or `/{name}`); `GET /carried`, `GET /carried/{queue}[?state=]`, `POST
/// /carried/{queue}` `{"item": ..., "until"?, "reason"?, "replacing"?}`, `POST
/// /carried/{queue}/{id}/release|ready|close` (`{"outcome": "done"|"blocked",
/// "reason"}`), `DELETE /carried/{queue}/{id}` (or `/{queue}`, every item of
/// it).
#[allow(clippy::too_many_arguments)]
pub fn route(
    file: &File,
    board: &dyn Board,
    runs: Option<&std::path::Path>,
    method: &str,
    segments: &[&str],
    query: &str,
    body: &Value,
) -> (u16, Value) {
    let ok = |r: Result<Value, String>| match r {
        Ok(v) => (200, v),
        Err(m) => failed(m),
    };
    match (method, segments) {
        ("GET", ["notes"]) => ok(notes(file, board, None).map(|n| json!({"notes": n}))),
        ("GET", ["notes", wf]) => ok(notes(file, board, Some(wf)).map(|n| json!({"notes": n}))),
        ("PUT", ["notes", wf, name]) => match body.get("value") {
            Some(v) => ok(note_set(file, board, wf, name, v)),
            None => failed("the body is {\"value\": ...}".into()),
        },
        ("DELETE", ["notes", wf]) => ok(note_clear(file, board, wf, None)),
        ("DELETE", ["notes", wf, name]) => ok(note_clear(file, board, wf, Some(name))),
        ("GET", ["carried"]) => ok(counts(file, board).map(|c| json!({"queues": c}))),
        ("GET", ["carried", "figures"]) if file.queue("figures").is_none() => {
            ok(figures(file, board, runs))
        }
        // `seen by manager`: those, and who works its items; nobody else.
        ("GET", ["carried", q]) if !may_look(file, q, query) => {
            let q = file.queue(q).expect("a queue that says who sees it");
            let who = q.people.iter().chain(&q.seen).map(String::as_str);
            let who = who.collect::<Vec<_>>().join(", ");
            (403, json!({"error": format!("the items of `{}` are seen by {who}: say as whom you look (`?as=`)", q.name)}))
        }
        ("GET", ["carried", q]) => {
            let state = crate::serve::query_value(query, "state");
            ok(items(file, board, q, state).map(|i| json!({"items": i})))
        }
        ("POST", ["carried", q]) => match body.get("item") {
            Some(item) => {
                // (`as`, as everywhere: who says so.)
                let known = ["item", "until", "reason", "replacing", "as", "who"];
                ok(work_of(file, body, &known).and_then(|work| {
                    add_with(
                        file,
                        board,
                        q,
                        item,
                        body["until"].as_str(),
                        body["reason"].as_str().unwrap_or(""),
                        body["replacing"] == true,
                        work,
                    )
                }))
            }
            None => failed(
                "the body is {\"item\": {...}, \"until\"?: \"2027-01-04\", \"expires\"?, \"due\"?, \"priority\"?: \"high\", \"reason\"?: \"...\", \"replacing\"?: true}"
                    .into(),
            ),
        },
        ("POST", ["carried", q, id, what])
            if *what == "ready" || crate::people::ON_ITEM.contains(what) =>
        {
            let of = |k: &str| body[k].as_str().unwrap_or("");
            let takes: &[&str] = match *what {
                "pass" => &["to", "reason", "fresh"],
                "share" => &["to"],
                "note" => &["note"],
                "draft" => &["value"],
                "close" => &["outcome", "reason", "evidence", "then"],
                "ready" => &[],
                "release" | "begin" => &["reason", "fresh"],
                _ => &["reason"],
            };
            // Said, and not dropped: what else is asked for is not done.
            let known = |k: &&String| takes.contains(&k.as_str()) || *k == "as" || *k == "who";
            if let Some(k) = body.as_object().into_iter().flatten().map(|(k, _)| k).find(|k| !known(k)) {
                let all: Vec<String> = ["as", "who"].iter().chain(takes).map(|k| format!("`{k}`")).collect();
                return failed(format!("`{what}` takes {}, not `{k}`", all.join(", ")));
            }
            let blocked = match body["outcome"].as_str() {
                None | Some("done") => false,
                Some("blocked") => true,
                Some(_) => return failed("`outcome` is `done` or `blocked`".into()),
            };
            let said = if *what == "note" { "note" } else { "reason" };
            let hand = Hand {
                role: of("as"),
                who: of("who"),
                to: of("to"),
                said: of(said),
                blocked,
                evidence: body.get("evidence").filter(|e| !e.is_null()),
                draft: body.get("value"),
                fresh: body["fresh"] == true,
            };
            ok(act(file, board, q, id, what, &hand))
        }
        ("DELETE", ["carried", q]) => {
            let only = crate::serve::query_value(query, "where").map(crate::serve::decoded);
            ok(empty(file, board, q, only.as_deref()))
        }
        ("DELETE", ["carried", q, id]) => {
            let as_whom = |k| crate::serve::query_value(query, k).unwrap_or("");
            let hand = Hand {
                role: as_whom("as"),
                who: as_whom("who"),
                ..Default::default()
            };
            ok(act(file, board, q, id, "drop", &hand))
        },
        (_, ["locks", ..]) => locks_route(file, board, None, method, segments, body),
        _ => (404, json!({"error": "no such route"})),
    }
}

/// `GET /locks`, and `POST /locks/{name}/release` `{"key": [...]}`: the locks
/// of the program, and those of its workspace where its members meet.
pub fn locks_route(
    file: &File,
    board: &dyn Board,
    meet: Option<&Meet>,
    method: &str,
    segments: &[&str],
    body: &Value,
) -> (u16, Value) {
    let ok = |r: Result<Value, String>| match r {
        Ok(v) => (200, v),
        Err(m) => failed(m),
    };
    match (method, segments) {
        ("GET", ["locks"]) => ok(all_locks(file, board, meet).map(|l| json!({"locks": l}))),
        ("POST", ["locks", name, "release"]) => {
            let key: Option<Vec<String>> = match body.get("key") {
                None => Some(vec![]),
                Some(k) => k
                    .as_array()
                    .map(|k| k.iter().map(crate::expr::text).collect()),
            };
            match key {
                Some(key) => ok(free_lock(file, board, meet, name, &key)),
                None => {
                    failed("the body is {\"key\": [\"A-17\"]}, or {} for a lock with no key".into())
                }
            }
        }
        _ => (404, json!({"error": "no such route"})),
    }
}

// ---- the locks runs hold ----

fn lock_op(board: &dyn Board, op: crate::lock::Lop) -> Result<Value, String> {
    crate::board::kept(board, "", &Op::Lock(op), now())
}

/// The locks held and waited for now: `[{lock, held, waiting}]`.
pub fn locks(board: &dyn Board) -> Result<Value, String> {
    lock_op(board, crate::lock::Lop::All)
}

/// The same, and after them those the program shares with its workspace, by
/// whichever member they are held.
pub fn all_locks(file: &File, board: &dyn Board, meet: Option<&Meet>) -> Result<Value, String> {
    let mut all = locks(board)?;
    let shared: Vec<String> = file
        .locks
        .iter()
        .filter(|l| l.of.is_some())
        .map(|l| l.named())
        .collect();
    if let (Some(m), false) = (meet, shared.is_empty()) {
        let theirs = m.op(&crate::lock::Lop::All, now())?;
        let known = |slot: &str| {
            let name = slot.split('(').next().unwrap_or(slot);
            shared.iter().any(|s| s == name)
        };
        let theirs = theirs.as_array().into_iter().flatten();
        let theirs = theirs.filter(|l| l["lock"].as_str().is_some_and(known));
        all.as_array_mut().expect("a list").extend(theirs.cloned());
    }
    Ok(all)
}

/// Lets go of a lock whose run will not: one that died and that nobody will
/// play again. `key` is written as a person writes it, `A-17` or `17`.
pub fn lock_free(
    file: &File,
    board: &dyn Board,
    name: &str,
    key: &[String],
) -> Result<Value, String> {
    free_lock(file, board, None, name, key)
}

/// The same, for a lock of the workspace too.
pub fn free_lock(
    file: &File,
    board: &dyn Board,
    meet: Option<&Meet>,
    name: &str,
    key: &[String],
) -> Result<Value, String> {
    let l = file.lock(name).ok_or_else(|| {
        let hint = crate::check::near(name, file.locks.iter().map(|l| l.name.as_str()));
        format!("the program has no lock `{name}`{hint}")
    })?;
    if key.len() != l.params.len() {
        let names: Vec<&str> = l.params.iter().map(|p| p.0.as_str()).collect();
        return Err(if names.is_empty() {
            format!("`{name}` has no key: it is one lock for the whole program")
        } else {
            format!(
                "`{name}` is held by its key: say which one ({})",
                names.join(", ")
            )
        });
    }
    let key = key
        .iter()
        .zip(&l.params)
        .map(|(k, (p, ty))| match file.under(ty) {
            crate::ast::Type::Int => k
                .parse::<i64>()
                .map(Value::from)
                .map_err(|_| format!("`{p}` of `{name}` is a number, not {k}")),
            _ => Ok(Value::from(k.as_str())),
        });
    let slot = crate::lock::slot(&l.named(), &key.collect::<Result<Vec<_>, _>>()?);
    let free = crate::lock::Lop::Free { slot };
    match (&l.of, meet) {
        (None, _) => lock_op(board, free),
        (Some(_), Some(m)) => m.op(&free, now()),
        (Some(_), None) => Err(crate::meet::unmet(&l.named(), None)),
    }
}

// ---- the command line ----

pub fn locks_command(
    file: &File,
    board: &dyn Board,
    meet: Option<&Meet>,
    args: &[String],
) -> Result<i32, String> {
    let shared = |h: &Value| if h["shared"] == true { " shared" } else { "" };
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    match args {
        [] => {
            let all = all_locks(file, board, meet)?;
            let all = all.as_array().map(Vec::as_slice).unwrap_or(&[]);
            if all.is_empty() {
                println!("no lock is held, and none is waited for");
            }
            for l in all {
                println!("{}", s(&l["lock"]));
                for (list, does) in [("held", "held"), ("waiting", "waited for")] {
                    for h in l[list].as_array().into_iter().flatten() {
                        println!(
                            "    {does}{} by run {} ({}) since {}",
                            shared(h),
                            s(&h["run"]),
                            s(&h["by"]),
                            s(&h["since"])
                        );
                    }
                }
            }
        }
        [release, name, key @ ..] if release == "release" => {
            let r = free_lock(file, board, meet, name, key)?;
            let runs: Vec<String> = r["runs"].as_array().into_iter().flatten().map(s).collect();
            if runs.is_empty() {
                println!("{} was not held", s(&r["lock"]));
            } else {
                println!(
                    "{} is free (it was held by run {})",
                    s(&r["lock"]),
                    runs.join(", ")
                );
            }
        }
        _ => return Err("usage: leash locks <program> [release NAME [KEY]]".into()),
    }
    Ok(0)
}

fn print_notes(file: &File, n: &Value) {
    for (wf, list) in n.as_object().into_iter().flatten() {
        match file.shared(wf) {
            Some(_) => {
                let users: Vec<&str> = file
                    .workflows
                    .iter()
                    .filter(|w| w.body.shared.contains(wf))
                    .map(|w| w.name.as_str())
                    .collect();
                println!(
                    "{wf}  (shared: {})",
                    if users.is_empty() {
                        "no workflow reads them".to_string()
                    } else {
                        format!("read by {}", users.join(", "))
                    }
                );
            }
            None => println!("{wf}"),
        }
        for (name, h) in list.as_object().into_iter().flatten() {
            let value = crate::expr::short(&h["value"], 100);
            if h["kept"] == true {
                println!(
                    "  {name:<16} = {value}   (version {}, written {} by {}{})",
                    h["version"],
                    h["at"].as_str().unwrap_or("?"),
                    h["by"].as_str().unwrap_or("?"),
                    if h["declared"] == false {
                        ", no longer declared by the program"
                    } else {
                        ""
                    }
                );
            } else {
                println!("  {name:<16} = {value}   (not written yet: what the program says it starts as)");
            }
        }
    }
}

/// `leash notes <program> [workflow] [set NAME JSON | clear [NAME]]`
pub fn notes_command(file: &File, board: &dyn Board, args: &[String]) -> Result<i32, String> {
    match args {
        [] => print_notes(file, &notes(file, board, None)?),
        [wf] => print_notes(file, &notes(file, board, Some(wf))?),
        [wf, set, name, value] if set == "set" => {
            let v: Value = serde_json::from_str(value)
                .or_else(|_| Ok::<Value, String>(Value::String(value.clone())))?;
            let r = note_set(file, board, wf, name, &v)?;
            println!("`{name}` of `{wf}` is now version {}", r["version"]);
        }
        [wf, clear] if clear == "clear" => {
            let r = note_clear(file, board, wf, None)?;
            println!("cleared {} note(s) of `{wf}`", r["cleared"]);
        }
        [wf, clear, name] if clear == "clear" => {
            let r = note_clear(file, board, wf, Some(name))?;
            println!("cleared {} note(s) of `{wf}`", r["cleared"]);
        }
        _ => {
            return Err(
                "usage: leash notes <program> [workflow] [set NAME JSON | clear [NAME]]".into(),
            )
        }
    }
    Ok(0)
}

/// `leash carried <program> [queue [state] | queue add JSON [replacing] [until DATE] |
/// queue take|begin|suspend|resume|release|ready|drop ID | queue pass|share ID NAME |
/// queue note ID WORDS | queue draft ID JSON |
/// queue close ID done|blocked [reason]]`, `by` the one who does it.
pub fn carried_command(
    file: &File,
    board: &dyn Board,
    runs: &std::path::Path,
    args: &[String],
    by: &Hand,
    only: Option<&str>,
) -> Result<i32, String> {
    match args {
        [f] if f == "--figures" || f == "figures" && file.queue("figures").is_none() => {
            print_figures(&figures(file, board, Some(runs))?);
        }
        [] => {
            for (q, c) in counts(file, board)?.as_object().into_iter().flatten() {
                let line: Vec<String> = c
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter(|(s, n)| !s.starts_with("at_most_") && n.as_u64().is_some_and(|n| n != 0))
                    .map(|(s, n)| format!("{n} {s}"))
                    .collect();
                println!(
                    "{q:<16} {}{}{}",
                    if line.is_empty() { "empty".into() } else { line.join(", ") },
                    match c["owner"].as_str() {
                        Some(o) => format!("   (owned by {o})"),
                        None => String::new(),
                    },
                    match c["helpers"].as_array() {
                        Some(h) => format!(
                            " (helped by {})",
                            h.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", ")
                        ),
                        None => String::new(),
                    }
                );
            }
        }
        // (`ready` is a state as well as a word about one item, which names it.)
        [q] | [q, _] if args.len() == 1 || args[1] != "add" && args[1] != "drop" && !crate::people::ON_ITEM.contains(&args[1].as_str()) => {
            let state = args.get(1).map(String::as_str);
            if let Some(o) = file.queue(q).and_then(|d| d.owner.as_ref()) {
                println!("owned by {o}: only the workflows it works in take or close these");
            }
            if let Some(h) = file.queue(q).filter(|d| !d.helpers.is_empty()) {
                println!("helped by {}: they may add evidence and comments, and hand items in", h.helpers.join(", "));
            }
            if let Some(p) = file.queue(q).filter(|d| !d.people.is_empty()) {
                println!("for {}: these people take, pass on, note on and close its items (`--as ROLE --who NAME`)", p.people.join(", "));
            }
            for i in items(file, board, q, state)?.as_array().into_iter().flatten() {
                println!(
                    "{:<16} {:<9} {:<7}{}{}{} attempts {}  {}{}{}",
                    i["id"].as_str().unwrap_or(""),
                    i["state"].as_str().unwrap_or(""),
                    i["priority"].as_str().unwrap_or("normal"),
                    match i["due"].as_str() {
                        Some(d) if i["overdue"] == true => format!(" OVERDUE since {d}"),
                        Some(d) => format!(" due {d}"),
                        None => String::new(),
                    },
                    match i["expires"].as_str().filter(|_| i["state"] != "done" && i["state"] != "blocked") {
                        Some(at) => format!(" expires {at}"),
                        None => String::new(),
                    },
                    match i["responsible"].as_str() {
                        Some(r) if !r.is_empty() => format!(" ({r})"),
                        _ => String::new(),
                    },
                    i["attempts"],
                    match i["by"].as_str() {
                        Some(b) if !b.is_empty() => format!("by {b}  "),
                        _ => String::new(),
                    },
                    i["until"].as_str().unwrap_or(""),
                    match i["reason"].as_str() {
                        Some(r) if !r.is_empty() => format!("  last: {r}"),
                        _ => String::new(),
                    }
                );
                if i["failed"].as_u64().unwrap_or(0) > 0 {
                    println!(
                        "    {} run(s) failed on it{}{}",
                        i["failed"],
                        match i["failure"].as_str() {
                            Some(w) => format!(", the last: {w}"),
                            None => String::new(),
                        },
                        match i["aside"].as_str() {
                            Some(at) => format!(". Set aside {at}: `{q} ready {}` lets it be taken again", i["id"].as_str().unwrap_or("")),
                            None => String::new(),
                        }
                    );
                }
                if !i["newer"].is_null() {
                    println!(
                        "    found again since: {}",
                        crate::expr::short(&i["newer"], 100)
                    );
                }
                if i["draft"].is_object() {
                    println!("    draft by {}: {}", i["draft"]["who"].as_str().unwrap_or(""), crate::expr::short(&i["draft"]["value"], 100));
                }
                for (k, label) in [("stage", "stage"), ("next", "next")] {
                    if let Some(v) = i[k].as_str().filter(|v| !v.is_empty()) {
                        println!("    {label}: {v}");
                    }
                }
                if let Some(ev) = i["evidence"].as_array().filter(|e| !e.is_empty()) {
                    let ev: Vec<String> = ev.iter().map(crate::expr::text).collect();
                    println!("    evidence: {}", ev.join("; "));
                }
                if let Some(h) = i["handoff"].as_object() {
                    println!(
                        "    handed by {} from {}{}{}{}{}",
                        h["by"].as_str().unwrap_or("?"),
                        h["from"].as_str().unwrap_or("outside a queue"),
                        match h["accepted"].as_str() {
                            Some(a) => format!(", accepted {a}"),
                            None => match h["accept_by"].as_str() {
                                Some(t) => format!(", to take by {t}"),
                                None => ", not taken yet".into(),
                            },
                        },
                        match h["done_by"].as_str() {
                            Some(t) => format!(", to finish by {t}"),
                            None => String::new(),
                        },
                        match h["escalated"].as_array().filter(|e| !e.is_empty()) {
                            Some(e) => format!(", ESCALATED ({})", e.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", ")),
                            None => String::new(),
                        },
                        if h["refused"].is_object() { ", refused" } else { "" }
                    );
                }
                for h in i["history"].as_array().into_iter().flatten().rev().take(3).collect::<Vec<_>>().into_iter().rev() {
                    println!(
                        "    {} {} {}{}",
                        h["at"].as_u64().map(show).unwrap_or_default(),
                        h["event"].as_str().unwrap_or(""),
                        h["run"].as_str().unwrap_or(""),
                        match h["reason"].as_str() {
                            Some(r) if !r.is_empty() => format!(": {r}"),
                            _ => String::new(),
                        }
                    );
                }
            }
        }
        [q, add, json, rest @ ..] if add == "add" => {
            let item: Value = serde_json::from_str(json).map_err(|e| format!("the item: {e}"))?;
            let (rest, replacing) = match rest.split_first() {
                Some((r, rest)) if r == "replacing" => (rest, true),
                _ => (rest, false),
            };
            let usage = "usage: leash carried <program> <queue> add JSON [replacing] [until DATE] [due DATE] [expires MOMENT] [priority high]";
            let mut said = json!({});
            for pair in rest.chunks(2) {
                match pair {
                    [k, v] if said[k].is_null() => said[k] = json!(v),
                    _ => return Err(usage.into()),
                }
            }
            let work = work_of(file, &said, &["until"])?;
            let r = add_with(
                file,
                board,
                q,
                &item,
                said["until"].as_str(),
                "added by a person",
                replacing,
                work,
            )?;
            println!("{}", r);
        }
        [q, what] if what == "drop" => {
            let only = only.ok_or_else(|| {
                format!("`{q} drop` takes the id of an item, or `--where 'kind == \"old\"'` for each that is so; `--where true` for all of them")
            })?;
            let all = (only != "true").then_some(only);
            println!("{} item(s) of `{q}` dropped", empty(file, board, q, all)?["dropped"]);
        }
        [q, what, id] if matches!(what.as_str(), "take" | "begin" | "release" | "ready" | "drop" | "suspend" | "resume") => {
            act(file, board, q, id, what, by)?;
            println!("`{id}` of `{q}`: {what} done");
        }
        [q, what, id, words @ ..] if matches!(what.as_str(), "pass" | "note" | "draft" | "share") && !words.is_empty() => {
            let words = words.join(" ");
            let value = serde_json::from_str(&words).unwrap_or_else(|_| json!(words));
            let hand = match what.as_str() {
                "pass" | "share" => Hand { to: &words, ..*by },
                "draft" => Hand { draft: Some(&value), ..*by },
                _ => Hand { said: &words, ..*by },
            };
            act(file, board, q, id, what, &hand)?;
            println!("`{id}` of `{q}`: {what} done");
        }
        [q, c, id, how, reason @ ..] if c == "close" && (how == "done" || how == "blocked") => {
            let reason = reason.join(" ");
            let hand = Hand {
                said: &reason,
                blocked: how == "blocked",
                ..*by
            };
            act(file, board, q, id, "close", &hand)?;
            println!("`{id}` of `{q}` is {how}");
        }
        _ => return Err("usage: leash carried <program> [--figures | queue [state|overdue|aside] | queue add JSON [replacing] [until DATE] | queue take|begin|suspend|resume|release|ready|drop ID | queue pass|share ID NAME | queue note ID WORDS | queue draft ID JSON | queue close ID done|blocked [reason] | queue drop --where CONDITION] [--as ROLE --who NAME] [--fresh yes]".into()),
    }
    Ok(0)
}

fn print_figures(f: &Value) {
    let line = |name: &str, x: &Value| {
        println!(
            "{name:<16} open {:<3} overdue {:<3} reopened {:<3} escalated {:<3} take {}m  close {}m  accept {}m{}",
            x["open"], x["overdue"], x["reopened"], x["escalated"],
            x["take_minutes"], x["close_minutes"], x["accept_minutes"],
            match x["owner"].as_str() {
                Some(o) => format!("   (owned by {o})"),
                None => String::new(),
            }
        );
    };
    println!("queues (mean minutes from carried to taken, to closed, and from handed to accepted)");
    for (q, x) in f["queues"].as_object().into_iter().flatten() {
        line(q, x);
    }
    if f["owners"].as_object().is_some_and(|o| !o.is_empty()) {
        println!("owners");
        for (o, x) in f["owners"].as_object().into_iter().flatten() {
            line(o, x);
        }
    }
    let a = &f["approvals"];
    if a.is_object() {
        println!(
            "approvals: {} open, {} went to a backup, {} unanswered in time",
            a["open"], a["to_backup"], a["unanswered"]
        );
        for (k, x) in a["by_agent"].as_object().into_iter().flatten() {
            println!(
                "  asked by {k:<14} {} answered, mean {}m, longest {}m",
                x["answered"], x["mean_minutes"], x["longest_minutes"]
            );
        }
        for (k, x) in a["by_role"].as_object().into_iter().flatten() {
            println!(
                "  answered by {k:<11} {} answered, mean {}m, longest {}m",
                x["answered"], x["mean_minutes"], x["longest_minutes"]
            );
        }
    }
}
