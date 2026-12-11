//! Aether embarqué dans un programme Rust : `cargo run --example embed`.
//!
//! Le fichier `.aether` dit `call alert_ops` et `call archive_run` ; ce
//! programme fournit le code Rust derrière ces deux noms, suit le run en
//! direct et répond aux questions à la place d'un humain.

use aether::{Attempt, Call, Engine, Host, Outcome, Program, ScriptHost, TaskCall, Value};
use serde_json::json;
use std::cell::RefCell;

/// Un hôte qui délègue à l'hôte scripté et montre ce qu'un agent reçoit.
struct Spy {
    inner: ScriptHost,
    shown: bool,
}

impl Host for Spy {
    fn perform(&mut self, call: &TaskCall) -> Attempt {
        if call.name == "write" && !self.shown {
            self.shown = true;
            println!("  [agent] {} reçoit le prompt système :", call.path);
            for line in call.system.lines().filter(|l| !l.is_empty()) {
                println!("          | {line}");
            }
        }
        self.inner.perform(call)
    }
    fn tool(&mut self, name: &str, args: &[Value]) -> Result<Value, String> {
        self.inner.tool(name, args)
    }
    fn judge(&mut self, path: &str, name: &str, prompt: &str, output: &Value) -> Option<bool> {
        self.inner.judge(path, name, prompt, output)
    }
    fn context(&self, name: &str) -> Option<Value> {
        self.inner.context(name)
    }
}

/// Lance ou reprend le run, et répond `decide(question)` à chaque question.
fn drive(
    program: &Program,
    journal: &str,
    decide: impl Fn(&Value) -> (&'static str, Option<Value>),
) {
    let handled = RefCell::new(Vec::<String>::new());
    loop {
        let events = RefCell::new(0usize);
        let host = Spy {
            inner: ScriptHost::load("examples/host.json").unwrap(),
            shown: false,
        };
        let run = Engine::new(program, host)
            .journal(journal)
            .handler("alert_ops", |c: &Call| {
                println!(
                    "  [rust] alert_ops : {} est {} ({})",
                    c.path,
                    c.status,
                    c.reason.clone().unwrap_or_default()
                );
                handled.borrow_mut().push("alert_ops".into());
            })
            .handler("archive_run", |c: &Call| {
                let n = c
                    .output
                    .as_ref()
                    .and_then(|o| o.as_array())
                    .map(|a| a.len());
                println!(
                    "  [rust] archive_run : {} finit {} ({:?} contact(s))",
                    c.path, c.status, n
                );
                handled.borrow_mut().push("archive_run".into());
            })
            .on_event(|_| *events.borrow_mut() += 1)
            .run(
                None,
                &json!({"segment": {"name": "PME industrielles"}}),
                "owner",
            )
            .expect("le run démarre");
        println!(
            "  {} nouvel(s) événement(s), repris à {}",
            events.borrow(),
            run.resumed_from
        );
        match run.outcome {
            Outcome::Done(v) => {
                println!(
                    "  => done : {} contact(s)",
                    v.as_array().map(|a| a.len()).unwrap_or(0)
                );
                break;
            }
            Outcome::Failed(reason) => {
                println!("  => failed : {reason}");
                break;
            }
            Outcome::Waiting => {
                for q in &run.pending {
                    let d = &q["data"];
                    let (choice, value) = decide(d);
                    println!("  [humain] {} -> {choice}", d["id"].as_str().unwrap_or(""));
                    aether::answer(journal, d["id"].as_str().unwrap(), choice, value, "owner")
                        .unwrap();
                }
            }
        }
    }
    println!("  handlers appelés : {:?}", handled.borrow());
}

fn main() {
    let program = Program::load("examples/prospection.aether")
        .unwrap_or_else(|errs| panic!("{}", errs.join("\n")));
    let dir = std::env::temp_dir().join(format!("aether-embed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |name: &str| dir.join(name).to_string_lossy().to_string();

    println!("1. Le owner abandonne quand une tâche n'aboutit pas");
    drive(&program, &path("abort.jsonl"), |_| ("abort", None));

    println!("\n2. Le owner fournit la note, puis valide");
    drive(&program, &path("ok.jsonl"), |q| {
        if q["choices"].as_array().unwrap().contains(&json!("approve")) {
            ("approve", None)
        } else {
            (
                "provide",
                Some(json!(
                    "Bonjour Louis Garnier, j'ai vu que Meca Est équipe 300 ateliers. Un échange ?"
                )),
            )
        }
    });

    println!("\n3. Relancer un run terminé ne rappelle aucun handler");
    drive(&program, &path("ok.jsonl"), |_| ("abort", None));
    let _ = std::fs::remove_dir_all(&dir);
}
