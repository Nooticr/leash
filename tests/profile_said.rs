//! A tenant whose profile cannot be read (its profile tool refuses it, or does
//! not answer) has every schedule whose `when` reads the profile passed over.
//! That is said once for the tenant, not once for each of its schedules at each
//! of their moments: a server that serves tenants also keeps the `default`
//! one, which often has no key the profile tool takes, and its log was a line
//! per schedule. In a binary of its own: it runs `leash serve` and reads what it
//! says.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-profile-said-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Three schedules that read the profile, two moments each, a second or two
/// ahead; the profile tool is a port nobody listens on.
fn program(first: i64) -> String {
    let stamp = |ms: i64| {
        chrono::DateTime::from_timestamp_millis(ms)
            .unwrap()
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string()
    };
    let mut src = String::from(
        r#"
use roles { owner }

tenant Shop {
  name: Text
  from tool crm.profile
}

tools crm {
  url: CRM_URL
  key: CRM_TOKEN
  use: [profile]
}
"#,
    );
    for (i, name) in ["sweep", "digest", "check"].iter().enumerate() {
        let a = stamp(first + i as i64 * 1000);
        let b = stamp(first + 3000 + i as i64 * 1000);
        src.push_str(&format!(
            r#"
workflow {name}() -> Text {{
  access {{ run: [owner]  watch: [owner] }}
  schedule at "{a}" as owner when tenant.name != ""
  schedule at "{b}" as owner when tenant.name != ""
  return "{name} for {{tenant.name}}"
}}
"#
        ));
    }
    src
}

#[test]
fn a_profile_that_cannot_be_read_is_said_once_for_the_tenant_not_for_each_schedule() {
    let first = (chrono::Utc::now().timestamp_millis() / 1000 + 3) * 1000;
    let d = dir("program");
    std::fs::write(d.join("main.leash"), program(first)).unwrap();
    let runs = dir("runs");
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let dead = closed.local_addr().unwrap().port();
    drop(closed);
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut child = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args([
            "serve",
            d.to_str().unwrap(),
            "--port",
            &port.to_string(),
            "--runs",
            runs.to_str().unwrap(),
        ])
        .env("CRM_URL", format!("http://127.0.0.1:{dead}/mcp"))
        .env("CRM_TOKEN", "a-key-the-tool-never-sees")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Past every moment, with a clock that looks every 5 s.
    let until = first + 6000 + 2000 + 7000;
    while chrono::Utc::now().timestamp_millis() < until {
        std::thread::sleep(Duration::from_millis(250));
    }
    let _ = child.kill();
    let mut said = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut said)
        .unwrap();
    let _ = child.wait();

    let once: Vec<&str> = said
        .lines()
        .filter(|l| l.contains("its profile cannot be read"))
        .collect();
    assert_eq!(once.len(), 1, "said once for the tenant:\n{said}");
    assert!(
        once[0].contains("crm.profile") || once[0].contains("profile"),
        "it says why: {}",
        once[0]
    );
    assert!(
        !said.contains("its `when` cannot be read"),
        "not once for each schedule:\n{said}"
    );
    // And nothing began: no run, since no `when` could be read.
    let began: Vec<String> = std::fs::read_dir(&runs)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with("sched-"))
        .collect();
    assert!(began.is_empty(), "no run began: {began:?}");
}
