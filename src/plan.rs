//! The plan: every step of a workflow with the address it will keep for the
//! whole run. It is known before anything executes, which is what lets a
//! viewer say "step 2 of 3" without asking an agent where it is.

use crate::ast::*;
use crate::lexer::{lex, Tok};
use serde_json::{json, Map, Value};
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

/// One step of the plan, as `leash plan` shows it: its address, what it
/// is, where it is written, and the steps it holds. The text of `leash plan`
/// and its JSON are both read from this tree.
#[derive(Debug, Clone)]
pub struct Node {
    pub addr: String,
    pub name: String,
    /// What it is: `task`, `ask`, `call`, `run`, `workflow`, `if`, `branch`,
    /// `match arm`, `for`, `repeat`, `parallel`, `start`, `say`, `wait`, ...
    pub kind: &'static str,
    /// The kind as the text shows it, in its column.
    text_kind: &'static str,
    /// What the text says beside it.
    extra: String,
    /// How far in the text indents it.
    depth: usize,
    /// It has a line of its own in the text (a `for`, or the branch an `if`
    /// takes, has none: its steps stand for it).
    shown: bool,
    /// The line as the program numbers it (its file times `FILE_SPAN`).
    pub line: usize,
    /// What only this kind of step says: a task's agent, an ask's role.
    pub detail: Map<String, Value>,
    pub children: Vec<Node>,
}

impl Node {
    #[allow(clippy::too_many_arguments)]
    fn new(
        addr: String,
        name: &str,
        kind: &'static str,
        text_kind: &'static str,
        extra: String,
        depth: usize,
        line: usize,
    ) -> Node {
        Node {
            addr,
            name: name.to_string(),
            kind,
            text_kind,
            extra,
            depth,
            shown: true,
            line,
            detail: Map::new(),
            children: vec![],
        }
    }
    fn with(mut self, key: &str, value: Value) -> Node {
        self.detail.insert(key.to_string(), value);
        self
    }

    /// The step and all it holds, for `leash plan --format json`: each
    /// line given as its file and its line in that file.
    pub fn json(&self, files: &[String]) -> Value {
        let file = files
            .get(self.line / crate::FILE_SPAN)
            .or(files.first())
            .cloned()
            .unwrap_or_default();
        let mut v = json!({
            "addr": self.addr,
            "name": self.name,
            "kind": self.kind,
            "file": file,
            "line": self.line % crate::FILE_SPAN,
        });
        if !self.extra.is_empty() {
            v["note"] = json!(self.extra);
        }
        for (k, d) in &self.detail {
            v[k] = d.clone();
        }
        v["children"] = Value::Array(self.children.iter().map(|c| c.json(files)).collect());
        v
    }

    fn text(&self, out: &mut String) {
        if self.shown {
            line(
                out,
                &self.addr,
                self.depth,
                &self.name,
                self.text_kind,
                &self.extra,
            );
        }
        for c in &self.children {
            c.text(out);
        }
    }
}

/// The plan of a workflow started on its own: its steps, each with the
/// address it keeps for the whole run.
pub fn tree(f: &File, root: &Workflow) -> Node {
    workflow(f, root, "1", 0, "workflow", "workflow", None)
}

pub fn render(f: &File, root: &Workflow) -> String {
    let mut out = String::new();
    tree(f, root).text(&mut out);
    out
}

fn line(out: &mut String, addr: &str, depth: usize, name: &str, kind: &str, extra: &str) {
    out.push_str(&format!(
        "{addr:<16}{}{name:<w$} {kind}  {extra}\n",
        "  ".repeat(depth),
        w = 26usize.saturating_sub(depth * 2)
    ));
}

fn workflow(
    f: &File,
    w: &Workflow,
    addr: &str,
    depth: usize,
    kind: &'static str,
    text_kind: &'static str,
    agent: Option<&str>,
) -> Node {
    let mut extra = vec![];
    if let Some(a) = w.body.autonomy {
        extra.push(format!("autonomy={}", a.name()));
    }
    if let Some(c) = w.body.budget.as_ref().and_then(|b| b.credits) {
        extra.push(format!("credits={c}"));
    }
    if let Some(c) = w.body.budget.as_ref().and_then(|b| b.cost.as_ref()) {
        extra.push(format!("cost={}", c.src));
    }
    let mut n = Node::new(
        addr.to_string(),
        &w.name,
        kind,
        text_kind,
        extra.join(" "),
        depth,
        w.line,
    );
    if let Some(l) = &w.body.label {
        n = n.with("label", json!(l));
    }
    let agents: Vec<&str> = w.body.agents.iter().map(|a| a.name.as_str()).collect();
    if !agents.is_empty() {
        n = n.with("agents", json!(agents));
    }
    // Its tasks that name no agent are done by its first, or by the one
    // around it.
    let agent = agents.first().copied().or(agent);
    n.children = steps(f, &w.body.steps, addr, depth + 1, "", agent);
    n
}

/// The letter of a loop: one per nesting level, `[i]`, then `[i][j]`.
fn letter(addr: &str, idx: &str) -> char {
    (b'i' + (addr.matches('[').count() + idx.matches('[').count()) as u8) as char
}

/// `race { ... } or { ... }`: its ways, each with the steps it would play.
fn race(f: &File, r: &Race, addr: &str, depth: usize, idx: &str, agent: Option<&str>) -> Node {
    if let Some(limit) = &r.limit {
        let mut n = Node::new(
            format!("{addr}{idx}"),
            &format!("within {limit}"),
            "race",
            "",
            String::new(),
            depth,
            r.line,
        )
        .with("seq", json!(r.seq));
        n.children = steps(f, &r.ways[0], addr, depth + 1, &format!("{idx}[0]"), agent);
        return n;
    }
    let mut n = Node::new(
        format!("{addr}{idx}"),
        "race, the first to end counts",
        "race",
        "",
        String::new(),
        depth,
        r.line,
    )
    .with("seq", json!(r.seq));
    for (k, way) in r.ways.iter().enumerate() {
        let mut side = Node::new(
            format!("{addr}{idx}[{k}]"),
            if k == 0 { "way 1" } else { "or" },
            "way",
            "",
            String::new(),
            depth,
            r.lines[k],
        );
        // The first is under the word `race` itself.
        side.shown = k > 0;
        side.children = steps(f, way, addr, depth + 1, &format!("{idx}[{k}]"), agent);
        n.children.push(side);
    }
    n
}

/// `parallel { ... } and { ... }`: a block of steps for each branch, which has
/// no address of its own.
fn branches(
    f: &File,
    list: &[Step],
    addr: &str,
    depth: usize,
    idx: &str,
    agent: Option<&str>,
) -> Vec<Node> {
    let draw = |(k, branch): (usize, &Step)| {
        let mut side = Node::new(
            format!("{addr}{idx}"),
            if k == 0 { "branch 1" } else { "and" },
            "branch",
            "",
            String::new(),
            depth,
            branch.line(),
        );
        // The first is under the word `parallel` itself.
        side.shown = k > 0;
        side.children = steps(f, std::slice::from_ref(branch), addr, depth + 1, idx, agent);
        side
    };
    list.iter().enumerate().map(draw).collect()
}

/// `parallel news { ... } and report after news { ... }`: the same, each
/// under its head, and with what makes of the results where it is left out.
fn headed(
    f: &File,
    b: &Branches,
    addr: &str,
    depth: usize,
    idx: &str,
    agent: Option<&str>,
) -> Node {
    let mut n = Node::new(
        format!("{addr}{idx}"),
        "parallel",
        "parallel",
        "parallel",
        String::new(),
        depth,
        b.line,
    );
    for (k, one) in b.list.iter().enumerate() {
        let head = one.head(&b.list);
        let title = match (head.is_empty(), k) {
            (true, 0) => "branch 1".to_string(),
            (true, _) => "and".to_string(),
            (false, 0) => head,
            (false, _) if matches!(one.after, After::Items { .. }) => head,
            (false, _) => format!("and {head}"),
        };
        let mut side = Node::new(
            format!("{addr}{idx}"),
            &title,
            "branch",
            "",
            String::new(),
            depth,
            one.line,
        );
        // The first is under the word `parallel` itself, unless it says more.
        side.shown = k > 0 || title != "branch 1";
        side.children = steps(
            f,
            &one.steps,
            addr,
            depth + 1,
            &format!("{idx}[{k}]"),
            agent,
        );
        n.children.push(side);
    }
    n
}

/// `hold account(id) { ... } else { ... }`: what is played while the locks
/// are held, and what is instead when they cannot be had in time.
fn hold(f: &File, h: &Hold, addr: &str, depth: usize, idx: &str, agent: Option<&str>) -> Node {
    let within = h.patience();
    if h.whole {
        let mut n = Node::new(
            format!("{addr}.{}{idx}", h.num),
            "together",
            "together",
            "together",
            "all of it is kept and said, or none".into(),
            depth,
            h.line,
        );
        n.children = steps(f, &h.steps, addr, depth + 1, idx, agent);
        return n;
    }
    let mut n = Node::new(
        format!("{addr}.{}{idx}", h.num),
        &h.called(),
        "hold",
        "hold    ",
        match &h.who {
            Some(who) => {
                format!("`{who}` is whichever has the least to do; waits for one at most {within}")
            }
            None => format!("waits for it at most {within}"),
        },
        depth,
        h.line,
    )
    .with(
        "locks",
        json!(h.on.iter().map(|o| o.lock.as_str()).collect::<Vec<_>>()),
    )
    .with("within", json!(within));
    n.children = steps(f, &h.steps, addr, depth + 1, idx, agent);
    if let Some(els) = &h.els {
        let mut other = Node::new(
            format!("{addr}{idx}"),
            "else",
            "branch",
            "",
            String::new(),
            depth,
            h.else_line,
        );
        other.children = steps(f, els, addr, depth + 1, idx, agent);
        n.children.push(other);
    }
    n
}

fn steps(
    f: &File,
    list: &[Step],
    addr: &str,
    depth: usize,
    idx: &str,
    agent: Option<&str>,
) -> Vec<Node> {
    let mut out = vec![];
    let at = |num: usize| format!("{addr}.{num}{idx}");
    for s in list {
        match s {
            Step::Task(t) => {
                let mut extra =
                    format!("tools=[{}] ensure x{}", t.tools.join(", "), t.ensures.len());
                if let Some(h) = &t.hands {
                    let word = crate::desks::word(h);
                    let to = crate::desks::all(h).join(", ");
                    extra.push_str(&format!(" {word}=[{to}] up to {}", h.most));
                    if let Some((role, people)) = &h.leader {
                        let who = crate::desks::spelled(role, people);
                        extra.push_str(&format!(" led by {who}"));
                    }
                    if let Some(long) = &h.timeout {
                        extra.push_str(&format!(" timeout {long}"));
                    }
                }
                if let Some(crate::ast::Open::Pick(e)) = &t.open {
                    extra.push_str(&format!(" {}", e.said()));
                }
                if let Some(a) = t.autonomy {
                    extra.push_str(&format!(" autonomy={}", a.name()));
                }
                for u in &t.unless {
                    extra.push_str(&format!(" skipped unless {}", u.src));
                }
                for s in &t.needs {
                    extra.push_str(&match s {
                        Step::Ensure(e, ..) => format!(" require {}", e.src()),
                        Step::WaitHeld(w) => format!(" waits until {}", w.cond_src),
                        _ => String::new(),
                    });
                }
                let mut n = Node::new(at(t.num), &t.name, "task", "task    ", extra, depth, t.line)
                    .with(
                        "agent",
                        json!(t.by.as_ref().map(|b| b.name.as_str()).or(agent)),
                    )
                    .with("ensure", json!(t.ensures.len()))
                    .with(
                        "ensures",
                        json!(t.ensures.iter().map(|e| e.src()).collect::<Vec<_>>()),
                    )
                    .with("tools", json!(t.tools))
                    .with("out", json!(t.out_name))
                    .with("type", json!(crate::expr::type_name(&t.out_type)));
                if let Some(l) = &t.label {
                    n = n.with("label", json!(l));
                }
                if let Some(a) = t.autonomy {
                    n = n.with("autonomy", json!(a.name()));
                }
                out.push(n);
            }
            Step::Workflow(w) => out.push(workflow(
                f,
                w,
                &at(w.num),
                depth,
                "workflow",
                "workflow",
                agent,
            )),
            Step::Run(r) if r.background => out.push(
                Node::new(
                    at(r.num),
                    &r.target,
                    "spawn",
                    "spawn   ",
                    "a run of its own, not waited for".into(),
                    depth,
                    r.line,
                )
                .with("workflow", json!(r.target)),
            ),
            // What it is made of is drawn above it, where it stands.
            Step::Run(r) if r.deeper => {
                let most = f.workflow(&r.target).and_then(|w| w.body.depth);
                let what = match most {
                    Some((n, _)) => format!("the same again, {n} deep at most"),
                    None => "the same again".into(),
                };
                out.push(
                    Node::new(at(r.num), &r.target, "run", "again   ", what, depth, r.line)
                        .with("workflow", json!(r.target))
                        .with("deeper", json!(true)),
                )
            }
            Step::Run(r) => {
                if let Some(target) = f.workflow(&r.target) {
                    let mut n =
                        workflow(f, target, &at(r.num), depth, "run", "workflow (run)", agent);
                    // Where the `run` is written, and where what it runs is.
                    n = n
                        .with("workflow", json!(r.target))
                        .with("defined_line", json!(target.line));
                    n.line = r.line;
                    out.push(n);
                }
            }
            Step::Ask(a) => {
                let mut n = Node::new(
                    at(a.num),
                    &a.out_name,
                    "ask",
                    "ask     ",
                    {
                        let one = |(role, people)| crate::desks::spelled(role, people);
                        let all: Vec<String> = a.asked().map(one).collect();
                        format!("{} decides", all.join(" or "))
                    },
                    depth,
                    a.line,
                )
                .with("role", json!(a.roles()))
                .with("type", json!(crate::expr::type_name(&a.out_type)));
                if let Some(l) = &a.label {
                    n = n.with("label", json!(l));
                }
                out.push(n);
            }
            // `start` … `await`: the started workflow, beside what follows it.
            Step::Parallel(list, l) if matches!(list.as_slice(), [Step::Run(_), Step::Seq(_)]) => {
                let mut n = Node::new(
                    format!("{addr}{idx}"),
                    "start, until its await",
                    "start",
                    "",
                    String::new(),
                    depth,
                    *l,
                );
                n.children = steps(f, list, addr, depth + 1, idx, agent);
                out.push(n);
            }
            Step::Parallel(list, l) => {
                let mut n = Node::new(
                    format!("{addr}{idx}"),
                    "parallel",
                    "parallel",
                    "",
                    String::new(),
                    depth,
                    *l,
                );
                n.children = if list.iter().all(|s| matches!(s, Step::Seq(_))) {
                    branches(f, list, addr, depth, idx, agent)
                } else {
                    steps(f, list, addr, depth + 1, idx, agent)
                };
                out.push(n);
            }
            Step::Race(r) => out.push(race(f, r, addr, depth, idx, agent)),
            // Nothing goes on beside it: it is shown as the step it is.
            Step::Branches(b) if b.lone => {
                let its = &b.list[0].steps;
                out.extend(steps(f, its, addr, depth, &format!("{idx}[0]"), agent));
            }
            Step::Branches(b) => out.push(headed(f, b, addr, depth, idx, agent)),
            Step::Seq(list) => out.extend(steps(f, list, addr, depth, idx, agent)),
            Step::Hold(h) => out.push(hold(f, h, addr, depth, idx, agent)),
            Step::Undo(u) => {
                let mut n = Node::new(
                    at(u.num),
                    "undo",
                    "undo",
                    "undo    ",
                    match u.back.is_empty() {
                        true => "if the workflow fails or is stopped".into(),
                        false => "puts it back if the workflow fails or is stopped".into(),
                    },
                    depth,
                    u.line,
                );
                n.children = steps(f, &u.steps, addr, depth + 1, idx, agent);
                out.push(n);
            }
            Step::Made(u) => out.push(Node::new(
                at(u.num),
                &u.name,
                u.what.word(),
                match u.what {
                    Making::Id => "uuid    ",
                    Making::Moment => "now     ",
                    Making::Length => "events  ",
                    Making::Chance | Making::Seeded => "random  ",
                    Making::Turn => "in_turn ",
                    Making::Least => "least   ",
                    Making::Worked => "worked  ",
                    Making::Present => "present ",
                    Making::Run => "run_id  ",
                    Making::Version => "version ",
                    Making::This => "this_run",
                    Making::Setting => "env     ",
                    Making::Seal => "seal    ",
                    Making::Unseal => "unseal  ",
                    Making::Sign => "sign    ",
                    Making::Signed => "signed  ",
                    Making::Talk => "talk    ",
                },
                match u.what {
                    Making::Id => "a name nothing else has, made once",
                    Making::Moment => "the moment it is reached, read once",
                    Making::Length => "how much the run has on its record so far",
                    Making::Chance if u.of_list().is_some() => "one of a list, drawn once",
                    Making::Chance => "a whole number, drawn once",
                    Making::Seeded if u.of_list().is_some() => {
                        "one of a list, the same for the same seed"
                    }
                    Making::Seeded => "a whole number, the same for the same seed",
                    Making::Turn => "one of a list: the one it gave longest ago",
                    Making::Least => "one of a list: the one who has the least open now",
                    Making::Worked => "how much each of a list has open, and has done",
                    Making::Present => "those of a list who are not away",
                    Making::Run => "the name the run goes by",
                    Making::Version => "the plan of the program it is of",
                    Making::This => "what the run knows of itself",
                    Making::Setting => "a setting of the machine, read once",
                    Making::Seal => "a text only who holds the key can read",
                    Making::Unseal => "what was sealed, read again, or none",
                    Making::Sign => "a mark only who holds the key can make",
                    Making::Signed => "whether it is the mark of the text",
                    Making::Talk => "",
                }
                .to_string()
                    + &crate::talk::shown(u).unwrap_or_default(),
                depth,
                u.line,
            )),
            Step::Let(..) | Step::Fail(..) => {}
            Step::Say(say) => out.push(Node::new(
                at(say.num),
                say.word(),
                "say",
                match say.to {
                    Some(_) => "notify  ",
                    None => "say     ",
                },
                say.to.clone().unwrap_or_default(),
                depth,
                say.line,
            )),
            Step::Wait(w) => out.push(
                Node::new(
                    at(w.num),
                    "wait",
                    "wait",
                    "wait    ",
                    w.time.clone(),
                    depth,
                    w.line,
                )
                .with("time", json!(w.time)),
            ),
            Step::WaitHeld(w) => out.push(
                Node::new(
                    at(w.num),
                    w.out_name.as_deref().unwrap_or("wait"),
                    "wait",
                    "wait    ",
                    match w.open {
                        true => w.awaited(),
                        false => format!("{}, at most {}", w.awaited(), w.timeout),
                    },
                    depth,
                    w.line,
                )
                .with("until", json!(w.cond_src))
                .with("timeout", json!(w.timeout)),
            ),
            Step::WaitSignal(w) => out.push(
                Node::new(
                    at(w.num),
                    w.called(),
                    "wait",
                    "wait    ",
                    match w.open {
                        true => format!("for signal {}", w.signals()),
                        false => format!("for signal {}, at most {}", w.signals(), w.timeout),
                    },
                    depth,
                    w.line,
                )
                .with("signal", json!(w.signal))
                .with("timeout", json!(w.timeout)),
            ),
            Step::Follow(fo) => {
                let mut n = Node::new(
                    at(fo.num),
                    "follow",
                    "follow",
                    "follow  ",
                    format!(
                        "every {} for {} until {}",
                        fo.every, fo.within, fo.until_src
                    ),
                    depth,
                    fo.line,
                );
                n.children = steps(f, &fo.look, addr, depth + 1, &format!("{idx}[i]"), agent);
                n.children.extend(steps(
                    f,
                    &fo.steps,
                    addr,
                    depth + 1,
                    &format!("{idx}[i]"),
                    agent,
                ));
                out.push(n);
            }
            Step::Watch(w) => {
                out.extend(steps(f, &w.look, addr, depth, idx, agent));
                out.push(
                    Node::new(
                        at(w.num),
                        &w.signal,
                        "watch",
                        "watch   ",
                        format!("emits {} for each new item by {}", w.signal, w.key_src),
                        depth,
                        w.line,
                    )
                    .with("signal", json!(w.signal)),
                )
            }
            Step::Call(c) => out.push(
                Node::new(
                    at(c.num),
                    c.shown(),
                    "call",
                    "call    ",
                    format!("{}, by the engine itself", c.tool),
                    depth,
                    c.line,
                )
                .with("tool", json!(c.tool))
                .with(
                    "type",
                    match c.unread() {
                        true => Value::Null,
                        false => json!(crate::expr::type_name(&c.out_type)),
                    },
                ),
            ),
            Step::Emit(e) => {
                let who: Vec<&str> = f
                    .listeners(&e.signal)
                    .iter()
                    .map(|(w, _)| w.name.as_str())
                    .collect();
                out.push(
                    Node::new(
                        at(e.num),
                        &e.signal,
                        "emit",
                        "emit    ",
                        {
                            let mut says = match who.is_empty() {
                                true => "nobody listens".to_string(),
                                false => format!("begins {}", who.join(", ")),
                            };
                            if let Some(w) = &e.sent {
                                says += &format!(", sent within {}", w.time);
                            }
                            says
                        },
                        depth,
                        e.line,
                    )
                    .with("signal", json!(e.signal))
                    .with("listeners", json!(who)),
                )
            }
            Step::Keep(k) => out.push(Node::new(
                at(k.num),
                &k.label(),
                "keep",
                "keep    ",
                k.says().to_string(),
                depth,
                k.line,
            )),
            Step::Stop(s) => out.push(Node::new(
                at(s.num),
                s.said().trim_start_matches("stop "),
                "stop",
                "stop    ",
                match (s.names.len(), s.deep().next().is_some()) {
                    (1, false) => "that branch goes no further",
                    (_, false) => "those branches go no further",
                    (1, true) => "it goes no further, wherever it is",
                    (_, true) => "they go no further, wherever they are",
                }
                .to_string(),
                depth,
                s.line,
            )),
            Step::Post(po) => out.push(
                Node::new(
                    at(po.num),
                    &po.metric,
                    "post",
                    "post    ",
                    if po.add {
                        "added to the team's figure"
                    } else {
                        "sets the team's figure"
                    }
                    .to_string(),
                    depth,
                    po.line,
                )
                .with("metric", json!(po.metric)),
            ),
            Step::If(i) => {
                let mut n = Node::new(
                    format!("{addr}{idx}"),
                    &format!("if {}", i.src),
                    if i.arm { "match arm" } else { "if" },
                    "",
                    String::new(),
                    depth,
                    i.line,
                )
                .with("condition", json!(i.src))
                .with("seq", json!(i.seq));
                if let Some(last) = &i.last_arm {
                    n = n.with("last_arm", json!(last));
                }
                // Both branches are in the plan, each under what decides it.
                let mut then = Node::new(
                    format!("{addr}{idx}"),
                    &i.src,
                    "branch",
                    "",
                    String::new(),
                    depth,
                    i.line,
                );
                then.shown = false;
                then.children = steps(f, &i.then, addr, depth + 1, idx, agent);
                n.children.push(then);
                if !i.els.is_empty() {
                    let mut els = Node::new(
                        format!("{addr}{idx}"),
                        "else",
                        "branch",
                        "",
                        String::new(),
                        depth,
                        if i.else_line > 0 { i.else_line } else { i.line },
                    );
                    els.children = steps(f, &i.els, addr, depth + 1, idx, agent);
                    n.children.push(els);
                }
                out.push(n);
            }
            Step::Stages(g) => {
                let letter = letter(addr, idx);
                let begins = &g.list[g.first()].name;
                let says = match &g.most {
                    Some((_, n)) => format!("begins with {begins}, at most {n}"),
                    None => format!("begins with {begins}"),
                };
                let mut n = Node::new(
                    format!("{addr}{idx}"),
                    &g.called(),
                    "stages",
                    "",
                    says,
                    depth,
                    g.line,
                )
                .with("begins", json!(begins))
                .with("seq", json!(g.seq));
                for (k, s) in g.list.iter().enumerate() {
                    let at = format!("{idx}[{letter}][{k}]");
                    let mut to: Vec<&str> = vec![];
                    for go in crate::ast::goes(&s.steps) {
                        if !to.contains(&go.to.as_str()) {
                            to.push(&go.to);
                        }
                    }
                    let says = match to.is_empty() {
                        true => String::new(),
                        false => format!("goes to {}", to.join(", ")),
                    };
                    let mut one = Node::new(
                        format!("{addr}{at}"),
                        &format!("stage {}", s.name),
                        "stage",
                        "",
                        says,
                        depth + 1,
                        s.line,
                    )
                    .with("to", json!(to));
                    one.children = steps(f, &s.steps, addr, depth + 2, &at, agent);
                    n.children.push(one);
                }
                out.push(n);
            }
            Step::Go(g) => out.push(Node::new(
                format!("{addr}{idx}"),
                &format!("go to {}", g.to),
                "go",
                "",
                String::new(),
                depth,
                g.line,
            )),
            Step::Listen(l) => {
                let letter = letter(addr, idx);
                let mut n = Node::new(
                    format!("{addr}{idx}"),
                    &l.called(),
                    "listen",
                    "",
                    l.ends_on(),
                    depth,
                    l.line,
                )
                .with("until", json!(l.ends_on()))
                .with("seq", json!(l.seq));
                for (k, ear) in l.ears.iter().enumerate() {
                    let at = format!("{idx}[{letter}][{k}]");
                    let (signal, line) =
                        (ear.wait()).map_or((String::new(), l.line), |w| (w.signals(), w.line));
                    let word = if ear.ends { "until" } else { "on" };
                    let mut way = Node::new(
                        format!("{addr}{at}"),
                        &format!("{word} {signal}"),
                        "way",
                        "",
                        String::new(),
                        depth + 1,
                        line,
                    );
                    way.children = steps(f, &ear.steps, addr, depth + 2, &at, agent);
                    n.children.push(way);
                }
                out.push(n);
            }
            Step::Repeat(r) => {
                let letter = letter(addr, idx);
                let mut n = Node::new(
                    format!("{addr}{idx}"),
                    &if r.unbounded {
                        format!("repeat until {}", r.src)
                    } else {
                        format!("repeat up to {} until {}", r.max, r.src)
                    },
                    "repeat",
                    "",
                    String::new(),
                    depth,
                    r.line,
                )
                .with("until", json!(r.src))
                .with("seq", json!(r.seq));
                if !r.unbounded {
                    n = match &r.max {
                        Width::Fixed(most) => n.with("max", json!(most)),
                        Width::Of(_, src) => n.with("max", json!(src)),
                    };
                }
                n.children = steps(
                    f,
                    &r.steps,
                    addr,
                    depth + 1,
                    &format!("{idx}[{letter}]"),
                    agent,
                );
                out.push(n);
            }
            Step::For(l) => {
                // The text shows its steps in its place, their addresses
                // carrying its letter: [i], then [i][j].
                let letter = letter(addr, idx);
                let mut n = Node::new(
                    format!("{addr}{idx}[{letter}]"),
                    &s.label(),
                    "for",
                    "",
                    String::new(),
                    depth,
                    l.line,
                )
                .with("var", json!(l.var))
                .with("seq", json!(l.seq));
                match &l.parallel {
                    Some(Width::Fixed(p)) => n = n.with("parallel", json!(p)),
                    Some(Width::Of(_, src)) => n = n.with("parallel", json!(src)),
                    None => {}
                }
                if l.coming {
                    n = n.with("coming", json!(true));
                }
                if l.first.is_some() {
                    n = n.with("first", json!(l.first_src));
                }
                if let Some(m) = &l.more {
                    n = n.with("more", json!(m.signal));
                }
                n.shown = false;
                n.children = steps(f, &l.steps, addr, depth, &format!("{idx}[{letter}]"), agent);
                out.push(n);
            }
            // Where a loop may be left early: what follows is not owed.
            Step::Break(l) => out.push(Node::new(
                format!("{addr}{idx}"),
                "break",
                "break",
                "",
                "no later item is begun".into(),
                depth,
                *l,
            )),
            Step::Continue(l) => out.push(Node::new(
                format!("{addr}{idx}"),
                "continue",
                "continue",
                "",
                "the rest of this item is not played".into(),
                depth,
                *l,
            )),
            _ => {}
        }
    }
    out
}

// ---- the plan, as a run played it ----

/// Whether an address of the plan, loop letters left in (`1.2[i].1`),
/// is the one a run wrote (`1.2[3].1`): each letter stands for a number.
pub fn same_place(plan: &str, played: &str) -> bool {
    let (mut p, mut a) = (plan.chars().peekable(), played.chars().peekable());
    loop {
        match (p.next(), a.next()) {
            (None, None) => return true,
            (Some('['), Some('[')) => {
                // The plan's letter, and the run's number, each to its `]`.
                if !p.by_ref().any(|c| c == ']') {
                    return false;
                }
                let mut digits = 0;
                loop {
                    match a.next() {
                        Some(']') if digits > 0 => break,
                        Some(c) if c.is_ascii_digit() => digits += 1,
                        _ => return false,
                    }
                }
            }
            (Some(x), Some(y)) if x == y => {}
            _ => return false,
        }
    }
}

/// The steps that say what they did with an event of their own and not
/// with a state: a `call`, a `say`, an `emit`, a `wait`...
fn touched(events: &[Value]) -> Vec<(String, &'static str)> {
    let mut out: Vec<(String, &'static str)> = vec![];
    let behind = crate::race::Behind::of(events);
    for e in events {
        let state = match e["kind"].as_str().unwrap_or("") {
            "wait.started" | "lock.waiting" | "until.waiting" => "waiting",
            "follow.started" | "watch.looked" | "follow.looked" | "lock.taken" => "running",
            "undo.ready" | "call.done" | "said" | "signal.emitted" | "signal.sent"
            | "wait.done" | "run.spawned" | "metric.posted" | "note.written" | "follow.done"
            | "watch.done" | "lock.released" | "lock.kept" | "lock.timeout" | "until.held"
            | "until.timeout" | "uuid.made" | "now.read" | "events.counted" | "random.drawn"
            | "turn.given" | "least.given" | "worked.counted" | "run.named" | "version.read"
            | "branch.stopped" | "stop.said" | "env.read" | "text.sealed" | "text.unsealed"
            | "text.signed" | "mark.checked" | "run.shown" | "run.looked" | "run.stopped"
            | "runs.stopped" | "run.spoken" => "done",
            k if k.starts_with("queue.") => "done",
            _ => continue,
        };
        let addr = e["addr"].as_str().unwrap_or("").to_string();
        match out.iter_mut().find(|(a, _)| *a == addr) {
            // Once done, a step stays done.
            Some((_, s)) if *s != "done" => *s = state,
            Some(_) => {}
            None => out.push((addr, state)),
        }
    }
    // What a way that lost its race waited for is waited for no more.
    for (addr, state) in &mut out {
        if *state != "done" && behind.has(addr) {
            *state = "cancelled";
        }
    }
    out
}

/// What a set of states comes to, for a step that holds others or is
/// played several times: the most pressing first.
fn together(states: &[&str], ended: bool) -> &'static str {
    let any = |s: &str| states.contains(&s);
    let played: Vec<&&str> = states
        .iter()
        .filter(|s| !matches!(**s, "skipped" | "not played"))
        .collect();
    if states.is_empty() || states.iter().all(|s| *s == "not played") {
        "not played"
    } else if states.iter().all(|s| *s == "skipped") {
        "skipped"
    } else if any("failed") {
        "failed"
    } else if any("waiting") {
        "waiting"
    } else if any("running") || any("retrying") {
        "running"
    } else if any("cancelled") {
        "cancelled"
    } else if !played.is_empty() && (ended || !any("not played")) {
        "done"
    } else {
        "running"
    }
}

/// Fields of a step of `leash status` that the graph carries on its node.
const CARRIED: [&str; 12] = [
    "attempts",
    "agent",
    "model",
    "turns",
    "input_tokens",
    "output_tokens",
    "ms",
    "ensures",
    "output",
    "failure",
    "call",
    "path",
];

/// Puts on every node of a plan's JSON (`Node::json`) what the run did
/// there, from `leash status` and the run's events: its `state` (done,
/// running, waiting, failed, cancelled, skipped or not played), and for a
/// step played, its attempts, model, tokens, checks, output and open
/// questions. A step played several times (in a loop) says how many times
/// with `instances` and shows its last.
pub fn played(node: &mut Value, status: &Value, events: &[Value]) {
    let touched = touched(events);
    let ended = matches!(
        status["state"].as_str(),
        Some("done" | "failed" | "cancelled")
    );
    mark(node, status, &touched, ended, false);
}

fn mark(
    node: &mut Value,
    status: &Value,
    touched: &[(String, &'static str)],
    ended: bool,
    skip: bool,
) -> &'static str {
    let addr = node["addr"].as_str().unwrap_or("").to_string();
    let kind = node["kind"].as_str().unwrap_or("").to_string();
    let mut kids: Vec<&'static str> = vec![];
    if matches!(kind.as_str(), "if" | "match arm") && !skip {
        // Which branches were taken, wherever this `if` was decided.
        let seq = node["seq"].clone();
        let taken: Vec<String> = status["branches"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|b| b["seq"] == seq && same_place(&addr, b["addr"].as_str().unwrap_or("")))
            .filter_map(|b| b["taken"].as_str().map(String::from))
            .collect();
        let decided = !taken.is_empty();
        if let Some(children) = node["children"].as_array_mut() {
            for (i, c) in children.iter_mut().enumerate() {
                let side = if i == 0 { "then" } else { "else" };
                let off = decided && !taken.iter().any(|t| t == side);
                kids.push(mark(c, status, touched, ended, off));
            }
        }
        // Decided, and the branch taken holds nothing: it is played.
        if decided && kids.iter().all(|k| *k == "skipped") {
            kids.push("done");
        }
    } else if let Some(children) = node["children"].as_array_mut() {
        for c in children.iter_mut() {
            kids.push(mark(c, status, touched, ended, skip));
        }
    }
    if skip {
        node["state"] = json!("skipped");
        return "skipped";
    }
    // Only a step with an address of its own was played at it: an `if`, a
    // branch, a loop or a `parallel` share the address of what holds them.
    let own = !matches!(
        kind.as_str(),
        "if" | "match arm"
            | "branch"
            | "for"
            | "repeat"
            | "listen"
            | "stages"
            | "stage"
            | "go"
            | "parallel"
            | "race"
            | "way"
            | "start"
            | "break"
            | "continue"
    );
    let steps: Vec<&Value> = if own {
        status["steps"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|s| same_place(&addr, s["addr"].as_str().unwrap_or("")))
            .collect()
    } else {
        vec![]
    };
    let mut states: Vec<&str> = steps
        .iter()
        .map(|s| s["state"].as_str().unwrap_or(""))
        .map(|s| if s == "retrying" { "running" } else { s })
        .collect();
    if own && states.is_empty() {
        states = touched
            .iter()
            .filter(|(a, _)| same_place(&addr, a))
            .map(|(_, s)| *s)
            .collect();
    }
    let state = match (together(&states, true), together(&kids, ended)) {
        ("not played", inside) => inside,
        // Under way, and what it holds waits: it waits.
        ("running", "waiting") => "waiting",
        (own, _) => own,
    };
    node["state"] = json!(state);
    if let Some(last) = steps.last() {
        for k in CARRIED {
            if !last[k].is_null() {
                node[k] = last[k].clone();
            }
        }
        node["played_addr"] = last["addr"].clone();
        if last["state"] == "retrying" {
            node["retrying"] = json!(true);
        }
    }
    if steps.len() > 1 {
        node["instances"] = json!(steps.len());
    }
    // The questions open at it, in every place it is played.
    let asks: Vec<Value> = steps
        .iter()
        .flat_map(|s| s["asks"].as_array().cloned().unwrap_or_default())
        .collect();
    if !asks.is_empty() {
        node["asks"] = json!(asks);
    }
    state
}
