//! How good runs are: scores that are numbers, workflows that say something
//! of a run (a judge, several of them), and runs already played as cases.

use leash::Program;
use serde_json::{json, Value};
use std::path::PathBuf;

fn refused(src: &str, why: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}",
            errs.join("\n")
        ),
    }
}

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-evals-{}", std::process::id()));
    let p = dir.join(name);
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

/// Plays the only eval of a program.
fn play(p: &Program, name: &str) -> Value {
    let opts = leash::evaluate::Options {
        dir: Some(scratch(name)),
        parallel: 1,
        ..Default::default()
    };
    leash::evaluate::run(p, &p.file.evals[0], &opts).unwrap()
}

/// A model that says what it is told to, one answer a request.
fn model(replies: Vec<Value>) -> String {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for (i, stream) in listener.incoming().flatten().enumerate() {
            let mut reader = BufReader::new(&stream);
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            reader.read_exact(&mut vec![0u8; length]).unwrap();
            let said = replies[i.min(replies.len() - 1)].to_string();
            let reply = json!({
                "choices": [{"message": {"role": "assistant", "content": said}}],
                "usage": {"prompt_tokens": 100, "completion_tokens": 10}
            })
            .to_string();
            let mut out = &stream;
            write!(out, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len()).unwrap();
        }
    });
    format!("http://127.0.0.1:{port}/v1")
}

/// A program that answers with the text it is given, and an eval of it.
const ECHO: &str = r#"use roles { owner }
workflow echo(text: Text) -> Text { return text }
eval "lengths" {
  cases [ { text: "ab" }, { text: "abcd" }, { text: "abcdef" } ]
  run echo(text: case.text) as owner
  score "letters": result.len at least 4
  score "short": result.len at most 3.5
  score "as given": result == case.text at least 100%
}
"#;

/// A score that is a number: what it comes to on average, how far it goes,
/// and which runs came short of the bar.
#[test]
fn a_score_may_be_a_number() {
    let p = accepted(ECHO);
    let r = play(&p, "numbers");
    let s = &r["scores"][0];
    assert_eq!(
        (&s["mean"], &s["lowest"], &s["highest"], &s["numbers"]),
        (&json!(4.0), &json!(2.0), &json!(6.0), &json!(3)),
        "{r}"
    );
    assert_eq!((&s["at_least"], &s["met"]), (&json!(4.0), &json!(true)));
    let s = &r["scores"][1];
    assert_eq!((&s["at_most"], &s["met"]), (&json!(3.5), &json!(false)));
    assert_eq!(r["scores"][2]["share"], 100.0);
    assert_eq!(r["met"], false);
    // Each run has its own values, as data.
    assert_eq!(
        r["played"][0]["scores"],
        json!({"letters": 2.0, "short": 2.0, "as given": true})
    );
    assert_eq!(
        r["played"][0]["missed"],
        json!([{"score": "letters", "why": "2"}])
    );
    let text = leash::evaluate::text(&r);
    for line in [
        "letters     4.0 on average, 2.0 to 6.0  (at least 4: met)",
        "short       4.0 on average, 2.0 to 6.0  (at most 3.5: NOT MET)",
        "as given    3/3  100.0%  (at least 100%: met)",
        "case 1 run 1: \"letters\" (2)",
    ] {
        assert!(text.contains(line), "no `{line}` in\n{text}");
    }
}

/// What a score is, and what it reads, is held to before a run is played.
#[test]
fn a_score_is_held_to_what_it_can_be() {
    let bad = |from: &str, to: &str, why: &str| {
        let src = ECHO.replace(from, to);
        assert_ne!(src, ECHO, "nothing was replaced for {why}");
        refused(&src, why);
    };
    bad(
        "result.len at least 4",
        "mean_of(result.len)",
        "`mean_of(...)`: no rule, `fn` or shape of an enum has that name",
    );
    bad(
        "result.len at least 4",
        "result",
        "score \"letters\" is a Text: a score is a yes or no, or a number",
    );
    bad(
        "at least 4",
        "at least 40%",
        "is a number, held to what it comes to on average: write `at least 0.8` for `at least 40%`",
    );
    bad(
        "case.text at least 100%",
        "case.text at least 100",
        "is a yes or no, which holds on a share of the runs: write `at least 100%` for `at least 100`",
    );
    bad(
        "at least 100%",
        "at least 101%",
        "`at least` takes the share of the runs a score holds on, `at least 90%`",
    );
}

/// A workflow that says something of each run, which the scores read.
const JUDGED: &str = r#"agent judge { provider: openai url: "http://127.0.0.1:9/v1" model: "judge" tool_calls: json
  price { input: "1.00" output: "5.00" currency: USD } }
use roles { owner }
type Said { mark: Int, why: Text }
workflow echo(text: Text) -> Text { return text }
workflow graded(answer: Text, want: Text) -> Number {
  agent: judge
  on fail { notify owner "x" abort }
  let all = for n in range(1, 2) {
    task grade -> said: Said { goal: "How close is {answer} to {want}?" ensure said.mark >= 0 }
    yield said.mark / 10.0
  }
  return all.average ?? 0
}
eval "close" {
  cases [ { text: "a" }, { text: "b" } ]
  run echo(text: case.text) as owner
  run graded(answer: result, want: case.text) -> grade
  score "close enough": grade at least 0.7
  score "never far off": grade > 0.2
}
"#;

fn mark(n: i64) -> Value {
    json!({"mark": n, "why": "so"})
}

/// A judge asked more than once of each run, their marks put together by the
/// program, and what the judging cost told apart from what the runs did.
#[test]
fn a_workflow_says_how_good_a_run_is() {
    let url = model(vec![mark(8), mark(10), mark(6), mark(8)]);
    let p = accepted(&JUDGED.replace("http://127.0.0.1:9/v1", &url));
    let r = play(&p, "judged");
    let s = &r["scores"][0];
    assert_eq!((&s["mean"], &s["met"]), (&json!(0.8), &json!(true)), "{r}");
    assert_eq!((&s["lowest"], &s["highest"]), (&json!(0.7), &json!(0.9)));
    assert_eq!(r["scores"][1]["held"], 2);
    // The runs asked no model; what judged them did, four times.
    assert_eq!(r["cost"]["model_turns"], 0);
    assert_eq!(r["measured"]["model_turns"], 4);
    assert_eq!(r["played"][0]["said"], json!({"grade": 0.9}));
    assert_eq!(r["measured"]["money"]["USD"], "0.000600");
    let text = leash::evaluate::text(&r);
    assert!(
        text.contains("what says how good they are: 0.000600 USD in all; 4 model turns"),
        "{text}"
    );
}

/// A judge that fails leaves its run without the number, and a bar is not
/// met on the runs that have one: what is not known is not good enough.
/// A program says for itself what stands for it, in its `on fail`.
#[test]
fn a_judge_that_fails_is_not_taken_for_a_good_mark() {
    let wrong = || mark(-1);
    let answers = || {
        vec![
            mark(8),
            mark(10),
            wrong(),
            wrong(),
            wrong(),
            wrong(),
            wrong(),
        ]
    };
    let p = accepted(&JUDGED.replace("http://127.0.0.1:9/v1", &model(answers())));
    let r = play(&p, "failed");
    let s = &r["scores"][0];
    assert_eq!(
        (&s["mean"], &s["numbers"], &s["of"], &s["met"]),
        (&json!(0.9), &json!(1), &json!(2), &json!(false)),
        "{r}"
    );
    assert_eq!(r["scores"][1]["held"], 1);
    let why = r["played"][1]["missed"][0]["why"].as_str().unwrap();
    assert!(why.starts_with("`graded` said nothing of it: "), "{why}");
    let text = leash::evaluate::text(&r);
    assert!(
        text.contains("0.9 on average, 0.9 to 0.9, on 1 of 2 runs  (at least 0.7: NOT MET)"),
        "{text}"
    );
}

#[test]
fn a_workflow_that_reads_a_run_is_held_to_what_it_takes() {
    let bad = |from: &str, to: &str, why: &str| {
        let src = JUDGED.replace(from, to);
        assert_ne!(src, JUDGED, "nothing was replaced for {why}");
        refused(&src, why);
    };
    bad(
        "run graded(answer: result, want: case.text)",
        "run grated(answer: result, want: case.text)",
        "`run grated(...) -> grade`: no workflow `grated`",
    );
    bad("answer: result, ", "", "`graded` needs `answer`");
    bad(
        "answer: result,",
        "answr: result,",
        "`graded` has no input `answr`",
    );
    bad(
        "answer: result,",
        "answer: result.len,",
        "`graded(answer: ...)` is an Int, where a Text is expected",
    );
    bad("-> grade", "-> case", "`case` is taken");
    bad(
        "score \"close enough\": grade",
        "score \"close enough\": grades",
        "`grades` is not known here",
    );
    bad(
        "run graded(answer: result, want: case.text) -> grade",
        "run graded(answer: result, want: case.text) as owner",
        "an eval plays one workflow, `echo`: one that says something of each run gives it a name, `run graded(...) -> said`",
    );
    // One reads what the one before it said, never the other way round.
    bad(
        "want: case.text) -> grade",
        "want: again) -> grade\n  run echo(text: result) -> again",
        "`again` is not known here",
    );
    let in_order = JUDGED.replace(
        "run graded(answer: result,",
        "run echo(text: result) -> again\n  run graded(answer: again,",
    );
    accepted(&in_order);
}

/// Runs that were played already are the cases: what each was given, and
/// what it gave then.
#[test]
fn a_folder_of_runs_is_a_list_of_cases() {
    let root = scratch("recorded");
    let src = |gives: &str| {
        format!(
            r#"use roles {{ owner }}
workflow other(text: Text) -> Text {{ return text }}
workflow echo(text: Text) -> Text {{
  ensure text != "bad"
  return {gives}
}}
eval "as before" {{
  cases from "runs"
  run echo(text: case.inputs.text) as owner
  score "the same": result == case.result at least 100%
}}
"#
        )
    };
    let load = |gives: &str| {
        std::fs::write(root.join("main.leash"), src(gives)).unwrap();
        Program::load(root.join("main.leash").to_str().unwrap()).unwrap()
    };
    let p = load("text");
    let e = leash::evaluate::run(&p, &p.file.evals[0], &Default::default()).unwrap_err();
    assert!(e.contains("cases from \"runs\""), "{e}");
    std::fs::create_dir_all(root.join("runs")).unwrap();
    let e = leash::evaluate::run(&p, &p.file.evals[0], &Default::default()).unwrap_err();
    assert!(
        e.contains("no run of `echo` in \"runs\" has ended done"),
        "{e}"
    );
    for (i, (w, text)) in [
        ("echo", "one"),
        ("echo", "bad"),
        ("other", "not of it"),
        ("echo", "two"),
    ]
    .iter()
    .enumerate()
    {
        let j = root.join("runs").join(format!("r{i}.jsonl"));
        let _ = leash::Engine::live(&p).journal(j.to_str().unwrap()).run(
            Some(w),
            &json!({ "text": text }),
            &json!({}),
            "owner",
        );
    }
    let r = play(&p, "recorded-same");
    assert_eq!((&r["runs"], &r["met"]), (&json!(2), &json!(true)), "{r}");
    // The program changed since: what it gives now is held to what it gave.
    let p = load("text.upper");
    let r = play(&p, "recorded-changed");
    assert_eq!((&r["runs"], &r["met"]), (&json!(2), &json!(false)), "{r}");
    assert_eq!(r["played"][0]["result"], "ONE");
}
