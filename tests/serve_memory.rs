//! What `leash serve` holds in memory: the program once, however many runs,
//! parallel branches and tenants there are. The program here is made large, so
//! that one copy of it more shows.
#![cfg(target_os = "linux")]

use serde_json::{json, Value};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Server(Child, u16);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Server {
    /// Memory of the process, in megabytes: now, and at its most.
    fn held(&self) -> (u64, u64) {
        let text = std::fs::read_to_string(format!("/proc/{}/status", self.0.id())).unwrap();
        let of = |k: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(k))
                .and_then(|l| l.split_whitespace().next()?.parse::<u64>().ok())
                .unwrap()
                / 1024
        };
        (of("VmRSS:"), of("VmHWM:"))
    }

    fn begin(&self, tenant: &str, workflow: &str) -> String {
        let r = ureq::post(&format!(
            "http://127.0.0.1:{}/tenants/{tenant}/runs",
            self.1
        ))
        .send_json(json!({"workflow": workflow}))
        .unwrap()
        .into_json::<Value>()
        .unwrap();
        r["id"].as_str().unwrap().to_string()
    }

    fn until(&self, tenant: &str, id: &str, state: &str) {
        let end = Instant::now() + Duration::from_secs(120);
        loop {
            let seen = ureq::get(&format!(
                "http://127.0.0.1:{}/tenants/{tenant}/runs/{id}",
                self.1
            ))
            .call()
            .ok()
            .and_then(|r| r.into_json::<Value>().ok())
            .unwrap_or_default();
            if seen["state"] == state {
                return;
            }
            assert!(Instant::now() < end, "{id} is not {state}: {seen}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn program(dir: &Path, extra: &str) {
    let mut src = String::from(
        r#"use roles { owner }

public workflow quick() -> Text {
  let all = for n in [1, 2, 3, 4, 5, 6, 7, 8] parallel 8 {
    let next = n + 1
    yield next
  }
  return "done {all.len()}"
}

public workflow asks() -> Text {
  ask owner -> ok: Approval { label: "go on?" }
  return "answered"
}
"#,
    );
    src.push_str(extra);
    for w in 0..WORKFLOWS {
        src.push_str(&format!("\nworkflow w{w}(a: Int, b: Text) -> Text {{\n"));
        for s in 0..40 {
            src.push_str(&format!(
                "  say \"{{a}} and {{b}}: {{a + {s}}}, {{a * {s}}}, {{a - {s}}}, {{b}}\"\n"
            ));
        }
        src.push_str("  return b\n}\n");
    }
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("main.leash"), src).unwrap();
}

const WORKFLOWS: usize = 300;

fn serve(program: &Path, runs: &Path) -> Server {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let child = Command::new(env!("CARGO_BIN_EXE_leash"))
        .arg("serve")
        .arg(program)
        .args(["--port", &port.to_string(), "--runs"])
        .arg(runs)
        .env("LEASH_SWEEP_SECS", "1")
        .env_remove("LEASH_TOKEN")
        .env_remove("MALLOC_ARENA_MAX")
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let mut s = Server(child, port);
    let end = Instant::now() + Duration::from_secs(120);
    while ureq::get(&format!("http://127.0.0.1:{port}/tenants"))
        .call()
        .is_err()
    {
        assert!(
            s.0.try_wait().unwrap().is_none() && Instant::now() < end,
            "the server did not come up"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    s
}

/// Runs, their parallel branches and new tenants are given the one program
/// the server holds. Before, each of them copied it: this test then ended at
/// several times what the server began with.
#[test]
fn runs_branches_and_tenants_share_one_program() {
    let at = std::env::temp_dir().join(format!("leash-serve-memory-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&at);
    let (prog, runs) = (at.join("prog"), at.join("runs"));
    program(&prog, "");
    let s = serve(&prog, &runs);
    // The first run of all reads the copy of the program back, once.
    let first = s.begin("t0", "quick");
    s.until("t0", &first, "done");
    let (began, most) = s.held();
    for round in 0..5 {
        let ids: Vec<(String, String)> = (0..8)
            .map(|n| {
                let t = format!("t{}", round * 8 + n);
                let id = s.begin(&t, if n % 2 == 0 { "quick" } else { "asks" });
                (t, id)
            })
            .collect();
        for (n, (t, id)) in ids.iter().enumerate() {
            s.until(t, id, if n % 2 == 0 { "done" } else { "waiting" });
        }
    }
    let (now, peak) = s.held();
    println!(
        "began {began} MB (at most {most}), after 40 runs of 40 tenants {now} MB (at most {peak})"
    );
    assert!(
        peak <= most + 60,
        "40 runs took {} MB more than the first one did ({most} MB)",
        peak - most
    );
    drop(s);

    // The program changes: every tenant has a run on the version before, and
    // the server reads that version once for all of them.
    program(
        &prog,
        "\n// another version\nworkflow more() -> Text { return \"more\" }\n",
    );
    let s = serve(&prog, &runs);
    std::thread::sleep(Duration::from_secs(6));
    for n in (1..40).step_by(2) {
        let url = format!("http://127.0.0.1:{}/tenants/t{n}/runs", s.1);
        let seen: Value = ureq::get(&url).call().unwrap().into_json().unwrap();
        assert_eq!(seen["runs"][0]["state"], "waiting", "{seen}");
        assert_eq!(seen["runs"][0]["newest"], false, "{seen}");
    }
    let (now, peak) = s.held();
    println!("with 20 tenants on an earlier version: {now} MB (at most {peak})");
    assert!(
        peak <= most * 2 + 60,
        "20 tenants on one earlier version took {peak} MB; one run took {most} MB"
    );
    drop(s);
    let _ = std::fs::remove_dir_all(&at);
}
