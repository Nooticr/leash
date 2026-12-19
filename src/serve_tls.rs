//! HTTPS for `leash serve`, off unless asked (`--tls-cert` and `--tls-key`,
//! or `LEASH_TLS_CERT` and `LEASH_TLS_KEY`): with the rustls the engine
//! already links for the NATS transport and its HTTP client, so no proxy is
//! needed in front of the server for its tokens to travel encrypted.
//!
//! A connection is a `Conn`: the socket, and, when TLS is on, the rustls
//! session over it. The server reads and writes a connection from one thread
//! at a time (one request, then its answer, then the next), so the session
//! sits behind a mutex that is never contended.

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

static CONFIG: OnceLock<Arc<rustls::ServerConfig>> = OnceLock::new();

/// How long a caller has to finish the TLS handshake.
const HANDSHAKE_WITHIN: Duration = Duration::from_secs(10);

/// Turns HTTPS on for the servers this process starts: the certificate chain
/// and its private key, both PEM.
pub fn configure(cert: &Path, key: &Path) -> Result<(), String> {
    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(cert)
        .map_err(|e| format!("--tls-cert {}: {e}", cert.display()))?
        .collect::<Result<_, _>>()
        .map_err(|e| format!("--tls-cert {}: {e}", cert.display()))?;
    if chain.is_empty() {
        return Err(format!(
            "--tls-cert {}: no certificate in it",
            cert.display()
        ));
    }
    let key = PrivateKeyDer::from_pem_file(key)
        .map_err(|e| format!("--tls-key {}: {e}", key.display()))?;
    #[allow(deprecated)] // the ring provider is the one `ureq` and the NATS transport link
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("TLS: {e}"))?
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .map_err(|e| format!("--tls-cert and --tls-key do not make a pair: {e}"))?;
    CONFIG
        .set(Arc::new(config))
        .map_err(|_| "TLS is already configured in this process".to_string())
}

/// Whether the servers of this process speak HTTPS.
pub fn on() -> bool {
    CONFIG.get().is_some()
}

/// One connection of a caller.
pub struct Conn {
    tcp: TcpStream,
    tls: Option<Arc<Mutex<rustls::ServerConnection>>>,
}

impl Conn {
    /// A connection as accepted: in TLS once its handshake is done, when TLS
    /// is on. Err: the caller did not finish one (it is closed).
    pub fn accepted(tcp: TcpStream) -> std::io::Result<Conn> {
        let Some(config) = CONFIG.get() else {
            return Ok(Conn { tcp, tls: None });
        };
        let mut session =
            rustls::ServerConnection::new(config.clone()).map_err(std::io::Error::other)?;
        // The whole handshake within the time, not each read: a caller that
        // sends a byte now and then would otherwise hold its thread forever.
        let began = std::time::Instant::now();
        let mut io = &tcp;
        while session.is_handshaking() {
            let left = HANDSHAKE_WITHIN.saturating_sub(began.elapsed());
            if left.is_zero() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "the TLS handshake took too long",
                ));
            }
            tcp.set_read_timeout(Some(left))?;
            tcp.set_write_timeout(Some(left))?;
            // One read or write a turn, not `complete_io`, which reads on
            // until the handshake moves and never comes back to the clock.
            if session.wants_write() {
                session.write_tls(&mut io)?;
            } else if session.wants_read() {
                if session.read_tls(&mut io)? == 0 {
                    return Err(std::io::ErrorKind::UnexpectedEof.into());
                }
                if let Err(e) = session.process_new_packets() {
                    // The alert that says why, if the caller still listens.
                    let _ = session.write_tls(&mut io);
                    return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, e));
                }
            } else {
                return Err(std::io::Error::other("the TLS handshake stalled"));
            }
        }
        while session.wants_write() {
            session.write_tls(&mut io)?;
        }
        // What the connection had before the handshake: a caller that
        // stops reading an answer holds its thread no longer than this.
        tcp.set_read_timeout(Some(HANDSHAKE_WITHIN))?;
        tcp.set_write_timeout(Some(crate::serve_ops::settings().write_within))?;
        Ok(Conn {
            tcp,
            tls: Some(Arc::new(Mutex::new(session))),
        })
    }

    pub fn try_clone(&self) -> std::io::Result<Conn> {
        Ok(Conn {
            tcp: self.tcp.try_clone()?,
            tls: self.tls.clone(),
        })
    }

    /// The socket under it: its address, its timeouts, whether it can be read.
    pub fn tcp(&self) -> &TcpStream {
        &self.tcp
    }

    pub fn peer_addr(&self) -> std::io::Result<std::net::SocketAddr> {
        self.tcp.peer_addr()
    }

    pub fn set_read_timeout(&self, d: Option<Duration>) -> std::io::Result<()> {
        self.tcp.set_read_timeout(d)
    }

    pub fn set_write_timeout(&self, d: Option<Duration>) -> std::io::Result<()> {
        self.tcp.set_write_timeout(d)
    }

    /// Whether the session holds words already decrypted that nobody has read:
    /// a request that came with the one before it, which no poll of the
    /// socket would find.
    pub fn pending(&self) -> bool {
        match &self.tls {
            None => false,
            Some(s) => lock(s)
                .process_new_packets()
                .is_ok_and(|st| st.plaintext_bytes_to_read() > 0),
        }
    }

    /// Ends the writing half: in TLS, with the alert that says so first.
    pub fn shutdown_write(&self) {
        if let Some(s) = &self.tls {
            let mut s = lock(s);
            s.send_close_notify();
            let mut io = &self.tcp;
            while s.wants_write() {
                if s.write_tls(&mut io).is_err() {
                    break;
                }
            }
        }
        let _ = self.tcp.shutdown(std::net::Shutdown::Write);
    }
}

fn lock(
    s: &Mutex<rustls::ServerConnection>,
) -> std::sync::MutexGuard<'_, rustls::ServerConnection> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

fn flush_tls(s: &mut rustls::ServerConnection, mut io: &TcpStream) -> std::io::Result<()> {
    while s.wants_write() {
        s.write_tls(&mut io)?;
    }
    Ok(())
}

impl Read for &Conn {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let Some(s) = &self.tls else {
            return (&self.tcp).read(buf);
        };
        let mut s = lock(s);
        loop {
            match s.reader().read(buf) {
                Ok(n) => return Ok(n),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                // Closed without the alert: as a socket closed.
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(0),
                Err(e) => return Err(e),
            }
            flush_tls(&mut s, &self.tcp)?;
            let mut io = &self.tcp;
            if s.read_tls(&mut io)? == 0 {
                return Ok(0);
            }
            if let Err(e) = s.process_new_packets() {
                // The alert that says why, if it can go.
                let _ = flush_tls(&mut s, &self.tcp);
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, e));
            }
        }
    }
}

impl Write for &Conn {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let Some(s) = &self.tls else {
            return (&self.tcp).write(buf);
        };
        let mut s = lock(s);
        let n = s.writer().write(buf)?;
        flush_tls(&mut s, &self.tcp)?;
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match &self.tls {
            None => (&self.tcp).flush(),
            Some(s) => flush_tls(&mut lock(s), &self.tcp),
        }
    }
}

impl Read for Conn {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        (&*self).read(buf)
    }
}

impl Write for Conn {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        (&*self).write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        (&*self).flush()
    }
}

/// How the server's address is written in what it prints: `https` once it
/// serves TLS.
pub fn scheme() -> &'static str {
    if on() {
        "https"
    } else {
        "http"
    }
}
