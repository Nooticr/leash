//! What any step says of itself: `with metadata { desk: "refunds" } wait 2d`.
//!
//! A task, a call, a run and a workflow written in place carry it themselves,
//! and it is said with what they did. Any other step has it on record beside
//! it (`step.marked`), and whatever stands inside a block has what the block
//! says, but for a name it says itself. It is no part of the plan, and changes
//! nothing of what a run does.

use crate::ast::{Facts, Step};
use serde_json::{json, Map, Value};

/// What a step that carries nothing itself says of itself: it stands just
/// before it.
#[derive(Debug, Clone)]
pub struct Noted {
    pub metadata: Map<String, Value>,
    /// The step, in a few words, and its number if it has one.
    pub step: String,
    pub of: Option<usize>,
    /// Which of these it is in its file. It counts apart from the steps: one
    /// more of them moves no other step.
    pub num: usize,
    pub line: usize,
}

impl Noted {
    /// Where it stands on the record, in the workflow at `addr`.
    pub fn at(&self, addr: &str, idx: &str) -> String {
        format!("{addr}.m{}{idx}", self.num)
    }

    pub fn said(&self, addr: &str, idx: &str) -> Value {
        let mut out = json!({"step": self.step, "metadata": self.metadata});
        if let Some(num) = self.of {
            out["of"] = json!(format!("{addr}.{num}{idx}"));
        }
        out
    }
}

/// Gives a step, and what stands inside it, what is said of it; whether it
/// carries that itself.
pub fn give(step: &mut Step, facts: &Map<String, Value>) -> bool {
    let list = |own: &mut Vec<(String, Value)>| {
        for (k, v) in facts {
            if !own.iter().any(|(name, _)| name == k) {
                own.push((k.clone(), v.clone()));
            }
        }
    };
    let map = |own: &mut Map<String, Value>| {
        for (k, v) in facts {
            own.entry(k.clone()).or_insert_with(|| v.clone());
        }
    };
    let held = |own: &mut Facts| map(own.get_or_insert_with(Default::default));
    let mut carries = false;
    match step {
        Step::Task(t) => {
            list(&mut t.metadata);
            carries = true;
        }
        Step::Call(c) => {
            held(&mut c.metadata);
            carries = true;
        }
        // (One that begins on its own, or in this one's place, says what it
        // is by itself.)
        Step::Run(r) if !r.background && !r.again => {
            held(&mut r.metadata);
            carries = true;
        }
        Step::Workflow(w) => {
            list(&mut w.body.marks.metadata);
            for s in &mut w.body.steps {
                give(s, facts);
            }
            carries = true;
        }
        Step::Noted(n) => {
            map(&mut n.metadata);
            carries = true;
        }
        _ => {}
    }
    let in_order = matches!(step, Step::Seq(_));
    for block in step.blocks_mut() {
        for s in block {
            carries |= give(s, facts) && in_order;
        }
    }
    carries
}
