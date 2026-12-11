use aether::{Engine, Journal, Outcome, Program, ScriptHost, Value};
use serde_json::json;
use std::collections::HashMap;

const USAGE: &str = "aether: a workflow language for agents

  aether check  <file.aether>
  aether plan   <file.aether> [--workflow NAME]
  aether run    <file.aether> --host HOST.json --as ROLE
                [--workflow NAME] [--input JSON] [--journal RUN.jsonl]
  aether answer <RUN.jsonl> <ask-id> <approve|reject|retry|provide|abort>
                --as ROLE [--value JSON]
  aether status <RUN.jsonl>

Exit code: 0 done, 2 waiting for a human, 1 failed or refused.";

fn main() {
    std::process::exit(real_main());
}

fn real_main() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut pos = vec![];
    let mut flags = HashMap::new();
    let mut i = 0;
    while i < args.len() {
        if let Some(name) = args[i].strip_prefix("--") {
            flags.insert(
                name.to_string(),
                args.get(i + 1).cloned().unwrap_or_default(),
            );
            i += 2;
        } else {
            pos.push(args[i].clone());
            i += 1;
        }
    }
    let result = match pos.first().map(String::as_str) {
        Some("check") if pos.len() == 2 => load(&pos[1]).map(|_| {
            println!("{}: ok", pos[1]);
            0
        }),
        Some("plan") if pos.len() == 2 => cmd_plan(&pos[1], &flags),
        Some("run") if pos.len() == 2 => cmd_run(&pos[1], &flags),
        Some("answer") if pos.len() == 4 => cmd_answer(&pos[1], &pos[2], &pos[3], &flags),
        Some("status") if pos.len() == 2 => cmd_status(&pos[1]),
        _ => {
            eprintln!("{USAGE}");
            return 1;
        }
    };
    match result {
        Ok(code) => code,
        Err(m) => {
            eprintln!("{m}");
            1
        }
    }
}

fn load(path: &str) -> Result<Program, String> {
    Program::load(path).map_err(|errs| {
        format!(
            "{}\n{} error(s): nothing was run",
            errs.join("\n"),
            errs.len()
        )
    })
}

fn cmd_plan(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    println!("plan {}", &program.plan[..12]);
    print!(
        "{}",
        program.plan_text(flags.get("workflow").map(String::as_str))?
    );
    Ok(0)
}

fn cmd_run(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    let role = flags
        .get("as")
        .ok_or("--as ROLE is required: who is running this?")?;
    let host_path = flags.get("host").ok_or("--host HOST.json is required")?;
    let host = ScriptHost::load(host_path)?;
    let inputs: Value = match flags.get("input") {
        Some(s) => serde_json::from_str(s).map_err(|e| format!("--input: {e}"))?,
        None => json!({}),
    };
    let mut engine = Engine::new(&program, host).print_events(true);
    if let Some(j) = flags.get("journal") {
        engine = engine.journal(j);
    }
    // The command line has no Rust code to run behind a `call`: the journal's
    // `handler.called` line is the trace. An embedding program registers its own.
    for name in &program.file.handlers {
        engine = engine.handler(name, |_| {});
    }
    let run = engine.run(flags.get("workflow").map(String::as_str), &inputs, role)?;
    match run.outcome {
        Outcome::Done(v) => {
            println!(
                "-- done\n{}",
                serde_json::to_string_pretty(&v).unwrap_or_default()
            );
            Ok(0)
        }
        Outcome::Waiting => {
            println!("-- waiting for a human");
            for ev in &run.pending {
                let d = &ev["data"];
                println!(
                    "   {}  {}: {}  [{}]",
                    d["id"].as_str().unwrap_or(""),
                    strs(&d["roles"], ", "),
                    d["message"].as_str().unwrap_or(""),
                    strs(&d["choices"], " | ")
                );
            }
            Ok(2)
        }
        Outcome::Failed(m) => {
            println!("-- failed: {m}");
            Ok(1)
        }
    }
}

fn strs(v: &Value, sep: &str) -> String {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str())
                .collect::<Vec<_>>()
                .join(sep)
        })
        .unwrap_or_default()
}

fn cmd_answer(
    path: &str,
    id: &str,
    answer: &str,
    flags: &HashMap<String, String>,
) -> Result<i32, String> {
    let role = flags
        .get("as")
        .ok_or("--as ROLE is required: who is answering?")?;
    let value = match flags.get("value") {
        Some(v) => Some(serde_json::from_str(v).map_err(|e| format!("--value: {e}"))?),
        None => None,
    };
    aether::answer(path, id, answer, value, role)?;
    println!("recorded: {role} answered `{answer}` to {id}. Run again with the same journal to continue.");
    Ok(0)
}

fn cmd_status(path: &str) -> Result<i32, String> {
    let j = Journal::open(Some(path), "", false)?;
    let plan = j
        .first_plan()
        .ok_or_else(|| format!("{path}: no run in this journal"))?;
    // Latest state of each step, in the order the plan reached them.
    let mut order: Vec<String> = vec![];
    let mut state: HashMap<String, (&str, String)> = HashMap::new();
    let mut run = "running";
    for ev in &j.events {
        let p = ev["path"].as_str().unwrap_or("").to_string();
        let kind = ev["kind"].as_str().unwrap_or("");
        let s = match kind {
            "run.done" => {
                run = "done";
                continue;
            }
            "run.failed" => {
                run = "failed";
                continue;
            }
            "workflow.started" | "task.started" => "running",
            "task.attempt_failed" => "retrying",
            "workflow.done" | "task.done" | "ask.done" => "done",
            "workflow.failed" | "task.failed" | "ask.rejected" => "failed",
            "ask.waiting" => "waiting",
            "ask.answered" => "running",
            _ => continue,
        };
        if !state.contains_key(&p) {
            order.push(p.clone());
        }
        state.insert(p, (s, ev["addr"].as_str().unwrap_or("").to_string()));
    }
    let pending = j.pending();
    if run == "running" && !pending.is_empty() {
        run = "waiting for a human";
    }
    println!(
        "plan {}   run: {run}   {} event(s)",
        &plan[..12.min(plan.len())],
        j.events.len()
    );
    for p in &order {
        let (s, addr) = &state[p];
        let mark = match *s {
            "done" => "✓",
            "failed" => "✗",
            "waiting" => "⏸",
            "retrying" => "↻",
            _ => "●",
        };
        let depth = p.matches('/').count();
        let name = p.rsplit('/').next().unwrap_or("");
        println!("{addr:<14} {}{mark} {name}  {s}", "  ".repeat(depth));
    }
    for ev in &pending {
        let d = &ev["data"];
        println!(
            "waiting: {}  {}: {}  [{}]",
            d["id"].as_str().unwrap_or(""),
            strs(&d["roles"], ", "),
            d["message"].as_str().unwrap_or(""),
            strs(&d["choices"], " | ")
        );
    }
    Ok(0)
}
