//! `essay = stages at most 12 { draft(notes: Text = "") { ... go to
//! review(text: text) }  review(text: Text) { ... } }`: steps under names, of
//! which one is played at a time, and each says which comes next.
//!
//! Each that begins is on the journal (`stage.begun`, with its name and how
//! many were begun by then), and its steps stand at an address of their own:
//! a stage that is played three times leaves three answers. A run played
//! again from its journal goes the same way, for what decides it is read back.

use super::*;
use crate::ast::{Stage, Stages};

impl<'a, 'h> Runtime<'a, 'h> {
    #[inline(never)]
    pub(super) fn stages(&mut self, g: &'a Stages, addr: &str, path: &str, idx: &str) -> R<Flow> {
        let at = format!("{addr}{idx}");
        let most = self.stages_at_most(g)?;
        let mut args = HashMap::new();
        for (name, e) in &g.args {
            args.insert(name.clone(), self.ev(e)?);
        }
        let mut k = g.first();
        let mut said = match &g.from {
            Some(name) => format!("stages from {name}"),
            None => "stages".to_string(),
        };
        let mut after: Option<&str> = None;
        let mut round = 0;
        loop {
            let stage = &g.list[k];
            let mut scope = self.stage_given(stage, args, &said)?;
            let key = key_of(&[&g.seq.to_string(), &round.to_string()]);
            if self.journal.recorded(&at, "stage.begun", key).is_none() {
                self.stop_here()?;
                if round >= most {
                    if let (None, Some(stop)) =
                        (&g.most, self.went_enough(&g.called(), most, "stages"))
                    {
                        return Err(stop);
                    }
                    return Err(Stop::Failed(self.too_many_stages(g, most, stage, after)));
                }
                let mut d =
                    json!({"seq": g.seq, "def": g.def, "round": round + 1, "stage": stage.name});
                if let Some(was) = after {
                    d["after"] = json!(was);
                }
                self.emit(&at, path, "stage.begun", key, d);
            }
            scope.insert("round".to_string(), json!(round + 1));
            self.scopes.push(scope);
            let around = self.item_at.replace(self.scopes.len() - 1);
            self.scopes.push(HashMap::new());
            self.yields.push(vec![]);
            let body = self.steps(&stage.steps, addr, path, &format!("{idx}[{round}][{k}]"));
            self.scopes.pop();
            self.scopes.pop();
            self.item_at = around;
            let gave = self.yields.pop().unwrap_or_default();
            round += 1;
            let why = match body? {
                Flow::Go(next) => {
                    let (to, given) = *next;
                    k = g.at(&to).ok_or_else(|| {
                        Stop::Failed(format!("`go to {to}`: there is no such stage"))
                    })?;
                    args = given;
                    said = format!("go to {to}");
                    after = Some(&stage.name);
                    continue;
                }
                flow @ (Flow::Return(_) | Flow::Again(_)) => {
                    self.stages_over(g, &at, path, "return", round, stage);
                    return Ok(flow);
                }
                _ => "end",
            };
            self.stages_over(g, &at, path, why, round, stage);
            if let Some(b) = &g.bind {
                self.bind(b, gave.into_iter().last().unwrap_or(Value::Null));
            }
            return Ok(Flow::Next);
        }
    }

    /// How many are begun in all: what is said here, or else what the policy
    /// says of any loop.
    fn stages_at_most(&mut self, g: &'a Stages) -> R<usize> {
        if let Some((most, src)) = &g.most {
            let n = self.ev(most)?;
            return match n.as_i64() {
                Some(n) if n >= 1 => Ok(n as usize),
                _ => Err(Stop::Failed(format!(
                    "`stages at most {src}` is {n}: a whole number from 1 is expected"
                ))),
            };
        }
        Ok(self.most_rounds(g.list.iter().any(|s| spends(&s.steps))))
    }

    fn too_many_stages(&self, g: &Stages, most: usize, to: &Stage, after: Option<&str>) -> String {
        let was = after.unwrap_or("");
        let how = match &g.most {
            Some((_, src)) => format!("`at most {src}`"),
            None => "the most one step takes here (`stages at most N` says another number for these, `limit rounds N` in the policy for all)".to_string(),
        };
        format!(
            "`{}` went through {most}, {how}, and `{was}` goes on to `{}`",
            g.called(),
            to.name
        )
    }

    /// What a stage reads under the names of its inputs, held to their types.
    fn stage_given(
        &mut self,
        stage: &'a Stage,
        mut args: HashMap<String, Value>,
        said: &str,
    ) -> R<HashMap<String, Value>> {
        let mut scope = HashMap::new();
        for p in &stage.params {
            let mut v = match (args.remove(&p.name), &p.default) {
                (Some(v), _) => v,
                (None, Some(e)) => self.ev(e)?,
                (None, None) => Value::Null,
            };
            crate::expr::fit(&mut v, &p.ty, self.file)
                .map_err(|m| Stop::Failed(format!("`{said}`, `{}`: {m}", p.name)))?;
            scope.insert(p.name.clone(), v);
        }
        Ok(scope)
    }

    fn stages_over(
        &mut self,
        g: &Stages,
        at: &str,
        path: &str,
        why: &str,
        round: usize,
        last: &Stage,
    ) {
        let d = json!({"seq": g.seq, "def": g.def, "why": why, "round": round, "stage": last.name});
        self.emit(at, path, "stages.over", g.seq as u32, d);
    }
}
