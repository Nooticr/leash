//! `leash serve` over HTTPS (`--tls-cert`, `--tls-key`): the routes answer
//! over TLS, tokens and all, and a caller that speaks plain HTTP to it is
//! answered nothing. A test binary of its own: TLS is set for the process.
//!
//! `tests/fixtures/tls` holds a certificate for `localhost` and 127.0.0.1
//! and its key, signed by a CA made for these tests (`ca.pem`, whose key was
//! thrown away), all with `openssl` and `-days 36500`. The key guards
//! nothing.

mod support_port;

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};
use serde_json::Value;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const SHOP: &str = r#"
use roles { owner }
workflow hello(name: Text = "you") -> Text {
  access { run: [owner]  watch: [owner] }
  return "hello {name}"
}

workflow big() -> Int {
  access { run: [owner]  watch: [owner] }
  let parts = for i in range(1, 40) {
    let chunk = "x".repeat(1000000)
    say "{chunk}"
    yield chunk.len
  }
  return parts.len
}
"#;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/tls")
        .join(name)
}

fn client() -> Arc<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    for c in CertificateDer::pem_file_iter(fixture("ca.pem")).unwrap() {
        roots.add(c.unwrap()).unwrap();
    }
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    Arc::new(
        rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    )
}

/// One request over TLS, the connection closed after it: status and body.
fn https(port: u16, method: &str, path: &str, token: &str, body: &str) -> (u16, Value) {
    let tcp = TcpStream::connect(("127.0.0.1", port)).unwrap();
    tcp.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let conn = rustls::ClientConnection::new(client(), ServerName::try_from("localhost").unwrap())
        .unwrap();
    let mut tls = rustls::StreamOwned::new(conn, tcp);
    write!(
        tls,
        "{method} {path} HTTP/1.1\r\nhost: localhost\r\nauthorization: Bearer {token}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut raw = Vec::new();
    // A close without the alert ends the answer as well as one with it.
    let _ = tls.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw).to_string();
    let status: u16 = text
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or_else(|| panic!("no status in {text:?}"));
    let body = text.split_once("\r\n\r\n").map(|x| x.1).unwrap_or("");
    (status, serde_json::from_str(body).unwrap_or(Value::Null))
}

#[test]
fn the_server_answers_over_tls_and_not_in_the_clear() {
    std::env::set_var("LEASH_TOKEN", "tls-operator");
    leash::serve_tls::configure(&fixture("cert.pem"), &fixture("key.pem")).unwrap();
    // Asked twice in one process: refused, not changed under the servers.
    assert!(leash::serve_tls::configure(&fixture("cert.pem"), &fixture("key.pem")).is_err());
    let d = std::env::temp_dir().join(format!("leash-tls-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), SHOP).unwrap();
    let program = leash::Program::load(&d.to_string_lossy()).unwrap();
    let port = support_port::free_port();
    let runs = d.join("runs").to_string_lossy().to_string();
    std::thread::spawn(move || {
        leash::serve::serve(program, &runs, &format!("127.0.0.1:{port}")).unwrap();
    });
    for _ in 0..300 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let (code, v) = https(port, "GET", "/workflows", "tls-operator", "");
    assert_eq!(code, 200, "{v}");
    assert!(v.to_string().contains("hello"), "{v}");
    let (code, v) = https(
        port,
        "POST",
        "/runs",
        "tls-operator",
        r#"{"workflow": "hello", "inputs": {"name": "tls"}, "as": "owner"}"#,
    );
    assert_eq!(code, 201, "{v}");
    let (code, _) = https(port, "GET", "/workflows", "a wrong token", "");
    assert_eq!(code, 401);
    // Plain HTTP to a TLS server: no answer it could read as one.
    let mut plain = TcpStream::connect(("127.0.0.1", port)).unwrap();
    plain
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    plain
        .write_all(b"GET /workflows HTTP/1.1\r\nhost: localhost\r\nauthorization: Bearer tls-operator\r\n\r\n")
        .unwrap();
    let mut got = Vec::new();
    let _ = plain.read_to_end(&mut got);
    assert!(
        !String::from_utf8_lossy(&got).contains("hello"),
        "a plain caller was answered in the clear"
    );
    // Two requests on one TLS connection: the second is read from what the
    // session already holds, and answered.
    let tcp = TcpStream::connect(("127.0.0.1", port)).unwrap();
    tcp.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let conn = rustls::ClientConnection::new(client(), ServerName::try_from("localhost").unwrap())
        .unwrap();
    let mut tls = rustls::StreamOwned::new(conn, tcp);
    let one = "GET /health HTTP/1.1\r\nhost: localhost\r\n\r\n";
    let last = "GET /workflows HTTP/1.1\r\nhost: localhost\r\nauthorization: Bearer tls-operator\r\nconnection: close\r\n\r\n";
    tls.write_all(format!("{one}{last}").as_bytes()).unwrap();
    let mut raw = Vec::new();
    let _ = tls.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw);
    assert_eq!(text.matches("HTTP/1.1 200").count(), 2, "{text}");

    // A caller that sends its handshake a byte every two seconds, each
    // read well within the limit, is closed once the whole handshake has
    // taken ten seconds: it does not hold a thread for as long as it likes.
    let slow = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let mut reader = slow.try_clone().unwrap();
    let began = std::time::Instant::now();
    let closed = std::thread::spawn(move || {
        let mut sink = Vec::new();
        let _ = reader.read_to_end(&mut sink);
        began.elapsed()
    });
    let mut writer = slow;
    let hello = [
        0x16u8, 0x03, 0x01, 0x00, 0xff, 0x01, 0x00, 0x00, 0xfb, 0x03, 0x03, 0, 0,
    ];
    for b in hello.iter().cycle().take(14) {
        if closed.is_finished() || writer.write_all(&[*b]).is_err() {
            break;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    let _ = writer.shutdown(std::net::Shutdown::Write);
    let after = closed.join().unwrap();
    assert!(
        after < Duration::from_secs(15),
        "a slow handshake held its connection for {after:?}"
    );

    // A caller that stops reading a large answer: once the handshake is
    // done, a write still waits no longer than the server's limit (half a
    // second here, a minute by default), and the connection is closed;
    // read later, the answer stops short. The system holds some megabytes
    // for whoever does not read, and takes a little more once or twice when
    // it seemed full: it is closed after about three times the limit.
    // The limit is the process's: put back when this test ends, passed or
    // not, so no other test in this binary inherits it.
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            leash::serve_ops::set_write_within(leash::serve_ops::WRITE_WITHIN);
        }
    }
    let _restore = Restore;
    leash::serve_ops::set_write_within(Duration::from_millis(500));
    let (code, v) = https(
        port,
        "POST",
        "/runs",
        "tls-operator",
        r#"{"workflow": "big", "as": "owner"}"#,
    );
    assert_eq!(code, 201, "{v}");
    let run = v["id"].as_str().unwrap().to_string();
    let tcp = TcpStream::connect(("127.0.0.1", port)).unwrap();
    tcp.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let conn = rustls::ClientConnection::new(client(), ServerName::try_from("localhost").unwrap())
        .unwrap();
    let mut tls = rustls::StreamOwned::new(conn, tcp);
    write!(
        tls,
        "GET /runs/{run}/events?as=owner HTTP/1.1\r\nhost: localhost\r\nauthorization: Bearer tls-operator\r\n\r\n"
    )
    .unwrap();
    tls.flush().unwrap();
    // It reads no further than the first words of the answer: on a busy
    // machine these alone may take the server a while.
    tls.sock
        .set_read_timeout(Some(Duration::from_secs(120)))
        .unwrap();
    let mut first = [0; 64];
    let n = tls.read(&mut first).unwrap();
    let mut raw = first[..n].to_vec();
    tls.sock
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    std::thread::sleep(Duration::from_secs(8));
    let _ = tls.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw);
    assert!(
        text.starts_with("HTTP/1.1 200"),
        "{}",
        &text[..text.len().min(200)]
    );
    assert!(
        !text.contains("run.done"),
        "a caller that did not read was sent the whole feed ({} bytes): the write waited for it",
        raw.len()
    );
}
