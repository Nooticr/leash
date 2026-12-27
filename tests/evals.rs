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

const NAMED: &str = r#"use roles { owner }
workflow echo(text: Text) -> Text { return text }
eval "named" {
  cases [ { id: "short", text: "ab" }, { id: 7, text: "abcd" }, { text: "abcdef" } ]
  run echo(text: case.text) as owner
  score "long": result.len >= 4
}
"#;

/// A case that has an `id` is called by it, and may be played alone.
#[test]
fn a_case_is_called_by_its_id() {
    let p = accepted(NAMED);
    let r = play(&p, "ids");
    let ids: Vec<&Value> = (0..3).map(|i| &r["played"][i]["id"]).collect();
    assert_eq!(ids, [&json!("short"), &json!("7"), &Value::Null], "{r}");
    let text = leash::evaluate::text(&r);
    assert!(text.contains("  case 1 (short) run 1: \"long\""), "{text}");

    let only = |names: &[&str]| {
        let opts = leash::evaluate::Options {
            dir: Some(scratch("ids-only")),
            only: names.iter().map(|n| n.to_string()).collect(),
            times: Some(2),
            ..Default::default()
        };
        leash::evaluate::run(&p, &p.file.evals[0], &opts)
    };
    let r = only(&["short"]).unwrap();
    let case = &r["played"][1]["case"];
    assert_eq!((&r["cases"], &r["runs"]), (&json!(1), &json!(2)), "{r}");
    assert_eq!((case, &r["played"][1]["run"]), (&json!(1), &json!(2)));
    // By its number, where none is called so; an `id` goes first.
    let r = only(&["3", "7", "2"]).unwrap();
    let of = |i: usize| r["played"][i]["case"].clone();
    assert_eq!(
        (r["cases"].clone(), of(0), of(2)),
        (json!(2), json!(2), json!(3))
    );
    let e = only(&["shrt"]).unwrap_err();
    assert!(
        e.contains("no case `shrt`: it has 3,") && e.contains("did you mean `short`"),
        "{e}"
    );
}

const LABELLED: &str = r#"use roles { owner, clerk }
type Message { id: Text  text: Text  kind: Text }
db desk { url: "sqlite:desk.db"  tenant: none
  tool messages(kind: Text) -> List<Message>
    sql "select id, text, kind from messages where kind = {kind} order by id"
    "The messages somebody labelled." }
workflow labelled(kind: Text) -> List<Message> {
  call messages(kind: kind) -> all: List<Message>
  return all
}
workflow echo(text: Text) -> Text { return text }
eval "from the desk" {
  cases from run labelled(kind: "refund") as clerk
  run echo(text: case.text) as owner
  score "refund": result.contains(case.kind)
}
"#;

/// A workflow of the program gives the cases: from a database here, or from
/// whatever service it asks.
#[test]
fn a_workflow_gives_the_cases() {
    let root = scratch("given");
    std::fs::write(root.join("main.leash"), LABELLED).unwrap();
    let db = rusqlite::Connection::open(root.join("desk.db")).unwrap();
    db.execute_batch(
        "create table messages (id text, text text, kind text);
         insert into messages values ('m1', 'a refund, please', 'refund'), ('m2', 'hello', 'other'), ('m3', 'my money', 'refund');",
    )
    .unwrap();
    let p = Program::load(root.join("main.leash").to_str().unwrap()).unwrap();
    let ev = &p.file.evals[0];
    let r = leash::evaluate::run(&p, ev, &Default::default()).unwrap();
    assert_eq!(
        (&r["cases"], &r["scores"][0]["held"]),
        (&json!(2), &json!(1)),
        "{r}"
    );
    assert_eq!(r["played"][1]["id"], "m3");
    // What it gave stays beside the runs, with the journal of how.
    let kept = root.join(".leash/evals/from-the-desk");
    let list = std::fs::read_to_string(kept.join("cases.json")).unwrap();
    let list: Value = serde_json::from_str(&list).unwrap();
    assert_eq!(
        list[0],
        json!({"id": "m1", "text": "a refund, please", "kind": "refund"})
    );
    let first = leash::status(kept.join("cases.jsonl").to_str().unwrap()).unwrap();
    assert_eq!(first["state"], "done", "{first}");

    db.execute_batch("drop table messages").unwrap();
    let e = leash::evaluate::run(&p, ev, &Default::default()).unwrap_err();
    assert!(
        e.starts_with("eval \"from the desk\": the cases `labelled` gives: "),
        "{e}"
    );

    let bad = |from: &str, to: &str, why: &str| {
        let src = LABELLED.replace(from, to);
        assert_ne!(src, LABELLED, "nothing was replaced for {why}");
        refused(&src, why);
    };
    bad(
        "run labelled(",
        "run labeled(",
        "no workflow `labeled` (did you mean `labelled`?)",
    );
    bad("(kind: \"refund\") as", "() as", "`labelled` needs `kind`");
    bad(
        "(kind: \"refund\") as",
        "(kind: 3) as",
        "`labelled(kind: ...)`",
    );
    bad(
        "(kind: \"refund\") as",
        "(kind: case.kind) as",
        "`case` is not known here",
    );
    // What a case holds is known, as it is of any other value.
    bad("text: case.text", "text: case.txt", "`txt`");
    bad(
        "run labelled(kind: \"refund\") as clerk",
        "run echo(text: \"a\")",
        "the cases are a list, `-> List<Case>`, and it gives a Text",
    );
}

/// What a judge says of a run is in the report, with what it took to say it.
#[test]
fn a_report_says_why_and_what_each_score_took() {
    let url = model(vec![mark(8), mark(-1), mark(6)]);
    let src = r#"use roles { owner }
type Mark { mark: Int  why: Text }
agent judge { provider: openai  model: "m"  url: "URL"  tool_calls: json
  price { input: "1.00" output: "5.00" currency: USD } }
workflow graded(answer: Text) -> Mark {
  on fail { retry 2 then notify owner "x" abort }
  task grade -> m: Mark { by: judge  goal: "Grade it"  reads: [answer]  ensure m.mark >= 0 }
  return m
}
workflow echo(text: Text) -> Text { return text }
eval "why" {
  cases [ { id: "=a", text: "ab" }, { id: "b, c", text: "abcd" } ]
  run echo(text: case.text) as owner
  run graded(answer: result) -> grade
  score "good": grade.mark at least 8 because grade.why
  score "long": result.len >= 3
}
"#
    .replace("URL", &url);
    let p = accepted(&src);
    let r = play(&p, "why");
    let second = &r["played"][1];
    assert_eq!(second["because"], json!({"good": "so"}), "{r}");
    assert_eq!(second["missed"], json!([{"score": "good", "why": "6: so"}]));
    let took = &second["measures"]["grade"];
    assert_eq!(took["cost"]["model_turns"], 2);
    assert_eq!(took["cost"]["failed_tries"], 1);
    assert_eq!(took["cost"]["input_tokens"], 200);
    assert!(took["journal"]
        .as_str()
        .unwrap()
        .ends_with("case2-run1.grade.jsonl"));
    assert_eq!(r["scores"][0]["reads"], json!(["grade"]));
    assert_eq!(r["scores"][1]["reads"], json!([]));
    let text = leash::evaluate::text(&r);
    assert!(
        text.contains("case 2 (b, c) run 1: \"good\" (6: so)"),
        "{text}"
    );

    let table = leash::evaluate::table(&[r]);
    let rows: Vec<&str> = table.lines().collect();
    assert_eq!(rows.len(), 5, "{table}");
    assert!(rows[0]
        .starts_with("eval,agent,case,id,run,state,score,value,held,why,seconds,model_turns,"));
    // A name that a spreadsheet would work out is shown to it as a text.
    assert!(
        rows[1].starts_with("why,,1,'=a,1,done,good,8.0,true,so,"),
        "{table}"
    );
    assert!(
        rows[2].starts_with("why,,1,'=a,1,done,long,false,false,,,,,,,,"),
        "{table}"
    );
    assert!(
        rows[3].starts_with("why,,2,\"b, c\",1,done,good,6.0,false,6: so,"),
        "{table}"
    );
    assert!(rows[3].contains(",2,200,20,0.000300 USD,1,"), "{table}");

    refused(
        &src.replace("because grade.why", "because grade.mark"),
        "score \"good\": `because` says why in words, and this is an Int",
    );
}

/// `concurrent: 2`: however many runs are played side by side, and whatever
/// each does side by side, no more requests are under way at once.
#[test]
fn an_agent_is_asked_so_many_things_at_once() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let on = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/v1", on.local_addr().unwrap().port());
    let (n, m) = (now.clone(), most.clone());
    std::thread::spawn(move || {
        for stream in on.incoming().flatten() {
            let (now, most) = (n.clone(), m.clone());
            std::thread::spawn(move || {
                let mut reader = BufReader::new(&stream);
                let (mut long, mut line) = (0, String::new());
                while reader.read_line(&mut line).unwrap_or(0) > 0 && !line.trim().is_empty() {
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        long = v.trim().parse().unwrap();
                    }
                    line.clear();
                }
                let _ = reader.read_exact(&mut vec![0u8; long]);
                most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(40));
                now.fetch_sub(1, Ordering::SeqCst);
                let reply = json!({"choices": [{"message": {"role": "assistant", "content": mark(8).to_string()}}],
                    "usage": {"prompt_tokens": 1, "completion_tokens": 1}})
                .to_string();
                let _ = write!(&stream, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len());
            });
        }
    });
    let src = |setting: &str| {
        format!(
            r#"use roles {{ owner }}
type Mark {{ mark: Int  why: Text }}
agent judge {{ provider: openai  model: "m"  url: "{url}"  tool_calls: json  {setting} }}
workflow graded(answer: Text) -> Number {{
  on fail {{ notify owner "x" abort }}
  let marks = for i in range(1, 3) parallel 3 {{
    task grade -> m: Mark {{ by: judge  goal: "Grade it"  reads: [answer]  ensure m.mark >= 0 }}
    yield m.mark
  }}
  return marks.average ?? 0
}}
workflow echo(text: Text) -> Text {{ return text }}
eval "many" {{
  cases [ {{ text: "a" }}, {{ text: "b" }}, {{ text: "c" }}, {{ text: "d" }} ]
  run echo(text: case.text) as owner
  run graded(answer: result) -> grade
  score "good": grade at least 8
}}
"#
        )
    };
    let played = |setting: &str| {
        most.store(0, Ordering::SeqCst);
        let p = accepted(&src(setting));
        let opts = leash::evaluate::Options {
            dir: Some(scratch("many")),
            parallel: 4,
            ..Default::default()
        };
        let r = leash::evaluate::run(&p, &p.file.evals[0], &opts).unwrap();
        assert_eq!(
            (&r["met"], &r["measured"]["model_turns"]),
            (&json!(true), &json!(12)),
            "{r}"
        );
        (most.load(Ordering::SeqCst), r)
    };
    let (at_once, _) = played("");
    assert!(at_once > 2, "{at_once}");
    let (at_once, r) = played("concurrent: 2");
    assert_eq!(at_once, 2);
    // Its turn is waited for apart: the model is not said to be slow.
    let ms = r["measured"]["model_ms"].as_i64().unwrap();
    assert!((12 * 40..12 * 40 * 3).contains(&ms), "{ms}");

    refused(
        &src("concurrent: 0"),
        "`concurrent` is how many requests to its model may be under way at once",
    );
    refused(
        &src("max_concurrency: 2"),
        "is `concurrent: 4`, not `max_concurrency`",
    );
}
