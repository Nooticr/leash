//! A key is never written in a journal, and the run that goes on from the
//! journal has the value it had: its mark stands for the key where the engine
//! took it out, and nowhere else. (What a tool was opened with, its own answer
//! never says back: see `a_key_said_back_is_cut_out_of_the_answer`.)

use std::path::{Path, PathBuf};
use std::process::Command;

const PROGRAM: &str = r#"use roles { owner }
tools cli { allow: ["python3" as send] root: "." paths: any env: [SHOP_TOKEN] }
tools kept { allow: ["python3" as look] root: "." paths: any }
main(note: Text) {
  call look(args: ["-c", "import sys; sys.stdout.write(open('link.txt').read())"]) -> link: Text
  ask owner -> ok: Approval { label: "Send it?" }
  call send(args: ["-c", "import sys; open('sent.txt', 'w').write('|'.join(sys.argv[1:]))", link, note]) -> sent: Text
  return "sent"
}
"#;

fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-keysback-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), PROGRAM).unwrap();
    std::fs::write(d.join("link.txt"), "id=tok-12345678&x=1").unwrap();
    d
}

/// With the key that the program names, and one of the machine that it does
/// not.
fn leash(d: &Path, other: Option<&str>, args: &[&str]) -> (bool, String) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
    c.current_dir(d).args(args);
    c.env("SHOP_TOKEN", "tok-12345678");
    c.env_remove("KEYS_BACK_OTHER_TOKEN");
    if let Some(k) = other {
        c.env("KEYS_BACK_OTHER_TOKEN", k);
    }
    let out = c.output().unwrap();
    let said = [out.stdout, out.stderr].concat();
    (
        out.status.success(),
        String::from_utf8_lossy(&said).into_owned(),
    )
}

/// Begins the run, and says yes to its question.
fn asked(d: &Path, other: Option<&str>, note: &str) {
    let begin = ["run", ".", note, "--journal", "run.jsonl"];
    let (_, said) = leash(d, other, &begin);
    assert!(said.contains("waiting"), "{said}");
    let answer = ["answer", "run.jsonl", "1.2", "approve", "--as", "owner"];
    let (ok, said) = leash(d, other, &[&answer[..], &["--program", "."]].concat());
    assert!(ok, "{said}");
}

#[test]
fn a_run_that_goes_on_has_the_value_it_had() {
    let d = folder("goes-on");
    asked(&d, None, "note=[secret:SHOP_TOKEN]");
    let go_on = ["run", ".", "--journal", "run.jsonl"];
    let (ok, said) = leash(&d, None, &go_on);
    assert!(ok, "{said}");
    // The words that somebody sent are words: no key is put in their place.
    let sent = std::fs::read_to_string(d.join("sent.txt")).unwrap();
    assert_eq!(sent, "id=tok-12345678&x=1|[secret:SHOP_TOKEN]");
    // And the journal never had it.
    let journal = std::fs::read_to_string(d.join("run.jsonl")).unwrap();
    assert!(!journal.contains("tok-12345678"), "{journal}");
    assert!(journal.contains("id=[secret:SHOP_TOKEN]&x=1"), "{journal}");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_key_that_is_gone_stops_the_run() {
    let d = folder("gone");
    asked(&d, Some("other-1234"), "note=it was other-1234");
    let go_on = ["run", ".", "--journal", "run.jsonl"];
    let (ok, said) = leash(&d, None, &go_on);
    assert!(!ok, "{said}");
    assert!(said.contains("`KEYS_BACK_OTHER_TOKEN`"), "{said}");
    assert!(!d.join("sent.txt").exists(), "{said}");
    // The run has not failed: it goes on once there is one, and one renewed
    // meanwhile is what it sends.
    let (ok, said) = leash(&d, Some("other-5678"), &go_on);
    assert!(ok, "{said}");
    let sent = std::fs::read_to_string(d.join("sent.txt")).unwrap();
    assert_eq!(sent, "id=tok-12345678&x=1|it was other-5678");
    let _ = std::fs::remove_dir_all(d);
}
