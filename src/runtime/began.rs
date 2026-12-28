//! Where a failure began: the innermost step that broke, however many
//! workflows, branches and tries hand it on (SPEC §6, *What failed, as a
//! value*: `path`, `step`, `at`).
//!
//! A failure is its words on the way up. What is known of its beginning is
//! kept beside them by the run that plays the step, handed from a branch to
//! what stands around it, and written with the failure where it goes on
//! record.

use super::Runtime;
use crate::ast::Step;
use serde_json::{json, Value};

#[derive(Debug, Clone)]
pub(super) struct Began {
    /// Its words as it began: what stands around may say more before them.
    pub why: String,
    /// What was said after them on the way: that not all was put right.
    pub after: String,
    /// What the engine calls it, where the engine itself found it.
    pub code: Option<&'static str>,
    pub path: String,
    pub step: Option<String>,
    /// `main.leash:12`.
    pub at: String,
    /// The signals that were heard beside it, and that nothing was done with:
    /// they are the run's again once somebody goes on after it.
    pub back: Vec<String>,
}

impl Began {
    /// Whether it is the beginning of what is told as this.
    fn is_of(&self, why: &str) -> bool {
        let said = why.strip_suffix(self.after.as_str());
        said.is_some_and(|w| w.ends_with(&self.why))
    }
}

/// The name a step gives, and the word its place is told by where it gives
/// none: `main/pay/ensure`.
fn called(s: &Step) -> (Option<&str>, &'static str) {
    let (name, word): (Option<&String>, &'static str) = match s {
        Step::Task(t) => (Some(&t.name), "task"),
        Step::Workflow(w) => (Some(&w.name), "workflow"),
        Step::Run(r) => (Some(&r.out_name), "run"),
        Step::Ask(a) => (Some(&a.out_name), "ask"),
        Step::Call(c) => (Some(&c.out_name), "call"),
        Step::Let(name, ..) => (Some(name), "let"),
        Step::For(f) if f.again.is_some() => (f.bind.as_ref(), "try"),
        Step::For(f) => (f.bind.as_ref(), "for"),
        Step::Repeat(r) => (r.bind.as_ref(), "repeat"),
        Step::Race(r) => (r.bind.as_ref(), "race"),
        Step::WaitSignal(w) => (Some(&w.out_name), "wait"),
        Step::WaitHeld(w) => (w.out_name.as_ref(), "wait"),
        Step::If(_) => (None, "if"),
        Step::Listen(_) => (None, "listen"),
        Step::Stages(_) => (None, "stages"),
        Step::Go(_) => (None, "go"),
        Step::Branches(b) if b.lone => return called(&b.list[0].steps[0]),
        Step::Parallel(..) | Step::Branches(_) => (None, "parallel"),
        Step::Ensure(..) => (None, "ensure"),
        Step::Return(..) => (None, "return"),
        Step::Yield(..) => (None, "yield"),
        Step::Fail(f) if f.of_a_limit() => (None, "within"),
        Step::Fail(_) => (None, "fail"),
        Step::Say(s) => (None, s.word()),
        Step::Wait(_) => (None, "wait"),
        Step::Emit(_) => (None, "emit"),
        Step::Follow(_) => (None, "follow"),
        Step::Watch(_) => (None, "watch"),
        Step::Post(_) => (None, "post"),
        Step::Hold(_) => (None, "hold"),
        _ => (None, ""),
    };
    // (What the compiler named itself is no name of the program.)
    let own = name.filter(|n| !n.is_empty() && !n.contains('\u{b7}') && !n.starts_with('_'));
    (own.map(String::as_str), word)
}

impl Runtime<'_, '_> {
    /// These steps end in a failure: where it began, unless a step inside
    /// has said so. `before`: how many had begun when this step did.
    pub(super) fn began_in(&mut self, why: &str, s: &Step, before: u32, path: &str, idx: &str) {
        if self.known_since(why, before) {
            return;
        }
        let (name, word) = called(s);
        let path = match name.unwrap_or(word) {
            "" => path.to_string(),
            last => format!("{path}/{last}{idx}"),
        };
        self.keep_beginning(why, path, name.map(String::from), s.line());
    }

    /// The same of what is no step: a workflow whose result is refused.
    pub(super) fn began_at(&mut self, why: &str, before: u32, path: &str, line: usize) {
        if !self.known_since(why, before) {
            self.keep_beginning(why, path.to_string(), None, line);
        }
    }

    fn known_since(&self, why: &str, before: u32) -> bool {
        let known = self.began.as_ref();
        self.began_n != before && known.is_some_and(|b| b.is_of(why))
    }

    fn keep_beginning(&mut self, why: &str, path: String, step: Option<String>, line: usize) {
        let at = self.file.place(line);
        self.hands_up(Some(Box::new(Began {
            why: why.to_string(),
            after: String::new(),
            code: crate::failure::code_given(why),
            path,
            step,
            at,
            back: vec![],
        })));
    }

    /// A branch has failed what stands around it: where that began is the
    /// block's to tell now.
    pub(super) fn hands_up(&mut self, b: Option<Box<Began>>) {
        if b.is_some() {
            self.began_n = self.began_n.wrapping_add(1);
            self.began = b;
        }
    }

    /// The same, of a failure on record.
    pub(super) fn began_as(&mut self, why: &str, f: &Value) {
        let Some(path) = f["path"].as_str() else {
            return;
        };
        self.hands_up(Some(Box::new(Began {
            why: why.to_string(),
            after: String::new(),
            code: f["code"].as_str().and_then(crate::failure::own),
            path: path.to_string(),
            step: f["step"].as_str().map(String::from),
            at: f["at"].as_str().unwrap_or("").to_string(),
            back: vec![],
        })));
    }

    /// These signals had been heard beside what has failed.
    pub(super) fn heard_beside(&mut self, back: Vec<String>) {
        if let Some(b) = &mut self.began {
            b.back.extend(back);
        }
    }

    /// Somebody goes on after this failure: the line that says so gives them
    /// back.
    pub(super) fn gives_back(&mut self, why: &str, d: &mut Value) {
        let of = self.began.as_mut().filter(|b| b.is_of(why));
        let back = of.map(|b| std::mem::take(&mut b.back));
        if let Some(back) = back.filter(|b| !b.is_empty()) {
            d["back"] = json!(back);
        }
    }

    /// Where the failure that says this began, if it is the last there was.
    pub(super) fn beginning(&self, why: &str) -> Option<&Began> {
        self.began.as_deref().filter(|b| b.is_of(why))
    }
}

/// What a failure's data says of its beginning besides what it says itself.
pub(super) fn told(b: Option<&Began>, given: bool, out: &mut serde_json::Map<String, Value>) {
    let Some(b) = b else { return };
    let mut put = |k: &str, v: Value| {
        if !v.is_null() && !out.contains_key(k) {
            out.insert(k.into(), v);
        }
    };
    put("step", json!(b.step));
    put("path", json!(b.path));
    if !b.at.is_empty() {
        put("at", json!(b.at));
    }
    if !given {
        put("code", json!(b.code));
    }
}
