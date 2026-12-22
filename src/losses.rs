//! What an `isolated` loop lost, and nothing reads. A step that fails in
//! such a loop leaves the run going, and only the name after `isolated as`
//! says so: a program that never reads it ends its day as if the work were
//! done. A name that begins with `_` says that this is meant.

use crate::ast::{File, Step};

/// The `isolated` loops whose losses no step of their workflow reads: the
/// line of each, and the name.
pub fn unread(f: &File) -> Vec<(usize, String)> {
    let mut out = vec![];
    for w in &f.workflows {
        let mut named = vec![];
        walk(&w.body.steps, &mut named);
        if named.is_empty() {
            continue;
        }
        // The tree as it is written out, where a name that is read is a
        // `Var` whatever it stands in. Two loops of one workflow that give
        // their losses the same name are read together.
        let tree = format!("{:?}", w.body);
        named.retain(|(_, n)| !tree.contains(&format!("Var({n:?})")));
        out.append(&mut named);
    }
    out.sort();
    out.dedup();
    out
}

fn walk(steps: &[Step], out: &mut Vec<(usize, String)>) {
    for s in steps {
        let lost = match s {
            Step::For(f) => f.isolated.as_ref(),
            Step::Race(r) => r.isolated.as_ref(),
            _ => None,
        };
        if let Some(n) = lost.filter(|n| !n.starts_with('_')) {
            out.push((s.line(), n.clone()));
        }
        if let Step::Workflow(w) = s {
            walk(&w.body.steps, out);
        }
        for b in s.blocks() {
            walk(b, out);
        }
    }
}

/// What `leash check` says of them.
pub fn warnings(f: &File) -> Vec<(usize, String)> {
    unread(f)
        .into_iter()
        .map(|(line, n)| {
            let why = format!(
                "nothing reads `{n}`, what this `isolated` block lost: a step that fails here is told by no report. Read it, or name it `_{n}` if the loss does not matter"
            );
            (line, why)
        })
        .collect()
}
