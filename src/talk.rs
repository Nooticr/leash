//! `conversation: talk` in the head of a workflow (SPEC, *A conversation its
//! steps share*): what its tasks were asked and answered, what it says and
//! what people answer it is one conversation, kept by a `session`, and each
//! task is given it.
//!
//! What each step reads of it is written into the program before anything is
//! checked: a task reads the session and is sent its turns, as if it said
//! `reads: [talk(conversation)] history: talk` itself. So who may read it,
//! which tools may be beside it and what it costs is what it is for a session
//! read by hand. `conversation` is a value of the workflow: the key its turns
//! are kept by. What a step adds is the engine's to write (`runtime/talk.rs`).

use crate::ast::{
    AgentRef, Conversation, Expr, File, KeptRef, Made, Making, Step, Talks, Task, Workflow,
};
use crate::check::near;
use serde_json::Value;

/// The name the workflow reads the key of its conversation by.
pub const KEY: &str = "conversation";

/// Writes into each workflow that shares a conversation what its steps are
/// of it. Gives what is wrong.
pub fn settle(file: &mut File) -> Vec<String> {
    let mut flows = std::mem::take(&mut file.workflows);
    let mut errs = vec![];
    for w in &mut flows {
        let said = w.body.conversation.take();
        let mut pass = Pass {
            file,
            name: w.name.clone(),
            shared: None,
            said: said.is_some(),
            errs: &mut errs,
        };
        // One that is wrong is said once, and not at each step.
        let shared = said.filter(|c| pass.head(w, c));
        pass.shared = shared.as_ref();
        let first = w.body.agents.first().cloned();
        pass.steps(&mut w.body.steps, first.as_ref());
        if let Some(c) = shared {
            joined(w, c);
        }
    }
    file.workflows = flows;
    errs
}

/// Its first step says which conversation it is.
fn joined(w: &mut Workflow, c: Conversation) {
    let mut args = vec![Expr::Lit(Value::from(c.session.as_str()))];
    let mut src = String::new();
    if let Some((key, written)) = c.key {
        args.extend([key, Expr::Lit(Value::from(written.as_str()))]);
        src = written;
    }
    let step = Step::Made(Made {
        name: KEY.to_string(),
        what: Making::Talk,
        args,
        keys: vec![],
        line: c.line,
        num: crate::around::last_number(&mut w.body.steps) + 1,
        def: crate::journal::key_of(&[KEY, &c.session, &src]),
    });
    w.body.steps.insert(0, step);
}

struct Pass<'a> {
    file: &'a File,
    /// The workflow whose steps are looked at.
    name: String,
    shared: Option<&'a Conversation>,
    /// Its head says it shares one, whether or not it can.
    said: bool,
    errs: &'a mut Vec<String>,
}

impl Pass<'_> {
    fn err(&mut self, line: usize, what: String) {
        self.errs.push(format!("line {line}: {what}"));
    }

    /// Whether it can be shared.
    fn head(&mut self, w: &Workflow, c: &Conversation) -> bool {
        let before = self.errs.len();
        let talks = |s: &&crate::ast::SessionDecl| !s.lessons;
        let name = &c.session;
        match self.file.session(name) {
            Some(s) if s.lessons => self.err(
                c.line,
                format!("`conversation: {name}`: `{name}` keeps examples of what was refused (`lessons`), and no conversation: declare `session talk by run {{ window 40 turns }}`"),
            ),
            Some(_) => {}
            None => {
                let near = near(name, self.file.sessions.iter().filter(talks).map(|s| s.name.as_str()));
                self.err(
                    c.line,
                    format!("`conversation: {name}`: no session of that name{near}: `session {name} by run {{ window 40 turns }}` declares one"),
                );
            }
        }
        if let Some(p) = w.params.iter().find(|p| p.name == KEY) {
            let name = &p.name;
            self.err(
                w.line,
                format!("`{name}` is what a workflow that shares a conversation reads its key by, and an input of `{}` has that name: give the input another", w.name),
            );
        }
        self.errs.len() == before
    }

    fn steps(&mut self, steps: &mut [Step], first: Option<&AgentRef>) {
        for s in steps {
            match s {
                Step::Task(t) => self.task(t, first),
                Step::Say(s) => {
                    s.talks = self.shared.is_some() && s.to.is_none() && s.name.is_none();
                }
                Step::Ask(a) => match (self.shared, a.apart) {
                    (Some(_), apart) => a.talks = apart.is_none(),
                    (None, Some(line)) if !self.said => {
                        let of = &self.name;
                        self.err(line, format!("`conversation: none` keeps a question out of the conversation its workflow shares, and `{of}` shares none (`conversation: talk` in its head)"));
                    }
                    (None, _) => {}
                },
                Step::Workflow(w) => {
                    if let Some(c) = w.body.conversation.take() {
                        let of = &self.name;
                        self.err(c.line, format!("`{}` is written in place, and is of the conversation of the workflow around it: say `conversation: {}` in the head of `{of}`, or make `{}` a workflow of its own and `run` it", w.name, c.session, w.name));
                    }
                    let own = w.body.agents.first().cloned();
                    self.steps(&mut w.body.steps, own.as_ref().or(first));
                }
                // What undoes a step says nothing to anybody.
                Step::Undo(_) => {}
                _ => {
                    for b in s.blocks_mut() {
                        self.steps(b, first);
                    }
                }
            }
        }
    }

    fn task(&mut self, t: &mut Task, first: Option<&AgentRef>) {
        let (of, name) = (self.name.clone(), t.name.clone());
        let by = t.by.as_ref().or(first).map(|a| a.name.as_str());
        let agent = match by {
            Some(n) => self.file.agent(n),
            None => self.file.agents.first(),
        };
        if apart(t) {
            t.conversation = None;
            t.talks = Talks::No;
            // (To a `remote` agent it says that a new conversation begins.)
            if !self.said && agent.is_none_or(|a| a.provider != "remote") {
                self.err(t.line, format!("task `{name}`: `conversation: none` keeps a task out of the conversation its workflow shares, and `{of}` shares none (`conversation: talk` in its head)"));
            }
            return;
        }
        let session = match &t.conversation {
            Some((Expr::Var(n) | Expr::Rule(n, _), src)) if self.file.session(n).is_some() => {
                Some(src.clone())
            }
            _ => None,
        };
        if let Some(src) = session {
            t.conversation = None;
            let say = match self.shared {
                Some(c) => format!("the head of `{of}` says what its steps share (`{}`): this task is of it by itself, and `conversation: none` keeps one out", c.session),
                None => format!("a conversation that steps share is said in the head of their workflow: `conversation: {src}` in `{of}`, above its steps"),
            };
            self.err(t.line, format!("task `{name}`: `conversation: {src}` names a session, and {say}. (On a task it names the one that a `remote` agent keeps.)"));
        }
        let Some(c) = self.shared else {
            return;
        };
        // One that says its turn itself has said it.
        if t.kept.remembers.iter().any(|r| r.name == c.session) {
            t.talks = Talks::No;
            return;
        }
        if t.talks == Talks::No {
            t.talks = Talks::Yes;
        }
        // One that answers in no words, or elsewhere, is sent none.
        let holds = agent.is_none_or(|a| a.does.is_none() && a.provider != "remote");
        let reads = t.kept.reads.iter().any(|r| r.name == c.session);
        if t.history.is_some() || reads || !holds {
            return;
        }
        t.history = Some((Expr::Var(c.session.clone()), c.session.clone()));
        t.kept.reads.push(KeptRef {
            name: c.session.clone(),
            key: Expr::Var(KEY.to_string()),
            src: KEY.to_string(),
            similar: None,
            leaving: false,
            when: None,
            vouched: c.vouched.clone(),
            filter: None,
            any: false,
            line: c.line,
        });
    }
}

/// `conversation: none`, on a task: it stands apart.
pub(crate) fn apart(t: &Task) -> bool {
    match &t.conversation {
        Some((Expr::Var(n), _)) => n == "none",
        Some((e, _)) => matches!(e, Expr::Lit(Value::Null)),
        None => false,
    }
}

/// What the first step of a workflow that shares a conversation was written
/// as, in its head.
pub fn shown(m: &Made) -> Option<String> {
    let Some(Expr::Lit(Value::String(session))) = m.args.first().filter(|_| m.what == Making::Talk)
    else {
        return None;
    };
    Some(match m.args.get(2) {
        Some(Expr::Lit(Value::String(src))) => format!("`conversation: {session}({src})`"),
        _ => format!("`conversation: {session}`"),
    })
}
