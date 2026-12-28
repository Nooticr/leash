//! `call tool(...) -> out: T`: the engine calls a tool itself.
//!
//! With `{ on fail ... }` of its own, a call whose tool fails is made again
//! as that says. Each try writes its events under its number, and
//! `call.failed` when it fell, which holds: a run played again for another
//! reason does not send again what was refused. The tries share one key, so a service that
//! knows the key does the thing once, and a limit counts one call. When its
//! tries are spent, who it names is told, and the step ends the workflow, or
//! gives `none` where it says `skip`.
//!
//! What is made again is a tool that failed, or whose answer is not of the
//! type written. A call the policy blocks, one a person refused: these would
//! end the same way the next time, and end the workflow.

use super::*;

impl<'a, 'h> Runtime<'a, 'h> {
    pub(super) fn call_step(
        &mut self,
        c: &'a CallStep,
        addr: &str,
        path: &str,
        idx: &str,
    ) -> R<()> {
        let a = format!("{addr}.{}{idx}", c.num);
        let p = format!("{path}/{}{idx}", c.shown());
        // Called once: a run played again reads the answer back.
        if let Some(ev) = self.journal.recorded(&a, "call.done", 0) {
            self.bind(&c.out_name, ev["data"]["output"].clone());
            return Ok(());
        }
        // One that says nothing of its failures plays the plain policy: the
        // first ends it.
        let policy = c.on_fail.as_deref().unwrap_or(&[]);
        // How many times it fell under each part of its policy: a kind that
        // has a section of its own is counted apart.
        let mut fell: HashMap<String, u32> = HashMap::new();
        let levels = [Level {
            acts: policy,
            agent_owned: false,
        }];
        for n in 0.. {
            let f = match self.journal.recorded(&a, "call.failed", n) {
                // It fell before this process began: what follows is read
                // back, or played from here.
                Some(ev) => ev["data"].clone(),
                None => {
                    let once = self.call_once(c, &a, &p, n);
                    // Let go of because another way of its race came in: it
                    // did not fail, it was stopped.
                    // (In a test, one that does something is let finish first,
                    // and whatever is around it winds up then.)
                    let out = matches!(once, Err(Stop::Waiting))
                        && self.still_out(|at| at == format!("{a}#call{n}"));
                    if out {
                        return Err(Stop::Waiting);
                    }
                    if !matches!(once, Ok(Ok(_))) && self.halted().is_some() && self.halt.lost() {
                        return Err(Stop::Cancelled);
                    }
                    let mut d = match once {
                        Ok(Ok(v)) => {
                            self.bind(&c.out_name, v);
                            return Ok(());
                        }
                        Ok(Err(f)) => {
                            let mut d = f.data();
                            d["reason"] = json!(f.reason);
                            if f.kind == FailKind::Output && self.file.is_once(&f.tool) {
                                d["once"] = json!(true);
                            }
                            d
                        }
                        // Nothing would mend it: written down all the same.
                        // A run woken for another reason must not find that
                        // what was refused then is let through now.
                        Err(Stop::Failed(why)) => {
                            let mut d = json!({"reason": why, "ends": true});
                            if let Some(code) = failure::code_given(&why) {
                                d["code"] = json!(code);
                            }
                            d
                        }
                        Err(stop) => return Err(stop),
                    };
                    d["attempt"] = json!(n + 1);
                    self.emit(&a, &p, "call.failed", n, d.clone());
                    d
                }
            };
            // It fell in the run this one goes on from, and is tried again.
            if f["again"] == true {
                continue;
            }
            if f["ends"] == true {
                let why = f["reason"].as_str().unwrap_or("").to_string();
                return Err(Stop::Failed(why));
            }
            // What its `on fail` reads of where it is.
            let mut f = f;
            f["step"] = json!(Some(&c.out_name).filter(|n| !n.is_empty()));
            f["path"] = json!(p);
            f["at"] = json!(self.file.place(c.line));
            let kind = f["kind"].as_str().and_then(FailKind::parse);
            let kind = kind.unwrap_or(FailKind::Other);
            let (sect, of) = match self.in_charge(&levels, &f)? {
                Some(c) => (c.acts, c.counted()),
                None => (failure::plain(policy), "plain".to_string()),
            };
            let plain = of == "plain";
            let nth = fell.entry(of).or_default();
            *nth += 1;
            let nth = *nth;
            let mut r = self.retries(sect, &f)?;
            // What does its thing once has done it: asked again, it would
            // give the same answer.
            if kind == FailKind::Output && f["once"] == true {
                r.count = 0;
            }
            // Its service is left alone for longer than a plain retry waits.
            let rests = f["reason"].as_str().is_some_and(crate::rest::said);
            if rests && plain {
                r.count = 0;
            }
            // No other try of it would be let through.
            if f["reason"].as_str().is_some_and(|w| w.starts_with(NO_WAY)) {
                r.count = 0;
            }
            let waits = r.waits_ms(&f, nth, &format!("{}/{a}", self.run_id));
            if self.too_late(&a, n + 1, r.limit, waits, true) {
                r.count = 0;
            }
            // Past its retries, a section that says nothing more leaves the
            // end to the plain policy.
            let sect = match nth > r.count && failure::hands_on(sect) {
                true => failure::plain(policy),
                false => sect,
            };
            if nth <= r.count {
                self.tried_enough(&format!("call {}", c.tool), nth)?;
                if waits > 0 {
                    self.hold(&a, &p, kind, n + 1, nth, waits)?;
                }
                continue;
            }
            let why = f["reason"].as_str().unwrap_or("").to_string();
            let mut told = HashMap::new();
            for (name, v) in failure_values(&f, &why) {
                if !self.scopes.iter().any(|s| s.contains_key(name)) {
                    told.insert(name.to_string(), v);
                }
            }
            self.fail_words(sect, Some(&told), &a, &p);
            if failure::skips(sect) {
                let d = json!({"output": Value::Null, "def": c.def, "skipped": why});
                self.emit(&a, &p, "call.done", 0, d);
                self.bind(&c.out_name, Value::Null);
                return Ok(());
            }
            return Err(Stop::Failed(format!("`call {}`: {why}", c.tool)));
        }
        Ok(())
    }

    /// Whether what a call that was sent has done can still be known: it is on
    /// record, or the tool says it again.
    fn is_to_be_had(&self, a: &str, n: u32, tool: &str) -> bool {
        let full = self.file.full_tool(tool);
        match self.journal.recorded(a, "tool.returned", n) {
            Some(said) => said["data"]["doubt"] != true,
            None => self.file.is_once(full.as_deref().unwrap_or(tool)),
        }
    }

    /// One try of a call: what the tool answered, or how it failed. `Err` is
    /// what no other try would mend.
    fn call_once(
        &mut self,
        c: &'a CallStep,
        a: &str,
        p: &str,
        n: u32,
    ) -> R<Result<Value, Failure>> {
        // In a test, a call whose answer was on its way when the run was told
        // to stop: it had gone out, and is let finish like any other. Its
        // answer is there now, and the run stops at the step after.
        let at = format!("{a}#call{n}");
        let sent = self.journal.recorded(a, "tool.called", n).is_some();
        let out = self.no_sleep && self.journal.recorded(&at, "wait.started", 0).is_some() && !sent;
        // One that lost its race is let finish in its own time where it does
        // something, and is given up where it only reads.
        let lost = out && self.halt.lost();
        match self.stop_here() {
            Err(Stop::Cancelled) if lost => {}
            Err(Stop::Cancelled) if out => {
                self.emit(&at, p, "wait.done", 0, json!({"why": "answer"}));
            }
            // It had been sent, and the process died before the step was done
            // with its answer: that is taken as it would have been, so that
            // the `undo` after it is written down. One that does its thing
            // once says what it did when it is asked again.
            Err(Stop::Cancelled) if sent && self.is_to_be_had(a, n, &c.tool) => {}
            Err(Stop::Cancelled) => {
                self.cut_off(a, p);
                return Err(Stop::Cancelled);
            }
            stop => stop?,
        }
        if let (Err(why), false) = (self.time_left(), out) {
            self.emit(a, p, "budget.exceeded", n, json!({"reason": why}));
            self.note_deciders(a, p, "Budget spent: the workflow stops here");
            let why = format!("`call {}` was not made: {why}", c.tool);
            return Err(Stop::Failed(failure::coded(failure::LIMIT_REACHED, why)));
        }
        let full = self
            .file
            .full_tool(&c.tool)
            .unwrap_or_else(|| c.tool.clone());
        // It answered, and the process ended before this step was done with it:
        // its answer is on record, and it is not asked again.
        if let Some(ev) = self.journal.recorded(a, "tool.returned", n) {
            if let Some(said) = answer_on_record(&as_it_was(&ev)["data"]) {
                if !(said.is_ok() && self.file.is_once(&full)) {
                    if let Err(m) = &said {
                        let since = ev["seq"].as_u64();
                        let broken = self.journal.with(|j| {
                            let after = |e: &&Value| e["seq"].as_u64() > since;
                            let mut all = j.of_kind("tool.broken").rev().take_while(after);
                            all.any(|e| e["data"]["tool"] == full.as_str())
                        });
                        let f = Failure::of_tool(&full, m, &self.fails_of(&full));
                        if f.kind == FailKind::Unavailable && !broken {
                            self.tool_gone(a, p, &full, &f);
                        }
                    }
                    return self.what_it_gave(c, &full, (a, p), said);
                }
            }
        }
        let mut args = serde_json::Map::new();
        // What it is given may differ from one try to the next: another
        // address, a longer time.
        let mut told = HashMap::new();
        self.tell_attempt(&mut told, n + 1);
        self.scopes.push(told);
        let given = c
            .args
            .iter()
            .map(|(name, x)| Ok((name.clone(), self.ev(x)?)));
        let given: R<Vec<_>> = given.collect();
        self.scopes.pop();
        args.extend(given?);
        if let Some(contract) = self.file.contract(&full) {
            expr::with_defaults(&mut args, contract, self.file);
        }
        let args = Value::Object(args);
        // Held to the tool's contract like an agent's call: a
        // value worked out at run time may not be what the tool
        // takes (a text that is not one of a type's choices).
        if let Some(contract) = self.file.contract(&full) {
            if let Err(why) = expr::conform_args(&args, contract, self.file) {
                let code = match failure::code_given(&why) {
                    Some(own) => own,
                    None => failure::NOT_ALLOWED,
                };
                let why = format!("`call {}` was not made: {why}", c.tool);
                return Err(Stop::Failed(failure::coded(code, why)));
            }
        }
        // In a test, an answer that takes a while is there once so much time
        // has gone by.
        let limit = self.limits_of(c.within.as_ref(), c.quiet.as_ref())?;
        let ms = self.host.tool_takes(&full, &args);
        let due = crate::quiet::Due::of(limit);
        let once = self.file.once_of(&full).flatten();
        let once = once.and_then(|by| {
            let value = crate::once::value_by(&args, by)?;
            Some(json!({ by: value }))
        });
        // Sent by an earlier try of the steps it is part of.
        let before = self.before(a, &full, &args);
        let own = match &before {
            Some(tries::Before::Unsure(key)) if !key.is_empty() => key.clone(),
            _ => call_key(self.asks_as(a), a, &full, &args, 0),
        };
        let its = match once {
            Some(of) => call_key(&self.run_id, "once", &full, &of, 0),
            None => own.clone(),
        };
        let out = self.on_its_way(None, &full, &args, &its);
        if lost && out.as_ref().is_none_or(|c| c["acts"] != true) {
            self.emit(&at, p, "wait.done", 0, json!({"why": "answer"}));
            if out.is_some() {
                self.host.tool_was_late(&full, &args);
                let called = c.on_record(json!({"tool": full, "args": args, "key": its}));
                self.emit(a, p, "tool.called", n, called);
                let said = json!({"tool": full, "ok": false, "result": crate::quiet::LOST});
                self.emit(a, p, "tool.returned", n, said);
            }
            return Err(Stop::Cancelled);
        }
        match self.answer_after(&at, p, ms, None, out) {
            Ok(()) => {}
            Err(Fault::Kinded(f, _)) => {
                self.host.tool_was_late(&full, &args);
                let f = Failure::of_tool(&full, &f.reason, &[]);
                // On record as a call that was made and not answered in time.
                self.emit(
                    a,
                    p,
                    "tool.called",
                    n,
                    c.on_record(json!({"tool": full, "args": args, "key": its})),
                );
                self.emit(
                    a,
                    p,
                    "tool.returned",
                    n,
                    json!({"tool": full, "ok": false, "result": f.reason, "ms": ms, "kind": f.kind.name()}),
                );
                self.service_answered(a, &full, &its, Some(&f.reason));
                return Ok(Err(f));
            }
            Err(_) => return Err(Stop::Waiting),
        }
        drop(due);
        // Done once: by an input, whichever run did it; without
        // one, sent and answered before this process died.
        // What it answered is the step's, and nothing is sent.
        let once_by: Option<String> = self.file.once_of(&full).flatten().map(String::from);
        let mut once_key: Option<(String, String, String)> = None;
        let mut found: Option<String> = None;
        if let Some(by) = &once_by {
            match self.once_ahead(a, p, n, &c.tool, &full, by, &args) {
                once::Ahead::Send { key, by, value } => once_key = Some((key, by, value)),
                once::Ahead::Done {
                    answer, fit: true, ..
                } => found = Some(answer),
                once::Ahead::Done { told, .. } | once::Ahead::Refused(told) => {
                    return Err(Stop::Failed(format!("`call {}`: {told}", c.tool)));
                }
            }
        } else if self.file.is_once(&full) {
            let again = format!("{full} {}", canonical(&args));
            if let Some((_, before, answer)) = self.done_before(a, &full, &again, n + 1) {
                self.emit(
                    a,
                    p,
                    "once.found",
                    n,
                    json!({"tool": full, "args": args, "key": before, "attempt": n,
                        "answer": expr::short(&Value::from(answer.clone()), 400)}),
                );
                found = Some(answer);
            } else if let Some(tries::Before::Done { key, answer }) = &before {
                self.emit(
                    a,
                    p,
                    "once.found",
                    n,
                    json!({"tool": full, "args": args, "key": key, "attempt": n,
                        "answer": expr::short(answer, 400)}),
                );
                let d = json!({"output": answer, "def": c.def, "once": true});
                self.emit(a, p, "call.done", 0, d);
                return Ok(Ok(answer.clone()));
            }
        }
        if let Some(answer) = found {
            let answer = serde_json::from_str::<Value>(answer.trim())
                .unwrap_or_else(|_| Value::from(answer));
            let value = match self.answer_as(&full, &answer, &c.out_type) {
                Ok(v) => v,
                Err(m) => {
                    let of = expr::a_type(&c.out_type);
                    let m = format!("what it answered when it was done is not {of}: {m}");
                    return Ok(Err(misshapen(&full, m)));
                }
            };
            self.emit(
                a,
                p,
                "call.done",
                0,
                json!({"output": value, "def": c.def, "once": true}),
            );
            return Ok(Ok(value));
        }
        // Under the same gates, limits and approvals as a call
        // an agent makes: the policy speaks of tools, not of
        // who calls them.
        let moment = match &once_key {
            Some((k, _, _)) if !k.is_empty() => k.clone(),
            _ => own,
        };
        self.stamp(a, p, &moment, &full, None);
        if let Some(src) = self.gate(&full, None) {
            self.emit(
                a,
                p,
                "gate.blocked",
                n,
                json!({"tool": full, "require": src, "args": args}),
            );
            return Err(Stop::Failed(not_let(format!(
                "`{full}` blocked by gate: {src}"
            ))));
        }
        // Not connected a moment ago: not asked again yet.
        // (One whose service is left alone, no try of it calls.)
        let out = self.tool_out(&full);
        let rests = out.as_deref().is_some_and(crate::rest::said);
        if let Some(said) = out.filter(|_| n == 0 || rests) {
            self.emit(a, p, "tool.denied", n, not_asked(&full, &said));
            let why = match rests {
                true => said.clone(),
                false => format!("not connected ({said}); it is not called again for now"),
            };
            let mut f = Failure::of_tool(&full, &said, &[]);
            f.kind = FailKind::Unavailable;
            f.reason = why;
            return Ok(Err(f));
        }
        if let Some(why) = self.not_to_send(&full, &args, None) {
            self.emit(a, p, "tool.denied", n, json!({"tool": full, "why": why}));
            return Err(Stop::Failed(not_let(format!("`call {}`: {why}", c.tool))));
        }
        // Where the call goes, and what it is given: the policy's
        // word, before anyone is asked to approve it.
        let fence = crate::data_policy::Fence::new(self.file, None, self.host.live());
        let _pin = match fence.call(self.file, None, &full, &args) {
            Ok(pin) => pin,
            Err(r) => {
                self.emit(
                    a,
                    p,
                    "tool.denied",
                    n,
                    json!({"tool": full, "reason": r.reason, "why": r.why, "kinds": r.kinds}),
                );
                // An address that came with the call: the step may be done
                // without it (`skip`), and is not tried again.
                if r.reason == "egress" && crate::web::by_address(self.file, &full) {
                    return Ok(Err(no_way(&full, &r.why)));
                }
                return Err(Stop::Failed(not_let(format!(
                    "`call {}` blocked by {}: {}",
                    c.tool,
                    r.by(),
                    r.why
                ))));
            }
        };
        let key = moment.clone();
        if let Some(why) = self.limits_say(a, p, &key, &full, &args, None)? {
            self.emit(
                a,
                p,
                "gate.blocked",
                n,
                json!({"tool": full, "require": why, "args": args, "key": key}),
            );
            return Err(Stop::Failed(not_let(format!("`{full}` blocked: {why}"))));
        }
        let needs = crate::policy_scope::needs(self.file, None, &full);
        let asked: Option<String> = needs
            .first()
            .filter(|n| n.people == 1 && !n.not_starter)
            .map(|n| n.roles[0].clone());
        if !needs.is_empty() || !crate::autonomy::rules_for(self.file, &full).is_empty() {
            self.expire_approvals(a);
        }
        for need in &needs {
            let context = json!({"step": c.shown()});
            match self.need_yes(a, p, &key, &full, &args, &context, "", need) {
                Ok(None) => {}
                // Checked at compile time: a `call` step needs
                // its answer, so its approval is not skipped.
                Ok(Some(why)) => {
                    return Err(Stop::Failed(late(format!(
                        "`call {}`: nobody answered in time ({why})",
                        c.tool
                    ))))
                }
                Err(Held::Shut(m)) => return Err(Stop::Failed(not_let(m))),
                // The program's own step is answered by no agent: a no is
                // its failure, which its `on fail` may speak of.
                Err(Held::Refused(m)) | Err(Held::Told(m, _)) => {
                    return Err(Stop::Failed(refused_step(&c.tool, &m)))
                }
                Err(Held::Stop(stop)) => return Err(stop),
            }
        }
        let context = json!({"step": c.shown()});
        match self.rule_check(
            a,
            p,
            &key,
            &full,
            &args,
            context,
            asked.as_deref(),
            None,
            c.line,
        ) {
            Ok(None) => {}
            // Checked at compile time, as for `approve`.
            Ok(Some(why)) => {
                return Err(Stop::Failed(late(format!(
                    "`call {}`: nobody answered in time ({why})",
                    c.tool
                ))))
            }
            Err(Held::Shut(m)) => return Err(Stop::Failed(not_let(m))),
            Err(Held::Refused(m)) | Err(Held::Told(m, _)) => {
                return Err(Stop::Failed(refused_step(&c.tool, &m)))
            }
            Err(Held::Stop(stop)) => return Err(stop),
        }
        if let Some((k, by, value)) = &once_key {
            match self.once_take(a, p, n, &c.tool, &full, by, value, k, &args) {
                once::Ahead::Send { .. } => {}
                once::Ahead::Done {
                    answer, fit: true, ..
                } => {
                    let answer = serde_json::from_str::<Value>(answer.trim())
                        .unwrap_or_else(|_| Value::from(answer));
                    let value = match self.answer_as(&full, &answer, &c.out_type) {
                        Ok(v) => v,
                        Err(m) => return Ok(Err(misshapen(&full, m))),
                    };
                    self.emit(
                        a,
                        p,
                        "call.done",
                        0,
                        json!({"output": value, "def": c.def, "once": true}),
                    );
                    return Ok(Ok(value));
                }
                once::Ahead::Done { told, .. } | once::Ahead::Refused(told) => {
                    return Err(Stop::Failed(format!("`call {}`: {told}", c.tool)));
                }
            }
        }
        self.emit(
            a,
            p,
            "tool.called",
            n,
            c.on_record(json!({"tool": full, "args": args, "key": key})),
        );
        let began = Instant::now();
        let whole = crate::amount::Whole::when(true);
        // `-> r: ProcessReply`: however it ends is its answer.
        let all = crate::reply::Wanted::when(crate::reply::is(&c.out_type));
        // From here: what a person took to say yes is not of it.
        let due = crate::quiet::Due::of(limit);
        let own = if self.host.answers_for(&full) {
            None
        } else {
            crate::builtin::call_reading_in(
                &full,
                &args,
                &Value::Null,
                self.file.root.as_deref(),
                self.host.writes_files(),
                crate::egress::sandbox_for(self.file, None).as_ref(),
            )
        };
        let result = match own {
            Some(own) => own,
            None => self.tool_from(a, None, &full, &args, &key),
        };
        drop(due);
        drop((whole, all));
        // What the tool's own declaration says of its failures,
        // and the kind the failure is of.
        let rules: Vec<failure::FailRule> = self
            .file
            .contract(&full)
            .map(|k| k.fails.clone())
            .unwrap_or_default();
        let result = match result {
            Err(m) if !full.starts_with("leash.") => match failure::taken_as_done(&m, &rules) {
                Some(v) => Ok(v),
                None => Err(m),
            },
            other => other,
        };
        let ms = began.elapsed().as_millis() as i64;
        self.charge(0, ms);
        let (ok, shown) = match &result {
            Ok(v) => (true, expr::short(v, 400)),
            Err(m) => (false, m.clone()),
        };
        let mut returned = json!({"tool": full, "ok": ok, "result": shown, "ms": ms});
        // The whole answer, for a host that shows what the run did (a tool's
        // card is drawn from its data, which `result` cuts to a line).
        if let Ok(v) = &result {
            let whole = whole_answer(v);
            // Whether it can be read back from there, and as what.
            if whole.chars().count() < WHOLE_CHARS {
                returned["form"] = json!(if v.is_string() { "text" } else { "value" });
            }
            returned["whole"] = json!(whole);
        }
        // What a tool that does its thing once answered is kept
        // whole: a run cut before its step was done reads it back.
        if let (Ok(v), true) = (&result, self.file.is_once(&full)) {
            let text = match v {
                Value::String(t) => t.clone(),
                other => other.to_string(),
            };
            returned["answer"] = json!(text.chars().take(20_000).collect::<String>());
        }
        on_the_network(&mut returned, &full);
        if let Some((_, by, value)) = &once_key {
            let said = match &result {
                Ok(v) => {
                    let text = match v {
                        Value::String(t) => t.clone(),
                        other => other.to_string(),
                    };
                    let fit = self.answer_as(&full, v, &c.out_type).is_ok();
                    self.once_settle(&full, value, Ok((&text, fit)))
                }
                Err(m) => self.once_settle(&full, value, Err(m)),
            };
            returned["once"] = json!({"input": by, "value": value, "version": said});
        }
        let mut gone = None;
        if let (Err(m), false) = (&result, full.starts_with("leash.")) {
            let f = Failure::of_tool(&full, m, &rules);
            returned["kind"] = f.kind.name().into();
            if let Some(st) = f.status {
                returned["status"] = st.into();
            }
            gone = Some(f).filter(|f| f.kind == FailKind::Unavailable);
        }
        self.emit(a, p, "tool.returned", n, returned);
        // After its answer: a process that ends in between has it on record,
        // and does not take the call for one that it could not make.
        if let Some(f) = gone {
            self.tool_gone(a, p, &full, &f);
        }
        self.what_it_gave(c, &full, (a, p), result)
    }

    /// How the tool says that it failed (`fails:` of its contract).
    fn fails_of(&self, full: &str) -> Vec<failure::FailRule> {
        let of = self.file.contract(full);
        of.map(|k| k.fails.clone()).unwrap_or_default()
    }

    /// The step's value, from what its tool said; or how it failed.
    fn what_it_gave(
        &mut self,
        c: &'a CallStep,
        full: &str,
        (a, p): (&str, &str),
        result: Result<Value, String>,
    ) -> R<Result<Value, Failure>> {
        let rules = self.fails_of(full);
        let answer = match result {
            Ok(v) => v,
            // An address that only its lookup showed to be a private one: no
            // other try would be let through either.
            Err(m) if crate::web::refused(&m).is_some() => {
                let why = crate::web::refused(&m).unwrap_or_default();
                return Ok(Err(no_way(full, why)));
            }
            Err(m) => return Ok(Err(Failure::of_tool(full, &m, &rules))),
        };
        // A tool answers in text. Held to another type, the
        // text is read as the value it spells.
        let value = match self.answer_as(full, &answer, &c.out_type) {
            Ok(v) => v,
            Err(m) => {
                let of = expr::a_type(&c.out_type);
                let m = format!("what it answered is not {of}: {m}");
                return Ok(Err(misshapen(full, m)));
            }
        };
        self.emit(a, p, "call.done", 0, json!({"output": value, "def": c.def}));
        Ok(Ok(value))
    }
}

/// What a tool said, from the line that says so, where all of it is there.
fn answer_on_record(d: &Value) -> Option<Result<Value, String>> {
    if d["unrecorded"] == true {
        return None;
    }
    if d["ok"] == false {
        return Some(Err(d["result"].as_str()?.to_string()));
    }
    let whole = d["whole"].as_str()?;
    match d["form"].as_str()? {
        "text" => Some(Ok(Value::from(whole))),
        _ => serde_json::from_str(whole).ok().map(Ok),
    }
}

/// A tool that answered, and not what the program can read.
fn misshapen(full: &str, why: String) -> Failure {
    let mut f = Failure::of_tool(full, &why, &[]);
    (f.kind, f.status, f.wait_ms) = (FailKind::Output, None, None);
    f
}

/// An address that came with the call, and that the engine will not speak to.
fn no_way(full: &str, why: &str) -> Failure {
    let mut f = Failure::of_tool(full, &format!("{NO_WAY}{why}"), &[]);
    (f.kind, f.status, f.wait_ms) = (FailKind::Validation, None, None);
    f
}

pub(super) const NO_WAY: &str = "blocked by egress: ";

/// What a `call` step says when it was not let through: that nobody answered,
/// or that a person refused it, and why.
fn refused_step(tool: &str, m: &str) -> String {
    if m.starts_with("nobody answered") {
        return late(format!("`call {tool}`: nobody answered in time"));
    }
    let why = m.split_once(": ").map(|(_, w)| w);
    let why = super::scope::said(why);
    failure::coded(
        failure::REJECTED,
        format!("`call {tool}`: a person refused it{why}"),
    )
}

/// A call that the program's own policy does not let out.
fn not_let(why: String) -> String {
    failure::coded(failure::NOT_ALLOWED, why)
}

fn late(why: String) -> String {
    failure::coded(failure::TIMED_OUT, why)
}
