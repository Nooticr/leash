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
