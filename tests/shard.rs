//! Tenants shared out among processes (`leash serve --shard i/n`): each
//! process serves the tenants of its shard, and a call for another's is
//! refused before anything of the tenant is made. In a binary of its own,
//! since the shard is the process's.

use serde_json::Value;
use std::net::TcpStream;
use std::path::PathBuf;
use std::time::Duration;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-shard-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn put(url: &str) -> (u16, Value) {
    let resp = match ureq::put(url).timeout(Duration::from_secs(20)).call() {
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

#[test]
fn a_shard_serves_its_own_tenants_and_sends_the_others_away() {
    let src = r#"
use roles { owner }

workflow main() -> Text {
  access { run: [owner] }
  return "hello"
}
"#;
    let d = dir("program");
    std::fs::write(d.join("main.leash"), src).unwrap();
    let program = leash::Program::load(&d.join("main.leash").to_string_lossy()).unwrap();
    let ids: Vec<String> = (0..40).map(|n| format!("shop-{n}")).collect();
    let mine = ids
        .iter()
        .find(|i| leash::tenant::shard_of(i, 2) == 1)
        .unwrap();
    let theirs = ids
        .iter()
        .find(|i| leash::tenant::shard_of(i, 2) == 0)
        .unwrap();
    assert_eq!(leash::tenant::shard_of("default", 2), 0);
    assert_eq!(leash::tenant::shard_of("anything", 1), 0);

    // A tenant left in the folder by another shard is not started here.
    let runs = dir("runs");
    std::fs::create_dir_all(runs.join("tenants").join(theirs)).unwrap();
    leash::serve::shard(1, 2);
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let r = runs.to_string_lossy().to_string();
    std::thread::spawn(move || {
        leash::serve::serve(program, &r, &format!("127.0.0.1:{port}")).unwrap();
    });
    for _ in 0..300 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let base = format!("http://127.0.0.1:{port}");

    // Provisioned before it has begun anything: its folder is made.
    let (code, v) = put(&format!("{base}/tenants/{mine}"));
    assert_eq!(code, 200, "{v}");
    assert!(runs.join("tenants").join(mine).is_dir());
    // Twice is the same.
    assert_eq!(put(&format!("{base}/tenants/{mine}")).0, 200);

    // Another shard's: 421, naming the shard, and nothing made.
    let (code, v) = put(&format!(
        "{base}/tenants/{}",
        ids.iter()
            .filter(|i| leash::tenant::shard_of(i, 2) == 0)
            .nth(1)
            .unwrap()
    ));
    assert_eq!(code, 421, "{v}");
    assert!(v["error"].as_str().unwrap().contains("shard 0 of 2"), "{v}");
    // Even the one whose folder is there: a call for it begins nothing here.
    let resp = ureq::post(&format!("{base}/tenants/{theirs}/runs"))
        .timeout(Duration::from_secs(20))
        .send_string(r#"{"workflow": "main", "inputs": {}, "as": "owner"}"#);
    let code = match resp {
        Ok(r) => r.status(),
        Err(ureq::Error::Status(c, _)) => c,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(code, 421);
    let journals = std::fs::read_dir(runs.join("tenants").join(theirs))
        .unwrap()
        .count();
    assert_eq!(journals, 0, "nothing of another shard's tenant is made");

    // The command line says which shard serves a tenant, for a proxy.
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["shard", mine, "2"])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "1");
}
