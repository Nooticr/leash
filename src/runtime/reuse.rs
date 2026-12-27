//! `reuse: 30d` in a task: before the agent is asked, a result an earlier
//! run had from the same task, agent and values is looked for; once a result
//! is accepted, it is kept (`crate::reuse` for what is on the board).

use super::*;

impl<'a, 'h> Runtime<'a, 'h> {
    /// What the result of this task depends on, as one key: the task as it
    /// is written, its agent, all it is told and all its checks read. None
    /// where it cannot be said (a value that is not there, a task handed
    /// whole to another program): then nothing is reused, nor kept.
    fn reuse_key(&mut self, t: &'a Task, agent: &AgentDecl) -> Option<String> {
        if agent.provider == "remote" {
            return None;
        }
        let mut told = HashMap::new();
        self.tell_attempt(&mut told, 1);
        self.scopes.push(told);
        let goal = self.text_of(&t.goal, "the goal");
        self.scopes.pop();
        let goal = goal.ok()?;
        let mut system: Vec<String> = agent.system.iter().cloned().collect();
        for told in &self.system {
            system.push(told.clone().ok()?);
        }
        if let Some(parts) = &t.system {
            system.push(self.text_of(parts, "the `system`").ok()?);
        }
        let mut names: Vec<String> = t.reads.clone();
        names.extend(t.kept.reads.iter().map(|r| r.name.clone()));
        let mut bound = vec![];
        expr::parts_read(&t.goal, &mut bound, &mut names);
        if let Some(parts) = &t.system {
            expr::parts_read(parts, &mut bound, &mut names);
        }
        for round in &self.round_reads {
            names.extend(round.iter().cloned());
        }
        let mut bound = vec![t.out_name.clone()];
        let said = t.history.iter().chain(&t.conversation);
        for (e, _) in t.fixes.iter().chain(&t.example).chain(said) {
            expr::reads(e, &mut bound, &mut names);
        }
        for w in t.kept.reads.iter().filter_map(|r| r.when.as_ref()) {
            expr::reads(w, &mut bound, &mut names);
        }
        for s in t.tools_when.iter().chain(&t.without) {
            if let Some((e, _)) = &s.when {
                expr::reads(e, &mut bound, &mut names);
            }
        }
        for (_, e) in t.fixed.iter().flat_map(|x| &x.args) {
            expr::reads(e, &mut bound, &mut names);
        }
        let mut judges = vec![];
        for en in &t.ensures {
            match en {
                Ensure::Expr(e, ..) | Ensure::Should(e, ..) => {
                    expr::reads(e, &mut bound, &mut names)
                }
                Ensure::Judge(parts, _, by, _) => {
                    expr::parts_read(parts, &mut bound, &mut names);
                    let Some(by) = by else { continue };
                    if let Some((e, _)) = &by.with {
                        expr::reads(e, &mut bound, &mut names);
                    }
                    for r in &by.agents {
                        names.push(r.name.clone());
                        judges.extend(self.file.agent(&r.name).map(crate::reuse::print_of));
                    }
                    if let Some(r) = by.rubric.as_ref().and_then(|r| self.file.rubric(r)) {
                        for c in &r.criteria {
                            judges.push(json!([c.text, c.must]));
                        }
                    }
                }
            }
        }
        names.sort();
        names.dedup();
        let scope = self.snapshot();
        let read: Vec<Value> = names
            .iter()
            .filter_map(|n| Some(json!([n, canonical(scope.get(n)?)])))
            .collect();
        // A file it is shown is told by its path: what is in it counts too.
        let shown = self
            .file
            .files_read
            .get(&format!("{}@{}", t.name, t.line))
            .is_some_and(|f| !f.is_empty());
        if shown {
            return None;
        }
        let tools: Vec<Value> = offered_tools(t, agent)
            .iter()
            .filter(|n| self.offered_now(t, n).unwrap_or(false))
            .map(|short| {
                let full = self.file.full_tool(short).unwrap_or_else(|| short.clone());
                // What was read on one person's account is not another's.
                if let Some(whose) = self.account_here(&full) {
                    return json!([full, "on the account of", whose]);
                }
                match self.file.contract(&full) {
                    Some(c) => {
                        json!([
                            full,
                            expr::described(c),
                            expr::contract_schema(c, self.file)
                        ])
                    }
                    None => json!([full]),
                }
            })
            .collect();
        let skills: Vec<Value> = agent
            .skills
            .iter()
            .filter_map(|n| self.file.skill(n))
            .map(|s| json!([s.title, s.description, s.body]))
            .collect();
        let checks: Vec<String> = t.ensures.iter().map(|e| e.src()).collect();
        let all = json!([
            t.def,
            crate::reuse::print_of(agent),
            system,
            goal,
            read,
            self.know_text(&agent.name),
            self.lessons_text(t),
            self.rounds
                .iter()
                .map(|r| r.to(&t.out_name))
                .collect::<Vec<_>>(),
            tools,
            skills,
            checks,
            judges,
            self.result_schema(t, false),
        ]);
        use sha2::{Digest, Sha256};
        let h = Sha256::digest(all.to_string());
        Some(h.iter().take(16).map(|b| format!("{b:02x}")).collect())
    }

    /// Before the first attempt of a task that says `reuse:`: the result an
    /// earlier one had, if it is young enough and passes the checks the
    /// engine computes, as they stand now. The judges are not asked again:
    /// they accepted this very result, for the same task and values.
    pub(super) fn reuse_found(
        &mut self,
        t: &'a Task,
        agent: &AgentDecl,
        given: &Value,
        a: &str,
        p: &str,
        attempt: u32,
    ) -> Option<(Value, String)> {
        self.reuse = None;
        if !self.kept_results {
            return None;
        }
        let ms = expr::duration_ms(t.reuse.as_deref()?)?.max(0) as u64;
        let board = self.board.clone()?;
        let key = self.reuse_key(t, agent)?;
        self.reuse = Some((a.to_string(), key.clone()));
        // A board that cannot be read is no reason not to do the work.
        let held = crate::reuse::find(&*board, &t.name, &key, ms, self.clock()).ok()??;
        let value = held["value"].clone();
        let was = std::mem::replace(&mut self.picking.asked, Asked::Again);
        let fits = self.validate(t, Some(agent), &value, a, p, attempt).is_ok();
        self.picking.asked = was;
        if !fits {
            return None;
        }
        let run = held["run"].as_str().unwrap_or("").to_string();
        let mut said = json!({"run": run, "at": held["at"], "key": key, "agent": held["by"], "turns": held["turns"]});
        if let Some(given) = self.given_kept(t, given) {
            said["given"] = given;
        }
        self.emit(a, p, "task.reused", attempt, said);
        // It is kept from when it was made, not from when it was used.
        self.reuse = None;
        Some((
            value,
            held["by"].as_str().unwrap_or(&agent.name).to_string(),
        ))
    }

    /// What the agent of a task was given, to keep where the program asks who
    /// did it: `work(sort).by`.
    pub(super) fn given_kept(&self, t: &Task, given: &Value) -> Option<Value> {
        let any = given.as_object().is_some_and(|g| !g.is_empty());
        (any && self.file.asked.contains(&t.name)).then(|| given.clone())
    }

    /// The result of the task at this address was accepted: kept, under the
    /// key its first attempt was looked for.
    pub(super) fn reuse_keep(&mut self, t: &Task, a: &str, v: &Value, by: &str, turns: i64) {
        let Some((at, key)) = self.reuse.take() else {
            return;
        };
        let ms = t.reuse.as_deref().and_then(expr::duration_ms).unwrap_or(0);
        if at != a || ms <= 0 {
            return;
        }
        let Some(board) = self.board.clone() else {
            return;
        };
        let (run, now) = (self.run_id.clone(), self.clock());
        // Kept or not, the run has its result.
        let most = t.reuse_most.unwrap_or(crate::reuse::MOST);
        let (of, kept) = ((run.as_str(), by, turns), (ms as u64, most));
        let _ = crate::reuse::keep(&*board, &t.name, &key, v, of, kept, now);
    }
}
