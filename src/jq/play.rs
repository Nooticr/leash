//! Works a jq program out. Each expression gives any number of values, handed
//! one by one to whoever asked: what is not asked for is not worked out.

use super::parse::{Call, Def, Fold, Kid, Node, Piece, Put, Shape, To, E};
use super::value::{self, V};
use crate::shared::Val;
use std::cell::Cell;
use std::rc::Rc;

/// Why nothing more comes.
pub enum Stop {
    /// `error(…)`, or what cannot be done: `try` hears of it.
    Fail(Val),
    /// `break $out`, by the number of its label.
    Break(u64),
    /// A limit of the program: nothing hears of it.
    Over(String),
    /// It goes deeper than the thread has room for.
    Deep,
    /// What was asked for is there: known to who asked.
    Done,
}

pub type Res = Result<(), Stop>;
type Out<'o> = &'o mut dyn FnMut(At) -> Res;

pub fn fail<T>(why: impl Into<String>) -> Result<T, Stop> {
    Err(Stop::Fail(Val::from(why.into())))
}

/// How a value was come to, where that is asked (`path(…)`, `… |= …`).
#[derive(Clone)]
pub enum Way {
    /// Nobody asks.
    Off,
    /// It was made, and stands nowhere in what was given.
    Lost,
    On(Option<Rc<Link>>),
}

pub struct Link {
    key: Val,
    up: Option<Rc<Link>>,
    long: usize,
}

/// A long way is let go one part after the other, not one inside the other.
impl Drop for Link {
    fn drop(&mut self) {
        let mut next = self.up.take();
        while let Some(link) = next {
            next = Rc::try_unwrap(link).ok().and_then(|mut l| l.up.take());
        }
    }
}

/// A value, and where it stands.
#[derive(Clone)]
pub struct At {
    pub v: Val,
    way: Way,
}

impl At {
    pub fn off(v: Val) -> At {
        At { v, way: Way::Off }
    }

    /// Another value, made of this one.
    fn made(&self, v: Val) -> At {
        let way = match self.way {
            Way::Off => Way::Off,
            _ => Way::Lost,
        };
        At { v, way }
    }

    /// What stands in it under a key.
    fn under(&self, v: Val, key: &Val) -> Result<At, Stop> {
        let way = match &self.way {
            Way::On(up) => {
                let long = up.as_ref().map_or(1, |up| up.long + 1);
                if long > value::NESTED as usize {
                    return fail("Path too deep");
                }
                let (key, up) = (key.clone(), up.clone());
                Way::On(Some(Rc::new(Link { key, up, long })))
            }
            Way::Off => Way::Off,
            Way::Lost => Way::Lost,
        };
        Ok(At { v, way })
    }

    /// Whether something may be looked for in it.
    fn found(&self) -> Res {
        match self.way {
            Way::Lost => fail(format!(
                "Invalid path expression with result {}",
                value::brief(&self.v)
            )),
            _ => Ok(()),
        }
    }

    fn path(&self) -> Result<Vec<Val>, Stop> {
        self.found()?;
        let mut keys = vec![];
        if let Way::On(link) = &self.way {
            let mut next = link.clone();
            while let Some(l) = next {
                keys.push(l.key.clone());
                next = l.up.clone();
            }
        }
        keys.reverse();
        Ok(keys)
    }
}

/// The names that hold where an expression stands.
#[derive(Clone)]
pub struct Env<'p>(Option<Rc<Name<'p>>>);

struct Name<'p> {
    is: Is<'p>,
    up: Env<'p>,
    /// How many hold on to one another here, at the longest.
    long: usize,
}

/// How many names may hold on to one another: a function that hands on to
/// itself something made of what it was handed adds to them each time.
const LONG: usize = 1_000_000;

/// Many names are let go one after the other, not one inside the other.
impl Drop for Env<'_> {
    fn drop(&mut self) {
        let mut next = self.0.take();
        let mut more = vec![];
        while let Some(name) = next {
            next = None;
            if let Ok(mut name) = Rc::try_unwrap(name) {
                next = name.up.0.take();
                if let Is::Way(_, _, env) = &mut name.is {
                    more.extend(env.0.take());
                }
            }
            next = next.or_else(|| more.pop());
        }
    }
}

enum Is<'p> {
    Var(&'p str, Val),
    Fun(&'p Def),
    /// `f` of `def map(f)`: an expression, and the names that hold there.
    Way(&'p str, &'p Node, Env<'p>),
    Label(&'p str, u64),
}

impl<'p> Env<'p> {
    pub fn new() -> Self {
        Env(None)
    }

    fn long(&self) -> usize {
        self.0.as_ref().map_or(0, |n| n.long)
    }

    fn with(&self, is: Is<'p>) -> Env<'p> {
        let other = match &is {
            Is::Way(_, _, env) => env.long(),
            _ => 0,
        };
        Env(Some(Rc::new(Name {
            is,
            up: self.clone(),
            long: self.long().max(other) + 1,
        })))
    }

    pub fn var(&self, name: &'p str, v: Val) -> Env<'p> {
        self.with(Is::Var(name, v))
    }

    fn find<T>(&self, mut f: impl FnMut(&Rc<Name<'p>>) -> Option<T>) -> Option<T> {
        let mut next = &self.0;
        while let Some(n) = next {
            if let Some(found) = f(n) {
                return Some(found);
            }
            next = &n.up.0;
        }
        None
    }
}

/// What is called: an expression, and the names that hold there.
enum Called<'p> {
    Way(&'p Node, Env<'p>),
    Def(&'p Def, Env<'p>),
}

pub struct Play<'p> {
    pub kept: &'p [Def],
    labels: Cell<u64>,
    deep: Cell<usize>,
    /// How deep it may go where it is played.
    most: usize,
    /// Whether that is all a program is allowed.
    last: bool,
}

/// How deep an expression may go on the thread it is asked on, and on one
/// with room made for it.
pub const NEAR: usize = 60;
pub const FAR: usize = 10_000;

impl<'p> Play<'p> {
    pub fn new(kept: &'p [Def], most: usize) -> Self {
        Play {
            kept,
            labels: Cell::new(0),
            deep: Cell::new(0),
            most,
            last: most == FAR,
        }
    }

    fn label(&self) -> u64 {
        self.labels.set(self.labels.get() + 1);
        self.labels.get()
    }

    /// The one value of an expression that has one.
    fn one(&self, n: &'p Node, env: &Env<'p>, at: &At) -> Result<At, Stop> {
        match &n.e {
            E::Same => return Ok(at.clone()),
            E::Const(v) => return Ok(at.made(v.clone())),
            _ => {}
        }
        let mut got = None;
        self.go(n, env, at.clone(), &mut |v| {
            got = Some(v);
            Ok(())
        })?;
        match got {
            Some(v) => Ok(v),
            None => fail("nothing was given where a value stands"),
        }
    }

    fn value(&self, n: &'p Node, env: &Env<'p>, at: &At) -> V {
        Ok(self.one(n, env, &At::off(at.v.clone()))?.v)
    }

    /// Each value of an expression, whatever way it was come to.
    fn each(&self, n: &'p Node, env: &Env<'p>, at: &At, f: &mut dyn FnMut(Val) -> Res) -> Res {
        match n.one {
            true => f(self.value(n, env, at)?),
            false => self.go(n, env, At::off(at.v.clone()), &mut |x| f(x.v)),
        }
    }

    /// All it gives, and why it gave no more.
    fn all(&self, n: &'p Node, env: &Env<'p>, at: At) -> (Vec<At>, Option<Stop>) {
        let mut out = vec![];
        let why = self.go(n, env, at, &mut |x| {
            out.push(x);
            Ok(())
        });
        (out, why.err())
    }

    pub fn go(&self, n: &'p Node, env: &Env<'p>, at: At, out: Out) -> Res {
        let deep = self.deep.get() + 1;
        if deep > self.most {
            return Err(match self.last {
                true => Stop::Over(format!("a jq program goes more than {FAR} deep: a function that calls itself last, `until`, `repeat` and `reduce` go on without going deeper")),
                false => Stop::Deep,
            });
        }
        self.deep.set(deep);
        #[cfg(test)]
        super::tests::STACK.with(|s| s.set(s.get().min(&deep as *const usize as usize)));
        let done = self.play(n, env.clone(), at, out);
        self.deep.set(deep - 1);
        done
    }

    /// An expression whose last part has the same asker as the whole takes
    /// its place, and goes no deeper.
    fn play(&self, mut n: &'p Node, mut env: Env<'p>, mut at: At, out: Out) -> Res {
        loop {
            crate::stackless::step_of("jq").map_err(Stop::Over)?;
            match &n.e {
                E::Same => return out(at),
                E::Const(v) => {
                    let made = at.made(v.clone());
                    return out(made);
                }
                E::Var(name) => {
                    let v = env.find(|x| match &x.is {
                        Is::Var(k, v) if k == name => Some(v.clone()),
                        _ => None,
                    });
                    let made = at.made(v.unwrap_or(Val::Null));
                    return out(made);
                }
                E::Pipe(a, b) => {
                    if !a.one {
                        return self.go(a, &env, at, &mut |x| self.go(b, &env, x, out));
                    }
                    at = self.one(a, &env, &at)?;
                    n = b;
                }
                E::Comma(all) => {
                    let Some((last, before)) = all.split_last() else {
                        return Ok(());
                    };
                    for x in before {
                        self.go(x, &env, at.clone(), out)?;
                    }
                    n = last;
                }
                E::If(when, then, or) => {
                    if !when.one {
                        return self.each(when, &env, &at, &mut |v| match (value::truth(&v), or) {
                            (true, _) => self.go(then, &env, at.clone(), out),
                            (false, Some(or)) => self.go(or, &env, at.clone(), out),
                            (false, None) => out(at.clone()),
                        });
                    }
                    match (value::truth(&self.value(when, &env, &at)?), or) {
                        (true, _) => n = then,
                        (false, Some(or)) => n = or,
                        (false, None) => return out(at),
                    }
                }
                E::Def(def, then) => {
                    env = env.with(Is::Fun(def));
                    n = then;
                }
                E::As(of, shape, then) => {
                    if let (true, Shape::Var(name)) = (of.one, &**shape) {
                        env = env.var(name, self.value(of, &env, &at)?);
                        n = then;
                        continue;
                    }
                    return self.each(of, &env, &at, &mut |v| {
                        self.shape(shape, &v, &at, env.clone(), &mut |env| {
                            self.go(then, &env, at.clone(), out)
                        })
                    });
                }
                E::Call(call) => match self.call(call, &env, at, out)? {
                    Some((next, names, from)) => {
                        if names.long() > LONG {
                            return Err(Stop::Over(format!("a jq program holds more than {LONG} names: a function hands itself what it was handed, `f(g | …)`, too many times")));
                        }
                        (n, env, at) = (next, names, from);
                    }
                    None => return Ok(()),
                },
                _ => return self.rest(n, &env, at, out),
            }
        }
    }

    #[inline(never)]
    fn rest(&self, n: &'p Node, env: &Env<'p>, at: At, out: Out) -> Res {
        match &n.e {
            E::Down => self.recurse(None, env, at, out),
            E::At(of, key) => self.at(of, key, env, at, false, out),
            E::Slice(of, from, to) => self.slice(of, (from, to), env, at, false, out),
            E::Each(of) => self.go(of, env, at, &mut |x| {
                x.found()?;
                self.items(&x, false, out)
            }),
            E::Opt(last) => match &last.e {
                E::At(of, key) => self.at(of, key, env, at, true, out),
                E::Slice(of, from, to) => self.slice(of, (from, to), env, at, true, out),
                E::Each(of) => self.go(of, env, at, &mut |x| {
                    x.found()?;
                    self.items(&x, true, out)
                }),
                _ => self.go(last, env, at, out),
            },
            E::Array(of) => self.array(of, env, at, out),
            E::Object(fields) => self.object(fields, crate::shared::Fields::new(), env, &at, out),
            E::Text(format, pieces) => {
                self.text(format.as_deref(), pieces, String::new(), env, &at, out)
            }
            E::Format(f) => out(at.made(Val::from(value::format(f, &at.v)?))),
            E::Neg(of) => self.each(of, env, &at, &mut |v| out(at.made(value::negated(&v)?))),
            // The right side is worked out first, and for each the left.
            E::Two(op, a, b) if a.one && b.one => {
                let right = self.value(b, env, &at)?;
                // `. + …`: what nobody else has grows where it stands.
                let (left, at) = match &a.e {
                    E::Same => (at.v, At { v: Val::Null, ..at }),
                    _ => (self.value(a, env, &at)?, at),
                };
                out(at.made(value::two(*op, left, right)?))
            }
            E::Two(op, a, b) => self.each(b, env, &at, &mut |right| {
                self.each(a, env, &at, &mut |left| {
                    out(at.made(value::two(*op, left, right.clone())?))
                })
            }),
            E::And(a, b) => self.each(a, env, &at, &mut |v| match value::truth(&v) {
                false => out(at.made(Val::Bool(false))),
                true => self.each(b, env, &at, &mut |v| {
                    out(at.made(Val::Bool(value::truth(&v))))
                }),
            }),
            E::Or(a, b) => self.each(a, env, &at, &mut |v| match value::truth(&v) {
                true => out(at.made(Val::Bool(true))),
                false => self.each(b, env, &at, &mut |v| {
                    out(at.made(Val::Bool(value::truth(&v))))
                }),
            }),
            E::Alt(a, b) => self.alt(a, b, env, at, out),
            E::Put(how, to, with) => self.put(*how, to, with, env, at, out),
            E::Try(of, or) => self.catch(of, or.as_ref(), env, at, out),
            E::Reduce(fold) => self.reduce(fold, env, at, out),
            E::Foreach(fold) => self.foreach(fold, env, at, out),
            E::Label(name, then) => {
                let id = self.label();
                let env = env.with(Is::Label(name, id));
                until(id, self.go(then, &env, at, out))
            }
            E::Break(name) => {
                let id = env.find(|x| match &x.is {
                    Is::Label(k, id) if k == name => Some(*id),
                    _ => None,
                });
                Err(Stop::Break(id.unwrap_or(0)))
            }
            _ => fail("nothing is worked out here"),
        }
    }

    fn at(&self, of: &'p Kid, key: &'p Kid, env: &Env<'p>, at: At, opt: bool, out: Out) -> Res {
        if of.one && key.one {
            let x = self.one(of, env, &at)?;
            return look(&x, &self.value(key, env, &at)?, opt, out);
        }
        self.each(key, env, &at, &mut |key| {
            self.go(of, env, at.clone(), &mut |x| look(&x, &key, opt, out))
        })
    }

    fn slice(
        &self,
        of: &'p Kid,
        (from, to): (&'p Option<Kid>, &'p Option<Kid>),
        env: &Env<'p>,
        at: At,
        opt: bool,
        out: Out,
    ) -> Res {
        let mut bound = |to: Val, from: Val| {
            let key = value::slice_key(&from, &to);
            self.go(of, env, at.clone(), &mut |x| look(&x, &key, opt, out))
        };
        let mut begun = |to: Val| match from {
            Some(from) => self.each(from, env, &at, &mut |from| bound(to.clone(), from)),
            None => bound(to, Val::Null),
        };
        match to {
            Some(to) => self.each(to, env, &at, &mut begun),
            None => begun(Val::Null),
        }
    }

    /// `.[]`
    fn items(&self, x: &At, opt: bool, out: Out) -> Res {
        match &x.v {
            Val::List(l) => {
                for (i, v) in l.iter().enumerate() {
                    out(x.under(v.clone(), &Val::from(i))?)?;
                }
                Ok(())
            }
            Val::Object(o) => {
                for (k, v) in o.fields() {
                    out(x.under(v.clone(), &Val::from(k.as_str()))?)?;
                }
                Ok(())
            }
            _ if opt => Ok(()),
            v => fail(format!("Cannot iterate over {}", value::said(v))),
        }
    }

    fn array(&self, of: &'p Option<Kid>, env: &Env<'p>, at: At, out: Out) -> Res {
        let mut items = vec![];
        if let Some(of) = of {
            self.each(of, env, &at, &mut |v| {
                items.push(v);
                Ok(())
            })?;
        }
        out(at.made(value::held(Val::from(items))?))
    }

    fn object(
        &self,
        fields: &'p [(Node, Node)],
        made: crate::shared::Fields,
        env: &Env<'p>,
        at: &At,
        out: Out,
    ) -> Res {
        let named = |k: &Val| match k.as_str() {
            Some(name) => Ok(name.to_string()),
            None => fail(format!("Cannot use {} as object key", value::said(k))),
        };
        let mut made = made;
        for (i, (key, of)) in fields.iter().enumerate() {
            if key.one && of.one {
                let name = named(&self.value(key, env, at)?)?;
                made.insert(name, self.value(of, env, at)?);
                continue;
            }
            // The rest, once for each of its keys and values.
            return self.each(key, env, at, &mut |k| {
                let name = named(&k)?;
                self.each(of, env, at, &mut |v| {
                    let mut made = made.clone();
                    made.insert(name.clone(), v);
                    self.object(&fields[i + 1..], made, env, at, out)
                })
            });
        }
        out(at.made(value::held(Val::object(made))?))
    }

    fn text(
        &self,
        format: Option<&str>,
        pieces: &'p [Piece],
        so_far: String,
        env: &Env<'p>,
        at: &At,
        out: Out,
    ) -> Res {
        let mut so_far = so_far;
        for (i, piece) in pieces.iter().enumerate() {
            let said = match piece {
                Piece::Words(w) => w.clone(),
                Piece::Node(of) if of.one => {
                    value::format(format.unwrap_or("text"), &self.value(of, env, at)?)?
                }
                // The rest, once for each of its values.
                Piece::Node(of) => {
                    return self.each(of, env, at, &mut |v| {
                        let said = value::format(format.unwrap_or("text"), &v)?;
                        let so_far = format!("{so_far}{said}");
                        self.text(format, &pieces[i + 1..], so_far, env, at, out)
                    })
                }
            };
            crate::shared::room_for(so_far.len() + said.len()).map_err(Stop::Over)?;
            so_far.push_str(&said);
        }
        out(at.made(Val::from(so_far)))
    }

    fn alt(&self, a: &'p Kid, b: &'p Kid, env: &Env<'p>, at: At, out: Out) -> Res {
        let mut any = false;
        self.go(a, env, at.clone(), &mut |x| {
            if !value::truth(&x.v) {
                return Ok(());
            }
            any = true;
            out(x)
        })?;
        match any {
            true => Ok(()),
            false => self.go(b, env, at, out),
        }
    }

    /// `try f catch g`: hears of what `f` could not do, and not of what
    /// becomes of what it gave.
    fn catch(&self, of: &'p Kid, or: Option<&'p Kid>, env: &Env<'p>, at: At, out: Out) -> Res {
        let mut theirs = None;
        let done = self.go(of, env, at.clone(), &mut |x| {
            out(x).map_err(|why| {
                theirs = Some(why);
                Stop::Done
            })
        });
        match (done, theirs, or) {
            (_, Some(why), _) => Err(why),
            (Err(Stop::Fail(why)), None, Some(or)) => self.go(or, env, at.made(why), out),
            (Err(Stop::Fail(_)), None, None) => Ok(()),
            (done, None, _) => done,
        }
    }

    /// The names a value taken apart gives, once for each way there is.
    fn shape(
        &self,
        shape: &'p Shape,
        v: &Val,
        at: &At,
        env: Env<'p>,
        then: &mut dyn FnMut(Env<'p>) -> Res,
    ) -> Res {
        self.shapes(&[(shape, v.clone())], at, env, then)
    }

    fn shapes(
        &self,
        left: &[(&'p Shape, Val)],
        at: &At,
        env: Env<'p>,
        then: &mut dyn FnMut(Env<'p>) -> Res,
    ) -> Res {
        let Some(((shape, v), rest)) = left.split_first() else {
            return then(env);
        };
        match shape {
            Shape::Var(name) => self.shapes(rest, at, env.var(name, v.clone()), then),
            Shape::List(parts) => {
                let mut next = vec![];
                for (i, p) in parts.iter().enumerate() {
                    next.push((p, value::get(v, &Val::from(i))?));
                }
                next.extend(rest.iter().cloned());
                self.shapes(&next, at, env, then)
            }
            Shape::Object(parts) => self.fields(parts, v, rest, at, env, then),
        }
    }

    fn fields(
        &self,
        parts: &'p [(Node, Option<String>, Option<Shape>)],
        v: &Val,
        rest: &[(&'p Shape, Val)],
        at: &At,
        env: Env<'p>,
        then: &mut dyn FnMut(Env<'p>) -> Res,
    ) -> Res {
        let Some(((key, whole, into), parts)) = parts.split_first() else {
            return self.shapes(rest, at, env, then);
        };
        // A key is worked out on what is taken apart.
        self.each(key, &env, &At::off(v.clone()), &mut |key| {
            if key.as_str().is_none() {
                return Err(value::wrong_key(v, &key));
            }
            let found = value::get(v, &key)?;
            let env = match whole {
                Some(name) => env.var(name, found.clone()),
                None => env.clone(),
            };
            let mut after = |env: Env<'p>| self.fields(parts, v, rest, at, env, then);
            match into {
                Some(shape) => self.shapes(&[(shape, found)], at, env, &mut after),
                None => after(env),
            }
        })
    }

    fn reduce(&self, f: &'p Fold, env: &Env<'p>, at: At, out: Out) -> Res {
        self.go(&f.init, env, at.clone(), &mut |init| {
            let mut state = Some(init);
            self.each(&f.of, env, &at, &mut |v| {
                self.shape(&f.shape, &v, &at, env.clone(), &mut |env| {
                    let from = state.take().unwrap_or_else(|| at.made(Val::Null));
                    self.go(&f.update, &env, from, &mut |x| {
                        state = Some(x);
                        Ok(())
                    })
                })
            })?;
            out(state.take().unwrap_or_else(|| at.made(Val::Null)))
        })
    }

    fn foreach(&self, f: &'p Fold, env: &Env<'p>, at: At, out: Out) -> Res {
        self.go(&f.init, env, at.clone(), &mut |init| {
            let mut state = init;
            self.each(&f.of, env, &at, &mut |v| {
                self.shape(&f.shape, &v, &at, env.clone(), &mut |env| {
                    self.go(&f.update, &env, state.clone(), &mut |x| {
                        state = x.clone();
                        match &f.gives {
                            Some(gives) => self.go(gives, &env, x, out),
                            None => out(x),
                        }
                    })
                })
            })
        })
    }

    /// Every way an expression leads to, in what it is given.
    fn paths(&self, n: &'p Node, env: &Env<'p>, v: &Val) -> Result<Vec<Vec<Val>>, Stop> {
        let mut out = vec![];
        self.each_path(n, env, v, &mut |p| {
            out.push(p);
            Ok(())
        })?;
        Ok(out)
    }

    fn each_path(
        &self,
        n: &'p Node,
        env: &Env<'p>,
        v: &Val,
        f: &mut dyn FnMut(Vec<Val>) -> Res,
    ) -> Res {
        let at = At {
            v: v.clone(),
            way: Way::On(None),
        };
        self.go(n, env, at, &mut |x| f(x.path()?))
    }

    fn put(&self, how: Put, to: &'p Kid, with: &'p Kid, env: &Env<'p>, at: At, out: Out) -> Res {
        let one = |of: Val, new: Val| {
            self.update(to, env, of, &mut |old| {
                Ok(Some(match how {
                    Put::By(op) => value::two(op, old, new.clone())?,
                    Put::Alt if value::truth(&old) => old,
                    _ => new.clone(),
                }))
            })
        };
        // What was given is not needed any more, so that what nobody else
        // has of it is changed where it stands.
        if with.one && how != Put::Update {
            let new = self.value(with, env, &at)?;
            let (v, at) = (at.v, At { v: Val::Null, ..at });
            return out(at.made(one(v, new)?));
        }
        if how == Put::Update {
            let (v, at) = (at.v, At { v: Val::Null, ..at });
            let v = self.update(to, env, v, &mut |old| {
                let (mut new, id) = (None, self.label());
                until(
                    id,
                    self.go(with, env, At::off(old), &mut |x| {
                        new = Some(x.v);
                        Err(Stop::Break(id))
                    }),
                )?;
                Ok(new)
            })?;
            return out(at.made(v));
        }
        self.each(with, env, &at, &mut |new| {
            out(at.made(one(at.v.clone(), new)?))
        })
    }

    /// The same value with what stands at each way made anew; one that is
    /// given nothing is taken away.
    fn update(
        &self,
        to: &'p Node,
        env: &Env<'p>,
        mut v: Val,
        f: &mut dyn FnMut(Val) -> Result<Option<Val>, Stop>,
    ) -> V {
        let mut gone = vec![];
        for path in self.paths(to, env, &v)? {
            let new = f(value::get_path(&v, &path)?)?;
            match new {
                Some(new) => v = value::set_path(v, &path, new)?,
                None => gone.push(path),
            }
        }
        value::del_paths(v, gone)
    }

    /// Each value under one, and those under them; itself first.
    fn recurse(&self, f: Option<&'p Node>, env: &Env<'p>, at: At, out: Out) -> Res {
        // What is still to be given, the next last; and what ends it there.
        let mut left: Vec<Result<At, Stop>> = vec![Ok(at)];
        while let Some(x) = left.pop() {
            crate::stackless::step_of("jq").map_err(Stop::Over)?;
            let x = x?;
            let (under, why) = match f {
                Some(f) => self.all(f, env, x.clone()),
                None => {
                    let mut under = vec![];
                    if matches!(x.v, Val::List(_) | Val::Object(_)) {
                        self.items(&x, false, &mut |y| {
                            under.push(y);
                            Ok(())
                        })?;
                    }
                    (under, None)
                }
            };
            out(x)?;
            left.extend(why.map(Err));
            left.extend(under.into_iter().rev().map(Ok));
        }
        Ok(())
    }

    /// `while(when; next)`, `until`: again on what came of it.
    fn again(&self, name: &str, args: &'p [Node], env: &Env<'p>, at: At, out: Out) -> Res {
        let (when, next) = (&args[0], &args[1]);
        let mut left: Vec<Result<At, Stop>> = vec![Ok(at)];
        while let Some(x) = left.pop() {
            crate::stackless::step_of("jq").map_err(Stop::Over)?;
            let x = x?;
            // Whether it goes on, for each answer to the question.
            let mut on = vec![];
            self.each(when, env, &x, &mut |v| {
                on.push(value::truth(&v) == (name == "while"));
                Ok(())
            })?;
            let mut more = vec![];
            for on in on {
                match (on, name) {
                    (false, "until") => out(x.clone())?,
                    (false, _) => {}
                    (true, _) => {
                        if name != "until" {
                            out(x.clone())?;
                        }
                        let (under, why) = self.all(next, env, x.clone());
                        more.extend(under.into_iter().map(Ok));
                        more.extend(why.map(Err));
                    }
                }
            }
            left.extend(more.into_iter().rev());
        }
        Ok(())
    }

    /// Up to so many values, and then no more is worked out.
    fn most(&self, n: usize, f: &'p Node, env: &Env<'p>, at: At, out: Out) -> Res {
        if n == 0 {
            return Ok(());
        }
        let (mut left, id) = (n, self.label());
        until(
            id,
            self.go(f, env, at, &mut |x| {
                left -= 1;
                out(x)?;
                match left {
                    0 => Err(Stop::Break(id)),
                    _ => Ok(()),
                }
            }),
        )
    }

    /// Plays what is called. An expression to go on with is given back where
    /// the call is the last thing its asker does.
    #[allow(clippy::type_complexity)]
    fn call(
        &self,
        c: &'p Call,
        env: &Env<'p>,
        at: At,
        out: Out,
    ) -> Result<Option<(&'p Node, Env<'p>, At)>, Stop> {
        let (def, mut names) = match c.to {
            To::Engine => return self.engine(c, env, at, out).map(|()| None),
            To::Kept(i) => (&self.kept[i], Env::new()),
            To::Near => match near(c, env) {
                Some(Called::Way(n, names)) => return Ok(Some((n, names, at))),
                Some(Called::Def(def, names)) => (def, names),
                None => return fail(format!("`{}` is not there", c.name)),
            },
        };
        names = names.with(Is::Fun(def));
        // `f` is handed on as it is; `$x` is worked out, once for each value.
        let several = def.takes.iter().zip(&c.args);
        let several = several.filter(|(p, a)| p.is_var() && !a.one);
        if several.count() == 0 {
            for (p, a) in def.takes.iter().zip(&c.args) {
                let name = p.name();
                if p.is_way() {
                    let (n, e) = way(a, env).unwrap_or((a, env.clone()));
                    names = names.with(Is::Way(name, n, e));
                }
                if p.is_var() {
                    names = names.var(name, self.value(a, env, &at)?);
                }
            }
            return Ok(Some((&def.body, names, at)));
        }
        self.given(def, &c.args, 0, env, names, &at, out)?;
        Ok(None)
    }

    #[allow(clippy::too_many_arguments)]
    fn given(
        &self,
        def: &'p Def,
        args: &'p [Node],
        i: usize,
        env: &Env<'p>,
        names: Env<'p>,
        at: &At,
        out: Out,
    ) -> Res {
        // `$x` is what it gives, one after the other, and `x` the way to it.
        let Some(p) = def.takes.get(i) else {
            return self.go(&def.body, &names, at.clone(), out);
        };
        let (name, mut names) = (p.name(), names);
        if p.is_way() {
            let (n, e) = way(&args[i], env).unwrap_or((&args[i], env.clone()));
            names = names.with(Is::Way(name, n, e));
        }
        if !p.is_var() {
            return self.given(def, args, i + 1, env, names, at, out);
        }
        self.each(&args[i], env, at, &mut |v| {
            self.given(def, args, i + 1, env, names.clone().var(name, v), at, out)
        })
    }

    /// What the engine works out itself.
    fn engine(&self, c: &'p Call, env: &Env<'p>, at: At, out: Out) -> Res {
        let args = &c.args;
        match (c.name.as_str(), args.len()) {
            ("empty", 0) => Ok(()),
            ("error", 0) => Err(Stop::Fail(at.v)),
            ("error", 1) => self.each(&args[0], env, &at, &mut |v| Err(Stop::Fail(v))),
            ("path", 1) => {
                self.each_path(&args[0], env, &at.v, &mut |p| out(at.made(Val::from(p))))
            }
            ("recurse", 1) => self.recurse(Some(&args[0]), env, at, out),
            ("while" | "until", 2) => self.again(&c.name, args, env, at, out),
            ("repeat", 1) => loop {
                crate::stackless::step_of("jq").map_err(Stop::Over)?;
                self.go(&args[0], env, at.clone(), out)?;
            },
            ("first", 1) => self.most(1, &args[0], env, at, out),
            ("limit", 2) => self.each(&args[0], env, &at, &mut |n| {
                let n = value::whole(&n, "limit")?;
                match n < 0 {
                    true => fail("limit doesn't support negative count"),
                    false => self.most(n as usize, &args[1], env, at.clone(), out),
                }
            }),
            ("skip", 2) => self.each(&args[0], env, &at, &mut |n| {
                let mut left = value::whole(&n, "skip")?;
                if left < 0 {
                    return fail("skip doesn't support negative count");
                }
                self.go(&args[1], env, at.clone(), &mut |x| match left {
                    0 => out(x),
                    _ => {
                        left -= 1;
                        Ok(())
                    }
                })
            }),
            ("nth", 2) => self.each(&args[0], env, &at, &mut |n| {
                let n = value::whole(&n, "nth")?;
                if n < 0 {
                    return fail("nth doesn't support negative indices");
                }
                let mut last = None;
                let mut seen = 0;
                self.most(n as usize + 1, &args[1], env, at.clone(), &mut |x| {
                    seen += 1;
                    last = Some(x);
                    Ok(())
                })?;
                match last {
                    Some(x) if seen == n + 1 => out(x),
                    _ => Ok(()),
                }
            }),
            ("last", 1) => {
                let mut last = None;
                self.go(&args[0], env, at, &mut |x| {
                    last = Some(x);
                    Ok(())
                })?;
                last.map_or(Ok(()), out)
            }
            ("isempty", 1) => {
                let mut empty = true;
                self.most(1, &args[0], env, at.clone(), &mut |_| {
                    empty = false;
                    Ok(())
                })?;
                out(at.made(Val::Bool(empty)))
            }
            ("any" | "all", 2) => {
                let (any, id) = (c.name == "any", self.label());
                let mut found = false;
                until(
                    id,
                    self.go(&args[0], env, at.clone(), &mut |x| {
                        self.each(&args[1], env, &x, &mut |v| match value::truth(&v) == any {
                            true => {
                                found = true;
                                Err(Stop::Break(id))
                            }
                            false => Ok(()),
                        })
                    }),
                )?;
                out(at.made(Val::Bool(found == any)))
            }
            ("range", 3) => self.each(&args[0], env, &at, &mut |from| {
                self.each(&args[1], env, &at, &mut |to| {
                    self.each(&args[2], env, &at, &mut |by| {
                        value::range(&from, &to, &by, &mut |v| out(at.made(v)))
                    })
                })
            }),
            ("getpath", 1) => self.each(&args[0], env, &at, &mut |p| {
                let path = value::path(&p)?;
                let found = value::get_path(&at.v, &path)?;
                if matches!(at.way, Way::Off) {
                    return out(At::off(found));
                }
                at.found()?;
                let to = path
                    .iter()
                    .try_fold(at.clone(), |x, k| x.under(Val::Null, k))?;
                out(At { v: found, ..to })
            }),
            // What is asked of the value alone, with other values: the last
            // of them is the first worked out, as in jq.
            _ => self.plain(c, args.len(), vec![], env, &at, out),
        }
    }

    fn plain(
        &self,
        c: &'p Call,
        left: usize,
        given: Vec<Val>,
        env: &Env<'p>,
        at: &At,
        out: Out,
    ) -> Res {
        match left {
            0 => out(at.made(value::call(&c.name, &at.v, &given)?)),
            n => self.each(&c.args[n - 1], env, at, &mut |v| {
                let mut all = vec![v];
                all.extend(given.iter().cloned());
                self.plain(c, n - 1, all, env, at, out)
            }),
        }
    }
}

/// What stands in a value under a key. With a `?` after it, a value that has
/// no such place gives nothing.
fn look(x: &At, key: &Val, opt: bool, out: Out) -> Res {
    x.found()?;
    match value::get(&x.v, key) {
        Ok(v) => out(x.under(v, key)?),
        Err(Stop::Fail(_)) if opt => Ok(()),
        Err(why) => Err(why),
    }
}

/// Ends where the label is that it was broken off to.
fn until(id: u64, done: Res) -> Res {
    match done {
        Err(Stop::Break(to)) if to == id => Ok(()),
        done => done,
    }
}

fn near<'p>(c: &'p Call, env: &Env<'p>) -> Option<Called<'p>> {
    env.find(|x| match &x.is {
        Is::Fun(d) if d.name == c.name && d.takes.len() == c.args.len() => {
            Some(Called::Def(d, x.up.clone()))
        }
        Is::Way(k, n, e) if *k == c.name && c.args.is_empty() => Some(Called::Way(n, e.clone())),
        _ => None,
    })
}

/// What `f` stands for, where one function hands it on to another: the
/// expression itself, not one more name for it.
fn way<'p>(n: &'p Node, env: &Env<'p>) -> Option<(&'p Node, Env<'p>)> {
    match &n.e {
        E::Call(c) if c.to == To::Near && c.args.is_empty() => match near(c, env)? {
            Called::Way(n, e) => Some((n, e)),
            Called::Def(..) => None,
        },
        _ => None,
    }
}
