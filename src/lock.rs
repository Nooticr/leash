//! `lock account(id: Text)` and `hold account(id) { ... }`: what one run does
//! at a time, whichever process it is played in.
//!
//! The locks are held on the board (`keep.rs`), beside the notes and the
//! carried work, each change one transaction:
//!
//! ```text
//! "locks": { "held":    { slot: [{id, run, by, shared, at, until?}] },
//!            "waiting": [ {id, run, by, on: [[slot, shared, most, among?]], since, next} ],
//!            "chosen":  { slot: n } }
//! ```
//!
//! A slot is a lock with its key, as a program writes it: `account("A-17")`.
//! A holder is a step of a run (`id`): asked again, by a step played again
//! after a crash, it is told that it holds what it holds. It lets go as its
//! block ends, whichever way; and a run that is over lets go of the rest.
//!
//! **Nobody waits for ever for each other.** What one step takes, it takes in
//! one transaction, all or nothing; and a `hold` inside another takes only
//! locks declared after those around it (`check`). So whoever holds a lock
//! waits only for later ones, and there is no ring.
//!
//! **First come, first served.** Who finds a lock taken leaves its name in
//! `waiting`, and who comes after does not go before it: a reader does not
//! pass a writer that waits. A name counts while its owner comes back to look
//! (`next`), so that a run that died while waiting holds nobody back. It
//! counts for a lock only if nothing else keeps its owner from going on:
//! otherwise it would hold a free lock back for one it does not have, and
//! make the ring that the order of the locks rules out.
//!
//! **One of several.** `hold desk(one of team) -> who { ... }` asks for any of
//! a few slots (`among`). It is given the one that the fewest hold, of those
//! with room; of two alike, the one it was given to longest ago (`chosen`).
//! In line it stands for each of them, and takes the place of one.
//!
//! **A lock of the workspace** is a `public lock`, which the members that
//! `use` it hold too: it is held where they all look (`meet.rs`), under the
//! name of the member that declares it. Every program takes those first, in
//! one order for the whole workspace (`LockOf`), and then its own.

use crate::ast::{File, Hold, HoldOn, LockDecl, Step, Type, Workflow};
use crate::rows::{number, Row, Rows};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// How long a `hold` waits when it does not say (`within 10m`).
pub const PATIENCE: &str = "1h";
/// For how long the name of a waiter counts after it last came to look, and
/// that of one whose run is parked, which the server looks at less often.
pub const LOOKING: u64 = 10_000;
pub const PARKED: u64 = 60_000;
/// A name nobody came back to for this long is taken away.
const GONE: u64 = 3_600_000;

/// One lock a step asks for: the slot, whether it is shared, and how many
/// may hold it at once (one, or as many as share it, when it does not say).
#[derive(Debug, Clone, PartialEq)]
pub struct Want {
    pub slot: String,
    /// Any one of these will do, and `slot` is the first of them.
    pub among: Vec<String>,
    pub shared: bool,
    pub most: Option<i64>,
    /// Held where the members of the workspace meet, and not on the board.
    pub workspace: bool,
}

impl Want {
    /// The slots it may come to hold.
    pub fn slots(&self) -> impl Iterator<Item = &str> {
        let one = std::iter::once(&self.slot).filter(|_| self.among.is_empty());
        one.chain(&self.among).map(String::as_str)
    }
}

/// How many slots `chosen` remembers: what the lists of a program name.
const CHOSEN: usize = 5000;

/// A lock with its key, as a program writes it: `deploy`, `account("A-17")`.
pub fn slot(lock: &str, key: &[Value]) -> String {
    if key.is_empty() {
        return lock.to_string();
    }
    let key: Vec<String> = key.iter().map(Value::to_string).collect();
    format!("{lock}({})", key.join(", "))
}

/// What is asked of the locks on a board: one transaction each.
#[derive(Debug, Clone)]
pub enum Lop {
    /// A step asks for all of `on`, or nothing: see `take`.
    Take {
        id: String,
        run: String,
        by: String,
        on: Vec<Want>,
        next: Option<u64>,
        /// The journal does not say yet that it holds them: had already,
        /// they are held from now (see `Done`).
        fresh: bool,
    },
    /// The step `id` lets go of what it holds, and gives up its place:
    /// `{released, next}`, the second the steps whose turn it is now.
    Go { id: String },
    /// The same, said later by another than the step, which was done at
    /// `at`: what the step has taken again since then is left to it.
    Done { id: String, at: u64 },
    /// Which of these waiting steps would have theirs now: see `ready`.
    Ready { ids: Vec<String>, next: u64 },
    /// Who holds and waits for what.
    All,
    /// The holds of the runs whose name begins so, as `[{id, run}]`.
    Held { of: String },
    /// A run is over: whatever its steps still held or waited for.
    Over { run: String },
    /// A person lets go of a slot whose run died.
    Free { slot: String },
    /// Held by another run before a test begins.
    Given {
        slot: String,
        shared: bool,
        until: Option<u64>,
    },
}

impl Lop {
    pub fn changes(&self) -> bool {
        !matches!(self, Lop::All | Lop::Held { .. })
    }
}

pub fn run(m: &mut Map<String, Value>, op: &Lop, now: u64) -> Value {
    match op {
        Lop::Take {
            id,
            run,
            by,
            on,
            next,
            fresh,
        } => {
            let got = take(m, id, run, by, on, *next, now);
            if *fresh && got["again"] == true {
                held_from(m, id, now);
            }
            got
        }
        Lop::Done { id, at } => json!({"released": drop_all(m, |h| {
            let since = h["at"].as_u64().or(h["since"].as_u64()).unwrap_or(0);
            h["id"] == id.as_str() && since < *at
        })}),
        Lop::Go { id } => go(m, id, now),
        Lop::Ready { ids, next } => ready(m, ids, *next, now),
        Lop::All => all(m, now),
        Lop::Held { of } => held_by(m, of),
        Lop::Over { run } => json!({"released": run_over(m, run)}),
        Lop::Free { slot } => freed(m, slot),
        Lop::Given {
            slot,
            shared,
            until,
        } => given(m, slot, *shared, *until, now),
    }
}

/// What an operation answers and changes, where a look at the locks tells:
/// what a run asks and says, all but the rarest. `run` says the same from a
/// copy of the locks, which costs as much as all those that wait; thousands
/// may, and each of them asks for its own.
pub fn glance(kept: &Value, rows: &Rows, op: &Lop, now: u64) -> Option<crate::board::Glance> {
    let locks = &kept["locks"];
    match op {
        Lop::Held { of } => Some((held_by(kept.as_object()?, of), None)),
        Lop::Take { .. } => asked(locks, rows, op, now),
        Lop::Go { id } => left(locks, rows, id, now),
        Lop::Ready { ids, next } => looked(locks, rows, ids, *next, now),
        _ => None,
    }
}

/// `take`, from a look: one that holds nothing yet.
fn asked(locks: &Value, rows: &Rows, op: &Lop, now: u64) -> Option<crate::board::Glance> {
    let Lop::Take {
        id,
        run,
        by,
        on,
        next,
        ..
    } = op
    else {
        return None;
    };
    let waiting = locks["waiting"].as_array()?;
    if !locks["held"].is_object() || !rows.slots_of(id).is_empty() {
        return None;
    }
    // One walk of the line: its own place, and those before it that wait for
    // one of the same slots.
    let several = on.iter().any(|w| !w.among.is_empty());
    let its = rows.place(waiting, id);
    let mine = its.map(|i| &waiting[i]);
    let slots: Vec<u64> = on.iter().map(|w| number(&w.slot)).collect();
    let (mut any, mut before) = (several, vec![]);
    for (i, row) in rows.waiting().iter().enumerate() {
        if row.next + GONE <= now {
            return None;
        }
        if row.next > now && its.is_none_or(|its| i < its) {
            any |= row.several;
            if row.slots().any(|s| slots.contains(&s)) {
                before.push(&waiting[i]);
            }
        }
    }
    let got = match any {
        true => in_the_way(locks, id, on, now),
        false => before_it(locks, &before, on, now),
    };
    let found = match got {
        Err(found) => found,
        // Which of several was given out when is written too: the long way.
        Ok(_) if several => return None,
        Ok(slots) => {
            let mut set: Vec<Value> = vec![];
            for (w, slot) in on.iter().zip(&slots) {
                if set.iter().any(|s| s[0][2] == slot.as_str()) {
                    return None;
                }
                let have = holders(&locks["held"], slot, now);
                let new = json!({"id": id, "run": run, "by": by, "shared": w.shared, "at": now});
                let have: Vec<&Value> = have.into_iter().chain([&new]).collect();
                set.push(json!([["locks", "held", slot], have]));
            }
            let mut change = json!({"set": set});
            if mine.is_some() {
                change["line"] = crate::parts::in_the_line(&[id], &[]);
            }
            return Some((json!({"held": true}), Some(change)));
        }
    };
    let change = next.and_then(|next| {
        let mut one = match mine {
            Some(t) if stays(t, next, now) => return None,
            Some(t) => t.clone(),
            None => in_line(id, run, by, on, next, now),
        };
        one["next"] = json!(next);
        Some(json!({"line": crate::parts::in_the_line(&[], &[one])}))
    });
    Some((json!({"held": false, "by": found}), change))
}

/// `go`, from a look.
fn left(locks: &Value, rows: &Rows, id: &str, now: u64) -> Option<crate::board::Glance> {
    let (held, waiting) = (locks["held"].as_object()?, locks["waiting"].as_array()?);
    let place = rows.place(waiting, id);
    let its = |h: &Value| h["id"] == id;
    let (mut set, mut cut, mut released) = (vec![], vec![], 0);
    // Who holds each of the slots it had, from now.
    let mut after: HashMap<&str, Value> = HashMap::new();
    let had = rows
        .slots_of(id)
        .iter()
        .filter_map(|s| held.get_key_value(s));
    for (slot, l) in had.filter(|(_, l)| list(l).iter().any(its)) {
        let others: Vec<&Value> = list(l).iter().filter(|h| !its(h)).collect();
        released += list(l).len() - others.len();
        let path = json!(["locks", "held", slot]);
        match others.is_empty() {
            true => cut.push(path),
            false => set.push(json!([path, others])),
        }
        after.insert(slot, json!(others));
    }
    let mut next: Vec<&Value> = vec![];
    if !after.is_empty() {
        let had = |t: &Value| {
            let mut on = list(&t["on"]).iter().flat_map(slots_of);
            on.any(|s| after.contains_key(s))
        };
        let of = |i, row: &Row| {
            let its = |s| after.keys().any(|slot| number(slot) == s);
            Some(i) != place && row.slots().any(its)
        };
        let (near, mut slots) = near(rows, waiting, place, of);
        slots.extend(after.keys());
        let mut there = Map::new();
        for slot in slots {
            let have = after.get(slot).or(held.get(slot));
            there.insert(slot.to_string(), have.cloned().unwrap_or(Value::Null));
        }
        let several = |t: &&Value| list(&t["on"]).iter().any(|o| o[3].is_array());
        let chosen = near.iter().any(several).then(|| locks["chosen"].clone());
        let locks = json!({"held": there, "chosen": chosen});
        let turns = turns(&locks, near.iter().copied(), now);
        let now_its = near.iter().zip(turns).filter(|(t, turn)| *turn && had(t));
        next = now_its.map(|(t, _)| &t["id"]).collect();
    }
    let mut change = Map::new();
    if place.is_some() {
        change.insert("line".into(), crate::parts::in_the_line(&[id], &[]));
    }
    for (name, all) in [("set", set), ("cut", cut)] {
        if !all.is_empty() {
            change.insert(name.into(), Value::Array(all));
        }
    }
    let change = (!change.is_empty()).then_some(Value::Object(change));
    Some((json!({"released": released, "next": next}), change))
}

/// Of those that wait, but for the one at `but`, the ones that turn on these:
/// they wait for a slot that one of these waits for, or one that waits for
/// such a slot, and so on. With all the slots they wait for.
fn near<'v>(
    rows: &Rows,
    waiting: &'v [Value],
    but: Option<usize>,
    these: impl Fn(usize, &Row) -> bool,
) -> (Vec<&'v Value>, HashSet<&'v str>) {
    let rows = rows.waiting().iter().enumerate();
    let of = |i, row| (these(i, row), row);
    let mut its: Vec<(bool, &Row)> = rows.map(|(i, row)| of(i, row)).collect();
    // A long chain of them is not followed link by link: it is all the line.
    for round in 0.. {
        let mut slots: Vec<u64> = vec![];
        for s in its
            .iter()
            .filter(|(its, _)| *its)
            .flat_map(|(_, r)| r.slots())
        {
            // Mostly the same as the one before.
            if slots.last() != Some(&s) {
                slots.push(s);
            }
        }
        slots.sort_unstable();
        slots.dedup();
        let mut more = false;
        for (i, (its, row)) in its.iter_mut().enumerate() {
            let has = |s: u64| match slots.len() {
                0..=8 => slots.contains(&s),
                _ => slots.binary_search(&s).is_ok(),
            };
            if !*its && Some(i) != but && (round == 4 || row.slots().any(has)) {
                (*its, more) = (true, true);
            }
        }
        if !more || round == 4 {
            break;
        }
    }
    let near = its.iter().zip(waiting).filter(|((its, _), _)| *its);
    let near: Vec<&Value> = near.map(|(_, t)| t).collect();
    let on = |t: &&'v Value| list(&t["on"]).iter().flat_map(slots_of);
    let slots = near.iter().flat_map(on).collect();
    (near, slots)
}

/// `ready`, from a look.
fn looked(
    locks: &Value,
    rows: &Rows,
    ids: &[String],
    next: u64,
    now: u64,
) -> Option<crate::board::Glance> {
    let waiting = locks["waiting"].as_array()?;
    if !locks["held"].is_object() {
        return None;
    }
    let asked: HashSet<&str> = ids.iter().map(String::as_str).collect();
    let numbers: HashSet<u64> = asked.iter().map(|id| number(id)).collect();
    let mut stay: HashSet<&str> = HashSet::new();
    let mut put = vec![];
    let (near, _) = near(rows, waiting, None, |_, row| numbers.contains(&row.id));
    let turns = turns(locks, near.iter().copied(), now);
    for (t, turn) in near.iter().zip(turns) {
        let id = t["id"].as_str().unwrap_or("");
        if !asked.contains(id) {
            continue;
        }
        if !turn {
            stay.insert(id);
        }
        if !stays(t, next, now) {
            let mut one = (*t).clone();
            one["next"] = json!(next);
            put.push(one);
        }
    }
    let go = ids.iter().filter(|id| !stay.contains(id.as_str()));
    let change = (!put.is_empty()).then(|| json!({"line": crate::parts::in_the_line(&[], &put)}));
    Some((json!(go.collect::<Vec<_>>()), change))
}

/// A step that waits, as the board holds it.
fn in_line(id: &str, run: &str, by: &str, on: &[Want], next: u64, now: u64) -> Value {
    let on: Vec<Value> = on
        .iter()
        .map(|w| match w.among.is_empty() {
            true => json!([w.slot, w.shared, w.most]),
            false => json!([w.slot, w.shared, w.most, w.among]),
        })
        .collect();
    json!({"id": id, "run": run, "by": by, "on": on, "since": now, "next": next})
}

fn part<'a>(m: &'a mut Map<String, Value>, name: &str) -> &'a mut Value {
    let locks = m
        .entry("locks")
        .or_insert_with(|| json!({"held": {}, "waiting": []}));
    &mut locks[name]
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}

/// The slots one line of a waiting step's `on` stands for.
pub fn slots_of(o: &Value) -> impl Iterator<Item = &str> {
    let one = o[0].as_str().filter(|_| !o[3].is_array());
    one.into_iter()
        .chain(list(&o[3]).iter().filter_map(Value::as_str))
}

/// The slot of `w` that the step `id` holds.
fn held_of<'w>(held: &Value, w: &'w Want, id: &str) -> Option<&'w str> {
    w.slots()
        .find(|slot| list(&held[*slot]).iter().any(|h| h["id"] == id))
}

/// Of each slot, how many stand before the one looked at, and how many of
/// them would not share it.
type Ahead<'v> = HashMap<&'v str, (usize, usize)>;

/// Of several slots, the one a step that will take any of them is given: of
/// those with room, those who stand before it counted, the one the fewest
/// hold, and of two alike the one given out longest ago.
fn choose<'v>(
    locks: &Value,
    among: impl Iterator<Item = &'v str>,
    (shared, most): (bool, Option<i64>),
    before: &Ahead,
    now: u64,
) -> Option<&'v str> {
    among
        .filter_map(|slot| {
            let have = holders(&locks["held"], slot, now);
            let (all, alone) = before.get(slot).copied().unwrap_or_default();
            let free = room(&have, shared, most)
                && match most {
                    Some(n) => ((have.len() + all) as i64) < n,
                    None if shared => alone == 0,
                    None => all == 0,
                };
            let last = locks["chosen"][slot].as_u64().unwrap_or(0);
            free.then_some((have.len() + all, last, slot))
        })
        // The first of those that are alike: `min_by_key` gives it.
        .min_by_key(|(n, last, _)| (*n, *last))
        .map(|(_, _, slot)| slot)
}

/// Who holds a slot now: one a test gave for a time holds it no longer once
/// that time has passed.
fn holders<'a>(held: &'a Value, slot: &str, now: u64) -> Vec<&'a Value> {
    list(&held[slot])
        .iter()
        .filter(|h| h["until"].as_u64().is_none_or(|t| t > now))
        .collect()
}

/// Whether those who hold a slot leave room for one more.
fn room(holders: &[&Value], shared: bool, most: Option<i64>) -> bool {
    match most {
        Some(n) => (holders.len() as i64) < n,
        None if shared => holders.iter().all(|h| h["shared"] == true),
        None => holders.is_empty(),
    }
}

/// Of those who came first, how many are named to one who waits: the next in
/// line, and not a thousand of them to each of a thousand.
const AHEAD_SAID: usize = 20;

/// The slots the step `id` would have, one for each of `on`; or who keeps it
/// from having all of them: those who hold one, and those who wait for one
/// and came first.
fn in_the_way(locks: &Value, id: &str, on: &[Want], now: u64) -> Result<Vec<String>, Vec<Value>> {
    let before: Vec<&Value> = list(&locks["waiting"])
        .iter()
        .take_while(|t| t["id"] != id)
        .filter(|t| t["next"].as_u64().is_some_and(|n| n > now))
        .collect();
    before_it(locks, &before, on, now)
}

/// The same, `before` being those who came first and whose name counts: all
/// of them, or, where nobody will take any of several slots, those who wait
/// for one of the same.
fn before_it(
    locks: &Value,
    before: &[&Value],
    on: &[Want],
    now: u64,
) -> Result<Vec<String>, Vec<Value>> {
    let held = &locks["held"];
    let several = |t: &&Value| list(&t["on"]).iter().any(|o| o[3].is_array());
    if on.iter().any(|w| !w.among.is_empty()) || before.iter().any(several) {
        return any_in_the_way(locks, before, on, now);
    }
    let mut found: Vec<Value> = vec![];
    for w in on {
        let have = holders(held, &w.slot, now);
        if !room(&have, w.shared, w.most) {
            found.extend(have.iter().map(|h| holds(&w.slot, h)));
            continue;
        }
        // Those who came first for this slot, and wait for nothing else.
        let ahead: Vec<&Value> = before
            .iter()
            .copied()
            .filter(|t| {
                let on = list(&t["on"]);
                on.iter()
                    .any(|o| o[0] == w.slot.as_str() && !(w.shared && o[1] == true))
                    && on.iter().all(|o| {
                        let other = o[0].as_str().unwrap_or("");
                        other == w.slot
                            || room(&holders(held, other, now), o[1] == true, o[2].as_i64())
                    })
            })
            .collect();
        let full = match w.most {
            Some(n) => (have.len() + ahead.len()) as i64 >= n,
            None => !ahead.is_empty(),
        };
        if full {
            found.extend(ahead.iter().take(AHEAD_SAID).map(|t| waits(&w.slot, t)));
        }
    }
    match found.is_empty() {
        true => Ok(on.iter().map(|w| w.slot.clone()).collect()),
        false => Err(found),
    }
}

fn holds(slot: &str, h: &Value) -> Value {
    json!({"lock": slot, "id": h["id"], "run": h["run"], "by": h["by"], "since": h["at"]})
}

fn waits(slot: &str, t: &Value) -> Value {
    json!({"lock": slot, "id": t["id"], "run": t["run"], "by": t["by"], "since": t["since"], "waits": true})
}

/// The same where the step, or one that stands before it, will take any of
/// several slots: which of them it is in the way of is known by going through
/// the line.
fn any_in_the_way(
    locks: &Value,
    before: &[&Value],
    on: &[Want],
    now: u64,
) -> Result<Vec<String>, Vec<Value>> {
    let held = &locks["held"];
    let mut ahead = Ahead::new();
    for t in before {
        its_turn(locks, t, &mut ahead, now);
    }
    let (mut had, mut found): (Vec<String>, Vec<Value>) = (vec![], vec![]);
    for w in on {
        let how = (w.shared, w.most);
        if let Some(slot) = choose(locks, w.slots(), how, &ahead, now) {
            had.push(slot.to_string());
            continue;
        }
        for slot in w.slots() {
            let have = holders(held, slot, now);
            if !room(&have, w.shared, w.most) {
                found.extend(have.iter().map(|h| holds(slot, h)));
                continue;
            }
            let its = |t: &&&Value| list(&t["on"]).iter().flat_map(slots_of).any(|s| s == slot);
            let its = before.iter().filter(its).take(AHEAD_SAID);
            found.extend(its.map(|t| waits(slot, t)));
        }
    }
    match found.is_empty() {
        true => Ok(had),
        false => Err(found),
    }
}

/// A waiting name keeps its place until `next`. Written again only when it
/// is about to lapse: a look that changes nothing writes nothing.
fn keep_place(t: &mut Value, next: u64, now: u64) {
    if !stays(t, next, now) {
        t["next"] = json!(next);
    }
}

fn stays(t: &Value, next: u64, now: u64) -> bool {
    t["next"].as_u64().unwrap_or(0) >= now + next.saturating_sub(now) / 2
}

/// Of each waiting step, in the order they stand, whether it would have its
/// locks if it asked now.
///
/// One walk of the line, however many stand in it: the board is held
/// meanwhile, and whoever lets go of a lock waits for it.
fn turns<'v>(locks: &Value, waiting: impl Iterator<Item = &'v Value>, now: u64) -> Vec<bool> {
    let mut before = Ahead::new();
    waiting
        .map(|t| its_turn(locks, t, &mut before, now))
        .collect()
}

/// Whether one that waits would have its locks now, `before` it being what
/// those who stand ahead of it are in the way of; and what it is itself.
fn its_turn<'v>(locks: &Value, t: &'v Value, before: &mut Ahead<'v>, now: u64) -> bool {
    let held = &locks["held"];
    let counts = t["next"].as_u64().is_some_and(|n| n > now);
    let stand = |before: &mut Ahead<'v>, slot: &'v str, shared: bool| {
        let of = before.entry(slot).or_default();
        of.0 += 1;
        of.1 += usize::from(!shared);
    };
    let on = list(&t["on"]);
    // Any of several: it will take one of them, and is in the way of no
    // other. Where it cannot have one yet, it stands before each.
    if let Some(o) = on.iter().find(|o| o[3].is_array()) {
        let (shared, most) = (o[1] == true, o[2].as_i64());
        let one = choose(locks, slots_of(o), (shared, most), before, now);
        if counts {
            match one {
                Some(slot) => stand(before, slot, shared),
                None => slots_of(o).for_each(|slot| stand(before, slot, shared)),
            }
        }
        return one.is_some();
    }
    // For each slot it waits for: its name, whether it is shared, how
    // many hold it, how many may, and whether there is room.
    type Of<'v> = (&'v str, bool, usize, Option<i64>, bool);
    let on: Vec<Of> = on
        .iter()
        .map(|o| {
            let slot = o[0].as_str().unwrap_or("");
            let (shared, most) = (o[1] == true, o[2].as_i64());
            let have = holders(held, slot, now);
            (slot, shared, have.len(), most, room(&have, shared, most))
        })
        .collect();
    let has = on.iter().all(|(slot, shared, have, most, room)| {
        let (all, alone) = before.get(slot).copied().unwrap_or_default();
        let ahead = if *shared { alone } else { all };
        *room
            && match most {
                Some(n) => ((have + ahead) as i64) < *n,
                None => ahead == 0,
            }
    });
    // It is in the way of those behind it, for a slot, while its name
    // counts and nothing but that slot keeps it.
    if counts {
        for (slot, shared, ..) in &on {
            if on.iter().all(|of| of.0 == *slot || of.4) {
                stand(before, slot, *shared);
            }
        }
    }
    has
}

/// Of these waiting steps, whose runs are parked, those that would have
/// their locks now, or have lost their place: their runs are worth playing.
/// The others keep their place until `next`.
fn ready(m: &mut Map<String, Value>, ids: &[String], next: u64, now: u64) -> Value {
    let locks = seen(m);
    let waiting = part(m, "waiting").as_array_mut().expect("a list");
    let turns = turns(&locks, waiting.iter(), now);
    let asked: HashSet<&str> = ids.iter().map(String::as_str).collect();
    let mut stay: HashSet<String> = HashSet::new();
    for (t, turn) in waiting.iter_mut().zip(turns) {
        let id = t["id"].as_str().unwrap_or("");
        if !asked.contains(id) {
            continue;
        }
        if !turn {
            stay.insert(id.to_string());
        }
        keep_place(t, next, now);
    }
    json!(ids
        .iter()
        .filter(|id| !stay.contains(*id))
        .collect::<Vec<_>>())
}

/// The step `id` lets go of what it holds; and whose turn it is now, of
/// those who wait for one of them.
fn go(m: &mut Map<String, Value>, id: &str, now: u64) -> Value {
    let had: Vec<String> = part(m, "held")
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, l)| list(l).iter().any(|h| h["id"] == id))
        .map(|(slot, _)| slot.clone())
        .collect();
    let released = drop_all(m, |h| h["id"] == id);
    let locks = seen(m);
    let waiting = list(part(m, "waiting"));
    let next: Vec<&Value> = match had.is_empty() {
        true => vec![],
        false => waiting
            .iter()
            .zip(turns(&locks, waiting.iter(), now))
            .filter(|(t, turn)| {
                let its = |o: &Value| slots_of(o).any(|s| had.iter().any(|slot| s == slot));
                *turn && list(&t["on"]).iter().any(its)
            })
            .map(|(t, _)| &t["id"])
            .collect(),
    };
    json!({"released": released, "next": next})
}

/// Who holds what, and what was given out when: read while the line is
/// written.
fn seen(m: &mut Map<String, Value>) -> Value {
    let held = part(m, "held").clone();
    json!({"held": held, "chosen": m["locks"]["chosen"]})
}

/// One of several was given out: it is the last to be given again.
fn chosen(m: &mut Map<String, Value>, slot: &str) {
    let all = part(m, "chosen");
    if !all.is_object() {
        *all = json!({});
    }
    let all = all.as_object_mut().expect("just made");
    let n = all.values().filter_map(Value::as_u64).max().unwrap_or(0) + 1;
    all.insert(slot.to_string(), json!(n));
    if all.len() > CHOSEN {
        let first = all.iter().min_by_key(|(_, n)| n.as_u64());
        if let Some(first) = first.map(|(slot, _)| slot.clone()) {
            all.remove(&first);
        }
    }
}

/// What a step asks: everything in `on`, or nothing. `{"held": true}`, with
/// `slots` where one of several was asked for, or
/// `{"held": false, "by": [...]}` with who is in the way. With `next`, the
/// step will look again before that moment, and its name keeps its place.
fn take(
    m: &mut Map<String, Value>,
    id: &str,
    run: &str,
    by: &str,
    on: &[Want],
    next: Option<u64>,
    now: u64,
) -> Value {
    let several = on.iter().any(|w| !w.among.is_empty());
    let had = |slots: Vec<String>, again: bool| {
        let mut said = json!({"held": true});
        if again {
            said["again"] = json!(true);
        }
        if several {
            said["slots"] = json!(slots);
        }
        said
    };
    let held = part(m, "held");
    let mine = on
        .iter()
        .map(|w| held_of(held, w, id).map(String::from))
        .collect::<Option<Vec<String>>>();
    if let Some(slots) = mine {
        return had(slots, true);
    }
    // A person let go of some of them: it holds all or nothing, and would
    // wait for itself.
    drop_holds(m, |h| h["id"] == id);
    part(m, "held");
    let got = in_the_way(&m["locks"], id, on, now);
    let waiting = part(m, "waiting").as_array_mut().expect("a list");
    if let Ok(slots) = got {
        waiting.retain(|t| t["id"] != id);
        for (w, at) in on.iter().zip(&slots) {
            if !w.among.is_empty() {
                chosen(m, at);
            }
            let slot = &mut part(m, "held")[at.as_str()];
            if !slot.is_array() {
                *slot = json!([]);
            }
            let l = slot.as_array_mut().expect("just made");
            l.retain(|h| h["until"].as_u64().is_none_or(|t| t > now));
            l.push(json!({"id": id, "run": run, "by": by, "shared": w.shared, "at": now}));
        }
        return had(slots, false);
    }
    waiting.retain(|t| t["next"].as_u64().unwrap_or(0) + GONE > now);
    if let Some(next) = next {
        match waiting.iter_mut().find(|t| t["id"] == id) {
            Some(t) => keep_place(t, next, now),
            None => waiting.push(in_line(id, run, by, on, next, now)),
        }
    }
    json!({"held": false, "by": got.err()})
}

/// What the step `id` holds, it holds from now.
fn held_from(m: &mut Map<String, Value>, id: &str, now: u64) {
    let slots = part(m, "held").as_object_mut().expect("a map");
    let all = slots.values_mut().filter_map(Value::as_array_mut).flatten();
    for h in all.filter(|h| h["id"] == id) {
        h["at"] = json!(now);
    }
}

/// Takes away every hold and every waiting name `gone` says; how many holds.
fn drop_all(m: &mut Map<String, Value>, gone: impl Fn(&Value) -> bool) -> usize {
    // Not there, or, where a run ends that has to do with none of them, not
    // looked up (`keep::Op::parts`).
    let there = |l: &Value| l["held"].is_object() && l["waiting"].is_array();
    if !m.get("locks").is_some_and(there) {
        return 0;
    }
    part(m, "waiting")
        .as_array_mut()
        .expect("a list")
        .retain(|t| !gone(t));
    drop_holds(m, gone)
}

fn drop_holds(m: &mut Map<String, Value>, gone: impl Fn(&Value) -> bool) -> usize {
    let mut n = 0;
    let held = part(m, "held").as_object_mut().expect("a map");
    for l in held.values_mut() {
        let l = l.as_array_mut().expect("a list");
        let was = l.len();
        l.retain(|h| !gone(h));
        n += was - l.len();
    }
    // A slot nobody holds is no slot: the board does not grow with every
    // key ever held.
    held.retain(|_, l| !list(l).is_empty());
    n
}

/// A step lets go of what it holds, and waits for nothing more.
#[cfg(test)]
fn let_go(m: &mut Map<String, Value>, id: &str) -> Value {
    json!({"released": drop_all(m, |h| h["id"] == id)})
}

/// The run `to` goes on in the place of `run`: what that held in these steps
/// is its own from here.
pub fn go_on(m: &mut Map<String, Value>, run: &str, to: &str, steps: &[String]) {
    if to.is_empty() || steps.is_empty() {
        return;
    }
    let slots = m.get_mut("locks").map(|l| &mut l["held"]);
    let slots = slots.and_then(Value::as_object_mut);
    let all = slots.into_iter().flat_map(|s| s.values_mut());
    for h in all.filter_map(Value::as_array_mut).flatten() {
        let step = h["id"].as_str().and_then(|id| id.strip_prefix(run));
        let step = step.and_then(|s| s.strip_prefix(':')).map(String::from);
        if let Some(step) = step.filter(|s| h["run"] == run && steps.contains(s)) {
            h["id"] = json!(format!("{to}:{step}"));
            h["run"] = json!(to);
        }
    }
}

/// Whether the run holds or waits for any lock.
pub fn has_some(locks: &Value, run: &str) -> bool {
    let held = locks["held"].as_object();
    let held = held.into_iter().flat_map(|s| s.values()).flat_map(list);
    held.chain(list(&locks["waiting"])).any(|h| h["run"] == run)
}

/// A run is over: whatever its steps still held or waited for.
pub fn run_over(m: &mut Map<String, Value>, run: &str) -> usize {
    drop_all(m, |h| h["run"] == run)
}

/// What the runs whose name begins with `of` hold, each step once.
fn held_by(m: &Map<String, Value>, of: &str) -> Value {
    let mut out: Vec<Value> = vec![];
    let slots = m.get("locks").and_then(|l| l["held"].as_object());
    for h in slots.into_iter().flat_map(|s| s.values()).flat_map(list) {
        let one = json!({"id": h["id"], "run": h["run"]});
        if h["run"].as_str().is_some_and(|r| r.starts_with(of)) && !out.contains(&one) {
            out.push(one);
        }
    }
    Value::Array(out)
}

/// Held before a test begins, by a run that is not the test's.
fn given(
    m: &mut Map<String, Value>,
    slot: &str,
    shared: bool,
    until: Option<u64>,
    now: u64,
) -> Value {
    let l = &mut part(m, "held")[slot];
    if !l.is_array() {
        *l = json!([]);
    }
    let mut h =
        json!({"id": "another run", "run": "another run", "by": "", "shared": shared, "at": now});
    if let Some(t) = until {
        h["until"] = json!(t);
    }
    l.as_array_mut().expect("just made").push(h);
    json!({"held": true})
}

/// The locks held and waited for now, in the order of their names: for
/// `leash locks` and `GET /locks`.
fn all(m: &Map<String, Value>, now: u64) -> Value {
    let none = json!({"held": {}, "waiting": []});
    let locks = m.get("locks").unwrap_or(&none);
    let mut slots: BTreeSet<&str> = locks["held"]
        .as_object()
        .into_iter()
        .flat_map(|h| h.keys().map(String::as_str))
        .collect();
    let live = |t: &&Value| t["next"].as_u64().is_some_and(|n| n > now);
    for t in list(&locks["waiting"]).iter().filter(live) {
        slots.extend(list(&t["on"]).iter().flat_map(slots_of));
    }
    let moment = |v: &Value| v.as_u64().map(crate::keep::stamp);
    slots
        .into_iter()
        .map(|slot| {
            let held: Vec<Value> = holders(&locks["held"], slot, now)
                .iter()
                .map(|h| json!({"run": h["run"], "by": h["by"], "shared": h["shared"], "since": moment(&h["at"])}))
                .collect();
            let waiting: Vec<Value> = list(&locks["waiting"])
                .iter()
                .filter(live)
                .filter(|t| list(&t["on"]).iter().flat_map(slots_of).any(|s| s == slot))
                .map(|t| json!({"run": t["run"], "by": t["by"], "since": moment(&t["since"])}))
                .collect();
            json!({"lock": slot, "held": held, "waiting": waiting})
        })
        .collect()
}

/// A person lets go of a lock whose run died: every hold on it.
fn freed(m: &mut Map<String, Value>, slot: &str) -> Value {
    if m.get("locks").is_none() {
        return json!({"lock": slot, "released": 0});
    }
    let held = part(m, "held").as_object_mut().expect("a map");
    let was = held.remove(slot);
    let runs: Vec<Value> = list(&was.unwrap_or(Value::Null))
        .iter()
        .map(|h| h["run"].clone())
        .collect();
    json!({"lock": slot, "released": runs.len(), "runs": runs})
}

/// Who is in the way, in words: ``run r7 (`pay`) since 2026-12-21T09:00:00Z``.
pub fn who(by: &Value) -> String {
    let mut said: Vec<String> = vec![];
    for h in list(by) {
        let s = |k: &str| h[k].as_str().unwrap_or("").to_string();
        // Nobody that is known of: the locks could not be asked for.
        if h["unasked"].is_string() {
            said.push(s("unasked"));
            continue;
        }
        let wf = match s("by") {
            by if by.is_empty() => by,
            by => format!(" (`{by}`)"),
        };
        let since = h["since"]
            .as_u64()
            .map(|t| format!(" since {}", crate::keep::stamp(t)))
            .unwrap_or_default();
        let does = if h["waits"] == true {
            "waits before it for"
        } else {
            "holds"
        };
        let line = format!("run {}{wf} {does} `{}`{since}", s("run"), s("lock"));
        if !said.contains(&line) {
            said.push(line);
        }
    }
    let more = said.len().saturating_sub(3);
    said.truncate(3);
    if more > 0 {
        said.push(format!("{more} more"));
    }
    said.join(", ")
}

/// Whether nothing has come yet of this wait for a lock.
fn is_open(w: &Value, events: &[Value]) -> bool {
    !events.iter().any(|e| {
        matches!(e["kind"].as_str(), Some("lock.taken" | "lock.timeout"))
            && e["addr"] == w["addr"]
            && e["data"]["round"] == w["data"]["round"]
    })
}

/// Whether it is an `undo` that waits, of what was stopped: that is over, and
/// the `undo` is played all the same.
fn is_undoing(w: &Value) -> bool {
    w["data"]["undoing"] == true
}

/// Such waits that are open, at one of these places.
pub(crate) fn undoing<'e>(
    j: &'e crate::journal::Journal,
    of: impl Fn(&str) -> bool + 'e,
) -> impl Iterator<Item = &'e Value> {
    let waits = j.of_kind("lock.waiting").filter(|e| is_undoing(e));
    let its = waits.filter(move |e| of(e["addr"].as_str().unwrap_or("")));
    its.filter(|w| is_open(w, &j.events))
}

/// The waits for a lock a run has not ended, each as `{addr, step, locks,
/// by, until, hold}`: what `status` shows. A run that has ended waits for nothing.
pub fn open_waits(events: &[Value]) -> Vec<Value> {
    let ended = |e: &Value| {
        matches!(
            e["kind"].as_str(),
            Some("run.done" | "run.failed" | "run.cancelled")
        )
    };
    if events.iter().any(ended) {
        return vec![];
    }
    let run = events
        .first()
        .map(crate::scoring::run_id)
        .unwrap_or_default();
    let behind = crate::race::Behind::of(events);
    events
        .iter()
        .filter(|e| e["kind"] == "lock.waiting" && (!behind.holds(e) || is_undoing(e)))
        .filter(|w| is_open(w, events))
        .map(|w| {
            // Under which name it waits on the board: the run and the step,
            // and, for a lock of the workspace, which member's run.
            let hold = match w["data"]["hold"].as_str() {
                Some(h) => h.to_string(),
                None => format!("{run}:{}", w["addr"].as_str().unwrap_or("")),
            };
            json!({"hold": hold, "workspace": w["data"]["workspace"] == true, "addr": w["addr"], "step": w["path"], "locks": w["data"]["locks"], "any": w["data"]["any"] == true,
                "by": w["data"]["by"], "until": w["data"]["until"]})
        })
        .collect()
}

// ---- what the compiler holds a program to ----

/// The types a key may be made of: what is written the same each time.
fn keyed(f: &File, t: &Type) -> bool {
    match f.under(t) {
        Type::Text | Type::Int | Type::Agent => true,
        Type::Named(n) => f.type_decl(n).is_some_and(|d| !d.choices.is_empty()),
        _ => false,
    }
}

/// The locks of the workspace a program's steps hold: it is played only where
/// the other members would see that they are held.
pub fn meets(f: &File) -> Vec<&LockDecl> {
    fn walk(steps: &[Step], names: &mut BTreeSet<String>) {
        for s in steps {
            match s {
                Step::Hold(h) => names.extend(h.on.iter().map(|o| o.lock.clone())),
                Step::Workflow(w) => walk(&w.body.steps, names),
                _ => {}
            }
            s.blocks().into_iter().for_each(|b| walk(b, names));
        }
    }
    let mut names = BTreeSet::new();
    if f.locks.iter().any(|l| l.of.is_some()) {
        f.workflows
            .iter()
            .for_each(|w| walk(&w.body.steps, &mut names));
    }
    let of = |l: &&LockDecl| l.of.is_some() && names.contains(&l.name);
    f.locks.iter().filter(of).collect()
}

pub fn check(f: &File) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = vec![];
    let mut seen = HashSet::new();
    for l in &f.locks {
        let name = &l.name;
        if !seen.insert(name) {
            out.push((l.line, format!("lock `{name}` is declared twice")));
        }
        let mut params = HashSet::new();
        for (p, ty) in &l.params {
            if !params.insert(p) {
                out.push((l.line, format!("lock `{name}` has two values named `{p}`")));
            }
            if !keyed(f, ty) {
                out.push((
                    l.line,
                    format!(
                        "lock `{name}`: `{p}` says which one is held, so it is a Text, an Int, an Agent or one of a few texts, not {}",
                        crate::expr::type_name(ty)
                    ),
                ));
            }
        }
    }
    let mut w = Walk {
        f,
        sums: crate::condense::Sums::new(f),
        takes: HashMap::new(),
        base: 0,
        undoing: 0,
        out,
    };
    for wf in &f.workflows {
        w.steps(&wf.body.steps, &mut vec![]);
    }
    w.out
}

/// What a lock named with its key is wrong about, if anything: the name, or
/// how many values the key takes.
fn named_wrong(f: &File, on: &HoldOn) -> Option<String> {
    let name = &on.lock;
    let Some(d) = f.lock(name) else {
        let near = crate::check::near(name, f.locks.iter().map(|l| l.name.as_str()));
        return Some(format!(
            "no lock `{name}`{}",
            if near.is_empty() {
                let key = if on.args.is_empty() { "" } else { "(id: Text)" };
                format!(": it is declared at the top of a file, `lock {name}{key}`")
            } else {
                near
            }
        ));
    };
    if d.params.len() == on.args.len() {
        return None;
    }
    let names: Vec<&str> = d.params.iter().map(|p| p.0.as_str()).collect();
    Some(match names.len() {
        0 => format!("lock `{name}` has no key: it is one lock for the whole program"),
        n => format!(
            "lock `{name}` is held by its key ({}): {n} value{}, and got {}",
            names.join(", "),
            if n == 1 { "" } else { "s" },
            on.args.len()
        ),
    })
}

/// What `given account("A-17") held for 5m` in a test is wrong about.
pub fn given_wrong(f: &File, on: &HoldOn, time: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = named_wrong(f, on)
        .into_iter()
        .map(|m| format!("`given {} held`: {m}", on.lock))
        .collect();
    if time.is_some_and(|t| crate::expr::duration_ms(t).is_none()) {
        out.push(format!(
            "`given {} held for`: how long is a duration, `5m`",
            on.lock
        ));
    }
    if let (true, Some(n)) = (on.shared, f.lock(&on.lock).and_then(|l| l.most)) {
        out.push(format!(
            "`given {} held shared`: {}",
            on.lock,
            shared_wrong(&on.lock, n)
        ));
    }
    out
}

fn shared_wrong(name: &str, most: i64) -> String {
    format!("`{name}` is held by up to {most} at once, all of them alike: leave `shared` out")
}

/// How a workflow takes a lock, somewhere in what it plays.
#[derive(Clone, Copy, Default)]
struct Takes {
    /// Alone, or one of the few places there are: not `shared`.
    alone: bool,
    /// One of a list, whichever is free.
    one: bool,
    /// In steps that are played beside others of the workflow.
    beside: bool,
}

/// A lock held around a step.
#[derive(Clone, Copy)]
struct Around<'a> {
    /// As the `hold` says it.
    on: &'a HoldOn,
    lock: usize,
    shared: bool,
    one: bool,
    /// The step is played beside others that are under it too.
    beside: bool,
}

struct Walk<'a> {
    f: &'a File,
    sums: crate::condense::Sums<'a>,
    /// The locks each workflow takes, its own steps and what they run.
    takes: HashMap<&'a str, BTreeMap<usize, Takes>>,
    /// How many of the locks held around are held by whoever runs the
    /// workflow walked.
    base: usize,
    /// How many of them are held around the `undo` whose steps are walked.
    undoing: usize,
    out: Vec<(usize, String)>,
}

impl<'a> Walk<'a> {
    fn place(&self, lock: &str) -> Option<usize> {
        self.f.locks.iter().position(|l| l.name == lock)
    }

    fn decl(&self, at: usize) -> &'a LockDecl {
        &self.f.locks[at]
    }

    /// The locks a workflow takes while whoever runs it waits for it.
    fn taken_by(&mut self, w: &'a Workflow) -> BTreeMap<usize, Takes> {
        if let Some(t) = self.takes.get(w.name.as_str()) {
            return t.clone();
        }
        // A ring of workflows is refused elsewhere: here it ends.
        self.takes.insert(&w.name, BTreeMap::new());
        let mut all = BTreeMap::new();
        self.collect(&w.body.steps, false, &mut all);
        self.takes.insert(&w.name, all.clone());
        all
    }

    fn collect(&mut self, steps: &'a [Step], beside: bool, all: &mut BTreeMap<usize, Takes>) {
        let mut add = |lock: usize, t: Takes| {
            let had = all.entry(lock).or_default();
            had.alone |= t.alone;
            had.one |= t.one;
            had.beside |= t.beside || beside;
        };
        for s in steps {
            if let Step::Hold(h) = s {
                for o in &h.on {
                    if let Some(at) = self.place(&o.lock) {
                        let (alone, one) = (!o.shared, o.one.is_some());
                        add(at, Takes { alone, one, beside });
                    }
                }
            }
            for w in self.runs(s) {
                self.taken_by(w).into_iter().for_each(|(l, t)| add(l, t));
            }
        }
        for s in steps {
            for b in s.blocks() {
                self.collect(b, beside || apart(s), all);
            }
        }
    }

    /// The workflows a step plays before it is over: one nested in it, one it
    /// runs, one it offers its agent as a tool, one that sums up for the agent. A run begun with `spawn` is
    /// a run of its own, which nobody waits for.
    fn runs(&self, s: &'a Step) -> Vec<&'a Workflow> {
        match s {
            Step::Workflow(w) => vec![w],
            Step::Run(r) if !r.background => self.f.workflow(&r.target).into_iter().collect(),
            Step::Task(t) => t
                .tools
                .iter()
                .filter_map(|n| self.f.offered_workflow(n))
                .chain(self.sums.of(t).iter().copied())
                .collect(),
            _ => vec![],
        }
    }

    fn steps(&mut self, steps: &'a [Step], around: &mut Vec<Around<'a>>) {
        for s in steps {
            match s {
                Step::Hold(h) => {
                    let before = around.len();
                    self.hold(h, around);
                    self.steps(&h.steps, around);
                    around.truncate(before);
                    if let Some(els) = &h.els {
                        self.steps(els, around);
                    }
                    continue;
                }
                // Nested, it is written here: what it takes is looked at
                // step by step, under what is held around it.
                Step::Workflow(w) => {
                    let base = std::mem::replace(&mut self.base, around.len());
                    self.steps(&w.body.steps, around);
                    self.base = base;
                }
                // Played once the workflow is over, what it held let go of;
                // but where it is stopped or fails inside a `hold`, before.
                Step::Undo(u) => {
                    let undoing = std::mem::replace(&mut self.undoing, around.len());
                    self.steps(&u.steps, &mut around.clone());
                    self.undoing = undoing;
                    continue;
                }
                _ if !around.is_empty() => {
                    for w in self.runs(s) {
                        for (l, t) in self.taken_by(w) {
                            match around.iter().copied().find(|a| a.lock == l) {
                                // Held already: it is not waited for.
                                Some(a) if matches!(s, Step::Run(_)) => {
                                    self.again(a, t, s.line(), &w.name);
                                }
                                _ => self.ordered(l, around, s.line(), Some(&w.name)),
                            }
                        }
                    }
                }
                _ => {}
            }
            let mut inner = around.clone();
            if apart(s) {
                inner.iter_mut().for_each(|a| a.beside = true);
            }
            for b in s.blocks() {
                self.steps(b, &mut inner);
            }
        }
    }

    /// A workflow played here takes a lock that is held around it: it goes
    /// straight on, where what is held is as much as it asks for.
    fn again(&mut self, a: Around, t: Takes, line: usize, by: &str) {
        let name = &self.decl(a.lock).name;
        let why = if a.one || t.one {
            "one of a list: which one the other would be given is not known. Take it in one of the two"
        } else if !t.alone {
            return;
        } else if a.shared {
            "alone, and it is held `shared` here, by others at the same time too: it would wait for them, and they for it. Hold it alone here: leave `shared` out"
        } else if a.beside || t.beside {
            "in steps played beside others of this run, which have it too: nothing would keep them apart. Leave out the `hold` around them: each then waits for its turn"
        } else {
            return;
        };
        self.out.push((
            line,
            format!("`{name}` is taken by `{by}`, played here while this run holds it, {why}"),
        ));
    }

    /// `lock` is taken while those `around` are held: only one declared
    /// after all of them. `by`: the workflow that takes it, when it is not
    /// the step written here.
    fn ordered(&mut self, lock: usize, around: &[Around], line: usize, by: Option<&str>) {
        let Some(at) = around.iter().position(|a| a.lock >= lock) else {
            return;
        };
        let over = around[at].lock;
        let undoing = at < self.undoing;
        let (name, held) = (&self.decl(lock).name, &self.decl(over).name);
        let (of, other) = (&self.decl(lock).of, &self.decl(over).of);
        let taken = match by {
            Some(w) if undoing => {
                format!("`{name}` is taken by `{w}`, which an `undo` plays where the work stops in here,")
            }
            None if undoing => {
                format!("`{name}` is taken by an `undo`, played where the work stops in here,")
            }
            Some(w) => format!("`{name}` is taken by `{w}`, played here,"),
            None => format!("`{name}` is taken"),
        };
        self.out.push((
            line,
            if over == lock {
                let two = match by.is_none() && !self.decl(lock).params.is_empty() {
                    true => format!(". To hold two of them, take both at once: `hold {name}(a), {name}(b) {{ ... }}`"),
                    false => String::new(),
                };
                format!("{taken} while this run holds `{name}`: it would wait for itself{two}")
            } else if of.is_some() && other.is_none() {
                format!("{taken} while `{held}` is held, and `{name}` is a lock of the workspace, `{held}` this program's own: every run takes the workspace's first, so that two of them never wait for each other. Hold `{name}` around `{held}`")
            } else if of.is_some() {
                let (a, b) = (self.decl(lock).named(), self.decl(over).named());
                format!("{taken} while `{held}` is held, and every member takes the locks of the workspace in one order, by the member that declares them and then as it declares them: `{a}`, then `{b}`. Take both at once (`hold {name}, {held} {{ ... }}`), or hold `{name}` around `{held}`")
            } else {
                format!("{taken} while `{held}` is held, and `{name}` is declared before `{held}`: two runs that take them in two orders would wait for each other for ever. Take both at once (`hold {name}, {held} {{ ... }}`), or declare `{name}` after `{held}`")
            },
        ));
    }

    fn hold(&mut self, h: &'a Hold, around: &mut Vec<Around<'a>>) {
        let mut here: Vec<usize> = vec![];
        let mut each: Vec<usize> = vec![];
        for o in &h.on {
            let name = &o.lock;
            if let Some(m) = named_wrong(self.f, o) {
                self.out.push((h.line, format!("`hold {name}`: {m}")));
            }
            let Some(at) = self.place(name) else {
                continue;
            };
            let d = self.decl(at);
            if let (true, Some(n)) = (o.shared, d.most) {
                let m = shared_wrong(name, n);
                self.out
                    .push((h.line, format!("`hold {name} shared`: {m}")));
            }
            if d.params.is_empty() && here.contains(&at) {
                self.out.push((
                    h.line,
                    format!("`hold {name}, {name}`: it is one lock, named once"),
                ));
            }
            here.push(at);
            // An `undo` that takes what is held around it goes straight on.
            let args = format!("{:?}", o.args);
            let same = |a: &Around| {
                a.lock == at && (o.shared || !a.shared) && format!("{:?}", a.on.args) == args
            };
            let of = &around[..self.undoing.min(around.len())];
            if !of.iter().any(same) {
                each.push(at);
            }
        }
        // Held in two places: no one transaction takes them both.
        let whose = |ws: bool| here.iter().find(|a| self.decl(**a).of.is_some() == ws);
        if let (Some(w), Some(o)) = (whose(true), whose(false)) {
            let (w, o) = (&self.decl(*w).name, &self.decl(*o).name);
            self.out.push((
                h.line,
                format!("`hold {}`: `{w}` is a lock of the workspace and `{o}` this program's own, which are not taken at once. Hold the workspace's around the other: `hold {w} {{ hold {o} {{ ... }} }}`", h.names()),
            ));
        }
        each.dedup();
        for l in each {
            self.ordered(l, around, h.line, None);
        }
        around.extend(h.on.iter().filter_map(|o| {
            Some(Around {
                on: o,
                lock: self.place(&o.lock)?,
                shared: o.shared,
                one: o.one.is_some(),
                beside: false,
            })
        }));
    }
}

/// Whether the steps of its blocks are played beside one another.
fn apart(s: &Step) -> bool {
    match s {
        Step::Branches(b) => !b.lone,
        Step::Parallel(..) | Step::Race(_) => true,
        Step::For(l) => l.parallel.is_some(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want(slot: &str, shared: bool, most: Option<i64>) -> Want {
        Want {
            slot: slot.into(),
            among: vec![],
            shared,
            most,
            workspace: false,
        }
    }

    fn any(slots: &[&str], most: Option<i64>) -> Want {
        Want {
            among: slots.iter().map(|s| s.to_string()).collect(),
            ..want(slots[0], false, most)
        }
    }

    /// Asks for run `r`, which will look again in ten seconds.
    fn ask(m: &mut Map<String, Value>, r: &str, on: &[Want], now: u64) -> bool {
        take(m, r, r, "w", on, Some(now + LOOKING), now)["held"] == true
    }

    #[test]
    fn one_at_a_time_and_in_the_order_they_came() {
        let mut m = Map::new();
        let a = [want("a", false, None)];
        assert!(ask(&mut m, "r1", &a, 0));
        assert!(
            ask(&mut m, "r1", &a, 1),
            "asked again, it holds what it holds"
        );
        assert!(!ask(&mut m, "r2", &a, 2));
        assert!(!ask(&mut m, "r3", &a, 3));
        let_go(&mut m, "r1");
        assert!(!ask(&mut m, "r3", &a, 4), "r2 came first");
        assert!(ask(&mut m, "r2", &a, 5));
        run_over(&mut m, "r2");
        assert!(ask(&mut m, "r3", &a, 6));
        let_go(&mut m, "r3");
        assert_eq!(m["locks"], json!({"held": {}, "waiting": []}));
    }

    /// A look at the locks answers and changes what asking for them does.
    #[test]
    fn a_look_says_what_asking_does() {
        let mut seed = 11u64;
        let mut draw = |n: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) % n
        };
        let mut looks = 0;
        for _ in 0..400 {
            let mut m = Map::new();
            part(&mut m, "held");
            let of = [None, Some(1), Some(2)][draw(3) as usize];
            for step in 0..30u64 {
                let (r, now) = (format!("r{}", draw(9)), step * 900);
                if draw(4) == 0 {
                    run(&mut m, &Lop::Go { id: r }, now);
                    continue;
                }
                let mut on = vec![want("a", draw(2) == 0, of)];
                if draw(3) == 0 {
                    on.push(want("b", false, None));
                }
                let op = Lop::Take {
                    id: r.clone(),
                    run: r,
                    by: "w".into(),
                    on,
                    next: (draw(6) != 0).then_some(now + LOOKING),
                    fresh: true,
                };
                let mut board = json!({"values": {}, "applied": [], "kept": m});
                let look = glance(&board["kept"], &Rows::of(&board["kept"]), &op, now);
                let said = run(&mut m, &op, now);
                if let Some((out, change)) = look {
                    looks += 1;
                    assert_eq!(out, said);
                    let mut rows = Rows::of(&board["kept"]);
                    crate::parts::carry_out(&mut board, &mut rows, &change.unwrap_or_default());
                    assert_eq!(board["kept"], json!(m), "{op:?}");
                }
            }
        }
        assert!(looks > 2000, "{looks}");
    }

    /// So it is for all that runs ask and say of locks: those of many steps
    /// that wait for one, for two or for any of several, among them ones that
    /// lapsed.
    #[test]
    fn a_look_says_what_each_operation_does() {
        let mut seed = 23u64;
        let mut draw = |n: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) % n
        };
        let mut looks = [0; 4];
        for round in 0..400 {
            let mut m = Map::new();
            part(&mut m, "held");
            let of = [None, Some(1), Some(2)][draw(3) as usize];
            let several = round % 3 == 0;
            for step in 0..80u64 {
                let (r, now) = (format!("r{}", draw(24)), step * 700);
                let op = match draw(5) {
                    0 | 1 => Lop::Go { id: r },
                    2 => Lop::Ready {
                        ids: (0..24)
                            .filter(|_| draw(3) == 0)
                            .map(|r| format!("r{r}"))
                            .collect(),
                        next: now + PARKED,
                    },
                    _ => {
                        let slot = ["a", "b", "c", "d"][draw(4) as usize];
                        let mut on = vec![want(slot, draw(3) == 0, of)];
                        if draw(3) == 0 && slot != "d" {
                            on.push(want("d", false, None));
                        }
                        if several && draw(3) == 0 {
                            on = vec![any(&["a", "b", "e"], Some(1))];
                        }
                        Lop::Take {
                            id: r.clone(),
                            run: r,
                            by: "w".into(),
                            on,
                            next: (draw(6) != 0).then_some(now + LOOKING),
                            fresh: true,
                        }
                    }
                };
                let mut board = json!({"values": {}, "applied": [], "kept": m});
                let look = glance(&board["kept"], &Rows::of(&board["kept"]), &op, now);
                let said = run(&mut m, &op, now);
                let Some((out, change)) = look else {
                    continue;
                };
                let which = match (&op, said["held"] == true) {
                    (Lop::Go { .. }, _) => 0,
                    (Lop::Ready { .. }, _) => 1,
                    (_, had) => 2 + usize::from(had),
                };
                looks[which] += 1;
                assert_eq!(out, said, "{op:?}");
                // As it comes back from the disk.
                let change = change.unwrap_or_default().to_string();
                let change: Value = serde_json::from_str(&change).unwrap();
                let mut rows = Rows::of(&board["kept"]);
                crate::parts::carry_out(&mut board, &mut rows, &change);
                assert_eq!(board["kept"], json!(m), "{op:?}");
                #[cfg(debug_assertions)]
                assert!(rows.right(&board["kept"]), "{op:?}: {rows:?}");
            }
        }
        assert!(looks.iter().all(|n| *n > 1000), "{looks:?}");
    }

    /// The one walk of the line says of each parked step what asking for it
    /// alone would: whether nothing is in its way.
    #[test]
    fn the_look_at_all_of_them_says_what_each_would_be_told() {
        let mut seed = 7u64;
        let mut draw = |n: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % n
        };
        for _ in 0..3000 {
            let mut m = Map::new();
            let mosts = [None, Some(1), Some(2), Some(3)];
            let of = [mosts[draw(4) as usize], mosts[draw(4) as usize], None];
            let n = 2 + draw(9);
            for r in 0..n {
                let mut on: Vec<Want> = vec![];
                for (slot, most) in ["a", "b", "c"].iter().zip(of) {
                    if draw(2) == 0 {
                        on.push(want(slot, draw(2) == 0, most));
                    }
                }
                // Or any of a few of another lock, or one of those.
                let few = &["d", "e", "f"][draw(3) as usize..];
                match draw(4) {
                    0 => on = vec![any(few, Some(2))],
                    1 => on = vec![want(few[0], false, Some(2))],
                    _ => {}
                }
                if !on.is_empty() {
                    // Some names have lapsed by the time they are looked at.
                    let next = Some(if draw(5) == 0 { 50 } else { 500 });
                    take(&mut m, &format!("r{r}"), "r", "w", &on, next, r);
                }
            }
            let_go(&mut m, &format!("r{}", draw(n)));
            let ids: Vec<String> = (0..n + 1)
                .filter(|_| draw(4) != 0)
                .map(|r| format!("r{r}"))
                .collect();
            let waiting = part(&mut m, "waiting").clone();
            let each: Vec<&String> = ids
                .iter()
                .filter(|id| {
                    let Some(t) = list(&waiting).iter().find(|t| t["id"] == id.as_str()) else {
                        return true;
                    };
                    let on: Vec<Want> = list(&t["on"])
                        .iter()
                        .map(|o| Want {
                            among: list(&o[3])
                                .iter()
                                .map(|s| s.as_str().unwrap().to_string())
                                .collect(),
                            ..want(o[0].as_str().unwrap(), o[1] == true, o[2].as_i64())
                        })
                        .collect();
                    in_the_way(&m["locks"], id, &on, 100).is_ok()
                })
                .collect();
            let said = ready(&mut m, &ids, 900, 100);
            assert_eq!(said, json!(each), "{}", json!(m));
        }
    }

    /// Any of several: the one that the fewest hold, then the one given out
    /// longest ago, never more than there is room for, and nobody is passed
    /// by one who came later.
    #[test]
    fn one_of_several_is_given_to_whoever_asks() {
        let mut m = Map::new();
        let team = [any(&["ana", "ben", "cy"], Some(2))];
        let gets = |m: &mut Map<String, Value>, r: &str, on: &[Want]| {
            let got = take(m, r, r, "w", on, Some(900), 1);
            got["slots"][0].as_str().unwrap_or("-").to_string()
        };
        let first: Vec<String> = ["r1", "r2", "r3", "r4"]
            .iter()
            .map(|r| gets(&mut m, r, &team))
            .collect();
        assert_eq!(first, ["ana", "ben", "cy", "ana"]);
        // Asked again, it is told what it holds.
        assert_eq!(gets(&mut m, "r3", &team), "cy");
        // Ana has two; Ben has none left, and Cy one.
        let_go(&mut m, "r2");
        assert_eq!(gets(&mut m, "r5", &team), "ben");
        assert_eq!(gets(&mut m, "r6", &team), "cy", "given out before Ben");
        assert_eq!(gets(&mut m, "r7", &team), "ben");
        // All are full. The next stands in line, and one who asks for Cy
        // alone behind it.
        assert_eq!(gets(&mut m, "r8", &team), "-");
        let cy = [want("cy", false, Some(2))];
        assert!(!ask(&mut m, "r9", &cy, 2));
        assert_eq!(go(&mut m, "r3", 3)["next"], json!(["r8"]));
        assert!(!ask(&mut m, "r9", &cy, 3), "r8 is before it");
        assert_eq!(gets(&mut m, "r8", &team), "cy");
        assert_eq!(go(&mut m, "r1", 4)["next"], json!([]));
        assert_eq!(gets(&mut m, "r10", &team), "ana", "r9 wants only Cy");
        assert_eq!(go(&mut m, "r6", 5)["next"], json!(["r9"]));
        // They are alike again once nobody holds any: in turn from there.
        for r in 1..=10 {
            let_go(&mut m, &format!("r{r}"));
        }
        let turns: Vec<String> = (20..26)
            .map(|r| {
                let r = format!("r{r}");
                let got = gets(&mut m, &r, &team);
                let_go(&mut m, &r);
                got
            })
            .collect();
        assert_eq!(turns, ["ben", "cy", "ana", "ben", "cy", "ana"]);
    }

    /// A server says for a step that it was done at a moment: what the step
    /// took again since is not taken from under it.
    #[test]
    fn what_was_taken_again_is_not_let_go_of() {
        let mut m = Map::new();
        let asks = |fresh| Lop::Take {
            id: "r1".into(),
            run: "r1".into(),
            by: "w".into(),
            on: vec![want("a", false, None)],
            next: None,
            fresh,
        };
        let done = Lop::Done {
            id: "r1".into(),
            at: 10,
        };
        run(&mut m, &asks(true), 5);
        // Played again after a crash, inside the block it had begun.
        assert_eq!(run(&mut m, &asks(false), 20)["again"], true);
        assert_eq!(run(&mut m, &done, 21)["released"], 1);
        run(&mut m, &asks(true), 5);
        // Another round of the step, and nobody had let go of the first.
        assert_eq!(run(&mut m, &asks(true), 20)["again"], true);
        assert_eq!(run(&mut m, &done, 21)["released"], 0);
        run(&mut m, &Lop::Go { id: "r1".into() }, 22);
        assert_eq!(m["locks"], json!({"held": {}, "waiting": []}));
    }

    /// A person frees one of the two locks of a run that died: played again,
    /// it does not find itself in the way.
    #[test]
    fn a_step_never_waits_for_itself() {
        let mut m = Map::new();
        let both = [want("a", false, None), want("b", false, None)];
        assert!(ask(&mut m, "r1", &both, 0));
        freed(&mut m, "a");
        assert!(!ask(&mut m, "r2", &both, 1), "r1 has b still");
        let_go(&mut m, "r2");
        assert!(ask(&mut m, "r1", &both, 2));
        // Somebody else took what was freed: it waits holding neither.
        freed(&mut m, "a");
        let a = [want("a", false, None)];
        assert!(ask(&mut m, "r2", &a, 3));
        assert!(!ask(&mut m, "r1", &both, 4));
        assert!(m["locks"]["held"]["b"].is_null());
    }

    #[test]
    fn one_that_died_waiting_holds_nobody_back() {
        let mut m = Map::new();
        let a = [want("a", false, None)];
        assert!(ask(&mut m, "r1", &a, 0));
        assert!(!ask(&mut m, "dead", &a, 1));
        let_go(&mut m, "r1");
        assert!(!ask(&mut m, "r2", &a, 2));
        assert!(ask(&mut m, "r2", &a, 2 + LOOKING));
    }

    #[test]
    fn readers_share_and_do_not_pass_a_writer() {
        let mut m = Map::new();
        let (read, write) = ([want("p", true, None)], [want("p", false, None)]);
        assert!(ask(&mut m, "r1", &read, 0));
        assert!(ask(&mut m, "r2", &read, 0));
        assert!(!ask(&mut m, "w", &write, 1));
        assert!(!ask(&mut m, "r3", &read, 2), "the writer came first");
        let_go(&mut m, "r1");
        assert!(!ask(&mut m, "w", &write, 3));
        let_go(&mut m, "r2");
        assert!(ask(&mut m, "w", &write, 4));
        assert!(!ask(&mut m, "r3", &read, 5));
        let_go(&mut m, "w");
        assert!(ask(&mut m, "r3", &read, 6));
    }

    #[test]
    fn at_most_so_many() {
        let mut m = Map::new();
        let gpu = [want("gpu", false, Some(2))];
        assert!(ask(&mut m, "r1", &gpu, 0));
        assert!(ask(&mut m, "r2", &gpu, 0));
        assert!(!ask(&mut m, "r3", &gpu, 1));
        assert!(!ask(&mut m, "r4", &gpu, 2));
        let_go(&mut m, "r1");
        assert!(!ask(&mut m, "r4", &gpu, 3), "one place, and r3 came first");
        assert!(ask(&mut m, "r3", &gpu, 4));
        let_go(&mut m, "r2");
        assert!(ask(&mut m, "r4", &gpu, 5));
    }

    /// All of it or none; and who waits for one of two does not keep the
    /// other from those it is free for, or a ring would close: r2 holds `b`
    /// and wants `c`, `both` came first for `c` and waits for `a`, whose
    /// holder waits for `b`.
    #[test]
    fn who_waits_for_two_holds_neither_back() {
        let mut m = Map::new();
        let one = |s: &str| [want(s, false, None)];
        assert!(ask(&mut m, "r1", &one("a"), 0));
        assert!(ask(&mut m, "r2", &one("b"), 0));
        let both = [want("a", false, None), want("c", false, None)];
        assert!(!ask(&mut m, "both", &both, 1));
        assert!(!ask(&mut m, "r1-b", &one("b"), 2));
        assert!(ask(&mut m, "r2-c", &one("c"), 3), "`c` is free");
        for id in ["r2-c", "r2"] {
            let_go(&mut m, id);
        }
        assert!(ask(&mut m, "r1-b", &one("b"), 4));
        for id in ["r1-b", "r1"] {
            let_go(&mut m, id);
        }
        assert!(ask(&mut m, "both", &both, 5));
        assert!(!ask(&mut m, "r3", &one("c"), 6));
    }

    #[test]
    fn a_look_that_changes_nothing_writes_nothing() {
        let mut m = Map::new();
        let a = [want("a", false, None)];
        ask(&mut m, "r1", &a, 0);
        ask(&mut m, "r2", &a, 0);
        let was = m.clone();
        ask(&mut m, "r2", &a, 100);
        assert_eq!(was, m);
        ask(&mut m, "r2", &a, LOOKING - 1000);
        assert_ne!(was, m, "its place is kept");
    }
}
