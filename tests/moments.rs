//! Times shorter than a second, and a key typed at the terminal.

use leash::Program;

fn played(src: &str) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    for r in p.test() {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
}

fn refused(src: &str, why: &str) {
    let errs = Program::parse(src).err().unwrap_or_default().join("\n");
    assert!(errs.contains(why), "{errs}");
}

#[test]
fn a_moment_is_read_to_the_millisecond_and_moved_by_it() {
    played(
        r#"
use roles { owner }
main(from: Text = "2027-01-01T10:00:00Z") -> Text {
  let a = now("ms")
  wait 250ms
  let b = now("ms")
  wait 3 * 200ms
  let c = now()
  wait until b.add_seconds(2)
  let d = now("ms")
  return "{a} {b} {a.ms_until(b)} {c} {d} {a.is_before(b)} {b.add_ms(-250)} {b.add_ms(750)}"
}
test "less than a second" {
  run main() as owner
  clock "2027-01-01T10:00:00Z"
  expect result == "2027-01-01T10:00:00.000Z 2027-01-01T10:00:00.250Z 250 2027-01-01T10:00:00Z 2027-01-01T10:00:02.250Z true 2027-01-01T10:00:00Z 2027-01-01T10:00:01Z"
}
"#,
    );
    let one = |step: &str| format!("main -> Text {{\n  {step}\n  return \"x\"\n}}");
    refused(&one("let a = now(\"s\")"), "`let a = now(\"ms\")`");
    refused(
        &one("let a = now(\"ms\").add_ms(3)"),
        "`let a = now(\"ms\")`",
    );
}

/// A question answered with nothing: taken where its type says so, refused as
/// it is given where it does not.
#[test]
fn nothing_is_an_answer_where_the_question_takes_it() {
    let src = |ty: &str| {
        format!(
            r#"
use roles {{ owner }}
main -> Text {{
  ask owner -> v: {ty} {{ label: "Which?" }}
  return "got {{v}}"
}}
test "none" {{
  run main() as owner
  answer v with provide none
  expect result.starts_with("got")
}}
"#
        )
    };
    played(&src("Json?"));
    let p = Program::parse(&src("Json")).unwrap();
    let said = p.test()[0].failures.join("\n");
    assert!(
        said.contains("was given nothing") && said.contains("`Json?`"),
        "{said}"
    );
}

/// `leash run` where a key is missing asks whoever is at the terminal, shows
/// nothing of what is typed, and leaves the terminal as it was.
#[cfg(target_os = "linux")]
#[test]
fn a_missing_key_is_asked_at_the_terminal() {
    use std::io::{Read, Write};
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::time::{Duration, Instant};

    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = server.local_addr().unwrap();
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for s in server.incoming() {
            let mut s = s.unwrap();
            let mut got = vec![0; 8192];
            let n = s.read(&mut got).unwrap_or(0);
            tell.send(String::from_utf8_lossy(&got[..n]).to_string())
                .unwrap();
            let body = "\"seen\"";
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let dir = std::env::temp_dir().join(format!("leash-typed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("main.leash"),
        format!(
            r#"api thing {{ url: "http://{at}"  key: TYPED_KEY  tool look() -> Text get "/look" "Looks." }}
main -> Text {{ call look() -> x: Text  return x }}
"#
        ),
    )
    .unwrap();
    let play = |typed: &[u8]| -> (bool, String) {
        let (mut ours, mut theirs) = (0, 0);
        // SAFETY: two descriptors are written, and owned below.
        let opened = unsafe {
            libc::openpty(
                &mut ours,
                &mut theirs,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(opened, 0);
        let (ours, theirs) = unsafe { (OwnedFd::from_raw_fd(ours), OwnedFd::from_raw_fd(theirs)) };
        let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
            .args(["run", "main.leash", "--view", "lines"])
            .current_dir(&dir)
            .env_remove("TYPED_KEY")
            .stdin(theirs.try_clone().unwrap())
            .stdout(theirs.try_clone().unwrap())
            .stderr(theirs.try_clone().unwrap())
            .spawn()
            .unwrap();
        let mut term = std::fs::File::from(ours);
        let mut read = term.try_clone().unwrap();
        let shown = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let into = shown.clone();
        std::thread::spawn(move || {
            let mut buf = [0; 1024];
            while let Ok(n) = read.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let more = String::from_utf8_lossy(&buf[..n]).to_string();
                into.lock().unwrap().push_str(&more);
            }
        });
        let began = Instant::now();
        while !shown.lock().unwrap().contains("not kept): ") {
            assert!(
                began.elapsed() < Duration::from_secs(30),
                "{}",
                shown.lock().unwrap()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        term.write_all(typed).unwrap();
        let ok = child.wait().unwrap().success();
        // Its echo is on again.
        let mut now: libc::termios = unsafe { std::mem::zeroed() };
        use std::os::fd::AsRawFd;
        assert_eq!(unsafe { libc::tcgetattr(theirs.as_raw_fd(), &mut now) }, 0);
        assert_ne!(now.c_lflag & libc::ECHO, 0, "the terminal was left silent");
        std::thread::sleep(Duration::from_millis(100));
        let said = shown.lock().unwrap().clone();
        (ok, said)
    };
    let (ok, said) = play(b"open-sesamee\x7f\n");
    assert!(ok, "{said}");
    assert!(
        said.contains("TYPED_KEY, for tools thing") && !said.contains("sesame"),
        "{said}"
    );
    let asked = told.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(asked.contains("Bearer open-sesame\r\n"), "{asked}");
    // Ctrl-C: nothing is run, and it says what is missing.
    let (ok, said) = play(b"open\x03");
    assert!(
        !ok && said.contains("needs the variable TYPED_KEY"),
        "{said}"
    );
    assert!(told.try_recv().is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
