//! `leash costs` over journals written by hand: what runs spent, grouped,
//! with each currency kept apart.

use leash::Program;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const SRC: &str = r#"
agent small { provider: http url: "http://s.invalid" price { input: "1.00" output: "2.00" currency: USD } }
agent euro { provider: http url: "http://e.invalid" price { input: "1.00" output: "2.00" currency: EUR } }
agent free { provider: http url: "http://f.invalid" }
workflow main(n: Text = "a") -> Text {
  agent: small
  note: Text = task draft {
    goal: "Write"
    ensure note.words >= 1 else "say something"
  }
  return note
}
"#;

fn setup(name: &str) -> (PathBuf, PathBuf, String) {
    let dir = std::env::temp_dir().join(format!("leash-costs-it-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("runs")).unwrap();
    std::fs::write(dir.join("main.leash"), SRC).unwrap();
    let plan = Program::load(dir.join("main.leash").to_str().unwrap())
        .unwrap()
        .plan;
    (dir.join("main.leash"), dir.join("runs"), plan)
}

/// 2026-03-DD 12:00 UTC, in milliseconds.
fn day(d: u64) -> u64 {
    // 2026-03-01T00:00:00Z
    1_772_323_200_000 + (d - 1) * 86_400_000 + 12 * 3_600_000
}

/// Turns of a hand-written journal: step, model, price, tokens in, out, cache read.
type Turns<'a> = Vec<(&'a str, &'a str, Option<(&'a str, i64)>, u64, u64, u64)>;

struct Run<'a> {
    id: &'a str,
    workflow: &'a str,
    plan: &'a str,
    day: u64,
    tenant: Option<&'a str>,
    /// (agent, model, money currency and micros, input, output, cache read)
    turns: Turns<'a>,
    calls: usize,
}

fn write(dir: &Path, r: &Run) {
    let ts = day(r.day);
    let mut n = 0u64;
    let mut lines = vec![];
    let mut ev = |addr: &str, path: &str, kind: &str, data: Value| {
        n += 1;
        lines.push(
            json!({"ts": ts + n, "plan": r.plan, "addr": addr, "path": path, "kind": kind,
                   "k": format!("{addr}|{kind}|{n}"), "data": data})
            .to_string(),
        );
    };
    let mut start = json!({"workflow": r.workflow, "by": "owner", "id": r.id});
    if let Some(t) = r.tenant {
        start["tenant"] = json!(t);
    }
    ev("1", r.workflow, "run.started", start);
    for (agent, model, money, input, output, cache) in &r.turns {
        ev(
            "1.1",
            "main/draft",
            "task.started",
            json!({"attempt": 1, "agent": agent, "model": model}),
        );
        let mut t = json!({"turn": 1, "ms": 5, "input_tokens": input, "output_tokens": output,
            "cache_read": cache, "cache_write": 0});
        t["money"] = match money {
            Some((c, m)) => json!({"currency": c, "micros": m}),
            None => Value::Null,
        };
        ev("1.1", "main/draft", "agent.turn", t);
    }
    for i in 0..r.calls {
        ev(
            "1.1",
            "main/draft",
            "tool.called",
            json!({"tool": "x.y", "key": format!("k{i}")}),
        );
    }
    // A call asked again is the same call.
    if r.calls > 0 {
        ev(
            "1.1",
            "main/draft",
            "tool.called",
            json!({"tool": "x.y", "key": "k0", "again": true}),
        );
    }
    ev("1", r.workflow, "run.done", json!({}));
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(format!("{}.jsonl", r.id)), lines.join("\n") + "\n").unwrap();
}

/// Five runs: four on the current plan (one in a tenant folder, one on an
/// agent with no price), one of another workflow on an old plan, in euros.
fn fill(runs: &Path, plan: &str) {
    write(
        runs,
        &Run {
            id: "r1",
            workflow: "main",
            plan,
            day: 1,
            tenant: None,
            turns: vec![("small", "m-small", Some(("USD", 1_000_000)), 100, 10, 50)],
            calls: 2,
        },
    );
    write(
        runs,
        &Run {
            id: "r2",
            workflow: "main",
            plan,
            day: 2,
            tenant: None,
            turns: vec![
                ("small", "m-small", Some(("USD", 3_000_000)), 200, 20, 0),
                ("small", "m-small", Some(("USD", 1_000_000)), 10, 1, 0),
            ],
            calls: 0,
        },
    );
    write(
        runs,
        &Run {
            id: "r3",
            workflow: "other",
            plan: "oldplan0123456789",
            day: 2,
            tenant: None,
            turns: vec![("euro", "m-euro", Some(("EUR", 2_000_000)), 40, 4, 0)],
            calls: 1,
        },
    );
    write(
        runs,
        &Run {
            id: "r4",
            workflow: "main",
            plan,
            day: 3,
            tenant: None,
            turns: vec![("free", "m-free", None, 70, 7, 0)],
            calls: 0,
        },
    );
    write(
        &runs.join("tenants").join("acme"),
        &Run {
            id: "r5",
            workflow: "main",
            plan,
            day: 3,
            tenant: Some("acme"),
            turns: vec![("small", "m-small", Some(("USD", 500_000)), 5, 5, 5)],
            calls: 0,
        },
    );
}

fn leash(args: &[&str]) -> (i32, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

fn json_of(main: &Path, runs: &Path, extra: &[&str]) -> Value {
    let mut a = vec![
        "costs",
        main.to_str().unwrap(),
        "--runs",
        runs.to_str().unwrap(),
        "--format",
        "json",
    ];
    a.extend_from_slice(extra);
    let (code, out, err) = leash(&a);
    assert_eq!(code, 0, "{out}{err}");
    serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}"))
}

fn group<'a>(r: &'a Value, name: &str) -> &'a Value {
    r["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["group"] == name)
        .unwrap_or_else(|| panic!("no group {name} in {r}"))
}

#[test]
fn by_workflow_sums_runs_tokens_money_and_calls_with_mean_and_p90() {
    let (main, runs, plan) = setup("workflow");
    fill(&runs, &plan);
    let r = json_of(&main, &runs, &["--by", "workflow"]);
    let m = group(&r, "main");
    assert_eq!(m["runs"], 4);
    assert_eq!(m["model_turns"], 5);
    assert_eq!(m["input_tokens"], 100 + 200 + 10 + 70 + 5);
    assert_eq!(m["output_tokens"], 10 + 20 + 1 + 7 + 5);
    assert_eq!(m["cache_read_tokens"], 55);
    assert_eq!(m["tool_calls"], 2);
    assert_eq!(m["money"], json!({"USD": "5.500000"}));
    assert_eq!(m["unpriced_turns"], 1);
    // The priced runs: 1.0, 4.0, 0.5.
    assert_eq!(m["mean_cost_per_run"], json!({"USD": "1.833333"}));
    assert_eq!(m["p90_cost_per_run"], json!({"USD": "4.000000"}));
    let o = group(&r, "other");
    assert_eq!(o["money"], json!({"EUR": "2.000000"}));
    assert_eq!(o["tool_calls"], 1);
    assert_eq!(r["totals"]["runs"], 5);
    assert_eq!(
        r["totals"]["money"],
        json!({"EUR": "2.000000", "USD": "5.500000"})
    );
    // The default is by workflow.
    assert_eq!(json_of(&main, &runs, &[]), r);
}

#[test]
fn two_currencies_are_never_added() {
    let (main, runs, plan) = setup("currencies");
    fill(&runs, &plan);
    let r = json_of(&main, &runs, &["--by", "day"]);
    let d2 = group(&r, "2026-03-02");
    assert_eq!(d2["money"], json!({"EUR": "2.000000", "USD": "4.000000"}));
    let (_, text, _) = leash(&[
        "costs",
        main.to_str().unwrap(),
        "--runs",
        runs.to_str().unwrap(),
        "--by",
        "day",
    ]);
    assert!(text.contains("2.000000 EUR, 4.000000 USD"), "{text}");
    assert!(text.contains("total"), "{text}");
    let (_, csv, _) = leash(&[
        "costs",
        main.to_str().unwrap(),
        "--runs",
        runs.to_str().unwrap(),
        "--by",
        "day",
        "--format",
        "csv",
    ]);
    assert!(
        csv.contains("2026-03-02,2,3,250,25,0,1,EUR,2.000000,0"),
        "{csv}"
    );
    assert!(
        csv.contains("2026-03-02,2,3,250,25,0,1,USD,4.000000,0"),
        "{csv}"
    );
}

#[test]
fn an_agent_with_no_price_shows_tokens_and_no_price() {
    let (main, runs, plan) = setup("unpriced");
    fill(&runs, &plan);
    let r = json_of(&main, &runs, &["--by", "agent"]);
    let free = group(&r, "free");
    assert_eq!(free["priced"], false);
    assert_eq!(free["input_tokens"], 70);
    assert_eq!(free["money"], json!({}));
    let (_, text, _) = leash(&[
        "costs",
        main.to_str().unwrap(),
        "--runs",
        runs.to_str().unwrap(),
        "--by",
        "agent",
    ]);
    let line = text.lines().find(|l| l.starts_with("free")).unwrap();
    assert!(line.contains("no price"), "{text}");
    // The most money first; what has none after.
    let names: Vec<&str> = r["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["group"].as_str().unwrap())
        .collect();
    assert_eq!(names.last(), Some(&"free"), "{names:?}");
}

#[test]
fn by_model_and_by_tenant() {
    let (main, runs, plan) = setup("model");
    fill(&runs, &plan);
    let r = json_of(&main, &runs, &["--by", "model"]);
    assert_eq!(group(&r, "m-small")["money"], json!({"USD": "5.500000"}));
    assert_eq!(group(&r, "m-euro")["money"], json!({"EUR": "2.000000"}));
    let r = json_of(&main, &runs, &["--by", "tenant"]);
    assert_eq!(group(&r, "acme")["money"], json!({"USD": "0.500000"}));
    assert_eq!(group(&r, "acme")["runs"], 1);
    assert_eq!(group(&r, "default")["runs"], 4);
    // One tenant's folder, as `--tenant` points at it.
    let (code, out, err) = leash(&[
        "costs",
        main.to_str().unwrap(),
        "--runs",
        runs.to_str().unwrap(),
        "--tenant",
        "acme",
        "--by",
        "tenant",
        "--format",
        "json",
    ]);
    assert_eq!(code, 0, "{out}{err}");
    let t: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(t["totals"]["runs"], 1);
}

#[test]
fn by_version_says_which_is_current() {
    let (main, runs, plan) = setup("version");
    fill(&runs, &plan);
    let r = json_of(&main, &runs, &["--by", "version"]);
    assert_eq!(group(&r, &plan)["current"], true);
    assert_eq!(group(&r, "oldplan0123456789")["current"], false);
    let (_, text, _) = leash(&[
        "costs",
        main.to_str().unwrap(),
        "--runs",
        runs.to_str().unwrap(),
        "--by",
        "version",
    ]);
    assert!(
        text.contains(&format!("{} (current)", &plan[..12])),
        "{text}"
    );
    assert!(text.contains("oldplan01234"), "{text}");
}

#[test]
fn by_step_names_the_step_where_the_plan_has_it_else_the_address() {
    let (main, runs, plan) = setup("step");
    fill(&runs, &plan);
    let r = json_of(&main, &runs, &["--by", "step"]);
    let line = {
        let (_, text, _) = leash(&[
            "costs",
            main.to_str().unwrap(),
            "--runs",
            runs.to_str().unwrap(),
            "--by",
            "step",
        ]);
        text
    };
    let g = r["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| {
            g["group"]
                .as_str()
                .unwrap()
                .starts_with("main/draft [task] ")
        })
        .unwrap_or_else(|| panic!("{r}"));
    assert!(g["group"].as_str().unwrap().contains("main.leash:"), "{g}");
    assert_eq!(g["model_turns"], 5);
    // The old plan's step is not guessed at.
    assert_eq!(group(&r, "other @ 1.1")["model_turns"], 1);
    assert!(line.contains("main/draft [task]"), "{line}");
}

#[test]
fn since_and_until_keep_the_runs_that_began_between() {
    let (main, runs, plan) = setup("dates");
    fill(&runs, &plan);
    let r = json_of(
        &main,
        &runs,
        &["--since", "2026-03-02", "--until", "2026-03-02"],
    );
    assert_eq!(r["totals"]["runs"], 2);
    assert_eq!(
        r["totals"]["money"],
        json!({"EUR": "2.000000", "USD": "4.000000"})
    );
    let r = json_of(&main, &runs, &["--until", "2026-03-01"]);
    assert_eq!(r["totals"]["runs"], 1);
    let r = json_of(&main, &runs, &["--since", "2026-03-03"]);
    assert_eq!(r["totals"]["runs"], 2);
    // A duration ago: every run here is long ago.
    let r = json_of(&main, &runs, &["--since", "1h"]);
    assert_eq!(r["totals"]["runs"], 0);
    let (code, _, err) = leash(&[
        "costs",
        main.to_str().unwrap(),
        "--runs",
        runs.to_str().unwrap(),
        "--since",
        "soon",
    ]);
    assert_eq!(code, 1);
    assert!(err.contains("--since"), "{err}");
    let (code, _, err) = leash(&[
        "costs",
        main.to_str().unwrap(),
        "--runs",
        runs.to_str().unwrap(),
        "--since",
        "2026-03-04",
        "--until",
        "2026-03-01",
    ]);
    assert_eq!(code, 1);
    assert!(err.contains("after"), "{err}");
}

#[test]
fn json_and_csv_have_one_shape() {
    let (main, runs, plan) = setup("shape");
    fill(&runs, &plan);
    let r = json_of(&main, &runs, &["--by", "workflow"]);
    for k in ["program", "runs_dir", "by", "groups", "totals"] {
        assert!(!r[k].is_null(), "{k}: {r}");
    }
    assert_eq!(r["program"], plan.as_str());
    assert_eq!(r["by"], "workflow");
    let (code, csv, _) = leash(&[
        "costs",
        main.to_str().unwrap(),
        "--runs",
        runs.to_str().unwrap(),
        "--format",
        "csv",
    ]);
    assert_eq!(code, 0);
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(
        lines[0],
        "workflow,runs,model_turns,input_tokens,output_tokens,cache_read_tokens,tool_calls,currency,money,unpriced_turns,mean_cost_per_run,p90_cost_per_run"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("main,4,5,385,43,55,2,USD,5.500000,1,1.833333,4.000000")),
        "{csv}"
    );
    assert!(lines.iter().any(|l| l.starts_with("(total),5,")), "{csv}");
    let cols = lines[0].split(',').count();
    assert!(lines.iter().all(|l| l.split(',').count() == cols), "{csv}");
    // The same report twice is the same text.
    let a = leash(&[
        "costs",
        main.to_str().unwrap(),
        "--runs",
        runs.to_str().unwrap(),
    ]);
    let b = leash(&[
        "costs",
        main.to_str().unwrap(),
        "--runs",
        runs.to_str().unwrap(),
    ]);
    assert_eq!(a, b);
    let (code, _, err) = leash(&[
        "costs",
        main.to_str().unwrap(),
        "--runs",
        runs.to_str().unwrap(),
        "--by",
        "colour",
    ]);
    assert_eq!(code, 1);
    assert!(err.contains("--by"), "{err}");
}

#[test]
fn an_empty_or_missing_folder_is_a_report_of_nothing() {
    let (main, runs, _) = setup("empty");
    let (code, out, err) = leash(&[
        "costs",
        main.to_str().unwrap(),
        "--runs",
        runs.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("no run to count"), "{out}");
    let r = json_of(&main, &runs, &[]);
    assert_eq!(r["groups"], json!([]));
    assert_eq!(r["totals"]["runs"], 0);
    let gone = runs.join("nowhere");
    let (code, out, err) = leash(&[
        "costs",
        main.to_str().unwrap(),
        "--runs",
        gone.to_str().unwrap(),
        "--format",
        "csv",
    ]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.lines().count() >= 1);
}

/// One run by itself: a loop of two items whose second turn reads the cache,
/// a report asked for twice, a judge, and a turn read back on a resume.
fn one_run(dir: &Path) -> PathBuf {
    let mut lines = vec![];
    let mut ev = |addr: &str, path: &str, kind: &str, data: Value| {
        let n = lines.len();
        lines.push(
            json!({"ts": day(1) + n as u64, "plan": "p", "addr": addr, "path": path, "kind": kind,
                   "k": format!("{n}"), "data": data})
            .to_string(),
        );
    };
    let turn = |n: i64, t: [u64; 4], micros: i64| {
        json!({"turn": n, "ms": 5, "calls": ["submit"], "input_tokens": t[0], "cache_write": t[1],
            "cache_read": t[2], "output_tokens": t[3], "money": {"currency": "USD", "micros": micros}})
    };
    let begun = |n: u64| json!({"attempt": n, "agent": "small", "model": "m"});
    ev(
        "1",
        "main",
        "run.started",
        json!({"workflow": "main", "by": "owner", "id": "r1"}),
    );
    for i in 0..2 {
        let (a, p) = (format!("1.1[{i}].1"), format!("main/read[{i}]/read"));
        ev(&a, &p, "task.started", begun(1));
        ev(&a, &p, "agent.turn", turn(0, [10, 1000, 0, 50], 3000));
        ev(&a, &p, "agent.turn", turn(1, [5, 200, 1000, 20], 800));
    }
    ev("1.2", "main/report", "task.started", begun(1));
    ev(
        "1.2",
        "main/report",
        "agent.turn",
        turn(0, [20, 900, 0, 5000], 60_000),
    );
    ev(
        "1.2",
        "main/report",
        "task.attempt_failed",
        json!({"attempt": 1}),
    );
    ev("1.2", "main/report", "task.started", begun(2));
    let mut again = turn(0, [0, 0, 0, 0], 0);
    again["replayed"] = json!(true);
    ev("1.2", "main/report", "agent.turn", again);
    ev(
        "1.2",
        "main/report",
        "agent.turn",
        turn(1, [30, 0, 900, 4000], 50_000),
    );
    let mut judge = turn(0, [7, 0, 0, 3], 100);
    judge.as_object_mut().unwrap().remove("turn");
    judge["agent"] = json!("critic");
    ev("1.2", "main/report", "agent.turn", judge);
    ev("1", "main", "run.done", json!({}));
    let file = dir.join("one.jsonl");
    std::fs::write(&file, lines.join("\n") + "\n").unwrap();
    file
}

#[test]
fn one_run_says_its_dearest_steps_and_every_turn() {
    let (program, _, _) = setup("one");
    let run = one_run(program.parent().unwrap());
    let run = run.to_str().unwrap();
    let r = leash::costs::run_report(run).unwrap();
    let steps = r["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 2);
    // The dearest first; the items of a loop are one step.
    assert_eq!(steps[0]["step"], "main/report");
    assert_eq!(steps[0]["turns"], 3, "a turn read back was not paid twice");
    assert_eq!(steps[0]["money"]["USD"], "0.110100");
    assert_eq!(steps[1]["step"], "main/read");
    assert_eq!(steps[1]["items"], 2);
    assert_eq!(steps[1]["input_tokens"], 30);
    assert_eq!(steps[1]["cache_write"], 2400);
    assert_eq!(steps[1]["cache_read"], 2000);
    assert_eq!(steps[1]["output_tokens"], 140);
    assert_eq!(r["totals"]["money"]["USD"], "0.117700");
    // Every turn in its order, with the attempt it was taken in.
    let turns = r["turns"].as_array().unwrap();
    assert_eq!(turns.len(), 7);
    assert_eq!(
        (&turns[5]["attempt"], &turns[5]["turn"]),
        (&json!(2), &json!(1))
    );
    assert_eq!(turns[6]["agent"], "critic");

    let (code, text, err) = leash(&["costs", run]);
    assert!(code == 0, "{err}");
    let lines: Vec<&str> = text.lines().collect();
    assert!(
        lines[0].contains("cache write") && lines[0].contains("cache read"),
        "{text}"
    );
    assert!(lines[1].starts_with("main/report "), "{text}");
    assert!(lines[2].starts_with("main/read (2 items) "), "{text}");
    assert!(
        lines[4].starts_with("total ") && lines[4].ends_with("0.117700 USD"),
        "{text}"
    );
    let (code, text, _) = leash(&["costs", run, "--turns", "yes"]);
    assert!(
        code == 0 && text.lines().count() == 10 && text.contains("  2.1  "),
        "{text}"
    );
    assert!(text.contains("judge"), "{text}");
    let (code, csv, _) = leash(&["costs", run, "--format", "csv"]);
    assert_eq!(code, 0);
    assert!(
        csv.contains("main/read,2,4,30,2400,2000,140,USD,0.007600"),
        "{csv}"
    );
    // What chooses among runs is refused of one, and the reverse.
    let (code, _, err) = leash(&["costs", run, "--by", "step"]);
    assert!(code != 0 && err.contains("not of one run"), "{err}");
    let (code, _, err) = leash(&["costs", program.to_str().unwrap(), "--turns", "yes"]);
    assert!(code != 0 && err.contains("--turns is of one run"), "{err}");
}
