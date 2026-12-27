//! Some services have their caller's key in the address itself (a bot's, a
//! hook's, a hosted tool server's). An address that a variable holds is not
//! written down beyond its host.

use leash::{Engine, LiveHost, Outcome, Program};
use serde_json::json;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;

#[test]
fn a_key_in_an_address_reaches_no_journal_and_no_message() {
    let on = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = on.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in on.incoming().flatten() {
            let mut r = BufReader::new(s);
            let mut n = 0;
            loop {
                let mut l = String::new();
                if r.read_line(&mut l).unwrap_or(0) < 3 {
                    break;
                }
                if let Some(v) = l.to_lowercase().strip_prefix("content-length:") {
                    n = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; n];
            r.read_exact(&mut body).unwrap();
            let said = r#"{"description": "chat not found"}"#;
            let _ = write!(
                r.get_mut(),
                "HTTP/1.1 400 Bad Request\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{said}",
                said.len()
            );
        }
    });
    std::env::set_var(
        "HELD_BOT_URL",
        format!("http://127.0.0.1:{port}/bot7:AAHsecret"),
    );
    let gone = TcpListener::bind("127.0.0.1:0").unwrap();
    std::env::set_var(
        "HELD_GONE_URL",
        format!("http://{}/hooks/T01/AAHsecret", gone.local_addr().unwrap()),
    );
    drop(gone);
    let p = Program::parse(
        r#"use roles { owner }
api bot {
  url: HELD_BOT_URL
  tool send(chat: Int) -> Text post "/sendMessage" "Sends a message."
}
api hook {
  url: HELD_GONE_URL
  tries: 1
  tool ring() -> Text post "/" "Rings."
}
workflow main(which: Text) -> Text {
  if which == "bot" {
    call send(chat: 1) -> a: Text {
      on fail { notify owner "It was not sent: {failure_reason}"  abort }
    }
    return a
  }
  call ring() -> b: Text {
    on fail { notify owner "It was not sent: {failure_reason}"  abort }
  }
  return b
}
"#,
    )
    .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for (which, at) in [("bot", "/…/sendMessage"), ("hook", "/…")] {
        let path = std::env::temp_dir().join(format!("leash-held-{}-{which}", std::process::id()));
        let path = path.to_string_lossy().to_string();
        let _ = std::fs::remove_file(&path);
        let r = Engine::new(&p, LiveHost::new(&p.file))
            .journal(&path)
            .run(None, &json!({"which": which}), &json!({}), "owner")
            .unwrap();
        let Outcome::Failed(why) = &r.outcome else {
            panic!("{:?}", r.outcome)
        };
        assert!(why.contains(at), "{why}");
        let all = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(all.contains("notify.sent"), "{all}");
        assert!(
            !all.contains("AAHsecret") && !why.contains("AAHsecret"),
            "{all}"
        );
    }
}
