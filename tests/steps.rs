//! `leash steps` over journals that real runs wrote: a small agent that
//! sometimes holds a task, a bigger one it escalates to, and a judge.

use leash::host::{open_spec, Call, Host, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Program};
use serde_json::{json, Value};

/// The small agent writes a good note only when `good` says so; the big
/// one always does. The judge says yes.
struct Cast {
    good: bool,
}

impl Host for &mut Cast {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        let out = req
            .tools
            .iter()
            .find(|t| t.name == "submit")
            .unwrap()
            .schema["required"][0]
            .as_str()
            .unwrap()
            .to_string();
        let v = if req.agent.name == "small" && !self.good {
            "no"
        } else {
            "one two three four"
        };
        Ok(Turn {
            calls: vec![ToolCall {
                id: "s".into(),
                name: "submit".into(),
                args: json!({out: v}),
            }],
            input_tokens: 100,
            output_tokens: 10,
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, _: &str, _: &Value) -> Result<Value, String> {
        Ok(json!("x"))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        Some(true)
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

const SRC: &str = r#"
use roles { owner }
agent small { provider: http url: "http://s.invalid" price { input: "1.00" output: "2.00" currency: USD }
  on fail { retry 1 escalate to big notify owner "x" abort } }
agent big { provider: http url: "http://b.invalid" price { input: "10.00" output: "30.00" currency: USD } }
workflow main(n: Text = "a") -> Text {
  agent: small
  note: Text = task draft {
    goal: "Write"
    ensure note.words >= 3 else "at least three words"
    ensure judge "is it polite?"
  }
  return note
}
"#;

fn setup(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("leash-steps-it-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("runs")).unwrap();
    std::fs::write(dir.join("main.leash"), SRC).unwrap();
    (dir.join("main.leash"), dir.join("runs"))
}

fn play(p: &Program, runs: &std::path::Path, n: usize, good: bool) {
    for i in 0..n {
        let mut h = Cast { good };
        let path = runs.join(format!("{}-{i}.jsonl", if good { "good" } else { "bad" }));
        let r = Engine::new(p, &mut h)
            .journal(path.to_str().unwrap())
            .run(None, &json!({}), &json!({}), "owner")
            .unwrap();
        assert!(
            matches!(r.outcome, leash::Outcome::Done(_)),
            "{:?}",
            r.outcome
        );
    }
}

#[test]
fn steps_reads_the_journals_of_real_runs() {
    let (main, runs) = setup("api");
    let p = Program::load(main.to_str().unwrap()).unwrap();
    play(&p, &runs, 4, true);
    play(&p, &runs, 2, false);
    let r = leash::steps::report(
        &p,
        &leash::steps::Options {
            runs: runs.clone(),
            ..Default::default()
        },
    );
    let s = &r["versions"][0]["steps"][0];
    assert_eq!(s["step"], "main/draft");
    assert_eq!(s["executions"], 6);
    assert_eq!(s["first_try_pass"], 4);
    assert_eq!(s["escalations"], 2);
    assert_eq!(s["accepted_by"], json!({"big": 2, "small": 4}));
    assert_eq!(s["attempts"]["p90"], 3);
    assert_eq!(s["ensure_failures"][0]["else"], "at least three words");
    assert_eq!(s["ensure_failures"][0]["count"], 4);
    assert_eq!(s["judge"]["turns"], 6);
    assert_eq!(s["judge"]["refused"], 0);
    let spend = s["spend"].as_array().unwrap();
    assert!(
        spend
            .iter()
            .any(|x| x["agent"] == "big" && x["role"] == "escalation"),
        "{spend:?}"
    );
    assert!(spend.iter().any(|x| x["role"] == "judge"));
    // 4 runs first try, 2 escalated (33%): not enough for either end.
    assert_eq!(s["verdict"], "needs the judge");
}

#[test]
fn the_command_reads_the_runs_and_says_it_in_text_and_json() {
    let (main, runs) = setup("cli");
    let p = Program::load(main.to_str().unwrap()).unwrap();
    play(&p, &runs, 5, true);
    let bin = env!("CARGO_BIN_EXE_leash");
    let out = std::process::Command::new(bin)
        .args([
            "steps",
            main.to_str().unwrap(),
            "--runs",
            runs.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        text.contains("main/draft") && text.contains("small model holds"),
        "{text}"
    );
    let out = std::process::Command::new(bin)
        .args([
            "steps",
            main.to_str().unwrap(),
            "--runs",
            runs.to_str().unwrap(),
            "--json",
            "yes",
            "--holds-first-try",
            "100",
        ])
        .output()
        .unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["versions"][0]["steps"][0]["executions"], 5);
    assert_eq!(v["versions"][0]["steps"][0]["verdict"], "small model holds");
    // A word that is no percentage is refused.
    let out = std::process::Command::new(bin)
        .args([
            "steps",
            main.to_str().unwrap(),
            "--runs",
            runs.to_str().unwrap(),
            "--since",
            "soon",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
}
