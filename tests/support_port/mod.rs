//! A port for a server a test is about to start.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// A port nobody listens on, below those the system lends to outgoing
/// connections (32768 and up). Asked of the system, `bind(":0")`, let go of and
/// given to a server that opens it a moment later, a port was now and then
/// lent to another test's call in between, and the server never listened.
pub fn free_port() -> u16 {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    // Each test program begins elsewhere: several run at once.
    let from = std::process::id().wrapping_mul(97);
    for _ in 0..2000 {
        let n = from.wrapping_add(NEXT.fetch_add(1, Relaxed)) % 12_000;
        let port = 20_000 + n as u16;
        if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
    panic!("no port is free between 20000 and 32000");
}
