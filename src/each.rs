//! What a method that is given `x => …` does with each item: `.map`,
//! `.filter`, `.sort_by` and the like.
//!
//! The method does not work out the expression itself: the stack does
//! (`stackless`), one item after the other, and hands back what each gave.
//! So a method inside a method's expression, an `fn` that calls itself in
//! one, and a chain of methods as long as it may be, are entries on a list
//! like the rest, and take nothing of the engine's own stack.

use crate::ast::{Expr, File};
use crate::expr::{boolean, by_key};
use crate::shared::{same, Fields, List, Object, Val};
use std::sync::Arc;

/// A method that asks something of each item, and where it stands.
pub(crate) struct Each<'a> {
    method: &'a str,
    /// What it asks of each.
    pub of: &'a Expr,
    over: Over,
    /// The item in hand, counted from 0.
    at: usize,
    made: Made,
}

enum Over {
    Items(List),
    Entries(Arc<Object>),
}

/// What is made of the items gone through.
enum Made {
    /// The answer, as it is unless an item says otherwise.
    Answer(Val),
    Count(i64),
    Items(Vec<Val>),
    /// The items a condition keeps, and the others.
    Halves(Vec<Val>, Vec<Val>),
    /// The items under what they gave.
    Groups(Vec<(Val, Vec<Val>)>),
    /// What was given so far, and the first item that gave it.
    Firsts(Vec<Val>, Vec<Val>),
    /// What each item gave, with the item.
    Keyed(Vec<(Val, Val)>),
    Entries(Fields),
}

/// The methods of a list that take what each item gives.
pub(crate) const METHODS: [&str; 20] = [
    "all",
    "any",
    "count",
    "filter",
    "filter_map",
    "find",
    "flat_map",
    "group_by",
    "map",
    "map_values",
    "max_by",
    "min_by",
    "partition",
    "position",
    "skip_while",
    "sort_by",
    "sum_by",
    "take_while",
    "to_map",
    "unique_by",
];

impl<'a> Each<'a> {
    /// The method, about to begin; an error where it takes no `x => …`, or
    /// where what it is asked of has no items.
    pub fn of(method: &'a str, of: &'a Expr, asked: Val) -> Result<Each<'a>, String> {
        let over = match asked {
            _ if !METHODS.contains(&method) => return Err(takes_none(method)),
            Val::Object(o) if matches!(method, "map_values" | "filter") => Over::Entries(o),
            _ if method == "map_values" => return Err(takes_none(method)),
            Val::List(l) => Over::Items(l),
            _ => return Err(format!("`.{method}` needs a list")),
        };
        let made = match (method, &over) {
            ("all", _) => Made::Answer(Val::Bool(true)),
            ("any", _) => Made::Answer(Val::Bool(false)),
            ("find" | "position", _) => Made::Answer(Val::Null),
            ("take_while", Over::Items(l)) => Made::Answer(Val::List(l.clone())),
            ("skip_while", _) => Made::Answer(Val::List(List::default())),
            ("count", _) => Made::Count(0),
            ("to_map" | "map_values", _) | ("filter", Over::Entries(_)) => {
                Made::Entries(Fields::new())
            }
            ("map" | "filter" | "flat_map" | "filter_map", _) => Made::Items(vec![]),
            ("partition", _) => Made::Halves(vec![], vec![]),
            ("group_by", _) => Made::Groups(vec![]),
            ("unique_by", _) => Made::Firsts(vec![], vec![]),
            _ => Made::Keyed(vec![]),
        };
        Ok(Each {
            method,
            of,
            over,
            at: 0,
            made,
        })
    }

    /// What the expression is given for the item in hand: the item, or of a
    /// map the value, with its key where a condition reads both. None once
    /// they have all been gone through.
    pub fn given(&self) -> Option<Val> {
        match &self.over {
            Over::Items(l) => l.get(self.at).cloned(),
            Over::Entries(o) => {
                let (k, v) = o.fields().get_index(self.at)?;
                Some(match self.method {
                    "filter" => Val::from(vec![Val::from(k.as_str()), v.clone()]),
                    _ => v.clone(),
                })
            }
        }
    }

    /// Takes what the expression gave for the item in hand, and goes to the
    /// next. False when no other needs to be asked.
    pub fn take(&mut self, gave: Val, file: &File) -> Result<bool, String> {
        let at = self.at;
        self.at += 1;
        let holds = |v: Val| boolean(v, "the condition");
        let list = match &self.over {
            Over::Items(l) => l,
            Over::Entries(o) => {
                if let (Some((k, v)), Made::Entries(out)) =
                    (o.fields().get_index(at), &mut self.made)
                {
                    if self.method == "map_values" {
                        out.insert(k.clone(), gave);
                    } else if holds(gave)? {
                        out.insert(k.clone(), v.clone());
                    }
                }
                return Ok(true);
            }
        };
        let item = || list.get(at).cloned().unwrap_or_default();
        match (&mut self.made, self.method) {
            (Made::Answer(answer), method) => {
                let held = holds(gave)?;
                // The first item that settles it.
                let settled = match method {
                    "all" if !held => Val::Bool(false),
                    "any" if held => Val::Bool(true),
                    "find" if held => item(),
                    "position" if held => Val::from(at + 1),
                    "take_while" if !held => Val::List(list.part(0, at)),
                    "skip_while" if !held => Val::List(list.part(at, usize::MAX)),
                    _ => return Ok(true),
                };
                *answer = settled;
                return Ok(false);
            }
            (Made::Count(n), _) => *n += i64::from(holds(gave)?),
            (Made::Items(out), "map") => out.push(gave),
            (Made::Items(out), "flat_map") => match gave {
                Val::List(more) => out.extend(more.iter().cloned()),
                other => return Err(format!("`.flat_map` makes lists, and was given {other}")),
            },
            (Made::Items(out), "filter_map") => {
                if !gave.is_null() {
                    out.push(gave);
                }
            }
            (Made::Items(out), _) => {
                if holds(gave)? {
                    out.push(item());
                }
            }
            (Made::Halves(kept, rest), _) => {
                if holds(gave)? {
                    kept.push(item());
                } else {
                    rest.push(item());
                }
            }
            (Made::Groups(groups), _) => {
                match groups.iter_mut().find(|(k, _)| same(k, &gave, file)) {
                    Some((_, group)) => group.push(item()),
                    None => groups.push((gave, vec![item()])),
                }
            }
            (Made::Firsts(seen, out), _) => {
                if !seen.iter().any(|k| same(k, &gave, file)) {
                    seen.push(gave);
                    out.push(item());
                }
            }
            (Made::Keyed(keyed), _) => keyed.push((gave, item())),
            (Made::Entries(out), _) => match gave {
                Val::Text(k) => {
                    out.insert(k.to_string(), item());
                }
                other => {
                    return Err(format!(
                        "`.to_map` takes a text for each item's key, and was given {}",
                        crate::expr::brief(&other)
                    ))
                }
            },
        }
        Ok(true)
    }

    /// What the method gives, once the items have been gone through.
    pub fn finish(self) -> Result<Val, String> {
        Ok(match self.made {
            Made::Answer(v) => v,
            Made::Count(n) => Val::from(n),
            Made::Items(out) | Made::Firsts(_, out) => Val::from(out),
            Made::Halves(kept, rest) => Val::from(vec![Val::from(kept), Val::from(rest)]),
            Made::Groups(groups) => Val::List(
                groups
                    .into_iter()
                    .map(|(k, g)| Val::from(vec![k, Val::from(g)]))
                    .collect(),
            ),
            Made::Keyed(keyed) => by_key(self.method, keyed)?,
            Made::Entries(out) => Val::object(out),
        })
    }
}

pub(crate) fn takes_none(method: &str) -> String {
    format!("`.{method}` takes no `x => ...`")
}
