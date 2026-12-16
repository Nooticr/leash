//! TLS and credentials against real NATS servers. They need nats-server, nk,
//! nsc and openssl; the script starts four servers with certificates and keys
//! made on the spot:
//!
//!   eval "$(tests/support_transport/secure-nats.sh /tmp/leash-nats)"
//!   cargo test --release --test nats_secure -- --ignored
//!   kill $(cat /tmp/leash-nats/pids)
//!
//! The options are given to `Nats::with_options` directly, not through the
//! environment, so that the tests do not meet in it.

use leash::nats::Nats;
use leash::natsauth::Options;
use leash::transport::{self, Transport};
use std::path::PathBuf;
use std::time::Duration;

fn dir() -> PathBuf {
    PathBuf::from(
        std::env::var("LEASH_NATS_SECURE_DIR")
            .expect("LEASH_NATS_SECURE_DIR: run tests/support_transport/secure-nats.sh"),
    )
}

fn f(name: &str) -> PathBuf {
    dir().join(name)
}

/// Publishes one signal and takes it from a consumer: the connection works
/// end to end (the stream, the request/answer, the delivery).
fn works(url: &str, o: Options) -> Result<(), String> {
    let t = Nats::with_options(url, o)?;
    let ws = format!(
        "sec{}x{}",
        std::process::id(),
        leash::inbox::now_ms() % 1_000_000
    );
    t.prepare(&ws)?;
    let subject = transport::subject_of(&ws, "said");
    let mut c = t.consumer(&ws, "b-said", &subject)?;
    t.publish(&subject, "a:r1-1", b"hello")?;
    let m = c
        .next(Duration::from_secs(5))?
        .ok_or("nothing was delivered")?;
    assert_eq!(m.payload, b"hello");
    c.ack(&m)?;
    Ok(())
}

fn ca() -> Options {
    Options {
        ca: Some(f("ca.pem")),
        ..Options::default()
    }
}

#[test]
#[ignore = "needs secure-nats.sh"]
fn tls_with_the_servers_ca_works() {
    works("tls://localhost:4301", ca()).unwrap();
    // `nats://` to a server that requires TLS is upgraded all the same.
    let t = Nats::with_options("nats://127.0.0.1:4301", ca()).unwrap();
    t.prepare("secupgrade").unwrap();
}

#[test]
#[ignore = "needs secure-nats.sh"]
fn tls_refuses_a_server_no_trusted_ca_signed() {
    // Trusting only another CA.
    let other = Options {
        ca: Some(f("other-ca.pem")),
        ..Options::default()
    };
    let e = works("tls://localhost:4301", other).unwrap_err();
    assert!(
        e.contains("UnknownIssuer") && e.contains("LEASH_NATS_CA"),
        "{e}"
    );
    // Trusting the system's roots, which do not know it.
    let e = works("tls://localhost:4301", Options::default()).unwrap_err();
    assert!(e.contains("UnknownIssuer"), "{e}");
    // A certificate for another name.
    let e = works("tls://127.0.0.2:4301", ca()).unwrap_err();
    assert!(
        e.contains("NotValidForName") || e.contains("not valid"),
        "{e}"
    );
}

#[test]
#[ignore = "needs secure-nats.sh"]
fn tls_is_never_downgraded() {
    // The NKey server speaks no TLS.
    let e = works("tls://localhost:4303", ca()).unwrap_err();
    assert!(e.contains("clear text"), "{e}");
}

#[test]
#[ignore = "needs secure-nats.sh"]
fn mutual_tls_needs_the_client_certificate() {
    let mutual = Options {
        cert: Some(f("client.pem")),
        key: Some(f("client.key")),
        ..ca()
    };
    works("tls://localhost:4302", mutual).unwrap();
    assert!(works("tls://localhost:4302", ca()).is_err());
}

#[test]
#[ignore = "needs secure-nats.sh"]
fn an_nkey_signs_the_servers_nonce() {
    let nkey = Options {
        nkey: Some(f("user.seed")),
        ..Options::default()
    };
    works("nats://localhost:4303", nkey).unwrap();
    // No credentials: the server says so, and the message names no secret.
    let e = works("nats://localhost:4303", Options::default()).unwrap_err();
    assert!(e.to_lowercase().contains("authorization"), "{e}");
    // Another key.
    let (seed, _) = leash::natsauth::NKey::generate_user();
    let p = std::env::temp_dir().join(format!("leash-other-{}.nk", std::process::id()));
    std::fs::write(&p, &seed).unwrap();
    let e = works(
        "nats://localhost:4303",
        Options {
            nkey: Some(p.clone()),
            ..Options::default()
        },
    )
    .unwrap_err();
    let _ = std::fs::remove_file(&p);
    assert!(
        e.to_lowercase().contains("authorization") && !e.contains(&seed),
        "{e}"
    );
}

#[test]
#[ignore = "needs secure-nats.sh"]
fn a_creds_file_gives_a_jwt_user_over_tls() {
    let creds = Options {
        creds: Some(f("user.creds")),
        ..ca()
    };
    works("tls://localhost:4304", creds).unwrap();
    assert!(works("tls://localhost:4304", ca()).is_err());
}
