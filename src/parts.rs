//! Parts of a value kept as JSON: taking some of them out, and saying what
//! changed in them, so that a change of one subject among many thousands
//! reads and writes that subject alone (`board::FileBoard`).
//!
//! A part is named by its path, `["notes", "account(\"ana\")"]`. `results` is
//! not an object but the list of `[key, answer]` the store remembers: the
//! path `["results", key]` names the answer given under that key.
//!
//! A change is
//!
//! ```text
//! { "set": [[path, value], ...], "new": [[path, empty], ...], "cut": [path, ...],
//!   "did": [[key, answer]], "line": [[path, {"cut": [id, ...], "put": [one, ...]}]],
//!   "values": {metric: value}, "applied": key }
//! ```
//!
//! whose first five speak of what is `kept`, and the last two of the figures
//! of the board. What is `new` is only put where there is nothing. A `line` is
//! a list of those that wait, each with its `id`: one that is `put` stands
//! where it stood, or at the end.

use crate::rows::Rows;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

/// The path of a part, from the top.
pub type Part = Vec<String>;

/// A part, from its words.
pub fn part(path: &[&str]) -> Part {
    path.iter().map(|w| w.to_string()).collect()
}

/// A value that holds these parts of `all` and nothing else. The other
/// sections are there and empty: one that was missing would be begun anew by
/// whoever changes the value, and that would be a change that empties it.
pub fn taken(all: &Value, parts: &[Part]) -> Value {
    let Some(sections) = all.as_object() else {
        return all.clone();
    };
    let mut out = json!({});
    for (name, v) in sections {
        out[name] = match v {
            Value::Object(_) => json!({}),
            Value::Array(_) => json!([]),
            other => other.clone(),
        };
    }
    for p in parts {
        take(all, &mut out, p);
    }
    out
}

fn take(from: &Value, to: &mut Value, path: &[String]) {
    let Some((name, rest)) = path.split_first() else {
        return;
    };
    let Some(v) = from.get(name) else { return };
    if rest.is_empty() {
        to[name] = v.clone();
        return;
    }
    if let Some(list) = v.as_array() {
        // `results`: the one kept under this key.
        let one = list.iter().filter(|e| e[0] == rest[0].as_str()).cloned();
        to[name] = one.collect();
        return;
    }
    if to.get(name).is_none() {
        to[name] = json!({});
    }
    take(v, &mut to[name], rest);
}

/// What was changed, from one value to the other; none where nothing was.
pub fn change(before: &Value, after: &Value) -> Option<Value> {
    let (mut set, mut new, mut cut, mut did) = (vec![], vec![], vec![], vec![]);
    let mut line = vec![];
    let none = json!({});
    let was = if before.is_null() { &none } else { before };
    if !after.is_null() {
        differ(
            was,
            after,
            &mut vec![],
            &mut [&mut set, &mut new, &mut cut, &mut did, &mut line],
        );
    }
    let mut out = Map::new();
    let all = [
        ("set", set),
        ("new", new),
        ("cut", cut),
        ("did", did),
        ("line", line),
    ];
    for (name, all) in all {
        if !all.is_empty() {
            out.insert(name.into(), Value::Array(all));
        }
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

fn differ(was: &Value, is: &Value, path: &mut Part, into: &mut [&mut Vec<Value>; 5]) {
    let [set, new, cut, did, line] = into;
    match (was, is) {
        (Value::Object(a), Value::Object(b)) => {
            for name in a.keys().filter(|k| !b.contains_key(*k)) {
                path.push(name.clone());
                cut.push(json!(path));
                path.pop();
            }
            for (name, v) in b {
                path.push(name.clone());
                match a.get(name) {
                    Some(w) => differ(w, v, path, &mut [set, new, cut, did, line]),
                    // Begun, and empty: it may be there, not having been named.
                    None if *v == json!({}) || *v == json!([]) => new.push(json!([path, v])),
                    None => set.push(json!([path, v])),
                }
                path.pop();
            }
        }
        // Answers are added at the end of their list.
        (Value::Array(a), Value::Array(b))
            if path.len() == 1 && path[0] == "results" && b.starts_with(a) =>
        {
            did.extend(b[a.len()..].iter().cloned())
        }
        _ if was == is => {}
        (Value::Array(a), Value::Array(b)) if *path == WAITING => match in_line(a, b) {
            Some(change) => line.push(json!([path, change])),
            None => set.push(json!([path, is])),
        },
        _ => set.push(json!([path, is])),
    }
}

/// Where those that wait for a lock stand in line (`lock.rs`).
const WAITING: [&str; 2] = ["locks", "waiting"];

/// What was changed in a line; none where it is told whole: they stand in
/// another order, or two of them have one id.
fn in_line(a: &[Value], b: &[Value]) -> Option<Value> {
    let id = |t: &Value| t["id"].as_str().map(String::from);
    let was: Vec<String> = a.iter().map(id).collect::<Option<_>>()?;
    let is: Vec<String> = b.iter().map(id).collect::<Option<_>>()?;
    let now: HashSet<&String> = is.iter().collect();
    let stood: HashMap<&String, &Value> = was.iter().zip(a).collect();
    if now.len() < is.len() || stood.len() < was.len() {
        return None;
    }
    // Those that stay, in the order they stood, then the new ones.
    let stay = was.iter().filter(|i| now.contains(i));
    let new = is.iter().filter(|i| !stood.contains_key(i));
    if !stay.chain(new).eq(is.iter()) {
        return None;
    }
    let cut: Vec<&String> = was.iter().filter(|i| !now.contains(i)).collect();
    let put = is.iter().zip(b).filter(|(i, t)| stood.get(i) != Some(t));
    Some(json!({"cut": cut, "put": put.map(|(_, t)| t).collect::<Vec<_>>()}))
}

/// The `line` of a change: these leave the line for the locks, and those are
/// put in it, each in its own place or at the end.
pub fn in_the_line(cut: &[&str], put: &[Value]) -> Value {
    json!([[WAITING, {"cut": cut, "put": put}]])
}

/// How many answers the store remembers having given, and how many posts.
const RESULTS: usize = 20_000;
const APPLIED: usize = 20_000;

/// Makes a change in a board, `{values, applied, kept}`, and in the table of
/// its locks that is kept beside it.
pub fn carry_out(board: &mut Value, rows: &mut Rows, change: &Value) {
    for (metric, v) in change["values"].as_object().into_iter().flatten() {
        board["values"][metric] = v.clone();
    }
    if change["applied"].is_string() {
        // The keys only guard a step played again soon after. Kept for ever,
        // they would grow with every post ever made.
        add(&mut board["applied"], &change["applied"], APPLIED);
    }
    let paths = |name: &str| change[name].as_array().into_iter().flatten();
    if ["set", "new", "cut", "did", "line"]
        .iter()
        .any(|n| change[*n].is_array())
        && !board["kept"].is_object()
    {
        board["kept"] = json!({});
    }
    let kept = &mut board["kept"];
    // Whether the table is to be made anew: something of the locks was
    // written another way than runs write it.
    let mut anew = false;
    let mut follow = |kept: &Value, path: &Value, is: &Value| {
        let path = path.as_array().map(Vec::as_slice).unwrap_or(&[]);
        match path {
            [top, held, slot] if *top == "locks" && *held == "held" => {
                let slot = slot.as_str().unwrap_or("");
                rows.held(slot, &kept["locks"]["held"][slot], is);
            }
            _ => anew |= path.first().is_some_and(|top| top == "locks"),
        }
    };
    for path in paths("cut") {
        follow(kept, path, &Value::Null);
        let Some((last, up)) = path.as_array().and_then(|p| p.split_last()) else {
            continue;
        };
        let mut at = Some(&mut *kept);
        for name in up {
            at = at.and_then(|v| v.get_mut(name.as_str().unwrap_or("")));
        }
        if let Some(o) = at.and_then(Value::as_object_mut) {
            o.remove(last.as_str().unwrap_or(""));
        }
    }
    for name in ["new", "set"] {
        for one in paths(name) {
            match name {
                "set" => follow(kept, &one[0], &one[1]),
                // Put only where there is nothing: seen by its first word.
                _ => follow(kept, &json!([one[0][0]]), &Value::Null),
            }
            let mut at = &mut *kept;
            for name in one[0].as_array().into_iter().flatten() {
                if !at.is_object() {
                    *at = json!({});
                }
                at = &mut at[name.as_str().unwrap_or("")];
            }
            if name == "set" || at.is_null() {
                *at = one[1].clone();
            }
        }
    }
    if anew {
        *rows = Rows::of(kept);
    }
    for one in paths("line") {
        let mut at = &mut *kept;
        for name in one[0].as_array().into_iter().flatten() {
            at = &mut at[name.as_str().unwrap_or("")];
        }
        if !at.is_array() {
            *at = json!([]);
        }
        let line = at.as_array_mut().expect("a list");
        let many = |name: &str| one[1][name].as_array().map(Vec::as_slice).unwrap_or(&[]);
        let (cut, put) = (many("cut"), many("put"));
        // One by one, or, where there are many, all in one walk.
        if cut.len() + put.len() <= 8 {
            cut.iter()
                .filter_map(Value::as_str)
                .for_each(|id| rows.leaves(line, id));
            put.iter().for_each(|t| rows.stands(line, t));
            continue;
        }
        let cut: HashSet<_> = cut.iter().map(Value::as_str).collect();
        line.retain(|t| !cut.contains(&t["id"].as_str()));
        let id = |t: &Value| t["id"].as_str().unwrap_or("").to_string();
        let mut at: HashMap<String, usize> = HashMap::new();
        for (i, t) in line.iter().enumerate() {
            at.entry(id(t)).or_insert(i);
        }
        for t in put {
            let i = *at.entry(id(t)).or_insert(line.len());
            match line.get_mut(i) {
                Some(stands) => *stands = t.clone(),
                None => line.push(t.clone()),
            }
        }
        *rows = Rows::of(kept);
    }
    for one in paths("did") {
        add(&mut kept["results"], one, RESULTS);
    }
}

fn add(list: &mut Value, one: &Value, most: usize) {
    if !list.is_array() {
        *list = json!([]);
    }
    let l = list.as_array_mut().expect("a list");
    l.push(one.clone());
    if l.len() > most {
        l.drain(..l.len() - most);
    }
}

/// Whether two sections hold the same, but for the parts that hold nothing:
/// a part that is not there and an empty one are one to every reader.
#[cfg(debug_assertions)]
pub fn same(a: &Value, b: &Value) -> bool {
    let empty = |v: &Value| match v {
        Value::Null => true,
        Value::Object(o) => o.is_empty(),
        Value::Array(l) => l.is_empty(),
        _ => false,
    };
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            x.iter()
                .all(|(k, v)| y.get(k).map_or(empty(v), |w| same(v, w)))
                && y.iter().all(|(k, w)| x.contains_key(k) || empty(w))
        }
        _ => a == b || (empty(a) && empty(b)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table of the locks says what the board does, after each change.
    fn carry(b: &mut Value, change: &Value) {
        let mut rows = Rows::of(&b["kept"]);
        carry_out(b, &mut rows, change);
        #[cfg(debug_assertions)]
        assert!(rows.right(&b["kept"]), "{change}: {rows:?}");
    }

    fn board() -> Value {
        json!({"values": {}, "applied": [], "kept": {
            "notes": {"a": {"n": {"value": 1}}, "b": {"n": {"value": 2}}},
            "queues": {"q": {"next": 3, "items": {"x": {"s": 1}, "y": {"s": 2}}}},
            "memory": {}, "results": [["k1", 1], ["k2", 2]]}})
    }

    /// A change made in some parts is the same change in the whole.
    fn through(parts: &[Part], f: impl Fn(&mut Value)) -> Value {
        let mut b = board();
        let small = taken(&b["kept"], parts);
        let mut after = small.clone();
        f(&mut after);
        let mut whole = b["kept"].clone();
        f(&mut whole);
        if let Some(c) = change(&small, &after) {
            // As it comes back from the disk.
            let c: Value = serde_json::from_str(&c.to_string()).unwrap();
            carry(&mut b, &c);
        }
        assert_eq!(b["kept"], whole);
        b
    }

    /// A line is told by who left it, who changed and who came; and whole
    /// where they stand in another order.
    #[test]
    fn a_line_is_told_by_who_came_and_who_left() {
        let line = |ids: &[(&str, u64)]| {
            let all = ids.iter().map(|(id, n)| json!({"id": id, "next": n}));
            json!({"locks": {"held": {}, "waiting": all.collect::<Vec<_>>()}})
        };
        let was = line(&[("a", 1), ("b", 1), ("c", 1)]);
        for (is, told) in [
            (line(&[("a", 1), ("b", 5), ("c", 1)]), true),
            (line(&[("b", 1), ("c", 1), ("d", 2), ("e", 2)]), true),
            (line(&[]), true),
            (line(&[("c", 1), ("a", 1), ("b", 1)]), false),
            (line(&[("d", 1), ("a", 1), ("b", 1), ("c", 1)]), false),
        ] {
            let c = change(&was, &is).unwrap();
            assert_eq!(c["line"].is_array(), told, "{c}");
            let mut b = json!({"values": {}, "applied": [], "kept": was});
            carry(&mut b, &c);
            assert_eq!(b["kept"], is, "{c}");
        }
    }

    #[test]
    fn a_part_is_changed_and_the_rest_stands() {
        through(&[part(&["notes", "a"])], |k| {
            k["notes"]["a"]["n"] = json!({"value": 9})
        });
        through(&[part(&["notes", "c"])], |k| {
            k["notes"]["c"] = json!({"n": 1})
        });
        through(&[part(&["queues", "q", "items", "x"])], |k| {
            k["queues"]["q"]["items"]
                .as_object_mut()
                .unwrap()
                .remove("x");
        });
        // A section that was not named, begun as `section` does.
        through(&[part(&["memory", "m", "s"])], |k| {
            for s in ["notes", "queues", "memory"] {
                k.as_object_mut()
                    .unwrap()
                    .entry(s)
                    .or_insert_with(|| json!({}));
            }
            k["memory"]["m"] = json!({"s": 1});
        });
        // And one of a part that was not named whole.
        through(&[part(&["queues", "q", "next"])], |k| {
            let q = k["queues"]["q"].as_object_mut().unwrap();
            q.entry("items").or_insert_with(|| json!({}));
            q["next"] = json!(4);
        });
        through(&[part(&["results", "k3"])], |k| {
            k["results"].as_array_mut().unwrap().push(json!(["k3", 3]))
        });
    }

    #[test]
    fn what_is_taken_out_is_what_was_named() {
        let b = board();
        let t = taken(
            &b["kept"],
            &[part(&["results", "k2"]), part(&["queues", "q", "next"])],
        );
        assert_eq!(
            t,
            json!({"notes": {}, "queues": {"q": {"next": 3}}, "memory": {}, "results": [["k2", 2]]})
        );
        assert_eq!(change(&t, &t), None);
        assert_eq!(taken(&Value::Null, &[part(&["a"])]), Value::Null);
    }

    #[test]
    fn the_lists_that_guard_a_step_played_again_do_not_grow_for_ever() {
        let mut b = board();
        for i in 0..RESULTS + 5 {
            carry(
                &mut b,
                &json!({"did": [[format!("n{i}"), i]], "applied": format!("p{i}")}),
            );
        }
        let r = b["kept"]["results"].as_array().unwrap();
        assert_eq!((r.len(), &r[0][0]), (RESULTS, &json!("n5")));
        assert_eq!(b["applied"].as_array().unwrap().len(), APPLIED);
    }
}
