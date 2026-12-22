//! The hours a tenant sets for itself: a shift's day moves as one, days it no
//! longer works are left, an interval or no work at all, and a moment
//! skipped; each run once, across a change of hours and a server killed and
//! started again.

use chrono::{TimeZone, Timelike, Utc};
use leash::shift::{Moment, Shifts};
use leash::Program;
use serde_json::{json, Value};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const DAY: i64 = 86_400_000;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-shifts-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn s(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

fn load(name: &str, src: &str) -> Result<Program, String> {
    let d = dir(name);
    std::fs::write(d.join("main.leash"), src).unwrap();
    Program::load(&s(&d.join("main.leash"))).map_err(|e| e.join("\n"))
}

/// An analyst's day: its build before its morning run, its weekly letter
/// after, its check in the evening; a triage every four hours; and a
/// clean-up that is nobody's.
const DESK: &str = r#"
use roles { owner }
zone "Europe/Paris"

shift analyst cron "30 7 * * *"
shift triage every 4h

workflow daily() -> Text {
  schedule shift analyst as owner
  return "done"
}
workflow build() -> Text {
  schedule cron "0 6 * * *" as owner in shift analyst
  return "done"
}
workflow letter() -> Text {
  schedule cron "40 9 * * mon" as owner in shift analyst
  return "done"
}
workflow evening() -> Text {
  schedule cron "0 17 * * *" in shift analyst as owner
  return "done"
}
workflow sweep() -> Text {
  schedule shift triage as owner
  return "done"
}
workflow clean() -> Text {
  schedule cron "17 3 * * *" as owner
  return "done"
}
"#;

fn set(shifts: Value) -> Shifts {
    Shifts {
        own: Shifts::read(&json!({ "shifts": shifts })).unwrap(),
        ..Default::default()
    }
}

/// The moments of a workflow's schedule from Monday 4 January 2027, 00:00 in
/// Paris, over some days.
fn from_monday(p: &Program, wf: &str, shifts: &Shifts, days: i64) -> Vec<Moment> {
    let from = Utc
        .with_ymd_and_hms(2027, 1, 3, 23, 0, 0)
        .unwrap()
        .timestamp_millis()
        - 1;
    let w = p.file.workflow(wf).unwrap();
    leash::shift::hours(&p.file, w, 0, &w.body.schedules[0], shifts, "acme").following(
        from,
        from + days * DAY,
        1_000,
    )
}

/// The same as people read them: `mon 09:15`, in a zone.
fn read(moments: &[Moment], zone: &str) -> Vec<String> {
    let tz: chrono_tz::Tz = zone.parse().unwrap();
    moments
        .iter()
        .map(|m| {
            tz.timestamp_millis_opt(m.at)
                .unwrap()
                .format("%a %H:%M")
                .to_string()
        })
        .collect()
}

#[test]
fn hours_nobody_set_are_the_ones_the_program_writes_under_the_same_runs() {
    let p = load("same", DESK).unwrap();
    let none = Shifts::default();
    for wf in ["daily", "build", "letter", "evening", "sweep", "clean"] {
        let w = p.file.workflow(wf).unwrap();
        let sched = &w.body.schedules[0];
        let mut at = Utc
            .with_ymd_and_hms(2027, 1, 3, 23, 0, 0)
            .unwrap()
            .timestamp_millis()
            - 1;
        let hours = leash::shift::hours(&p.file, w, 0, sched, &none, "acme");
        for _ in 0..20 {
            let m = hours.next(at).unwrap();
            let written = leash::schedule::next_after(sched, at).unwrap();
            assert_eq!(m.at, written, "{wf}");
            assert_eq!(m.run, leash::schedule::run_id(wf, 0, written), "{wf}");
            at = written;
        }
    }
    let daily = from_monday(&p, "daily", &none, 2);
    assert_eq!(read(&daily, "Europe/Paris"), ["Mon 07:30", "Tue 07:30"]);
}

#[test]
fn a_time_moves_the_whole_day_of_the_shift_and_nothing_else() {
    let p = load("moved", DESK).unwrap();
    let none = Shifts::default();
    let own = set(json!({"analyst": {"time": "09:15"}}));
    let at = |wf: &str| read(&from_monday(&p, wf, &own, 1), "Europe/Paris");
    assert_eq!(at("build"), ["Mon 07:45"]);
    assert_eq!(at("daily"), ["Mon 09:15"]);
    assert_eq!(at("letter"), ["Mon 11:25"]);
    assert_eq!(at("evening"), ["Mon 18:45"]);
    assert_eq!(at("clean"), ["Mon 03:17"], "in no shift");
    assert_eq!(at("sweep").len(), 6, "in another shift");
    // The run is the one the program wrote, moved: not another.
    assert_eq!(
        from_monday(&p, "daily", &own, 1)[0].run,
        from_monday(&p, "daily", &none, 1)[0].run
    );
    // Another zone: the same hours there, the same runs.
    let away = set(json!({"analyst": {"zone": "America/New_York"}}));
    let moments = from_monday(&p, "daily", &away, 1);
    assert_eq!(read(&moments, "America/New_York"), ["Mon 07:30"]);
    assert_eq!(moments[0].run, from_monday(&p, "daily", &none, 1)[0].run);
    // Summer time is the zone's own.
    let w = p.file.workflow("daily").unwrap();
    let july = Utc
        .with_ymd_and_hms(2027, 7, 1, 0, 0, 0)
        .unwrap()
        .timestamp_millis();
    let next = leash::shift::hours(&p.file, w, 0, &w.body.schedules[0], &own, "acme")
        .next(july)
        .unwrap();
    assert_eq!(read(&[next], "UTC"), ["Thu 07:15"]);
}

#[test]
fn a_day_moved_late_or_early_stays_in_its_day_and_in_order() {
    let p = load("late", DESK).unwrap();
    let at = |wf: &str, time: &str| {
        let own = set(json!({"analyst": {"time": time}}));
        read(&from_monday(&p, wf, &own, 1), "Europe/Paris")
    };
    assert_eq!(
        at("build", "20:00"),
        ["Mon 18:30"],
        "still ninety minutes before"
    );
    assert_eq!(at("daily", "20:00"), ["Mon 20:00"]);
    // 9:40 and 17:00 would be 22:10 and 5:30 the next day.
    assert_eq!(at("letter", "20:00"), ["Mon 20:54"]);
    assert_eq!(at("evening", "20:00"), ["Mon 23:59"]);
    assert_eq!(at("build", "01:00"), ["Mon 00:00"]);
    assert_eq!(at("daily", "01:00"), ["Mon 01:00"]);
    assert_eq!(at("letter", "01:00"), ["Mon 03:10"]);
    // Nor does a share of the spread take it past midnight.
    let spread = DESK.replace(
        "schedule shift analyst as owner",
        "schedule shift analyst as owner spread 3h",
    );
    let p = load("late-spread", &spread).unwrap();
    for t in ["23:58", "22:00"] {
        let late = from_monday(&p, "daily", &set(json!({"analyst": {"time": t}})), 7);
        assert_eq!(late.len(), 7);
        for (m, day) in read(&late, "Europe/Paris")
            .iter()
            .zip(["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"])
        {
            assert!(
                m.starts_with(day) && m[4..] >= *t,
                "{m}, for {day} at {t} or later"
            );
        }
    }
}

#[test]
fn a_day_taken_away_is_not_worked_and_what_was_written_for_it_comes_the_next_worked_day() {
    let p = load("days", DESK).unwrap();
    let none = Shifts::default();
    let week = set(json!({"analyst": {"cron": ["0 8 * * tue,wed,fri"]}}));
    let at = |wf: &str| read(&from_monday(&p, wf, &week, 7), "Europe/Paris");
    assert_eq!(at("daily"), ["Tue 08:00", "Wed 08:00", "Fri 08:00"]);
    // One build a worked day, before the run, however many were put off to it.
    assert_eq!(at("build"), ["Tue 06:30", "Wed 06:30", "Fri 06:30"]);
    // Monday's letter comes on Tuesday, once, as Monday's.
    assert_eq!(at("letter"), ["Tue 10:10"]);
    assert_eq!(
        from_monday(&p, "letter", &week, 7)[0].run,
        from_monday(&p, "letter", &none, 7)[0].run
    );
    // The day's own moment names the run, not the ones put off to it.
    let builds = from_monday(&p, "build", &none, 7);
    assert_eq!(from_monday(&p, "build", &week, 7)[0].run, builds[1].run);
    // From whatever moment it is asked, the answer is the same.
    let w = p.file.workflow("build").unwrap();
    let hours = leash::shift::hours(&p.file, w, 0, &w.body.schedules[0], &week, "acme");
    let all = from_monday(&p, "build", &week, 21);
    let mut at = all[0].at - 1;
    for m in &all {
        assert_eq!(hours.next(at).as_ref(), Some(m));
        at = m.at;
    }
}

#[test]
fn a_tenant_may_have_more_times_an_interval_or_no_work() {
    let p = load("kinds", DESK).unwrap();
    let twice = set(json!({"analyst": {"cron": ["0 9 * * *", "30 15 * * *"]}}));
    let daily = from_monday(&p, "daily", &twice, 1);
    assert_eq!(read(&daily, "Europe/Paris"), ["Mon 09:00", "Mon 15:30"]);
    // The first is the day's run, whenever it is; the second one more.
    assert_eq!(
        daily[0].run,
        from_monday(&p, "daily", &Shifts::default(), 1)[0].run
    );
    assert!(daily[1].run.ends_with("-2"), "{}", daily[1].run);
    let often = set(json!({"triage": {"every": "2h"}, "analyst": {"every": "6h"}}));
    assert_eq!(from_monday(&p, "sweep", &often, 1).len(), 12);
    assert_eq!(from_monday(&p, "daily", &often, 1).len(), 4);
    assert_eq!(
        read(&from_monday(&p, "letter", &often, 1), "Europe/Paris"),
        ["Mon 09:40"]
    );
    // Hours of the day for what was an interval.
    let hours = set(json!({"triage": {"cron": "0 9 * * mon"}}));
    assert_eq!(
        read(&from_monday(&p, "sweep", &hours, 7), "Europe/Paris"),
        ["Mon 09:00"]
    );
    let off = set(json!({"analyst": {"off": true}}));
    for wf in ["daily", "build", "letter", "evening"] {
        assert!(from_monday(&p, wf, &off, 30).is_empty(), "{wf}");
    }
    assert_eq!(from_monday(&p, "clean", &off, 1).len(), 1);
}

#[test]
fn what_falls_in_the_quiet_hours_waits_for_their_end_once_and_in_order() {
    let p = load("quiet", DESK).unwrap();
    let at = |wf: &str, own: Value, days: i64| {
        read(&from_monday(&p, wf, &set(own), days), "Europe/Paris")
    };
    let night = json!({"analyst": {"quiet": {"from": "20:00", "to": "08:00"}},
        "triage": {"quiet": {"from": "20:00", "to": "08:30"}}});
    // The build of 6:00 at eight, the run of 7:30 after it; the letter of
    // 9:40 was not held, and still follows them.
    assert_eq!(at("build", night.clone(), 1), ["Mon 08:00"]);
    assert_eq!(at("daily", night.clone(), 1), ["Mon 09:15"]);
    assert_eq!(at("letter", night.clone(), 1), ["Mon 09:40"]);
    assert_eq!(at("evening", night.clone(), 1), ["Mon 17:00"]);
    // An interval: every one of the night is one, at its end. Written at
    // 1:00, 5:00, 9:00, 13:00, 17:00 and 21:00 in Paris.
    assert_eq!(
        at("sweep", night.clone(), 2),
        [
            "Mon 08:30",
            "Mon 09:00",
            "Mon 13:00",
            "Mon 17:00",
            "Tue 08:30",
            "Tue 09:00",
            "Tue 13:00",
            "Tue 17:00"
        ]
    );
    // One whose end is a moment of its own: that one, and not both.
    let nine = json!({"triage": {"quiet": {"from": "20:00", "to": "09:00"}}});
    assert_eq!(
        at("sweep", nine.clone(), 1),
        ["Mon 09:00", "Mon 13:00", "Mon 17:00"]
    );
    let own = from_monday(&p, "sweep", &Shifts::default(), 1);
    assert_eq!(from_monday(&p, "sweep", &set(nine), 1)[0].run, own[2].run);
    // In the zone the hours say, not the shift's: 20:00 to 8:00 in New York is
    // 2:00 to 14:00 in Paris.
    let away =
        json!({"analyst": {"quiet": {"from": "20:00", "to": "08:00", "zone": "America/New_York"}}});
    assert_eq!(at("build", away.clone(), 1), ["Mon 14:00"]);
    assert_eq!(at("evening", away, 1), ["Mon 17:00"]);
    // The run is the one written; asked from any moment, the same answer.
    let own = set(night);
    let w = p.file.workflow("daily").unwrap();
    let hours = leash::shift::hours(&p.file, w, 0, &w.body.schedules[0], &own, "acme");
    let all = from_monday(&p, "daily", &own, 10);
    let plain = from_monday(&p, "daily", &Shifts::default(), 10);
    assert_eq!(all.len(), 10);
    let mut from = all[0].at - 1;
    for (m, p) in all.iter().zip(&plain) {
        assert_eq!((hours.next(from).as_ref(), &m.run), (Some(m), &p.run));
        from = m.at;
    }
    // A share of the spread keeps out of the quiet hours too.
    let spread = DESK.replace(
        "schedule cron \"0 17 * * *\" in shift analyst as owner",
        "schedule cron \"0 17 * * *\" in shift analyst as owner spread 3h",
    );
    let p = load("quiet-spread", &spread).unwrap();
    let w = p.file.workflow("evening").unwrap();
    let own = set(json!({"analyst": {"quiet": {"from": "17:20", "to": "08:00"}}}));
    for t in 0..50 {
        let id = format!("shop-{t}");
        let m = leash::shift::hours(&p.file, w, 0, &w.body.schedules[0], &own, &id)
            .next(all[0].at)
            .unwrap();
        let at = read(&[m], "Europe/Paris")[0].clone();
        assert!(
            at.as_str() >= "Mon 17:00" && at.as_str() < "Mon 17:20",
            "{at}"
        );
    }
    for (quiet, why) in [
        (json!({"from": "22:00"}), "has a `to`"),
        (
            json!({"from": "22:00", "to": "22:00"}),
            "ends when it starts",
        ),
        (
            json!({"from": "22:00", "to": "07:00", "zone": "Paris"}),
            "Europe/Paris",
        ),
    ] {
        let e = Shifts::read(&json!({"shifts": {"analyst": {"quiet": quiet}}})).unwrap_err();
        assert!(e.contains(why), "{e}");
    }
}

#[test]
fn what_does_not_hold_is_refused_by_name() {
    let wrong = |from: &str, to: &str| {
        load("wrong", &DESK.replace(from, to))
            .err()
            .unwrap_or_else(|| panic!("`{to}` was accepted"))
    };
    let e = wrong(
        "in shift analyst\n  return \"done\"\n}\nworkflow letter",
        "in shift analist\n  return \"done\"\n}\nworkflow letter",
    );
    assert!(
        e.contains("no shift `analist`") && e.contains("`analyst`"),
        "{e}"
    );
    let e = wrong(
        "shift triage every 4h",
        "shift triage every 4h\nshift triage every 2h",
    );
    assert!(e.contains("declared twice"), "{e}");
    let e = wrong(
        "shift analyst cron \"30 7 * * *\"",
        "shift analyst cron \"30 27 * * *\"",
    );
    assert!(e.contains("shift `analyst`"), "{e}");
    let e = wrong("cron \"0 6 * * *\"", "at \"2027-01-04T09:00\"");
    assert!(e.contains("does not move with a shift"), "{e}");
    for (body, why) in [
        (json!({"analyst": {"time": "9h15"}}), "not a time of day"),
        (json!({"analyst": {"zone": "Paris"}}), "Europe/Paris"),
        (json!({"analyst": {"cron": "0 9 31 2 *"}}), "never comes"),
        (json!({"analyst": {"every": "10s"}}), "a minute at least"),
        (json!({"analyst": {"hour": 9}}), "has no `hour`"),
        (
            json!({"analyst": {"time": "09:00", "every": "2h"}}),
            "one of",
        ),
        (json!({"analyst": "off"}), "is an object"),
    ] {
        let e = Shifts::read(&json!({ "shifts": body })).unwrap_err();
        assert!(e.contains(why), "{e}");
    }
}

// ---------------------------------------------------------------------------
// Served

struct Server {
    child: Child,
    base: String,
}

impl Server {
    fn start(program: &Path, runs: &Path) -> Server {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let child = Command::new(env!("CARGO_BIN_EXE_leash"))
            .args(["serve", &s(program), "--port", &port.to_string(), "--runs"])
            .arg(runs)
            .env_remove("LEASH_TOKEN")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        for _ in 0..500 {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Server {
            child,
            base: format!("http://127.0.0.1:{port}"),
        }
    }

    fn kill(mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }

    fn call(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let req =
            ureq::request(method, &format!("{}{path}", self.base)).timeout(Duration::from_secs(20));
        let resp = match body {
            Some(b) => req.send_string(&b.to_string()),
            None => req.call(),
        };
        let resp = match resp {
            Ok(r) => r,
            Err(ureq::Error::Status(_, r)) => r,
            Err(e) => panic!("{method} {path}: {e}"),
        };
        let code = resp.status();
        let text = resp.into_string().unwrap_or_default();
        (code, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    /// The schedule of a workflow as the tenant's server says it.
    fn schedule(&self, tenant: &str, wf: &str) -> Value {
        let (code, v) = self.call("GET", &format!("/tenants/{tenant}/schedules"), None);
        assert_eq!(code, 200, "{v}");
        v["schedules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["workflow"] == wf)
            .unwrap()
            .clone()
    }
}

fn begun(runs: &Path, tenant: &str) -> Vec<String> {
    let mut ids: Vec<String> = std::fs::read_dir(runs.join("tenants").join(tenant))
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

fn sleep_until(ms: i64) {
    let left = ms - Utc::now().timestamp_millis();
    if left > 0 {
        std::thread::sleep(Duration::from_millis(left as u64));
    }
}

/// The hours of five tenants, set over HTTP, come while the server is down
/// (killed before, started after): the run moved to that minute begins once,
/// what was skipped, put off or taken away does not begin, and changing the
/// hours again the same day does not begin the day's run a second time.
#[test]
fn moved_hours_are_kept_and_begin_one_run_across_a_server_killed_and_started() {
    // A zone where it is about noon, so that a minute more is the same day.
    let now = Utc::now();
    let east = 12 - now.hour() as i32;
    let zone = format!("Etc/GMT{:+}", -east);
    let tz: chrono_tz::Tz = zone.parse().unwrap();
    // The first minute at least 25 seconds ahead.
    let first = (now.timestamp_millis() + 25_000).div_euclid(60_000) * 60_000 + 60_000;
    let local = tz.timestamp_millis_opt(first).unwrap();
    let time = local.format("%H:%M").to_string();
    let after = tz
        .timestamp_millis_opt(first + 60_000)
        .unwrap()
        .format("%H:%M")
        .to_string();
    let tomorrow = (local.format("%w").to_string().parse::<u32>().unwrap() + 1) % 7;

    let src = r#"
use roles { owner }
tenant Shop { name: Text = "a shop", zone: Text = "" }
shift analyst cron "30 3 * * *"
workflow daily() -> Text {
  schedule shift analyst as owner
  return today
}
"#
    .replace(", zone", "\n  zone");
    let d = dir("served");
    std::fs::write(d.join("main.leash"), src).unwrap();
    std::fs::create_dir_all(d.join("tenants")).unwrap();
    let tenants = ["moved", "skipped", "off", "days", "back", "again"];
    for t in tenants {
        std::fs::write(
            d.join("tenants").join(format!("{t}.json")),
            r#"{"name": "x"}"#,
        )
        .unwrap();
    }
    let runs = dir("served-runs");
    let server = Server::start(&d, &runs);
    let put = |server: &Server, t: &str, own: Value| {
        let (code, v) = server.call(
            "PUT",
            &format!("/tenants/{t}/shifts"),
            Some(json!({"shifts": {"analyst": own}})),
        );
        assert_eq!(code, 200, "{v}");
        v
    };
    let (h, m) = time.split_once(':').unwrap();
    for t in ["moved", "skipped", "back", "again"] {
        let v = put(&server, t, json!({"time": time, "zone": zone}));
        assert_eq!(v["shifts"][0]["own"]["time"], json!(time), "{v}");
        assert_eq!(server.schedule(t, "daily")["next_ms"], json!(first));
    }
    put(
        &server,
        "off",
        json!({"time": time, "zone": zone, "off": true}),
    );
    assert_eq!(server.schedule("off", "daily")["next_ms"], Value::Null);
    put(
        &server,
        "days",
        json!({"cron": format!("{m} {h} * * {tomorrow}"), "zone": zone}),
    );
    assert_eq!(
        server.schedule("days", "daily")["next_ms"],
        json!(first + DAY)
    );
    // Refused whole, and what was there is kept.
    let (code, v) = server.call(
        "PUT",
        "/tenants/moved/shifts",
        Some(json!({"shifts": {"analyst": {"time": "25:00"}}})),
    );
    assert_eq!(code, 400, "{v}");
    assert_eq!(server.schedule("moved", "daily")["next_ms"], json!(first));
    // Skipped: the next is tomorrow's. Asked again, nothing more is skipped.
    // Taken back for `back`.
    for (t, path) in [("skipped", "/tenants/skipped"), ("back", "/tenants/back")] {
        let run = server.schedule(t, "daily")["next_run"].clone();
        let skip = |body: Value| server.call("POST", &format!("{path}/schedules/skip"), Some(body));
        let (code, v) = skip(json!({ "run": run }));
        assert_eq!((code, &v["changed"]), (200, &json!(true)), "{v}");
        let (code, v) = skip(json!({ "run": run }));
        assert_eq!((code, &v["changed"]), (200, &json!(false)), "{v}");
        assert_eq!(server.schedule(t, "daily")["next_ms"], json!(first + DAY));
        let (code, v) = skip(json!({"run": "sched-daily-0-20200101T0330"}));
        assert_eq!(code, 404, "{v}");
        if t == "back" {
            let (code, v) = skip(json!({"run": run, "skip": false}));
            assert_eq!((code, &v["changed"]), (200, &json!(true)), "{v}");
            assert_eq!(server.schedule(t, "daily")["next_ms"], json!(first));
        }
    }
    // The window a calendar asks for.
    let (_, v) = server.call(
        "GET",
        &format!(
            "/tenants/moved/schedules?from={}&to={}",
            first - 1000,
            first + 3 * DAY - 1000
        ),
        None,
    );
    let window: Vec<i64> = v["schedules"][0]["moments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["at"].as_i64().unwrap())
        .collect();
    assert_eq!(window, [first, first + DAY, first + 2 * DAY]);
    // The clock has looked once, and the server dies before the moment.
    sleep_until(first - 8_000);
    server.kill();
    for t in tenants {
        assert!(begun(&runs, t).is_empty(), "{t} began before its moment");
    }
    sleep_until(first + 3_000);
    let server = Server::start(&d, &runs);
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while ["moved", "back", "again"]
        .iter()
        .any(|t| begun(&runs, t).is_empty())
    {
        assert!(
            std::time::Instant::now() < deadline,
            "the moment missed while the server was down was not made up for"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    // Its day is the shift's.
    let id = begun(&runs, "moved")[0].clone();
    let journal = s(&runs.join("tenants/moved").join(format!("{id}.jsonl")));
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while leash::status(&journal).map_or(true, |st| st["state"] != "done") {
        assert!(std::time::Instant::now() < deadline, "the run never ended");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        leash::status(&journal).unwrap()["output"],
        json!(local.format("%Y-%m-%d").to_string())
    );
    // Moved a minute on, the day's run done: the next is tomorrow's.
    put(&server, "moved", json!({"time": after, "zone": zone}));
    assert_eq!(
        server.schedule("moved", "daily")["next_ms"],
        json!(first + 60_000 + DAY)
    );
    // The same change, with the day's run asked for again: it is to come at
    // the new minute, and told again the same hours change nothing more.
    let (code, v) = (0..2)
        .map(|_| {
            server.call(
                "PUT",
                "/tenants/again/shifts",
                Some(json!({"shifts": {"analyst": {"time": after, "zone": zone}}, "again": true})),
            )
        })
        .last()
        .unwrap();
    assert_eq!(code, 200, "{v}");
    let next = server.schedule("again", "daily");
    assert_eq!(next["next_ms"], json!(first + 60_000), "{next}");
    let first_run = begun(&runs, "again")[0].clone();
    assert_eq!(next["next_run"], json!(format!("{first_run}-again1")));
    // A run that has begun is not skipped.
    let (code, v) = server.call(
        "POST",
        "/tenants/moved/schedules/skip",
        Some(json!({ "run": id })),
    );
    assert_eq!(code, 409, "{v}");
    server.kill();
    let server = Server::start(&d, &runs);
    sleep_until(first + 60_000 + 12_000);
    assert_eq!(begun(&runs, "moved"), [id], "the day's run began twice");
    // Kept across the server killed and started, and begun once.
    assert_eq!(
        begun(&runs, "again"),
        [first_run.clone(), format!("{first_run}-again1")]
    );
    assert_eq!(
        server.schedule("again", "daily")["next_ms"],
        json!(first + 60_000 + DAY)
    );
    assert_eq!(begun(&runs, "back").len(), 1);
    for t in ["skipped", "off", "days"] {
        assert!(begun(&runs, t).is_empty(), "{t}: {:?}", begun(&runs, t));
    }
    assert_eq!(
        server.schedule("skipped", "daily")["next_ms"],
        json!(first + DAY)
    );
    server.kill();
}
