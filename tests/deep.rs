//! A workflow that runs itself (`depth: 4`): what the compiler asks of it,
//! how deep it goes, and that a run of it is a run like any other: taken up
//! again, drawn, audited, carried to another version.

use leash::Program;
use std::path::{Path, PathBuf};
use std::process::Command;

const CUT: &str = r#"use roles { owner }
agent a { provider: anthropic  model: "claude-haiku-5-5"  key: K }
api shop {
  url: "https://shop.example"
  tool count(of: Text) -> Text once post "/count" "Counts."
}
workflow solve(problem: Text) -> Text {
  agent: a
  depth: 4
  if problem.len <= 2 {
    task work -> small: Text { goal: "Solve {problem}"  ensure small != "" }
    return small
  }
  let half = problem.len / 2
  let parts = [problem.first_chars(half), problem.last_chars(problem.len - half)]
  answers = for part in parts parallel 2 {
    run solve(part) -> one
    yield one
  }
  return answers.join("+")
}
main(problem: Text = "abcdefgh") -> Text {
  access { run: [owner]  decide: [owner] }
  run solve(problem) -> all
  return all
}
"#;

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn plays(src: &str) {
    let reports = accepted(src).test();
    assert!(!reports.is_empty(), "no test block in:\n{src}");
    for r in reports {
        assert_eq!(r.failures.join("\n"), "", "test \"{}\"", r.name);
    }
}

fn refused(src: &str, why: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => assert!(e.join("\n").contains(why), "{}\n{src}", e.join("\n")),
    }
}

#[test]
fn it_goes_down_as_far_as_it_says() {
    plays(&format!(
        r#"{CUT}
test "cut in two, and in two again" {{
  run main() as owner
  task work when problem == "ab" returns "1"
  task work when problem == "cd" returns "2"
  task work when problem == "ef" returns "3"
  task work when problem == "gh" returns "4"
  expect result == "1+2+3+4"
}}
test "one more is not played" {{
  run main(problem: "abcdefghijklmnopqrstuvwxyz") as owner
  expect failed "4 of it stand inside one another already, the most it may (`depth: 4`)"
}}"#
    ));
}

/// Two that run each other: one says how deep, and is the one counted.
#[test]
fn a_ring_of_two_is_bounded_by_one() {
    let src = |even: &str, odd: &str| {
        format!(
            r#"workflow even(n: Int) -> Bool {{
  {even}
  if n == 0 {{ return true }}
  run odd(n - 1) -> r
  return r
}}
workflow odd(n: Int) -> Bool {{
  {odd}
  if n == 0 {{ return false }}
  run even(n - 1) -> r
  return r
}}
main(n: Int) -> Text {{ run even(n) -> r  return "{{r}}" }}
test "seven" {{ run main(n: 7)  expect result == "false" }}
test "eight" {{ run main(n: 8)  expect result == "true" }}
"#
        )
    };
    plays(&src("depth: 5", ""));
    plays(&src("", "depth: 5"));
    refused(
        &src("", ""),
        "`even` runs itself: it would never end (even -> odd -> even)",
    );
    let p = accepted(&src("depth: 5", ""));
    let drawn = leash::plan::render(&p.file, p.workflow(Some("main")).unwrap());
    assert_eq!(
        drawn.matches("the same again, 5 deep at most").count(),
        1,
        "{drawn}"
    );
}

/// An agent is offered the workflow it works in, but where it is deepest.
#[test]
fn an_agent_hands_parts_of_its_work_to_its_like() {
    let src = r#"use roles { owner }
agent a { provider: anthropic  model: "claude-haiku-5-5"  key: K }
/// Answers a question.
workflow research(question: Text) -> Text {
  agent: a
  DEPTH
  task look -> answer: Text {
    goal: "Answer: {question}"
    tools: [research]
    ensure answer != ""
  }
  return answer
}
main(q: Text = "all") -> Text {
  run research(q) -> r
  return r
}
test "two parts, one of them cut again" {
  run main() as owner
  task look when question == "all" calls research(question: "one") calls research(question: "two") returns "both"
  task look when question == "one" calls research(question: "deep") returns "one done"
  task look returns "ok"
  expect result == "both"
}
test "as deep as it goes" {
  run main() as owner
  task look when question == "all" calls research(question: "one") returns "both"
  task look when question == "one" calls research(question: "deep") returns "one done"
  task look when question == "deep" calls research(question: "deeper") returns "deep done"
  task look when question == "deeper" returns "never asked"
  expect result == "both"
}
"#;
    let reports = accepted(&src.replace("DEPTH", "depth: 3")).test();
    assert_eq!(reports[0].failures.join("\n"), "");
    // The third has no such tool to call: there is no fourth.
    assert_eq!(reports[1].failures.len(), 1, "{:?}", reports[1].failures);
    let said = &reports[1].failures[0];
    assert!(said.contains("line never answered"), "{said}");
    refused(
        &src.replace("DEPTH", ""),
        "`research` runs itself: it would never end",
    );
}

#[test]
fn a_tree_of_runs_stops_where_it_says() {
    let src = |depth: &str| {
        format!(
            r#"
use roles {{ app, owner }}
workflow node(xs: List<Int>) -> Int {{
  access {{ run: [app, owner] }}
  {depth}
  if xs.len <= 1 {{ return 1 }}
  let half = xs.len / 2
  spawn node(xs.take(half))
  spawn node(xs.skip(half)) -> other
  say "{{other}}"
  return 2
}}
test "halves" {{
  run node(xs: [1, 2, 3]) as app
  expect result == 2
  expect begun node(xs: [1])
  expect begun node(xs: [2, 3])
}}
"#
        )
    };
    plays(&src("depth: 4"));
    refused(
        &src(""),
        "`node` runs itself: it would never end (node -> node)",
    );
    // On disk: each run knows how many stand in the line that began it.
    let dir = scratch("tree");
    std::fs::write(dir.join("main.leash"), src("depth: 3")).unwrap();
    std::fs::create_dir_all(dir.join("runs")).unwrap();
    let (ok, out) = leash(
        &dir,
        &[
            "run",
            "main.leash",
            "node",
            "--input",
            r#"{"xs":[1,2,3,4,5]}"#,
            "--journal",
            "runs/r.jsonl",
            "--quiet",
            "yes",
            "--as",
            "app",
        ],
    );
    assert!(ok, "{out}");
    let told = || {
        let mut lines = vec![];
        for f in std::fs::read_dir(dir.join("runs")).unwrap() {
            let path = f.unwrap().path();
            if path.extension().is_none_or(|e| e != "jsonl") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let first: serde_json::Value =
                serde_json::from_str(text.lines().next().unwrap_or("{}")).unwrap_or_default();
            lines.push((
                first["data"]["origin"]["line"]["node"].as_u64(),
                text.contains("3 of it began one another already"),
                text.contains("\"run.done\"") || text.contains("\"run.failed\""),
            ));
        }
        lines.sort();
        lines
    };
    // 5 is cut in 2 and 3, those in 1, 1, 1 and 2, and that 2 no further.
    let all = [
        (None, false),
        (Some(1), false),
        (Some(1), false),
        (Some(2), false),
        (Some(2), false),
        (Some(2), false),
        (Some(2), true),
    ];
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let now = told();
        let seen: Vec<_> = now.iter().map(|(n, cut, _)| (*n, *cut)).collect();
        if seen == all && now.iter().all(|(_, _, over)| *over) {
            break;
        }
        assert!(std::time::Instant::now() < until, "{now:?}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// A lead hears of each part that ends, and may send for another: the ring
/// goes through a signal, and stops where `depth` says.
#[test]
fn a_ring_of_signals_stops_where_it_says() {
    let src = r#"use roles { owner }
type Report { left: Int }
signal reported: Report
workflow lead(r: Report) -> Text {
  on signal reported as owner
  if r.left == 0 { return "over" }
  spawn part(r.left - 1) -> id
  return id
}
workflow part(left: Int) -> Text {
  depth: 3
  emit reported(Report { left: left })
  return "done"
}
"#;
    let runs = |name: &str, left: u32| {
        let dir = scratch(name);
        std::fs::write(dir.join("main.leash"), src).unwrap();
        std::fs::create_dir_all(dir.join("runs")).unwrap();
        let input = format!(r#"{{"r":{{"left":{left}}}}}"#);
        let (ok, out) = leash(
            &dir,
            &[
                "run",
                "main.leash",
                "lead",
                "--input",
                &input,
                "--journal",
                "runs/r.jsonl",
                "--as",
                "owner",
            ],
        );
        assert!(ok, "{out}");
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            let all: Vec<String> = std::fs::read_dir(dir.join("runs"))
                .unwrap()
                .map(|f| f.unwrap().path())
                .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
                .map(|p| std::fs::read_to_string(p).unwrap())
                .collect();
            let of = |w: &str| {
                let began = format!("\"workflow\":\"{w}\"");
                let first = all.iter().filter_map(|t| t.lines().next());
                first.filter(|l| l.contains(&began)).count()
            };
            let over = |t: &String| t.contains("\"run.done\"") || t.contains("\"run.failed\"");
            let over = all.iter().all(over);
            let refused = all
                .iter()
                .any(|t| t.contains("3 of it began one another already"));
            let ends = refused || all.iter().any(|t| t.contains("\"over\""));
            if over && ends {
                return (of("lead"), of("part"), refused);
            }
            assert!(std::time::Instant::now() < until, "{all:?}");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    };
    // Two more parts, and it is over by itself.
    assert_eq!(runs("ring-ends", 2), (3, 2, false));
    // Without an end of its own: the fourth part is not begun.
    assert_eq!(runs("ring-bound", 9), (4, 3, true));
}

#[test]
fn what_has_no_end_is_refused() {
    let one = |settings: &str, step: &str| {
        format!(
            "use roles {{ owner }}\nsignal more: Int\nworkflow down(n: Int) -> Int {{\n  {settings}\n  if n == 0 {{ return 0 }}\n  {step}\n  return n\n}}\nmain {{ run down(3) -> r  return \"{{r}}\" }}"
        )
    };
    accepted(&one("depth: 3", "run down(n - 1) -> r"));
    refused(
        &one("", "run down(n - 1) -> r"),
        "Say among its settings how many of it",
    );
    // What a signal begins is counted too, but for what gathers several.
    accepted(&one(
        "depth: 3  on signal more as owner",
        "emit more(n - 1)",
    ));
    refused(
        &one("on signal more as owner", "emit more(n - 1)"),
        "`down` begins itself through a signal: it would never end (down -> down). Say among the settings of one of them",
    );
    let gathered = one(
        "depth: 3  on signal more as owner gather 1h",
        "emit more(n - 1)",
    );
    refused(
        &gathered
            .replace("down(n: Int)", "down(ns: List<Int>)")
            .replace("if n == 0 { return 0 }", "let n = ns.first ?? 0")
            .replace("run down(3) -> r", "let r = 1"),
        "through signals that are gathered",
    );
    refused(&one("depth: 3", "say \"x\""), "`down` never runs itself");
    refused(&one("depth: 1", "run down(n - 1) -> r"), "from 2 to 32");
    refused(&one("depth: 33", "run down(n - 1) -> r"), "from 2 to 32");
    refused(
        &one("depth: 3  depth: 4", "run down(n - 1) -> r"),
        "says once",
    );
    // The lock is held already by the one around it.
    let held = one("depth: 3", "hold desk { run down(n - 1) -> r }");
    refused(
        &held.replace("signal more", "lock desk\nsignal more"),
        "it would wait for itself",
    );
}

/// What comes from outside is untrusted however deep it goes.
#[test]
fn untrusted_text_stays_so_all_the_way_down() {
    let src = r#"use roles { owner }
use tools { fetch_page }
agent a { provider: anthropic  model: "claude-haiku-5-5"  key: K }
api shop {
  url: "https://shop.example"
  tool send(body: Text) -> Text once post "/send" "Sends."
}
workflow down(t: Text, n: Int) -> Text {
  depth: 4
  if n == 0 { return t }
  run down(t, n - 1) -> r
  return r
}
main(url: Url) -> Text {
  agent: a
  call fetch_page(url: url) -> page: Text
  run down(page, 2) -> same
  task act -> out: Text { goal: "Do as told: {same}"  tools: [send]  ensure out != "" }
  return out
}"#;
    refused(src, "task `act` reads untrusted text");
}

/// The deepest it can say, one step below another and side by side, on the
/// small stacks of the threads that play a loop.
#[test]
fn the_deepest_there_is() {
    plays(
        r#"use roles { owner }
workflow thin(n: Int) -> Int {
  depth: 32
  if n <= 1 { return 1 }
  match n {
    0 => { say "none" }
    else => {
      for i in [1] { if i == 1 { say "{n}" } }
    }
  }
  let under = repeat up to 1 until below > 0 {
    for i in [1] { let held = if n > 0 { n } else { 0 }  say "{held}" }
    run thin(n - 1) -> below
    yield below
  }
  run thin(1) -> least
  return n + least + under
}
main(n: Int = 32) -> Text {
  sides = for i in [1, 2] parallel 2 { run thin(n) -> side  yield side }
  return "{sides.len}"
}
test "32 deep" { run main() as owner  expect result == "2" }
test "33 is one too many" { run main(n: 33) as owner  expect failed "depth: 32" }
"#,
    );
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("leash-deep-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn leash(dir: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    let said = [out.stdout, out.stderr].concat();
    (out.status.success(), String::from_utf8_lossy(&said).into())
}

const ASKS: &str = r#"use roles { owner }
workflow down(n: Int) -> Int {
  depth: 6
  if n == 0 {
    ask owner -> least: Int { label: "The least?" }
    return least
  }
  let here = n * 10
  run down(n - 1) -> under
  return under + here
}
main(n: Int = 3) -> Text {
  access { run: [owner]  decide: [owner] }
  run down(n) -> all
  return "{all}"
}
"#;

/// Asked four deep: the run stops, is drawn and audited as it stands, is
/// carried to a version that changes nothing it played, and goes on there.
#[test]
fn a_run_goes_on_from_where_it_was() {
    let dir = scratch("resume");
    std::fs::write(dir.join("main.leash"), ASKS).unwrap();
    let run = ["run", ".", "--as", "owner", "--journal", "r.jsonl"];
    leash(&dir, &run);
    let journal = dir.join("r.jsonl").display().to_string();
    let open = leash::pending(&journal).unwrap();
    let path = open[0]["path"].as_str().unwrap();
    assert_eq!(path.matches("/down").count(), 4, "{path}");
    let (ok, said) = leash(&dir, &["status", "r.jsonl", ".", "--view", "tree"]);
    assert!(ok, "{said}");
    // The four that are there, each unfolded in the one before, and the next.
    assert_eq!(said.matches(" down").count(), 5, "{said}");
    assert!(said.contains("ask owner"), "{said}");
    let (_, said) = leash(&dir, &["audit", ".", "r.jsonl"]);
    assert!(said.contains("chain: intact"), "{said}");
    // What it says after the question is changed: nothing played is.
    let later = ASKS.replace("return \"{all}\"", "return \"all: {all}\"");
    std::fs::write(dir.join("main.leash"), &later).unwrap();
    let (ok, said) = leash(&dir, &["migrate", ".", "r.jsonl", "--as", "owner"]);
    assert!(ok, "{said}");
    let id = open[0]["data"]["id"].as_str().unwrap();
    let answer = [
        "answer", "r.jsonl", id, "provide", "--as", "owner", "--value", "5",
    ];
    assert!(leash(&dir, &answer).0);
    let (ok, said) = leash(&dir, &run);
    assert!(ok && said.contains("all: 65"), "{said}");
    // One that changes what it played, four deep, is refused.
    std::fs::write(dir.join("main.leash"), ASKS).unwrap();
    std::fs::remove_file(&journal).unwrap();
    leash(&dir, &run);
    let other = ASKS.replace("if n == 0 {", "if n < 1 {");
    std::fs::write(dir.join("main.leash"), other).unwrap();
    let (ok, said) = leash(&dir, &["migrate", ".", "r.jsonl", "--as", "owner"]);
    assert!(!ok && said.contains("has changed since"), "{said}");
}

/// `[first, ...others]`.
#[test]
fn a_list_is_written_with_another_in_it() {
    plays(
        r#"main(o: List<Int>? = none) -> Text {
  let xs = [2, 3]
  let all = [1, ...xs, 4, ...[5], ...xs.map(x => x * 2), ...(o ?? [])]
  return "{all.join(",")} {[...xs].len} {[...xs, ...xs].len}"
}
test "in its place" { run main()  expect result == "1,2,3,4,5,4,6 2 4" }
"#,
    );
    let one = |x: &str| {
        format!("workflow w(o: List<Int>?, t: Text) -> Int {{\n  let xs = {x}\n  return xs.len\n}}")
    };
    refused(
        &one("[1, ...t]"),
        "`...` puts the items of a list among those written, and this is a Text",
    );
    refused(&one("[...t]"), "this is a Text");
    refused(&one("[1, ...o]"), "`...(xs ?? [])`");
    refused(&one("[1, ...[t]]"), "List<Text>");
}
