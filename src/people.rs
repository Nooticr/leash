//! Who does something in a run: the role they do it as, and the name they
//! gave. Which people a question is for (`ask clerk(case.handler, not
//! starter)`), whether two are one person, and who has a question in hand:
//! a person may claim it, pass it on, give it back, and note something on it.

use crate::journal::{key_of, Journal};
use serde_json::{json, Value};

/// A role, and the name of the person of it; `""` where none was given.
#[derive(Clone, Copy, Debug)]
pub struct Person<'a> {
    pub role: &'a str,
    pub who: &'a str,
}

/// Whether one is another.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Told {
    Same,
    Another,
    /// Only one of them gave a name.
    Unknown,
}

/// Two spellings of one name: `Ana`, `ana `.
pub fn one_name(a: &str, b: &str) -> bool {
    let plain = |s: &str| s.trim().to_lowercase();
    plain(a) == plain(b)
}

impl<'a> Person<'a> {
    pub fn new(role: &'a str, who: Option<&'a str>) -> Person<'a> {
        // (A name that is the role's says no more than the role.)
        let who = who.map(str::trim).filter(|w| *w != role);
        let who = who.unwrap_or("");
        Person { role, who }
    }

    /// Of what is on record: `{"by": role, "who": name}`.
    pub fn of(d: &'a Value) -> Person<'a> {
        Person::new(d["by"].as_str().unwrap_or(""), d["who"].as_str())
    }

    /// The name, or the role where there is none.
    pub fn name(&self) -> &'a str {
        match self.who.is_empty() {
            true => self.role,
            false => self.who,
        }
    }

    pub fn said(&self) -> String {
        match self.who.is_empty() {
            true => self.role.to_string(),
            false => format!("{} ({})", self.who, self.role),
        }
    }

    /// Whether this one, who comes second, is the other. With no name on
    /// either side the role is the person. Where the first gave one and this
    /// one does not, nobody can tell; nor where they are of the same role
    /// and only one of them gave a name.
    pub fn beside(&self, first: &Person) -> Told {
        match (self.who.is_empty(), first.who.is_empty()) {
            (false, false) if one_name(self.who, first.who) => Told::Same,
            (false, false) => Told::Another,
            (true, true) if self.role == first.role => Told::Same,
            (true, true) => Told::Another,
            (true, false) => Told::Unknown,
            (false, true) if self.role == first.role => Told::Unknown,
            (false, true) => Told::Another,
        }
    }
}

/// What the answer of `people` names: a text, or a list of them. None (a
/// `Text?` that is none) names nobody, and asks anyone of the role.
pub fn names(v: &Value) -> Result<Option<Vec<String>>, String> {
    let all: Vec<String> = match v {
        Value::Null => return Ok(None),
        Value::Array(l) => l.iter().map(crate::expr::text).collect(),
        v => vec![crate::expr::text(v)],
    };
    let all: Vec<String> = all.iter().map(|n| n.trim().to_string()).collect();
    if all.is_empty() || all.iter().any(String::is_empty) {
        return Err("it names nobody: `none` asks anyone of the role".into());
    }
    Ok(Some(all))
}

/// Whether this person may answer a question for these people: `{"only":
/// ["ana"], "not": [{"by": "clerk", "who": "ana"}]}`. `backup`: the role it
/// has gone to since, where the names were of the role asked first.
fn is_for(people: &Value, me: &Person, backup: Option<&str>) -> Result<(), String> {
    let all = |k: &str| people[k].as_array().into_iter().flatten();
    for other in all("not") {
        // One named alone (`not work(first).who`) is that person, whatever
        // the role.
        let first = Person::of(other);
        let why = other["why"].as_str().unwrap_or("");
        match me.beside(&first) {
            Told::Another => {}
            Told::Same => {
                return Err(format!(
                    "`{}` {why}, and this question is for somebody else",
                    me.name()
                ))
            }
            Told::Unknown if me.who.is_empty() => {
                return Err(format!(
                    "this question is not for `{}`, who {why}: say who you are (`who`)",
                    first.name()
                ))
            }
            Told::Unknown => {
                return Err(format!(
                    "whoever {why}, as {}, gave no name, and may be `{}`: this question is for somebody else",
                    first.role, me.who
                ))
            }
        }
    }
    let mut only = all("only").filter_map(Value::as_str).peekable();
    if only.peek().is_none() || backup == Some(me.role) {
        return Ok(());
    }
    let list: Vec<&str> = only.collect();
    match list.iter().any(|n| one_name(n, me.who)) {
        true => Ok(()),
        false if me.who.is_empty() => Err(format!(
            "this question is for {}: say who you are (`who`)",
            list.join(", ")
        )),
        false => Err(format!(
            "this question is for {}, and not for `{}`",
            list.join(", "),
            me.who
        )),
    }
}

/// What a person does with a question besides answering it.
pub const HANDS: [&str; 4] = ["claim", "pass", "release", "note"];

/// The events of it.
pub const KINDS: [&str; 4] = ["ask.claimed", "ask.passed", "ask.released", "ask.noted"];

/// Who has it in hand, and what was noted on it, put with an open question
/// (`claimed`, `notes`).
pub fn in_hand(j: &Journal, ask: &mut Value) {
    let id = ask["data"]["id"].clone();
    let n = ask["data"]["n"].clone();
    let mut held = Value::Null;
    let mut notes: Vec<Value> = vec![];
    for e in KINDS.iter().flat_map(|k| j.of_kind(k)) {
        let d = &e["data"];
        if d["id"] != id || d["n"] != n {
            continue;
        }
        notes.push(e.clone());
    }
    // In the order in which they were done, whatever their kind.
    notes.sort_by_key(|e| e["seq"].as_u64().unwrap_or(0));
    let mut said = vec![];
    for e in &notes {
        let d = &e["data"];
        match e["kind"].as_str().unwrap_or("") {
            "ask.claimed" => held = json!({"by": d["by"], "who": d["who"], "at": e["ts"]}),
            "ask.passed" => {
                held = json!({"by": d["by"], "who": d["to"], "from": d["who"], "at": e["ts"]})
            }
            "ask.released" => held = Value::Null,
            _ => {}
        }
        if let Some(words) = d["note"].as_str() {
            said.push(json!({"by": d["by"], "who": d["who"], "at": e["ts"], "note": words}));
        }
    }
    if !held.is_null() {
        ask["data"]["claimed"] = held;
    }
    if !said.is_empty() {
        ask["data"]["notes"] = Value::Array(said);
    }
}

/// Whether this person may answer that open question, as far as people go:
/// it is for them, and nobody else has it in hand.
pub fn may_answer(ask: &Value, me: &Person) -> Result<(), String> {
    let held = &ask["claimed"];
    let backup = ask["backup"].as_str();
    // Handed on to them by whoever had it: `not` holds all the same.
    let passed = held["from"].is_string() && one_name(held["who"].as_str().unwrap_or(""), me.who);
    let people = &ask["context"]["people"];
    match passed {
        true => is_for(&json!({"not": people["not"]}), me, backup)?,
        false => is_for(people, me, backup)?,
    }
    if held.is_object() && !one_name(held["who"].as_str().unwrap_or(""), me.who) {
        return Err(format!(
            "{} has this question in hand{}: it is theirs to answer, to pass on (`pass`) or to give back (`release`)",
            held["who"].as_str().unwrap_or(""),
            match held["from"].as_str() {
                Some(f) => format!(", passed on by {f}"),
                None => String::new(),
            }
        ));
    }
    Ok(())
}

impl Journal {
    /// What a person does with an open question besides answering it:
    /// `claim` it (nobody else answers it then), `pass` it `to` somebody,
    /// `release` it, for anyone it is for to take, or `note` something on it.
    pub fn record_hand(
        &mut self,
        id: &str,
        what: &str,
        me: &Person,
        to: Option<&str>,
        note: Option<&str>,
    ) -> Result<(), String> {
        let pending = self.pending();
        let Some(ask) = pending.iter().find(|e| e["data"]["id"] == id) else {
            return Err(format!("nothing is waiting under `{id}`"));
        };
        let d = &ask["data"];
        let roles = d["roles"].as_array().into_iter().flatten();
        if !roles.clone().any(|r| r == me.role) {
            let roles: Vec<&str> = roles.filter_map(Value::as_str).collect();
            return Err(format!(
                "role `{}` may not {what} this question: it is for {}",
                me.role,
                roles.join(", ")
            ));
        }
        if me.who.is_empty() {
            return Err(format!("say who you are (`who`): `{what}` is a person's"));
        }
        let note = note.map(str::trim).filter(|n| !n.is_empty());
        let mut data = json!({"id": id, "n": d["n"], "by": me.role, "who": me.who});
        let kind = match what {
            "claim" => {
                if one_name(d["claimed"]["who"].as_str().unwrap_or(""), me.who) {
                    return Ok(());
                }
                may_answer(d, me)?;
                "ask.claimed"
            }
            "pass" => {
                may_answer(d, me)?;
                let to = to.map(str::trim).filter(|t| !t.is_empty());
                let to = to.ok_or("`pass` says to whom: `to`")?;
                let not = json!({"not": d["context"]["people"]["not"]});
                is_for(&not, &Person::new(me.role, Some(to)), None)?;
                data["to"] = json!(to);
                "ask.passed"
            }
            "release" => {
                if !d["claimed"].is_object() {
                    return Err(
                        "nobody has this question in hand: there is nothing to give back".into(),
                    );
                }
                // By whoever it is for, too: one who is away must not keep
                // everybody waiting. The record says who did.
                is_for(&d["context"]["people"], me, d["backup"].as_str())
                    .or_else(|m| may_answer(d, me).map_err(|_| m))?;
                "ask.released"
            }
            "note" => {
                note.ok_or("`note` says something: `note`")?;
                "ask.noted"
            }
            other => {
                return Err(format!(
                    "`{other}` is nothing one does with a question: {}",
                    HANDS.join(", ")
                ))
            }
        };
        if let Some(words) = note {
            data["note"] = json!(words);
        }
        let of = |k: &str| ask[k].as_str().unwrap_or("").to_string();
        self.emit_next(&of("addr"), &of("path"), kind, key_of(&[id]), data);
        Ok(())
    }
}

/// One to look for work for: a role, a name, or both; nobody in particular
/// where neither is given.
#[derive(Clone, Copy, Default)]
pub struct Whose<'a> {
    pub role: Option<&'a str>,
    pub who: Option<&'a str>,
}

/// The questions that are open in a run, and are this person's to answer:
/// asked of the role, for them, and not in another's hands.
pub fn asked(journal: &str, whose: &Whose) -> Vec<Value> {
    let Ok(j) = Journal::existing(journal) else {
        return vec![];
    };
    let mut out = vec![];
    for q in j.pending() {
        let d = &q["data"];
        let roles: Vec<&str> = d["roles"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if whose.role.is_some_and(|r| !roles.contains(&r)) {
            continue;
        }
        // A name alone is looked for as each role that is asked.
        let as_roles = match whose.role {
            Some(r) => vec![r],
            None => roles.clone(),
        };
        let me = |r| Person::new(r, whose.who);
        if whose.who.is_some() && !as_roles.iter().any(|r| may_answer(d, &me(r)).is_ok()) {
            continue;
        }
        let context = &d["context"];
        let people = &context["people"];
        let not: Vec<&str> = people["not"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|n| Person::of(n).name())
            .collect();
        out.push(json!({
            "ask": d["id"], "n": d["n"], "step": q["path"], "message": d["message"],
            "roles": roles, "choices": d["choices"], "show": context["show"],
            "wants": context["wants"], "for": people["only"], "not": not,
            "claimed": d["claimed"], "notes": d["notes"],
            "since": q["ts"].as_u64().map(crate::keep::show),
            "timeout": d["timeout"],
        }));
    }
    out
}

/// The items of the queues that are `for` people, which are this person's to
/// work on: in their hands, or free and not somebody else's.
pub fn to_work(
    file: &crate::ast::File,
    board: &dyn crate::board::Board,
    whose: &Whose,
) -> Result<Vec<Value>, String> {
    let mut out = vec![];
    for q in file.queues.iter().filter(|q| !q.people.is_empty()) {
        if whose.role.is_some_and(|r| !q.people.iter().any(|p| p == r)) {
            continue;
        }
        let items = crate::keep_admin::items(file, board, &q.name, None)?;
        for mut i in items.as_array().cloned().unwrap_or_default() {
            let holder = i["in_hand"]["who"].as_str().unwrap_or("");
            let assigned = i["assignee"].as_str().unwrap_or("");
            let theirs = match (i["state"].as_str().unwrap_or(""), whose.who) {
                ("done" | "blocked", _) => false,
                ("taken", None) => true,
                ("taken", Some(me)) => one_name(holder, me),
                (_, None) => true,
                (_, Some(me)) => {
                    let of_role = whose.role.is_some_and(|r| one_name(r, assigned));
                    assigned.is_empty() || of_role || one_name(assigned, me)
                }
            };
            if theirs {
                i["queue"] = json!(q.name);
                out.push(i);
            }
        }
    }
    Ok(out)
}

/// What a person does with an item of a queue that is `for` their role.
#[derive(Debug, Clone, Default)]
pub struct OnItem {
    pub queue: String,
    pub id: String,
    /// One of `ON_ITEM`.
    pub what: String,
    pub role: String,
    pub who: String,
    pub to: String,
    pub note: String,
    /// Closed as done, and not as blocked.
    pub done: bool,
    /// `{"evidence": ...}`, what it is closed with.
    pub work: Value,
    /// `at most 3 taken`.
    pub wip: Option<usize>,
}

pub const ON_ITEM: [&str; 5] = ["take", "pass", "release", "close", "note"];

/// `Op::Person`, carried out on the board.
pub(crate) fn on_item(
    m: &mut serde_json::Map<String, Value>,
    p: &OnItem,
    now: u64,
) -> Result<Value, String> {
    use crate::keep::{closed, forgiven, history, items, log, now_closed, set_work, taken_away};
    let (queue, id, who) = (p.queue.as_str(), p.id.as_str(), p.who.as_str());
    let all = items(m, queue);
    let held = all.values().filter(|i| i["state"] == "taken").count();
    let Some(it) = all.get_mut(id) else {
        return Err(format!("`{queue}` has no item `{id}`"));
    };
    let taken = it["state"] == "taken";
    let holder = it["taken_by"].as_str().unwrap_or("").to_string();
    let by_a_run = taken && !it["person"].is_object();
    let mine = taken && !by_a_run && one_name(&holder, who);
    // What another has in hand is not worked on, passed on or closed under
    // them: it is given back first, and the record says by whom.
    if taken && !mine && ["take", "pass", "close"].contains(&p.what.as_str()) {
        let holder = match by_a_run {
            true => format!("a run ({holder})"),
            false => holder,
        };
        return Err(format!(
            "item `{id}` of `{queue}` is held by {holder}: `release` it first"
        ));
    }
    if closed(it) && p.what != "note" {
        return Err(format!(
            "item `{id}` of `{queue}` is closed ({})",
            it["state"].as_str().unwrap_or("")
        ));
    }
    match p.what.as_str() {
        "take" | "pass" => {
            let to = match p.what == "pass" {
                true => p.to.trim(),
                false => who,
            };
            let assigned = it["assignee"].as_str().unwrap_or("").to_string();
            if p.what == "take" {
                if mine {
                    return Ok(json!({"id": id, "state": "taken", "by": who}));
                }
                let theirs = [p.role.as_str(), who]
                    .iter()
                    .any(|n| one_name(n, &assigned));
                if !assigned.is_empty() && !theirs {
                    return Err(format!(
                        "item `{id}` of `{queue}` is assigned to {assigned}: `pass` it to whoever is to do it now"
                    ));
                }
            } else {
                it["assignee"] = json!(to);
            }
            if !taken && p.wip.is_some_and(|w| held >= w) {
                return Err(format!(
                    "`{queue}` has {held} items in hand, as many as it says (`at most {held} taken`): one is closed or given back first"
                ));
            }
            forgiven(it);
            it["state"] = json!("taken");
            it["taken_by"] = json!(to);
            it["by"] = json!(to);
            it["until"] = Value::Null;
            it["person"] = json!({"by": p.role, "who": to, "at": now});
            if to != who {
                it["person"]["from"] = json!(who);
            }
            let line = match p.what == "pass" {
                true => [&format!("to {to}"), p.note.as_str()]
                    .iter()
                    .filter(|w| !w.is_empty())
                    .copied()
                    .collect::<Vec<_>>()
                    .join(": "),
                false => p.note.clone(),
            };
            let event = if p.what == "pass" {
                "passed on"
            } else {
                "taken"
            };
            history(it, now, who, event, &line);
            it["updated"] = json!(now);
            if it["handoff"].is_object() && it["handoff"]["accepted_at"].is_null() {
                it["handoff"]["accepted_at"] = json!(now);
                history(it, now, who, "accepted", to);
            }
            Ok(json!({"id": id, "state": "taken", "by": to}))
        }
        "release" => {
            if !taken {
                return Err(format!(
                    "item `{id}` is {}, held by nobody",
                    it["state"].as_str().unwrap_or("")
                ));
            }
            if one_name(it["assignee"].as_str().unwrap_or(""), &holder) {
                it["assignee"] = json!("");
            }
            taken_away(it, who, now);
            forgiven(it);
            it["state"] = json!("ready");
            it["taken_by"] = Value::Null;
            it["until"] = Value::Null;
            log(it, now, who, "released", &p.note);
            Ok(json!({"id": id, "state": "ready"}))
        }
        "close" => {
            set_work(it, &p.work, now, who);
            forgiven(it);
            let to = if p.done { "done" } else { "blocked" };
            it["state"] = json!(to);
            it["taken_by"] = Value::Null;
            it["by"] = json!(who);
            it["until"] = Value::Null;
            log(it, now, who, to, &p.note);
            now_closed(it, queue, now);
            Ok(json!({"id": id, "state": to, "by": who}))
        }
        _ => {
            history(it, now, who, "comment", &p.note);
            it["updated"] = json!(now);
            Ok(json!({"id": id, "state": it["state"]}))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_left_out_is_not_another_person() {
        let p = |role, who: &'static str| Person { role, who };
        let ana = p("clerk", "ana");
        assert_eq!(p("clerk", "Ana ").beside(&ana), Told::Same);
        assert_eq!(p("owner", "ana").beside(&ana), Told::Same);
        assert_eq!(p("clerk", "bo").beside(&ana), Told::Another);
        assert_eq!(p("clerk", "").beside(&ana), Told::Unknown);
        assert_eq!(p("owner", "").beside(&ana), Told::Unknown);
        // Where nobody gives a name the role is the person.
        let clerk = p("clerk", "");
        assert_eq!(p("clerk", "").beside(&clerk), Told::Same);
        assert_eq!(p("owner", "").beside(&clerk), Told::Another);
        assert_eq!(p("clerk", "bo").beside(&clerk), Told::Unknown);
        assert_eq!(p("owner", "bo").beside(&clerk), Told::Another);
    }

    #[test]
    fn a_question_for_a_person_is_answered_by_that_one() {
        let people = json!({"only": ["ana"], "not": [{"by": "", "who": "bo", "why": "x"}]});
        let may = |who| is_for(&people, &Person::new("clerk", who), None).is_ok();
        assert!(may(Some("ANA")));
        assert!(!may(Some("cy")) && !may(Some("bo")) && !may(None));
        // Gone to another role: the name was of the first.
        let boss = |who| is_for(&people, &Person::new("boss", who), Some("boss")).is_ok();
        assert!(boss(Some("dee")) && !boss(Some("bo")) && !boss(None));
    }
}
