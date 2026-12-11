use aether::{Engine, Outcome, Program, Value};
use serde_json::json;
use std::collections::HashMap;

const USAGE: &str = "aether: a workflow language for agents

  aether check  <program>                 what the compiler refuses
  aether test   <program>                 play the program's `test` blocks
  aether plan   <program> [--workflow NAME]
  aether run    <program> --as ROLE [--workflow NAME] [--input JSON]
                [--context JSON] [--journal RUN.jsonl]      (real agents)
  aether answer <RUN.jsonl> <ask-id> <approve|reject|retry|provide|abort>
                --as ROLE [--value JSON]
  aether status <RUN.jsonl>
  aether audit  <program> <RUN.jsonl>     was the whole plan played?
  aether serve  <program> [--port 7700] [--runs DIR]

<program> is a .aether file, or a directory holding a main.aether.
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
        Some("check") if pos.len() == 2 => load(&pos[1]).map(|p| {
            println!(
                "ok: {} workflow(s), {} agent(s), {} test(s) in {} file(s)",
                p.file.workflows.len(),
                p.file.agents.len(),
                p.file.tests.len(),
                p.files.len()
            );
            0
        }),
        Some("test") if pos.len() == 2 => cmd_test(&pos[1]),
        Some("plan") if pos.len() == 2 => cmd_plan(&pos[1], &flags),
        Some("run") if pos.len() == 2 => cmd_run(&pos[1], &flags),
        Some("answer") if pos.len() == 4 => cmd_answer(&pos[1], &pos[2], &pos[3], &flags),
        Some("status") if pos.len() == 2 => cmd_status(&pos[1]),
        Some("audit") if pos.len() == 3 => cmd_audit(&pos[1], &pos[2]),
        Some("serve") if pos.len() == 2 => cmd_serve(&pos[1], &flags),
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

fn cmd_test(path: &str) -> Result<i32, String> {
    let program = load(path)?;
    let reports = program.test();
    if reports.is_empty() {
        println!("no test in this program");
        return Ok(0);
    }
    let mut failed = 0;
    for r in &reports {
        if r.failures.is_empty() {
            println!("ok    {}  ({} events)", r.name, r.events);
        } else {
            failed += 1;
            println!("FAIL  {}", r.name);
            for f in &r.failures {
                println!("        {f}");
            }
        }
    }
    println!("{} test(s), {} failed", reports.len(), failed);
    Ok(if failed == 0 { 0 } else { 1 })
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

fn json_flag(flags: &HashMap<String, String>, name: &str) -> Result<Value, String> {
    match flags.get(name) {
        Some(s) => serde_json::from_str(s).map_err(|e| format!("--{name}: {e}")),
        None => Ok(json!({})),
    }
}

fn cmd_run(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    let role = flags
        .get("as")
        .ok_or("--as ROLE is required: who is running this?")?;
    let (inputs, context) = (json_flag(flags, "input")?, json_flag(flags, "context")?);
    let mut engine = Engine::live(&program).print_events(true);
    if let Some(j) = flags.get("journal") {
        engine = engine.journal(j);
    }
    let run = engine.run(
        flags.get("workflow").map(String::as_str),
        &inputs,
        &context,
        role,
    )?;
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
                print_ask(&ev["data"]);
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

fn print_ask(d: &Value) {
    println!(
        "   {}  {}: {}  [{}]",
        d["id"].as_str().unwrap_or(""),
        strs(&d["roles"], ", "),
        d["message"].as_str().unwrap_or(""),
        strs(&d["choices"], " | ")
    );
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
    let s = aether::status(path)?;
    println!(
        "plan {}   run: {}   {} event(s)",
        s["plan"].as_str().unwrap_or("").get(..12).unwrap_or(""),
        s["state"].as_str().unwrap_or(""),
        s["events"]
    );
    for step in s["steps"].as_array().into_iter().flatten() {
        let (state, path) = (
            step["state"].as_str().unwrap_or(""),
            step["path"].as_str().unwrap_or(""),
        );
        let mark = match state {
            "done" => "✓",
            "failed" => "✗",
            "waiting" => "⏸",
            "retrying" => "↻",
            _ => "●",
        };
        println!(
            "{:<14} {}{mark} {}  {state}",
            step["addr"].as_str().unwrap_or(""),
            "  ".repeat(path.matches('/').count()),
            path.rsplit('/').next().unwrap_or("")
        );
    }
    for d in s["pending"].as_array().into_iter().flatten() {
        print_ask(d);
    }
    Ok(0)
}

fn cmd_audit(program: &str, journal: &str) -> Result<i32, String> {
    let program = load(program)?;
    let a = program.audit(journal)?;
    println!("{} of {} planned step(s) played", a.done, a.planned);
    for r in &a.remaining {
        println!("  not played yet: {r}");
    }
    for p in &a.problems {
        println!("  PROBLEM: {p}");
    }
    Ok(if a.problems.is_empty() && a.remaining.is_empty() {
        0
    } else {
        1
    })
}

fn cmd_serve(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    let port = flags.get("port").map(String::as_str).unwrap_or("7700");
    let runs = flags.get("runs").map(String::as_str).unwrap_or("runs");
    aether::serve::serve(program, runs, &format!("127.0.0.1:{port}"))?;
    Ok(0)
}
