//! The plan: every step of a workflow with the address it will keep for the
//! whole run. It is known before anything executes, which is what lets a
//! viewer say "step 2 of 3" without asking an agent where it is.

use crate::ast::*;
use crate::lexer::{lex, Tok};
use sha2::{Digest, Sha256};

/// A fingerprint of the program, blind to comments and layout. A run records
/// it and refuses to resume under a different one.
pub fn plan_hash(src: &str) -> String {
    plan_hash_of(&[src], &[])
}

/// The fingerprint of a whole program: its `.leash` sources, read word by
/// word, and the text files it imports, read as they are. A prompt in a
/// Markdown file is part of the program: changing it changes the plan.
pub fn plan_hash_of(sources: &[&str], texts: &[&str]) -> String {
    let mut h = Sha256::new();
    for src in sources {
        match lex(src) {
            Ok(tokens) => {
                for t in tokens {
                    let piece = match t.tok {
                        Tok::Ident(s) | Tok::Dur(s) | Tok::Dec(s) => s,
                        Tok::Str(s) => format!("{s:?}"),
                        Tok::Int(n) => n.to_string(),
                        Tok::Sym(s) => s.to_string(),
                        Tok::Eof => String::new(),
                    };
                    h.update(piece.as_bytes());
                    h.update([0]);
                }
            }
            // Never a blank fingerprint: what cannot be read word by word is
            // read as it is.
            Err(_) => h.update(src.as_bytes()),
        }
        h.update([1]);
    }
    for t in texts {
        h.update(t.as_bytes());
        h.update([2]);
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

pub fn render(f: &File, root: &Workflow) -> String {
    let mut out = String::new();
    workflow(f, root, "1", 0, "workflow", &mut out);
    out
}

fn line(out: &mut String, addr: &str, depth: usize, name: &str, kind: &str, extra: &str) {
    out.push_str(&format!(
        "{addr:<16}{}{name:<w$} {kind}  {extra}\n",
        "  ".repeat(depth),
        w = 26usize.saturating_sub(depth * 2)
    ));
}

fn workflow(f: &File, w: &Workflow, addr: &str, depth: usize, kind: &str, out: &mut String) {
    let mut extra = vec![];
    if let Some(a) = w.body.autonomy {
        extra.push(format!("autonomy={}", a.name()));
    }
    if let Some(c) = w.body.budget.as_ref().and_then(|b| b.credits) {
        extra.push(format!("credits={c}"));
    }
    line(out, addr, depth, &w.name, kind, &extra.join(" "));
    steps(f, &w.body.steps, addr, depth + 1, "", out);
}

fn steps(f: &File, list: &[Step], addr: &str, depth: usize, idx: &str, out: &mut String) {
    for s in list {
        match s {
            Step::Task(t) => {
                let mut extra =
                    format!("tools=[{}] ensure x{}", t.tools.join(", "), t.ensures.len());
                if let Some(a) = t.autonomy {
                    extra.push_str(&format!(" autonomy={}", a.name()));
                }
                line(
                    out,
                    &format!("{addr}.{}{idx}", t.num),
                    depth,
                    &t.name,
                    "task    ",
                    &extra,
                );
            }
            Step::Workflow(w) => workflow(
                f,
                w,
                &format!("{addr}.{}{idx}", w.num),
                depth,
                "workflow",
                out,
            ),
            Step::Run(r) if r.background => line(
                out,
                &format!("{addr}.{}{idx}", r.num),
                depth,
                &r.target,
                "spawn   ",
                "a run of its own, not waited for",
            ),
            Step::Run(r) => {
                if let Some(target) = f.workflow(&r.target) {
                    workflow(
                        f,
                        target,
                        &format!("{addr}.{}{idx}", r.num),
                        depth,
                        "workflow (run)",
                        out,
                    );
                }
            }
            Step::Ask(a) => line(
                out,
                &format!("{addr}.{}{idx}", a.num),
                depth,
                &a.out_name,
                "ask     ",
                &format!("{} decides", a.role),
            ),
            // `start` … `await`: the started workflow, beside what follows it.
            Step::Parallel(list, _) if matches!(list.last(), Some(Step::Seq(_))) => {
                line(
                    out,
                    &format!("{addr}{idx}"),
                    depth,
                    "start, until its await",
                    "",
                    "",
                );
                steps(f, list, addr, depth + 1, idx, out);
            }
            Step::Parallel(list, _) => {
                line(out, &format!("{addr}{idx}"), depth, "parallel", "", "");
                steps(f, list, addr, depth + 1, idx, out);
            }
            Step::Seq(list) => steps(f, list, addr, depth, idx, out),
            Step::Let(..) | Step::Fail(..) => {}
            Step::Say(say) => line(
                out,
                &format!("{addr}.{}{idx}", say.num),
                depth,
                "say",
                "say     ",
                "",
            ),
            Step::Wait(w) => line(
                out,
                &format!("{addr}.{}{idx}", w.num),
                depth,
                "wait",
                "wait    ",
                &w.time,
            ),
            Step::WaitSignal(w) => line(
                out,
                &format!("{addr}.{}{idx}", w.num),
                depth,
                &w.out_name,
                "wait    ",
                &format!("for signal {}, at most {}", w.signal, w.timeout),
            ),
            Step::Follow(fo) => {
                line(
                    out,
                    &format!("{addr}.{}{idx}", fo.num),
                    depth,
                    "follow",
                    "follow  ",
                    &format!(
                        "every {} for {} until {}",
                        fo.every, fo.within, fo.until_src
                    ),
                );
                steps(f, &fo.look, addr, depth + 1, &format!("{idx}[i]"), out);
                steps(f, &fo.steps, addr, depth + 1, &format!("{idx}[i]"), out);
            }
            Step::Watch(w) => {
                steps(f, &w.look, addr, depth, idx, out);
                line(
                    out,
                    &format!("{addr}.{}{idx}", w.num),
                    depth,
                    &w.signal,
                    "watch   ",
                    &format!("emits {} for each new item by {}", w.signal, w.key_src),
                )
            }
            Step::Call(c) => line(
                out,
                &format!("{addr}.{}{idx}", c.num),
                depth,
                &c.out_name,
                "call    ",
                &format!("{}, by the engine itself", c.tool),
            ),
            Step::Emit(e) => {
                let who: Vec<&str> = f
                    .listeners(&e.signal)
                    .iter()
                    .map(|(w, _)| w.name.as_str())
                    .collect();
                line(
                    out,
                    &format!("{addr}.{}{idx}", e.num),
                    depth,
                    &e.signal,
                    "emit    ",
                    &if who.is_empty() {
                        "nobody listens".to_string()
                    } else {
                        format!("begins {}", who.join(", "))
                    },
                )
            }
            Step::Keep(k) => line(
                out,
                &format!("{addr}.{}{idx}", k.num),
                depth,
                &k.label(),
                "keep    ",
                k.says(),
            ),
            Step::Post(po) => line(
                out,
                &format!("{addr}.{}{idx}", po.num),
                depth,
                &po.metric,
                "post    ",
                if po.add {
                    "added to the team's figure"
                } else {
                    "sets the team's figure"
                },
            ),
            Step::If(i) => {
                line(
                    out,
                    &format!("{addr}{idx}"),
                    depth,
                    &format!("if {}", i.src),
                    "",
                    "",
                );
                steps(f, &i.then, addr, depth + 1, idx, out);
                if !i.els.is_empty() {
                    line(out, &format!("{addr}{idx}"), depth, "else", "", "");
                    steps(f, &i.els, addr, depth + 1, idx, out);
                }
            }
            Step::Repeat(r) => {
                let letter =
                    (b'i' + (addr.matches('[').count() + idx.matches('[').count()) as u8) as char;
                line(
                    out,
                    &format!("{addr}{idx}"),
                    depth,
                    &if r.unbounded {
                        format!("repeat until {}", r.src)
                    } else {
                        format!("repeat up to {} until {}", r.max, r.src)
                    },
                    "",
                    "",
                );
                steps(
                    f,
                    &r.steps,
                    addr,
                    depth + 1,
                    &format!("{idx}[{letter}]"),
                    out,
                );
            }
            Step::For(l) => {
                // One letter per nesting level: [i], then [i][j].
                let letter =
                    (b'i' + (addr.matches('[').count() + idx.matches('[').count()) as u8) as char;
                steps(f, &l.steps, addr, depth, &format!("{idx}[{letter}]"), out);
            }
            // Where a loop may be left early: what follows is not owed.
            Step::Break(_) => line(
                out,
                &format!("{addr}{idx}"),
                depth,
                "break",
                "",
                "no later item is begun",
            ),
            Step::Continue(_) => line(
                out,
                &format!("{addr}{idx}"),
                depth,
                "continue",
                "",
                "the rest of this item is not played",
            ),
            _ => {}
        }
    }
}
