//! A port for a server a test is about to start.

use std::net::{TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;

/// A port nobody listens on, below those the system lends to outgoing
/// connections (32768 and up). Asked of the system, `bind(":0")`, let go of and
/// given to a server that opens it a moment later, a port was now and then
/// lent to another test's call in between, and the server never listened.
///
/// It is this test program's until it ends: the port of the same number is held
/// for UDP, which no server here speaks, and another test program that comes
/// to it before the server listens finds it taken.
pub fn free_port() -> u16 {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    static HELD: Mutex<Vec<UdpSocket>> = Mutex::new(vec![]);
    // Each test program begins elsewhere: several run at once.
    let from = std::process::id().wrapping_mul(97);
    for _ in 0..2000 {
        let n = from.wrapping_add(NEXT.fetch_add(1, Relaxed)) % 12_000;
        let port = 20_000 + n as u16;
        let Ok(held) = UdpSocket::bind(("127.0.0.1", port)) else {
            continue;
        };
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            // A program another test began in that instant has the listener
            // too, until it is loaded: a call would be taken by nobody, and
            // the server find its port in use.
            for _ in 0..1000 {
                if TcpStream::connect(("127.0.0.1", port)).is_err() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            HELD.lock().unwrap_or_else(|e| e.into_inner()).push(held);
            return port;
        }
    }
    panic!("no port is free between 20000 and 32000");
}
