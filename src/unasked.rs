//! What `autonomy: ask` does not hold. It puts each *task* of a workflow to a
//! person before it runs; a `call` the program makes itself is no task, and
//! goes out as it is written. A workflow that says `autonomy: ask` and then
//! calls a tool that acts, with nobody asked before, reads as if it were
//! held, and is not.

use crate::ast::{tool_matches, Autonomy, File, Policy, Step};

/// What `leash check` warns of: each such call, and what would hold it.
pub fn warnings(f: &File) -> Vec<(usize, String)> {
    let mut out = vec![];
    for w in &f.workflows {
        if w.body.autonomy != Some(Autonomy::Ask) {
            continue;
        }
        let who = w.body.access.as_ref().and_then(|a| a.decide.first());
        let who = who.map_or("owner", String::as_str);
        let mut calls = vec![];
        walk(f, &w.body.steps, &mut false, &mut calls);
        out.extend(calls.into_iter().map(|(line, tool)| {
            (line, format!(
                "`autonomy: ask` asks before each task of `{}`, and this call is no task: `{tool}` goes out with nobody asked. `approve tool_call {tool} by {who}` in the policy holds it, or an `ask` before it",
                w.name
            ))
        }));
    }
    out
}

/// The calls of tools that act that nobody is asked about; `asked`: a person
/// has been asked something on the way.
fn walk(f: &File, steps: &[Step], asked: &mut bool, out: &mut Vec<(usize, String)>) {
    for s in steps {
        match s {
            Step::Ask(_) => *asked = true,
            Step::Call(c) if !*asked => {
                let full = f.full_tool(&c.tool).unwrap_or_else(|| c.tool.clone());
                if crate::unrecorded::acts(f, &full) && !held(f, &full) {
                    out.push((c.line, full));
                }
            }
            Step::Workflow(w) if w.body.autonomy.is_none() => walk(f, &w.body.steps, asked, out),
            _ => {}
        }
        for b in s.blocks() {
            walk(f, b, &mut asked.clone(), out);
        }
    }
}

/// Whether a line of the policy puts calls of this tool to a person.
fn held(f: &File, full: &str) -> bool {
    let approved = |p: &Policy| matches!(p, Policy::Approve(of, ..) if tool_matches(of, full));
    f.policy.iter().any(approved) || f.autonomy_rules.iter().any(|r| r.covers(f, full))
}
