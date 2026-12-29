//! Somebody is away: `leash away . ana until 2027-01-05 cover ben`. What they
//! have in hand goes to whoever stands in for them, or back to everybody who
//! may do it; what is put to them alone from then on goes the same way; and
//! `least_busy`, `in_turn` and `random` give somebody who is there. It is
//! kept on the board, beside what each of them has open, until they are back.

use crate::ast::File;
use crate::journal::Journal;
use crate::people::{one_name, Doing, Person};
use serde_json::{json, Map, Value};

/// One who is away.
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub who: String,
    /// When they are back; None: once somebody says so.
    pub until: Option<u64>,
    /// Who stands in for them.
    pub cover: Option<String>,
    pub since: u64,
    /// Who said so: a role and a name, or nobody in particular.
    pub by: (String, String),
}

/// What is done about it on the board (`keep::Op::Away`).
#[derive(Debug, Clone)]
pub enum Aop {
    Gone(Mark),
    Back {
        who: String,
    },
    /// Who is away now. Changes nothing.
    All,
}

impl Mark {
    fn of(v: &Value) -> Option<Mark> {
        let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
        Some(Mark {
            who: v["who"].as_str()?.to_string(),
            until: v["until"].as_u64(),
            cover: v["cover"].as_str().map(String::from),
            since: v["since"].as_u64()?,
            by: (text("by"), text("said")),
        })
    }

    fn kept(&self) -> Value {
        json!({"who": self.who, "until": self.until, "cover": self.cover, "since": self.since,
            "by": self.by.0, "said": self.by.1})
    }

    /// For whoever reads it.
    pub fn shown(&self) -> Value {
        json!({"who": self.who, "until": self.until.map(crate::keep::show), "cover": self.cover,
            "since": crate::keep::show(self.since)})
    }

    /// `ana is away until 2027-01-05T00:00:00Z`.
    pub fn said(&self) -> String {
        match self.until {
            Some(t) => format!("{} is away until {}", self.who, crate::keep::show(t)),
            None => format!("{} is away", self.who),
        }
    }
}

/// `Op::Away`, carried out on the board.
pub(crate) fn apply(m: &mut Map<String, Value>, op: &Aop, now: u64) -> Result<Value, String> {
    let people = m.entry("people").or_insert_with(|| json!({}));
    let all = people["away"].take();
    let mut all = match all {
        Value::Object(all) => all,
        _ => Map::new(),
    };
    // Whoever is back by now.
    all.retain(|_, v| v["until"].as_u64().is_none_or(|t| t > now));
    let out = match op {
        Aop::Gone(mark) => {
            all.insert(crate::staff::key(&mark.who), mark.kept());
            json!({})
        }
        Aop::Back { who } => json!({"was": all.remove(&crate::staff::key(who)).is_some()}),
        Aop::All => json!(all.values().collect::<Vec<_>>()),
    };
    match all.is_empty() {
        true => {
            people.as_object_mut().expect("just made").remove("away");
        }
        false => people["away"] = json!(all),
    }
    Ok(out)
}

/// Those who are away now.
pub fn all(board: &dyn crate::board::Board, now: u64) -> Vec<Mark> {
    let op = crate::keep::Op::Away(Aop::All);
    let all = crate::board::kept(board, "", &op, now).unwrap_or_default();
    let all = all.as_array().into_iter().flatten();
    all.filter_map(Mark::of).collect()
}

/// The mark of one of them, if they are away.
pub fn mark_of<'a>(marks: &'a [Mark], who: &str) -> Option<&'a Mark> {
    marks.iter().find(|m| one_name(&m.who, who))
}

/// Who stands in for them: the cover, or the cover's own where that one is
/// away too; None where nobody does.
pub fn cover_of(marks: &[Mark], who: &str) -> Option<String> {
    let mut at = mark_of(marks, who)?;
    for _ in 0..=marks.len() {
        let cover = at.cover.as_ref()?;
        match mark_of(marks, cover) {
            None => return Some(cover.clone()),
            Some(next) => at = next,
        }
    }
    None
}

/// Who holds what somebody away has been given: that person's place in the
/// list `m` of a board, for whoever works on it there.
pub(crate) fn on_board(m: &Map<String, Value>, now: u64) -> Vec<Mark> {
    let all = m.get("people").and_then(|p| p["away"].as_object());
    let all = all.into_iter().flat_map(|a| a.values());
    let there = |m: &Mark| m.until.is_none_or(|t| t > now);
    all.filter_map(Mark::of).filter(there).collect()
}

/// Work is passed on to somebody who is there.
pub fn not_there(marks: &[Mark], to: &str) -> Result<(), String> {
    let Some(m) = mark_of(marks, to) else {
        return Ok(());
    };
    let more = match cover_of(marks, to) {
        Some(c) => format!(", and {c} stands in for them"),
        None => String::new(),
    };
    Err(format!("{}{more}", m.said()))
}

/// Somebody leaves, or somebody says that they have.
#[derive(Clone, Copy, Default)]
pub struct Leave<'a> {
    pub who: &'a str,
    pub until: Option<u64>,
    pub cover: Option<&'a str>,
    /// What they have in hand is handed on as it was at first.
    pub fresh: bool,
    /// Who says so; None: whoever runs the program.
    pub me: Option<Person<'a>>,
}

/// When they are back, as it was written: a day, a moment, or how long.
pub fn back_at(
    file: &File,
    until: Option<&str>,
    long: Option<&str>,
    now: u64,
) -> Result<Option<u64>, String> {
    match (until.map(str::trim), long.map(str::trim)) {
        (None, None) => Ok(None),
        (Some(_), Some(_)) => Err("`until` a day or `for` so long: give one or the other".into()),
        (Some(t), None) => {
            let zone = crate::zone::of_run(file, &Value::Null);
            crate::keep::moment(t, zone.as_deref()).map(Some).ok_or_else(|| {
                format!("`until`: \"{t}\" is not a date (2027-01-05) or a moment (2027-01-05T09:00:00Z)")
            })
        }
        (None, Some(d)) => match crate::expr::duration_ms(d) {
            Some(ms) if ms > 0 => Ok(Some(now + ms as u64)),
            _ => Err(format!("`for`: \"{d}\" is not a duration (4h, 3d)")),
        },
    }
}

/// Whether this person may say that of `who`: whose own it is, or somebody
/// they answer to.
fn may_say(file: &File, me: &Option<Person>, who: &str) -> Result<(), String> {
    let Some(me) = me else { return Ok(()) };
    crate::staff::says(file, me.role, me.who)?;
    if me.who.is_empty() {
        return Err(
            "say who you are (`who`): somebody says of themselves that they are away".into(),
        );
    }
    if one_name(me.who, who) {
        return Ok(());
    }
    let above = crate::staff::answers_to(file, "above", who).unwrap_or_default();
    let above: Vec<&str> = above
        .as_array()
        .map_or(vec![], |a| a.iter().filter_map(Value::as_str).collect());
    if above.iter().any(|a| one_name(a, me.who)) {
        return Ok(());
    }
    Err(match above.is_empty() {
        true => format!("{} may not say whether {who} is there: that is for {who}", me.who),
        false => format!(
            "{} may not say whether {who} is there: that is for {who}, or {}, whom {who} answers to",
            me.who,
            above.join(", ")
        ),
    })
}

/// Written down: from now on they are away.
pub fn leaves(
    file: &File,
    board: &dyn crate::board::Board,
    l: &Leave,
    now: u64,
) -> Result<Mark, String> {
    let who = crate::staff::known(file, "", l.who)?;
    may_say(file, &l.me, &who)?;
    if l.until.is_some_and(|t| t <= now) {
        return Err(format!(
            "{} is over: `until` says when {who} is back",
            crate::keep::show(l.until.unwrap_or(0))
        ));
    }
    let cover = match l.cover.map(str::trim).filter(|c| !c.is_empty()) {
        None => None,
        Some(c) => {
            let c = crate::staff::known(file, "", c)?;
            if one_name(&c, &who) {
                return Err(format!("{who} cannot stand in for themselves"));
            }
            not_there(&all(board, now), &c)?;
            Some(c)
        }
    };
    let by = l.me.as_ref().map_or(("", ""), |m| (m.role, m.who));
    let mark = Mark {
        who,
        until: l.until,
        cover,
        since: now,
        by: (by.0.to_string(), by.1.to_string()),
    };
    let op = crate::keep::Op::Away(Aop::Gone(mark.clone()));
    crate::board::kept(board, "", &op, now)?;
    Ok(mark)
}

/// They are there again. Whether they had been away.
pub fn returns(
    file: &File,
    board: &dyn crate::board::Board,
    who: &str,
    me: &Option<Person>,
    now: u64,
) -> Result<bool, String> {
    let who = crate::staff::known(file, "", who)?;
    may_say(file, me, &who)?;
    let op = crate::keep::Op::Away(Aop::Back { who });
    let was = crate::board::kept(board, "", &op, now)?;
    Ok(was["was"] == true)
}

/// As what somebody has a question in hand: one of the roles it is for that
/// is theirs.
fn role_of(file: &File, d: &Value, who: &str) -> String {
    let asked = d["roles"].as_array().into_iter().flatten();
    let mut roles: Vec<&str> = asked.filter_map(Value::as_str).collect();
    roles.extend(crate::people::entitled(d).unwrap_or_default());
    let held = &d["claimed"];
    if held["from"].is_null() {
        roles.extend(held["by"].as_str());
        roles.rotate_right(usize::from(held["by"].is_string()));
    }
    let theirs = |r: &&&str| crate::staff::known(file, r, who).is_ok();
    let first = roles.iter().find(theirs).or(roles.first());
    first.map_or(String::new(), |r| r.to_string())
}

/// The mark of whoever has that question in hand, or is the one it is put
/// to, where they are away. One they took themselves since is theirs.
fn whose<'a>(marks: &'a [Mark], ask: &Value) -> Option<&'a Mark> {
    let who = crate::staff::whose(ask)?;
    let mark = mark_of(marks, &who)?;
    let held = &ask["data"]["claimed"];
    let took =
        held["who"].is_string() && held["from"].is_null() && held["at"].as_u64() > Some(mark.since);
    // `begin at once`: it is in their hands from when it was put.
    let put = ask["data"]["at"].as_u64().or(ask["ts"].as_u64());
    (!took || held["at"].as_u64() == put).then_some(mark)
}

/// The open questions of a run that are in the hands of somebody away, or
/// were put to them alone, go to whoever stands in for them, or back to all
/// it is for. What was done with each: `{ask, who, to}`, or `{ask, who, why}`
/// where it stays with them. `of`: only the question of that step.
pub fn hand_on(
    j: &mut Journal,
    file: &File,
    marks: &[Mark],
    of: Option<&str>,
    fresh: bool,
    now: u64,
) -> Vec<Value> {
    if marks.is_empty() {
        return vec![];
    }
    let open = match of {
        Some(a) => j.pending_at(std::iter::once(a), |_| true),
        None => j.pending(),
    };
    let mut out = vec![];
    for ask in open {
        let Some(mark) = whose(marks, &ask) else {
            continue;
        };
        let d = &ask["data"];
        let id = d["id"].as_str().unwrap_or("");
        let role = role_of(file, d, &mark.who);
        let own = Person::new(&role, Some(&mark.who));
        // Whoever said so may do it where the one who is away may not.
        let other = Person::new(&mark.by.0, Some(&mark.by.1));
        let cover = cover_of(marks, &mark.who);
        let note = mark.said();
        let mut why = None;
        let mut to = Value::Null;
        let mut done = false;
        for (what, me) in [
            ("pass", &own),
            ("pass", &other),
            ("release", &own),
            ("release", &other),
        ] {
            if me.who.is_empty() || what == "pass" && cover.is_none() {
                continue;
            }
            let with = Doing {
                to: cover.as_deref().filter(|_| what == "pass"),
                note: Some(&note),
                at: Some(now),
                fresh,
                file: Some(file),
                ..Default::default()
            };
            match j.record_hand(id, what, me, &with) {
                Ok(()) => {
                    to = json!(with.to);
                    done = true;
                    break;
                }
                Err(m) => why = why.or(Some(m)),
            }
        }
        let mut one =
            json!({"ask": id, "step": ask["path"], "message": d["message"], "who": mark.who});
        match done {
            true => one["to"] = to,
            false => one["why"] = json!(why),
        }
        out.push(one);
    }
    out
}

/// The same of a run that nobody plays now, by its journal, and of how much
/// each has open.
fn in_run(
    path: &str,
    file: &File,
    board: &dyn crate::board::Board,
    marks: &[Mark],
    fresh: bool,
    now: u64,
) -> Result<Vec<Value>, String> {
    let theirs = |j: &Journal| j.pending().iter().any(|q| whose(marks, q).is_some());
    if !Journal::existing(path).is_ok_and(|j| theirs(&j)) {
        return Ok(vec![]);
    }
    let _turn = crate::journal::take_turn(path)?;
    let mut j = Journal::existing_for_writing(path)?;
    let done = hand_on(&mut j, file, marks, None, fresh, now);
    j.written()?;
    counted(&j, board, &done, now);
    Ok(done)
}

/// Whose each of these is now, for a program that counts what its people
/// have open.
pub fn counted(j: &Journal, board: &dyn crate::board::Board, done: &[Value], now: u64) {
    if done.is_empty() {
        return;
    }
    let open = j.pending();
    for one in done {
        let its = open.iter().find(|q| q["data"]["id"] == one["ask"]);
        crate::staff::moved(board, its, now);
    }
}

/// The items somebody away has in hand, or that are theirs to take, on every
/// queue people work.
pub fn items(
    file: &File,
    board: &dyn crate::board::Board,
    mark: &Mark,
    fresh: bool,
    now: u64,
) -> Vec<Value> {
    let marks = all(board, now);
    let cover = cover_of(&marks, &mark.who);
    let note = mark.said();
    let mut out = vec![];
    for q in file.queues.iter().filter(|q| !q.people.is_empty()) {
        let items = crate::keep_admin::items(file, board, &q.name, None).unwrap_or_default();
        let held = |i: &&Value| {
            i["state"] == "taken" && one_name(i["in_hand"]["who"].as_str().unwrap_or(""), &mark.who)
        };
        for i in items.as_array().into_iter().flatten().filter(held) {
            let id = i["id"].as_str().unwrap_or("");
            let role = |r: &&String| crate::staff::known(file, r, &mark.who).is_ok();
            let role = q.people.iter().find(role).unwrap_or(&q.people[0]);
            let act = |what: &str, to: &str| {
                let hand = crate::keep_admin::Hand {
                    role,
                    who: &mark.who,
                    to,
                    said: &note,
                    fresh,
                    ..Default::default()
                };
                crate::keep_admin::act_at(file, board, &q.name, id, what, &hand, now)
            };
            let mut one = json!({"queue": q.name, "id": id, "who": mark.who});
            let passed = cover.as_deref().map(|c| act("pass", c));
            match passed {
                Some(Ok(_)) => one["to"] = json!(cover),
                first => match act("release", "") {
                    Ok(_) => one["to"] = Value::Null,
                    Err(m) => one["why"] = json!(first.and_then(Result::err).unwrap_or(m)),
                },
            }
            out.push(one);
        }
    }
    out
}

/// Somebody is away: written down, and everything they have in hand, in
/// every one of these runs and on every queue, handed on. `{who, until,
/// cover, moved: [...], left: [...]}`.
pub fn goes(
    file: &File,
    board: &dyn crate::board::Board,
    runs: &[(String, String)],
    l: &Leave,
    now: u64,
) -> Result<Value, String> {
    let mark = leaves(file, board, l, now)?;
    let marks = all(board, now);
    let mut all = vec![];
    for (id, path) in runs {
        // One that cannot be written to now is said to stay with them.
        match in_run(path, file, board, &marks, l.fresh, now) {
            Ok(done) => all.extend(done.into_iter().map(|mut one| {
                one["run"] = json!(id);
                one
            })),
            Err(m) => all.push(json!({"run": id, "who": mark.who, "why": m})),
        }
    }
    all.extend(items(file, board, &mark, l.fresh, now));
    let (left, moved): (Vec<Value>, Vec<Value>) =
        all.into_iter().partition(|one| !one["why"].is_null());
    let mut out = mark.shown();
    out["moved"] = json!(moved);
    out["left"] = json!(left);
    Ok(out)
}

/// A line for each thing that was handed on, and each that was not.
pub fn told(done: &Value) -> Vec<String> {
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    let which = |v: &Value| match v["queue"].is_string() {
        true => format!("{} {}", text(&v["queue"]), text(&v["id"])),
        false => format!("{} {}", text(&v["run"]), text(&v["step"])),
    };
    let moved = done["moved"].as_array().into_iter().flatten();
    let left = done["left"].as_array().into_iter().flatten();
    let moved = moved.map(|v| match v["to"].as_str() {
        Some(to) => format!("  {}: to {to}", which(v)),
        None => format!("  {}: given back", which(v)),
    });
    let left = left.map(|v| {
        format!(
            "  {}: still theirs: {}",
            which(v).trim_end(),
            text(&v["why"])
        )
    });
    moved.chain(left).collect()
}
