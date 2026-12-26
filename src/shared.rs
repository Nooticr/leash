//! The values an evaluation works with: shared, never copied.
//!
//! An `fn` that walks a list hands the list to itself at each call. Were a
//! name read a copy of its value, a walk down ten thousand items would copy
//! fifty million. Here a value that holds others is counted, not copied, and
//! no value is ever changed once made, so that whoever has it can keep it:
//!
//! - a **text** and a **record** are shared whole; a field read out of a
//!   record is the field, not a copy of it;
//! - a **list** is a balanced tree of short runs of items ([`List`]).
//!   `xs.skip(1)` is the same tree read from its second item, and `xs + [x]`,
//!   `[x] + xs`, `xs + ys` make the few nodes that differ and share the rest;
//! - a list or a record remembers the **types it was held to** ([`Held`]). A
//!   call holds each value to the type of its input; one that was already
//!   held to it, or is made of parts that were, is not read again.
//!
//! Values come in from the run ([`serde_json::Value`]) and go back to it at
//! the edges of an evaluation, where they are copied once.
//!
//! Nothing here goes by the engine's own recursion where a program decides
//! how deep a value is: a chain of a hundred thousand cells is compared, held
//! to its type and given up by lists of what is left to do.

use crate::ast::{File, Type, TypeDecl, Variant};
use indexmap::IndexMap;
use serde_json::{Map, Number, Value};
use std::borrow::Cow;
use std::sync::{Arc, Mutex, OnceLock};

/// How many items a run of a list holds at most.
const RUN: usize = 32;

/// How many values may be inside one another in what leaves an evaluation (a
/// chain of so many cells). Inside one there is no such limit. Outside, the
/// engine writes a value, reads it and gives it up by its own recursion,
/// which a server's thread has room for to about three thousand: past that
/// the process would end, and every run in it.
const NESTED: u32 = 2_000;

/// How much room a value may take, in bytes, near enough. Inside an evaluation
/// what stands in many places is held once, so that a record made of two of
/// the one before, forty times over, takes no room: written out it would take
/// more than there is, and the process would end, and every run in it.
pub(crate) const ROOM: u64 = 1 << 29;

/// What one value takes, whatever it is.
const ONE: u64 = 32;

/// Past this, a value is given up by a list of what is left, not by the
/// recursion Rust would do.
const SHALLOW: u32 = 64;

pub(crate) type Fields = IndexMap<String, Val>;

#[derive(Clone, Default)]
pub(crate) enum Val {
    #[default]
    Null,
    Bool(bool),
    Num(Number),
    Text(Arc<String>),
    List(List),
    Object(Arc<Object>),
}

/// The types a value was found to be of. Two are kept: a list is most often
/// read as one, now and then as two (`List<Int>` and `List<Int?>`).
#[derive(Default)]
struct Held([OnceLock<Arc<Type>>; 2]);

impl Held {
    fn has(&self, t: &Type) -> bool {
        self.0
            .iter()
            .any(|s| s.get().is_some_and(|known| **known == *t))
    }

    fn add(&self, t: &Arc<Type>) {
        if !self.has(t) {
            let _ = self.0.iter().find(|s| s.set(t.clone()).is_ok());
        }
    }
}

/// A record, a shape of an `enum`, a map: names, each with its value.
pub(crate) struct Object {
    fields: Fields,
    nested: u32,
    /// The room it takes once written out.
    room: u64,
    held: Held,
}

impl Object {
    pub fn get(&self, name: &str) -> Option<&Val> {
        self.fields.get(name)
    }

    pub fn fields(&self) -> &Fields {
        &self.fields
    }

    pub fn len(&self) -> usize {
        self.fields.len()
    }

    /// What stands under a name, put in or taken out. It is another value
    /// from then on: what it was found to be of does not hold any more.
    fn put(&mut self, name: &str, v: Option<Val>) -> Option<Val> {
        let takes = |v: &Val| v.room() + name.len() as u64 + ONE;
        self.held = Held::default();
        let (new, deep) = v
            .as_ref()
            .map_or((0, 0), |v| (takes(v), 1 + Val::nested(v)));
        let old = match (v, self.fields.get_mut(name)) {
            (Some(v), Some(place)) => Some(std::mem::replace(place, v)),
            (Some(v), None) => self.fields.insert(name.to_string(), v),
            (None, _) => self.fields.shift_remove(name),
        };
        self.nested = self.nested.max(deep);
        self.room = self.room.saturating_add(new);
        if let Some(old) = &old {
            self.room = self.room.saturating_sub(takes(old));
        }
        old
    }

    /// Whether it is an agent as a value: a name, and what it is given.
    fn is_agent(&self) -> bool {
        self.fields.contains_key("agent")
            && self.fields.keys().all(|k| k == "agent" || k == "given")
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        if self.nested > SHALLOW {
            give_up(std::mem::take(&mut self.fields).into_values().collect());
        }
    }
}

/// A list: a part of a tree, from an item on, so many of them. The part is
/// never less than half of the tree, so that a short list does not keep a
/// long one alive.
#[derive(Clone, Default)]
pub(crate) struct List {
    root: Option<Arc<Node>>,
    from: usize,
    len: usize,
}

struct Node {
    len: usize,
    height: u8,
    nested: u32,
    room: u64,
    /// What every item under it was held to.
    held: Held,
    kind: Kind,
}

enum Kind {
    Run(Vec<Val>),
    /// Two trees end to end, whose heights differ by one at most.
    Fork(Arc<Node>, Arc<Node>),
}

impl Drop for Node {
    fn drop(&mut self) {
        if self.nested > SHALLOW {
            if let Kind::Run(items) = &mut self.kind {
                give_up(std::mem::take(items));
            }
        }
    }
}

/// Gives up values nobody else has, however deep they go.
fn give_up(mut left: Vec<Val>) {
    fn items(n: Arc<Node>, left: &mut Vec<Val>) {
        if let Some(mut n) = Arc::into_inner(n) {
            match std::mem::replace(&mut n.kind, Kind::Run(vec![])) {
                Kind::Run(items) => left.extend(items),
                Kind::Fork(a, b) => {
                    items(a, left);
                    items(b, left);
                }
            }
        }
    }
    while let Some(v) = left.pop() {
        match v {
            Val::Object(o) => {
                if let Some(mut o) = Arc::into_inner(o) {
                    left.extend(std::mem::take(&mut o.fields).into_values());
                }
            }
            Val::List(l) => {
                if let Some(root) = l.root {
                    items(root, &mut left);
                }
            }
            _ => {}
        }
    }
}

impl Node {
    fn run(items: Vec<Val>) -> Arc<Node> {
        Arc::new(Node {
            len: items.len(),
            height: 0,
            nested: 1 + items.iter().map(Val::nested).max().unwrap_or(0),
            room: items.iter().fold(0, |n, v| v.room().saturating_add(n)),
            held: Held::default(),
            kind: Kind::Run(items),
        })
    }

    fn fork(a: Arc<Node>, b: Arc<Node>) -> Arc<Node> {
        Arc::new(Node {
            len: a.len + b.len,
            height: 1 + a.height.max(b.height),
            nested: a.nested.max(b.nested),
            room: a.room.saturating_add(b.room),
            held: Held::default(),
            kind: Kind::Fork(a, b),
        })
    }

    /// Two trees whose heights differ by two at most, put end to end: turned
    /// where they must be.
    fn balanced(a: Arc<Node>, b: Arc<Node>) -> Arc<Node> {
        if a.height > b.height + 1 {
            if let Kind::Fork(x, y) = &a.kind {
                if let (true, Kind::Fork(m, n)) = (y.height > x.height, &y.kind) {
                    return Node::fork(Node::fork(x.clone(), m.clone()), Node::fork(n.clone(), b));
                }
                return Node::fork(x.clone(), Node::fork(y.clone(), b));
            }
        }
        if b.height > a.height + 1 {
            if let Kind::Fork(x, y) = &b.kind {
                if let (true, Kind::Fork(m, n)) = (x.height > y.height, &x.kind) {
                    return Node::fork(Node::fork(a, m.clone()), Node::fork(n.clone(), y.clone()));
                }
                return Node::fork(Node::fork(a, x.clone()), y.clone());
            }
        }
        Node::fork(a, b)
    }

    /// Two trees end to end, in as many steps as their heights differ by (a
    /// run goes down to the run it stands beside, and joins it if it fits).
    fn join(a: Arc<Node>, b: Arc<Node>) -> Arc<Node> {
        match (&a.kind, &b.kind) {
            (Kind::Run(x), Kind::Run(y)) if x.len() + y.len() <= RUN => {
                Node::run(x.iter().chain(y).cloned().collect())
            }
            (Kind::Fork(x, y), _) if b.height == 0 || a.height > b.height + 1 => {
                Node::balanced(x.clone(), Node::join(y.clone(), b.clone()))
            }
            (_, Kind::Fork(x, y)) if a.height == 0 || b.height > a.height + 1 => {
                Node::balanced(Node::join(a.clone(), x.clone()), y.clone())
            }
            _ => Node::fork(a, b),
        }
    }

    /// The tree of a part that is not empty.
    fn part(n: &Arc<Node>, from: usize, len: usize) -> Arc<Node> {
        if from == 0 && len == n.len {
            return n.clone();
        }
        match &n.kind {
            Kind::Run(items) => Node::run(items[from..from + len].to_vec()),
            Kind::Fork(a, b) => {
                if from + len <= a.len {
                    Node::part(a, from, len)
                } else if from >= a.len {
                    Node::part(b, from - a.len, len)
                } else {
                    let first = a.len - from;
                    Node::join(Node::part(a, from, first), Node::part(b, 0, len - first))
                }
            }
        }
    }
}

impl From<Vec<Val>> for List {
    fn from(items: Vec<Val>) -> List {
        fn grown(runs: &[Arc<Node>]) -> Arc<Node> {
            match runs {
                [one] => one.clone(),
                _ => {
                    let (a, b) = runs.split_at(runs.len() / 2);
                    Node::fork(grown(a), grown(b))
                }
            }
        }
        let len = items.len();
        let root = match len {
            0 => return List::default(),
            _ if len <= RUN => Node::run(items),
            _ => {
                let mut left = items.into_iter();
                let runs: Vec<Arc<Node>> = (0..len.div_ceil(RUN))
                    .map(|_| Node::run(left.by_ref().take(RUN).collect()))
                    .collect();
                grown(&runs)
            }
        };
        List {
            root: Some(root),
            from: 0,
            len,
        }
    }
}

impl FromIterator<Val> for List {
    fn from_iter<I: IntoIterator<Item = Val>>(items: I) -> List {
        List::from(items.into_iter().collect::<Vec<_>>())
    }
}

impl List {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The item at a place counted from 0.
    pub fn get(&self, i: usize) -> Option<&Val> {
        if i >= self.len {
            return None;
        }
        let (mut n, mut i) = (self.root.as_ref()?, i + self.from);
        loop {
            match &n.kind {
                Kind::Run(items) => return items.get(i),
                Kind::Fork(a, _) if i < a.len => n = a,
                Kind::Fork(a, b) => {
                    i -= a.len;
                    n = b;
                }
            }
        }
    }

    pub fn last(&self) -> Option<&Val> {
        self.get(self.len.checked_sub(1)?)
    }

    pub fn iter(&self) -> Items<'_> {
        let mut it = Items {
            above: vec![],
            run: [].iter(),
            left: self.len,
        };
        let Some(mut n) = self.root.as_ref().filter(|_| self.len > 0) else {
            return it;
        };
        let mut from = self.from;
        loop {
            match &n.kind {
                Kind::Run(items) => {
                    it.run = items[from..].iter();
                    return it;
                }
                Kind::Fork(a, b) if from < a.len => {
                    it.above.push(b);
                    n = a;
                }
                Kind::Fork(a, b) => {
                    from -= a.len;
                    n = b;
                }
            }
        }
    }

    /// So many items from a place counted from 0: fewer where it ends before.
    pub fn part(&self, from: usize, most: usize) -> List {
        let len = self.len.saturating_sub(from).min(most);
        let Some(root) = self.root.as_ref().filter(|_| len > 0) else {
            return List::default();
        };
        let from = self.from + from;
        if len * 2 >= root.len {
            return List {
                root: Some(root.clone()),
                from,
                len,
            };
        }
        List {
            root: Some(Node::part(root, from, len)),
            from: 0,
            len,
        }
    }

    /// This list, then the other.
    pub fn and(&self, other: &List) -> List {
        let whole = |l: &List| Some(Node::part(l.root.as_ref()?, l.from, l.len));
        match (self.is_empty(), other.is_empty()) {
            (_, true) => self.clone(),
            (true, _) => other.clone(),
            _ => List {
                root: whole(self).zip(whole(other)).map(|(a, b)| Node::join(a, b)),
                from: 0,
                len: self.len + other.len,
            },
        }
    }

    /// Its items, taken out of it where nobody else has them.
    fn into_items(self) -> Vec<Val> {
        fn take(n: Arc<Node>, out: &mut Vec<Val>) {
            match Arc::try_unwrap(n) {
                Ok(mut n) => match std::mem::replace(&mut n.kind, Kind::Run(vec![])) {
                    Kind::Run(items) => out.extend(items),
                    Kind::Fork(a, b) => {
                        take(a, out);
                        take(b, out);
                    }
                },
                Err(n) => match &n.kind {
                    Kind::Run(items) => out.extend(items.iter().cloned()),
                    Kind::Fork(a, b) => {
                        take(a.clone(), out);
                        take(b.clone(), out);
                    }
                },
            }
        }
        match &self.root {
            Some(n) if self.len == n.len => {
                let mut out = Vec::with_capacity(self.len);
                self.root.into_iter().for_each(|n| take(n, &mut out));
                out
            }
            _ => self.iter().cloned().collect(),
        }
    }

    fn is(&self, other: &List) -> bool {
        self.from == other.from
            && self.len == other.len
            && match (&self.root, &other.root) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}

/// The items of a list, one after the other.
pub(crate) struct Items<'a> {
    /// The trees still to be read, the next one last.
    above: Vec<&'a Arc<Node>>,
    run: std::slice::Iter<'a, Val>,
    left: usize,
}

impl<'a> Iterator for Items<'a> {
    type Item = &'a Val;

    fn next(&mut self) -> Option<&'a Val> {
        self.left = self.left.checked_sub(1)?;
        loop {
            if let Some(v) = self.run.next() {
                return Some(v);
            }
            let mut n = self.above.pop()?;
            loop {
                match &n.kind {
                    Kind::Run(items) => {
                        self.run = items.iter();
                        break;
                    }
                    Kind::Fork(a, b) => {
                        self.above.push(b);
                        n = a;
                    }
                }
            }
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.left, Some(self.left))
    }
}

impl From<&Value> for Val {
    #[inline]
    fn from(v: &Value) -> Val {
        match v {
            Value::Null => Val::Null,
            Value::Bool(b) => Val::Bool(*b),
            Value::Number(n) => Val::Num(n.clone()),
            Value::String(s) => Val::from(s.clone()),
            Value::Array(items) => Val::List(items.iter().map(Val::from).collect()),
            Value::Object(m) => {
                Val::object(m.iter().map(|(k, v)| (k.clone(), Val::from(v))).collect())
            }
        }
    }
}

impl From<Value> for Val {
    fn from(v: Value) -> Val {
        match v {
            Value::Null => Val::Null,
            Value::Bool(b) => Val::Bool(b),
            Value::Number(n) => Val::Num(n),
            Value::String(s) => Val::from(s),
            Value::Array(items) => Val::List(items.into_iter().map(Val::from).collect()),
            Value::Object(m) => {
                Val::object(m.into_iter().map(|(k, v)| (k, Val::from(v))).collect())
            }
        }
    }
}

impl From<String> for Val {
    fn from(s: String) -> Val {
        Val::Text(Arc::new(s))
    }
}

impl From<&str> for Val {
    fn from(s: &str) -> Val {
        Val::from(s.to_string())
    }
}

impl From<i64> for Val {
    fn from(n: i64) -> Val {
        Val::Num(n.into())
    }
}

impl From<usize> for Val {
    fn from(n: usize) -> Val {
        Val::Num(n.into())
    }
}

impl From<f64> for Val {
    fn from(n: f64) -> Val {
        Number::from_f64(n).map_or(Val::Null, Val::Num)
    }
}

impl From<Vec<Val>> for Val {
    fn from(items: Vec<Val>) -> Val {
        Val::List(items.into())
    }
}

/// As JSON, for what an error says.
impl std::fmt::Display for Val {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.out() {
            Ok(v) => v.fmt(f),
            Err(why) => write!(f, "({why})"),
        }
    }
}

impl Val {
    pub fn object(fields: Fields) -> Val {
        Val::Object(Arc::new(Object {
            nested: 1 + fields.values().map(Val::nested).max().unwrap_or(0),
            room: fields.iter().fold(0, |n: u64, (k, v)| {
                n.saturating_add(v.room() + k.len() as u64 + ONE)
            }),
            fields,
            held: Held::default(),
        }))
    }

    /// The same record with something else under a name, or without it. One
    /// that nobody else has is changed where it stands.
    pub fn with(mut o: Arc<Object>, name: &str, v: Option<Val>) -> Val {
        if Arc::get_mut(&mut o).is_none() {
            o = Arc::new(Object {
                fields: o.fields.clone(),
                nested: o.nested,
                room: o.room,
                held: Held::default(),
            });
        }
        if let Some(alone) = Arc::get_mut(&mut o) {
            alone.put(name, v);
        }
        Val::Object(o)
    }

    /// What stands under a name, taken out of a record nobody else has, so
    /// that it can be changed where it stands and be put back.
    pub fn lent(o: &mut Arc<Object>, name: &str) -> Option<Val> {
        match Arc::get_mut(o) {
            Some(alone) if alone.fields.contains_key(name) => alone.put(name, Some(Val::Null)),
            _ => o.get(name).cloned(),
        }
    }

    /// How many values are inside one another in it.
    pub fn nested(&self) -> u32 {
        match self {
            Val::List(l) => l.root.as_ref().map_or(1, |n| n.nested),
            Val::Object(o) => o.nested,
            _ => 0,
        }
    }

    /// The room it takes once written out.
    pub fn room(&self) -> u64 {
        // Under half of what there is to count with: one more never goes over.
        let inside = match self {
            Val::Text(s) => s.len() as u64,
            Val::List(l) => l.root.as_ref().map_or(0, |n| n.room),
            Val::Object(o) => o.room,
            _ => 0,
        };
        inside.min(u64::MAX / 2) + ONE
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Val::Null)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Val::Text(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Val::Num(n) => n.as_i64(),
            _ => None,
        }
    }

    pub fn get(&self, field: &str) -> Option<&Val> {
        match self {
            Val::Object(o) => o.get(field),
            _ => None,
        }
    }

    fn may_leave(&self) -> Result<(), String> {
        if self.nested() > NESTED {
            return Err(format!(
                "a value with more than {NESTED} others inside one another does not leave the expression that made it: give what is read from it (a sum, a list) instead"
            ));
        }
        if self.room() > ROOM {
            return Err(format!(
                "a value of more than {} million bytes does not leave the expression that made it: give what is read from it (a sum, a part) instead",
                ROOM >> 20
            ));
        }
        Ok(())
    }

    /// The value as the rest of the engine has it: a copy.
    pub fn out(&self) -> Result<Value, String> {
        fn copy(v: &Val) -> Value {
            match v {
                Val::Null => Value::Null,
                Val::Bool(b) => Value::Bool(*b),
                Val::Num(n) => Value::Number(n.clone()),
                Val::Text(s) => Value::String(s.to_string()),
                Val::List(l) => Value::Array(l.iter().map(copy).collect()),
                Val::Object(o) => Value::Object(
                    o.fields
                        .iter()
                        .map(|(k, v)| (k.clone(), copy(v)))
                        .collect::<Map<_, _>>(),
                ),
            }
        }
        self.may_leave()?;
        Ok(match self.nested() {
            0..=SHALLOW => copy(self),
            _ => copy_deep(self),
        })
    }

    /// The same, of a value that is not needed any more: what nobody else has
    /// of it is moved, not copied.
    pub fn into_value(self) -> Result<Value, String> {
        fn moved(v: Val) -> Value {
            match v {
                Val::Null => Value::Null,
                Val::Bool(b) => Value::Bool(b),
                Val::Num(n) => Value::Number(n),
                Val::Text(s) => Value::String(Arc::unwrap_or_clone(s)),
                Val::List(l) => Value::Array(l.into_items().into_iter().map(moved).collect()),
                Val::Object(o) => {
                    let fields = match Arc::try_unwrap(o) {
                        Ok(mut o) => std::mem::take(&mut o.fields),
                        Err(o) => o.fields.clone(),
                    };
                    Value::Object(fields.into_iter().map(|(k, v)| (k, moved(v))).collect())
                }
            }
        }
        match self.nested() {
            0..=SHALLOW => Ok(moved(self)),
            _ => self.out(),
        }
    }

    /// What it reads as in a text (`expr::text`).
    pub fn text(&self) -> Result<Cow<'_, str>, String> {
        match self {
            Val::Text(s) => Ok(Cow::Borrowed(s)),
            other => Ok(Cow::Owned(crate::expr::text(&other.out()?))),
        }
    }
}

/// Whether a text of so many bytes may be made.
pub(crate) fn room_for(bytes: usize) -> Result<(), String> {
    match bytes as u64 > ROOM {
        true => Err(format!(
            "a text of more than {} million bytes is not made",
            ROOM >> 20
        )),
        false => Ok(()),
    }
}

/// The copy of a value that goes deep, by a list of what is left to do.
fn copy_deep(v: &Val) -> Value {
    enum Left<'a> {
        Copy(&'a Val),
        /// So many values, made already, are the items of a list.
        List(usize),
        /// As many as it has are the fields of a record.
        Object(&'a Object),
    }
    let mut left = vec![Left::Copy(v)];
    // The last made is the first of those that go together.
    let mut made: Vec<Value> = vec![];
    while let Some(next) = left.pop() {
        let v = match next {
            Left::Copy(Val::Null) => Value::Null,
            Left::Copy(Val::Bool(b)) => Value::Bool(*b),
            Left::Copy(Val::Num(n)) => Value::Number(n.clone()),
            Left::Copy(Val::Text(s)) => Value::String(s.to_string()),
            Left::Copy(Val::List(l)) => {
                left.push(Left::List(l.len));
                left.extend(l.iter().map(Left::Copy));
                continue;
            }
            Left::Copy(Val::Object(o)) => {
                left.push(Left::Object(o));
                left.extend(o.fields.values().map(Left::Copy));
                continue;
            }
            Left::List(n) => Value::Array(made.drain(made.len() - n..).rev().collect()),
            Left::Object(o) => {
                let values = made.drain(made.len() - o.len()..).rev();
                Value::Object(o.fields.keys().cloned().zip(values).collect())
            }
        };
        made.push(v);
    }
    made.pop().unwrap_or(Value::Null)
}

/// The shape a value of an `enum` has.
pub(crate) fn variant_of<'f>(decl: &'f TypeDecl, v: &Val) -> Option<&'f Variant> {
    let tag = v.get("is")?.as_str()?;
    decl.variants.iter().find(|x| x.tag() == tag)
}

/// Whether two values are the same, as `expr::same` says it.
pub(crate) fn same(a: &Val, b: &Val, f: &File) -> bool {
    match (a, b) {
        (Val::Null, Val::Null) => return true,
        (Val::Bool(x), Val::Bool(y)) => return x == y,
        (Val::Num(x), Val::Num(y)) => return crate::number::same(x, y),
        (Val::Text(x), Val::Text(y)) => return x == y,
        _ => {}
    }
    let mut left = vec![(a, b)];
    while let Some((a, b)) = left.pop() {
        let agent = |v: &Val| matches!(v, Val::Object(o) if o.is_agent());
        let held = match (a, b) {
            _ if agent(a) || agent(b) => match (a.out(), b.out()) {
                (Ok(x), Ok(y)) => crate::expr::same(&x, &y, f),
                _ => false,
            },
            (Val::Null, Val::Null) => true,
            (Val::Bool(x), Val::Bool(y)) => x == y,
            (Val::Num(x), Val::Num(y)) => crate::number::same(x, y),
            (Val::Text(x), Val::Text(y)) => x == y,
            (Val::List(x), Val::List(y)) if x.is(y) => true,
            (Val::List(x), Val::List(y)) if x.len == y.len => {
                left.extend(x.iter().zip(y.iter()));
                true
            }
            (Val::Object(x), Val::Object(y)) if Arc::ptr_eq(x, y) => true,
            // A field left out is none, as one written `none` is.
            (Val::Object(x), Val::Object(y)) => {
                let alone = |v: &Val, in_the_other: bool| in_the_other || v.is_null();
                x.fields.iter().all(|(k, v)| match y.get(k) {
                    Some(w) => {
                        left.push((v, w));
                        true
                    }
                    None => alone(v, false),
                }) && y.fields.iter().all(|(k, w)| alone(w, x.get(k).is_some()))
            }
            _ => false,
        };
        if !held {
            return false;
        }
    }
    true
}

/// What is left to hold to its type: a value, or a part of a tree of items.
enum Part<'a> {
    Of(&'a Val, &'a Type),
    Items(&'a Arc<Node>, usize, usize, &'a Type),
}

/// Whether a value is of a type, read once: what was found to be of it
/// before is not read again. It says yes only where `expr::conform` does;
/// where it says no, `conform` is asked, and says why.
fn fits<'a>(v: &'a Val, t: &'a Type, f: &'a File) -> bool {
    // What was read whole and is to be remembered, if all of it holds.
    let mut read: Vec<(&Held, &Type)> = vec![];
    let mut left = vec![Part::Of(v, t)];
    while let Some(part) = left.pop() {
        let (v, t) = match part {
            Part::Of(v, t) => (v, t),
            Part::Items(n, from, len, t) => {
                if n.held.has(t) {
                    continue;
                }
                match &n.kind {
                    Kind::Run(items) => {
                        for v in &items[from..from + len] {
                            if !plain(v, t) {
                                left.push(Part::Of(v, t));
                            }
                        }
                    }
                    Kind::Fork(a, b) => {
                        let first = a.len.saturating_sub(from).min(len);
                        if first > 0 {
                            left.push(Part::Items(a, from, first, t));
                        }
                        if len > first {
                            let from = (from + first) - a.len;
                            left.push(Part::Items(b, from, len - first, t));
                        }
                    }
                }
                // A run of plain values is as quickly read as remembered.
                if len == n.len && (n.height > 0 || n.nested > 1) {
                    read.push((&n.held, t));
                }
                continue;
            }
        };
        let holds = match (t, v) {
            (Type::Text, _) => matches!(v, Val::Text(_)),
            (Type::Int, Val::Num(n)) => n.is_i64() || n.is_u64(),
            (Type::Bool | Type::Approval, _) => matches!(v, Val::Bool(_)),
            (Type::Param(_), _) => true,
            (Type::Json, _) => !matches!(v, Val::Null),
            (Type::Optional(_), Val::Null) => true,
            (Type::Optional(inner), _) => {
                left.push(Part::Of(v, inner));
                true
            }
            (Type::List(inner), Val::List(l)) => {
                if let Some(root) = l.root.as_ref().filter(|_| l.len > 0) {
                    left.push(Part::Items(root, l.from, l.len, inner));
                }
                true
            }
            (Type::Tuple(parts), Val::List(l)) => {
                left.extend(l.iter().zip(parts).map(|(v, t)| Part::Of(v, t)));
                l.len == parts.len()
            }
            (Type::Map(inner), Val::Object(o)) => {
                if !o.held.has(t) {
                    left.extend(o.fields.values().map(|v| Part::Of(v, inner)));
                    read.push((&o.held, t));
                }
                true
            }
            (Type::Named(name), _) => match (f.type_decl(name), v) {
                (None, _) => true,
                (Some(d), _) if d.held.is.is_some() => v
                    .out()
                    .is_ok_and(|v| crate::expr::conform(&v, t, f).is_ok()),
                (Some(d), Val::Text(s)) if d.variants.is_empty() => {
                    d.choices.iter().any(|c| *c == **s)
                }
                // What it must hold to is asked where `conform` is.
                (Some(d), _) if d.asks() => v
                    .out()
                    .is_ok_and(|v| crate::expr::conform(&v, t, f).is_ok()),
                (Some(_), Val::Object(o)) if o.held.has(t) => true,
                (Some(d), Val::Object(o)) if d.choices.is_empty() || !d.variants.is_empty() => {
                    let fields = match d.variants.is_empty() {
                        true => Some(&d.fields),
                        false => variant_of(d, v).map(|shape| &shape.fields),
                    };
                    read.push((&o.held, t));
                    fields.is_some_and(|fields| {
                        fields.iter().all(|(field, ty)| match o.get(field) {
                            Some(v) => {
                                left.push(Part::Of(v, ty));
                                true
                            }
                            None => matches!(ty, Type::Optional(_)),
                        })
                    })
                }
                _ => false,
            },
            // An agent, an address, a file by its path.
            _ => v
                .out()
                .is_ok_and(|v| crate::expr::conform(&v, t, f).is_ok()),
        };
        if !holds {
            return false;
        }
    }
    // Few types, however many nodes: each is copied once.
    let mut kept: Vec<(*const Type, Arc<Type>)> = vec![];
    for (held, t) in read {
        let at = kept
            .iter()
            .position(|(p, _)| std::ptr::eq(*p, t))
            .unwrap_or_else(|| {
                kept.push((t, Arc::new(t.clone())));
                kept.len() - 1
            });
        held.add(&kept[at].1);
    }
    true
}

/// The values most calls are given: a text, a number, true or false, where
/// that is the type. There is nothing in them to go through.
fn plain(v: &Val, t: &Type) -> bool {
    match (v, t) {
        (Val::Text(_), Type::Text) | (Val::Bool(_), Type::Bool) => true,
        (Val::Num(n), Type::Int) => n.is_i64() || n.is_u64(),
        _ => false,
    }
}

/// A value held to a type, as `expr::conform` holds it and with what it says.
pub(crate) fn conform(v: &Val, t: &Type, f: &File) -> Result<(), String> {
    if plain(v, t) || fits(v, t, f) {
        return Ok(());
    }
    crate::expr::conform(&v.out()?, t, f)
}

/// The values of the run that an evaluation has read, as it has them: a name
/// read at each item of a list is made ready once. They are known by where
/// they are: the run's values stand still for as long as an evaluation reads
/// them.
#[derive(Default)]
pub(crate) struct Kept(Mutex<Vec<(usize, Val)>>);

impl Kept {
    pub fn read(&self, v: &Value) -> Val {
        let worth = match v {
            Value::Array(items) => !items.is_empty(),
            Value::Object(m) => !m.is_empty(),
            Value::String(s) => s.len() > 64,
            _ => false,
        };
        if !worth {
            return Val::from(v);
        }
        let at = std::ptr::from_ref(v) as usize;
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, known)) = kept.iter().find(|(p, _)| *p == at) {
            return known.clone();
        }
        let made = Val::from(v);
        kept.push((at, made.clone()));
        made
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn file(src: &str) -> File {
        crate::Program::parse(src)
            .unwrap_or_else(|e| panic!("{}", e.join("\n")))
            .file
            .as_ref()
            .clone()
    }

    fn ints(l: &List) -> Vec<i64> {
        l.iter().map(|v| v.as_i64().expect("an Int")).collect()
    }

    /// Heights within one of each other, lengths that add up, no empty node.
    fn sound(n: &Node) {
        match &n.kind {
            Kind::Run(items) => {
                assert!(!items.is_empty() && items.len() <= RUN);
                assert_eq!((n.len, n.height), (items.len(), 0));
            }
            Kind::Fork(a, b) => {
                assert_eq!(n.len, a.len + b.len);
                assert_eq!(n.height, 1 + a.height.max(b.height));
                assert!(
                    a.height.abs_diff(b.height) <= 1,
                    "{} {}",
                    a.height,
                    b.height
                );
                sound(a);
                sound(b);
            }
        }
    }

    /// Numbers that look drawn at random, the same each time.
    fn drawn(seed: &mut u64, below: usize) -> usize {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        (*seed % below.max(1) as u64) as usize
    }

    /// Whatever is done to it, a list holds what a plain one would, and
    /// stays balanced.
    #[test]
    fn a_list_is_what_a_plain_one_would_be() {
        let f = file("main { say \"x\" }");
        let int = Type::List(Box::new(Type::Int));
        for seed in 1..60u64 {
            let mut s = seed * 7919;
            let mut all: Vec<(List, Vec<i64>)> = vec![(List::default(), vec![])];
            for step in 0..120i64 {
                let (l, plain) = all[drawn(&mut s, all.len())].clone();
                let (m, other) = all[drawn(&mut s, all.len())].clone();
                let made = match drawn(&mut s, 6) {
                    0 => {
                        let n = drawn(&mut s, 200) as i64;
                        let v: Vec<i64> = (step..step + n).collect();
                        (v.iter().map(|n| Val::from(*n)).collect(), v)
                    }
                    1 => {
                        let one: List = [Val::from(step)].into_iter().collect();
                        (l.and(&one), [plain, vec![step]].concat())
                    }
                    2 => {
                        let one: List = [Val::from(step)].into_iter().collect();
                        (one.and(&l), [vec![step], plain].concat())
                    }
                    3 if l.len() + m.len() < 20_000 => (l.and(&m), [plain, other].concat()),
                    _ => {
                        let from = drawn(&mut s, plain.len() + 3);
                        let most = drawn(&mut s, plain.len() + 3);
                        let kept = plain.iter().skip(from).take(most).copied().collect();
                        (l.part(from, most), kept)
                    }
                };
                let (l, plain) = &made;
                assert_eq!(ints(l), *plain, "seed {seed}, step {step}");
                assert_eq!(l.len(), plain.len());
                assert_eq!(l.iter().size_hint().0, plain.len());
                for _ in 0..4 {
                    let i = drawn(&mut s, plain.len() + 2);
                    assert_eq!(l.get(i).and_then(Val::as_i64), plain.get(i).copied());
                }
                assert_eq!(l.last().and_then(Val::as_i64), plain.last().copied());
                if let Some(n) = &l.root {
                    sound(n);
                    assert!(l.len * 2 >= n.len, "{} of {}", l.len, n.len);
                }
                let v = Val::List(l.clone());
                assert!(conform(&v, &int, &f).is_ok());
                assert_eq!(v.out().unwrap(), json!(plain));
                assert_eq!(v.clone().into_value().unwrap(), json!(plain));
                assert!(same(&v, &Val::from(json!(plain)), &f));
                all.push(made);
            }
        }
    }

    /// `fits` says yes where `conform` does, and only there: read once, read
    /// again, read as a part, and after another type was asked.
    #[test]
    fn what_was_held_to_a_type_is_held_to_no_other() {
        let f = file(
            r#"
type Lead { name: Text, score: Int?, tags: List<Kind> }
type Kind = "hot" | "cold"
enum Cells { Nil, Cell(head: Int, tail: Cells) }
main { say "x" }
"#,
        );
        let named = |n: &str| Type::Named(n.into());
        let list = |t: Type| Type::List(Box::new(t));
        let types = [
            Type::Text,
            Type::Int,
            Type::Bool,
            Type::Url,
            Type::Agent,
            named("Lead"),
            named("Kind"),
            named("Cells"),
            named("Nobody"),
            list(Type::Int),
            list(Type::Optional(Box::new(Type::Int))),
            list(Type::Text),
            list(named("Lead")),
            list(named("Kind")),
            list(list(Type::Int)),
            Type::Tuple(vec![Type::Int, Type::Text]),
            Type::Map(Box::new(Type::Int)),
            Type::Map(Box::new(named("Lead"))),
            Type::Optional(Box::new(named("Cells"))),
        ];
        let many: Vec<i64> = (0..100).collect();
        let mut spoilt: Vec<Value> = many.iter().map(|n| json!(n)).collect();
        spoilt[77] = json!("77");
        let mut holed = spoilt.clone();
        holed[77] = Value::Null;
        let leads: Vec<Value> = (0..70)
            .map(|i| json!({"name": format!("n{i}"), "tags": ["hot", "cold"]}))
            .collect();
        let mut bad_leads = leads.clone();
        bad_leads[69]["tags"][1] = json!("warm");
        let values = [
            json!(null),
            json!(true),
            json!(3),
            json!(3.5),
            json!("hot"),
            json!("https://example.org/a"),
            json!([]),
            json!([1, "a"]),
            json!([1, 2]),
            json!([[1], [2, 3], []]),
            json!([[1], ["2"]]),
            json!(many),
            json!(spoilt),
            json!(holed),
            json!(leads),
            json!(bad_leads),
            json!({"a": 1, "b": 2}),
            json!({"name": "a", "tags": []}),
            json!({"name": "a", "score": "9", "tags": []}),
            json!({"a": {"name": "a", "tags": []}}),
            json!({"is": "Cell", "head": 1, "tail": {"is": "Nil"}}),
            json!({"is": "Cell", "head": 1, "tail": {"is": "Cell", "head": 1}}),
        ];
        for v in &values {
            for first in &types {
                for second in &types {
                    let shared = Val::from(v);
                    for t in [first, second, first] {
                        assert_eq!(
                            conform(&shared, t, &f),
                            crate::expr::conform(v, t, &f),
                            "{v} as {t:?}"
                        );
                    }
                    if let (Val::List(l), Value::Array(items)) = (&shared, v) {
                        let part = Val::List(l.part(1, 76));
                        let plain = json!(items.iter().skip(1).take(76).collect::<Vec<_>>());
                        assert_eq!(
                            conform(&part, second, &f),
                            crate::expr::conform(&plain, second, &f),
                            "a part of {v} as {second:?}, read as {first:?} before"
                        );
                    }
                }
            }
        }
        for a in &values {
            for b in &values {
                let (x, y) = (Val::from(a), Val::from(b));
                assert_eq!(same(&x, &y, &f), crate::expr::same(a, b, &f), "{a} {b}");
            }
        }
    }

    /// A chain of cells, or of lists in lists, as deep as a program makes it,
    /// is held to its type, compared and given up on a small stack, and does
    /// not leave as a value that would end the process.
    #[test]
    fn a_deep_value_takes_no_stack() {
        let f = file(
            r#"
enum Cells { Nil, Cell(head: Int, tail: Cells) }
enum Tree { Leaf, Fork(kids: List<Tree>) }
main { say "x" }
"#,
        );
        std::thread::Builder::new()
            .stack_size(128 << 10)
            .spawn(move || {
                let shape = |is: &str| [("is".to_string(), Val::from(is))].into_iter();
                let chain = || {
                    (0..200_000i64).fold(Val::object(shape("Nil").collect()), |tail, n| {
                        let rest = [("head".into(), Val::from(n)), ("tail".into(), tail)];
                        Val::object(shape("Cell").chain(rest).collect())
                    })
                };
                let tree = || {
                    (0..200_000i64).fold(Val::object(shape("Leaf").collect()), |kid, _| {
                        let rest = [("kids".into(), Val::from(vec![kid]))];
                        Val::object(shape("Fork").chain(rest).collect())
                    })
                };
                for (deep, again, t) in [(chain(), chain(), "Cells"), (tree(), tree(), "Tree")] {
                    assert!(conform(&deep, &Type::Named(t.into()), &f).is_ok());
                    assert!(same(&deep, &again, &f));
                    let why = deep.out().unwrap_err();
                    assert!(why.contains("inside one another"), "{why}");
                    assert!(again.into_value().is_err());
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
