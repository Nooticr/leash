//! One program, many tenants: what a schedule costs a tenant that has nothing
//! to do. A `when` is read before any run is made, so a tenant it does not
//! hold for gets no journal; a `spread` puts each tenant's moments off by a
//! share of its own, so a hundred thousand tenants do not all begin at the
//! same second; and one clock looks after all the tenants of a server.

use leash::ast::Schedule;
use leash::board::{Board, FileBoard};
use leash::keep::Op;
use leash::Program;
use serde_json::{json, Value};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-scale-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn s(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

fn program_dir(name: &str, src: &str, profiles: &[(&str, &str)]) -> PathBuf {
    let d = dir(name);
    std::fs::write(d.join("main.leash"), src).unwrap();
    std::fs::create_dir_all(d.join("tenants")).unwrap();
    for (id, json) in profiles {
        std::fs::write(d.join("tenants").join(format!("{id}.json")), json).unwrap();
    }
    d
}

fn load(name: &str, src: &str) -> Result<Program, String> {
    let d = program_dir(name, src, &[]);
    Program::load(&s(&d.join("main.leash"))).map_err(|e| e.join("\n"))
}

/// A sweep that matters only to the tenants who hired the sweeper, and once a
/// day: it keeps the day it last swept in a note.
fn sweeper(when: &str) -> String {
    format!(
        r#"
use roles {{ owner }}

tenant Shop {{
  name: Text
  hired: List<Text> = []
}}

workflow sweep() -> Text {{
  access {{ run: [owner]  watch: [owner] }}
  notes {{ last: Text = "" }}
  schedule {when}
  note last = today anyway
  return "swept for {{tenant.name}}"
}}
"#
    )
}

fn schedule_of(p: &Program) -> (&leash::ast::Workflow, &Schedule) {
    let w = p.file.workflow("sweep").unwrap();
    (w, &w.body.schedules[0])
}

// ---------------------------------------------------------------------------
// What a `when` may read

#[test]
fn a_when_reads_only_what_there_is_before_a_run() {
    let ok = load(
        "when-ok",
        &sweeper(r#"every 1h as owner when tenant.hired.contains("sweeper") && last != today"#),
    );
    assert!(ok.is_ok(), "{}", ok.err().unwrap_or_default());
    // An input, a name no run has made yet: refused, naming what it may read.
    let bad = load(
        "when-input",
        &sweeper(r#"every 1h as owner when nobody == "x""#),
    )
    .err()
    .expect("a `when` reading a name that is not there is refused");
    assert!(bad.contains("`when` reads `nobody`"), "{bad}");
    assert!(
        bad.contains("`today`") && bad.contains("`tenant`") && bad.contains("`last`"),
        "{bad}"
    );
    // Not a condition.
    let text = load(
        "when-text",
        &sweeper(r#"every 1h as owner when tenant.name"#),
    )
    .err()
    .expect("a `when` that is not a Bool is refused");
    assert!(text.contains("true or false"), "{text}");
}

#[test]
fn a_spread_is_shorter_than_the_time_between_two_moments() {
    let long = load("spread-long", &sweeper("every 1h as owner spread 1h"))
        .err()
        .expect("a spread as long as the gap is refused");
    assert!(long.contains("`spread 1h`"), "{long}");
    assert!(load("spread-ok", &sweeper("every 1h as owner spread 50m")).is_ok());
    let daily = load(
        "spread-daily",
        &sweeper(r#"cron "0 9 * * *" as owner spread 3h"#),
    );
    assert!(daily.is_ok(), "{}", daily.err().unwrap_or_default());
    let short = load("spread-short", &sweeper("every 1h as owner spread 10ms"))
        .err()
        .expect("a spread under a second is refused");
    assert!(short.contains("a second at least"), "{short}");
}

// ---------------------------------------------------------------------------
// A tenant's share of the spread

#[test]
fn a_tenants_share_of_the_spread_is_its_own_and_the_same_each_time() {
    let p = load("share", &sweeper("every 1h as owner spread 30m")).unwrap();
    let (_, sched) = schedule_of(&p);
    let mut seen = std::collections::HashSet::new();
    for n in 0..200 {
        let id = format!("shop-{n}");
        let off = leash::schedule::offset_ms(sched, &id);
        assert!((0..30 * 60_000).contains(&off), "{id}: {off}");
        assert_eq!(off % 1000, 0, "to the second");
        assert_eq!(
            off,
            leash::schedule::offset_ms(sched, &id),
            "the same each time"
        );
        seen.insert(off);
    }
    // Spread out, not bunched: 200 tenants over 1800 seconds.
    assert!(seen.len() > 150, "only {} distinct moments", seen.len());
    // The tenant's share, not the schedule's: a schedule written to follow
    // another still follows it.
    let p2 = load(
        "share-two",
        &sweeper(r#"cron "40 7 * * *" as owner spread 30m"#),
    )
    .unwrap();
    let (_, later) = schedule_of(&p2);
    assert_eq!(
        leash::schedule::offset_ms(sched, "shop-7"),
        leash::schedule::offset_ms(later, "shop-7")
    );
    // Without a spread, the moment written.
    let p = load("share-none", &sweeper("every 1h as owner")).unwrap();
    let (_, sched) = schedule_of(&p);
    assert_eq!(leash::schedule::offset_ms(sched, "shop-1"), 0);
    // The number is fixed for good: a proxy and every version agree on it.
    assert_eq!(
        leash::schedule::stable_hash(&["acme"]),
        0x1a71_7839_3f7b_537d
    );
}

// ---------------------------------------------------------------------------
// Whether a `when` holds

#[test]
fn a_when_holds_from_the_tenants_profile_and_the_notes() {
    let p = load(
        "holds",
        &sweeper(r#"every 1h as owner when tenant.hired.contains("sweeper") && last != today"#),
    )
    .unwrap();
    let (w, sched) = schedule_of(&p);
    let now = chrono::Utc::now().timestamp_millis();
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let hired = json!({"name": "Acme", "hired": ["sweeper"]});
    let idle = json!({"name": "Bolt", "hired": ["writer"]});
    let holds = |profile: &Value, board: Option<&dyn Board>| {
        leash::schedule::holds(&p.file, w, sched, profile, board, now).unwrap()
    };
    assert!(holds(&hired, None), "hired, never swept");
    assert!(!holds(&idle, None), "not hired");
    // Swept today: the note says so, and the moment is passed over.
    let runs = dir("holds-runs");
    let board = FileBoard(runs.join("board.json"));
    assert!(
        holds(&hired, Some(&board)),
        "an empty board: the note's start"
    );
    leash::board::kept(
        &board,
        "",
        &Op::Write {
            workflow: "sweep".into(),
            name: "last".into(),
            value: json!(today),
            add: false,
            expect: None,
            start: json!(""),
            run: "r1".into(),
        },
        now as u64,
    )
    .unwrap();
    assert!(!holds(&hired, Some(&board)), "swept today");
}

// ---------------------------------------------------------------------------
// One clock, many tenants

fn serve(program: Program, runs: &Path) -> String {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let runs = s(runs);
    std::thread::spawn(move || {
        leash::serve::serve(program, &runs, &format!("127.0.0.1:{port}")).unwrap();
    });
    for _ in 0..300 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    format!("http://127.0.0.1:{port}")
}

fn get(url: &str) -> (u16, Value) {
    let resp = match ureq::get(url).timeout(Duration::from_secs(20)).call() {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => r,
        Err(e) => panic!("{url}: {e}"),
    };
    let status = resp.status();
    (
        status,
        serde_json::from_str(&resp.into_string().unwrap_or_default()).unwrap_or(Value::Null),
    )
}

fn scheduled(folder: &Path) -> Vec<String> {
    let mut ids: Vec<String> = std::fs::read_dir(folder)
        .map(|d| {
            d.flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| n.starts_with("sched-") && n.ends_with(".jsonl"))
                .map(|n| n.trim_end_matches(".jsonl").to_string())
                .collect()
        })
        .unwrap_or_default();
    ids.sort();
    ids
}

#[test]
fn a_tenant_the_when_does_not_hold_for_gets_no_run_and_each_begins_at_its_share() {
    // A moment a little ahead, so that the test does not wait for a minute.
    let at = chrono::Utc::now().timestamp_millis() / 1000 * 1000 + 14_000;
    let stamp = chrono::DateTime::from_timestamp_millis(at)
        .unwrap()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    let src = sweeper(&format!(
        r#"at "{stamp}" as owner spread 6s when tenant.hired.contains("sweeper")"#
    ));
    let d = program_dir(
        "served",
        &src,
        &[
            ("acme", r#"{"name": "Acme", "hired": ["sweeper"]}"#),
            ("bolt", r#"{"name": "Bolt", "hired": ["writer"]}"#),
            (
                "cove",
                r#"{"name": "Cove", "hired": ["writer", "sweeper"]}"#,
            ),
        ],
    );
    let program = Program::load(&s(&d.join("main.leash"))).unwrap();
    let (w, sched) = schedule_of(&program);
    let offsets: Vec<i64> = ["acme", "cove"]
        .iter()
        .map(|t| leash::schedule::offset_ms(sched, t))
        .collect();
    let id = leash::schedule::run_id(&w.name, 0, at);
    let runs = dir("served-runs");
    let base = serve(program, &runs);
    let folder = |t: &str| runs.join("tenants").join(t);

    // Each tenant says its own moment, the one written put off by its share.
    for (t, off) in ["acme", "cove"].iter().zip(&offsets) {
        let (code, v) = get(&format!("{base}/tenants/{t}/schedules"));
        assert_eq!(code, 200, "{v}");
        assert_eq!(v["schedules"][0]["offset_ms"], json!(off), "{t}: {v}");
        assert_eq!(v["schedules"][0]["next_ms"], json!(at + off), "{t}: {v}");
        assert_eq!(
            v["schedules"][0]["when"],
            json!(r#"tenant.hired.contains("sweeper")"#),
            "{v}"
        );
    }

    // Those who hired the sweeper get their run, under the moment written.
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while scheduled(&folder("acme")).is_empty() || scheduled(&folder("cove")).is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "the sweeps never began"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    let began = chrono::Utc::now().timestamp_millis();
    assert_eq!(scheduled(&folder("acme")), vec![id.clone()]);
    assert_eq!(scheduled(&folder("cove")), vec![id.clone()]);
    // Not before its own moment.
    assert!(
        began >= at + offsets.iter().min().unwrap(),
        "began {began}, moment {at}"
    );
    // The run reads the tenant's profile, and keeps its note.
    let journal = folder("acme").join(format!("{id}.jsonl"));
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while leash::status(&s(&journal))
        .map(|st| st["state"] != "done")
        .unwrap_or(true)
    {
        assert!(
            std::time::Instant::now() < deadline,
            "the sweep never ended"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        leash::status(&s(&journal)).unwrap()["output"],
        json!("swept for Acme")
    );
    // Bolt did not hire it: nothing was made for it, not even a journal.
    std::thread::sleep(Duration::from_secs(6));
    assert!(
        scheduled(&folder("bolt")).is_empty(),
        "{:?}",
        scheduled(&folder("bolt"))
    );
}
