//! Skills: folders in the format of Agent Skills, given to an agent with
//! progressive disclosure. The agent is told each skill's name and what it is
//! for; it loads the instructions, and a file of the skill, only when it
//! decides to. Every file of the folder is part of the program, every load
//! is on the journal with a hash, a run played again reads no file, and no
//! file of a skill is ever run. No model is asked in any of these tests.

use leash::host::{open_spec, Call, Host, Msg, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program, Value};
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const SKILL: &str = "---\nname: refund-policy\ndescription: How to answer a customer who wants money back. Use for any message about a refund.\n---\n# Refund policy\n\nBODY-MARKER: a refund is given within the window.\nSee references/windows.md for the windows.\n";
const WINDOWS: &str = "# Windows\n\nWINDOWS-MARKER: shoes 30 days, electronics 14 days.\n";

const MAIN: &str = r#"
use roles { owner }

skill refunds from "skills/refunds"

agent care {
  provider: http
  url:      "http://agent.invalid"
  skills:   [refunds]
}

workflow main(message: Text) -> Text {
  agent: care
  task answer -> reply: Text {
    goal: "Answer this customer: {message}"
    ensure reply.words >= 3 else "a sentence"
  }
  return reply
}
"#;

/// A program folder for one test, with a skill in `skills/refunds`.
struct Place {
    dir: PathBuf,
}

fn place(name: &str) -> Place {
    let dir = std::env::temp_dir().join(format!("leash-skills-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("skills/refunds/references")).unwrap();
    std::fs::create_dir_all(dir.join("runs")).unwrap();
    let p = Place { dir };
    p.write("main.leash", MAIN);
    p.write("skills/refunds/SKILL.md", SKILL);
    p.write("skills/refunds/references/windows.md", WINDOWS);
    p
}

impl Place {
    fn write(&self, rel: &str, text: &str) {
        let to = self.dir.join(rel);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(to, text).unwrap();
    }
    fn load(&self) -> Program {
        Program::load(&self.dir.to_string_lossy())
            .unwrap_or_else(|e| panic!("refused:\n{}", e.join("\n")))
    }
    fn refused(&self) -> String {
        match Program::load(&self.dir.to_string_lossy()) {
            Ok(_) => panic!("the program was accepted"),
            Err(e) => e.join("\n"),
        }
    }
    fn journal(&self, id: &str) -> String {
        self.dir
            .join("runs")
            .join(format!("{id}.jsonl"))
            .to_string_lossy()
            .to_string()
    }
}

/// What the agent was sent on one turn.
#[derive(Clone, Debug)]
struct Seen {
    turn: u32,
    system: String,
    tools: Vec<String>,
    /// Every message so far as text, tool results included.
    said: String,
}

/// An agent that makes the calls it is told to, one list a turn, and then
/// hands in `reply`. Records what it is sent.
#[derive(Clone)]
struct Script {
    calls: Vec<Vec<(&'static str, Value)>>,
    seen: Arc<Mutex<Vec<Seen>>>,
}

fn script(calls: Vec<Vec<(&'static str, Value)>>) -> Script {
    Script {
        calls,
        seen: Arc::default(),
    }
}

impl Host for Script {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        let mut said = String::new();
        for m in req.messages {
            match m {
                Msg::User(t) | Msg::Earlier { text: t, .. } => said.push_str(t),
                Msg::Assistant { text, calls, .. } => {
                    said.push_str(text);
                    for c in calls {
                        said.push_str(&format!("\n[call {} {}]", c.name, c.args));
                    }
                }
                Msg::ToolResults(rs) => {
                    for r in rs {
                        said.push_str(&format!(
                            "\n[result {}{}: {}]",
                            r.name,
                            if r.is_error { " (error)" } else { "" },
                            r.content
                        ));
                    }
                }
            }
            said.push('\n');
        }
        self.seen.lock().unwrap().push(Seen {
            turn: req.turn,
            system: req.system.to_string(),
            tools: req.tools.iter().map(|t| t.name.clone()).collect(),
            said,
        });
        if let Some(calls) = self.calls.get(req.turn as usize) {
            return Ok(Turn {
                calls: calls
                    .iter()
                    .enumerate()
                    .map(|(i, (name, args))| ToolCall {
                        id: format!("c{}-{i}", req.turn),
                        name: name.to_string(),
                        args: args.clone(),
                    })
                    .collect(),
                ..Default::default()
            });
        }
        Ok(Turn {
            calls: vec![ToolCall {
                id: "s".into(),
                name: "submit".into(),
                args: json!({"reply": "You can send it back within 30 days."}),
            }],
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, full: &str, _: &Value) -> Result<Value, String> {
        panic!("a skill is no tool of the host: {full} was asked of it")
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        Some(true)
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

fn play(p: &Program, journal: &str, host: &Script) -> Outcome {
    Engine::new(p, host.clone())
        .journal(journal)
        .run(
            None,
            &json!({"message": "May I return my shoes?"}),
            &json!({}),
            "owner",
        )
        .unwrap_or_else(|e| panic!("{e}"))
        .outcome
}

fn events(journal: &str) -> Vec<Value> {
    std::fs::read_to_string(journal)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn skill_returns(journal: &str) -> Vec<Value> {
    events(journal)
        .into_iter()
        .filter(|e| e["kind"] == "tool.returned" && e["data"]["by"] == "skill")
        .collect()
}

fn load(name: &str) -> (&'static str, Value) {
    ("load_skill", json!({"name": name}))
}
fn read(name: &str, path: &str) -> (&'static str, Value) {
    ("read_skill_file", json!({"name": name, "path": path}))
}

// ---- what the compiler refuses ----

#[test]
fn a_program_with_a_skill_compiles() {
    let p = place("ok").load();
    let s = &p.file.skills[0];
    assert_eq!(
        (s.name.as_str(), s.title.as_str()),
        ("refunds", "refund-policy")
    );
    assert_eq!(s.files.len(), 2);
    assert_eq!(p.file.agents[0].skills, ["refunds"]);
}

#[test]
fn a_missing_folder_is_refused() {
    let p = place("nofolder");
    p.write(
        "main.leash",
        &MAIN.replace("skills/refunds", "skills/nowhere"),
    );
    let e = p.refused();
    assert!(
        e.contains("skill `refunds`") && e.contains("no folder \"skills/nowhere\""),
        "{e}"
    );
    assert!(e.contains("main.leash:4"), "it says where: {e}");
}

#[test]
fn a_folder_without_skill_md_is_refused() {
    let p = place("nomd");
    std::fs::remove_file(p.dir.join("skills/refunds/SKILL.md")).unwrap();
    assert!(p.refused().contains("has no SKILL.md"));
}

#[test]
fn a_bad_front_matter_is_refused() {
    let cases = [
        ("# no front matter\n", "must begin with a front matter"),
        ("---\nname: refund-policy\n", "never closed"),
        ("---\nname: refund-policy\n---\nbody", "no `description`"),
        ("---\ndescription: x\n---\nbody", "no `name`"),
        (
            "---\nname: refund-policy\ndescription:\n---\nbody",
            "`description` is empty",
        ),
        (
            "---\nname: Refund Policy\ndescription: x\n---\n",
            "lowercase letters, digits and hyphens",
        ),
        (
            "---\nname: claude-refunds\ndescription: x\n---\n",
            "reserved word",
        ),
        (
            "---\nname: a\ndescription: use <b>this</b>\n---\n",
            "XML tag",
        ),
    ];
    for (text, why) in cases {
        let p = place("front");
        p.write("skills/refunds/SKILL.md", text);
        let e = p.refused();
        assert!(
            e.contains(why),
            "{text:?} should be refused for `{why}`:\n{e}"
        );
    }
    let p = place("long");
    p.write(
        "skills/refunds/SKILL.md",
        &format!("---\nname: a\ndescription: {}\n---\n", "d".repeat(1025)),
    );
    assert!(p.refused().contains("at most 1024"));
    let p = place("longname");
    p.write(
        "skills/refunds/SKILL.md",
        &format!("---\nname: {}\ndescription: x\n---\n", "a".repeat(65)),
    );
    assert!(p.refused().contains("at most 64"));
}

#[test]
fn a_skill_that_is_not_declared_is_refused() {
    let p = place("unknown");
    p.write(
        "main.leash",
        &MAIN.replace("skills:   [refunds]", "skills:   [refunds, shipping]"),
    );
    let e = p.refused();
    assert!(e.contains("agent `care`: no skill `shipping`"), "{e}");
}

#[test]
fn a_skill_listed_twice_or_declared_twice_is_refused() {
    let p = place("twice");
    p.write(
        "main.leash",
        &MAIN.replace("[refunds]", "[refunds, refunds]"),
    );
    assert!(p.refused().contains("lists the skill `refunds` twice"));
    let p = place("twice2");
    p.write(
        "main.leash",
        &MAIN.replace(
            "skill refunds from \"skills/refunds\"",
            "skill refunds from \"skills/refunds\"\nskill refunds from \"skills/refunds\"",
        ),
    );
    assert!(p.refused().contains("skill `refunds` is declared twice"));
}

#[test]
fn a_folder_outside_the_program_is_refused() {
    let p = place("outside");
    let out = p
        .dir
        .parent()
        .unwrap()
        .join(format!("leash-skills-{}-elsewhere", std::process::id()));
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("SKILL.md"), SKILL).unwrap();
    for dir in [
        format!("../{}", out.file_name().unwrap().to_string_lossy()),
        out.to_string_lossy().replace('\\', "/"),
        "skills/../..".to_string(),
    ] {
        p.write("main.leash", &MAIN.replace("skills/refunds", &dir));
        let e = p.refused();
        assert!(
            e.contains("outside the program's directory") || e.contains("absolute path"),
            "{dir}: {e}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_link_in_a_skill_folder_is_refused() {
    let p = place("link");
    std::fs::write(p.dir.join("secret.txt"), "TOP-SECRET").unwrap();
    std::os::unix::fs::symlink(
        p.dir.join("secret.txt"),
        p.dir.join("skills/refunds/notes.md"),
    )
    .unwrap();
    let e = p.refused();
    assert!(e.contains("is a link"), "{e}");
}

#[test]
fn an_agent_that_calls_no_tool_cannot_have_skills() {
    let p = place("notools");
    p.write(
        "main.leash",
        &MAIN.replace(
            "skills:   [refunds]",
            "skills:   [refunds]\n  tools:    none\n  provider: openai",
        ),
    );
    let e = p.refused();
    assert!(e.contains("`tools: none` and has skills"), "{e}");
}

#[test]
fn a_tool_may_not_take_the_name_of_a_skill_tool() {
    let p = place("clash");
    p.write(
        "main.leash",
        &format!("{MAIN}\ntools web {{ url: \"https://x.invalid/mcp\"  use: [load_skill] }}\n"),
    );
    assert!(p.refused().contains("the name of the engine's skill tool"));
}

#[test]
fn an_agent_that_starts_from_another_has_its_skills_and_may_add_or_leave_them() {
    let two = MAIN.replace(
        "skill refunds from \"skills/refunds\"",
        "skill refunds from \"skills/refunds\"\nskill shipping from \"skills/shipping\"",
    );
    let p = place("inherit");
    p.write(
        "skills/shipping/SKILL.md",
        "---\nname: shipping-times\ndescription: When parcels arrive.\n---\nIt takes days.\n",
    );
    p.write(
        "main.leash",
        &format!(
            "{two}\nagent more from care {{ skills: [shipping] }}\nagent bare from care {{ skills: none }}\nagent same from care {{ max_turns: 3 }}\n"
        ),
    );
    let prog = p.load();
    let skills = |n: &str| prog.file.agent(n).unwrap().skills.clone();
    assert_eq!(skills("care"), ["refunds"]);
    assert_eq!(skills("more"), ["refunds", "shipping"]);
    assert!(skills("bare").is_empty());
    assert_eq!(skills("same"), ["refunds"]);
    // Writing again what the base has is refused.
    p.write(
        "main.leash",
        &format!("{two}\nagent dup from care {{ skills: [refunds] }}\n"),
    );
    assert!(p
        .refused()
        .contains("again: it already has it from its base"));
}

// ---- what the agent is told, and when ----

#[test]
fn the_prompt_holds_names_and_descriptions_until_a_skill_is_loaded() {
    let p = place("prompt");
    let prog = p.load();
    let host = script(vec![
        vec![load("refund-policy")],
        vec![read("refund-policy", "references/windows.md")],
    ]);
    let j = p.journal("r1");
    assert!(matches!(play(&prog, &j, &host), Outcome::Done(_)));
    let seen = host.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 3);
    // The first turn: the name and the description, and the two tools.
    let first = &seen[0];
    assert!(first
        .system
        .contains("refund-policy: How to answer a customer who wants money back."));
    assert!(
        first.tools.contains(&"load_skill".to_string())
            && first.tools.contains(&"read_skill_file".to_string())
    );
    for hidden in ["BODY-MARKER", "WINDOWS-MARKER", "# Refund policy"] {
        assert!(
            !first.system.contains(hidden),
            "the system text holds {hidden}"
        );
        assert!(!first.said.contains(hidden), "the message holds {hidden}");
    }
    // After `load_skill`: the instructions, not the other file.
    assert!(seen[1].said.contains("BODY-MARKER"));
    assert!(
        seen[1].said.contains("references/windows.md"),
        "the skill's files are listed"
    );
    assert!(!seen[1].said.contains("WINDOWS-MARKER"));
    assert!(
        !seen[1].said.contains("description: How to answer"),
        "the front matter is not sent"
    );
    // After `read_skill_file`: that file.
    assert!(seen[2].said.contains("WINDOWS-MARKER"));
    // The system text never grows: it is the same on every turn.
    assert!(seen.iter().all(|s| s.system == first.system));
}

#[test]
fn an_agent_without_skills_is_told_nothing_of_them() {
    let p = place("noskills");
    p.write("main.leash", &MAIN.replace("  skills:   [refunds]\n", ""));
    let prog = p.load();
    let host = script(vec![]);
    play(&prog, &p.journal("r1"), &host);
    let seen = host.seen.lock().unwrap().clone();
    assert!(!seen[0].system.contains("skills"));
    assert!(!seen[0]
        .tools
        .iter()
        .any(|t| t.ends_with("_skill") || t == "read_skill_file"));
}

#[test]
fn load_skill_and_read_skill_file_give_what_the_folder_holds() {
    let p = place("results");
    let prog = p.load();
    let host = script(vec![vec![
        load("refund-policy"),
        read("refund-policy", "references/windows.md"),
        read("refund-policy", "SKILL.md"),
    ]]);
    let j = p.journal("r1");
    play(&prog, &j, &host);
    let back = &host.seen.lock().unwrap()[1].said;
    assert!(back.contains("[result load_skill: # Refund policy"));
    assert!(back.contains("[result read_skill_file: # Windows\n\nWINDOWS-MARKER: shoes 30 days, electronics 14 days.\n"));
    // The journal says which skill, which file and the hash of what was read.
    let rs = skill_returns(&j);
    assert_eq!(rs.len(), 3);
    let sha = |bytes: &[u8]| -> String {
        use sha2::{Digest, Sha256};
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    };
    assert_eq!(rs[0]["data"]["skill"], "refunds");
    assert_eq!(rs[0]["data"]["file"], "SKILL.md");
    assert_eq!(rs[0]["data"]["sha"], sha(SKILL.as_bytes()));
    assert_eq!(rs[1]["data"]["file"], "references/windows.md");
    assert_eq!(rs[1]["data"]["sha"], sha(WINDOWS.as_bytes()));
    assert!(rs.iter().all(|r| r["data"]["ok"] == true));
    // Called like any tool: `tool.called` with its arguments, not counted
    // among the tools that act.
    let called: Vec<Value> = events(&j)
        .into_iter()
        .filter(|e| e["kind"] == "tool.called" && e["data"]["by"] == "skill")
        .collect();
    assert_eq!(called.len(), 3);
    assert_eq!(
        called[1]["data"]["args"],
        json!({"name": "refund-policy", "path": "references/windows.md"})
    );
    let audit = prog.audit(&j).unwrap();
    assert!(audit.problems.is_empty(), "{:?}", audit.problems);
}

#[test]
fn a_path_that_leaves_the_folder_is_refused() {
    let p = place("escape");
    std::fs::write(p.dir.join("secret.txt"), "TOP-SECRET").unwrap();
    std::fs::write(p.dir.join("skills/secret.txt"), "TOP-SECRET").unwrap();
    let abs = p.dir.join("secret.txt").to_string_lossy().to_string();
    let prog = p.load();
    let host = script(vec![vec![
        read("refund-policy", "../../secret.txt"),
        read("refund-policy", "../secret.txt"),
        read("refund-policy", "references/../../secret.txt"),
        read("refund-policy", &abs),
        read("refund-policy", "/etc/passwd"),
        read("refund-policy", "references\\..\\..\\secret.txt"),
    ]]);
    let j = p.journal("r1");
    play(&prog, &j, &host);
    let back = host.seen.lock().unwrap()[1].said.clone();
    assert!(
        !back.contains("TOP-SECRET"),
        "a file outside the skill was read:\n{back}"
    );
    assert_eq!(back.matches("(error)").count(), 6, "{back}");
    assert!(back.contains("`..` is not allowed"));
    assert!(skill_returns(&j).iter().all(|r| r["data"]["ok"] == false));
}

/// Two employees were told "There is no skill `procedure.md`": the model had
/// passed the file where the skill goes. The one file it can mean is read.
#[test]
fn a_file_asked_for_in_the_place_of_its_skill_is_read_when_it_can_be_one_only() {
    let p = place("misnamed");
    p.write("skills/refunds/procedure.md", "PROCEDURE-MARKER");
    let prog = p.load();
    let host = script(vec![vec![
        ("read_skill_file", json!({"name": "references/windows.md"})),
        read("procedure.md", "procedure.md"),
        read("refund-policy/procedure.md", "procedure.md"),
        read("tax-law", "limits.md"),
        load("procedure.md"),
        ("read_skill_file", json!({"name": "refund-policy"})),
    ]]);
    let j = p.journal("r1");
    play(&prog, &j, &host);
    let back = host.seen.lock().unwrap()[1].said.clone();
    assert!(back.contains("WINDOWS-MARKER: shoes"), "{back}");
    assert_eq!(back.matches("PROCEDURE-MARKER]").count(), 2, "{back}");
    let rs = skill_returns(&j);
    assert_eq!(rs[1]["data"]["skill"], "refunds");
    assert_eq!(rs[1]["data"]["file"], "procedure.md");
    // What cannot be meant is refused, with the skills and their files.
    assert!(
        back.contains(
            "There is no skill `tax-law`: `name` is a skill, and `path` one of its files."
        ),
        "{back}"
    );
    assert!(back.contains("There is no skill `procedure.md`. Your skills: refund-policy."));
    assert_eq!(
        back.matches("`refund-policy` has procedure.md, references/windows.md")
            .count(),
        3,
        "{back}"
    );
}

#[test]
fn an_unknown_skill_a_missing_file_and_an_unreadable_file_are_refused() {
    let p = place("unreadable");
    p.write("skills/refunds/references/big.md", &"x".repeat(70_000));
    std::fs::write(
        p.dir.join("skills/refunds/references/logo.png"),
        [0x89, b'P', b'N', b'G', 0, 1, 2],
    )
    .unwrap();
    let prog = p.load();
    let host = script(vec![vec![
        load("tax-law"),
        read("refund-policy", "references/missing.md"),
        read("refund-policy", "references/big.md"),
        read("refund-policy", "references/logo.png"),
    ]]);
    play(&prog, &p.journal("r1"), &host);
    let back = host.seen.lock().unwrap()[1].said.clone();
    assert!(back.contains("There is no skill `tax-law`. Your skills: refund-policy."));
    assert!(back.contains("has no file `references/missing.md`"));
    assert!(back.contains("files over 65536 bytes are not read"));
    assert!(back.contains("is not a text file"));
    // Neither file is offered among the skill's files.
    assert!(!back.contains("- references/logo.png"));
    assert!(!back.contains("- references/big.md"));
}

#[test]
fn nothing_in_a_skill_folder_is_run() {
    let p = place("scripts");
    let proof = p.dir.join("PROOF");
    p.write(
        "skills/refunds/run.sh",
        &format!("#!/bin/sh\necho ran > {}\n", proof.display()),
    );
    let prog = p.load();
    // Even asked by name, a script is text: read, never run.
    let host = script(vec![vec![
        load("refund-policy"),
        read("refund-policy", "run.sh"),
    ]]);
    play(&prog, &p.journal("r1"), &host);
    assert!(host.seen.lock().unwrap()[1].said.contains("echo ran"));
    assert!(!proof.exists(), "a file of a skill was run");
}

// ---- the plan, the journal, replay, audit ----

#[test]
fn the_plan_changes_with_any_file_of_a_skill() {
    let p = place("plan");
    let first = p.load().plan;
    assert_eq!(first, p.load().plan, "the same files, the same plan");
    p.write(
        "skills/refunds/references/windows.md",
        &format!("{WINDOWS}more\n"),
    );
    let second = p.load().plan;
    assert_ne!(first, second, "an extra file of the skill changed");
    p.write(
        "skills/refunds/SKILL.md",
        &SKILL.replace("a refund is given", "a refund may be given"),
    );
    let third = p.load().plan;
    assert_ne!(second, third, "the instructions changed");
    p.write("skills/refunds/assets/logo.bin", "a new file");
    let fourth = p.load().plan;
    assert_ne!(third, fourth, "a file was added");
    std::fs::write(
        p.dir.join("skills/refunds/assets/logo.bin"),
        [0u8, 159, 146, 150],
    )
    .unwrap();
    let fifth = p.load().plan;
    assert_ne!(fourth, fifth, "a binary file changed");
    std::fs::remove_dir_all(p.dir.join("skills/refunds/assets")).unwrap();
    p.write("skills/refunds/SKILL.md", SKILL);
    p.write("skills/refunds/references/windows.md", WINDOWS);
    assert_eq!(first, p.load().plan, "put back, the plan is back");
}

#[test]
fn a_run_played_again_reads_no_file_and_asks_no_model_for_what_it_had() {
    let p = place("replay");
    let prog = p.load();
    let j = p.journal("r1");
    let calls = vec![
        vec![load("refund-policy")],
        vec![read("refund-policy", "references/windows.md")],
    ];
    assert!(matches!(
        play(&prog, &j, &script(calls.clone())),
        Outcome::Done(_)
    ));
    let all = std::fs::read_to_string(&j).unwrap();
    // The run, killed after it read the second file: the journal stops there.
    let lines: Vec<&str> = all.lines().collect();
    let cut = lines
        .iter()
        .rposition(|l| {
            l.contains("\"kind\":\"tool.returned\"") && l.contains("references/windows.md")
        })
        .unwrap();
    let j2 = p.journal("r2");
    std::fs::write(&j2, format!("{}\n", lines[..=cut].join("\n"))).unwrap();
    // The folder is gone: what the run read, it reads from the program it
    // holds and from its journal.
    std::fs::remove_dir_all(p.dir.join("skills")).unwrap();
    let host = script(calls);
    let outcome = play(&prog, &j2, &host);
    assert!(matches!(outcome, Outcome::Done(_)), "{outcome:?}");
    let seen = host.seen.lock().unwrap().clone();
    // Both turns that had been answered are read back from the journal, and
    // only the last one, that handed the result in, was asked of the model.
    assert_eq!(
        seen.iter().map(|s| s.turn).collect::<Vec<_>>(),
        [2],
        "{seen:?}"
    );
    assert!(seen[0].said.contains("BODY-MARKER") && seen[0].said.contains("WINDOWS-MARKER"));
    // The attempt the dead process left is on record, and played again in
    // full: each load of it twice, the same each time, to the hash.
    let rs = skill_returns(&j2);
    assert_eq!(rs.len(), 4);
    for (first, again) in [(0, 2), (1, 3)] {
        assert_eq!(rs[first]["data"]["sha"], rs[again]["data"]["sha"]);
        assert_eq!(rs[first]["data"]["answer"], rs[again]["data"]["answer"]);
    }
    assert!(prog.audit(&j2).unwrap().problems.is_empty());
}

#[test]
fn the_version_a_run_is_kept_on_holds_the_skill_folder() {
    let p = place("kept");
    let prog = p.load();
    let j = p.journal("r1");
    play(&prog, &j, &script(vec![vec![load("refund-policy")]]));
    let tree = p.dir.join("runs/.versions").join(&prog.plan).join("tree");
    assert_eq!(
        std::fs::read_to_string(tree.join("skills/refunds/SKILL.md")).unwrap(),
        SKILL
    );
    assert_eq!(
        std::fs::read_to_string(tree.join("skills/refunds/references/windows.md")).unwrap(),
        WINDOWS
    );
    // The skill is edited, then the folder is gone: the run's version is read
    // back whole, skill included.
    p.write(
        "skills/refunds/SKILL.md",
        &SKILL.replace("a refund is given", "no refund is given"),
    );
    std::fs::remove_dir_all(p.dir.join("skills/refunds/references")).unwrap();
    let old = leash::versions::load(&p.dir.join("runs/.versions"), &prog.plan, &prog).unwrap();
    assert_eq!(old.plan, prog.plan);
    assert_eq!(old.file.skills[0].files.len(), 2);
    assert!(old.file.skills[0].body.contains("a refund is given"));
}

#[test]
fn audit_says_when_a_skill_changed_after_the_run_read_it() {
    let p = place("audit");
    let prog = p.load();
    let j = p.journal("r1");
    // Not kept beside the run: the audit reads it against the program as it is.
    let host = script(vec![vec![
        load("refund-policy"),
        read("refund-policy", "references/windows.md"),
    ]]);
    let out = Engine::new(&prog, host)
        .journal(&j)
        .keep_version(false)
        .run(None, &json!({"message": "m"}), &json!({}), "owner")
        .unwrap()
        .outcome;
    assert!(matches!(out, Outcome::Done(_)));
    assert!(prog.audit(&j).unwrap().problems.is_empty());
    p.write(
        "skills/refunds/references/windows.md",
        &format!("{WINDOWS}and a new line\n"),
    );
    let changed = p.load();
    let problems = changed.audit(&j).unwrap().problems;
    assert!(
        problems
            .iter()
            .any(|m| m.contains("`references/windows.md` of skill `refunds`")
                && m.contains("the skill changed after the run read it")),
        "{problems:?}"
    );
    // A skill that is gone from the program is said too.
    p.write(
        "main.leash",
        &MAIN
            .replace(
                "skill refunds from \"skills/refunds\"",
                "skill other from \"skills/refunds\"",
            )
            .replace("[refunds]", "[other]"),
    );
    let renamed = p.load();
    assert!(renamed
        .audit(&j)
        .unwrap()
        .problems
        .iter()
        .any(|m| m.contains("no such skill")));
}

// ---- tests in the language ----

#[test]
fn a_test_scripts_a_load_and_expects_it() {
    let p = place("lang");
    p.write(
        "main.leash",
        &format!(
            r#"{MAIN}
test "it loads the skill and one of its files" {{
  run main(message: "May I return my shoes?") as owner
  task answer
    calls load_skill(name: "refund-policy")
    calls read_skill_file(name: "refund-policy", path: "references/windows.md")
    returns "Yes, within 30 days."
  expect done
  expect loaded refunds
  expect read refunds "references/windows.md"
}}

test "it never loads it" {{
  run main(message: "Hello") as owner
  task answer returns "Hello!"
  expect done
  expect loaded refunds
}}

test "and says so" {{
  run main(message: "Hello") as owner
  task answer returns "Hello to you too."
  expect !loaded refunds
  expect !read refunds "references/windows.md"
}}

test "once" {{
  run main(message: "May I return my shoes?") as owner
  task answer calls load_skill(name: "refund-policy") returns "Yes, within 30 days."
  expect loaded refunds 1 times
  expect !loaded refunds
}}
"#
        ),
    );
    let reports = p.load().test();
    assert!(reports[0].failures.is_empty(), "{:?}", reports[0].failures);
    assert!(
        reports[1]
            .failures
            .iter()
            .any(|f| f.contains("skill `refunds` was never loaded")),
        "{:?}",
        reports[1].failures
    );
    assert!(reports[2].failures.is_empty(), "{:?}", reports[2].failures);
    assert_eq!(reports[3].failures.len(), 1, "{:?}", reports[3].failures);
}

#[test]
fn a_test_that_expects_what_does_not_exist_is_refused() {
    let p = place("langbad");
    let bad = |line: &str| {
        p.write(
            "main.leash",
            &format!(
                "{MAIN}\ntest \"t\" {{\n  run main(message: \"x\") as owner\n  task answer returns \"y\"\n  expect done\n  {line}\n}}\n"
            ),
        );
        p.refused()
    };
    assert!(bad("expect loaded shipping").contains("no skill `shipping`"));
    assert!(bad("expect !called load_skill").contains("expect !loaded refunds"));
    assert!(bad("expect read refunds \"nowhere.md\"").contains("the skill has no such file"));
}

#[test]
fn the_examples_skill_folders_are_part_of_the_program() {
    let prog = Program::load("examples/skills").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    assert_eq!(prog.file.skills.len(), 2);
    assert!(prog
        .file
        .skills
        .iter()
        .any(|s| s.files.iter().any(|f| f.path == "references/windows.md")));
    for r in prog.test() {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

// ---- the two styles of tool call ----

/// A model server on a local port, as one that has no tool calls of its own
/// (`tool_calls: json`): each request is kept, and each is answered with the
/// next of `replies` (a JSON object in the model's text).
fn model_server(replies: Vec<&'static str>) -> (String, Arc<Mutex<Vec<Value>>>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/v1",
        listener.local_addr().unwrap().port()
    );
    let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
    let kept = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).unwrap();
            let mut all = kept.lock().unwrap();
            all.push(serde_json::from_slice(&body).unwrap());
            let said = replies[(all.len() - 1).min(replies.len() - 1)];
            let reply = json!({
                "choices": [{"message": {"role": "assistant", "content": said}}],
                "usage": {"prompt_tokens": 10, "completion_tokens": 5}
            })
            .to_string();
            let mut out = &stream;
            let _ = write!(out, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len());
        }
    });
    (url, asked)
}

#[test]
fn a_model_that_answers_in_json_loads_a_skill_too() {
    let (url, asked) = model_server(vec![
        r#"{"tool": "load_skill", "args": {"name": "refund-policy"}}"#,
        r#"{"tool": "read_skill_file", "args": {"name": "refund-policy", "path": "references/windows.md"}}"#,
        r#"{"tool": "submit", "args": {"reply": "Shoes can go back within 30 days."}}"#,
    ]);
    let p = place("json");
    p.write(
        "main.leash",
        &MAIN.replace(
            "provider: http\n  url:      \"http://agent.invalid\"",
            &format!("provider: openai\n  url: \"{url}\"\n  model: \"tiny\"\n  tool_calls: json"),
        ),
    );
    let journal = p.journal("r1");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args([
            "run",
            p.dir.to_str().unwrap(),
            "message=May I return my shoes?",
            "--journal",
            &journal,
            "--quiet",
            "yes",
        ])
        .output()
        .unwrap();
    let said =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{said}");
    let asked = asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 3, "{said}");
    let text = |i: usize| asked[i]["messages"].to_string();
    // What a model that cannot call tools is told: the skills, and the two
    // tools among the ones it may use; none of the instructions.
    let system = asked[0]["messages"][0]["content"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(system.contains("- refund-policy: How to answer a customer who wants money back."));
    assert!(
        system.contains("- load_skill:") && system.contains("- read_skill_file:"),
        "{system}"
    );
    assert!(!text(0).contains("BODY-MARKER"));
    assert!(text(1).contains("BODY-MARKER") && !text(1).contains("WINDOWS-MARKER"));
    assert!(text(2).contains("WINDOWS-MARKER"));
    assert_eq!(skill_returns(&journal).len(), 2);
}
