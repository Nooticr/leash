//! A connection that can be cut.
//!
//! A call that is given up (its race was won by another, its time is over)
//! is left to a thread that waits for an answer nobody reads. The service at
//! the other end works on, since the connection stands. Through a `Wire` it
//! is closed there and then, as when the program that called is stopped: a
//! service that looks whether its caller is still there can stop too.
//!
//! The HTTP client opens its connections itself and hands none of them out.
//! It does ask where a name is: it is told the address of a door of this
//! machine that opens once, and what goes through it is passed on.

use std::io;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Default)]
pub(crate) struct Wire(Arc<Mutex<Ends>>);

#[derive(Default)]
struct Ends {
    cut: bool,
    held: Vec<TcpStream>,
}

/// How long a connection may take to be made, for each address of a name.
const REACH: Duration = Duration::from_secs(10);

impl Wire {
    /// Has what this client opens go through the wire: to `addrs`, or to
    /// wherever the name it asks for is.
    pub(crate) fn carry(
        &self,
        client: ureq::AgentBuilder,
        addrs: Option<Vec<SocketAddr>>,
    ) -> ureq::AgentBuilder {
        let wire = self.clone();
        client.resolver(move |name: &str| {
            let at = match &addrs {
                Some(a) => a.clone(),
                None => name.to_socket_addrs()?.collect(),
            };
            match wire.through(&at) {
                Ok(door) => Ok(door),
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::ConnectionAborted | io::ErrorKind::TimedOut
                    ) =>
                {
                    Err(e)
                }
                // Where it cannot be made, the client tries for itself, and
                // says in its own words what is wrong.
                Err(_) => Ok(at),
            }
        })
    }

    /// Closes every connection that was made through it, and any to come.
    pub(crate) fn cut(&self) {
        let mut ends = self.0.lock().unwrap_or_else(|e| e.into_inner());
        ends.cut = true;
        for s in ends.held.drain(..) {
            let _ = s.shutdown(Shutdown::Both);
        }
    }

    fn through(&self, at: &[SocketAddr]) -> io::Result<Vec<SocketAddr>> {
        let mut far = Err(io::ErrorKind::NotFound.into());
        for a in at {
            far = TcpStream::connect_timeout(a, REACH);
            if far.is_ok() {
                break;
            }
        }
        let far = far?;
        far.set_nodelay(true)?;
        let door = TcpListener::bind(("127.0.0.1", 0))?;
        let here = door.local_addr()?;
        {
            let mut ends = self.0.lock().unwrap_or_else(|e| e.into_inner());
            if ends.cut {
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
            ends.held.push(far.try_clone()?);
        }
        std::thread::Builder::new().spawn(move || {
            let Ok((near, _)) = door.accept() else { return };
            drop(door);
            let _ = near.set_nodelay(true);
            let (Ok(mut up), Ok(mut on)) = (near.try_clone(), far.try_clone()) else {
                return;
            };
            std::thread::spawn(move || {
                let _ = io::copy(&mut up, &mut on);
                let _ = on.shutdown(Shutdown::Write);
            });
            let (mut far, mut near) = (far, near);
            let _ = io::copy(&mut far, &mut near);
            let _ = near.shutdown(Shutdown::Both);
        })?;
        Ok(vec![here])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn what_is_cut_is_closed_at_the_other_end() {
        let far = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let at = far.local_addr().unwrap();
        let seen = std::thread::spawn(move || {
            let (mut s, _) = far.accept().unwrap();
            let mut buf = [0; 512];
            let n = s.read(&mut buf).unwrap();
            assert!(String::from_utf8_lossy(&buf[..n]).starts_with("GET /slow"));
            // Nothing is answered: the next thing heard is that it closed.
            let began = std::time::Instant::now();
            assert_eq!(s.read(&mut buf).unwrap_or(0), 0);
            began.elapsed()
        });
        let wire = Wire::default();
        let client = wire.carry(ureq::AgentBuilder::new(), None).build();
        let url = format!("http://{at}/slow");
        let asked = std::thread::spawn(move || client.get(&url).call().is_err());
        std::thread::sleep(Duration::from_millis(300));
        wire.cut();
        assert!(asked.join().unwrap());
        assert!(seen.join().unwrap() < Duration::from_secs(3));
        // And nothing goes through it any more.
        assert!(wire.through(&[at]).is_err());
    }

    #[test]
    fn an_answer_comes_through_whole() {
        let far = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let at = far.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut s, _) = far.accept().unwrap();
            let mut buf = [0; 512];
            let _ = s.read(&mut buf);
            let body = "x".repeat(300_000);
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            );
        });
        let client = Wire::default()
            .carry(ureq::AgentBuilder::new(), None)
            .build();
        let got = client.get(&format!("http://{at}/")).call().unwrap();
        assert_eq!(got.into_string().unwrap().len(), 300_000);
        // Where nothing listens, it is said as it is without a wire.
        let nobody = client.get("http://127.0.0.1:9/").call().unwrap_err();
        assert!(nobody.to_string().contains("onnect"), "{nobody}");
    }
}
