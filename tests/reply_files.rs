//! A whole reply (`-> HttpReply`) that is no text: a picture, a PDF. Its
//! bytes are kept as a file, and a route can send that file on.

mod support_port;

use leash::Program;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

/// The first bytes of a picture, and more that no text holds.
const PICTURE: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\xff\xfe\xfd";

/// A service that gives one thing at each address.
fn service() -> u16 {
    let at = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in at.incoming().flatten() {
            let mut r = BufReader::new(&s);
            let mut first = String::new();
            r.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap() == 0 || line.trim().is_empty() {
                    break;
                }
            }
            let (kind, body): (&str, &[u8]) = match first.split(' ').nth(1).unwrap() {
                "/picture" => ("image/png", PICTURE),
                "/unnamed" => ("application/octet-stream", PICTURE),
                "/drawing" => ("image/svg+xml", b"<svg/>"),
                "/old" => ("text/plain; charset=iso-8859-1", b"caf\xe9"),
                _ => ("application/json", b"{\"ok\":true}"),
            };
            let mut out = &s;
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            let _ = out.write_all(&[head.as_bytes(), body].concat());
        }
    });
    port
}

#[test]
fn what_is_no_text_is_kept_as_a_file_and_can_be_sent_on() {
    let from = service();
    let dir = std::env::temp_dir().join(format!("leash-reply-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("notes.txt"), "not for you").unwrap();
    let main = dir.join("main.leash");
    std::fs::write(
        &main,
        format!(
            r#"use roles {{ visitor }}
api store {{
  url: "http://127.0.0.1:{from}"
  tool thing(name: Text) -> HttpReply get "/{{name}}" "What there is."
}}
workflow passed(name: Text) -> HttpReply {{
  route get "/things/{{name}}" as visitor {{ open: yes }}
  call thing(name: name) -> r: HttpReply
  return r
}}
workflow said(name: Text) -> Text {{
  route get "/said/{{name}}" as visitor {{ open: yes  reply: text }}
  call thing(name: name) -> r: HttpReply
  return "{{r.status}} {{r.body}} {{r.file.exists}}"
}}
workflow other() -> HttpReply {{
  route get "/other" as visitor {{ open: yes }}
  return HttpReply {{ status: 200, body: "", file: "notes.txt" }}
}}
"#
        ),
    )
    .unwrap();
    let program = Program::load(&main.to_string_lossy()).unwrap_or_else(|e| panic!("{e:?}"));
    let port = support_port::free_port();
    let runs = dir.join("runs").to_string_lossy().to_string();
    std::fs::create_dir_all(&runs).unwrap();
    std::env::set_var("LEASH_TOKEN", "k");
    std::thread::spawn(move || {
        leash::serve::serve(program, &runs, &format!("127.0.0.1:{port}")).unwrap();
    });
    for _ in 0..200 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let ask = |path: &str| {
        let r = ureq::get(&format!("http://127.0.0.1:{port}{path}"))
            .timeout(Duration::from_secs(20))
            .call();
        let r = match r {
            Ok(r) | Err(ureq::Error::Status(_, r)) => r,
            Err(e) => panic!("{path}: {e}"),
        };
        let (code, kind) = (r.status(), r.content_type().to_string());
        let mut bytes = vec![];
        r.into_reader().read_to_end(&mut bytes).unwrap();
        (code, kind, bytes)
    };
    let words = |path: &str| String::from_utf8(ask(path).2).unwrap();
    assert_eq!(words("/said/picture"), "200  true");
    assert_eq!(words("/said/unnamed"), "200  true");
    assert_eq!(words("/said/drawing"), "200 <svg/> false");
    assert_eq!(words("/said/old"), "200 café false");
    assert_eq!(words("/said/any"), "200 {\"ok\":true} false");
    let whole = (200, "image/png".to_string(), PICTURE.to_vec());
    assert_eq!(ask("/things/picture"), whole);
    // Only what is kept under `out/files/` is sent.
    let (code, _, said) = ask("/other");
    assert_eq!(code, 500);
    assert!(!String::from_utf8_lossy(&said).contains("not for you"));
    let _ = std::fs::remove_dir_all(&dir);
}
