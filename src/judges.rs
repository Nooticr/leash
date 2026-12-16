//! `leash judges`: how far each judge can be trusted, from what the owner
//! decided of the same results.
//!
//! Read only, and no model call. A judge's verdict on a result is compared
//! with what a person said of that result afterwards in the same run: an
//! `ask owner` that approved it, rejected it, or wrote something else in its
//! place, or the owner writing a result after the task gave up on a refused
//! one (`on fail { ask owner { provide } }`). For each judge, and for each
//! criterion it was asked (a rubric's lines are told apart), it counts:
//!
//! * agreed: the judge said yes and the owner approved, or the judge said no
//!   and the owner did not take the result;
//! * false yes: the judge said yes, and the owner rejected or changed it;
//! * false no: the judge said no, and the owner took that very result.
//!
//! A judge whose false-yes rate (of the yeses the owner ruled on) is above
//! the threshold, with at least `min` such rulings, is flagged.
//!
//! The link between a verdict and a decision is by the result's text: the
//! output of a task that ended before the question, which the question's
//! `show` is, or holds. A result the owner was never shown is not counted.

use crate::learn::{facts, read_runs, Decision, Facts, Scan};
use crate::Program;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct Options {
    pub scan: Scan,
    /// Percent of a judge's yeses the owner rejected, above which it is flagged.
    pub max_false_yes: f64,
    /// Fewer yeses ruled on than this: no flag.
    pub min: usize,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            scan: Scan::default(),
            max_false_yes: 10.0,
            min: 5,
        }
    }
}

#[derive(Debug, Default, Clone)]
struct Tally {
    yes: usize,
    no: usize,
    false_yes: usize,
    false_no: usize,
}

impl Tally {
    fn ruled(&self) -> usize {
        self.yes + self.no
    }
    fn agreed(&self) -> usize {
        self.ruled() - self.false_yes - self.false_no
    }
    fn json(&self, o: &Options) -> Value {
        let pct = |n: usize, of: usize| {
            if of == 0 {
                0.0
            } else {
                ((1000.0 * n as f64 / of as f64).round()) / 10.0
            }
        };
        let fy = pct(self.false_yes, self.yes);
        json!({
            "ruled": self.ruled(), "agreed": self.agreed(),
            "agreement_rate": pct(self.agreed(), self.ruled()),
            "yes": self.yes, "false_yes": self.false_yes, "false_yes_rate": fy,
            "no": self.no, "false_no": self.false_no, "false_no_rate": pct(self.false_no, self.no),
            "flagged": self.yes >= o.min && fy > o.max_false_yes,
        })
    }
}

pub fn report(program: &Program, o: &Options) -> Value {
    let (runs, skipped) = read_runs(program, &o.scan);
    let mut all = Facts::default();
    for r in &runs {
        facts(r, &mut all);
    }
    let mut judges: BTreeMap<String, Tally> = BTreeMap::new();
    let mut criteria: BTreeMap<(String, String), Tally> = BTreeMap::new();
    for ruling in &all.rulings {
        for v in &ruling.votes {
            let owner_yes = ruling.decision == Decision::Approved;
            for t in [
                judges.entry(v.judge.clone()).or_default(),
                criteria
                    .entry((v.judge.clone(), v.criterion.clone()))
                    .or_default(),
            ] {
                if v.verdict {
                    t.yes += 1;
                    if !owner_yes {
                        t.false_yes += 1;
                    }
                } else {
                    t.no += 1;
                    if owner_yes {
                        t.false_no += 1;
                    }
                }
            }
        }
    }
    let judge_rows: Vec<Value> = judges
        .iter()
        .map(|(j, t)| {
            let mut r = t.json(o);
            r["judge"] = json!(j);
            r["criteria"] = json!(criteria
                .iter()
                .filter(|((cj, _), _)| cj == j)
                .map(|((_, c), t)| {
                    let mut r = t.json(o);
                    r["criterion"] = json!(c);
                    r
                })
                .collect::<Vec<_>>());
            r
        })
        .collect();
    let flagged: Vec<&str> = judge_rows
        .iter()
        .filter(|r| r["flagged"] == true)
        .filter_map(|r| r["judge"].as_str())
        .collect();
    json!({
        "program": program.plan,
        "runs": runs.len(),
        "skipped_runs": skipped,
        "rulings": all.rulings.len(),
        "max_false_yes": o.max_false_yes,
        "min": o.min,
        "judges": judge_rows,
        "flagged": flagged,
    })
}

pub fn text(r: &Value) -> String {
    let mut s = String::new();
    let judges = r["judges"].as_array().cloned().unwrap_or_default();
    if judges.is_empty() {
        s.push_str(&format!(
            "{} run(s) read: no judged result was ruled on by the owner (an `ask owner` that shows it, or an owner that writes it)\n",
            r["runs"]
        ));
    }
    let row = |name: &str, t: &Value| -> String {
        format!(
            "  {:<44} {:>4}  {:>6.1}%  false yes {:>2}/{:<3} {:>5.1}%  false no {:>2}/{:<3} {:>5.1}%{}\n",
            name,
            t["ruled"],
            t["agreement_rate"].as_f64().unwrap_or(0.0),
            t["false_yes"],
            t["yes"],
            t["false_yes_rate"].as_f64().unwrap_or(0.0),
            t["false_no"],
            t["no"],
            t["false_no_rate"].as_f64().unwrap_or(0.0),
            if t["flagged"] == true { "  <- FLAGGED" } else { "" }
        )
    };
    if !judges.is_empty() {
        s.push_str(&format!(
            "  {:<44} {:>4}  {:>7}  {:<22} {}\n",
            "judge / criterion", "n", "agree", "said yes, owner no", "said no, owner yes"
        ));
    }
    for j in &judges {
        s.push_str(&row(j["judge"].as_str().unwrap_or(""), j));
        let cs = j["criteria"].as_array().cloned().unwrap_or_default();
        // One criterion alone is the judge's whole question: said once.
        if cs.len() > 1 {
            for c in &cs {
                s.push_str(&row(
                    &format!(
                        "  {}",
                        crate::steps::cut(c["criterion"].as_str().unwrap_or(""), 40)
                    ),
                    c,
                ));
            }
        }
    }
    let flagged = r["flagged"].as_array().cloned().unwrap_or_default();
    if !flagged.is_empty() {
        let names: Vec<&str> = flagged.iter().filter_map(|v| v.as_str()).collect();
        s.push_str(&format!(
            "\nflagged: {} (false-yes rate above {}% over at least {} yeses ruled on): its yes cannot stand in for the owner's\n",
            names.join(", "),
            r["max_false_yes"],
            r["min"]
        ));
    }
    if r["skipped_runs"].as_u64().unwrap_or(0) > 0 {
        s.push_str(&format!(
            "{} run(s) of other versions were left out (--all-versions yes)\n",
            r["skipped_runs"]
        ));
    }
    s
}
