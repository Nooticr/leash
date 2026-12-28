//! `tls bank { hosts: [...] cert: … key: … ca: … }`: what a program shows of
//! itself at the hosts it names, and whose word it takes for theirs.

use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/tls")
        .join(name)
}

#[allow(deprecated)]
fn ring() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// Lets in whoever shows a certificate and has its key.
#[derive(Debug)]
struct Anybody;

impl ClientCertVerifier for Anybody {
    fn root_hint_subjects(&self) -> &[rustls::DistinguishedName] {
        &[]
    }
    fn client_auth_mandatory(&self) -> bool {
        false
    }
    fn verify_client_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        let all = ring().signature_verification_algorithms;
        rustls::crypto::verify_tls12_signature(m, c, d, &all)
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        let all = ring().signature_verification_algorithms;
        rustls::crypto::verify_tls13_signature(m, c, d, &all)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        ring().signature_verification_algorithms.supported_schemes()
    }
}

/// What was asked, and whether a certificate was shown with it.
type Asked = Arc<Mutex<Vec<(String, bool)>>>;

fn asks_for_one(cert: &Path, key: &Path) -> Arc<rustls::ServerConfig> {
    let certs = CertificateDer::pem_file_iter(cert).unwrap();
    let key = PrivateKeyDer::from_pem_file(key).unwrap();
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(ring()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_client_cert_verifier(Arc::new(Anybody))
        .with_single_cert(certs.map(Result::unwrap).collect(), key)
        .unwrap();
    Arc::new(config)
}

/// A service of this test, over TLS: its port, and what it was asked.
fn service() -> (u16, Asked) {
    let config = asks_for_one(&fixture("cert.pem"), &fixture("key.pem"));
    let on = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = on.local_addr().unwrap().port();
    let asked = Asked::default();
    let seen = asked.clone();
    std::thread::spawn(move || {
        for s in on.incoming().flatten() {
            let (config, seen) = (config.clone(), seen.clone());
            std::thread::spawn(move || answer(s, config, seen));
        }
    });
    (port, asked)
}

fn answer(s: std::net::TcpStream, config: Arc<rustls::ServerConfig>, seen: Asked) {
    let c = rustls::ServerConnection::new(config).unwrap();
    let mut t = rustls::StreamOwned::new(c, s);
    let (mut held, mut buf) = (vec![], [0; 4096]);
    loop {
        // One request: its head, then as much as it says of its body.
        let text = String::from_utf8_lossy(&held).into_owned();
        let whole = text.split_once("\r\n\r\n").and_then(|(head, body)| {
            let long = (head.to_ascii_lowercase().lines()).find_map(|l| {
                l.strip_prefix("content-length:")?
                    .trim()
                    .parse::<usize>()
                    .ok()
            });
            (body.len() >= long.unwrap_or(0)).then(|| (head.to_string(), body.to_string()))
        });
        let Some((head, body)) = whole else {
            match t.read(&mut buf) {
                Ok(n) if n > 0 => held.extend_from_slice(&buf[..n]),
                _ => return,
            }
            continue;
        };
        held.clear();
        let shown = t.conn.peer_certificates().is_some_and(|c| !c.is_empty());
        let line = head.lines().next().unwrap_or("").to_string();
        let path = line.split(' ').nth(1).unwrap_or("").to_string();
        seen.lock().unwrap().push((path.clone(), shown));
        let said = match path.as_str() {
            "/token" => json!({"access_token": "t0k", "token_type": "bearer", "expires_in": 600}),
            "/mcp" => {
                let ask: Value = serde_json::from_str(&body).unwrap_or_default();
                let result = match ask["method"].as_str().unwrap_or("") {
                    "initialize" => {
                        json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "t", "version": "1"}})
                    }
                    "tools/list" => {
                        json!({"tools": [{"name": "rate", "description": "A rate.", "inputSchema": {"type": "object", "properties": {}}}]})
                    }
                    "tools/call" => json!({"content": [{"type": "text", "text": "4.5"}]}),
                    _ => json!({}),
                };
                match ask["method"].as_str() {
                    Some("server/discover") => {
                        json!({"jsonrpc": "2.0", "id": ask["id"], "error": {"code": -32601, "message": "unknown"}})
                    }
                    _ => json!({"jsonrpc": "2.0", "id": ask["id"], "result": result}),
                }
            }
            _ => json!({"shown": shown}),
        };
        let said = said.to_string();
        let _ = write!(
            t,
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{said}",
            said.len()
        );
        let _ = t.flush();
    }
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str, program: &str) -> Folder {
        let d = std::env::temp_dir().join(format!("leash-own-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("certs")).unwrap();
        for f in ["ca.pem", "cert.pem"] {
            std::fs::copy(fixture(f), d.join("certs").join(f)).unwrap();
        }
        std::fs::write(d.join("main.leash"), program).unwrap();
        Folder(d)
    }

    fn leash(&self, args: &[&str], vars: &[(&str, &str)]) -> (bool, String) {
        let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
        c.current_dir(&self.0).args(args);
        for v in ["BANK_CERT", "BANK_KEY", "SSL_CERT_FILE"] {
            c.env_remove(v);
        }
        let Output {
            status,
            stdout,
            stderr,
        } = c.envs(vars.iter().copied()).output().unwrap();
        let said = String::from_utf8_lossy(&stdout) + String::from_utf8_lossy(&stderr);
        (status.success(), said.into_owned())
    }

    fn run(&self, vars: &[(&str, &str)]) -> (bool, String) {
        self.leash(
            &[
                "run", ".", "--as", "owner", "--runs", "runs", "--quiet", "yes",
            ],
            vars,
        )
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn bank(port: u16, tls: &str) -> String {
    format!(
        r#"use roles {{ owner }}
type Seen {{ shown: Bool }}
{tls}
api accounts {{
  url: "https://localhost:{port}"
  tries: 1
  tool balance() -> Seen reads get "/balance" "The balance."
}}
main() -> Text {{
  call balance() -> a: Seen
  return "shown {{a.shown}}"
}}
"#
    )
}

const TLS: &str = r#"tls bank {
  hosts: ["localhost"]
  cert: BANK_CERT
  key: BANK_KEY
  ca: "certs/ca.pem"
}"#;

fn path(name: &str) -> String {
    fixture(name).to_string_lossy().into_owned()
}

#[test]
fn a_certificate_is_shown_to_the_hosts_that_are_named() {
    let (port, _) = service();
    let f = Folder::new("shown", &bank(port, TLS));
    // The variables hold the paths of the files.
    let (ok, said) = f.run(&[
        ("BANK_CERT", &path("cert.pem")),
        ("BANK_KEY", &path("key.pem")),
    ]);
    assert!(ok && said.contains("shown true"), "{said}");
    // Or what is in them, on several lines or with `\n` between them.
    let text = |n: &str| std::fs::read_to_string(fixture(n)).unwrap();
    let one_line = text("key.pem").replace('\n', "\\n");
    for key in [text("key.pem"), one_line] {
        let (ok, said) = f.run(&[("BANK_CERT", &text("cert.pem")), ("BANK_KEY", &key)]);
        assert!(ok && said.contains("shown true"), "{said}");
    }
    // The run's journal holds neither.
    for e in std::fs::read_dir(f.0.join("runs")).unwrap().flatten() {
        if e.path().is_file() {
            let kept = std::fs::read_to_string(e.path()).unwrap();
            assert!(!kept.contains("PRIVATE KEY"), "{kept}");
        }
    }
    // What the program needs says it, and nothing begins without it.
    let (ok, said) = f.run(&[("BANK_CERT", &path("cert.pem"))]);
    let needs = "tls bank (the key of its certificate) needs the variable BANK_KEY";
    assert!(!ok && said.contains(needs), "{said}");
}

/// Whose word is taken: the authority the block names, and no other.
#[test]
fn the_authority_of_a_host_is_the_one_that_is_named() {
    let (port, _) = service();
    let own = "tls bank { hosts: [\"localhost\"]  ca: \"certs/ca.pem\" }";
    let f = Folder::new("own-ca", &bank(port, own));
    let (ok, said) = f.run(&[]);
    assert!(ok && said.contains("shown false"), "{said}");
    // One the machine does not know is not believed where nothing is said.
    let f = Folder::new("no-ca", &bank(port, ""));
    let (ok, said) = f.run(&[]);
    assert!(!ok && said.contains("UnknownIssuer"), "{said}");
    // And one the machine knows is not, where the program names another.
    let other = "tls bank { hosts: [\"localhost\"]  ca: OTHER_CA }";
    let f = Folder::new("other-ca", &bank(port, other));
    let its = path("cert.pem");
    let (ok, said) = f.run(&[("OTHER_CA", &its), ("SSL_CERT_FILE", &path("ca.pem"))]);
    assert!(!ok && !said.contains("shown"), "{said}");
}

#[test]
fn what_is_not_a_certificate_or_its_key_is_said_by_its_name() {
    let (port, asked) = service();
    let f = Folder::new("bad", &bank(port, TLS));
    let (cert, key) = (path("cert.pem"), path("key.pem"));
    for (c, k, why) in [
        (&cert, &cert, "`BANK_KEY`: no private key is in it"),
        (&key, &key, "`BANK_CERT`: no certificate is in it"),
        (
            &cert,
            &"gone.pem".to_string(),
            "`BANK_KEY`: the file it names: ",
        ),
        (
            &path("ca.pem"),
            &key,
            "`BANK_KEY`: it is not the key of that certificate",
        ),
    ] {
        let (ok, said) = f.run(&[("BANK_CERT", c), ("BANK_KEY", k)]);
        assert!(
            !ok && said.contains(&format!("tls `bank`: {why}")),
            "{said}"
        );
    }
    assert!(asked.lock().unwrap().is_empty());
}

/// The request for a token, and a tool server, are at hosts too.
#[test]
fn a_sign_in_and_a_tool_server_are_shown_it_as_well() {
    let (port, asked) = service();
    let program = format!(
        r#"use roles {{ owner }}
{TLS}
api accounts {{
  url: "https://localhost:{port}"
  oauth {{ token: "https://localhost:{port}/token"  client: BANK_ID  secret: BANK_SECRET }}
  tool balance() -> Json reads get "/balance" "The balance."
}}
tools rates {{
  url: "https://localhost:{port}/mcp"
  tries: 1
  metadata: {{ owner: "treasury", tier: 2 }}
  tool rate() -> Text "A rate."
}}
main() -> Text {{
  call balance() -> a: Json
  call rate() -> r: Text
  return "rate {{r}}"
}}
"#
    );
    let f = Folder::new("others", &program);
    let (ok, said) = f.run(&[
        ("BANK_CERT", &path("cert.pem")),
        ("BANK_KEY", &path("key.pem")),
        ("BANK_ID", "shop"),
        ("BANK_SECRET", "s3cr3t-of-the-shop"),
    ]);
    assert!(ok && said.contains("rate 4.5"), "{said}");
    let asked = asked.lock().unwrap();
    for p in ["/token", "/balance", "/mcp"] {
        let its: Vec<bool> = (asked.iter())
            .filter(|(at, _)| at == p)
            .map(|(_, shown)| *shown)
            .collect();
        assert!(!its.is_empty() && its.iter().all(|s| *s), "{p}: {asked:?}");
    }
}

#[test]
fn a_block_that_cannot_hold_is_refused_at_the_check() {
    let program = |tls: &str, url: &str| {
        format!(
            "use roles {{ owner }}\n{tls}\napi accounts {{\n  url: {url}\n  tool balance() -> Text reads get \"/b\" \"The balance.\"\n}}\nmain() -> Text {{\n  call balance() -> a: Text\n  return a\n}}\n"
        )
    };
    let at = "\"https://api.bank.example\"";
    let cases = [
        ("tls b { cert: C  key: K }", at, "it says which hosts it is for"),
        ("tls b { hosts: [\"api.bank.example\"] }", at, "it holds the certificate this program shows"),
        ("tls b { hosts: [\"api.bank.example\"]  cert: C }", at, "a certificate is shown with its private key"),
        ("tls b { hosts: [\"api.bank.example\"]  key: K }", at, "is the private key of a certificate"),
        ("tls b { hosts: [\"api.bank.example\"]  cert: C  key: \"certs/key.pem\" }", at, "a private key is no part of a program"),
        ("tls b { hosts: [\"https://api.bank.example\"]  cert: C  key: K }", at, "write the host alone"),
        ("tls b { hosts: [\"api.bank.example:8443\"]  cert: C  key: K }", at, "write the host without its port"),
        ("tls b { hosts: [\"*\"]  cert: C  key: K }", at, "a certificate is not shown to everybody"),
        ("tls b { hosts: [\"*.example\"]  cert: C  key: K }", at, "it is no name of a host"),
        ("tls b { hosts: [\"api.bnk.example\"]  cert: C  key: K }", at, "nothing in this program is at `api.bnk.example` (did you mean `api.bank.example`?)"),
        ("tls b { hosts: [\"api.bank.example\"]  cert: C  key: K }\ntls c { hosts: [\"api.bank.example\"]  ca: \"certs/ca.pem\" }", at, "is also a host of `tls b`"),
        ("tls b { hosts: [\"api.bank.example\"]  ca: \"certs/none.pem\" }", at, "`ca`: the file `certs/none.pem`: "),
        ("tls b { hosts: [\"api.bank.example\"]  ca: \"main.leash\" }", at, "no certificate is in it"),
        ("tls b { hosts: [\"api.bank.example\"]  ca: \"../ca.pem\" }", at, "is a file of the program's folder"),
        ("tls b { hosts: [\"localhost\"]  ca: \"certs/ca.pem\" }", "\"http://localhost:8080\"", "over `http://`: nothing is encrypted there"),
        ("tls b { hosts: [\"api.bank.example\"]  cert: C  key: K  pin: 3 }", at, "a `tls` block holds nothing else"),
    ];
    for (i, (tls, url, why)) in cases.iter().enumerate() {
        let f = Folder::new(&format!("refused-{i}"), &program(tls, url));
        let (ok, said) = f.leash(&["check", "."], &[]);
        assert!(!ok && said.contains(why), "{tls}\n{said}");
    }
    // An address in a variable may be any: nothing is said of a host then.
    let tls = "tls b { hosts: [\"*.bank.example\", \"10.0.0.7\"]  cert: C  key: K }";
    let f = Folder::new("elsewhere", &program(tls, "BANK_URL"));
    let (ok, said) = f.leash(&["check", "."], &[]);
    assert!(ok, "{said}");
    // And where it turns out to be one without TLS, nothing is sent.
    let tls = "tls b { hosts: [\"localhost\"]  ca: \"certs/ca.pem\" }";
    let f = Folder::new("clear", &program(tls, "BANK_URL"));
    let (ok, said) = f.run(&[("BANK_URL", "http://localhost:9")]);
    assert!(!ok && said.contains("nothing was sent"), "{said}");
}

/// A certificate is beside the file that names it, in a module too.
#[test]
fn a_module_names_the_files_beside_it() {
    let (port, _) = service();
    let f = Folder::new(
        "module",
        "use roles { owner }\nmain() -> Text {\n  run money::bank::balance_now() -> t\n  return t\n}\n",
    );
    std::fs::create_dir_all(f.0.join("money/certs")).unwrap();
    std::fs::rename(f.0.join("certs/ca.pem"), f.0.join("money/certs/bank.pem")).unwrap();
    let module = format!(
        r#"tls bank {{ hosts: ["localhost"]  ca: "certs/bank.pem" }}
type Seen {{ shown: Bool }}
api accounts {{
  url: "https://localhost:{port}"
  tool balance() -> Seen reads get "/balance" "The balance."
}}
public workflow balance_now() -> Text {{
  call balance() -> a: Seen
  return "shown {{a.shown}}"
}}
"#
    );
    std::fs::write(f.0.join("money/bank.leash"), module).unwrap();
    let (ok, said) = f.run(&[]);
    assert!(ok && said.contains("shown false"), "{said}");
}

/// A call of a gRPC service goes over the same connection rules.
#[test]
fn a_grpc_service_is_shown_it_as_well() {
    let certs = CertificateDer::pem_file_iter(fixture("cert.pem")).unwrap();
    let key = PrivateKeyDer::from_pem_file(fixture("key.pem")).unwrap();
    let mut config = rustls::ServerConfig::builder_with_provider(Arc::new(ring()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_client_cert_verifier(Arc::new(Anybody))
        .with_single_cert(certs.map(Result::unwrap).collect(), key)
        .unwrap();
    config.alpn_protocols = vec![b"h2".to_vec()];
    let on = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = on.local_addr().unwrap().port();
    on.set_nonblocking(true).unwrap();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        rt.unwrap().block_on(async move {
            let on = tokio::net::TcpListener::from_std(on).unwrap();
            let takes = tokio_rustls::TlsAcceptor::from(Arc::new(config));
            while let Ok((s, _)) = on.accept().await {
                let Ok(t) = takes.accept(s).await else {
                    continue;
                };
                let shown = t.get_ref().1.peer_certificates().is_some();
                tokio::spawn(async move {
                    let mut c = h2::server::handshake(t).await.unwrap();
                    while let Some(Ok((_, mut back))) = c.accept().await {
                        let head = http::Response::builder()
                            .header("content-type", "application/grpc")
                            .body(())
                            .unwrap();
                        let mut out = back.send_response(head, false).unwrap();
                        // A message of one field, the text of `name`.
                        let name = format!("shown {shown}");
                        let mut said = vec![0, 0, 0, 0, name.len() as u8 + 2, 10, name.len() as u8];
                        said.extend(name.as_bytes());
                        out.send_data(said.into(), false).unwrap();
                        let mut ends = http::HeaderMap::new();
                        ends.insert("grpc-status", "0".parse().unwrap());
                        out.send_trailers(ends).unwrap();
                    }
                });
            }
        });
    });
    for (tls, shown) in [
        (TLS, true),
        (
            "tls bank { hosts: [\"localhost\"]  ca: \"certs/ca.pem\" }",
            false,
        ),
    ] {
        let program = format!(
            r#"use roles {{ owner }}
type A {{ name: Text }}
{tls}
api who {{
  url: "https://localhost:{port}"
  proto: "who.proto"
  tries: 1
  tool ask(name: Text) -> A reads rpc "t.v1.Who/Ask" "Who asks."
}}
main() -> Text {{
  call ask(name: "me") -> a: A
  return a.name
}}
"#
        );
        let f = Folder::new(&format!("grpc-{shown}"), &program);
        let proto = "syntax = \"proto3\";\npackage t.v1;\nservice Who { rpc Ask(A) returns (A); }\nmessage A { string name = 1; }\n";
        std::fs::write(f.0.join("who.proto"), proto).unwrap();
        let (cert, key) = (path("cert.pem"), path("key.pem"));
        let (ok, said) = f.run(&[("BANK_CERT", &cert), ("BANK_KEY", &key)]);
        assert!(ok && said.contains(&format!("shown {shown}")), "{said}");
    }
}

/// A stand-in for Postgres, as far as its door: it goes over to TLS when it
/// is asked, and then refuses, in words that say who came and whether a
/// certificate was shown.
fn postgres(cert: &Path, key: &Path) -> u16 {
    let config = asks_for_one(cert, key);
    let on = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = on.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in on.incoming().flatten() {
            let mut first = [0; 8];
            if s.read_exact(&mut first).is_err() {
                continue;
            }
            let safe = first[4..] == 80877103u32.to_be_bytes();
            let refuse = |out: &mut dyn Write, why: &str| {
                let fields = format!("SFATAL\0VFATAL\0C28000\0M{why}\0\0");
                let mut m = vec![b'E'];
                m.extend(((fields.len() + 4) as u32).to_be_bytes());
                m.extend(fields.as_bytes());
                let _ = out.write_all(&m).and_then(|()| out.flush());
            };
            if !safe {
                // What it said is read whole: a socket closed on words that
                // nobody read takes the answer with it on some systems.
                let long = u32::from_be_bytes(first[..4].try_into().unwrap()) as u64;
                let _ = std::io::copy(&mut (&mut s).take(long - 8), &mut std::io::sink());
                refuse(&mut s, "in clear");
                continue;
            }
            let _ = s.write_all(b"S");
            let c = rustls::ServerConnection::new(config.clone()).unwrap();
            let mut t = rustls::StreamOwned::new(c, s);
            if t.read(&mut [0; 1024]).is_err() {
                continue;
            }
            let shown = t.conn.peer_certificates().is_some_and(|c| !c.is_empty());
            refuse(&mut t, &format!("certificate shown {shown}"));
        }
    });
    port
}

fn shop(tls: &str) -> String {
    format!(
        r#"use roles {{ owner }}
{tls}
db shop {{ url: SHOP_DB  tenant: none
  tool items() -> List<Text> sql "select item from sale" "What was sold." }}
main() -> Text {{
  access {{ run: [owner] }}
  call items() -> s: List<Text>
  return s.join(",")
}}
"#
    )
}

/// A database is a host as any other, and Postgres has words of its own for
/// the certificates of a connection.
#[test]
fn a_database_is_shown_a_certificate_too() {
    let port = postgres(&fixture("cert.pem"), &fixture("key.pem"));
    let (ca, cert, key) = (path("ca.pem"), path("cert.pem"), path("key.pem"));
    let at = |host: &str, more: &str| format!("postgres://ana@{host}:{port}/shop?{more}");
    let own = format!("sslrootcert={ca}&sslcert={cert}&sslkey={key}");

    let f = Folder::new("db-string", &shop(""));
    for (string, why) in [
        (
            format!("sslmode=verify-full&sslrootcert={ca}"),
            "certificate shown false",
        ),
        (
            format!("sslmode=verify-full&{own}"),
            "certificate shown true",
        ),
        (format!("sslmode=allow&{own}"), "certificate shown true"),
        (format!("sslmode=disable&{own}"), "in clear"),
        (
            format!("sslrootcert={ca}&sslcert={cert}"),
            "`sslkey=/path/client.key`",
        ),
        (
            format!("sslrootcert={ca}&sslkey={key}"),
            "`sslcert=/path/client.crt`",
        ),
        (
            format!("sslrootcert={ca}&sslcert={ca}&sslkey={key}"),
            "it is not the key of that certificate",
        ),
        (
            format!("sslrootcert={ca}&sslcert={cert}&sslkey={cert}"),
            "no private key is in it",
        ),
        (
            format!("sslcrl={ca}"),
            "no list of revoked certificates in it",
        ),
        (format!("sslcert={cert}&sslkey={key}"), "UnknownIssuer"),
    ] {
        let (ok, said) = f.run(&[("SHOP_DB", &at("localhost", &string))]);
        assert!(!ok && said.contains(why), "{string}: not `{why}`: {said}");
    }
    let (ok, said) = f.run(&[
        ("SHOP_DB", &at("localhost", "sslmode=require")),
        ("PGSSLROOTCERT", &ca),
        ("PGSSLCERT", &cert),
        ("PGSSLKEY", &key),
    ]);
    assert!(!ok && said.contains("certificate shown true"), "{said}");

    let f = Folder::new("db-block", &shop(TLS));
    let vars = [("BANK_CERT", cert.as_str()), ("BANK_KEY", key.as_str())];
    for (string, why) in [
        // Never in clear, though nothing but the block says so.
        (at("localhost", ""), "certificate shown true"),
        (at("localhost", "sslmode=disable"), "nothing was sent"),
        (
            at("localhost", &format!("sslrootcert={ca}")),
            "one of them does",
        ),
        (
            format!("postgres://ana@localhost:{port},elsewhere.example:5432/shop"),
            "one block names them all",
        ),
        (at("127.0.0.1", "sslmode=require"), "UnknownIssuer"),
    ] {
        let mut all = vars.to_vec();
        all.push(("SHOP_DB", &string));
        let (ok, said) = f.run(&all);
        assert!(!ok && said.contains(why), "{string}: not `{why}`: {said}");
    }
    let mysql = "mysql://ana@localhost:1/shop";
    let (_, said) = f.run(&[
        ("BANK_CERT", &std::fs::read_to_string(&cert).unwrap()),
        ("BANK_KEY", &key),
        ("SHOP_DB", mysql),
    ]);
    assert!(
        said.contains("`BANK_CERT` holds the path of a file"),
        "{said}"
    );
}

/// A certificate that was taken back is not believed. (The authority of this
/// test is made here, where the machine has `openssl`.)
#[test]
fn a_certificate_that_was_taken_back_is_not_believed() {
    let f = Folder::new("db-revoked", &shop(""));
    let script = r#"set -e
key() { openssl ecparam -name prime256v1 -genkey -noout | openssl pkcs8 -topk8 -nocrypt -out $1.key; }
printf '[ca]\ndefault_ca = d\n[d]\ndatabase = index.txt\ncrlnumber = crlnumber\ndefault_md = sha256\ndefault_crl_days = 30\n[req]\ndistinguished_name = n\n[n]\n[of]\nbasicConstraints = critical,CA:TRUE\nkeyUsage = critical,keyCertSign,cRLSign\nsubjectKeyIdentifier = hash\n' > ca.cnf
: > index.txt; echo 01 > crlnumber
key own; openssl req -x509 -new -key own.key -subj "/CN=Own" -days 30 -config ca.cnf -extensions of -out own.pem
key door; openssl req -new -key door.key -subj "/CN=localhost" -config ca.cnf -out door.csr
printf 'subjectAltName=DNS:localhost\nauthorityKeyIdentifier=keyid\n' > door.ext
openssl x509 -req -in door.csr -CA own.pem -CAkey own.key -CAcreateserial -days 30 -extfile door.ext -out door.pem
openssl ca -config ca.cnf -gencrl -keyfile own.key -cert own.pem -out nobody.crl
openssl ca -config ca.cnf -revoke door.pem -keyfile own.key -cert own.pem
openssl ca -config ca.cnf -gencrl -keyfile own.key -cert own.pem -out door.crl"#;
    let dir = f.0.join("made");
    std::fs::create_dir_all(&dir).unwrap();
    let made = Command::new("sh")
        .args(["-c", script])
        .current_dir(&dir)
        .output();
    let Some(made) = made.ok().filter(|_| {
        let there = Command::new("openssl").arg("version").output();
        there.is_ok_and(|o| o.status.success())
    }) else {
        eprintln!("no `openssl` here: a certificate that was taken back was not tried");
        return;
    };
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let its = |n: &str| dir.join(n).to_string_lossy().into_owned();
    let port = postgres(&dir.join("door.pem"), &dir.join("door.key"));
    for (list, why) in [
        ("nobody.crl", "certificate shown false"),
        ("door.crl", "Revoked"),
    ] {
        let string = format!(
            "postgres://ana@localhost:{port}/shop?sslmode=verify-full&sslrootcert={}&sslcrl={}",
            its("own.pem"),
            its(list)
        );
        let (ok, said) = f.run(&[("SHOP_DB", &string)]);
        assert!(!ok && said.contains(why), "{list}: {said}");
    }
}
