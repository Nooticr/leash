//! `budget { cost: 0.50 USD }`: the most a workflow may spend on models.
//!
//! What a turn costs is known once it is over, at its agent's `price`. So a
//! budget in money is looked at before each turn, a judge's included: a turn
//! begun is not cut, and the next is not taken. It counts what the workflow
//! does and what the workflows it runs do; one that it `spawn`s has a run,
//! and a budget, of its own.
//!
//! Money that is not counted cannot be limited. Every agent the workflow may
//! ask needs a price, in the currency of the budget: this is looked at here,
//! before a run, by the names the program gives, and again before each turn,
//! for an agent that a run was handed.

use crate::ast::{Cost, File, Most, Step, Workflow};
use std::collections::HashSet;

/// The millionths an amount of money is counted in here.
pub fn micros(m: &crate::money::Money) -> Option<i64> {
    let places = crate::money::decimals(&m.currency)?;
    m.minor
        .checked_mul(10_i64.checked_pow(6_u32.checked_sub(places)?)?)
}

/// An amount in millionths, as a person writes one: `0.50`, `0.005`.
pub fn written(micros: i64) -> String {
    let whole = crate::costs::amount(micros);
    let cents = whole.len() - 4;
    let rest = whole[cents..].trim_end_matches('0');
    format!("{}{rest}", &whole[..cents])
}

/// The workflows that these steps may play, or begin: by name. `spawned`:
/// those begun as runs of their own too.
pub fn reached(f: &File, steps: &[Step], spawned: bool) -> Vec<String> {
    struct In<'f> {
        f: &'f File,
        sums: crate::condense::Sums<'f>,
        spawned: bool,
        met: Vec<String>,
    }
    fn walk(w: &mut In, steps: &[Step]) {
        for s in steps {
            match s {
                Step::Workflow(x) => walk(w, &x.body.steps),
                Step::Run(r) if w.spawned || !(r.background || r.again) => named(w, &r.target),
                Step::Task(t) => {
                    let offered = t.tools.iter().filter_map(|n| w.f.offered_workflow(n));
                    let sums = w.sums.of(t).iter().copied();
                    let all: Vec<String> = offered.chain(sums).map(|x| x.name.clone()).collect();
                    all.iter().for_each(|n| named(w, n));
                }
                _ => {}
            }
            for b in s.blocks() {
                walk(w, b);
            }
        }
    }
    fn named(w: &mut In, name: &str) {
        if !w.met.iter().any(|n| n == name) {
            w.met.push(name.to_string());
            let f = w.f;
            if let Some(x) = f.workflow(name) {
                walk(w, &x.body.steps);
            }
        }
    }
    let mut all = In {
        f,
        sums: crate::condense::Sums::new(f),
        spawned,
        met: vec![],
    };
    walk(&mut all, steps);
    all.met
}

/// The agents a workflow may ask, by the names said in it, in what it runs,
/// and in one another (whom one hands over to, who judges it). `around`: the
/// agents of the workflow it stands in, which are its own where it names none.
fn asked(f: &File, wf: &Workflow, around: &[String]) -> Vec<String> {
    let mut said = format!("{wf:?}");
    if wf.body.agents.is_empty() {
        said.push_str(&format!("{around:?}"));
    }
    for name in reached(f, &wf.body.steps, false) {
        if let Some(w) = f.workflow(&name) {
            said.push_str(&format!("{w:?}"));
        }
    }
    let mut left: Vec<_> = f.agents.iter().collect();
    let mut out = vec![];
    loop {
        let (now, later): (Vec<_>, Vec<_>) = left
            .into_iter()
            .partition(|a| said.contains(&format!("{:?}", a.name)));
        if now.is_empty() {
            return out;
        }
        for a in now {
            said.push_str(&format!("{a:?}"));
            for t in f.trials.iter().filter(|t| t.agent == a.name) {
                said.push_str(&format!("{t:?}"));
            }
            out.push(a.name.clone());
        }
        left = later;
    }
}

/// Every budget in money of a program: whether what it limits is counted.
pub fn check(f: &File) -> Vec<String> {
    let mut errs = vec![];
    for w in &f.workflows {
        of_one(f, w, &[], &mut errs);
    }
    errs
}

fn of_one(f: &File, w: &Workflow, around: &[String], errs: &mut Vec<String>) {
    if let Some(cost) = w.body.budget.as_ref().and_then(|b| b.cost.as_ref()) {
        if let Some(why) = not_counted(f, w, cost, around) {
            errs.push(format!(
                "line {}: the budget of `{}`: {why}",
                cost.line, w.name
            ));
        }
    }
    let own: Vec<String> = match w.body.agents.is_empty() {
        true => around.to_vec(),
        false => w.body.agents.iter().map(|a| a.name.clone()).collect(),
    };
    fn nested(f: &File, steps: &[Step], own: &[String], errs: &mut Vec<String>) {
        for s in steps {
            match s {
                Step::Workflow(x) => of_one(f, x, own, errs),
                _ => s.blocks().iter().for_each(|b| nested(f, b, own, errs)),
            }
        }
    }
    nested(f, &w.body.steps, &own, errs);
}

fn not_counted(f: &File, w: &Workflow, cost: &Cost, around: &[String]) -> Option<String> {
    let names: HashSet<String> = asked(f, w, around).into_iter().collect();
    let agents: Vec<_> = f
        .agents
        .iter()
        .filter(|a| names.contains(&a.name))
        .collect();
    if let Some(a) = agents.iter().find(|a| a.price.is_none()) {
        return Some(format!(
            "agent `{}` has no `price`: what it spends would escape `cost: {}`",
            a.name, cost.src
        ));
    }
    let paid = |c: &str| {
        agents.iter().find_map(|a| {
            let price = a.price.as_ref().filter(|p| p.2 != c)?;
            Some((a.name.as_str(), price.2.as_str()))
        })
    };
    match &cost.most {
        Most::Fixed { currency, .. } => paid(currency).map(|(name, theirs)| {
            format!(
                "agent `{name}` is paid in {theirs}, and `cost: {}` counts {currency}",
                cost.src
            )
        }),
        // Which currency it is in is known in the run; that they are paid in
        // one is known here.
        Most::Of(_) => {
            let first = agents.first()?;
            let one = first.price.as_ref()?.2.as_str();
            paid(one).map(|(name, theirs)| {
                format!(
                    "agent `{}` is paid in {one} and `{name}` in {theirs}: a budget counts one currency",
                    first.name
                )
            })
        }
    }
}
