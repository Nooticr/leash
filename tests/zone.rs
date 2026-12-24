//! `today` is the day a run began in the program's time zone, or its
//! tenant's: the zone is written on the run's first line, so the run reads
//! the same day whenever and under whichever source it is played.

use leash::host::{open_spec, Call, Host, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-zone-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn s(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

fn first_line(journal: &Path) -> Value {
    let text = std::fs::read_to_string(journal).unwrap();
    serde_json::from_str(text.lines().next().unwrap()).unwrap()
}

/// Milliseconds since 1970 of a moment written `2027-01-01T23:30:00Z`.
fn at(moment: &str) -> u64 {
    chrono::DateTime::parse_from_rfc3339(moment)
        .unwrap()
        .timestamp_millis() as u64
}

struct Nothing;
impl Host for Nothing {
    fn turn(&mut self, _: &TurnRequest) -> Result<Turn, String> {
        panic!("a model was asked")
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, full: &str, _: &Value) -> Result<Value, String> {
        panic!("tool {full} was called")
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        panic!("a judge was asked")
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

const STAMP: &str = r#"
workflow stamp() -> Text {
  return "{today} {started}"
}
"#;

/// The run's result, and its first line, at `moment`.
fn stamp(program: &Program, journal: &Path, moment: &str) -> (String, Value) {
    let run = Engine::new(program, Nothing)
        .journal(&s(journal))
        .clock_at(at(moment))
        .run(Some("stamp"), &json!({}), &json!({}), "")
        .unwrap();
    match run.outcome {
        Outcome::Done(v) => (
            v.as_str().unwrap_or_default().to_string(),
            first_line(journal),
        ),
        other => panic!("{other:?}"),
    }
}

#[test]
fn without_a_zone_the_day_is_utc_as_it_always_was() {
    let d = dir("utc");
    let program = Program::parse(STAMP).unwrap();
    let (out, first) = stamp(&program, &d.join("r.jsonl"), "2027-01-01T23:30:00Z");
    assert_eq!(out, "2027-01-01 2027-01-01T23:30:00Z");
    // Nothing new on the first line of a program that says nothing.
    assert!(first["data"].get("zone").is_none(), "{first}");
}

#[test]
fn the_programs_zone_gives_the_local_day_and_started_stays_utc() {
    let d = dir("program");
    let program = Program::parse(&format!("zone \"Europe/Paris\"\n{STAMP}")).unwrap();
    let (out, first) = stamp(&program, &d.join("r.jsonl"), "2027-01-01T23:30:00Z");
    assert_eq!(out, "2027-01-02 2027-01-01T23:30:00Z");
    assert_eq!(first["data"]["zone"], "Europe/Paris");
    // Before midnight in Paris it is still the first.
    let (out, _) = stamp(&program, &d.join("r2.jsonl"), "2027-01-01T22:30:00Z");
    assert_eq!(out, "2027-01-01 2027-01-01T22:30:00Z");
}

#[test]
fn a_tests_clock_reads_the_day_in_the_programs_zone() {
    let d = dir("test-clock");
    std::fs::write(
        d.join("main.leash"),
        format!(
            r#"zone "Europe/Paris"
{STAMP}
test "half past midnight in Paris is the second" {{
  clock "2027-01-01T23:30:00Z"
  run stamp()
  expect result == "2027-01-02 2027-01-01T23:30:00Z"
  expect today == "2027-01-02"
  expect started == "2027-01-01T23:30:00Z"
}}
"#
        ),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["test", &s(&d)])
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    assert!(text.contains("1 test(s), 0 failed"), "{text}");
}

const SHOP: &str = r#"
zone "Europe/Paris"

tenant Shop {
  name: Text
  zone: Text = ""
}

workflow stamp() -> Text {
  return "{today} {started}"
}
"#;

#[test]
fn a_tenants_zone_wins_over_the_programs() {
    let p = dir("tenant");
    std::fs::write(p.join("main.leash"), SHOP).unwrap();
    std::fs::create_dir_all(p.join("tenants")).unwrap();
    for (id, profile) in [
        ("tokyo", r#"{"name": "T", "zone": "Asia/Tokyo"}"#),
        ("plain", r#"{"name": "P"}"#),
        ("bad", r#"{"name": "B", "zone": "Mars/Olympus"}"#),
    ] {
        std::fs::write(p.join("tenants").join(format!("{id}.json")), profile).unwrap();
    }
    let program = Program::load(&s(&p)).unwrap();
    let runs = dir("tenant-runs");
    let run = |id: &str, moment: &str| {
        let folder = runs.join("tenants").join(id);
        std::fs::create_dir_all(&folder).unwrap();
        let journal = folder.join(format!("{}.jsonl", moment.replace(':', "")));
        Engine::new(&program, Nothing)
            .journal(&s(&journal))
            .tenant(id)
            .clock_at(at(moment))
            .run(Some("stamp"), &json!({}), &json!({}), "")
            .map(|r| (r.outcome, first_line(&journal)))
    };
    // 15:30 in UTC is past midnight in Tokyo, still the first in Paris.
    let (out, first) = run("tokyo", "2027-01-01T15:30:00Z").unwrap();
    assert!(
        matches!(&out, Outcome::Done(v) if v == "2027-01-02 2027-01-01T15:30:00Z"),
        "{out:?}"
    );
    assert_eq!(first["data"]["zone"], "Asia/Tokyo");
    // A profile that names no zone takes the program's.
    let (out, first) = run("plain", "2027-01-01T23:30:00Z").unwrap();
    assert!(
        matches!(&out, Outcome::Done(v) if v == "2027-01-02 2027-01-01T23:30:00Z"),
        "{out:?}"
    );
    assert_eq!(first["data"]["zone"], "Europe/Paris");
    // A profile whose zone is no zone refuses the run before it begins.
    let e = run("bad", "2027-01-01T23:30:00Z").expect_err("refused");
    assert!(
        e.contains("tenant `bad`") && e.contains("field `zone`") && e.contains("Mars/Olympus"),
        "{e}"
    );
    // And `leash check` says so of the file.
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["check", &s(&p)])
        .env_remove("LEASH_TENANTS")
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && text.contains("Mars/Olympus"),
        "{text}"
    );
}

const WAITS: &str = r#"
use roles { owner }

signal ping: Text

workflow main() -> Text {
  access { run: [owner]  watch: [owner]  decide: [owner] }
  wait for signal ping timeout 3d -> reply
  return "{today} {reply}"
}
"#;

#[test]
fn a_run_played_again_reads_its_day_in_the_zone_its_first_line_names() {
    let runs = dir("replay");
    let journal = runs.join("r.jsonl");
    let paris = Program::parse(&format!("zone \"Europe/Paris\"\n{WAITS}")).unwrap();
    let run = Engine::new(&paris, Nothing)
        .journal(&s(&journal))
        .clock_at(at("2027-01-01T23:30:00Z"))
        .run(Some("main"), &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(run.outcome, Outcome::Waiting), "{:?}", run.outcome);
    assert_eq!(first_line(&journal)["data"]["zone"], "Europe/Paris");
    // The program changes its zone while the run waits, and the run is
    // carried over to it: the run keeps its own zone.
    let york = Program::parse(&format!("zone \"America/New_York\"\n{WAITS}")).unwrap();
    leash::migrate::migrate(&york, &s(&journal)).unwrap();
    let when = at("2027-01-01T23:35:00Z");
    leash::receive_signal_at(
        &york,
        &runs,
        "ping",
        &json!("hi"),
        "owner",
        Some("p1"),
        when,
    )
    .unwrap();
    let run = Engine::new(&york, Nothing)
        .journal(&s(&journal))
        .clock_at(at("2027-01-01T23:40:00Z"))
        .run(Some("main"), &json!({}), &json!({}), "owner")
        .unwrap();
    match run.outcome {
        Outcome::Done(v) => assert_eq!(v, "2027-01-02 hi"),
        other => panic!("{other:?}"),
    }
    assert!(york.audit(&s(&journal)).unwrap().problems.is_empty());

    // A run recorded before runs had a zone reads its day in UTC, whatever
    // the program says now.
    let old = dir("replay-old");
    let journal = old.join("r.jsonl");
    let utc = Program::parse(WAITS).unwrap();
    let run = Engine::new(&utc, Nothing)
        .journal(&s(&journal))
        .clock_at(at("2027-01-01T23:30:00Z"))
        .run(Some("main"), &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(run.outcome, Outcome::Waiting));
    assert!(first_line(&journal)["data"].get("zone").is_none());
    leash::migrate::migrate(&paris, &s(&journal)).unwrap();
    leash::receive_signal_at(
        &paris,
        &old,
        "ping",
        &json!("hi"),
        "owner",
        Some("p1"),
        when,
    )
    .unwrap();
    let run = Engine::new(&paris, Nothing)
        .journal(&s(&journal))
        .clock_at(at("2027-01-01T23:40:00Z"))
        .run(Some("main"), &json!({}), &json!({}), "owner")
        .unwrap();
    match run.outcome {
        Outcome::Done(v) => assert_eq!(v, "2027-01-01 hi"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_zone_that_is_not_one_is_refused_and_a_program_has_one() {
    let check = |src: &str| -> String {
        match Program::parse(src) {
            Ok(_) => String::new(),
            Err(e) => e.join("\n"),
        }
    };
    let e = check(&format!("zone \"Europe/Pariss\"\n{STAMP}"));
    assert!(
        e.contains("`Europe/Pariss` is not a time zone")
            && e.contains("did you mean `Europe/Paris`?"),
        "{e}"
    );
    let e = check(&format!("zone \"paris\"\n{STAMP}"));
    assert!(e.contains("did you mean `Europe/Paris`?"), "{e}");
    assert!(check(&format!("zone \"UTC\"\n{STAMP}")).is_empty());
    let e = check(&format!("zone \"UTC\"\nzone \"Europe/Paris\"\n{STAMP}"));
    assert!(e.contains("a program has one `zone`"), "{e}");
    // The default of a profile's zone is held the same way.
    let e = check(&SHOP.replace(r#"zone: Text = """#, r#"zone: Text = "Europe/Pari""#));
    assert!(
        e.contains("the default of `zone`") && e.contains("Europe/Pari"),
        "{e}"
    );
}

#[test]
fn a_schedule_that_names_no_zone_keeps_the_programs() {
    let src = r#"
zone "Europe/Paris"
use roles { owner }

workflow digest() -> Text {
  access { run: [owner] }
  schedule cron "0 9 * * 1-5" as owner
  schedule cron "0 9 * * 1-5" zone "UTC" as owner
  return today
}
"#;
    let program = Program::parse(src).unwrap();
    let s = &program.file.workflows[0].body.schedules;
    assert_eq!(s[0].zone.as_deref(), Some("Europe/Paris"));
    assert_eq!(s[1].zone.as_deref(), Some("UTC"));
    // Friday 17:00 UTC is followed by Monday nine in Paris, 08:00 UTC.
    let next = leash::schedule::next_after(&s[0], at("2026-12-11T17:00:00Z") as i64).unwrap();
    assert_eq!(next, at("2026-12-14T08:00:00Z") as i64);
}
