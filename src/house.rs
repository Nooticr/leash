//! House rules: what an agent holds to for every task it does.
//!
//! Written once on the agent (`ensure`, `forbid`, `fix`, `persona`,
//! `disclose`), or once in a named `rules` set that agents attach with
//! `rules: [a, b]`, and inherited with `from`. The compiler writes them into
//! each task of the agent whose result is a text, as the task's own checks and
//! fixes, so that everything a task's checks get (the same retry, the same
//! `else` words told to the model, the journal, the holes `leash test` finds)
//! the house rules get too. The persona is part of the agent's system text.

use crate::ast::*;

/// What a block of house rules holds: an agent's own lines, or a `rules` set.
#[derive(Debug, Clone, Default)]
pub struct HouseRules {
    pub persona: Vec<PersonaItem>,
    pub checks: Vec<HouseCheck>,
    pub fixes: Vec<HouseFix>,
    pub disclose: Vec<Disclosure>,
}

impl HouseRules {
    pub fn is_empty(&self) -> bool {
        self.persona.is_empty()
            && self.checks.is_empty()
            && self.fixes.is_empty()
            && self.disclose.is_empty()
    }

    /// Another block's lines after these, each once.
    pub fn extend(&mut self, more: &HouseRules) {
        for p in &more.persona {
            if !self
                .persona
                .iter()
                .any(|q| q.field == p.field && q.origin == p.origin && q.src == p.src)
            {
                self.persona.push(p.clone());
            }
        }
        for c in &more.checks {
            if !self
                .checks
                .iter()
                .any(|d| d.origin == c.origin && d.ensure.src() == c.ensure.src())
            {
                self.checks.push(c.clone());
            }
        }
        for f in &more.fixes {
            if !self
                .fixes
                .iter()
                .any(|g| g.origin == f.origin && g.src == f.src)
            {
                self.fixes.push(f.clone());
            }
        }
        for d in &more.disclose {
            if !self
                .disclose
                .iter()
                .any(|e| e.origin == d.origin && e.text == d.text)
            {
                self.disclose.push(d.clone());
            }
        }
    }
}

/// `persona { role: "…" voice: "…" language: de }`: one field of it.
#[derive(Debug, Clone)]
pub struct PersonaItem {
    /// `role`, `voice` or `language`.
    pub field: String,
    pub parts: Vec<Part>,
    /// The text as written, for comparing and for the journal.
    pub src: String,
    /// `agent care` or `rules maison`: where it was written.
    pub origin: String,
    pub line: usize,
}

/// An `ensure` or a `forbid`, over `out`.
#[derive(Debug, Clone)]
pub struct HouseCheck {
    pub ensure: Ensure,
    pub origin: String,
    pub line: usize,
}

/// A `fix`, over `out`.
#[derive(Debug, Clone)]
pub struct HouseFix {
    pub expr: Expr,
    pub src: String,
    pub origin: String,
    pub line: usize,
}

/// `disclose: "…"`: words every text of the agent holds.
#[derive(Debug, Clone)]
pub struct Disclosure {
    pub text: String,
    pub origin: String,
    pub line: usize,
}

/// `rules maison { … }`: house rules with a name, declared once and
/// attached to agents.
#[derive(Debug, Clone, Default)]
pub struct RuleSet {
    pub name: String,
    pub rules: HouseRules,
    pub line: usize,
}

/// `moderation { … }` or `injection_scan { … }`: where the engine's tool of
/// that name finds its answer.
#[derive(Debug, Clone, Default)]
pub struct Screen {
    /// `moderation` or `injection_scan`.
    pub which: String,
    pub url: Option<String>,
    /// `url: SCREEN_URL`: the NAME of a variable that holds the address.
    pub url_var: Option<String>,
    /// The NAME of a variable that holds the key.
    pub key: Option<String>,
    /// `protocol: openai` or `protocol: json`.
    pub protocol: Option<String>,
    /// `model: "omni-moderation-latest"`, sent with the text (protocol `openai`).
    pub model: Option<String>,
    /// `tool: guard.classify`: a declared tool that does the screening.
    pub tool: Option<String>,
    pub timeout: Option<String>,
    /// `allow: ["docs.python.org"]`: the only sites a search answers from,
    /// each with what is under it. `deny: [...]`: those it never does.
    pub allow: Vec<String>,
    pub deny: Vec<String>,
    /// `most: 3`: how many searches one turn of a model may make, where its
    /// provider makes them (`by_provider.rs`).
    pub most: Option<i64>,
    pub line: usize,
}

// ---- settling the rules of each agent ----

/// What the agents of a program hold, once those that start from another are
/// settled: each agent's `house` is its own lines, its base's and every set it
/// attaches. Answers what is wrong: a set that is not there, two sets that
/// say different things of the persona, a model setting its provider does not
/// take.
pub fn settle(file: &mut File) -> Vec<String> {
    let mut wrong = vec![];
    let mut seen: Vec<&str> = vec![];
    for s in &file.rule_sets {
        if seen.contains(&s.name.as_str()) {
            wrong.push(format!(
                "line {}: `rules {}` is declared twice",
                s.line, s.name
            ));
        }
        seen.push(&s.name);
    }
    let sets = file.rule_sets.clone();
    for a in &mut file.agents {
        let mut house = a.own_house.clone();
        for (name, line) in &a.rule_sets.clone() {
            match sets.iter().find(|s| &s.name == name) {
                Some(s) => house.extend(&s.rules),
                None => wrong.push(format!(
                    "line {line}: agent `{}` attaches `{name}`, and there is no `rules` of that name{}",
                    a.name,
                    crate::check::near(name, sets.iter().map(|s| s.name.as_str()))
                )),
            }
        }
        // Each field of the persona says one thing: two origins that say
        // different things are refused, both named.
        for field in ["role", "voice", "language"] {
            let items: Vec<&PersonaItem> =
                house.persona.iter().filter(|p| p.field == field).collect();
            for p in &items {
                if let Some(q) = items.iter().find(|q| q.src != p.src) {
                    wrong.push(format!(
                        "line {}: agent `{}`: its persona says two things of its `{field}`: \"{}\" ({}) and \"{}\" ({}); a persona field is said once",
                        a.line, a.name, p.src, p.origin, q.src, q.origin
                    ));
                    break;
                }
            }
            if field == "language" {
                for p in &items {
                    if crate::language::name_of(&p.src).is_none() {
                        wrong.push(format!(
                            "line {}: {}: persona `language: {}` is not one the engine can check; it knows {}",
                            p.line, p.origin, p.src, crate::language::codes()
                        ));
                    }
                }
            }
        }
        a.house = house;
        wrong.extend(settings(a));
    }
    wrong
}

/// What an agent may say of its model: only what its provider takes.
fn settings(a: &AgentDecl) -> Vec<String> {
    let mut wrong = vec![];
    if a.provider.is_empty() {
        return wrong;
    }
    let said: Vec<&str> = [
        ("temperature", a.temperature.is_some()),
        ("top_p", a.top_p.is_some()),
        ("seed", a.seed.is_some()),
        ("stop", !a.stop.is_empty()),
        ("parameters", !a.parameters.is_empty()),
    ]
    .iter()
    .filter(|(_, on)| *on)
    .map(|(k, _)| *k)
    .collect();
    let mut refuse = |key: &str, why: &str| {
        wrong.push(format!(
            "line {}: agent `{}`: `{key}` {why}",
            a.line, a.name
        ));
    };
    // (Of a gateway's own name for a model nothing is known: it is asked.)
    let claude = a.provider == "anthropic" && a.model.contains("claude");
    for k in &said {
        match (a.provider.as_str(), *k) {
            // Every request with one is refused by the API: said here, before
            // a run is begun that can only fail.
            ("anthropic", "temperature" | "top_p") if crate::live::samples_by_default(&a.model) => refuse(k, &format!("is not taken by {}: Claude models from 4.7 on sample their own way, and refuse a request that says another. Leave it out, and say in `system` or in the goal how much the answers may differ", a.model)),
            (_, "temperature" | "top_p") if claude && a.thinking.as_deref().is_some_and(|t| t != "off") => refuse(k, "is not taken beside `thinking`: a Claude model that thinks has its own; leave one of the two out"),
            (_, "top_p") if claude && a.temperature.is_some() => refuse(k, "is not taken beside `temperature`: a Claude model takes one of the two"),
            (_, "temperature") if claude && a.temperature > Some(1000) => refuse(k, "is from 0 to 1 for a Claude model"),
            ("openai", "seed" | "stop") if a.interface.as_deref() == Some("responses") => refuse(k, "is not taken by OpenAI's Responses API (`interface: responses`): leave it out, or ask the agent over `interface: chat`"),
            ("anthropic", "seed") => refuse(k, "is not taken by the Anthropic provider (the Messages API has no seed): leave it out, or give the agent a provider that takes it (`openai`, `local`)"),
            ("remote", _) => refuse(k, "is the model's, and a `remote` agent hands the whole task to another program: set it there"),
            _ if a.does.is_some() => refuse(k, "is for a model that writes words: this agent hears, speaks or draws"),
            _ => {}
        }
    }
    for (k, v) in &a.parameters {
        if k == "top_k" && a.provider == "anthropic" && crate::live::samples_by_default(&a.model) {
            refuse(
                "parameters",
                &format!("holds `top_k`, which {} does not take: Claude models from 4.7 on sample their own way, and refuse a request that says another", a.model),
            );
            continue;
        }
        let newer = a.interface.as_deref() == Some("responses");
        if a.interface.as_deref() == Some("oci") {
            let own = match k.as_str() {
                "topP" => "`top_p: ...`",
                "maxTokens" | "maxCompletionTokens" => "`max_tokens: ...`",
                "reasoningEffort" => "`thinking: ...`",
                "stopSequences" => "`stop: [...]`",
                "preambleOverride" => "`system: ...`",
                "message" | "chatHistory" | "toolResults" | "toolChoice" | "toolsChoice"
                | "isStream" | "streamOptions" | "responseFormat" | "numGenerations" | "isEcho"
                | "isRawPrompting" | "compartmentId" | "servingMode" => {
                    refuse(
                        "parameters",
                        &format!("holds `{k}`, which the engine writes itself in each request"),
                    );
                    continue;
                }
                _ => "",
            };
            if !own.is_empty() {
                refuse(
                    "parameters",
                    &format!("holds `{k}`, which is a setting of the agent: {own}"),
                );
                continue;
            }
        }
        // How much of its reasoning is told, which has no word of its own.
        if newer && k == "reasoning" && v.is_object() && v.get("effort").is_none() {
            continue;
        }
        let own = match k.as_str() {
            "temperature" | "top_p" | "seed" | "stop" | "max_tokens" => format!("`{k}: ...`"),
            "stop_sequences" => "`stop: [...]`".into(),
            "max_completion_tokens" | "max_output_tokens" => "`max_tokens: ...`".into(),
            "thinking"
            | "reasoning_effort"
            | "reasoning"
            | "output_config"
            | "chat_template_kwargs" => "`thinking: ...`".into(),
            "model" | "system" | "tools" => format!("`{k}: ...`"),
            "messages" | "tool_choice" | "stream" | "stream_options" | "response_format"
            | "prompt_cache_key" | "n" => {
                refuse(
                    "parameters",
                    &format!("holds `{k}`, which the engine writes itself in each request"),
                );
                continue;
            }
            "input" | "instructions" | "previous_response_id" | "conversation" | "background"
                if newer =>
            {
                refuse(
                    "parameters",
                    &format!("holds `{k}`, which the engine writes itself, or does without: each request holds the whole conversation"),
                );
                continue;
            }
            _ => continue,
        };
        refuse(
            "parameters",
            &format!("holds `{k}`, which is a setting of the agent: {own}"),
        );
    }
    if let Some(p) = a.house.persona.first() {
        if a.provider == "remote" || a.does.is_some() {
            wrong.push(format!(
                "line {}: agent `{}`: {} has a `persona`, which is part of a model's system text: a `remote` agent, or one that hears, speaks or draws, is given none",
                a.line, a.name, p.origin
            ));
        }
    }
    wrong
}

// ---- what the rules say, written into the tasks ----

/// `out`: the name a house rule gives the result; each task reads it by its own.
pub const OUT: &str = "out";

fn rename(e: &mut Expr, out: &str) {
    if out != OUT {
        e.substitute(&[(OUT.to_string(), Expr::Var(out.to_string()))]);
    }
}

fn rename_ensure(en: &mut Ensure, out: &str) {
    if out == OUT {
        return;
    }
    let mut all = vec![];
    en.exprs_mut(&mut all);
    for e in all {
        rename(e, out);
    }
}

/// `out` with the words added at its end when it does not hold them.
fn disclosure(out: &str, text: &str) -> Expr {
    let var = || Expr::Var(out.to_string());
    let lit = |s: &str| Expr::Lit(serde_json::Value::String(s.to_string()));
    Expr::If(
        Box::new(Expr::Call(
            Box::new(var()),
            "contains".into(),
            vec![Arg::Expr(lit(text))],
        )),
        Box::new(Block {
            lets: vec![],
            value: var(),
        }),
        Box::new(Block {
            lets: vec![],
            value: Expr::Str(vec![
                Part::Expr(Expr::Field(Box::new(var()), "trim".into())),
                Part::Lit("\n\n".into()),
                Part::Lit(text.to_string()),
            ]),
        }),
    )
}

/// Writes the house rules of an agent into a task whose result is a text:
/// its fixes (then the disclosure, last: nothing changes the words after
/// it), its checks, and the check on the persona's language. Once.
/// (`text`: whether its result is one, by a type that is a text held to more
/// too.)
pub fn write_into(t: &mut Task, h: &HouseRules, text: bool) {
    if t.house {
        return;
    }
    t.house = true;
    if !text {
        return;
    }
    let out = t.out_name.clone();
    for f in &h.fixes {
        let mut e = f.expr.clone();
        rename(&mut e, &out);
        t.fixes.push((e, format!("{}: {}", f.origin, f.src)));
    }
    for d in &h.disclose {
        t.fixes.push((
            disclosure(&out, &d.text),
            format!("{}: disclose \"{}\"", d.origin, d.text),
        ));
    }
    for c in &h.checks {
        let mut en = c.ensure.clone();
        rename_ensure(&mut en, &out);
        t.ensures.push(en);
    }
    for p in h.persona.iter().filter(|p| p.field == "language") {
        let name = crate::language::name_of(&p.src).unwrap_or("that language");
        t.ensures.push(Ensure::Expr(
            Expr::Call(
                Box::new(Expr::Var(out.clone())),
                "in_language".into(),
                vec![Arg::Expr(Expr::Lit(serde_json::Value::String(
                    p.src.clone(),
                )))],
            ),
            format!("{}: persona language {}", p.origin, p.src),
            Some(vec![Part::Lit(format!("written in {name}"))]),
        ));
    }
}

/// Whether an agent has anything to write into a text task.
pub fn binds(h: &HouseRules) -> bool {
    !h.checks.is_empty()
        || !h.fixes.is_empty()
        || !h.disclose.is_empty()
        || h.persona.iter().any(|p| p.field == "language")
}

/// The task of a run, with the house rules of the agent that does it, when
/// the compiler could not know the agent (it was handed over as a value).
/// Made once for each task and agent, and kept for the life of the process.
pub fn held<'a>(t: &'a Task, agent: &AgentDecl, file: &File) -> &'a Task {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    if t.house || !binds(&agent.house) {
        return t;
    }
    static MADE: OnceLock<Mutex<HashMap<(usize, String), &'static Task>>> = OnceLock::new();
    let mut made = MADE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let key = (t as *const Task as usize, agent.name.clone());
    if let Some(k) = made.get(&key) {
        return k;
    }
    let mut own = t.clone();
    let text = *file.under(&t.out_type) == Type::Text;
    write_into(&mut own, &agent.house, text);
    let leaked: &'static Task = Box::leak(Box::new(own));
    made.insert(key, leaked);
    leaked
}

// ---- the persona, in the agent's words ----

/// The words a persona and a disclosure add to the agent's system text, given
/// each persona text as it reads once the agent's inputs are in it.
pub fn prompt(
    h: &HouseRules,
    mut said: impl FnMut(&PersonaItem) -> Result<String, String>,
) -> Result<Option<String>, String> {
    let mut lines: Vec<String> = vec![];
    if let Some(p) = h.persona.iter().find(|p| p.field == "role") {
        let v = said(p)?;
        lines.push(format!("You are {}.", v.trim().trim_end_matches('.')));
    }
    if let Some(p) = h.persona.iter().find(|p| p.field == "voice") {
        let v = said(p)?;
        lines.push(format!(
            "Write in this voice: {}.",
            v.trim().trim_end_matches('.')
        ));
    }
    if let Some(p) = h.persona.iter().find(|p| p.field == "language") {
        let name = crate::language::name_of(&p.src).unwrap_or("the language asked");
        lines.push(format!("Always answer in {name}."));
    }
    for d in &h.disclose {
        lines.push(format!(
            "The engine adds these words to the end of your reply, so do not write them yourself: \"{}\"",
            d.text
        ));
    }
    Ok((!lines.is_empty()).then(|| lines.join(" ")))
}

// ---- the pass that writes them into the program ----

use std::collections::HashMap;

/// Every rule written once, to be held up against a task of its own
/// before any agent's tasks take it: a rule with a mistake is refused where
/// it is written, with the set or agent it belongs to, and not once for each
/// task it would have landed in.
fn probe(file: &File) -> Vec<String> {
    let mut at: Vec<(usize, String)> = vec![];
    let mut tasks: Vec<Task> = vec![];
    let exists = |out: &str| {
        Ensure::Expr(
            Expr::Field(Box::new(Expr::Var(out.to_string())), "exists".into()),
            format!("{out}.exists"),
            None,
        )
    };
    let task = |line: usize| Task {
        needs: vec![],
        unless: vec![],
        name: "house_rule".into(),
        out_name: OUT.into(),
        out_type: Type::Text,
        label: None,
        by: None,
        system: None,
        goal: vec![Part::Lit("probe".into())],
        history: None,
        conversation: None,
        talks: Default::default(),
        tools_when: vec![],
        without: vec![],
        tools: vec![],
        theirs: vec![],
        both: vec![],
        hands: None,
        reads: vec![],
        fixed: vec![],
        requires: vec![],
        answer_from: vec![],
        questions: None,
        delegates: vec![],
        makes: None,
        autonomy: None,
        fixes: vec![],
        example: None,
        allow_empty: false,
        exact: false,
        unchecked_ok: false,
        untraced: false,
        metadata: vec![],
        reuse: None,
        reuse_most: None,
        ensures: vec![exists(OUT)],
        best: None,
        on_fail: None,
        within: None,
        quiet: None,
        house: true,
        open: None,
        kept: Default::default(),
        line,
        num: 1,
        def: 0,
    };
    let blocks: Vec<&HouseRules> = file
        .rule_sets
        .iter()
        .map(|s| &s.rules)
        .chain(file.agents.iter().map(|a| &a.own_house))
        .collect();
    let mut done: Vec<(String, usize, String)> = vec![];
    for h in blocks {
        for c in &h.checks {
            let key = (c.origin.clone(), c.line, c.ensure.src());
            if done.contains(&key) {
                continue;
            }
            done.push(key);
            let mut t = task(c.line);
            t.ensures.push(c.ensure.clone());
            at.push((c.line, c.origin.clone()));
            tasks.push(t);
        }
        for f in &h.fixes {
            let key = (f.origin.clone(), f.line, f.src.clone());
            if done.contains(&key) {
                continue;
            }
            done.push(key);
            let mut t = task(f.line);
            t.fixes.push((f.expr.clone(), f.src.clone()));
            at.push((f.line, f.origin.clone()));
            tasks.push(t);
        }
    }
    if tasks.is_empty() {
        return vec![];
    }
    let mut p = file.clone();
    p.tests.clear();
    p.evals.clear();
    p.eval_templates.clear();
    p.team = None;
    p.queues.clear();
    p.locks.clear();
    p.autonomy_rules.clear();
    p.policy.clear();
    p.policy_gates.clear();
    p.policy_gate_lines.clear();
    p.signals.clear();
    p.webhooks.clear();
    p.events.clear();
    p.rule_sets.clear();
    p.agents = vec![AgentDecl {
        name: "house_probe".into(),
        provider: "http".into(),
        url: Some("http://probe.invalid".into()),
        ..Default::default()
    }];
    p.workflows = tasks
        .into_iter()
        .enumerate()
        .map(|(i, t)| {
            let line = t.line;
            Workflow {
                undone: false,
                name: format!("house_probe_{i}"),
                params: vec![],
                out_name: None,
                out_type: Type::Text,
                body: Body {
                    agents: vec![AgentRef {
                        name: "house_probe".into(),
                        line,
                        ..Default::default()
                    }],
                    steps: vec![Step::Task(t), Step::Return(Expr::Var(OUT.into()), line)],
                    ..Default::default()
                },
                line,
                num: i,
                def: 0,
                frame: 0,
                from_task: false,
                doc: None,
                by_has_policy: false,
                leans: vec![],
                rests: vec![],
            }
        })
        .collect();
    let mut errs = crate::check::check(&p);
    let mine = |e: &String| {
        e.strip_prefix("line ")
            .and_then(|r| r.split(':').next())
            .and_then(|n| n.parse::<usize>().ok())
            .and_then(|n| {
                at.iter()
                    .find(|(l, _)| *l == n)
                    .map(|(_, o)| (n, o.clone()))
            })
    };
    errs.retain(|e| mine(e).is_some());
    if errs.is_empty() {
        let next = crate::generic::number(&mut p);
        errs = crate::types::settle(&p, next).0;
        errs.retain(|e| mine(e).is_some());
    }
    let mut said: Vec<String> = vec![];
    for e in errs {
        let (line, origin) = mine(&e).expect("kept for being mine");
        let rest = e.split_once(": ").map(|(_, r)| r).unwrap_or(&e);
        let msg = format!(
            "line {line}: {origin}: {rest} (a house rule reads the result as `out`, and nothing else of the program but its rules, functions and types)"
        );
        if !said.contains(&msg) {
            said.push(msg);
        }
    }
    said
}

/// How the agent of each task is known, going down a workflow: by name, or
/// not (it is a value, or a task of its own that takes the agent of whoever
/// runs it).
type Doer = Option<String>;

struct Writing<'a> {
    houses: &'a HashMap<String, HouseRules>,
    /// Per agent: tasks it does, and of them those that give a text.
    seen: HashMap<String, (usize, usize)>,
    /// A task whose agent is not known gives a text.
    open_text: bool,
    /// The types that are a text held to more.
    texts: std::collections::HashSet<String>,
}

impl Writing<'_> {
    fn gives_text(&self, t: &Task) -> bool {
        match &t.out_type {
            Type::Text => true,
            Type::Named(n) => self.texts.contains(n),
            _ => false,
        }
    }

    fn doer(&self, r: &AgentRef) -> Doer {
        (!r.handed && r.path.is_empty() && self.houses.contains_key(&r.name))
            .then(|| r.name.clone())
    }

    fn steps(&mut self, steps: &mut [Step], first: &Doer) {
        for s in steps {
            match s {
                Step::Task(t) => {
                    let who =
                        t.by.as_ref()
                            .map(|r| self.doer(r))
                            .unwrap_or_else(|| first.clone());
                    let text = self.gives_text(t);
                    // Whoever has it in the end hands it in, and holds it to
                    // its own rules (`held`, as it runs).
                    let to = t.hands.iter().filter(|h| !h.led).flat_map(|h| &h.to);
                    let mut others: Vec<String> = to.filter_map(|r| self.doer(r)).collect();
                    if !others.is_empty() {
                        others.extend(who);
                        for name in others {
                            let e = self.seen.entry(name).or_default();
                            e.0 += 1;
                            e.1 += usize::from(text);
                        }
                        continue;
                    }
                    match who {
                        Some(name) => {
                            let e = self.seen.entry(name.clone()).or_default();
                            e.0 += 1;
                            if text {
                                e.1 += 1;
                            }
                            write_into(t, &self.houses[&name], text);
                        }
                        None => self.open_text |= text,
                    }
                }
                Step::Workflow(w) => {
                    let own = w
                        .body
                        .agents
                        .first()
                        .map(|r| self.doer(r))
                        .unwrap_or_else(|| first.clone());
                    self.steps(&mut w.body.steps, &own);
                }
                other => {
                    for b in other.blocks_mut() {
                        self.steps(b, first);
                    }
                }
            }
        }
    }
}

/// Writes each agent's house rules into the tasks it does, where the agent
/// is named. A task whose agent is handed over as a value is written into
/// when it runs. Answers what is wrong: a rule with a mistake, and rules of
/// an agent whose tasks give no text for them to apply to.
pub fn apply(file: &mut File) -> Vec<String> {
    let houses: HashMap<String, HouseRules> = file
        .agents
        .iter()
        .map(|a| (a.name.clone(), a.house.clone()))
        .collect();
    // Every rule is read once where it is written, set or agent.
    let wrong = probe(file);
    if !wrong.is_empty() {
        return wrong;
    }
    if !houses.values().any(binds) {
        return vec![];
    }
    let mut w = Writing {
        houses: &houses,
        seen: HashMap::new(),
        open_text: false,
        texts: (file.types.iter())
            .filter(|t| t.held.is.is_some())
            .filter(|t| *file.under(&Type::Named(t.name.clone())) == Type::Text)
            .map(|t| t.name.clone())
            .collect(),
    };
    for wf in &mut file.workflows {
        let first = wf.body.agents.first().and_then(|r| w.doer(r));
        w.steps(&mut wf.body.steps, &first);
    }
    let mut wrong = vec![];
    for a in &file.agents {
        if !binds(&a.house) {
            continue;
        }
        if let Some((n, 0)) = w.seen.get(&a.name).copied() {
            if !w.open_text {
                let origins: Vec<String> = a
                    .house
                    .checks
                    .iter()
                    .map(|c| c.origin.clone())
                    .chain(a.house.fixes.iter().map(|f| f.origin.clone()))
                    .chain(a.house.disclose.iter().map(|d| d.origin.clone()))
                    .fold(vec![], |mut v, o| {
                        if !v.contains(&o) {
                            v.push(o);
                        }
                        v
                    });
                wrong.push(format!(
                    "line {}: agent `{}`: its house rules ({}) apply to tasks whose result is a `Text`, and none of its {n} task(s) gives one: give the rules to an agent that writes text, or leave them out",
                    a.line,
                    a.name,
                    origins.join(", ")
                ));
            }
        }
    }
    wrong
}

// ---- the engine's screens: `leash.moderate`, `leash.injection_scan` ----

/// What a screening backend answered, as the engine tool says it: `ok`, or
/// `flagged: <what was found>`. Read from the answer of a moderation endpoint
/// that speaks the OpenAI protocol (`{"results": [{"flagged": true,
/// "categories": {"hate": true}}]}`), from the plain form (`{"flagged": true,
/// "categories": ["hate"], "reason": "…"}`), or from a text: a declared tool's
/// own verdict, `ok` or whatever else it says.
pub fn verdict(answer: &serde_json::Value) -> Result<String, String> {
    use serde_json::Value;
    if let Value::String(s) = answer {
        let s = s.trim();
        return Ok(if s.is_empty() {
            "flagged".into()
        } else {
            s.to_string()
        });
    }
    let r = answer["results"]
        .as_array()
        .and_then(|a| a.first())
        .unwrap_or(answer);
    let Some(flagged) = r["flagged"].as_bool() else {
        return Err(format!(
            "the backend answered something that is no verdict (it says `flagged: true` or `false`): {}",
            crate::expr::short(answer, 200)
        ));
    };
    if !flagged {
        return Ok("ok".into());
    }
    let mut found: Vec<String> = match &r["categories"] {
        Value::Object(m) => m
            .iter()
            .filter(|(_, v)| v.as_bool() == Some(true))
            .map(|(k, _)| k.clone())
            .collect(),
        Value::Array(a) => a
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        _ => vec![],
    };
    if let Some(why) = r["reason"].as_str().filter(|w| !w.is_empty()) {
        found.push(why.to_string());
    }
    Ok(if found.is_empty() {
        "flagged".into()
    } else {
        format!("flagged: {}", found.join(", "))
    })
}

// ---- what a provider is sent besides the words ----

/// The door a request goes through, which says how a setting is spelt.
#[derive(Clone, Copy)]
pub enum Door {
    Anthropic,
    OpenAi,
    /// An agent behind a URL (`provider: http`): it is sent them all, as
    /// `settings`, and does what it likes with them.
    Custom,
}

/// How the agent says that its model is to write, for the record: nothing,
/// where it leaves all of it to the model's own defaults.
pub fn said_settings(a: &AgentDecl) -> Option<serde_json::Value> {
    use serde_json::{json, Value};
    let mut said = json!({});
    sampling(&mut said, a, Door::Custom);
    let mut s = said["settings"].take();
    if s.is_null() {
        s = json!({});
    }
    if let Some(n) = a.max_tokens {
        s["max_tokens"] = json!(n);
    }
    if let Some(level) = &a.thinking {
        s["thinking"] = json!(level);
    }
    (s != json!({})).then_some(s).filter(Value::is_object)
}

/// `temperature`, `top_p`, `stop` and `seed`, put in a request body as the
/// provider spells them. What the agent leaves unsaid is left out, so the
/// model's own default stands.
pub fn sampling(body: &mut serde_json::Value, a: &AgentDecl, door: Door) {
    use serde_json::json;
    let milli = |n: i64| json!(n as f64 / 1000.0);
    let more = a.parameters.iter().cloned();
    match door {
        Door::Custom => {}
        _ => {
            for (k, v) in more.clone() {
                body[k] = v;
            }
        }
    }
    match door {
        Door::Anthropic => {
            if let Some(t) = a.temperature {
                body["temperature"] = milli(t);
            }
            if let Some(p) = a.top_p {
                body["top_p"] = milli(p);
            }
            if !a.stop.is_empty() {
                body["stop_sequences"] = json!(a.stop);
            }
        }
        Door::OpenAi => {
            if let Some(t) = a.temperature {
                body["temperature"] = milli(t);
            }
            if let Some(p) = a.top_p {
                body["top_p"] = milli(p);
            }
            if !a.stop.is_empty() {
                body["stop"] = json!(a.stop);
            }
            if let Some(s) = a.seed {
                body["seed"] = json!(s);
            }
        }
        Door::Custom => {
            let mut s = serde_json::Map::new();
            if let Some(t) = a.temperature {
                s.insert("temperature".into(), milli(t));
            }
            if let Some(p) = a.top_p {
                s.insert("top_p".into(), milli(p));
            }
            if !a.stop.is_empty() {
                s.insert("stop".into(), json!(a.stop));
            }
            if let Some(n) = a.seed {
                s.insert("seed".into(), json!(n));
            }
            s.extend(more);
            if !s.is_empty() {
                body["settings"] = serde_json::Value::Object(s);
            }
        }
    }
}

/// Each rule as a line, with where it comes from.
pub fn describe(h: &HouseRules) -> Vec<String> {
    let mut out = vec![];
    for p in &h.persona {
        out.push(format!("{}: persona {}: {}", p.origin, p.field, p.src));
    }
    for c in &h.checks {
        out.push(c.ensure.src());
    }
    for f in &h.fixes {
        out.push(format!("{}: fix {}", f.origin, f.src));
    }
    for d in &h.disclose {
        out.push(format!("{}: disclose \"{}\"", d.origin, d.text));
    }
    out
}
