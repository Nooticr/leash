//! Who does something in a run: the role they do it as, and the name they
//! gave. Which people a question is for (`ask clerk(case.handler, not
//! starter)`), whether two are one person, and who has a question in hand:
//! a person may claim it, pass it on, give it back, and note something on it.

use crate::ast::File;
use crate::journal::{key_of, Journal};
use serde_json::{json, Value};
use std::collections::HashMap;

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
/// `Text?` that is none) and an empty list name nobody: a `not` leaves
/// nobody out then.
pub fn names(v: &Value) -> Result<Option<Vec<String>>, String> {
    let all: Vec<String> = match v {
        Value::Null => return Ok(None),
        Value::Array(l) => l.iter().map(crate::expr::text).collect(),
        v => vec![crate::expr::text(v)],
    };
    let all: Vec<String> = all.iter().map(|n| n.trim().to_string()).collect();
    if all.iter().any(String::is_empty) {
        return Err(match v.is_array() {
            true => "one of its names is an empty text, which is nobody's: leave it out, `.filter(n => n != \"\")`".into(),
            false => "an empty text is nobody's name".into(),
        });
    }
    Ok(Some(all))
}

/// Whether this person may answer a question for these people: `{"only":
/// ["ana"], "not": [{"by": "clerk", "who": "ana"}]}`. `backup`: the role it
/// has gone to since, where the names were of the role asked first.
pub(crate) fn is_for(people: &Value, me: &Person, backup: Option<&str>) -> Result<(), String> {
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
    // Of another role that is asked too, whoever it is.
    let any = all("any").any(|r| r.as_str() == Some(me.role));
    if only.peek().is_none() || any || backup == Some(me.role) {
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
pub const HANDS: [&str; 9] = [
    "claim", "begin", "pass", "release", "note", "draft", "share", "suspend", "resume",
];

/// What may be done `fresh`: as if nobody had worked on it.
pub const FRESH: [&str; 3] = ["pass", "release", "begin"];

pub fn not_fresh(what: &str) -> String {
    format!(
        "`{what}` leaves the work as it is: what is done `fresh` is one of {}",
        FRESH.join(", ")
    )
}

/// The events of it, one for each.
pub const KINDS: [&str; 9] = [
    "ask.claimed",
    "ask.begun",
    "ask.passed",
    "ask.released",
    "ask.noted",
    "ask.drafted",
    "ask.shared",
    "ask.suspended",
    "ask.resumed",
];

/// What goes with it: to whom it is passed or shown, the words of a note,
/// the half of an answer that is a draft, and when it is done (now, where
/// nobody says).
#[derive(Clone, Copy, Default)]
pub struct Doing<'a> {
    pub to: Option<&'a str>,
    pub note: Option<&'a str>,
    pub value: Option<&'a Value>,
    pub at: Option<u64>,
    /// Handed on, given back or begun as it was at first: the draft of
    /// whoever had it is on record, and not with it any more.
    pub fresh: bool,
    /// The program, where whoever does it has it: who its people are.
    pub file: Option<&'a File>,
}

/// Whom work is passed on to, or who is asked for help. It is passed on to a
/// person who can do it, one of these roles; help may come from anybody, and
/// from a whole role (`share engineer`).
pub fn handed_to(
    file: Option<&File>,
    roles: &[&str],
    what: &str,
    to: &str,
) -> Result<String, String> {
    let to = to.trim();
    let is_role = roles.contains(&to) || file.is_some_and(|f| f.roles.iter().any(|r| r == to));
    match (what, is_role) {
        ("pass", true) => {
            return Err(format!(
                "`{to}` is a role, and work is passed on to a person: `release` gives it back, for any {} to take",
                roles.join(" or ")
            ))
        }
        (_, true) if roles.contains(&to) => {
            return Err(format!(
                "`{to}` is whom this is for: name the one who helps, or a role that is not asked"
            ))
        }
        (_, true) => return Ok(to.to_string()),
        _ => {}
    }
    let Some(file) = file else {
        return Ok(to.to_string());
    };
    if what != "pass" {
        return crate::staff::known(file, "", to);
    }
    let mut known = roles.iter().map(|r| crate::staff::known(file, r, to));
    let first = known.next().unwrap_or_else(|| Ok(to.to_string()));
    first.or_else(|m| known.find_map(Result::ok).ok_or(m))
}

/// As which of these roles somebody who is named has work in hand, or null
/// where nobody can tell: it may be for several, and the program has no list
/// of its people.
pub fn as_whom(file: Option<&File>, roles: &[&str], who: &str) -> Value {
    let known = |f: &File| {
        let theirs = |r: &&&str| crate::staff::known(f, r, who).is_ok();
        roles.iter().find(theirs).filter(|_| f.people.is_some())
    };
    match roles {
        [one] => json!(one),
        _ => json!(file.and_then(known)),
    }
}

/// Whether this person was asked for help with it, by name or as one of a
/// role: they write on it, and one whose role it is may finish it too.
fn is_helper(held: &Value, me: &Person) -> bool {
    let with = held["with"].as_array().into_iter().flatten();
    let mut with = with.filter_map(Value::as_str);
    with.any(|n| n == me.role || one_name(n, me.who))
}

/// What was done with the questions of a run besides answering them, by
/// people and by time, by question, in the order in which it was done.
pub fn hands(j: &Journal) -> HashMap<&str, Vec<&Value>> {
    let by_time = ["ask.escalated", "ask.moved"];
    let kinds = KINDS.iter().chain(&by_time);
    let mut all: Vec<&Value> = kinds.flat_map(|k| j.of_kind(k)).collect();
    all.sort_by_key(|e| e["seq"].as_u64().unwrap_or(0));
    let mut by: HashMap<&str, Vec<&Value>> = HashMap::new();
    for e in all {
        by.entry(e["data"]["id"].as_str().unwrap_or(""))
            .or_default()
            .push(e);
    }
    by
}

/// How an open question stands: whose it is by now, who has it in hand
/// (`claimed`), what was noted on it (`notes`), the half of an answer
/// (`draft`), and for how long its time stood still.
pub fn in_hand(hands: &HashMap<&str, Vec<&Value>>, ask: &mut Value) {
    let n = ask["data"]["n"].clone();
    let (mut held, mut draft) = (Value::Null, Value::Null);
    let mut said = vec![];
    let (mut still, mut since, mut moved) = (0, None, 0);
    // By whom, where it stands still at the will of one who may stop it.
    let (mut paused, mut at_will) = (0, None);
    let id = ask["data"]["id"].as_str().unwrap_or("").to_string();
    // `begin at once`: whoever has it is at it, and one that names a single
    // person is theirs from when it is put.
    let at_once = ask["data"]["context"]["at_once"] == true;
    let theirs = |ask: &Value, at: u64| match (at_once, the_one(&ask["data"])) {
        (true, Some((role, who))) => json!({"by": role, "who": who, "at": at, "begun": at}),
        _ => Value::Null,
    };
    let put = ask["data"]["at"].as_u64().or(ask["ts"].as_u64());
    held = match held {
        Value::Null => theirs(ask, put.unwrap_or(0)),
        held => held,
    };
    for e in hands.get(id.as_str()).into_iter().flatten() {
        let (d, kind) = (&e["data"], e["kind"].as_str().unwrap_or(""));
        let at = d["at"].as_u64().or(e["ts"].as_u64()).unwrap_or(0);
        // Whose it is holds for as long as it is asked, however often.
        match kind {
            // Gone to a backup (`else admin after 4h`): that role may answer
            // it too, and the question says so.
            "ask.escalated" => {
                let to = d["to"].clone();
                if let Some(roles) = ask["data"]["roles"].as_array_mut() {
                    if !roles.contains(&to) {
                        roles.push(to.clone());
                    }
                }
                ask["data"]["backup"] = to;
                continue;
            }
            // `pass to manager after 1d`: theirs, and nobody else's.
            "ask.moved" => {
                ask["data"]["roles"] = json!([d["to"]]);
                let not = ask["data"]["context"]["people"]["not"].clone();
                let mut people = json!({});
                if let Some(only) = d["only"].as_array().filter(|o| !o.is_empty()) {
                    people["only"] = json!(only);
                }
                if not.is_array() {
                    people["not"] = not;
                }
                ask["data"]["context"]["people"] = people;
                if ask["data"]["backup"].is_string() {
                    ask["data"]["backup"] = json!("");
                }
                // By the program, whatever the times of the question are.
                moved += u64::from(d["step"] != true);
                held = theirs(ask, at);
                if d["fresh"] == true {
                    draft = Value::Null;
                }
                if let Some(words) = d["note"].as_str() {
                    said.push(json!({"by": "", "who": PROGRAM, "at": at, "note": words}));
                }
                continue;
            }
            _ if d["n"] != n => continue,
            _ => {}
        }
        let mine = one_name(
            held["who"].as_str().unwrap_or(""),
            d["who"].as_str().unwrap_or(""),
        );
        // Working on it is having it in hand; stopping its clock from
        // outside is not.
        let at_work = ["ask.begun", "ask.drafted", "ask.suspended"].contains(&kind);
        if at_work && held.is_null() && d["at_will"] != true {
            held = json!({"by": d["by"], "who": d["who"], "at": at});
        }
        // Whoever takes it over begins with the clock going, but where one
        // who may has stopped it for all.
        let other_hands = ["ask.passed", "ask.released"].contains(&kind) && at_will.is_none();
        let taken_over = kind == "ask.suspended" && d["at_will"] == true && at_will.is_none();
        if other_hands || taken_over || kind == "ask.resumed" {
            let stood = since.take().map_or(0, |s| at.saturating_sub(s));
            match at_will.take() {
                Some(_) => paused += stood,
                None => still += stood,
            }
            if held.is_object() && stood > 0 {
                held["still"] = json!(held["still"].as_u64().unwrap_or(0) + stood);
            }
        }
        if d["fresh"] == true {
            draft = Value::Null;
        }
        // Given back by the one person it was put to: for all of the role
        // now, but whom a `not` leaves out.
        if d["open"] == true {
            let not = ask["data"]["context"]["people"]["not"].clone();
            ask["data"]["context"]["people"] = match not {
                Value::Null => Value::Null,
                not => json!({ "not": not }),
            };
        }
        match kind {
            "ask.claimed" if !mine => {
                held = json!({"by": d["by"], "who": d["who"], "at": at});
                if at_once {
                    held["begun"] = json!(at);
                }
            }
            // By the program: from the start, and their time with it.
            "ask.begun" if d["again"] == true => {
                held["at"] = json!(at);
                held["still"] = json!(0);
                held["begun"] = match at_once {
                    true => json!(at),
                    false => Value::Null,
                };
            }
            "ask.begun" => held["begun"] = json!(at),
            "ask.passed" => {
                // (As which role: not that of whoever passed it on.)
                let role = d.get("as").unwrap_or(&d["by"]);
                held = json!({"by": role, "who": d["to"], "from": d["who"], "at": at});
                if d["step"] == true {
                    held["from"] = json!(PROGRAM);
                }
                if at_once {
                    held["begun"] = json!(at);
                }
            }
            "ask.released" => held = Value::Null,
            "ask.drafted" => {
                draft = json!({"by": d["by"], "who": d["who"], "at": at, "value": d["value"]})
            }
            "ask.shared" => match held["with"].as_array_mut() {
                Some(with) => with.push(d["to"].clone()),
                None => held["with"] = json!([d["to"]]),
            },
            "ask.suspended" => {
                since = since.or(Some(at));
                if d["at_will"] == true {
                    at_will = at_will.or(d["who"].as_str().map(String::from));
                }
            }
            _ => {}
        }
        if let Some(words) = d["note"].as_str() {
            said.push(match d["step"] == true {
                true => json!({"by": "", "who": PROGRAM, "at": at, "note": words}),
                false => json!({"by": d["by"], "who": d["who"], "at": at, "note": words}),
            });
        }
    }
    let d = &mut ask["data"];
    for (k, v) in [("claimed", held), ("draft", draft)] {
        if !v.is_null() {
            d[k] = v;
        }
    }
    if !said.is_empty() {
        d["notes"] = Value::Array(said);
    }
    for (k, n) in [
        ("suspended", since),
        ("still", Some(still)),
        ("paused", Some(paused)),
        ("moved", Some(moved)),
    ] {
        if let Some(n) = n.filter(|n| *n > 0) {
            d[k] = json!(n);
        }
    }
    if let Some(who) = at_will {
        d["at_will"] = json!(true);
        d["stopped_by"] = json!(who);
    }
}

/// What a question is about: what it shows, or the draft it starts from.
pub fn looked_at(context: &Value) -> &Value {
    match &context["show"] {
        Value::Null => &context["draft"],
        v => v,
    }
}

/// The draft of a question that shows something else.
pub fn starts_as(context: &Value) -> Option<&Value> {
    let draft = &context["draft"];
    (!draft.is_null() && draft != looked_at(context)).then_some(draft)
}

/// Whether an open question is put to one person alone.
pub fn to_one(d: &Value) -> bool {
    the_one(d).is_some()
}

/// The single person an open question is put to, and as what.
fn the_one(d: &Value) -> Option<(&str, &str)> {
    let one = |v: &'_ Value| v.as_array().is_some_and(|a| a.len() == 1);
    let (roles, only) = (&d["roles"], &d["context"]["people"]["only"]);
    match one(roles) && one(only) {
        true => Some((roles[0].as_str()?, only[0].as_str()?)),
        false => None,
    }
}

/// Whether nothing happens to a question by time alone: that whoever has it
/// has laid it aside is then said of it, and stops nothing.
fn no_clock(d: &Value) -> bool {
    let c = &d["context"];
    let clocks = ["timeout_ms", "backup", "moves", "release", "suspend"];
    d["timeout"].is_null() && clocks.iter().all(|k| c[*k].is_null())
}

/// Who noted what the program itself says on a question it moves.
const PROGRAM: &str = "the program";

/// `access { pass: [holder, manager] }`: whoever has it in hand.
pub const HOLDER: &str = "holder";

fn rights_said(who: &[&str]) -> String {
    let said = |w: &&str| match *w {
        HOLDER => "whoever has it in hand".to_string(),
        w => w.to_string(),
    };
    who.iter().map(said).collect::<Vec<_>>().join(", ")
}

/// Whether the clock of a question stands still now: until it has for as
/// long as the question lets it, or for as long as one who may says.
pub fn stands_still(d: &Value, now: u64) -> bool {
    let most = lasts(&d["context"]["suspend"]).unwrap_or(0);
    let left = most.saturating_sub(d["still"].as_u64().unwrap_or(0));
    let since = d["suspended"].as_u64();
    let at_will = d["at_will"] == true || no_clock(d);
    since.is_some_and(|s| at_will || now < s.saturating_add(left))
}

/// When an open question will have been open for so long: the time it stood
/// still (`suspend up to 5d`) does not count. As it stands now.
pub fn open_for(ask: &Value, ms: u64) -> Option<u64> {
    let d = &ask["data"];
    let since = d["at"].as_u64().or(ask["ts"].as_u64())?;
    Some(since.saturating_add(ms).saturating_add(stood(d)))
}

/// For how long, and at most: one that stands still now may until it has
/// for as long as its question lets it.
fn stood(d: &Value) -> u64 {
    let most = lasts(&d["context"]["suspend"]).unwrap_or(0);
    let still = d["still"].as_u64().unwrap_or(0).min(most);
    let paused = d["paused"].as_u64().unwrap_or(0);
    match d["suspended"].is_u64() {
        true if d["at_will"] == true => u64::MAX,
        true => paused.saturating_add(most),
        false => paused.saturating_add(still),
    }
}

fn lasts(v: &Value) -> Option<u64> {
    u64::try_from(crate::expr::duration_ms(v.as_str()?)?).ok()
}

/// What time does to a question, besides ending it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ByTime {
    /// `else admin after 4h`
    Backup,
    /// `pass to manager after 1d`: which of them.
    Pass(usize),
    /// `release after 2h`
    Release,
}

/// What time will do to an open question, as it stands now, the first first.
pub fn by_time(ask: &Value) -> Vec<(u64, ByTime)> {
    let (d, c) = (&ask["data"], &ask["data"]["context"]);
    let mut out = vec![];
    if let (Some(ms), false) = (lasts(&c["backup"]["after"]), d["backup"].is_string()) {
        out.extend(open_for(ask, ms).map(|t| (t, ByTime::Backup)));
    }
    let next = d["moved"].as_u64().unwrap_or(0) as usize;
    if let Some(ms) = lasts(&c["moves"][next]["after"]) {
        out.extend(open_for(ask, ms).map(|t| (t, ByTime::Pass(next))));
    }
    // Counted from when they took it, or were given it.
    if let (Some(ms), Some(at)) = (lasts(&c["release"]), d["claimed"]["at"].as_u64()) {
        let mut still = d["claimed"]["still"].as_u64().unwrap_or(0);
        if d["suspended"].is_u64() {
            still += stood(d).saturating_sub(d["still"].as_u64().unwrap_or(0));
        }
        out.push((at.saturating_add(ms).saturating_add(still), ByTime::Release));
    }
    out.sort_by_key(|(t, _)| *t);
    out
}

/// Whether this event says that the time of that question ran out. Those of
/// a talk stand at one place, one after the other, and each says its own.
pub fn ended(e: &Value, ask: &Value) -> bool {
    let its = &e["data"]["id"];
    e["kind"] == "ask.timeout"
        && e["addr"] == ask["addr"]
        && (its.is_null() || *its == ask["data"]["id"])
}

/// When something is next done to an open question by time alone: that, or
/// its end.
pub fn next_change(ask: &Value, ended: bool) -> Option<u64> {
    let (d, c) = (&ask["data"], &ask["data"]["context"]);
    let end = lasts(&d["timeout"]).filter(|_| !ended);
    let ends = [end, c["timeout_ms"].as_u64()];
    let ends = ends
        .into_iter()
        .flatten()
        .filter_map(|ms| open_for(ask, ms));
    // One whose clock stands still at somebody's will waits for them alone.
    ends.chain(by_time(ask).into_iter().map(|(t, _)| t))
        .filter(|t| *t != u64::MAX)
        .min()
}

/// Who alone may answer it, whoever it is asked of: `access { answer:
/// [director] }`.
pub fn entitled(ask: &Value) -> Option<Vec<&str>> {
    let of = ask["context"]["rights"]["answer"].as_array()?;
    Some(of.iter().filter_map(Value::as_str).collect())
}

/// Whether somebody of this role may answer that open question, or begin
/// it: it is asked of the role, or it is of those that are entitled to, and
/// was handed on to this person.
pub fn may_decide(ask: &Value, me: &Person) -> Result<(), String> {
    let asked = ask["roles"].as_array().into_iter().flatten();
    let asked: Vec<&str> = asked.filter_map(Value::as_str).collect();
    let is_asked = asked.contains(&me.role);
    let Some(may) = entitled(ask) else {
        return match is_asked {
            true => Ok(()),
            false => Err(format!(
                "role `{}` may not decide this: it is for {}",
                me.role,
                asked.join(", ")
            )),
        };
    };
    if !may.contains(&me.role) {
        let more = match is_asked {
            true => " (one it is asked of may hand it on to them: `pass`)",
            false => "",
        };
        return Err(format!(
            "role `{}` may not answer this question: that is for {}{more}",
            me.role,
            rights_said(&may)
        ));
    }
    match is_asked || has_it(ask, me) {
        true => Ok(()),
        false => Err(format!(
            "this question is asked of {}: a {} answers it once it is handed on to them (`pass`)",
            asked.join(", "),
            me.role
        )),
    }
}

/// Whether this person has the question in hand.
fn has_it(ask: &Value, me: &Person) -> bool {
    let held = ask["claimed"]["who"].as_str().unwrap_or("");
    !held.is_empty() && one_name(held, me.who)
}

/// Whether this person may answer that open question, as far as people go:
/// it is for them, and nobody else has it in hand.
pub fn may_answer(ask: &Value, me: &Person) -> Result<(), String> {
    let held = &ask["claimed"];
    let backup = ask["backup"].as_str();
    // Handed on: the names it was put to say no more whose it is, but whom
    // a `not` leaves out stays left out.
    let passed = held["from"].is_string();
    let people = &ask["context"]["people"];
    let asked = is_helper(held, me);
    match passed || asked {
        true => is_for(&json!({"not": people["not"]}), me, backup)?,
        false => is_for(people, me, backup)?,
    }
    if held.is_object() && !asked && !one_name(held["who"].as_str().unwrap_or(""), me.who) {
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
    /// What a person does with an open question besides answering it
    /// (`HANDS`): `claim` it (nobody else answers it then), `begin` it,
    /// `pass` it to somebody, `release` it, for anyone it is for to take,
    /// `note` something on it, keep a `draft` of the answer with it, `share`
    /// it with somebody who helps, `suspend` it and `resume` it.
    pub fn record_hand(
        &mut self,
        id: &str,
        what: &str,
        me: &Person,
        with: &Doing,
    ) -> Result<(), String> {
        let pending = self.pending();
        let Some(ask) = pending.iter().find(|e| e["data"]["id"] == id) else {
            return Err(format!("nothing is waiting under `{id}`"));
        };
        let d = &ask["data"];
        let held = d["claimed"]["who"].as_str().unwrap_or("");
        let holds = !me.who.is_empty() && one_name(held, me.who);
        // `access { pass: [manager] }`: what is in somebody's hands is
        // handed on by these, whoever it is asked of, and by nobody else;
        // `pass: [holder, manager]`, by whoever has it too. The same of who
        // takes it from another (`release`) and stops its clock (`suspend`).
        let (own, rights) = (&d["context"]["pass"], &d["context"]["rights"]);
        let right = match what {
            "pass" => own,
            "release" if rights["release"].is_array() => &rights["release"],
            "release" => own,
            "suspend" | "resume" => &rights["suspend"],
            _ => &Value::Null,
        };
        let right = right.as_array().map(|r| {
            let of: Vec<&str> = r.iter().filter_map(Value::as_str).collect();
            of
        });
        let moves = right.as_ref().is_some_and(|r| r.contains(&me.role));
        if let (Some(p), "pass", false) = (&right, what, moves) {
            if !(p.contains(&HOLDER) && holds) {
                return Err(format!(
                    "role `{}` may not pass this question on: that is for {}",
                    me.role,
                    rights_said(p)
                ));
            }
        }
        let roles = d["roles"].as_array().into_iter().flatten();
        let roles: Vec<&str> = roles.filter_map(Value::as_str).collect();
        let writes = ["note", "draft"].contains(&what) && is_helper(&d["claimed"], me);
        // Handed on to them, who are asked nothing and may answer it.
        let entitled = entitled(d);
        let theirs = entitled.as_ref().is_some_and(|e| e.contains(&me.role)) && holds;
        if what == "begin" && entitled.is_some() {
            may_decide(d, me)?;
        }
        if !moves && !writes && !theirs && !roles.contains(&me.role) {
            return Err(format!(
                "role `{}` may not {what} this question: it is for {}",
                me.role,
                roles.join(", ")
            ));
        }
        if me.who.is_empty() {
            return Err(format!("say who you are (`who`): `{what}` is a person's"));
        }
        let at = HANDS.iter().position(|h| *h == what);
        let Some(kind) = at.map(|i| KINDS[i]) else {
            return Err(format!(
                "`{what}` is nothing one does with a question: {}",
                HANDS.join(", ")
            ));
        };
        let now = with.at.unwrap_or_else(crate::inbox::now_ms);
        let note = with.note.map(str::trim).filter(|n| !n.is_empty());
        let to = with.to.map(str::trim).filter(|t| !t.is_empty());
        let mut data = json!({"id": id, "n": d["n"], "by": me.role, "who": me.who, "at": now});
        if !moves && !["release", "note"].contains(&what) {
            may_answer(d, me)?;
        }
        if with.fresh {
            if !FRESH.contains(&what) {
                return Err(not_fresh(what));
            }
            data["fresh"] = json!(true);
        }
        match what {
            "claim" if one_name(held, me.who) => return Ok(()),
            "begin" if d["claimed"]["begun"].is_u64() && !with.fresh => return Ok(()),
            "pass" | "share" => {
                let to = to.ok_or_else(|| format!("`{what}` says to whom: `to`"))?;
                if what == "share" && held.is_empty() {
                    return Err(
                        "nobody has this question in hand: whoever asks for help takes it first (`claim`)"
                            .into(),
                    );
                }
                let mut able = roles.clone();
                able.extend(entitled.iter().flatten().filter(|r| !roles.contains(r)));
                let to = handed_to(with.file, &able, what, to)?;
                let not = json!({"not": d["context"]["people"]["not"]});
                is_for(&not, &Person::new(me.role, Some(&to)), None)?;
                if what == "pass" {
                    data["as"] = as_whom(with.file, &able, &to);
                }
                data["to"] = json!(to);
            }
            // The one person it was put to gives it back: to the role.
            "release"
                if the_one(d).is_some_and(|(_, who)| {
                    moves || one_name(who, me.who) && (held.is_empty() || holds)
                }) =>
            {
                data["open"] = json!(true);
            }
            "release" => {
                if held.is_empty() {
                    if !moves {
                        is_for(&d["context"]["people"], me, d["backup"].as_str())?;
                    }
                    return Err(
                        "nobody has this question in hand: there is nothing to give back".into(),
                    );
                }
                // By whoever it is for, too: one who is away must not keep
                // everybody waiting. The record says who did.
                if !moves {
                    let own = may_answer(d, me);
                    if let (Some(p), Err(_)) = (&right, &own) {
                        return Err(format!(
                            "{held} has this question in hand: {held} gives it back, or {}",
                            rights_said(p)
                        ));
                    }
                    is_for(&d["context"]["people"], me, d["backup"].as_str())
                        .or_else(|m| own.map_err(|_| m))?;
                }
            }
            "note" => {
                note.ok_or("`note` says something: `note`")?;
                // By a colleague too, whoever has it in hand: not by one whom
                // the question leaves out.
                let not = json!({"not": d["context"]["people"]["not"]});
                is_for(&not, me, d["backup"].as_str())?;
            }
            "draft" => {
                let value = with.value.filter(|v| !v.is_null());
                let value = value.ok_or("`draft` keeps what there is of the answer: `value`")?;
                // A name that is no field of it would be left out later on,
                // and nobody told.
                crate::journal::on_the_draft(d, d, Some(value))?;
                data["value"] = value.clone();
            }
            "suspend" if moves => {
                if d["suspended"].is_u64() && d["at_will"] == true {
                    return Ok(());
                }
                data["at_will"] = json!(true);
            }
            "suspend" if no_clock(d) && right.is_none() => {
                if d["suspended"].is_u64() {
                    return Ok(());
                }
            }
            "suspend" => {
                let Some(most) = d["context"]["suspend"].as_str() else {
                    return Err(match &right {
                        Some(r) => format!(
                            "role `{}` may not stop the clock of this question: that is for {}",
                            me.role,
                            rights_said(r)
                        ),
                        None => "this question does not let its time stand still: one that does says for how long at most, `suspend up to 5d`".into(),
                    });
                };
                if stands_still(d, now) {
                    return Ok(());
                }
                if d["suspended"].is_u64() || d["still"].as_u64() >= lasts(&json!(most)) {
                    return Err(format!(
                        "the time of this question has stood still for {most}, which is as long as it may"
                    ));
                }
            }
            "resume" if d["suspended"].is_u64() && d["at_will"] == true && !moves => {
                return Err(format!(
                    "its time stands still by the word of {}: that is for {} to lift",
                    d["stopped_by"].as_str().unwrap_or("another"),
                    right.map_or_else(|| "them".into(), |r| rights_said(&r))
                ))
            }
            "resume" if !d["suspended"].is_u64() => {
                return Err(
                    "the time of this question does not stand still: nothing to resume".into(),
                )
            }
            _ => {}
        }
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
/// asked of the role, for them, and not in another's hands. `seen` says what
/// the run's workflow says of the rest (`access { offered: … taken: … }`),
/// by whether somebody has it in hand: that this person sees it, that they
/// do not, or nothing, and then it is shown where nobody in particular looks.
/// `is`: whether a name alone is one of this role's people.
pub fn asked(
    journal: &str,
    whose: &Whose,
    is: &dyn Fn(&str) -> bool,
    seen: &dyn Fn(&str, &Value, bool) -> Option<bool>,
) -> Vec<Value> {
    let Ok(j) = Journal::existing(journal) else {
        return vec![];
    };
    let now = crate::inbox::now_ms();
    let ended = |q: &Value| j.of_kind("ask.timeout").any(|e| ended(e, q));
    let mut out = vec![];
    for q in j.pending() {
        let d = &q["data"];
        let roles: Vec<&str> = d["roles"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let taken = d["claimed"].is_object();
        let rights = &d["context"]["rights"];
        let seen = seen(j.workflow_name().unwrap_or(""), rights, taken);
        // Asked for help, whatever their role.
        let me = Person::new(whose.role.unwrap_or(""), whose.who);
        let able = entitled(d);
        let given = able.as_ref().is_some_and(|e| e.contains(&me.role)) && has_it(d, &me);
        let other_role = whose.role.is_some_and(|r| !roles.contains(&r)) && !given;
        let helps = is_helper(&d["claimed"], &me);
        if other_role && !helps && seen != Some(true) {
            continue;
        }
        // A name alone is looked for as each role that is asked.
        let as_roles = match whose.role {
            Some(r) => vec![r],
            None => roles.iter().copied().filter(|r| is(r)).collect(),
        };
        // Put to a second role because nobody answered in time: they see it
        // in whoever's hands it is, and may give it back to all.
        let backup = d["backup"].as_str();
        let theirs = |r: &str| {
            let me = Person::new(r, whose.who);
            let second = backup == Some(r) && is_for(&d["context"]["people"], &me, backup).is_ok();
            second || may_answer(d, &me).is_ok()
        };
        let nobody = whose.who.is_none() && whose.role.is_none();
        let mine = !other_role
            && match whose.who {
                Some(_) => as_roles.iter().any(|r| theirs(r)),
                None => !nobody || seen != Some(false),
            };
        if !mine && !helps && seen != Some(true) {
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
            "ask": d["id"], "n": d["n"], "yours": mine, "helps": helps,
            "early": context["early"] == true, "step": q["path"], "message": d["message"],
            "roles": roles, "answered_by": able, "choices": d["choices"], "show": looked_at(context),
            "starts_as": starts_as(context),
            "wants": context["wants"], "declines": context["declines"], "optional": context["optional"],
            "must": context["must"], "for": people["only"], "not": not,
            "claimed": d["claimed"], "notes": d["notes"], "draft": d["draft"],
            "since": q["ts"].as_u64().map(crate::keep::show),
            "timeout": d["timeout"], "workflow": j.workflow_name(),
            "priority": context["priority"].as_str().unwrap_or("normal"),
            "due": context["due"].as_u64().map(crate::keep::show),
            "overdue": context["due"].as_u64().is_some_and(|t| t < now),
            // Since when its time stands still.
            "suspended": d["suspended"].as_u64().filter(|_| stands_still(d, now)).map(crate::keep::show),
            "next_change": next_change(&q, ended(&q)).map(crate::keep::show),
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
    let away = crate::away::all(board, crate::inbox::now_ms());
    for q in file.queues.iter().filter(|q| !q.people.is_empty()) {
        let looks = whose.role.is_some_and(|r| q.seen.iter().any(|p| p == r));
        let works = whose.role.is_none_or(|r| q.people.iter().any(|p| p == r));
        // What they may only see where they are asked to help.
        let apart = !looks && (!works || whose.role.is_none() && !q.seen.is_empty());
        let me = Person::new(whose.role.unwrap_or(""), whose.who);
        let items = crate::keep_admin::items(file, board, &q.name, None)?;
        for mut i in items.as_array().cloned().unwrap_or_default() {
            let holder = i["in_hand"]["who"].as_str().unwrap_or("");
            let assigned = whose_now(&away, i["assignee"].as_str().unwrap_or(""));
            let assigned = assigned.as_str();
            let theirs = match (i["state"].as_str().unwrap_or(""), whose.who) {
                ("done" | "blocked", _) => false,
                ("taken", None) => true,
                ("taken", Some(w)) => one_name(holder, w) || is_helper(&i["in_hand"], &me),
                (_, None) => true,
                (_, Some(me)) => {
                    let of_role = whose.role.is_some_and(|r| one_name(r, assigned));
                    assigned.is_empty() || of_role || one_name(assigned, me)
                }
            };
            let open = !["done", "blocked"].contains(&i["state"].as_str().unwrap_or(""));
            let helps = i["state"] == "taken" && is_helper(&i["in_hand"], &me);
            if !apart && (works && theirs || looks && open) || helps {
                i["yours"] = json!(works && theirs);
                i["helps"] = json!(helps);
                i["queue"] = json!(q.name);
                out.push(i);
            }
        }
    }
    Ok(out)
}

/// Whom an item is for that is assigned to this one: to whoever stands in
/// for them while they are away, and to anyone where nobody does.
fn whose_now(away: &[crate::away::Mark], assigned: &str) -> String {
    match crate::away::mark_of(away, assigned) {
        None => assigned.to_string(),
        Some(_) => crate::away::cover_of(away, assigned).unwrap_or_default(),
    }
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
    /// The role that `to` has it as, or empty where nobody can tell.
    pub to_role: String,
    pub note: String,
    /// Closed as done, and not as blocked.
    pub done: bool,
    /// `{"evidence": ...}`, what it is closed with.
    pub work: Value,
    /// `at most 3 taken`.
    pub wip: Option<usize>,
    /// `draft`: what there is of the work.
    pub draft: Value,
    /// Whether the program asks how much each person has done.
    pub counted: bool,
    /// Their role is none that the queue is for: they may have been asked
    /// for help.
    pub outside: bool,
    /// Handed on, given back or begun with no draft of whoever had it.
    pub fresh: bool,
    /// The queue says `begin at once`: whoever has it is at it.
    pub at_once: bool,
    /// `release after 2h`: for how long they have it, and whether their
    /// draft goes with it.
    pub lapse: Option<(u64, bool)>,
    /// The run that does it: the program itself, and no person.
    pub run: String,
    /// It is passed to a role, and to nobody in particular.
    pub whole: bool,
}

/// How long somebody may have an item of that queue in hand.
pub fn lapse(q: &crate::ast::QueueDecl) -> Option<(u64, bool)> {
    let l = q.release.as_ref()?;
    let ms = u64::try_from(crate::expr::duration_ms(&l.after)?).ok()?;
    Some((ms, l.fresh))
}

pub const ON_ITEM: [&str; 10] = [
    "take", "begin", "pass", "release", "close", "note", "draft", "share", "suspend", "resume",
];

/// Whose an item is from now on.
fn in_hands(p: &OnItem, who: &str, now: u64) -> Value {
    let mut out = json!({"by": p.role, "who": who, "at": now});
    if p.at_once {
        out["begun"] = json!(now);
    }
    if let Some((ms, fresh)) = p.lapse {
        out["lasts"] = json!(ms);
        if fresh {
            out["fresh"] = json!(true);
        }
    }
    out
}

/// An item given back, by a person, by time or by the program: nobody's, and
/// to be done by whoever it is for.
pub(crate) fn let_go(it: &mut Value, who: &str, now: u64) -> &'static str {
    let holder = it["taken_by"].as_str().unwrap_or("").to_string();
    if one_name(it["assignee"].as_str().unwrap_or(""), &holder) {
        it["assignee"] = json!("");
    }
    crate::keep::taken_away(it, who, now);
    crate::keep::forgiven(it);
    crate::keep::given_back(it, now)
}

/// The program itself moves an item that somebody has, or that is theirs to
/// take: `release`, `pass`, `restart`. `moved`: whether there was anything
/// to move.
fn by_program(
    it: &mut Value,
    p: &OnItem,
    away: &[crate::away::Mark],
    full: Option<String>,
    now: u64,
) -> Result<Value, String> {
    use crate::keep::{closed, forgiven, history, log};
    let state = |it: &Value| it["state"].as_str().unwrap_or("").to_string();
    let answer =
        |it: &Value, moved: bool| Ok(json!({"id": p.id, "state": state(it), "moved": moved}));
    if closed(it) {
        return answer(it, false);
    }
    let taken = it["state"] == "taken";
    if taken && !it["person"].is_object() {
        return Err(format!(
            "item `{}` of `{}` is at work in a run ({}), and in nobody's hands: a run lets go of what it took with `defer` or `add`, or closes it",
            p.id,
            p.queue,
            it["taken_by"].as_str().unwrap_or("")
        ));
    }
    let holder = match taken {
        true => it["taken_by"].as_str().unwrap_or("").to_string(),
        false => String::new(),
    };
    let assigned = it["assignee"].as_str().unwrap_or("").to_string();
    let had_draft = !it["draft"].is_null();
    // Whoever stands in for one who is away, or anyone.
    let to = match p.whole {
        true => p.to.clone(),
        false => whose_now(away, &p.to),
    };
    match p.what.as_str() {
        "restart" => {
            if !taken && !had_draft {
                return answer(it, false);
            }
            it["draft"] = Value::Null;
            if taken {
                let with = it["person"]["with"].clone();
                it["person"] = in_hands(p, &holder, now);
                if with.is_array() {
                    it["person"]["with"] = with;
                }
            }
            history(it, now, &p.run, "begun again", &p.note);
        }
        "pass" if !p.whole && !to.is_empty() => {
            if one_name(&holder, &to) && taken {
                return answer(it, false);
            }
            let laid = it["person"]["suspended"].is_u64();
            if let (Some(full), true) = (full, !taken || laid) {
                return Err(full);
            }
            if p.fresh {
                it["draft"] = Value::Null;
            }
            if !taken {
                crate::keep::taken_early(it);
            }
            forgiven(it);
            it["assignee"] = json!(to);
            it["state"] = json!("taken");
            it["taken_by"] = json!(to);
            it["by"] = json!(to);
            it["until"] = Value::Null;
            it["person"] = in_hands(p, &to, now);
            it["person"]["from"] = json!(PROGRAM);
            let line = match p.note.is_empty() {
                true => format!("to {to}"),
                false => format!("to {to}: {}", p.note),
            };
            history(it, now, &p.run, "passed on", &line);
            if it["handoff"].is_object() && it["handoff"]["accepted_at"].is_null() {
                it["handoff"]["accepted_at"] = json!(now);
                history(it, now, &p.run, "accepted", &to);
            }
        }
        // Given back; and to a role, for any of them to take.
        _ => {
            let there = taken || !assigned.is_empty() && !one_name(&assigned, &to);
            if !there && !(p.fresh && had_draft) && !(p.whole && assigned != to) {
                return answer(it, false);
            }
            if p.fresh {
                it["draft"] = Value::Null;
            }
            if taken {
                let_go(it, &p.run, now);
            }
            it["assignee"] = json!(to);
            let event = match to.is_empty() {
                true => "released",
                false => "passed on",
            };
            let line = match to.is_empty() {
                true => p.note.clone(),
                false if p.note.is_empty() => format!("to {to}"),
                false => format!("to {to}: {}", p.note),
            };
            log(it, now, &p.run, event, &line);
        }
    }
    it["updated"] = json!(now);
    answer(it, true)
}

/// What the program does with a question that is open: the event it is
/// recorded as, or none where there is nothing to move. `to`: the role it
/// goes to, or empty, and the names.
pub fn moved_by(
    file: &File,
    ask: &Value,
    m: &crate::ast::Moves,
    to: Option<&(String, Vec<String>)>,
    now: u64,
) -> Result<Option<(&'static str, Value)>, String> {
    use crate::ast::Moving;
    let d = &ask["data"];
    let held = d["claimed"]["who"].as_str().unwrap_or("");
    let mut data =
        json!({"id": d["id"], "n": d["n"], "by": "", "who": "", "at": now, "step": true});
    if m.fresh || m.how == Moving::Restart {
        data["fresh"] = json!(true);
    }
    let roles = d["roles"].as_array().into_iter().flatten();
    let mut roles: Vec<&str> = roles.filter_map(Value::as_str).collect();
    let drafted = d["draft"].is_object();
    match (m.how, to) {
        (Moving::Restart, _) if !held.is_empty() => {
            data["by"] = d["claimed"]["by"].clone();
            data["who"] = json!(held);
            data["again"] = json!(true);
            Ok(Some(("ask.begun", data)))
        }
        (Moving::Pass, Some((role, only))) if !role.is_empty() => {
            crate::staff::somebody(file, &[role], &json!({ "only": only }))?;
            data["to"] = json!(role);
            data["only"] = json!(only);
            data["from"] = d["roles"].clone();
            if !held.is_empty() {
                data["held"] = json!(held);
            }
            Ok(Some(("ask.moved", data)))
        }
        (Moving::Pass, Some((_, who))) => {
            roles.extend(entitled(d).unwrap_or_default());
            let to = handed_to(Some(file), &roles, "pass", who.first().map_or("", |w| w))?;
            if one_name(held, &to) {
                return Ok(None);
            }
            let roles: Vec<String> = roles.iter().map(|r| r.to_string()).collect();
            let role = crate::staff::role_of(file, &roles, &to);
            let not = json!({"not": d["context"]["people"]["not"]});
            is_for(&not, &Person::new(&role, Some(&to)), None)?;
            data["by"] = json!(role);
            data["who"] = json!(held);
            data["to"] = json!(to);
            Ok(Some(("ask.passed", data)))
        }
        (how, _) => {
            let one = how == Moving::Release && the_one(d).is_some();
            if held.is_empty() && !one && !(drafted && data["fresh"] == true) {
                return Ok(None);
            }
            if one {
                data["open"] = json!(true);
            }
            if !held.is_empty() {
                data["from"] = json!(held);
            }
            Ok(Some(("ask.released", data)))
        }
    }
}

/// `Op::Person`, carried out on the board.
pub(crate) fn on_item(
    m: &mut serde_json::Map<String, Value>,
    p: &OnItem,
    now: u64,
) -> Result<Value, String> {
    use crate::keep::{closed, forgiven, history, items, log, now_closed, set_work, taken_early};
    let (queue, id, who) = (p.queue.as_str(), p.id.as_str(), p.who.as_str());
    let away = crate::away::on_board(m, now);
    let all = items(m, queue);
    let held = all.values().filter(|i| crate::keep::at_work(i)).count();
    let full = p.wip.filter(|w| held >= *w).map(|_| {
        format!(
            "`{queue}` has {held} items in hand, as many as it says (`at most {held} taken`): one is closed, given back or laid aside (`suspend`) first"
        )
    });
    let Some(it) = all.get_mut(id) else {
        return match p.run.is_empty() {
            true => Err(format!("`{queue}` has no item `{id}`")),
            false => Ok(json!({"id": id, "state": "none", "moved": false})),
        };
    };
    if !p.run.is_empty() {
        return by_program(it, p, &away, full, now);
    }
    let taken = it["state"] == "taken";
    let holder = it["taken_by"].as_str().unwrap_or("").to_string();
    let by_a_run = taken && !it["person"].is_object();
    let helps = is_helper(&it["person"], &Person::new(&p.role, Some(who)));
    if p.outside && !(taken && helps) {
        return Err(format!(
            "role `{}` may not {} item `{id}` of `{queue}`: it is for others, and none of them asked for help with it (`share`)",
            p.role, p.what
        ));
    }
    let mine = taken && !by_a_run && (one_name(&holder, who) || helps && p.what != "pass");
    // What another has in hand is not worked on, passed on or closed under
    // them: it is given back first, and the record says by whom.
    if taken && !mine && !["release", "note"].contains(&p.what.as_str()) {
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
    if p.fresh {
        if !FRESH.contains(&p.what.as_str()) {
            return Err(not_fresh(&p.what));
        }
        it["draft"] = Value::Null;
    }
    // Being at it is having it in hand, and so is keeping a draft of it.
    let takes = !taken && ["begin", "draft"].contains(&p.what.as_str());
    match p.what.as_str() {
        "share" if !taken => {
            return Err(format!(
                "item `{id}` of `{queue}` is in nobody's hands: whoever asks for help takes it first (`take`)"
            ))
        }
        "share" => {
            let to = p.to.trim();
            if !is_helper(&it["person"], &Person::new(to, Some(to))) && !one_name(&holder, to) {
                match it["person"]["with"].as_array_mut() {
                    Some(with) => with.push(json!(to)),
                    None => it["person"]["with"] = json!([to]),
                }
                history(it, now, who, "shared", &format!("with {to}"));
                it["updated"] = json!(now);
            }
            return Ok(json!({"id": id, "state": "taken", "by": holder}));
        }
        "suspend" | "resume" if !taken => {
            return Err(format!(
                "item `{id}` of `{queue}` is in nobody's hands: nobody is at it"
            ))
        }
        // Laid aside while they wait for something: still theirs, and no
        // more one of those the queue counts as in hand.
        "suspend" | "resume" => {
            let since = it["person"]["suspended"].as_u64();
            match (p.what == "suspend", since) {
                (true, Some(_)) => {}
                (true, None) => {
                    it["person"]["suspended"] = json!(now);
                    history(it, now, who, "suspended", &p.note);
                }
                (false, None) => {
                    return Err(format!(
                        "item `{id}` of `{queue}` is not laid aside: nothing to resume"
                    ))
                }
                (false, Some(since)) => {
                    if let Some(full) = full {
                        return Err(full);
                    }
                    let still = it["person"]["still"].as_u64().unwrap_or(0);
                    it["person"]["still"] = json!(still + now.saturating_sub(since));
                    it["person"]["suspended"] = Value::Null;
                    history(it, now, who, "resumed", &p.note);
                }
            }
            it["updated"] = json!(now);
            return Ok(json!({"id": id, "state": "taken", "by": holder}));
        }
        "begin" | "draft" if !takes => {
            match p.what == "begin" {
                true if it["person"]["begun"].is_u64() && !p.fresh => {}
                true => {
                    it["person"]["begun"] = json!(now);
                    history(it, now, who, "begun", &p.note);
                }
                false => it["draft"] = json!({"who": who, "at": now, "value": p.draft}),
            }
            it["updated"] = json!(now);
            return Ok(json!({"id": id, "state": "taken", "by": holder}));
        }
        _ => {}
    }
    match p.what.as_str() {
        "take" | "pass" | "begin" | "draft" => {
            if crate::keep::expired(it, now) {
                return Err(format!(
                    "item `{id}` of `{queue}` was for nobody after {}: it has expired",
                    it["expires"]
                        .as_u64()
                        .map(crate::keep::stamp)
                        .unwrap_or_default()
                ));
            }
            let to = match p.what == "pass" {
                true => p.to.trim(),
                false => who,
            };
            let assigned = it["assignee"].as_str().unwrap_or("").to_string();
            if p.what != "pass" {
                if mine {
                    return Ok(json!({"id": id, "state": "taken", "by": who}));
                }
                // Whoever stands in for one who is away does it, or anyone.
                let assigned = whose_now(&away, &assigned);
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
            // One laid aside is not counted, and is in hand again.
            let laid = it["person"]["suspended"].is_u64();
            if let (Some(full), true) = (full, !taken || laid) {
                return Err(full);
            }
            taken_early(it);
            forgiven(it);
            it["state"] = json!("taken");
            it["taken_by"] = json!(to);
            it["by"] = json!(to);
            it["until"] = Value::Null;
            it["person"] = in_hands(p, to, now);
            if to != who {
                it["person"]["from"] = json!(who);
                it["person"]["by"] = match p.to_role.as_str() {
                    "" => Value::Null,
                    role => json!(role),
                };
            }
            if p.what == "begin" {
                it["person"]["begun"] = json!(now);
            }
            if p.what == "draft" {
                it["draft"] = json!({"who": who, "at": now, "value": p.draft});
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
            let state = let_go(it, who, now);
            log(it, now, who, "released", &p.note);
            Ok(json!({"id": id, "state": state}))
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
            // The time it was laid aside is no time spent on it.
            let still = it["person"]["still"].as_u64().unwrap_or(0);
            let laid = it["person"]["suspended"].as_u64();
            let still = still + laid.map_or(0, |s| now.saturating_sub(s));
            let since = it["person"]["at"].as_u64().unwrap_or(now) + still;
            now_closed(it, queue, now);
            if p.counted {
                crate::staff::ended(m, who, queue, (since, now), p.done);
            }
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
