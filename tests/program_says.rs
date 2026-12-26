//! What a program, a workflow and a task say of themselves (`program`,
//! `version:`, `tags:`, `metadata:`): where it is kept, where it is shown, and
//! that it changes nothing of a run.

use leash::Program;
use serde_json::{json, Value};
use std::process::{Command, Stdio};

const SRC: &str = r#"
program shop.orders {
  version:  "1.4.0"
  title:    "Orders of the shop"
  tags:     ["orders", "eu"]
  metadata: { team: "payments", desk: 12, "on call": true }
}
use roles { owner }
workflow refund(order: Text) -> Text {
  version: "2.0.0-beta.1"
  tags: ["money", "eu"]
  metadata: { team: "refunds" }
  access { run: [owner] }
  return order
}
workflow look() -> Text { access { run: [owner] }  return "ok" }
"#;

#[test]
fn a_run_keeps_what_its_program_and_workflow_say() {
    let d = std::env::temp_dir().join(format!("leash-program-says-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), SRC).unwrap();
    let leash = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_leash"))
            .args(args)
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(o.status.success(), "{o:?}");
        String::from_utf8(o.stdout).unwrap()
    };
    for (wf, input) in [("refund", r#"{"order":"A7"}"#), ("look", "{}")] {
        let args = [
            "run",
            "main.leash",
            wf,
            "--as",
            "owner",
            "--input",
            input,
            "--runs",
            "runs",
        ];
        leash(&args);
    }
    let listed = |tag: &str| -> Vec<Value> {
        let said = leash(&["runs", "runs", "--tag", tag, "--json", "yes"]);
        let said: Value = serde_json::from_str(&said).unwrap();
        said["runs"].as_array().unwrap().clone()
    };
    assert_eq!(listed("eu").len(), 2);
    assert_eq!(listed("nope").len(), 0);
    let one = listed("money");
    assert_eq!(one.len(), 1);
    assert_eq!(
        one[0]["marks"],
        json!({"program": "shop.orders", "version": "2.0.0-beta.1", "tags": ["orders", "eu", "money"],
            "metadata": {"team": "refunds", "desk": 12, "on call": true}})
    );
    let trace = leash(&["trace", one[0]["journal"].as_str().unwrap()]);
    for word in [
        "leash.program.version",
        "2.0.0-beta.1",
        "leash.tags",
        "leash.metadata.team",
    ] {
        assert!(trace.contains(word), "{word}: {trace}");
    }
}

#[test]
fn it_is_not_in_the_plan_and_others_are_told_the_version_only() {
    let plan = |src: &str| Program::parse(src).unwrap().plan;
    let next = SRC
        .replace("1.4.0", "1.5.0")
        .replace("payments", "money")
        .replace("\"eu\"", "\"us\"");
    assert_eq!(plan(SRC), plan(&next));
    // Nor is it there at all: a program that begins to say it keeps its runs.
    let steps = |p: &Program| {
        let wf = p.file.workflow("refund").unwrap();
        (wf.def, wf.frame)
    };
    let mut bare: Vec<&str> = SRC.lines().collect();
    let from = bare.iter().position(|l| l.starts_with("program")).unwrap();
    bare.drain(from..from + 6);
    bare.retain(|l| {
        !["version:", "tags:", "metadata:"]
            .iter()
            .any(|w| l.trim().starts_with(w))
    });
    let bare = bare.join("\n");
    assert!(!bare.contains("team"), "{bare}");
    assert_eq!(plan(SRC), plan(&bare));
    let (a, b) = (Program::parse(SRC).unwrap(), Program::parse(&bare).unwrap());
    assert_eq!(steps(&a), steps(&b));
    // A field of a record by one of those names is what the program does.
    let with = |tag: &str| {
        format!(
            "type T {{ tags: List<Text> }}\nmain() -> T {{ tags: [\"a\"] return T {{ tags: [\"{tag}\"] }} }}\n"
        )
    };
    assert_ne!(plan(&with("x")), plan(&with("y")));
    // On one line with it, too.
    let line = |field: &str, own: &str| {
        format!(
            "type T {{ tags: List<Text> }}\nmain() -> T {{ let t = T {{ tags: [\"{field}\"] }} tags: [\"{own}\"] return t }}\n"
        )
    };
    assert_eq!(plan(&line("x", "a")), plan(&line("x", "b")));
    assert_ne!(plan(&line("x", "a")), plan(&line("y", "a")));
    let p = Program::parse(SRC).unwrap();
    let says = leash::marks::program(&p.file);
    let hello = leash::mcp::greeted("folder", &says, &json!({"protocolVersion": "2025-06-18"}));
    assert_eq!(hello["serverInfo"]["name"], "shop.orders");
    assert_eq!(hello["serverInfo"]["version"], "1.4.0");
    assert_eq!(hello["serverInfo"]["title"], "Orders of the shop");
    assert!(!hello.to_string().contains("payments"));
}

#[test]
fn what_is_no_version_no_tag_and_no_fact_is_refused() {
    for (line, why) in [
        ("version: \"1.4\"", "a version is three numbers"),
        ("version: \"01.4.0\"", "a version is three numbers"),
        ("version: \"1.4.0\" version: \"1.4.1\"", "is said twice"),
        ("tags: [\"eu\", \"eu\"]", "said once"),
        ("metadata: { team: owner }", "written out"),
        (
            "metadata: { team: { of: owner } }",
            "`metadata: { team.of: ... }`",
        ),
        ("metadata: { a: { b: 1, b: 2 } }", "says `a.b` twice"),
        ("tags: { eu: [1] }", "is a word, a number"),
        ("tags: { \"a=b\": 1 }", "a key without `=`"),
        ("leash: \"two\"", "is one number to three"),
        ("leash: \"2.8\" leash: \"2.8\"", "is said twice"),
        ("metadata: { a: 1, a: 2 }", "says `a` twice"),
        ("colour: \"red\"", "a `program` says"),
    ] {
        let src = format!("program x {{ {line} }}\nmain() {{ return \"a\" }}\n");
        let errs = Program::parse(&src).err().unwrap_or_default().join("\n");
        assert!(errs.contains(why), "{line}: {errs}");
    }
    let twice = "program a { }\nprogram b { }\nmain() { return \"a\" }\n";
    let errs = Program::parse(twice).err().unwrap_or_default().join("\n");
    assert!(errs.contains("says once what it is"), "{errs}");
}

/// What it keeps may be a map of maps, a list, a number that is not whole;
/// a tag may have a key, and a workflow's stands in the place of the
/// program's with the same one.
const KEYED: &str = r#"
program shop.orders {
  leash:    "2.8"
  version:  "1.4.0"
  tags:     { region: "eu", desk: 12, live: true }
  metadata: { team: "payments", contacts: ["ana", "bo"], price: { eur: 1.5, was: -2 }, note: none }
}
use roles { owner }
tools box { tool count(what: Text) -> Int reads "Counts." }
workflow part(x: Text) -> Text { return "{x}!" }
workflow refund(order: Text) -> Text {
  version: "2.0.0"
  tags: { region: "us" }
  metadata: { team: "refunds" }
  let me = this_run()
  call count(what: order) -> n: Int { metadata: { cost: "care", desk: { floor: 2 } } }
  call count(what: order) -> m: Int { within: 5s  metadata: { why: "again" }  on fail transient { retry 2 } }
  run part("a") -> p { metadata: { stage: 2 } }
  run part("b") -> q { within: 5m  metadata: { stage: 3 }  on fail { skip } }
  say "{me.program ?? "-"} {me.version ?? "-"} {me.workflow} {me.tags.join(" ")} {me.metadata.get("price")?.get("eur") ?? "-"} {n} {m} {p} {q ?? "-"}"
  return me.id
}
test "a run knows itself" {
  tool count returns 3
  run refund(order: "A7") as owner
  expect said "shop.orders 2.0.0 refund desk=12 live=true region=us 1.5 3 3 a! b!"
}
test "as a test says it" {
  given me = ThisRun { id: "r1", workflow: "w", started: "2027-01-01T00:00:00Z", program: none, version: none, tags: [], metadata: "[]".parse_json, plan: "p", leash: "2" }
  tool count returns 3
  run refund(order: "A7") as owner
  expect result == "r1"
  expect said "- - w  -"
}
"#;

#[test]
fn a_step_says_what_it_is_for_and_a_run_knows_itself() {
    let src = KEYED.replace("metadata: \"[]\".parse_json", "metadata: [].to_json");
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("{e:?}"));
    for r in p.test() {
        assert!(r.failures.is_empty(), "{:?}", r.failures);
    }
    // None of it is in the plan, the braces that hold nothing else with it.
    let mut bare = src.clone();
    for said in [
        " { metadata: { cost: \"care\", desk: { floor: 2 } } }",
        "  metadata: { why: \"again\" }",
        " { metadata: { stage: 2 } }",
        "  metadata: { stage: 3 }",
        "  leash:    \"2.8\"\n",
        "  tags: { region: \"us\" }\n",
        "  metadata: { team: \"refunds\" }\n",
    ] {
        assert!(bare.contains(said), "{said}");
        bare = bare.replacen(said, "", 1);
    }
    let bare = Program::parse(&bare).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(p.plan, bare.plan);
    let def = |p: &Program| p.file.workflow("refund").unwrap().def;
    assert_eq!(def(&p), def(&bare));
}

#[test]
fn a_tag_with_a_key_is_found_by_either() {
    let marks = json!({"tags": ["orders", "region=us"]});
    for (tag, there) in [
        ("orders", true),
        ("region", true),
        ("region=us", true),
        ("region=eu", false),
        ("us", false),
        ("reg", false),
    ] {
        assert_eq!(leash::marks::tagged(&marks, tag), there, "{tag}");
    }
}

#[test]
fn a_trace_has_what_a_step_says_of_itself() {
    let p = Program::parse(&KEYED.replace("metadata: \"[]\".parse_json", "metadata: [].to_json"));
    let p = p.unwrap_or_else(|e| panic!("{e:?}"));
    let told = p.test();
    let trace = leash::trace::otlp(&told[0].journal, "t")
        .unwrap()
        .to_string();
    for word in [
        "leash.metadata.cost",
        "leash.metadata.desk.floor",
        "leash.metadata.why",
        "leash.metadata.stage",
        "leash.metadata.price.eur",
    ] {
        assert!(trace.contains(word), "{word}: {trace}");
    }
}

/// A program written for a later Leash says so, and nothing is said of what
/// this one cannot read of it.
#[test]
fn a_program_says_which_leash_it_is_written_for() {
    let mine = env!("CARGO_PKG_VERSION");
    let first: u64 = mine.split('.').next().unwrap().parse().unwrap();
    let with = |v: &str, rest: &str| {
        let src = format!("program a {{\n  leash: \"{v}\"\n}}\nmain() {{ return \"a\" }}\n{rest}");
        Program::parse(&src).err().unwrap_or_default()
    };
    for v in [mine.to_string(), format!("{first}"), format!("{first}.0")] {
        assert_eq!(with(&v, ""), Vec::<String>::new(), "{v}");
    }
    let later = format!("{first}.999");
    for rest in [
        "",
        "teleport home { at: 5 }\n",
        "main() { \u{b7}\u{b7} \"\n",
    ] {
        let errs = with(&later, rest);
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert!(errs[0].starts_with("line 2: "), "{errs:?}");
        assert!(
            errs[0].contains(&format!("is written for Leash {later} or later"))
                && errs[0].contains(&format!("this is Leash {mine}")),
            "{errs:?}"
        );
    }
    let errs = with("1.4", "");
    assert!(errs[0].contains("may mean something else"), "{errs:?}");
}

/// `with metadata { ... }` before a step of any kind: on the step itself where
/// it carries it, beside it where it does not, and on all that stands in a
/// block.
#[test]
fn any_step_says_what_it_is_for() {
    let steps = |with: bool| {
        let of = |facts: &str| match with {
            true => format!("with metadata {{ {facts} }} "),
            false => String::new(),
        };
        let own = if with {
            "metadata: { desk: \"own\" }"
        } else {
            ""
        };
        format!(
            r#"
use roles {{ owner, clerk }}
workflow part(x: Text) -> Text {{
  access {{ run: [owner] }}
  {own}
  {cost}say "part {{x}}"
  return x
}}
workflow main() -> Text {{
  access {{ run: [owner] }}
  {desk}wait 1ms
  {desk}run part("o") -> p
  {desk}for x in ["a", "b"] {{
    say "at {{x}}"
    {floor}wait 1ms
    run part(x) -> of_x
  }}
  parallel {{
    {left}wait 1ms
    run part("side") -> r
  }}
  {desk}workflow inner() -> i: Text {{ say "in"  return "in" }}
  {two}{one}let (u, v) = (1, 2)
  start part("late") -> job
  {one}let (c, d) = (3, 4)
  say "{{c}}{{d}}"
  await job -> late
  {desk}ask clerk -> ok: Bool {{ label: "Fine?" }}
  return "{{p}} {{r}} {{i}} {{u}}{{v}} {{late}} {{ok}}"
}}
"#,
            desk = of(r#"desk: "refunds", why: { rule: "R-7" }"#),
            cost = of("cost: 3"),
            floor = of("floor: 2"),
            left = of("side: \"left\""),
            one = of("n: 1, a: 1"),
            two = of("n: 2, b: 2"),
        )
    };
    let read = |src: &str| Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let (said, plain) = (read(&steps(true)), read(&steps(false)));
    assert_eq!(said.plan, plain.plan, "none of it is in the plan");
    let at = std::env::temp_dir().join(format!("leash-with-metadata-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&at);
    let at = at.to_string_lossy().to_string();
    let play = |p: &Program| {
        leash::Engine::live(p)
            .journal(&at)
            .run(None, &json!({}), &json!({}), "owner")
            .unwrap()
            .outcome
    };
    // A run begun before it was written goes on after it.
    assert!(matches!(play(&plain), leash::Outcome::Waiting));
    let events = || -> Vec<Value> {
        let text = std::fs::read_to_string(&at).unwrap();
        text.lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    };
    let begun = events().len();
    assert!(matches!(play(&said), leash::Outcome::Waiting));
    let marked = |all: &[Value]| all.iter().filter(|e| e["kind"] == "step.marked").count();
    assert_eq!(
        events().len() - begun,
        marked(&events()),
        "and nothing else is new"
    );
    std::fs::remove_file(&at).unwrap();
    assert!(matches!(play(&said), leash::Outcome::Waiting));
    let all = events();
    let refunds = json!({"desk": "refunds", "why": {"rule": "R-7"}});
    let mark = |step: &str| -> Vec<Value> {
        let of = all.iter().filter(|e| e["kind"] == "step.marked");
        of.filter(|e| e["data"]["step"] == step)
            .map(|e| e["data"]["metadata"].clone())
            .collect()
    };
    let begun = |path: &str| -> Vec<Value> {
        let of = all.iter().filter(|e| e["kind"] == "workflow.started");
        of.filter(|e| e["path"].as_str().unwrap().starts_with(path))
            .map(|e| e["data"]["metadata"].clone())
            .collect()
    };
    let floor = json!({"floor": 2, "desk": "refunds", "why": {"rule": "R-7"}});
    assert_eq!(
        mark("wait 1ms"),
        [
            refunds.clone(),
            floor.clone(),
            floor,
            json!({"side": "left"})
        ]
    );
    assert_eq!(mark("for x"), std::slice::from_ref(&refunds));
    assert_eq!(mark("ask clerk -> ok"), std::slice::from_ref(&refunds));
    assert_eq!(mark("say").len(), 5);
    let lets: Vec<Value> = (all.iter())
        .filter(|e| e["kind"] == "step.marked")
        .filter(|e| e["data"]["step"].as_str().unwrap().starts_with("let"))
        .map(|e| e["data"]["metadata"].clone())
        .collect();
    assert_eq!(
        lets,
        [json!({"n": 1, "a": 1, "b": 2}), json!({"n": 1, "a": 1})]
    );
    assert_eq!(begun("main/inner"), std::slice::from_ref(&refunds));
    // The call of a workflow before the workflow itself.
    let parts = begun("main/part");
    assert_eq!(parts.len(), 5);
    assert_eq!(parts.iter().filter(|m| **m == refunds).count(), 3);
    assert_eq!(
        parts
            .iter()
            .filter(|m| **m == json!({"desk": "own"}))
            .count(),
        2
    );
    // Each of a loop's rounds has its own.
    let at_of = |e: &&Value| e["data"]["of"].as_str().is_some_and(|o| o.ends_with("[1]"));
    assert_eq!(all.iter().filter(at_of).count(), 1);
    // On the span of the step, where it has one.
    let trace = leash::trace::otlp(&all, "t").unwrap();
    let spans = trace["resourceSpans"][0]["scopeSpans"][0]["spans"]
        .as_array()
        .unwrap();
    let ask = spans.iter().find(|s| s["name"] == "ask clerk").unwrap();
    let rule = json!({"key": "leash.metadata.why.rule", "value": {"stringValue": "R-7"}});
    assert!(
        ask["attributes"].as_array().unwrap().contains(&rule),
        "{ask}"
    );
    let _ = std::fs::remove_file(&at);
}

#[test]
fn what_stands_before_no_step_is_refused() {
    let no = |step: &str, why: &str| {
        let src = format!("use roles {{ owner }}\nworkflow main() -> Text {{\n  {step}\n}}\n");
        let said = match Program::parse(&src) {
            Ok(_) => panic!("accepted: {step}"),
            Err(e) => e.join("\n"),
        };
        assert!(said.contains(why), "{step}\n{said}");
    };
    no("with metadata { a: 1 }", "and none follows");
    no("with metadata { a: 1 } { wait 1s }", "is said of one step");
    no(
        "with metadata wait 1s",
        "followed by what the step says of itself",
    );
    no("with metadata { a: x } wait 1s", "written out");
    no("with metadata { a: 1, a: 2 } wait 1s", "says `a` twice");
    no(
        "with metadata { a: 1 } agent: w",
        "no setting of a workflow",
    );
    no("wait 1s { metadata: { a: 1 } }", "stands before it");
    no(
        "if true { metadata: { a: 1 }  wait 1s }",
        "stands before it",
    );
    no(
        "parallel { with metadata { a: 1 } wait 1s }",
        "at least two steps",
    );
}
