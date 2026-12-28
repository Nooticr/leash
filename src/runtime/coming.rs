//! `for s in answer.sentences as it comes { ... }`: a loop that begins on an
//! answer while the model is still writing it.
//!
//! It is the loop after the task, begun early and nothing else: once the
//! task has ended the loop is played as it always was, over the result that
//! was accepted, and what was done beside the task is read back from the
//! journal. So a run played again, a test, and a host that hears an answer
//! only when it is whole all play the same program.
//!
//! What a piece says has passed no check: the `ensure`s are of the whole.
//! When the answer is refused, or the model is asked again because the
//! process died, the pieces that say the same at the same place stand; from
//! the first that differs on, the new ones are items of their own, and the
//! old ones are left behind (`loop.enough` says which items count).

use super::*;
use crate::host::Finish;
use crate::race::Places;
use crate::work::Partial;

/// How long before what has been written is looked at again.
const LOOK: Duration = Duration::from_millis(15);

/// What a model is writing, as the loop beside its task reads it.
#[derive(Clone)]
pub(super) struct Writing {
    /// The task it is the answer of.
    pub at: String,
    pub partial: Arc<Mutex<Partial>>,
    /// Its words are the answer, not what it hands in.
    pub in_words: Arc<AtomicBool>,
}

/// The pieces a loop has begun on, in the order they were begun, and those
/// of them the answer still has.
#[derive(Default)]
struct Begun {
    now: Vec<(usize, String)>,
    next: usize,
}

impl Begun {
    /// How many of these, from the first, are still what was begun on.
    fn same(&self, prints: &[String]) -> usize {
        let both = self.now.iter().zip(prints);
        both.take_while(|((_, had), new)| had == *new).count()
    }

    /// The piece at `at`, that says `print`, is begun on: its number, and
    /// whether it is a new one.
    fn piece(&mut self, at: usize, print: &str) -> (usize, bool) {
        if let Some((n, _)) = self.now.get(at).filter(|(_, had)| had == print) {
            return (*n, false);
        }
        self.place(at, self.next, print.to_string());
        (self.next - 1, true)
    }

    fn place(&mut self, at: usize, n: usize, print: String) {
        self.now.truncate(at);
        self.now.push((n, print));
        self.next = self.next.max(n + 1);
    }
}

/// A piece as the journal knows it again.
fn print(v: &Value) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in canonical(v).bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
    }
    format!("{h:016x}")
}

/// `answer.points` in `for p in answer.points as it comes`: the names after
/// the first.
fn path(e: &Expr) -> Option<Vec<&str>> {
    match e {
        Expr::Var(_) => Some(vec![]),
        Expr::Field(o, name) => {
            let mut p = path(o)?;
            p.push(name);
            Some(p)
        }
        _ => None,
    }
}

/// How a text is cut into pieces, where it is.
fn cut(name: &str, text: &str, whole: bool) -> Option<Vec<String>> {
    // Up to the last line that has ended.
    let ended = || match whole {
        true => text,
        false => &text[..text.rfind('\n').map_or(0, |i| i + 1)],
    };
    Some(match name {
        "sentences" => expr::sentences(text, whole),
        "lines" => ended().lines().map(String::from).collect(),
        "paragraphs" if whole => expr::paragraphs(text),
        "paragraphs" => {
            let lines: Vec<&str> = ended().lines().collect();
            let blank = lines.iter().rposition(|l| l.trim().is_empty());
            expr::paragraphs(&lines[..blank.unwrap_or(0)].join("\n"))
        }
        _ => return None,
    })
}

/// The type of an item of the list at `path` of a value of type `t`.
fn item_type(t: &Type, path: &[&str], f: &File) -> Option<Type> {
    let mut t = t.clone();
    for name in path {
        let Type::Named(n) = f.under(&t) else {
            return None;
        };
        let field = f.type_decl(n)?.fields.iter().find(|(k, _)| k == name)?;
        t = field.1.clone();
    }
    match f.under(&t).clone() {
        Type::List(inner) => Some(*inner),
        _ => None,
    }
}

/// The pieces of an answer that are whole, of what has been written of it.
fn pieces(p: &Partial, in_words: bool, t: &Task, f: &For, file: &File) -> Vec<Value> {
    let Some(names) = path(&f.iter) else {
        return vec![];
    };
    // Handed in, or answered as the JSON it was asked for.
    let json = match p.submitted.trim().is_empty() {
        true => p.text.as_str(),
        false => p.submitted.as_str(),
    };
    let texts = |all: Vec<String>| all.into_iter().map(Value::String).collect();
    if in_words {
        let [name] = names[..] else { return vec![] };
        return cut(name, p.said().trim_start(), false).map_or(vec![], texts);
    }
    let Some(so_far) = crate::work::begun_value(json) else {
        return vec![];
    };
    let mut v = expr::handed_in(&so_far, &t.out_name, &t.out_type, file);
    for (i, name) in names.iter().enumerate() {
        if let (Value::String(text), true) = (&v, i + 1 == names.len()) {
            let whole = crate::work::begun_whole(json, &t.out_name, &names[..i]);
            return cut(name, text, whole).map_or(vec![], texts);
        }
        v = v[*name].clone();
    }
    let (Value::Array(mut items), Some(of)) = (v, item_type(&t.out_type, &names, file)) else {
        return vec![];
    };
    // The last of them may be cut anywhere: a number, a list, a text.
    if !crate::work::begun_whole(json, &t.out_name, &names) {
        items.pop();
    }
    let good = |x: &Value| conform(x, &of, file).is_ok();
    let items = items.into_iter().map(|x| crate::expr::whole(x, &of, file));
    items.take_while(good).collect()
}

impl<'a> Runtime<'a, '_> {
    /// Where, among these steps, a task is followed by a loop over what it
    /// is writing: on a host that hears a model as it writes.
    pub(super) fn coming_at(&self, steps: &'a [Step]) -> Option<usize> {
        if steps.len() < 2 || self.debug.is_some() || !self.host.hears_as_written() {
            return None;
        }
        steps
            .windows(2)
            .position(|w| matches!(w, [Step::Task(_), Step::For(f)] if f.coming))
    }

    /// These steps, with the loop after task `i` begun beside it.
    pub(super) fn steps_coming(
        &mut self,
        i: usize,
        steps: &'a [Step],
        addr: &str,
        path: &str,
        idx: &str,
    ) -> R<Flow> {
        for part in [&steps[..i], &steps[i..=i]] {
            let flow = match (part, &steps[i + 1]) {
                ([], _) => Flow::Next,
                ([Step::Task(t)], Step::For(f)) if part.as_ptr() == steps[i..].as_ptr() => {
                    self.task_and_loop(part, t, f, addr, path, idx)?
                }
                _ => self.steps(part, addr, path, idx)?,
            };
            if !matches!(flow, Flow::Next) {
                return Ok(flow);
            }
        }
        self.steps(&steps[i + 1..], addr, path, idx)
    }

    fn task_and_loop(
        &mut self,
        task: &'a [Step],
        t: &'a Task,
        f: &'a For,
        addr: &str,
        path: &str,
        idx: &str,
    ) -> R<Flow> {
        let at = format!("{addr}.{}{idx}", t.num);
        let done = self.journal.done(&at).is_some();
        let (Some(mut one), Some(mut two), false) = (self.host.fork(), self.host.fork(), done)
        else {
            return self.steps(task, addr, path, idx);
        };
        let writing = Writing {
            at,
            partial: Arc::default(),
            in_words: Arc::default(),
        };
        // The first of the two to fail has failed both, as in a `parallel`.
        let (task_over, loop_over) = (Finish::default(), Finish::default());
        let mut asked = self.worker(&mut *one);
        asked.halt = asked.halt.clone().or(loop_over.halt());
        asked.beside = true;
        asked.writing = Some(writing.clone());
        let mut early = self.worker(&mut *two);
        early.halt = early.halt.clone().or(task_over.halt());
        early.beside = true;
        let ended = AtomicBool::new(false);
        // The piece the loop waits at.
        let mut waits: Vec<(usize, HashMap<String, Value>, Walk)> = vec![];
        let (r, produced, begun) = std::thread::scope(|sc| {
            let (early, ended_, writing) = (&mut early, &ended, &writing);
            let (loop_over, waits) = (&loop_over, &mut waits);
            let beside = sc.spawn(move || {
                let its = (addr, path, idx);
                let r = early.pieces_played(t, f, writing, ended_, its, waits);
                if matches!(r, Err(Stop::Failed(_))) {
                    loop_over.fell();
                }
                r
            });
            let _unwinding = LetGoOnPanic(&ended);
            asked.scopes.push(HashMap::new());
            let r = asked.steps(task, addr, path, idx);
            let produced = asked.scopes.pop().unwrap_or_default();
            ended.store(true, Ordering::SeqCst);
            if matches!(r, Err(Stop::Failed(_) | Stop::Cancelled)) {
                task_over.fell();
            }
            let begun = beside
                .join()
                .unwrap_or_else(|e| std::panic::resume_unwind(e));
            (r, produced, begun)
        });
        for w in [&mut asked, &mut early] {
            self.skew_ms = self.skew_ms.max(w.skew_ms);
            self.words.append(&mut w.words);
        }
        drop((asked, early));
        drop((one, two));
        let places = Places::under(task, addr, idx);
        self.notes_left(places.begin(), |a| places.has(a));
        if matches!(r, Err(Stop::Failed(_) | Stop::Cancelled)) {
            let waits = self.wind_up(waits, |w, i, scope| {
                w.item_again(f, scope, addr, path, &format!("{idx}[{i}]"))
            });
            if waits {
                return Err(Stop::Waiting);
            }
        }
        // An item that failed is why the task was stopped, not the reverse.
        if let Err(Stop::Failed(why)) = begun {
            if self.halted().is_none() && !matches!(r, Err(Stop::Failed(_))) {
                return Err(Stop::Failed(why));
            }
        }
        let flow = r?;
        for (name, v) in produced {
            self.bind(&name, v);
        }
        Ok(flow)
    }

    /// The loop, played beside its task on what the model has written: each
    /// piece as soon as it is whole, until the task ends.
    fn pieces_played(
        &mut self,
        t: &'a Task,
        f: &'a For,
        writing: &Writing,
        ended: &AtomicBool,
        (addr, path, idx): (&str, &str, &str),
        waits: &mut Vec<(usize, HashMap<String, Value>, Walk)>,
    ) -> R<()> {
        let place = format!("{addr}{idx}");
        let mut begun = self.pieces_begun(f, &place);
        // What each piece played left, read by the next (`previous(name)`).
        let mut left: Vec<HashMap<String, Value>> = vec![];
        let mut had = (usize::MAX, usize::MAX);
        let mut all: (Vec<Value>, Vec<String>) = Default::default();
        while !ended.load(Ordering::SeqCst) {
            if self.halted().is_some() {
                return Err(Stop::Cancelled);
            }
            let now = {
                let p = writing.partial.lock().unwrap_or_else(|e| e.into_inner());
                let long = (p.text.len(), p.submitted.len());
                (long != had).then(|| (long, p.clone()))
            };
            if let Some((long, p)) = now {
                had = long;
                let in_words = writing.in_words.load(Ordering::SeqCst);
                let items = pieces(&p, in_words, t, f, self.file);
                let prints = items.iter().map(print).collect();
                all = (items, prints);
                // Another answer than the one begun on: gone back to where
                // the two part. One that has only begun again says nothing.
                let same = begun.same(&all.1);
                if same < all.1.len().min(left.len()) {
                    left.truncate(same);
                }
            }
            let at = left.len();
            let Some(item) = all.0.get(at) else {
                std::thread::sleep(LOOK);
                continue;
            };
            let (n, new) = begun.piece(at, &all.1[at]);
            if new {
                self.emit(
                    &place,
                    path,
                    "item.came",
                    key_of(&[&f.seq.to_string(), &n.to_string()]),
                    json!({"seq": f.seq, "item": n, "at": at, "print": all.1[at]}),
                );
            }
            let none = HashMap::new();
            let mut scope = carry(left.last().unwrap_or(&none));
            scope.insert(f.var.clone(), item.clone());
            self.scopes.push(scope.clone());
            let around = self.item_at.replace(self.scopes.len() - 1);
            self.yields.push(vec![]);
            let (whole, walk) = (self.journal.clone(), Walk::default());
            self.journal = whole.walking(&walk);
            let r = self.item_steps(f, addr, path, &format!("{idx}[{n}]"));
            self.journal = whole;
            self.yields.pop();
            self.item_at = around;
            let made = self.scopes.pop().unwrap_or_default();
            match r {
                Ok(Flow::Next | Flow::Continue) => left.push(made),
                // The loop after the task says it broke, if it did.
                Ok(_) => return Ok(()),
                Err(Stop::Waiting) => {
                    waits.push((n, scope, walk));
                    return Ok(());
                }
                Err(stop) => return Err(stop),
            }
        }
        Ok(())
    }

    fn pieces_begun(&self, f: &For, place: &str) -> Begun {
        let mut begun = Begun::default();
        self.journal.with(|j| {
            for e in j.of_kind("item.came") {
                let d = &e["data"];
                if e["addr"] == place && d["seq"] == f.seq {
                    let at = |k: &str| d[k].as_u64().unwrap_or(0) as usize;
                    let print = d["print"].as_str().unwrap_or("").to_string();
                    begun.place(at("at"), at("item"), print);
                }
            }
        });
        begun
    }

    /// The number each item of an answer that was accepted is played under,
    /// and how many were begun on in all; none when it is its place in the
    /// list, as in any loop.
    pub(super) fn pieces_numbered(
        &self,
        f: &For,
        place: &str,
        items: &[Value],
    ) -> Option<(Vec<usize>, usize)> {
        if !f.coming {
            return None;
        }
        let mut begun = self.pieces_begun(f, place);
        let numbers: Vec<usize> = items
            .iter()
            .enumerate()
            .map(|(at, v)| begun.piece(at, &print(v)).0)
            .collect();
        (begun.next != numbers.len()).then_some((numbers, begun.next))
    }

    /// Says which of the items begun on are the answer's.
    pub(super) fn pieces_left(
        &mut self,
        f: &For,
        (numbers, of): &(Vec<usize>, usize),
        (addr, path, idx): (&str, &str, &str),
    ) {
        let left = Places::of([f.steps.as_slice()], addr, idx);
        self.emit(
            &format!("{addr}{idx}"),
            path,
            "loop.enough",
            f.seq as u32,
            json!({"seq": f.seq, "def": f.def, "items": numbers, "of": of, "came": true,
                "left": {"at": left.shown(), "but": numbers}}),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut_at(name: &str, text: &str, n: usize) -> Vec<String> {
        cut(name, &text[..n], false).unwrap()
    }

    #[test]
    fn a_piece_cut_early_is_a_piece_of_the_whole() {
        let texts = [
            "Hello there. It is 3.5 km away, says Dr. Smith! Is it? \"Yes.\" He left.",
            "1. Open the box.\n2. Read it\n\nThen call J. Doe, e.g. at noon... Or later.\nDone",
            "\n\n  One line\n \nTwo.   Three?!  four. Five\r\n\r\nsix\n",
            "これは一つ。これは二つ！ 終わり",
            "",
        ];
        for text in texts {
            for name in ["sentences", "lines", "paragraphs"] {
                let whole = cut(name, text, true).unwrap();
                let mut most = 0;
                for n in (0..=text.len()).filter(|n| text.is_char_boundary(*n)) {
                    let some = cut_at(name, text, n);
                    assert!(
                        whole.starts_with(&some),
                        "{name} {n}: {some:?} of {whole:?}"
                    );
                    assert!(some.len() >= most, "{name} {n}: {some:?} took one back");
                    most = some.len();
                }
            }
        }
    }

    #[test]
    fn a_piece_keeps_its_number_while_it_says_the_same() {
        let mut b = Begun::default();
        assert_eq!(b.piece(0, "a"), (0, true));
        assert_eq!(b.piece(1, "b"), (1, true));
        assert_eq!(b.piece(2, "c"), (2, true));
        // Asked again: the first says the same, the second does not.
        assert_eq!(b.same(&["a".into(), "x".into()]), 1);
        assert_eq!(b.piece(0, "a"), (0, false));
        assert_eq!(b.piece(1, "x"), (3, true));
        assert_eq!(b.now.len(), 2);
        assert_eq!(b.piece(2, "c"), (4, true));
    }
}
