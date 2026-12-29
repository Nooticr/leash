//! What a task reads of what the program remembers and knows, and what it
//! remembers: see `memory.rs` and `knowledge.rs` for the stores.
//!
//! As a task begins, each `reads: [customer(c.id)]` is read once and goes on
//! the journal (`memory.read`, with the version); each `knows: [policies top
//! 4]` is searched once and goes on the journal (`knowledge.retrieved`, with
//! the passages). A task played again, or resumed, finds both there and asks
//! no store and searches nothing. What a task proposes to write is worked
//! out when its result is in and every `ensure` has passed, goes on the
//! `task.done` line, and is written to the store held to the version the
//! task read (`memory.written`).

use super::*;
use crate::memory::Mop;

type Saved = Vec<(String, Option<Value>)>;

/// The most turns a `summarized` session keeps waiting beside its window: a
/// program that never summarizes does not grow a conversation without end.
const LEAVING_MOST: usize = 1000;

/// How a fault of what a task reads begins.
fn reading(t: &Task) -> String {
    format!("task `{}`: `reads: ", t.name)
}

impl<'a, 'h> Runtime<'a, 'h> {
    /// Reads what the task says it reads, and finds what it says it knows;
    /// each is put where the task's goal and checks read it by name. What
    /// was in the way of those names is kept in `saved`, to be put back.
    pub(super) fn kept_begin(&mut self, t: &'a Task, a: &str, p: &str, saved: &mut Saved) -> R<()> {
        self.know.clear();
        for (i, r) in t.kept.reads.iter().enumerate() {
            let shown = match &r.when {
                Some(w) => self.ev(w)? == true,
                None => true,
            };
            // What the task adds to is read all the same: it is written
            // whole, held to the version read.
            let adds = t.kept.remembers.iter().any(|m| m.name == r.name);
            let read = match shown || adds {
                true => Some(self.kept_read(&reading(t), r, i as u32, a, p, false)?),
                false => None,
            };
            let v = match read.filter(|_| shown) {
                Some(v) => v,
                None => self.nothing_kept(r)?,
            };
            saved.push((r.name.clone(), self.globals.insert(r.name.clone(), v)));
        }
        for (j, k) in t.kept.knows.iter().enumerate() {
            // An agent's own is looked up when it has the task.
            if k.of.is_some() {
                continue;
            }
            let ids = self.kept_know(t, k, j as u32, a, p)?;
            saved.push((k.source.clone(), self.globals.insert(k.source.clone(), ids)));
        }
        Ok(())
    }

    /// The passages a task was given of the knowledge that is named, each as
    /// its goal shows it: none where `x` is no such name.
    pub(super) fn passages_of(&self, x: &Expr) -> Option<Vec<Value>> {
        let Expr::Var(name) = x else { return None };
        let its = |k: &&Known| k.source == *name && k.of.is_none();
        let said = (self.know.iter().find(its)?.hits)
            .iter()
            .map(|h| json!({"passage": h["id"], "text": h["text"]}));
        Some(said.collect())
    }

    pub(super) fn kept_end(&mut self, saved: Saved) {
        self.know.clear();
        for (name, old) in saved.into_iter().rev() {
            match old {
                Some(v) => self.globals.insert(name, v),
                None => self.globals.remove(&name),
            };
        }
    }

    /// What `r` reads when nothing is kept: no turns, no subjects, the blank
    /// of a memory's type.
    fn nothing_kept(&mut self, r: &KeptRef) -> R<Value> {
        let Some(m) = self.file.memory(&r.name).filter(|_| r.similar.is_none()) else {
            return Ok(json!([]));
        };
        let key_v = self.ev(&r.key)?;
        let key = crate::memory::key_of(&key_v);
        key.ok()
            .and_then(|k| crate::memory::start(m, self.file, &k))
            .ok_or_else(|| {
                Stop::Failed(format!(
                    "`reads: {}({})`: the type has no blank value",
                    r.name, r.src
                ))
            })
    }

    /// What `r` reads. `now`: as it stands in the store at this moment, as a
    /// `recall` says; a task reads what its run has read of it already.
    fn kept_read(
        &mut self,
        who: &str,
        r: &KeptRef,
        i: u32,
        a: &str,
        p: &str,
        now: bool,
    ) -> R<Value> {
        let shown = format!("{who}{}`", r.shown());
        if let Some(top) = r.similar {
            return self.kept_recall(shown, r, top, i, a, p);
        }
        let key_v = self.ev(&r.key)?;
        let key =
            crate::memory::key_of(&key_v).map_err(|m| Stop::Failed(format!("{shown}: {m}")))?;
        let slot = format!("{}\u{0}{key}", r.name);
        let session = self.file.session(&r.name);
        // On the journal: what the run read. Else what this run has read or
        // written of it already. Else the store, once.
        let (stored, version, none) = if let Some(ev) = self.journal.recorded(a, "memory.read", i) {
            let d = &ev["data"];
            let v = d["value"].clone();
            // What an erasure left in a finished run's journal.
            let v = if v == json!({"erased": true}) {
                Value::Null
            } else {
                v
            };
            let none = v.is_null() || d["none"] == true;
            (v, d["version"].as_u64().unwrap_or(0), none)
        } else {
            let seen = self.kept_seen.lock().unwrap().get(&slot).cloned();
            // Who else speaks in a conversation its steps share is heard.
            let shared = (self.talk.as_ref()).is_some_and(|(s, k)| *s == r.name && *k == key);
            let (held, version, cached) = match seen.filter(|_| !now && !shared) {
                Some((version, value)) => (value, version, true),
                None => {
                    let board = self.board.clone().ok_or_else(|| {
                        Stop::Failed(format!("{shown}: this run has nowhere to keep it"))
                    })?;
                    let got = self
                        .kept(
                            &*board,
                            "",
                            &crate::keep::Op::Memory(Mop::Get {
                                memory: r.name.clone(),
                                key: key.clone(),
                            }),
                            self.clock(),
                        )
                        .map_err(|m| Stop::Failed(format!("{shown}: {m}")))?;
                    (
                        got["value"].clone(),
                        got["version"].as_u64().unwrap_or(0),
                        false,
                    )
                }
            };
            // Nothing written yet, or erased: the blank of its type.
            let none = held.is_null();
            let stored = self.or_blank(held, &r.name, &key);
            if stored.is_null() {
                return Err(Stop::Failed(format!(
                    "{shown}: the type has no blank value"
                )));
            }
            let mut d = json!({"memory": r.name, "key": key, "kind": if session.is_some() { "session" } else { "memory" },
                "value": stored, "version": version, "cached": cached});
            if none && now {
                d["none"] = json!(true);
            }
            self.emit(a, p, "memory.read", i, d);
            (stored, version, none)
        };
        // A scrubbed or old journal says nothing: the blank.
        let stored = self.or_blank(stored, &r.name, &key);
        self.kept_seen
            .lock()
            .unwrap()
            .insert(slot, (version, stored.clone()));
        // A step hears that nobody has written of it yet.
        if now && none && session.is_none() {
            return Ok(Value::Null);
        }
        // What the task is given: the record, or the turns, or the turns
        // that left the window and wait to be summarized.
        let given = match session {
            Some(_) if r.leaving => {
                Value::Array(stored["leaving"].as_array().cloned().unwrap_or_default())
            }
            Some(s) => {
                let turns = stored["turns"].as_array().cloned().unwrap_or_default();
                let from = turns.len().saturating_sub(s.window);
                Value::Array(turns[from..].to_vec())
            }
            None => stored,
        };
        let ty = crate::memory::read_type(self.file, &r.name).expect("checked at compile time");
        conform(&given, &ty, self.file).map_err(|m| {
            Stop::Failed(format!(
                "{shown}: what is kept for `{key}` is not {} as the program now declares it ({m}): `leash memory <program> erase {} {key}` forgets it",
                expr::a_type(&ty),
                r.name
            ))
        })?;
        Ok(given)
    }

    /// The subjects of a memory nearest a text in meaning (`reads: [customer
    /// similar(q) top 3]`), found once and on the journal (`memory.recalled`,
    /// each with its key, version, score and value). A run played again
    /// reads them there and asks no model and no store.
    fn kept_recall(
        &mut self,
        shown: String,
        r: &KeptRef,
        top: usize,
        i: u32,
        a: &str,
        p: &str,
    ) -> R<Value> {
        let file: &'a File = self.file;
        let ty = crate::memory::read_type(file, &r.name).expect("checked at compile time");
        let subjects: Vec<Value> = if let Some(ev) = self.journal.recorded(a, "memory.recalled", i)
        {
            ev["data"]["subjects"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        } else {
            let query: String = match r.any {
                true => String::new(),
                false => expr::text(&self.ev(&r.key)?).chars().take(2000).collect(),
            };
            let board = self
                .board
                .clone()
                .ok_or_else(|| Stop::Failed(format!("{shown}: this run has nowhere to keep it")))?;
            let all = self
                .kept(
                    &*board,
                    "",
                    &crate::keep::Op::Memory(Mop::List {
                        memory: r.name.clone(),
                    }),
                    self.clock(),
                )
                .map_err(|m| Stop::Failed(format!("{shown}: {m}")))?;
            let all: Vec<Value> = all
                .as_array()
                .into_iter()
                .flatten()
                .cloned()
                .map(|mut s| {
                    if s["erased"] != true && !s["value"].is_null() {
                        s["value"] = self.as_now(s["value"].take(), &r.name);
                    }
                    s
                })
                .collect();
            let all = Value::Array(all);
            let mut held: Vec<&Value> = all
                .as_array()
                .into_iter()
                .flatten()
                .filter(|s| s["erased"] != true && !s["value"].is_null())
                .collect();
            if let Some((e, src)) = &r.filter {
                let mut meant = vec![];
                for s in held {
                    self.scopes
                        .push(HashMap::from([(r.name.clone(), s["value"].clone())]));
                    let is = self.eval(e);
                    self.scopes.pop();
                    let is = is.map_err(|m| {
                        Stop::Failed(format!("{shown}: `where {src}`, of {}: {m}", s["key"]))
                    })?;
                    if is == true {
                        meant.push(s);
                    }
                }
                held = meant;
            }
            let d = if r.any {
                // The last written first.
                held.sort_by_key(|s| std::cmp::Reverse(s["at"].as_u64()));
                // Of those written in one moment, as this run wrote them.
                if held.windows(2).any(|w| w[0]["at"] == w[1]["at"]) {
                    let mine: HashMap<String, usize> = self.journal.with(|j| {
                        j.of_kind("memory.written")
                            .filter(|e| e["data"]["memory"] == r.name.as_str())
                            .filter_map(|e| e["data"]["key"].as_str().map(String::from))
                            .enumerate()
                            .map(|(n, key)| (key, n + 1))
                            .collect()
                    });
                    let nth = |s: &Value| mine.get(s["key"].as_str().unwrap_or("")).copied();
                    held.sort_by_key(|s| std::cmp::Reverse((s["at"].as_u64(), nth(s))));
                }
                let hold = held.len();
                held.truncate(top);
                let subjects: Vec<Value> = held
                    .iter()
                    .map(|s| json!({"key": s["key"], "version": s["version"], "value": s["value"]}))
                    .collect();
                let mut d = json!({"memory": r.name, "top": top, "subjects": subjects});
                // Some were left out: it is said, and not passed over.
                if hold > top {
                    d["of"] = json!(hold);
                }
                d
            } else {
                let decl = file.memory(&r.name).expect("checked at compile time");
                let by = (decl.recall.as_deref().and_then(|n| file.agent(n)))
                    .expect("checked at compile time");
                let texts: Vec<String> = held.iter().map(|s| compared(decl, &s["value"])).collect();
                let mut shelf = board.vectors().map(|dir| {
                    let live = remembered(decl, &all);
                    crate::vectors::Shelf::at(&dir, "memory", &r.name, by, live.iter())
                });
                let found = self
                    .embed_held(by, a, p, i, &mut shelf, &mut |embed| {
                        crate::knowledge::nearest(&query, &texts, top, embed)
                    })
                    .map_err(|m| Stop::Failed(format!("{shown}: {m}")))?;
                // What was erased while this was written is not to stay.
                if let Some(shelf) = shelf.filter(|s| s.save()) {
                    let op = crate::keep::Op::Memory(Mop::List {
                        memory: r.name.clone(),
                    });
                    let now = self.kept(&*board, "", &op, self.clock());
                    shelf.still(remembered(decl, &now.unwrap_or_default()).iter());
                }
                let subjects: Vec<Value> = found
                    .iter()
                    .map(|(n, score)| {
                        let s = held[*n];
                        json!({"key": s["key"], "version": s["version"],
                                "score": (score * 1000.0).round() / 1000.0, "value": s["value"]})
                    })
                    .collect();
                json!({"memory": r.name, "query": query, "top": top, "by": by.name,
                        "subjects": subjects})
            };
            let subjects = d["subjects"].as_array().cloned().unwrap_or_default();
            self.emit(a, p, "memory.recalled", i, d);
            subjects
        };
        // What it read of each: a `remember` of one that has changed since is
        // told so, as after a `recall` by its name.
        for s in subjects
            .iter()
            .filter(|s| s["value"] != json!({"erased": true}))
        {
            let key = s["key"].as_str().unwrap_or("");
            let version = s["version"].as_u64().unwrap_or(0);
            let value = self.or_blank(s["value"].clone(), &r.name, key);
            let slot = format!("{}\u{0}{key}", r.name);
            self.kept_found
                .lock()
                .unwrap()
                .insert(slot, (version, value));
        }
        // What an erasure took out of a finished run is not given back.
        let values: Vec<Value> = subjects
            .iter()
            .map(|s| s["value"].clone())
            .filter(|v| *v != json!({"erased": true}))
            .map(|v| self.as_now(v, &r.name))
            .collect();
        for v in &values {
            conform(v, &ty, file).map_err(|m| {
                Stop::Failed(format!(
                    "{shown}: a subject kept is not {} as the program now declares it ({m})",
                    expr::a_type(&ty)
                ))
            })?;
        }
        Ok(Value::Array(values))
    }

    /// Plays `search` with an embedding model held to the data policy of the
    /// agent that embeds, as a turn of a chat is (`Sieve`): every text it
    /// sends, the question as much as each subject or passage, is masked,
    /// and one that holds what may not go to that model stops the search
    /// before anything is sent (`data.denied`, by kind, never by value).
    fn embed_held<T>(
        &mut self,
        by: &'a AgentDecl,
        a: &str,
        p: &str,
        n: u32,
        shelf: &mut Option<crate::vectors::Shelf>,
        search: &mut dyn FnMut(&mut crate::knowledge::Embed) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut sieve =
            crate::data_policy::Sieve::new(self.file, by, crate::hardening::Spotlight::off());
        if !sieve.active() {
            let host = &mut *self.host;
            return shelved(shelf, search, &mut |xs| Ok(xs.to_vec()), &mut |xs| {
                host.embed(by, xs)
            });
        }
        // Every text the search would send, held to the policy before the
        // first is sent: the search played once with a model that answers
        // nothing of worth and is sent nothing. Otherwise the batches before
        // the one that holds a denied kind would be sent, and paid for.
        let mut looked =
            crate::data_policy::Sieve::new(self.file, by, crate::hardening::Spotlight::off());
        let mut denied = None;
        let _ = search(&mut |xs| match looked.embedding(xs) {
            Ok(_) => Ok(vec![vec![1.0]; xs.len()]),
            Err(d) => {
                denied = Some(d);
                Err(String::new())
            }
        });
        let host = &mut *self.host;
        let got = if denied.is_some() {
            Err(String::new())
        } else {
            let mut masked = |xs: &[String]| {
                sieve.embedding(xs).map_err(|d| {
                    denied = Some(d);
                    String::new()
                })
            };
            shelved(shelf, search, &mut masked, &mut |xs| host.embed(by, xs))
        };
        for (k, count, values) in sieve.masker.take() {
            self.emit(
                a,
                p,
                "data.masked",
                n,
                json!({"agent": by.name, "embedding": true, "kind": k.single(), "n": count, "values": values}),
            );
        }
        if let Some(d) = denied {
            let kinds: Vec<&str> = d.counts.keys().map(|k| k.word()).collect();
            let said = crate::data_policy::said_kinds(&d.counts);
            self.emit(
                a,
                p,
                "data.denied",
                n,
                json!({"to": "model", "agent": by.name, "embedding": true, "kinds": kinds, "why": said}),
            );
            return Err(format!(
                "agent `{}` would be sent {said} to embed, which the policy does not let its model have (`deny ... to model`): blocked by the data policy",
                by.name
            ));
        }
        got
    }

    /// The passages a source gives for one task, found once and on the
    /// journal. Answers their ids, as the task reads them.
    pub(super) fn kept_know(
        &mut self,
        t: &'a Task,
        k: &'a Knows,
        j: u32,
        a: &str,
        p: &str,
    ) -> R<Value> {
        let decl = self
            .file
            .knowledge_of(&k.source)
            .expect("checked at compile time");
        let untrusted = decl.tool.is_some();
        let hits: Vec<Value> = if let Some(ev) = self.journal.recorded(a, "knowledge.retrieved", j)
        {
            ev["data"]["chunks"].as_array().cloned().unwrap_or_default()
        } else {
            let query = match &k.about {
                Some((e, _)) => expr::text(&self.ev(e)?),
                None => self.goal_words(t),
            };
            let query: String = query.chars().take(2000).collect();
            let mut data = json!({"source": k.source, "index": decl.index, "query": query, "top": k.top,
                "untrusted": untrusted});
            let hits: Vec<Value> = match (&decl.tool, &decl.embedder) {
                (None, None) => crate::knowledge::search(decl, &query, k.top)
                    .iter()
                    .map(|h| h.json())
                    .collect(),
                // `index: meaning by <agent>`: compared by what they mean.
                (None, Some(by)) => {
                    let agent = self.file.agent(by).expect("checked at compile time");
                    data["by"] = json!(by);
                    let mut shelf = self.board.as_ref().and_then(|b| b.vectors()).map(|dir| {
                        let live = crate::knowledge::chunks_of(decl);
                        let live = live.iter().map(|c| &c.text);
                        crate::vectors::Shelf::at(&dir, "knowledge", &k.source, agent, live)
                    });
                    match self.embed_held(agent, a, p, j, &mut shelf, &mut |embed| {
                        crate::knowledge::search_meaning(decl, &query, k.top, embed)
                    }) {
                        Ok(hits) => {
                            shelf.inspect(|s| {
                                s.save();
                            });
                            hits.iter().map(|h| h.json()).collect()
                        }
                        Err(m) => {
                            return self
                                .task_failed(
                                    a,
                                    p,
                                    &format!("task `{}`: `knows: [{}]`: {m}", t.name, k.source),
                                )
                                .map(|_| Value::Null)
                        }
                    }
                }
                (Some(tool), _) => {
                    data["tool"] = json!(tool);
                    self.know_from_tool(t, k, tool, &query, j, a, p)?
                }
            };
            data["chunks"] = Value::Array(hits.clone());
            self.emit(a, p, "knowledge.retrieved", j, data);
            hits
        };
        let ids = hits.iter().map(|h| h["id"].clone()).collect();
        self.know.push(Known {
            source: k.source.clone(),
            hits,
            untrusted,
            of: k.of.clone(),
        });
        Ok(Value::Array(ids))
    }

    /// A source that is a tool: asked now, through the policy's gates, limits
    /// and rules like any call, and on the record as one.
    #[allow(clippy::too_many_arguments)]
    fn know_from_tool(
        &mut self,
        t: &Task,
        k: &Knows,
        tool: &str,
        query: &str,
        j: u32,
        a: &str,
        p: &str,
    ) -> R<Vec<Value>> {
        let full = if tool.contains('.') {
            tool.to_string()
        } else {
            self.file
                .full_tool(tool)
                .unwrap_or_else(|| tool.to_string())
        };
        let shown = format!("task `{}`: `knows: [{}]`", t.name, k.source);
        let mut args = json!({"query": query});
        if self.file.contract(&full).is_some_and(|c| {
            c.inputs
                .iter()
                .any(|(n, ty)| n == "limit" && *ty == Type::Int)
        }) {
            args["limit"] = json!(k.top);
        }
        let n = key_of(&["knowledge", &k.source]);
        if let Some(src) = self.gate(&full, None) {
            self.emit(
                a,
                p,
                "gate.blocked",
                n,
                json!({"tool": full, "require": src, "by": "knowledge"}),
            );
            return self
                .task_failed(a, p, &format!("{shown}: `{full}` blocked by gate: {src}"))
                .map(|_| vec![]);
        }
        if let Some(said) = self.tool_out(&full) {
            self.emit(a, p, "tool.denied", n, not_asked(&full, &said));
            let why = match crate::rest::said(&said) {
                true => format!("{shown}: {said}"),
                false => format!("{shown}: `{full}` is not connected ({said})"),
            };
            return self.task_failed(a, p, &why).map(|_| vec![]);
        }
        let key = call_key(self.asks_as(a), a, &full, &args, j);
        if let Some(why) = self.over_calls(&full, &key, &args) {
            self.emit(
                a,
                p,
                "gate.blocked",
                n,
                json!({"tool": full, "require": why, "by": "knowledge"}),
            );
            return self
                .task_failed(a, p, &format!("{shown}: `{full}` blocked: {why}"))
                .map(|_| vec![]);
        }
        match self.rule_check(
            a,
            p,
            &key,
            &full,
            &args,
            json!({"knowledge": k.source}),
            None,
            None,
            0,
        ) {
            Ok(None) => {}
            Ok(Some(why)) => {
                return self
                    .task_failed(a, p, &format!("{shown}: nobody answered in time ({why})"))
                    .map(|_| vec![])
            }
            Err(Held::Shut(m)) => {
                return self
                    .task_failed(a, p, &format!("{shown}: {m}"))
                    .map(|_| vec![])
            }
            Err(Held::Refused(m)) | Err(Held::Told(m, _)) => {
                return self
                    .task_failed(a, p, &format!("{shown}: {m}"))
                    .map(|_| vec![])
            }
            Err(Held::Stop(stop)) => return Err(stop),
        }
        self.emit(
            a,
            p,
            "tool.called",
            n,
            json!({"tool": full, "args": args, "key": key, "by": "knowledge"}),
        );
        let began = Instant::now();
        let own = if self.host.answers_for(&full) {
            None
        } else {
            crate::builtin::call_reading_in(
                &full,
                &args,
                &Value::Null,
                self.file.root.as_deref(),
                self.host.writes_files(),
                crate::egress::sandbox_for(self.file, t.by.as_ref().map(|r| r.name.as_str()))
                    .as_ref(),
            )
        };
        let result = match own {
            Some(own) => own,
            None => {
                let agent = t.by.as_ref().map(|r| r.name.clone());
                self.tool_from(a, agent.as_deref(), &full, &args, &key)
            }
        };
        let ms = began.elapsed().as_millis() as i64;
        self.charge(0, ms);
        let (ok, text) = match &result {
            Ok(v) => (true, expr::short(v, 400)),
            Err(m) => (false, m.clone()),
        };
        self.emit(
            a,
            p,
            "tool.returned",
            n,
            json!({"tool": full, "ok": ok, "result": text, "ms": ms, "by": "knowledge"}),
        );
        match result {
            Ok(v) => Ok(crate::knowledge::from_answer(&k.source, &v, k.top)
                .iter()
                .map(|c| json!({"id": c.id, "sha": c.sha, "score": null, "text": c.text}))
                .collect()),
            Err(m) => self
                .task_failed(a, p, &format!("{shown}: `{full}` failed: {m}"))
                .map(|_| vec![]),
        }
    }

    /// What the task has been given of its knowledge, and what this agent
    /// brings of its own, to be read beside what it reads.
    pub(super) fn know_text(&self, agent: &str) -> String {
        let mut s = String::new();
        let its = |k: &&Known| k.of.as_ref().is_none_or(|of| of == agent);
        for k in self.know.iter().filter(its) {
            s.push_str("\n\n");
            s.push_str(&crate::knowledge::render(&k.source, &k.hits, k.untrusted));
        }
        s
    }

    // ---- what a task remembers ----

    /// What the task proposes to write, worked out from its result and what
    /// it read: for each memory, the whole record as it would be; for each
    /// session, the turns as they would be.
    pub(super) fn kept_proposals(
        &mut self,
        t: &Task,
        a: &str,
        out: &Value,
        by: &str,
    ) -> Result<Vec<Value>, String> {
        if t.kept.remembers.is_empty() {
            return Ok(vec![]);
        }
        self.scopes
            .push(HashMap::from([(t.out_name.clone(), out.clone())]));
        let r = self.proposals_inner(t, a, by);
        self.scopes.pop();
        r
    }

    fn proposals_inner(&mut self, t: &Task, a: &str, by: &str) -> Result<Vec<Value>, String> {
        let mut out = vec![];
        let calls = |s: &crate::ast::SessionDecl| s.calls;
        let made = t
            .kept
            .remembers
            .iter()
            .any(|r| self.file.session(&r.name).is_some_and(calls))
            .then(|| self.journal.with(|j| crate::work::calls(j, a)))
            .flatten();
        for r in &t.kept.remembers {
            let shown = format!("`remembers: {}({})`", r.name, r.src);
            let key_v = self.eval(&r.key).map_err(|m| format!("{shown}: {m}"))?;
            let key = crate::memory::key_of(&key_v).map_err(|m| format!("{shown}: {m}"))?;
            let slot = format!("{}\u{0}{key}", r.name);
            let (version, stored) = self
                .kept_seen
                .lock()
                .unwrap()
                .get(&slot)
                .cloned()
                .ok_or_else(|| {
                    format!("{shown}: the task has not read `{}` for `{key}`", r.name)
                })?;
            let value = self.proposed(r, &shown, &stored, made.as_deref(), Some(by))?;
            let kind = match self.file.session(&r.name) {
                Some(_) => "session",
                None => "memory",
            };
            out.push(json!({"memory": r.name, "key": key, "kind": kind, "expect": version, "value": value}));
        }
        // The turns a task summarized are let go once it has passed its
        // checks: held to the version it read, so a turn that left the
        // window meanwhile is not let go unread.
        for r in t.kept.reads.iter().filter(|r| r.leaving) {
            let shown = format!("`reads: {}({}) leaving`", r.name, r.src);
            let key_v = self.eval(&r.key).map_err(|m| format!("{shown}: {m}"))?;
            let key = crate::memory::key_of(&key_v).map_err(|m| format!("{shown}: {m}"))?;
            let slot = format!("{}\u{0}{key}", r.name);
            let (version, stored) = self
                .kept_seen
                .lock()
                .unwrap()
                .get(&slot)
                .cloned()
                .ok_or_else(|| format!("{shown}: the task has not read it"))?;
            if stored["leaving"].as_array().is_none_or(|l| l.is_empty()) {
                continue;
            }
            out.push(
                json!({"memory": r.name, "key": key, "kind": "session", "expect": version,
                "value": {"turns": stored["turns"], "leaving": []}}),
            );
        }
        Ok(out)
    }

    /// What would be kept once `r` is written over `stored`: the record with
    /// its new fields, or the turns with one more. `made`: the calls of the
    /// task it is a turn of; `by`: who did that task.
    fn proposed(
        &mut self,
        r: &Remembers,
        shown: &str,
        stored: &Value,
        made: Option<&str>,
        by: Option<&str>,
    ) -> Result<Value, String> {
        let mut values = vec![];
        for (field, e, src) in &r.fields {
            let v = self
                .eval(e)
                .map_err(|m| format!("{shown}: `{field}: {src}`: {m}"))?;
            values.push((field.clone(), v, src.clone()));
        }
        if let Some(m) = self.file.memory(&r.name) {
            let Type::Named(base) = &m.ty else {
                return Ok(stored.clone());
            };
            let decl = self.file.type_decl(base).expect("checked at compile time");
            let mut record = stored.clone();
            for (field, v, src) in values {
                let ty = &decl
                    .fields
                    .iter()
                    .find(|(n, _)| *n == field)
                    .expect("checked")
                    .1;
                conform(&v, ty, self.file).map_err(|m| {
                    format!("{shown}: `{field}: {src}` is not {}: {m}", expr::a_type(ty))
                })?;
                record[field.as_str()] = v;
            }
            Ok(record)
        } else {
            let s = self.file.session(&r.name).expect("checked at compile time");
            let get = |name: &str| {
                values
                    .iter()
                    .find(|(n, _, _)| n == name)
                    .map(|(_, v, _)| v.clone())
                    .unwrap_or(Value::Null)
            };
            let (user, assistant) = (get("user"), get("assistant"));
            for (name, v) in [("user", &user), ("assistant", &assistant)] {
                if !v.is_string() {
                    return Err(format!("{shown}: `{name}` is not a Text"));
                }
            }
            let mut turn = json!({"user": user, "assistant": assistant});
            let calls = match get("calls") {
                Value::Null => json!(made),
                said => said,
            };
            if s.calls && calls.as_str().is_some_and(|c| !c.is_empty()) {
                turn["calls"] = calls;
            }
            if s.names {
                for (name, own) in [("from", None), ("by", by)] {
                    let who = match get(name) {
                        Value::Null => json!(own),
                        said => said,
                    };
                    if who.as_str().is_some_and(|w| !w.trim().is_empty()) {
                        turn[name] = who;
                    }
                }
            }
            Ok(and_said(s, stored, vec![turn]))
        }
    }

    /// What was kept, with what its type says of a field it was kept without:
    /// a record written before the program had the field has it all the same.
    fn as_now(&self, mut held: Value, name: &str) -> Value {
        let ty = match self.file.has_defaults() {
            true => crate::memory::read_type(self.file, name),
            false => None,
        };
        let Some(ty) = ty else { return held };
        if self.file.memory(name).is_some() {
            return expr::whole(held, &ty, self.file);
        }
        for part in ["turns", "leaving"] {
            if let Some(turns) = held.get_mut(part) {
                *turns = expr::whole(turns.take(), &ty, self.file);
            }
        }
        held
    }

    /// What is held, or, where nothing is, what a memory or a session holds
    /// before anything is written.
    pub(super) fn or_blank(&self, held: Value, name: &str, key: &str) -> Value {
        if !held.is_null() {
            return self.as_now(held, name);
        }
        match self.file.memory(name) {
            Some(m) => crate::memory::start(m, self.file, key).unwrap_or(Value::Null),
            None => json!({"turns": []}),
        }
    }

    // ---- what a step reads, writes and forgets ----

    /// `recall`, `remember` and `forget`, as steps of their own.
    pub(super) fn memory_step(&mut self, k: &'a Keep, a: &str, p: &str) -> R<()> {
        use crate::ast::KeepOp;
        match &k.op {
            KeepOp::Recall { read, bind } => {
                let v = self.kept_read("`recall ", read, 0, a, p, true)?;
                self.bind(bind, v);
                Ok(())
            }
            KeepOp::Remember { write } => self.remember(write, k.was, a, p),
            KeepOp::Forget { name, key, src } => {
                let shown = format!("`forget {name}({src})`");
                if self.journal.recorded(a, "memory.forgotten", 0).is_none() {
                    self.stop_here()?;
                    let key = self.subject(key, &shown)?;
                    let op = Mop::Erase {
                        memory: name.clone(),
                        key: key.clone(),
                        by: self.run_id.clone(),
                    };
                    let id = format!("{}:{a}#forget", self.run_id);
                    let r = self.memorized(&id, op, &shown)?;
                    // A memory that says `erase on request` promises that the
                    // records of finished runs forget it too.
                    let journals = match self.journal.folder() {
                        Some(dir) if crate::memory::erasable(self.file, name) => {
                            let done = crate::memory::scrub_journals(&dir, name, &key);
                            self.engines(done)
                                .map_err(|m| Stop::Failed(format!("`forget {name}`: {m}")))?
                        }
                        _ => 0,
                    };
                    let d = json!({"memory": name, "key": key, "version": r["version"],
                        "existed": r["existed"], "journals": journals});
                    self.emit(a, p, "memory.forgotten", 0, d);
                }
                let ev = self.journal.recorded(a, "memory.forgotten", 0);
                let d = ev.map(|e| e["data"].clone()).unwrap_or_default();
                let key = d["key"].as_str().unwrap_or("");
                let slot = format!("{name}\u{0}{key}");
                let blank = self.or_blank(Value::Null, name, key);
                let version = d["version"].as_u64().unwrap_or(0);
                let mut seen = self.kept_seen.lock().unwrap();
                seen.insert(slot, (version, blank));
                Ok(())
            }
            _ => unreachable!("not a step of memory"),
        }
    }

    fn subject(&mut self, key: &Expr, shown: &str) -> R<String> {
        let v = self.ev(key)?;
        crate::memory::key_of(&v).map_err(|m| Stop::Failed(format!("{shown}: {m}")))
    }

    pub(super) fn memorized(&self, id: &str, op: Mop, shown: &str) -> R<Value> {
        let fail = |m: String| Stop::Failed(format!("{shown}: {m}"));
        let board = self.board.clone();
        let board = board.ok_or_else(|| fail("this run has nowhere to keep it".into()))?;
        self.kept(&*board, id, &crate::keep::Op::Memory(op), self.clock())
            .map_err(fail)
    }

    /// `remember users(id) { visits: users.visits + 1 }`: these fields of the
    /// record as it stands in the store, whoever wrote the others. A field
    /// another run changed since this one read it is not written over, unless
    /// what is written is worked out from what is there now.
    fn remember(&mut self, w: &'a Remembers, was: bool, a: &str, p: &str) -> R<()> {
        let shown = format!("`remember {}({})`", w.name, w.src);
        let slot = |key: &str| format!("{}\u{0}{key}", w.name);
        if let Some(ev) = self.journal.recorded(a, "memory.written", 0) {
            let d = &ev["data"];
            let key = d["key"].as_str().unwrap_or("");
            let value = match &d["value"] {
                v if *v == json!({"erased": true}) => Value::Null,
                v => v.clone(),
            };
            let value = self.or_blank(value, &w.name, key);
            let version = d["version"].as_u64().unwrap_or(0);
            let mut seen = self.kept_seen.lock().unwrap();
            seen.insert(slot(key), (version, value.clone()));
            drop(seen);
            self.wrote_record(a, p, &w.name, &value, 0);
            return Ok(());
        }
        self.stop_here()?;
        let key = self.subject(&w.key, &shown)?;
        let session = self.file.session(&w.name);
        // The later of what it read by name and what it found by a search.
        let read = {
            let seen = self.kept_seen.lock().unwrap();
            let found = self.kept_found.lock().unwrap();
            let of = [seen.get(&slot(&key)), found.get(&slot(&key))];
            of.into_iter().flatten().max_by_key(|(v, _)| *v).cloned()
        };
        let id = format!("{}:{a}#remember", self.run_id);
        let run = self.run_id.clone();
        let put = |value: Value, expect: u64| Mop::Put {
            memory: w.name.clone(),
            key: key.clone(),
            value,
            expect,
            run: run.clone(),
            was,
        };
        // Written already, by a process that died before its line was: asked
        // for at a version that no subject has, it is answered as it was then,
        // or not at all.
        let done = match self.fresh {
            true => None,
            false => self.memorized(&id, put(Value::Null, u64::MAX), &shown).ok(),
        };
        let mut tries = 0;
        let (version, value, before) = loop {
            let get = Mop::Get {
                memory: w.name.clone(),
                key: key.clone(),
            };
            let got = self.memorized("", get.clone(), &shown)?;
            let version = got["version"].as_u64().unwrap_or(0);
            let stored = self.or_blank(got["value"].clone(), &w.name, &key);
            // What is there is what this run knows of it.
            if let Some(r) = &done {
                break (version, stored, r.get("was").cloned());
            }
            // What this run read of it, and another has changed since.
            if let Some((v0, was)) = read.as_ref().filter(|_| session.is_none()) {
                let moved = w.fields.iter().find(|(field, e, _)| {
                    let mut names = vec![];
                    expr::reads(e, &mut vec![], &mut names);
                    *v0 != version && was[field] != stored[field] && !names.contains(&w.name)
                });
                if let Some((field, ..)) = moved {
                    self.kept_seen.lock().unwrap().remove(&slot(&key));
                    self.kept_found.lock().unwrap().remove(&slot(&key));
                    let by = match got["by"].as_str() {
                        Some(run) => format!("run `{run}`"),
                        None => "a person".to_string(),
                    };
                    return Err(Stop::Failed(format!(
                        "{shown}: {by} changed `{field}` for `{key}` since this run read it, and nothing was written. Work it out from what is there when it is written (`{field}: ... {}.{field} ...`), or take turns with a lock (`hold`)",
                        w.name
                    )));
                }
            }
            let now = match session {
                Some(s) => {
                    let turns = stored["turns"].as_array().cloned().unwrap_or_default();
                    let from = turns.len().saturating_sub(s.window);
                    Value::Array(turns[from..].to_vec())
                }
                None => stored.clone(),
            };
            self.scopes.push(HashMap::from([(w.name.clone(), now)]));
            let value = self.proposed(w, &shown, &stored, None, None);
            self.scopes.pop();
            let value = value.map_err(Stop::Failed)?;
            let put = put(value.clone(), version);
            match self.memorized(&id, put, &shown) {
                Ok(_) => break (version + 1, value, Some(got["value"].clone())),
                Err(e) => {
                    let after = self.memorized("", get, &shown)?;
                    // Another run wrote it in between: once more, on what it
                    // left.
                    if after["version"].as_u64() == Some(version) || tries >= 100 {
                        return Err(e);
                    }
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(tries.min(20)));
                }
            }
        };
        let kind = if session.is_some() {
            "session"
        } else {
            "memory"
        };
        let mut d =
            json!({"memory": w.name, "key": key, "kind": kind, "value": value, "version": version});
        if let Some(before) = before.filter(|_| was) {
            d["was"] = before;
        }
        self.emit(a, p, "memory.written", 0, d);
        self.kept_seen
            .lock()
            .unwrap()
            .insert(slot(&key), (version, value.clone()));
        self.wrote_record(a, p, &w.name, &value, 0);
        Ok(())
    }

    /// What a `remember` of this run wrote is put back (`undo`): each field it
    /// changed as it was, where it still holds what this run gave it.
    pub(super) fn memory_back(&mut self, d: &Value, at: &str, p: &str, n: u32) -> R<()> {
        let of = |k: &str| d[k].as_str().unwrap_or("").to_string();
        let (name, key) = (of("memory"), of("key"));
        let shown = format!("`remember {name}({key})`");
        let slot = format!("{name}\u{0}{key}");
        let told = ["memory.written", "memory.forgotten"];
        let again = |rt: &Self| told.iter().find_map(|k| rt.journal.recorded(at, k, n));
        if again(self).is_none() {
            let fail = |m: &str| Stop::Failed(format!("{shown}: {m}"));
            let erased = json!({"erased": true});
            if d.get("was").is_none() {
                return Err(fail("what stood there before was not written down"));
            }
            if d["value"] == erased || d["was"] == erased {
                return Err(fail("it was erased since, and stays so"));
            }
            let mut tries = 0;
            loop {
                let get = Mop::Get {
                    memory: name.clone(),
                    key: key.clone(),
                };
                let got = self.memorized("", get, &shown)?;
                let version = got["version"].as_u64().unwrap_or(0);
                let before = self.or_blank(d["was"].clone(), &name, &key);
                if got["value"].is_null() {
                    // As it was before: by a run that died here, or by others.
                    if d["was"].is_null() {
                        let mut seen = self.kept_seen.lock().unwrap();
                        seen.insert(slot, (version, before));
                        return Ok(());
                    }
                    return Err(fail("it was forgotten since, and stays so"));
                }
                let (value, others) = as_before(&got["value"], &d["value"], &before);
                let id = format!("{}:{at}#back{n}", self.run_id);
                // Nothing was remembered of it, and nobody added to it since.
                let op = match d["was"].is_null() && value == before {
                    true => Mop::Erase {
                        memory: name.clone(),
                        key: key.clone(),
                        by: self.run_id.clone(),
                    },
                    false => Mop::Put {
                        was: false,
                        memory: name.clone(),
                        key: key.clone(),
                        value: value.clone(),
                        expect: version,
                        run: self.run_id.clone(),
                    },
                };
                let forgets = matches!(op, Mop::Erase { .. });
                match self.memorized(&id, op, &shown) {
                    Ok(r) => {
                        let (kind, mut d) = match forgets {
                            true => ("memory.forgotten", json!({"existed": true, "journals": 0})),
                            false => ("memory.written", json!({"kind": d["kind"], "value": value})),
                        };
                        d["memory"] = json!(name);
                        d["key"] = json!(key);
                        d["version"] = r["version"].clone();
                        d["back"] = json!(true);
                        if !others.is_empty() {
                            d["others"] = json!(others);
                        }
                        self.emit(at, p, kind, n, d);
                        break;
                    }
                    // Another run wrote it in between: once more.
                    Err(e) => {
                        tries += 1;
                        if tries > 100 {
                            return Err(e);
                        }
                        std::thread::sleep(std::time::Duration::from_millis(tries.min(20)));
                    }
                }
            }
        }
        let e = again(self).map(|e| e["data"].clone()).unwrap_or_default();
        let held = self.or_blank(e["value"].clone(), &name, &key);
        let version = e["version"].as_u64().unwrap_or(0);
        self.kept_seen.lock().unwrap().insert(slot, (version, held));
        let others = e["others"].as_array().into_iter().flatten();
        let others: Vec<String> = others.map(|f| format!("`{}`", expr::text(f))).collect();
        match others.is_empty() {
            true => Ok(()),
            false => Err(Stop::Failed(format!(
                "{shown}: {} was written since, and stays as it is",
                others.join(", ")
            ))),
        }
    }

    /// Writes what a task proposed, each held to the version the task read,
    /// and each on the journal: all of it, or, where another run wrote one
    /// of them meanwhile, none. What is on the journal already is not
    /// written again.
    pub(super) fn kept_apply(&mut self, a: &str, p: &str, proposals: &[Value]) -> R<()> {
        let of = |prop: &Value, name: &str| prop[name].as_str().unwrap_or("").to_string();
        let mut wrote: Vec<Option<Value>> = (0..proposals.len())
            .map(|i| self.journal.recorded(a, "memory.written", i as u32))
            .collect();
        if wrote.iter().any(Option::is_none) {
            self.stop_here()?;
            // (An engine before this one wrote them one by one: a run it
            // left between two of them goes on so.)
            let one_by_one = wrote.iter().flatten().any(|e| e["data"]["of"].is_null());
            let put = |prop: &Value| Mop::Put {
                was: false,
                memory: of(prop, "memory"),
                key: of(prop, "key"),
                value: prop["value"].clone(),
                expect: prop["expect"].as_u64().unwrap_or(0),
                run: self.run_id.clone(),
            };
            let named = |props: &[Value]| {
                let all: Vec<String> = props
                    .iter()
                    .map(|p| format!("{}({})", of(p, "memory"), of(p, "key")))
                    .collect();
                all.join(", ")
            };
            let fail = |props: &[Value], m: String| {
                Stop::Failed(format!("`remembers: {}`: {m}", named(props)))
            };
            let board = self
                .board
                .clone()
                .ok_or_else(|| fail(proposals, "this run has nowhere to keep it".into()))?;
            let versions: Vec<u64> = if one_by_one || proposals.len() == 1 {
                let mut versions = vec![];
                for (i, prop) in proposals.iter().enumerate() {
                    if let Some(e) = &wrote[i] {
                        versions.push(e["data"]["version"].as_u64().unwrap_or(0));
                        continue;
                    }
                    let id = format!("{}:{a}#remember{i}", self.run_id);
                    let op = crate::keep::Op::Memory(put(prop));
                    let res = self
                        .kept(&*board, &id, &op, self.clock())
                        .map_err(|m| fail(std::slice::from_ref(prop), m))?;
                    versions.push(res["version"].as_u64().unwrap_or(0));
                }
                versions
            } else {
                let id = format!("{}:{a}#remembers", self.run_id);
                let op = crate::keep::Op::Memory(Mop::PutAll(proposals.iter().map(put).collect()));
                let res = self
                    .kept(&*board, &id, &op, self.clock())
                    .map_err(|m| fail(proposals, m))?;
                let all = res.as_array().into_iter().flatten();
                all.map(|r| r["version"].as_u64().unwrap_or(0)).collect()
            };
            for (i, prop) in proposals.iter().enumerate() {
                if wrote[i].is_some() {
                    continue;
                }
                let mut d = json!({"memory": prop["memory"], "key": prop["key"], "kind": prop["kind"],
                    "value": prop["value"], "version": versions.get(i)});
                if proposals.len() > 1 && !one_by_one {
                    d["of"] = json!(proposals.len());
                }
                wrote[i] = Some(json!({"data": d}));
                self.emit(a, p, "memory.written", i as u32, d);
            }
        }
        for (i, prop) in proposals.iter().enumerate() {
            self.wrote_record(a, p, &of(prop, "memory"), &prop["value"], i);
        }
        let mut seen = self.kept_seen.lock().unwrap();
        for (prop, e) in proposals.iter().zip(wrote.iter().flatten()) {
            seen.insert(
                format!("{}\u{0}{}", of(prop, "memory"), of(prop, "key")),
                (
                    e["data"]["version"].as_u64().unwrap_or(0),
                    e["data"]["value"].clone(),
                ),
            );
        }
        Ok(())
    }

    /// A task that was done when the run was begun again: what it proposed
    /// to write is on its line, and is written if it was not yet.
    pub(super) fn kept_finish(&mut self, a: &str, p: &str) -> R<()> {
        let Some(ev) = self.journal.done_event(a) else {
            return Ok(());
        };
        // What it read is read already for the steps after it, as it is in a
        // run that was never begun again.
        let slot = |s: &Value, of: &Value| {
            let of = of["memory"].as_str().unwrap_or("");
            format!("{of}\u{0}{}", s["key"].as_str().unwrap_or(""))
        };
        let read: Vec<Value> = self.journal.with(|j| {
            let of_memory =
                |e: &&Value| matches!(e["kind"].as_str(), Some("memory.read" | "memory.recalled"));
            j.at(a).filter(of_memory).cloned().collect()
        });
        for e in &read {
            let d = &e["data"];
            let found = d["subjects"].as_array();
            let (into, all) = match found {
                Some(all) => (&self.kept_found, &all[..]),
                None => (&self.kept_seen, std::slice::from_ref(d)),
            };
            for s in all.iter().filter(|s| s["value"] != json!({"erased": true})) {
                let held = (s["version"].as_u64().unwrap_or(0), s["value"].clone());
                into.lock().unwrap().insert(slot(s, d), held);
            }
        }
        let proposals = ev["data"]["remembers"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        self.kept_apply(a, p, &proposals)
    }
}

/// What a session holds once these turns are said after those it holds.
pub(super) fn and_said(s: &crate::ast::SessionDecl, stored: &Value, more: Vec<Value>) -> Value {
    let mut turns = stored["turns"].as_array().cloned().unwrap_or_default();
    turns.extend(more);
    let from = crate::memory::weigh(&mut turns, s.window);
    if !s.summarized {
        return json!({"turns": turns[from..].to_vec()});
    }
    // What leaves the window waits beside it for the task that summarizes
    // it, up to a bound past which the oldest go anyway.
    let mut leaving = stored["leaving"].as_array().cloned().unwrap_or_default();
    leaving.extend_from_slice(&turns[..from]);
    let mut gone = leaving.len().saturating_sub(LEAVING_MOST);
    let kept = turns[from..].to_vec();
    // Nor past what a conversation may weigh.
    let size = |t: &Value| t.to_string().len() + 1;
    let mut weight: usize = leaving[gone..].iter().map(size).sum();
    while weight > crate::memory::TALK && gone < leaving.len() {
        weight -= size(&leaving[gone]);
        gone += 1;
    }
    json!({"turns": kept, "leaving": leaving[gone..].to_vec()})
}

/// What a question is compared with of one subject: the fields named after
/// `recall by ... of`, or its record as a model would read it.
fn compared(m: &crate::ast::MemoryDecl, value: &Value) -> String {
    if m.recall_of.is_empty() {
        return expr::text(value);
    }
    let of = (m.recall_of.iter().map(|f| &value[f])).filter(|v| !v.is_null());
    of.map(expr::text).collect::<Vec<_>>().join("\n")
}

/// It, of all that a memory holds now, as `Mop::List` answers it.
fn remembered(m: &crate::ast::MemoryDecl, all: &Value) -> Vec<String> {
    (all.as_array().into_iter().flatten())
        .filter(|s| s["erased"] != true && !s["value"].is_null())
        .map(|s| compared(m, &s["value"]))
        .collect()
}

/// A record as it is `now`, with every field that a run changed (it was
/// `before`, and the run `wrote` it) as before; and the fields that somebody
/// wrote after the run.
fn as_before(now: &Value, wrote: &Value, before: &Value) -> (Value, Vec<String>) {
    let (mut out, mut others) = (now.clone(), vec![]);
    for (field, ours) in wrote.as_object().into_iter().flatten() {
        if before[field] == *ours || now[field] == before[field] {
            continue;
        }
        match now[field] == *ours {
            true => out[field] = before[field].clone(),
            false => others.push(field.clone()),
        }
    }
    (out, others)
}

/// Texts as a policy lets them leave: masked, or refused.
type Leaves<'m> = dyn FnMut(&[String]) -> Result<Vec<String>, String> + 'm;

/// Plays `search` with the vectors that are kept, `ask` making the others of
/// the texts as `may` lets them leave. Vectors that another model made under
/// the same name are of no use beside those of this one: all are made anew.
fn shelved<T>(
    shelf: &mut Option<crate::vectors::Shelf>,
    search: &mut dyn FnMut(&mut crate::knowledge::Embed) -> Result<T, String>,
    may: &mut Leaves,
    ask: &mut crate::knowledge::Embed,
) -> Result<T, String> {
    let Some(shelf) = shelf else {
        return search(&mut |xs| ask(&may(xs)?));
    };
    let got = search(&mut |xs| shelf.through(xs, &may(xs)?, ask))?;
    if !shelf.was_of_another() {
        return Ok(got);
    }
    search(&mut |xs| shelf.through(xs, &may(xs)?, ask))
}
