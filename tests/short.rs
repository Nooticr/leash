//! The simple case is short, and large texts have a place. Three calls in
//! a row are a few lines; a prompt of twenty lines is a text between three
//! quotes or a file with places for values; a long text is read in pieces
//! and held to its headings; and what an agent is sent is shown on request.

use leash::Program;

fn program(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")))
}

fn refused(src: &str, why: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(e) => assert!(e.iter().any(|m| m.contains(why)), "{e:?}"),
    }
}

/// A folder of its own for a program on disk.
fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-short-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn leash(args: &[&str]) -> (Option<i32>, String) {
    let o = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .output()
        .unwrap();
    (
        o.status.code(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        ),
    )
}

const CHAIN: &str = r#"
agent a { provider: anthropic model: "m" key: K }

main(report: Text = "Revenue grew 45%, churn fell to 5%.") {
  let numbers = task "Extract only the numerical values and their metrics from: {report}"
  let percent = task "Convert every value to a percentage: {numbers}"
  let sorted  = task "Sort the lines in descending order: {percent}"
  return task "Format as a markdown table: {sorted}"
}
"#;

#[test]
fn four_calls_in_a_row_are_four_lines() {
    let p = program(&format!(
        r#"{CHAIN}
test "t" {{
  run main()
  task numbers returns "45% revenue, 5% churn"
  task percent returns "revenue 45%\nchurn 5%"
  task sorted returns "revenue 45%\nchurn 5%"
  task answer returns "| revenue | 45% |"
  expect done
  expect result == "| revenue | 45% |"
}}"#
    ));
    let r = &p.test()[0];
    assert!(r.failures.is_empty(), "{:?}", r.failures);
    // Each call is a task named after what it makes, done by the
    // program's one agent, and sent the text of the one before.
    let tasks: Vec<&str> = r.said.iter().map(|x| x.task.as_str()).collect();
    assert_eq!(tasks, ["numbers", "percent", "sorted", "answer"]);
    assert!(r.said.iter().all(|x| x.agent == "a"));
    assert!(r.said[1].messages[0].1.contains("45% revenue, 5% churn"));
    // Nothing was asked of them, and the test says so: short to write is
    // not the same as held.
    assert_eq!(r.holes.iter().filter(|h| h.kind == "beside").count(), 4);
}

#[test]
fn a_short_task_takes_a_type_and_checks_when_it_is_given_them() {
    let p = program(
        r#"
agent a { provider: anthropic model: "m" key: K }
type Team = "billing" | "technical"

workflow main(ticket: Text = "I was charged twice.") -> Team {
  let reply = task "Answer this ticket: {ticket}" {
    ensure reply.words >= 3   else "a sentence"
  }
  say reply
  return task "Which team answers this ticket? {ticket}"
}
test "t" {
  run main()
  task reply returns "Sorry." then returns "We are sorry about that."
  task answer returns "billing"
  expect done
  expect result == "billing"
  expect event ensure.failed in reply
}"#,
    );
    let r = &p.test()[0];
    assert!(r.failures.is_empty(), "{:?}", r.failures);
    // The task that is returned hands in what the workflow hands back.
    let shape = r.said.last().unwrap().shape.to_string();
    assert!(
        shape.contains(r#""enum":["billing","technical"]"#),
        "{shape}"
    );
    // With no name to give it, the short form is refused, and says how.
    refused(
        r#"agent a { provider: anthropic model: "m" key: K }
main { task "Say hello" }"#,
        "is given a name by what it makes",
    );
    // Its goal is written once.
    refused(
        r#"agent a { provider: anthropic model: "m" key: K }
main { let x = task "Say hello" { goal: "Say goodbye" } return x }"#,
        "it is not said again inside",
    );
}

#[test]
fn with_nothing_said_a_task_is_tried_three_times_and_one_agent_does_everything() {
    let src = |script: &str, expect: &str| {
        format!(
            r#"
agent a {{ provider: anthropic model: "m" key: K }}
main {{
  let line = task "One line about the sea." {{ ensure line.words <= 5 }}
  return line
}}
test "t" {{
  run main()
  task line {script}
  expect {expect}
}}"#
        )
    };
    let long = r#""one two three four five six seven""#;
    // No `agent:`, no `on fail`, no `ensure` on the workflow, no role: the
    // third attempt is still made, and taken.
    let p = program(&src(
        &format!(r#"returns {long} then returns {long} then returns "The sea is wide.""#),
        "done",
    ));
    assert!(
        p.test()[0].failures.is_empty(),
        "{:?}",
        p.test()[0].failures
    );
    // A fourth is not: the run fails, with the reason.
    let p = program(&src(&format!("returns {long}"), "failed"));
    let r = &p.test()[0];
    assert!(r.failures.is_empty(), "{:?}", r.failures);
    assert_eq!(r.said.len(), 3);
    // Two agents: the program says which one works.
    refused(
        r#"
agent a { provider: anthropic model: "m" key: K }
agent b { provider: anthropic model: "m" key: K }
main { let x = task "Say hello" return x }"#,
        "has no agent",
    );
}

#[test]
fn a_text_of_several_lines_stands_between_three_quotes() {
    let p = program(
        r#"
agent a { provider: anthropic model: "m" key: K }
main(name: Text = "Ana") {
  let note = task """
    Write to {name}.
      - say "welcome"
      - keep the JSON \{"ok": true\} out of it

    One sentence.
    """
  return note
}
test "t" {
  run main()
  task note returns "Welcome, Ana!"
  expect done
}"#,
    );
    let r = &p.test()[0];
    assert!(r.failures.is_empty(), "{:?}", r.failures);
    // The margin its lines share is not part of it, nor the lines the
    // quotes stand on; a quote alone is, and what is deeper stays deeper.
    let sent = &r.said[0].messages[0].1;
    assert!(
        sent.contains(
            "Write to Ana.\n  - say \"welcome\"\n  - keep the JSON {\"ok\": true} out of it\n\nOne sentence."
        ),
        "{sent}"
    );
    // The layout tool leaves it as it is written.
    let dir = folder("block");
    let src =
        "main {\n  let a = \"\"\"\n      deep \"quoted\" {\n    shallow\n    \"\"\"\n  say a\n}\n";
    std::fs::write(dir.join("main.leash"), src).unwrap();
    let (code, said) = leash(&["fmt", dir.to_str().unwrap(), "--check", "yes"]);
    assert_eq!(code, Some(0), "{said}");
    refused(
        "main { say \"\"\"never closed\n }",
        "it is closed with three",
    );
}

/// `leash fmt` of a folder lays out its programs and leaves what is hidden:
/// the versions kept beside runs under way must stay as they were.
#[test]
fn the_layout_tool_leaves_hidden_folders_alone() {
    let dir = folder("hidden");
    let odd = "main {\n      say \"a\"\n}\n";
    for at in ["", "sub", "runs/.versions/v1", "target/x", "node_modules/y"] {
        std::fs::create_dir_all(dir.join(at)).unwrap();
        std::fs::write(dir.join(at).join("main.leash"), odd).unwrap();
    }
    let (code, said) = leash(&["fmt", dir.to_str().unwrap()]);
    assert_eq!(code, Some(0), "{said}");
    let is = |at: &str| std::fs::read_to_string(dir.join(at).join("main.leash")).unwrap();
    for at in ["", "sub"] {
        assert_ne!(is(at), odd, "{at}");
    }
    for at in ["runs/.versions/v1", "target/x", "node_modules/y"] {
        assert_eq!(is(at), odd, "{at}");
    }
}

#[test]
fn a_prompt_kept_in_a_file_is_given_what_it_reads() {
    let dir = folder("brief");
    std::fs::create_dir_all(dir.join("prompts")).unwrap();
    std::fs::write(
        dir.join("prompts/brief.md"),
        "You are the support desk of our company, and you answer for the {team} team.\n\nBegin with \"{team.upper} SUPPORT:\".\nThe JSON \\{\"ok\": true\\} is never part of a reply.\n\nTicket:\n{ticket}\n",
    )
    .unwrap();
    let main = |inputs: &str| {
        format!(
            r#"import "prompts/brief.md" as brief({inputs})

agent a {{ provider: anthropic model: "m" key: K }}

main(ticket: Text = "I was charged twice.") {{
  reply: Text = task answer {{
    goal: brief(ticket, "billing")
    ensure reply.words >= 5
  }}
  return reply
}}

test "t" {{
  run main()
  task answer
    returns "You are the support desk of our company, and you answer for the billing team."
    then returns "BILLING SUPPORT: you were charged twice, and one payment is refunded today."
  expect done
  expect event output.rejected in answer
}}
"#
        )
    };
    let at = dir.join("main.leash");
    std::fs::write(&at, main("ticket: Text, team: Text")).unwrap();
    let p = Program::load(dir.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let r = &p.test()[0];
    // The file's words are the task's: said again, they are refused.
    assert!(r.failures.is_empty(), "{:?}", r.failures);
    let sent = &r.said[0].messages[0].1;
    assert!(
        sent.contains("Begin with \"BILLING SUPPORT:\".\nThe JSON {\"ok\": true} is never part of a reply.\n\nTicket:\nI was charged twice."),
        "{sent}"
    );
    // An input the file never reads is the mistake `str.format` lets by.
    std::fs::write(&at, main("ticket: Text, team: Text, tone: Text")).unwrap();
    let errs = Program::load(dir.to_str().unwrap()).err().unwrap();
    assert!(
        errs[0].contains("`prompts/brief.md` is given `tone` and never reads it"),
        "{errs:?}"
    );
    // A name the file reads and is not given is refused too.
    std::fs::write(&at, main("ticket: Text")).unwrap();
    let errs = Program::load(dir.to_str().unwrap()).err().unwrap();
    assert!(
        errs.iter().any(|e| e.contains("reads `{team}`")),
        "{errs:?}"
    );
}

#[test]
fn a_long_text_is_read_by_its_parts() {
    let p = program(
        r###"
main(doc: Text) -> Text {
  let pieces = doc.pieces(6)
  let sizes = pieces.map(p => p.words).join(",")
  return "{pieces.len} pieces of {sizes} | {doc.paragraphs.len} paragraphs | {doc.headings.join("+")} | {doc.section("risks")} | {doc.section("Plan").words} | [{doc.section("None")}]"
}
test "t" {
  run main(doc: "# Plan\nfirst line here\n\n## Risks\nThe supplier may be late.\n\n## Next steps\none two three four five six seven eight\nlast")
  expect done
  expect result == "6 pieces of 5,2,5,3,6,3 | 3 paragraphs | Plan+Risks+Next steps | The supplier may be late. | 22 | []"
}"###,
    );
    let r = &p.test()[0];
    assert!(r.failures.is_empty(), "{:?}", r.failures);
    // Paragraphs are kept whole while they fit, and nothing is lost.
    let doc = "a b c\n\nd e\n\nf g h i j k l\n\nm";
    let got = leash::expr::pieces(doc, 5);
    assert_eq!(got, ["a b c\n\nd e", "f g h i j", "k l\n\nm"]);
    refused(
        "main(doc: Text) { return doc.pieces(\"six\").first }",
        "the number of words given to `.pieces`",
    );
}

#[test]
fn a_long_text_is_sent_once() {
    let long = (1..=300)
        .map(|i| format!("w{i}"))
        .collect::<Vec<_>>()
        .join(" ");
    let p = program(&format!(
        r#"
agent a {{ provider: anthropic model: "m" key: K }}
main(doc: Text, name: Text = "Ana") {{
  let summary = task "For {{name}}, the three facts that matter in:\n{{doc}}"
  return summary
}}
test "t" {{
  run main(doc: "{long}")
  task summary returns "Three facts."
  expect done
}}"#
    ));
    let r = &p.test()[0];
    assert!(r.failures.is_empty(), "{:?}", r.failures);
    let sent = &r.said[0].messages[0].1;
    assert_eq!(sent.matches("w150 w151").count(), 1, "{sent}");
    assert!(
        sent.contains("(written out in full in your task: 300 words, not said again here)"),
        "{sent}"
    );
    // A short value is given as it always was.
    assert!(sent.contains("\"name\": \"Ana\""), "{sent}");
}

#[test]
fn an_input_is_read_from_a_file() {
    let dir = folder("file");
    std::fs::write(
        dir.join("main.leash"),
        "main(doc: Text) { return \"{doc.words} words: {doc.trim}\" }\n",
    )
    .unwrap();
    std::fs::write(dir.join("notes.md"), "one two\nthree\n").unwrap();
    let at = dir.to_str().unwrap();
    let file = format!("doc=@{}", dir.join("notes.md").display());
    let (code, said) = leash(&["run", at, &file, "--quiet", "yes"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("3 words: one two\nthree"), "{said}");
    // A text that begins with `@` is written with two.
    let (_, said) = leash(&["run", at, "doc=@@ana", "--quiet", "yes"]);
    assert!(said.contains("1 words: @ana"), "{said}");
    let (code, said) = leash(&["run", at, "doc=@nowhere.md", "--quiet", "yes"]);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("`doc=@file` reads a file"), "{said}");
}

#[test]
fn what_an_agent_is_sent_is_shown_word_for_word() {
    let (code, said) = leash(&["explain", "compare/leash/route"]);
    assert_eq!(code, Some(0), "{said}");
    for part in [
        // The task as the engine words it, and the shape it is held to.
        "main/select  (agent desk, attempt 1)",
        "Your task: Which support team should answer this ticket?",
        r#"{"team":{"type":"string","enum":["billing","technical","account","product"]}}"#,
        // The system text the task gives itself.
        "    | You are a billing support specialist.",
        // What a refusal sends back, and only that.
        "main/answer  (agent desk, attempt 2)",
        "  sent again, with this added",
        "    | Your earlier attempts at this task were rejected:",
        "the reply begins with \"Billing Support Response:\"",
    ] {
        assert!(said.contains(part), "{part}\n{said}");
    }
    assert_eq!(said.matches("What you can read:").count(), 2, "{said}");
    let (_, said) = leash(&["explain", "compare/leash/route", "--task", "select"]);
    assert!(!said.contains("main/answer"), "{said}");
}

/// What a type lists is said in words where the model reads its task, for
/// a field as for the result itself. With the list in the shape alone, a
/// small model asked to reason first sorted every ticket to one team.
#[test]
fn what_a_type_lists_is_said_in_words() {
    let (_, said) = leash(&["explain", "compare/leash-short/basic", "--task", "choice"]);
    assert!(
        said.contains("    | - `choice.team` is one of these, written exactly: billing, technical, account, product"),
        "{said}"
    );
    let (_, said) = leash(&["explain", "compare/leash/route", "--task", "select"]);
    assert!(
        said.contains(
            "    | - `team` is one of these, written exactly: billing, technical, account, product"
        ),
        "{said}"
    );
    // A list of records: each item's field.
    let (_, said) = leash(&[
        "explain",
        "compare/leash-short/evaluator",
        "--task",
        "verdict",
    ]);
    assert!(
        said.contains(
            "`verdict.evaluation` is one of these, written exactly: PASS, NEEDS_IMPROVEMENT, FAIL"
        ),
        "{said}"
    );
}

/// What a short program does not say, the engine does by a rule: `leash
/// explain` says each of those rules for the program at hand. Fresh readers
/// of the file alone guessed exactly these.
#[test]
fn what_a_program_leaves_to_the_engine_is_said() {
    let (code, said) = leash(&["explain", "compare/leash-short/basic", "--unsaid", "yes"]);
    assert_eq!(code, Some(0), "{said}");
    for part in [
        "workflow chain: no `agent:` written, its tasks are done by `model`, the program's only agent",
        "    values, percents, sorted, answer",
        "no `ensure` written: any text is accepted, provided something is handed in",
        "no `on fail` written: 3 attempts in all, then the run fails with the last reason and whoever began it is told",
        "a text with nothing in it",
        "up to 3 items at a time; what they yield is kept in the order of the list,",
        "no `ensure` written: any `Choice` is accepted",
    ] {
        assert!(said.contains(part), "{part}\n{said}");
    }
    // Nothing is played: that part needs no test.
    assert!(!said.contains("test \""), "{said}");
    let (_, said) = leash(&[
        "explain",
        "compare/leash-short/evaluator",
        "--unsaid",
        "yes",
    ]);
    assert!(
        said.contains("`verdict` measures the round's work")
            && said.contains("told nothing of the loop"),
        "{said}"
    );
    // What is written is not said again.
    let (_, said) = leash(&["explain", "compare/leash/orchestrator", "--unsaid", "yes"]);
    assert!(!said.contains("no `agent:` written"), "{said}");
    assert!(
        said.contains("when it fails, agent `writer`'s `on fail`: 3 attempts in all, then `owner` is told, then the run fails"),
        "{said}"
    );
    // The whole command begins with it.
    let (_, said) = leash(&["explain", "compare/leash-short/basic"]);
    assert!(
        said.starts_with("what this program leaves to the engine"),
        "{said}"
    );
}

/// A server that answers every request with a reply cut at its limit.
fn cut_server() -> String {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/v1",
        listener.local_addr().unwrap().port()
    );
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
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
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).unwrap();
            let reply = serde_json::json!({
                "choices": [{
                    "message": {"role": "assistant", "content": "{\"report\": \"Once upon a time, in a"},
                    "finish_reason": "length"
                }],
                "usage": {"prompt_tokens": 10, "completion_tokens": 50}
            })
            .to_string();
            let mut out = &stream;
            write!(out, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len()).unwrap();
        }
    });
    url
}

#[test]
fn an_answer_cut_at_the_models_limit_is_said_as_such() {
    let dir = folder("cut");
    let url = cut_server();
    std::fs::write(
        dir.join("main.leash"),
        format!(
            r#"agent writer {{ provider: openai url: "{url}" model: "m" tool_calls: json max_tokens: 50 }}
main {{
  let report = task "A long report on the sea."
  return report
}}
"#
        ),
    )
    .unwrap();
    let (code, said) = leash(&["run", dir.to_str().unwrap()]);
    assert_eq!(code, Some(1), "{said}");
    assert!(
        said.contains("the model's answer was cut at `max_tokens: 50`, before its end: raise `max_tokens` on agent `writer`"),
        "{said}"
    );
}

#[test]
fn the_notebooks_as_published_are_shorter_than_them_and_pass_their_tests() {
    for (name, tests) in [("basic", 3), ("evaluator", 2), ("orchestrator", 1)] {
        let p = Program::load(&format!("compare/leash-short/{name}"))
            .unwrap_or_else(|e| panic!("{name}: {}", e.join("\n")));
        let reports = p.test();
        assert_eq!(reports.len(), tests, "{name}");
        for r in &reports {
            assert!(r.failures.is_empty(), "{name}: {:?}", r.failures);
        }
    }
}

/// In a loop that ends on a verdict, the one who gives the verdict is not
/// asked to make the loop end: that would be asking a judge to say yes. The
/// writer is told the loop, and on the next round the verdict whole.
#[test]
fn a_loop_judged_by_a_task_does_not_ask_its_judge_to_say_yes() {
    let p = Program::load("compare/leash-short/evaluator")
        .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = p.test();
    let said = &reports[0].said;
    let first = |task: &str, round: usize| -> String {
        said.iter()
            .filter(|x| x.task == task)
            .nth(round)
            .map(|x| {
                x.messages
                    .iter()
                    .map(|m| m.1.clone())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_else(|| panic!("no `{task}` in round {round}"))
    };
    for round in 0..2 {
        let judge = first("verdict", round);
        assert!(!judge.contains("repeated until"), "{judge}");
        assert!(!judge.contains("must make this hold"), "{judge}");
    }
    let writer = first("attempt", 0);
    assert!(
        writer.contains("What you hand in is then measured (`verdict`), and this step is repeated until this holds: verdict.evaluation == \"PASS\". This is round 1 of 4."),
        "{writer}"
    );
    let again = first("attempt", 1);
    assert!(again.contains("round 1: class Stack: pass"), "{again}");
    assert!(again.contains("getMin is missing."), "{again}");
}

/// `untold`: what the loop goes on until is no business of its tasks, but
/// for one whose goal asks for it.
#[test]
fn a_loop_that_is_untold_says_nothing_to_its_tasks() {
    let src = |untold: &str, goal: &str| {
        format!(
            r#"
agent small {{ provider: anthropic  model: "claude-haiku-5-5" }}
workflow w() -> Int {{
  agent: small
  done = repeat up to 3 until round == 2 {untold} {{
    task write -> line: Text {{ goal: "{goal}" ensure line.exists }}
    yield line.len
  }}
  return done
}}
test "t" {{
  run w()
  task write returns "a"
  expect result == 1
}}"#
        )
    };
    let told = |untold: &str, goal: &str| -> String {
        let p = Program::parse(&src(untold, goal)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        let r = p.test().remove(0);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        let all = r.said.iter().flat_map(|x| x.messages.iter());
        all.map(|m| m.1.clone()).collect::<Vec<_>>().join("\n")
    };
    assert!(told("", "Write a line.").contains("This is round 2 of 3"));
    let said = told("untold", "Write a line.");
    for part in ["round", "repeated until", "produced"] {
        assert!(!said.contains(part), "{said}");
    }
    assert!(told("untold", "Write a line. {rounds}").contains("This is round 2 of 3"));
}

/// A workflow run by name inside a loop is told of it as the round's own
/// tasks are: not where it answers what somebody just said, measures the
/// round's work, or the loop says `untold`.
#[test]
fn a_workflow_run_in_a_loop_is_told_what_its_tasks_would_be() {
    let played = |src: &str| -> Vec<String> {
        let p = Program::parse(src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
        let r = p.test().remove(0);
        assert!(r.failures.is_empty(), "{:?}\n{src}", r.failures);
        let mut told = vec![];
        for x in &r.said {
            let all = x.messages.iter().map(|m| m.1.clone());
            told.push(all.collect::<Vec<_>>().join("\n"));
        }
        told
    };
    let head = r#"use roles { owner }
agent small { provider: anthropic  model: "claude-haiku-5-5" }
type Heard { text: Text }
signal said: Heard
workflow turn(text: Text) -> Text {
  agent: small
  task answer -> out: Text { goal: "Answer: {text}"  ensure out.words >= 1 }
  return out
}
"#;
    // Two messages, each answered in a round of its own.
    let heard = played(&format!(
        r#"{head}
workflow talk() -> Text {{
  repeat up to 9 until round == 2 {{
    wait for signal said timeout 1h -> m
    run turn(m?.text ?? "nothing") -> out
    say out
  }}
  return "over"
}}
test "t" {{
  run talk()
  signal said(Heard {{ text: "Hello" }})
  signal said(Heard {{ text: "Bye" }})
  task answer returns "Hi."
  expect done
}}"#
    ));
    assert_eq!(heard.len(), 2);
    for words in &heard {
        assert!(!words.contains("repeated until"), "{words}");
    }
    // Another try at the same thing, through a workflow: told, unless the
    // loop says it is not.
    let tried = |untold: &str| {
        played(&format!(
            r#"{head}
workflow write() -> Text {{
  last = repeat up to 9 until round == 2 {untold} {{
    run turn("a slogan") -> out
    yield out
  }}
  return last
}}
test "t" {{
  run write()
  task answer returns "one two three"
  expect done
}}"#
        ))
    };
    assert!(tried("")[1].contains("repeated until"));
    assert!(!tried("untold")[1].contains("repeated until"));
}

#[test]
fn the_two_examples_pass_and_say_what_they_leave_open() {
    let holes = |name: &str| -> Vec<String> {
        let p = Program::load(&format!("examples/{name}"))
            .unwrap_or_else(|e| panic!("{name}: {}", e.join("\n")));
        let reports = p.test();
        assert!(!reports.is_empty(), "{name}");
        let mut open: Vec<String> = vec![];
        for r in &reports {
            assert!(r.failures.is_empty(), "{name}: {:?}", r.failures);
            open.extend(r.holes.iter().filter(|h| !h.judged).map(|h| h.path.clone()));
        }
        open.sort();
        open.dedup();
        open
    };
    // The report holds every text it makes; the chain says which two of
    // its three calls are held to nothing.
    assert_eq!(holes("report"), Vec::<String>::new());
    assert_eq!(holes("chain"), ["main/figures", "main/sorted"]);
}

/// So does one whose verdict is yielded with the work, or reaches the
/// condition through a `let` or an `if`; and one whose own word ends the loop
/// is told that it does, not that it must.
#[test]
fn a_verdict_is_told_nothing_of_the_loop_wherever_it_goes() {
    let told = |steps: &str, until: &str, tests: &str| -> Vec<(String, String)> {
        let named =
            steps.lines().last().unwrap().contains("  yield") || steps.contains("    yield");
        let out = if named { "out = " } else { "" };
        let src = format!(
            r#"
agent small {{ provider: anthropic  model: "claude-haiku-5-5" }}
type Verdict {{ ok: Bool, score: Int, why: Text, gaps: List<Text> }}
type Work {{ text: Text, verdict: Verdict }}
type Step {{ done: Bool, note: Text }}
fn wanted(v: Verdict) -> Text? {{ if v.ok {{ none }} else {{ v.why }} }}
fn good(v: Verdict) -> Bool {{ v.ok }}
workflow w() -> Text {{
  agent: small
  {out}repeat up to 3 until {until} {{
    {steps}
  }}
  return "end"
}}
test "t" {{
  run w()
  {tests}
  expect result == "end"
}}"#
        );
        let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
        let r = p.test().remove(0);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        r.said
            .iter()
            .map(|x| {
                let all: Vec<String> = x.messages.iter().map(|m| m.1.clone()).collect();
                (x.task.clone(), all.join("\n"))
            })
            .collect()
    };
    let write = r#"task write -> draft: Text { goal: "Write."  ensure draft.exists }"#;
    let judge = r#"task judge -> v: Verdict { goal: "Judge {draft}"  ensure v.why.exists }"#;
    let tests = r#"task write returns if round == 1 { "a b c" } else { "d e f" }
  task judge returns if round == 1 { Verdict { ok: false, score: 2, why: "too dull", gaps: ["x"] } } else { Verdict { ok: true, score: 9, why: "fine", gaps: [] } }"#;
    let after = [
        ("v.ok", "yield Work { text: draft, verdict: v }"),
        ("v.ok", ""),
        ("v.score >= 8", "yield Work { text: draft, verdict: v }"),
        ("v.gaps.is_empty", "yield Work { text: draft, verdict: v }"),
        ("good(v)", "yield v"),
        (
            "next == none",
            "let next = wanted(v)  yield \"{draft} {next ?? \"\"}\"",
        ),
        (
            "next == none",
            "let next: Text? = if v.ok && round < 9 { none } else { v.why }  yield next",
        ),
        (
            "over",
            "over = if draft.exists { yield v.ok } else { yield true }  yield v",
        ),
    ];
    for (until, rest) in after {
        let said = told(&format!("{write}\n    {judge}\n    {rest}"), until, tests);
        assert_eq!(said.len(), 4, "{until}");
        for (task, words) in &said {
            if task.starts_with("judge") || task == "v" {
                for part in ["must make this hold", "repeated until", "does make it hold"] {
                    assert!(!words.contains(part), "{until}: {words}");
                }
            } else {
                assert!(words.contains("is then measured (`"), "{until}: {words}");
                assert!(!words.contains("must make this hold"), "{until}: {words}");
            }
        }
        // The writer hears on the next round what was said of the work.
        assert!(said[2].1.contains("too dull"), "{until}: {}", said[2].1);
    }
    // Its own word.
    let step = r#"task step -> s: Step { goal: "Go on."  ensure s.note.exists }"#;
    let said = told(
        step,
        "s.done",
        r#"task step returns if round == 1 { Step { done: false, note: "one" } } else { Step { done: true, note: "two" } }"#,
    );
    for (_, words) in &said {
        assert!(
            words.contains("This step is repeated until this holds: s.done. This is round"),
            "{words}"
        );
        assert!(
            !words.contains("make this hold") && !words.contains("make it hold"),
            "{words}"
        );
    }
    // A figure of the work, worked out from its words, is still to be met.
    let said = told(
        write,
        "draft.words <= 2",
        "task write returns if round == 1 { \"a b c\" } else { \"d e\" }",
    );
    assert!(
        said[1]
            .1
            .contains("Your result must make this hold: draft.words <= 2."),
        "{}",
        said[1].1
    );
    // One that polishes what another wrote is told what the loop waits for.
    let polish = r#"task polish -> last: Text { goal: "Polish {draft}"  ensure last.exists }"#;
    let said = told(
        &format!("{write}\n    {polish}"),
        "last.words <= 2",
        "task write returns if round == 1 { \"a b c\" } else { \"d e f\" }\n  task polish returns if round == 1 { \"a b c\" } else { \"d e\" }",
    );
    let polished: Vec<&String> = said
        .iter()
        .filter(|x| x.0.starts_with("polish"))
        .map(|x| &x.1)
        .collect();
    assert!(
        polished[0].contains("repeated until this holds: last.words <= 2")
            && !polished[0].contains("must make"),
        "{}",
        polished[0]
    );
}
