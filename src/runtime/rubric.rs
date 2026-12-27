//! `ensure judge by expert rubric brand_voice`: a named set of criteria,
//! each judged on its own.
//!
//! Every criterion is a question put to the judges as `ensure judge "…"`
//! puts one (so each judge turn is journaled, priced and replayed as any
//! other, keyed by the criterion it was asked). With a list of judges and a
//! `quorum`, the quorum is read per criterion. A `must` that is not met
//! refuses the result; a `should` that is not met is judged, journaled and
//! told to the writer along with the `must`s that failed, but refuses
//! nothing by itself. The refusal names every criterion that failed, with
//! the reason each judge that said no gave.

use super::*;

impl<'a, 'h> Runtime<'a, 'h> {
    /// The verdict of a rubric. Answers whether it holds, and the reason
    /// the writer is told when it does not.
    pub(super) fn rubric_verdict(
        &mut self,
        by: &JudgeBy,
        agent: Option<&AgentDecl>,
        task: &str,
        output: &Value,
    ) -> (bool, String) {
        let name = by.rubric.clone().unwrap_or_default();
        let Some(rubric) = self.file.rubric(&name) else {
            return (false, format!("no rubric `{name}`"));
        };
        let judges: Vec<AgentDecl> = if by.agents.is_empty() {
            agent.cloned().into_iter().collect()
        } else {
            let mut all = vec![];
            for r in &by.agents {
                match self.bind_agent(r) {
                    Ok(bound) => all.push(bound.agent.clone()),
                    Err(why) => return (false, format!("judge: {why}")),
                }
            }
            all
        };
        if judges.is_empty() {
            return (false, "no judge answered".into());
        }
        let need = by
            .quorum
            .map(|q| q as usize)
            .unwrap_or(judges.len())
            .clamp(1, judges.len());
        // What the judges are shown besides the result, for each criterion.
        let (kit, shown) = match self.kit_of(Some(by)) {
            Ok(k) => k,
            Err(why) => return (false, why),
        };
        let mut checked: Vec<Value> = vec![];
        let mut told: Vec<String> = vec![];
        let (mut musts_failed, mut asked) = (0usize, 0usize);
        for (n, c) in rubric.criteria.iter().enumerate() {
            let (mut yes, mut no) = (0usize, 0usize);
            let mut votes: Vec<Value> = vec![];
            let mut reasons: Vec<String> = vec![];
            for (i, j) in judges.iter().enumerate() {
                if yes >= need || judges.len() - no < need {
                    break;
                }
                asked += 1;
                let asks = format!("{}{shown}", c.text);
                let (said, why, _) = match self.ask_judge(j, i, task, &asks, output, &kit) {
                    Ok(s) => s,
                    Err(why) => {
                        no += 1;
                        votes.push(json!({"judge": j.name, "verdict": null}));
                        reasons.push(why);
                        continue;
                    }
                };
                match said {
                    Some(true) => {
                        yes += 1;
                        votes.push(json!({"judge": j.name, "verdict": true}));
                    }
                    Some(false) => {
                        no += 1;
                        votes.push(json!({"judge": j.name, "verdict": false, "why": why}));
                        if !why.is_empty() {
                            reasons.push(if judges.len() > 1 {
                                format!("{}: {why}", j.name)
                            } else {
                                why
                            });
                        }
                    }
                    None => {
                        no += 1;
                        votes.push(json!({"judge": j.name, "verdict": null}));
                        reasons.push(if judges.len() > 1 {
                            format!("{} gave no answer", j.name)
                        } else {
                            "no judge answered".into()
                        });
                    }
                }
            }
            let held = yes >= need;
            if !held {
                if c.must {
                    musts_failed += 1;
                }
                let because = if reasons.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", reasons.join("; "))
                };
                told.push(format!(
                    "{} \"{}\"{because}",
                    if c.must { "fails" } else { "should" },
                    c.text
                ));
            }
            checked.push(json!({
                "n": n + 1, "criterion": c.text, "must": c.must, "passed": held,
                "yes": yes, "no": no, "votes": votes,
            }));
        }
        let ok = musts_failed == 0;
        self.last_vote = Some(json!({
            "rubric": name, "quorum": need, "judges": judges.len(),
            "passed": ok, "asked": asked, "criteria": checked,
            "failed": checked.iter().filter(|c| c["passed"] == false).map(|c| c["criterion"].clone()).collect::<Vec<_>>(),
        }));
        if ok {
            (true, String::new())
        } else {
            (false, format!("rubric {name} not met: {}", told.join("; ")))
        }
    }
}
