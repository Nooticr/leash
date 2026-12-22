//! `leash costs`: what runs spent, across every run in a runs folder.
//!
//! Read only. The journals are read as plain lines, as `leash steps` and
//! `leash scores` read them: the chain and the signatures are fields it does
//! not look at, and no model is called. What a run spent is counted from its
//! own events, the way `leash status` counts it for one run: model turns
//! (`agent.turn`: tokens read, written, read back from the cache, and the
//! money where the agent has a `price`) and tool calls (`tool.called`, a call
//! asked again counting once).
//!
//! Money is kept per currency and never added across currencies. A turn of an
//! agent with no price has tokens and no money: it is counted in
//! `unpriced_turns` and shown as "no price" when nothing in the group is
//! priced.

use crate::Program;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// What the spending is grouped by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    Workflow,
    Step,
    Agent,
    Model,
    Version,
    Tenant,
    Day,
}

impl By {
    pub fn parse(word: &str) -> Result<By, String> {
        Ok(match word {
            "workflow" => By::Workflow,
            "step" => By::Step,
            "agent" => By::Agent,
            "model" => By::Model,
            "version" => By::Version,
            "tenant" => By::Tenant,
            "day" => By::Day,
            other => {
                return Err(format!(
                    "--by is `workflow`, `step`, `agent`, `model`, `version`, `tenant` or `day`, not `{other}`"
                ))
            }
        })
    }

    pub fn word(self) -> &'static str {
        match self {
            By::Workflow => "workflow",
            By::Step => "step",
            By::Agent => "agent",
            By::Model => "model",
            By::Version => "version",
            By::Tenant => "tenant",
            By::Day => "day",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    pub runs: PathBuf,
    pub by: By,
    /// Only runs that began at or after this time (milliseconds since 1970).
    pub since_ms: Option<u64>,
    /// Only runs that began before this time.
    pub until_ms: Option<u64>,
}

const DAY_MS: u64 = 86_400_000;

/// A moment given as a date (`2026-03-01`, UTC) or as a duration ago (`7d`).
/// For `until`, a date means the end of that day.
pub fn moment(text: &str, end_of_day: bool, now_ms: u64) -> Result<u64, String> {
    if let Ok(d) = chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d") {
        let start = d
            .and_hms_opt(0, 0, 0)
            .map(|t| t.and_utc().timestamp_millis())
            .filter(|t| *t >= 0)
            .ok_or(format!("`{text}` is not a date this reads"))? as u64;
        return Ok(if end_of_day { start + DAY_MS } else { start });
    }
    match crate::expr::duration_ms(text).filter(|m| *m >= 0) {
        Some(ms) => Ok(now_ms.saturating_sub(ms as u64)),
        None => Err(format!(
            "`{text}` is a date like `2026-03-01` (UTC) or a duration ago like `7d`"
        )),
    }
}

/// What a group has spent.
#[derive(Debug, Default, Clone)]
struct Spend {
    runs: BTreeSet<String>,
    turns: u64,
    input: u64,
    output: u64,
    cache_read: u64,
    tool_calls: u64,
    unpriced_turns: u64,
    money: BTreeMap<String, i64>,
    /// Each run's money, per currency: what the mean and p90 are of.
    per_run: HashMap<String, BTreeMap<String, i64>>,
    /// Whether the version of this group is the program's own.
    current: bool,
}

impl Spend {
    fn tokens(&self) -> u64 {
        self.input + self.output
    }
    fn add_money(&mut self, run: &str, d: &Value) {
        match (
            d["money"]["currency"].as_str(),
            d["money"]["micros"].as_i64(),
        ) {
            (Some(c), Some(m)) => {
                *self.money.entry(c.to_string()).or_default() += m;
                *self
                    .per_run
                    .entry(run.to_string())
                    .or_default()
                    .entry(c.to_string())
                    .or_default() += m;
            }
            _ => self.unpriced_turns += 1,
        }
    }
    fn turn(&mut self, run: &str, d: &Value) {
        self.runs.insert(run.to_string());
        self.turns += 1;
        self.input += ["input_tokens", "cache_write"]
            .iter()
            .map(|k| d[*k].as_u64().unwrap_or(0))
            .sum::<u64>();
        self.output += d["output_tokens"].as_u64().unwrap_or(0);
        self.cache_read += d["cache_read"].as_u64().unwrap_or(0);
        self.add_money(run, d);
    }
    fn call(&mut self, run: &str) {
        self.runs.insert(run.to_string());
        self.tool_calls += 1;
    }
}

/// What one step of the program is, by its address with the items of loops
/// taken out (`1.3[2].1` is `1.3.1`).
fn strip(addr: &str) -> String {
    let mut out = String::with_capacity(addr.len());
    let mut depth = 0;
    for c in addr.chars() {
        match c {
            '[' => depth += 1,
            ']' => depth = (depth - 1).max(0),
            c if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// The steps of the program as it is now: address -> (name, kind, line).
fn plan_steps(program: &Program) -> HashMap<(String, String), (String, &'static str, usize)> {
    use crate::ast::{Step, Workflow};
    type Map = HashMap<(String, String), (String, &'static str, usize)>;
    fn workflow(
        p: &crate::ast::File,
        w: &Workflow,
        addr: &str,
        root: &str,
        out: &mut Map,
        depth: usize,
    ) {
        out.insert(
            (root.to_string(), addr.to_string()),
            (w.name.clone(), "workflow", w.line),
        );
        if depth < 12 {
            steps(p, &w.body.steps, addr, root, out, depth + 1);
        }
    }
    fn steps(
        p: &crate::ast::File,
        list: &[Step],
        addr: &str,
        root: &str,
        out: &mut Map,
        depth: usize,
    ) {
        for s in list {
            let at = |num: usize| format!("{addr}.{num}");
            match s {
                Step::Task(t) => {
                    out.insert((root.into(), at(t.num)), (t.name.clone(), "task", t.line));
                }
                Step::Workflow(w) => workflow(p, w, &at(w.num), root, out, depth),
                Step::Run(r) if r.background => {
                    out.insert(
                        (root.into(), at(r.num)),
                        (r.target.clone(), "workflow", r.line),
                    );
                }
                Step::Run(r) => {
                    if let Some(t) = p.workflow(&r.target) {
                        workflow(p, t, &at(r.num), root, out, depth);
                    }
                }
                Step::Ask(a) => {
                    out.insert(
                        (root.into(), at(a.num)),
                        (format!("ask {}", a.role), "ask", a.line),
                    );
                }
                Step::Call(c) => {
                    out.insert(
                        (root.into(), at(c.num)),
                        (format!("call {}", c.tool), "call", c.line),
                    );
                }
                Step::Wait(w) => {
                    out.insert((root.into(), at(w.num)), ("wait".into(), "wait", w.line));
                }
                Step::WaitSignal(w) => {
                    out.insert((root.into(), at(w.num)), ("wait".into(), "wait", w.line));
                }
                Step::Parallel(list, _) | Step::Seq(list) => steps(p, list, addr, root, out, depth),
                Step::Hold(_) => {
                    for b in s.blocks() {
                        steps(p, b, addr, root, out, depth);
                    }
                }
                Step::If(i) => {
                    steps(p, &i.then, addr, root, out, depth);
                    steps(p, &i.els, addr, root, out, depth);
                }
                Step::For(l) => steps(p, &l.steps, addr, root, out, depth),
                Step::Repeat(r) => steps(p, &r.steps, addr, root, out, depth),
                _ => {}
            }
        }
    }
    let mut out = HashMap::new();
    for w in &program.file.workflows {
        workflow(&program.file, w, "1", &w.name, &mut out, 0);
    }
    out
}

/// Every journal that counts: the runs folder's own and, when it is a runs
/// folder and not one tenant's, those of its tenants.
fn journals(runs: &Path) -> Vec<(PathBuf, String)> {
    let mut out = vec![];
    if crate::tenant::of_dir(runs) == crate::tenant::DEFAULT {
        for id in crate::tenant::ids(runs) {
            let dir = crate::tenant::dir_of(runs, &id).unwrap_or_else(|_| runs.to_path_buf());
            out.extend(
                crate::steps::files(&dir)
                    .into_iter()
                    .map(|f| (f, id.clone())),
            );
        }
    } else {
        let id = crate::tenant::of_dir(runs);
        out.extend(
            crate::steps::files(runs)
                .into_iter()
                .map(|f| (f, id.clone())),
        );
    }
    out
}

fn day_of(ms: u64) -> String {
    chrono::DateTime::from_timestamp_millis(ms as i64)
        .map(|t| t.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

fn nearest_rank(sorted: &[i64], p: f64) -> i64 {
    if sorted.is_empty() {
        return 0;
    }
    let rank = ((p / 100.0) * sorted.len() as f64).ceil().max(1.0) as usize;
    sorted[rank.min(sorted.len()) - 1]
}

fn amount(micros: i64) -> String {
    let sign = if micros < 0 { "-" } else { "" };
    let m = micros.unsigned_abs();
    format!("{sign}{}.{:06}", m / 1_000_000, m % 1_000_000)
}

fn money_json(m: &BTreeMap<String, i64>) -> Value {
    Value::Object(
        m.iter()
            .map(|(c, v)| (c.clone(), json!(amount(*v))))
            .collect::<Map<_, _>>(),
    )
}

/// The report: a group per value of `by`, most money first.
pub fn report(program: &Program, o: &Options) -> Value {
    let plan_steps = if o.by == By::Step {
        plan_steps(program)
    } else {
        HashMap::new()
    };
    let mut groups: BTreeMap<String, Spend> = BTreeMap::new();
    let mut all = Spend::default();
    let mut skipped = 0u64;
    for (file, folder_tenant) in journals(&o.runs) {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let events: Vec<Value> = text
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter(|e| e.is_object() && e["kind"].is_string())
            .collect();
        let Some(first) = events.first().filter(|e| e["kind"] == "run.started") else {
            continue;
        };
        let began = first["ts"].as_u64().unwrap_or(0);
        if o.since_ms.is_some_and(|s| began < s) || o.until_ms.is_some_and(|u| began >= u) {
            skipped += 1;
            continue;
        }
        let id = format!("{}/{}", folder_tenant, crate::scoring::run_id(first));
        let workflow = first["data"]["workflow"].as_str().unwrap_or("").to_string();
        let plan = crate::steps::plan_of(&events);
        let on_current = plan == program.plan;
        let tenant = first["data"]["tenant"]
            .as_str()
            .map(String::from)
            .unwrap_or(folder_tenant);
        // The agent and model of a task at an address, as its attempts say.
        let mut at: HashMap<&str, (String, String)> = HashMap::new();
        let mut models: HashMap<String, String> = HashMap::new();
        for e in &events {
            let d = &e["data"];
            let kind = e["kind"].as_str().unwrap_or("");
            let addr = e["addr"].as_str().unwrap_or("");
            match kind {
                "task.started" => {
                    let agent = d["agent"].as_str().unwrap_or("").to_string();
                    let model = d["model"].as_str().unwrap_or("").to_string();
                    if !agent.is_empty() && !model.is_empty() {
                        models.insert(agent.clone(), model.clone());
                    }
                    at.insert(addr, (agent, model));
                    continue;
                }
                "agent.turn" | "tool.called" => {}
                _ => continue,
            }
            if kind == "tool.called" && d["again"] == true {
                continue;
            }
            let (task_agent, task_model) = at.get(addr).cloned().unwrap_or_default();
            let agent = d["agent"].as_str().map(String::from).unwrap_or(task_agent);
            let model = d["model"]
                .as_str()
                .map(String::from)
                .or_else(|| models.get(&agent).cloned())
                .unwrap_or(task_model);
            let key = match o.by {
                By::Workflow => workflow.clone(),
                By::Agent => name_or(&agent, "(no agent)"),
                By::Model => name_or(&model, "(unknown model)"),
                By::Version => plan.clone(),
                By::Tenant => tenant.clone(),
                By::Day => day_of(began),
                By::Step => {
                    let a = strip(addr);
                    match plan_steps
                        .get(&(workflow.clone(), a.clone()))
                        .filter(|_| on_current)
                    {
                        Some((name, k, line)) => {
                            format!("{workflow}/{name} [{k}] {}", program_place(program, *line))
                        }
                        None => format!("{workflow} @ {a}"),
                    }
                }
            };
            let g = groups.entry(key).or_default();
            if o.by == By::Version {
                g.current = on_current;
            }
            if kind == "agent.turn" {
                g.turn(&id, d);
                all.turn(&id, d);
            } else {
                g.call(&id);
                all.call(&id);
            }
        }
        // A run that spent nothing is still a run of its workflow, its
        // version, its tenant, its day.
        let key = match o.by {
            By::Workflow => Some(workflow.clone()),
            By::Version => Some(plan.clone()),
            By::Tenant => Some(tenant.clone()),
            By::Day => Some(day_of(began)),
            _ => None,
        };
        if let Some(k) = key {
            let g = groups.entry(k).or_default();
            if o.by == By::Version {
                g.current = on_current;
            }
            g.runs.insert(id.clone());
        }
        all.runs.insert(id);
    }
    let mut rows: Vec<(String, Spend)> = groups.into_iter().collect();
    // The currencies there are, in a fixed order: a group's money is read in
    // that order to sort by it, never added across.
    let currencies: BTreeSet<&String> = rows.iter().flat_map(|(_, s)| s.money.keys()).collect();
    let order: Vec<String> = currencies.into_iter().cloned().collect();
    rows.sort_by(|a, b| {
        let m = |s: &Spend| {
            order
                .iter()
                .map(|c| s.money.get(c).copied().unwrap_or(0))
                .collect::<Vec<_>>()
        };
        m(&b.1)
            .cmp(&m(&a.1))
            .then(b.1.tokens().cmp(&a.1.tokens()))
            .then(a.0.cmp(&b.0))
    });
    let with_mean = o.by == By::Workflow;
    let groups: Vec<Value> = rows
        .iter()
        .map(|(k, s)| {
            let mut g = spend_json(s);
            g["group"] = json!(k);
            if o.by == By::Version {
                g["current"] = json!(s.current);
            }
            if with_mean {
                let mut mean = BTreeMap::new();
                let mut p90 = BTreeMap::new();
                for c in s.money.keys() {
                    let mut costs: Vec<i64> = s
                        .per_run
                        .values()
                        .filter_map(|m| m.get(c).copied())
                        .collect();
                    costs.sort();
                    mean.insert(
                        c.clone(),
                        costs.iter().sum::<i64>() / costs.len().max(1) as i64,
                    );
                    p90.insert(c.clone(), nearest_rank(&costs, 90.0));
                }
                g["mean_cost_per_run"] = money_json(&mean);
                g["p90_cost_per_run"] = money_json(&p90);
            }
            g
        })
        .collect();
    json!({
        "program": program.plan,
        "runs_dir": o.runs.to_string_lossy(),
        "by": o.by.word(),
        "since_ms": o.since_ms,
        "until_ms": o.until_ms,
        "runs_outside_dates": skipped,
        "groups": groups,
        "totals": spend_json(&all),
    })
}

fn name_or(s: &str, none: &str) -> String {
    if s.is_empty() {
        none.to_string()
    } else {
        s.to_string()
    }
}

/// `file:line` of a line as the program numbers it.
fn program_place(program: &Program, line: usize) -> String {
    let file = program
        .files
        .get(line / crate::FILE_SPAN)
        .or(program.files.first())
        .map(String::as_str)
        .unwrap_or("");
    format!("{file}:{}", line % crate::FILE_SPAN)
}

fn spend_json(s: &Spend) -> Value {
    json!({
        "runs": s.runs.len(),
        "model_turns": s.turns,
        "input_tokens": s.input,
        "output_tokens": s.output,
        "cache_read_tokens": s.cache_read,
        "tool_calls": s.tool_calls,
        "money": money_json(&s.money),
        "priced": !s.money.is_empty(),
        "unpriced_turns": s.unpriced_turns,
    })
}

fn money_of(v: &Value) -> String {
    let m = v.as_object().cloned().unwrap_or_default();
    m.iter()
        .map(|(c, a)| format!("{} {c}", a.as_str().unwrap_or("0")))
        .collect::<Vec<_>>()
        .join(", ")
}

fn money_cell(g: &Value) -> String {
    let m = money_of(&g["money"]);
    let un = g["unpriced_turns"].as_u64().unwrap_or(0);
    if m.is_empty() {
        if g["model_turns"].as_u64().unwrap_or(0) == 0 {
            "-".into()
        } else {
            "no price".into()
        }
    } else if un > 0 {
        format!("{m} (+{un} turns with no price)")
    } else {
        m
    }
}

/// The report as text: a line per group, then the totals.
pub fn text(r: &Value) -> String {
    let by = r["by"].as_str().unwrap_or("");
    let groups = r["groups"].as_array().cloned().unwrap_or_default();
    let mut out = String::new();
    if groups.is_empty() {
        out.push_str(&format!(
            "no run to count in {}{}\n",
            r["runs_dir"].as_str().unwrap_or(""),
            if r["runs_outside_dates"].as_u64().unwrap_or(0) > 0 {
                " within these dates"
            } else {
                ""
            }
        ));
    }
    let mut rows: Vec<Vec<String>> = vec![];
    let mut head: Vec<String> = [
        by,
        "runs",
        "turns",
        "input",
        "output",
        "cache read",
        "tools",
        "money",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let with_mean = by == "workflow";
    if with_mean {
        head.push("mean/run".into());
        head.push("p90/run".into());
    }
    if !groups.is_empty() {
        rows.push(head);
    }
    let cells = |g: &Value, name: String| -> Vec<String> {
        let mut c = vec![
            name,
            g["runs"].to_string(),
            g["model_turns"].to_string(),
            g["input_tokens"].to_string(),
            g["output_tokens"].to_string(),
            g["cache_read_tokens"].to_string(),
            g["tool_calls"].to_string(),
            money_cell(g),
        ];
        if with_mean {
            for k in ["mean_cost_per_run", "p90_cost_per_run"] {
                let m = money_of(&g[k]);
                c.push(if m.is_empty() { "-".into() } else { m });
            }
        }
        c
    };
    for g in &groups {
        let mut name = g["group"].as_str().unwrap_or("").to_string();
        if by == "version" {
            name = name.chars().take(12).collect();
            if g["current"] == true {
                name.push_str(" (current)");
            }
        }
        rows.push(cells(g, name));
    }
    if !groups.is_empty() {
        rows.push(cells(&r["totals"], "total".into()));
    }
    let n = rows.first().map(|r| r.len()).unwrap_or(0);
    let widths: Vec<usize> = (0..n)
        .map(|i| rows.iter().map(|r| r[i].chars().count()).max().unwrap_or(0))
        .collect();
    let last = rows.len().saturating_sub(1);
    for (ri, row) in rows.iter().enumerate() {
        if ri == last && ri > 1 {
            out.push_str(&format!(
                "{}\n",
                "-".repeat(widths.iter().sum::<usize>() + 2 * n.saturating_sub(1))
            ));
        }
        let line: Vec<String> = row
            .iter()
            .enumerate()
            .map(|(i, c)| {
                // The name and the money are left, the counts right.
                if i == 0 || i == 7 || i > 7 {
                    format!("{c:<w$}", w = widths[i])
                } else {
                    format!("{c:>w$}", w = widths[i])
                }
            })
            .collect();
        out.push_str(line.join("  ").trim_end());
        out.push('\n');
    }
    if groups.is_empty() {
        let t = &r["totals"];
        out.push_str(&format!(
            "total: {} run(s), {} model turn(s)\n",
            t["runs"], t["model_turns"]
        ));
    }
    out
}

fn csv_cell(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// The report as CSV: a row per group and currency (a group with no money
/// has one row with no currency), then the totals as `(total)`.
pub fn csv(r: &Value) -> String {
    let with_mean = r["by"] == "workflow";
    let mut head = vec![
        r["by"].as_str().unwrap_or("group"),
        "runs",
        "model_turns",
        "input_tokens",
        "output_tokens",
        "cache_read_tokens",
        "tool_calls",
        "currency",
        "money",
        "unpriced_turns",
    ];
    if with_mean {
        head.extend(["mean_cost_per_run", "p90_cost_per_run"]);
    }
    let mut out = head.join(",");
    out.push('\n');
    let mut all: Vec<(String, &Value)> = r["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|g| (g["group"].as_str().unwrap_or("").to_string(), g))
        .collect();
    all.push(("(total)".into(), &r["totals"]));
    for (name, g) in all {
        let currencies: Vec<String> = g["money"]
            .as_object()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        let list: Vec<Option<String>> = if currencies.is_empty() {
            vec![None]
        } else {
            currencies.into_iter().map(Some).collect()
        };
        for c in list {
            let get = |v: &Value| {
                c.as_ref()
                    .and_then(|c| v[c].as_str())
                    .unwrap_or("")
                    .to_string()
            };
            let mut row = vec![
                csv_cell(&name),
                g["runs"].to_string(),
                g["model_turns"].to_string(),
                g["input_tokens"].to_string(),
                g["output_tokens"].to_string(),
                g["cache_read_tokens"].to_string(),
                g["tool_calls"].to_string(),
                c.clone().unwrap_or_default(),
                get(&g["money"]),
                g["unpriced_turns"].to_string(),
            ];
            if with_mean {
                row.push(get(&g["mean_cost_per_run"]));
                row.push(get(&g["p90_cost_per_run"]));
            }
            out.push_str(&row.join(","));
            out.push('\n');
        }
    }
    out
}
