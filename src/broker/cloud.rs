//! What the brokers of the clouds have in common: each is spoken to by web
//! requests, and each place is asked by a thread of its own, since an answer
//! may be long in coming.

use super::{Address, Came, Kind};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A connection to the address of one: `http(s)://host[:port]`.
#[derive(Clone)]
pub(super) struct Web {
    pub base: String,
    fence: Option<crate::data_policy::Fence>,
    certs: crate::tls::Certs,
}

impl Web {
    pub fn new(a: &Address) -> Web {
        let (scheme, port) = match a.tls {
            true => ("https", ":443"),
            false => ("http", ":80"),
        };
        let host = a.hosts.first().map_or("", String::as_str);
        // (A request's host is signed as it is sent: without the port that
        // goes without saying.)
        let host = host.strip_suffix(port).unwrap_or(host);
        Web {
            base: format!("{scheme}://{host}"),
            fence: a.fence.clone(),
            certs: a.certs.clone(),
        }
    }

    /// `host[:port]`.
    pub fn host(&self) -> &str {
        self.base.split_once("://").map_or("", |(_, h)| h)
    }

    /// Sends a request with a body, and answers with the status and what was
    /// said. None where nothing was said in this time.
    pub fn ask(
        &self,
        method: &str,
        path: &str,
        headers: &[(String, String)],
        body: &[u8],
        wait: Duration,
    ) -> Result<Option<(u16, String)>, String> {
        let client = ureq::AgentBuilder::new().timeout(wait);
        let Some(r) = self.answer(client, method, path, headers, body)? else {
            return Ok(None);
        };
        let code = r.status();
        let mut text = vec![];
        use std::io::Read;
        // (Ten messages come in one answer.)
        let most = 12 * super::MOST as u64;
        (r.into_reader().take(most).read_to_end(&mut text))
            .map_err(|e| format!("{}: {e}", self.host()))?;
        Ok(Some((code, String::from_utf8_lossy(&text).into_owned())))
    }

    /// Sends a request whose answer is read as it comes, and may be silent
    /// for this long.
    pub fn open(
        &self,
        method: &str,
        path: &str,
        headers: &[(String, String)],
        silent: Duration,
    ) -> Result<ureq::Response, String> {
        let client = ureq::AgentBuilder::new().timeout_read(silent);
        (self.answer(client, method, path, headers, b"")?)
            .ok_or_else(|| format!("{} does not answer", self.host()))
    }

    fn answer(
        &self,
        client: ureq::AgentBuilder,
        method: &str,
        path: &str,
        headers: &[(String, String)],
        body: &[u8],
    ) -> Result<Option<ureq::Response>, String> {
        let url = format!("{}{path}", self.base);
        let _pin = match &self.fence {
            Some(f) => f.url("the broker", &url).map_err(|r| r.why)?,
            None => None,
        };
        let client = (client.redirects(0)).timeout_connect(super::CONNECT);
        let client = match crate::egress::pinned(&url) {
            Some(addrs) if !crate::egress::proxied(&url) => {
                client.resolver(move |_: &str| Ok(addrs.clone()))
            }
            _ if crate::egress::proxied(&url) => crate::net::proxied(client),
            _ => client.resolver(crate::net::found),
        };
        let client = self.certs.client(&url, client)?;
        let mut req = client.build().request(method, &url);
        for (k, v) in headers {
            req = req.set(k, v);
        }
        let said = match method {
            "GET" => req.call(),
            _ => req.send_bytes(body),
        };
        match said {
            Ok(r) | Err(ureq::Error::Status(_, r)) => Ok(Some(r)),
            Err(ureq::Error::Transport(t)) => {
                let m = t.to_string();
                if t.kind() == ureq::ErrorKind::Io && m.contains("timed out") {
                    return Ok(None);
                }
                Err(format!("{}: {m}{}", self.host(), crate::net::way(&url)))
            }
        }
    }
}

/// What several threads bring, one for each place.
pub(super) struct Brought {
    rx: Receiver<Result<Arc<Vec<Came>>, String>>,
    held: VecDeque<Came>,
    /// Nobody hears any more: what comes from now on is given back.
    over: Arc<AtomicBool>,
}

/// Asks at each place for as long as somebody hears. `get` is asked again
/// and again, and answers with what came; `back` is given what nobody took.
pub(super) fn each<G, B>(places: usize, get: G, back: B) -> Brought
where
    G: Fn(usize) -> Result<Vec<Came>, String> + Clone + Send + 'static,
    B: Fn(usize, Vec<Came>) + Clone + Send + 'static,
{
    // (One batch waits, and no more: what was given is to be dealt with
    // before its time is over.)
    let (tx, rx) = sync_channel(1);
    let over = Arc::new(AtomicBool::new(false));
    for i in 0..places {
        let (tx, get, back) = (tx.clone(), get.clone(), back.clone());
        let over = over.clone();
        std::thread::spawn(move || loop {
            let began = Instant::now();
            let got = get(i).map(Arc::new);
            let ends = got.is_err();
            if matches!(&got, Ok(all) if all.is_empty()) {
                // Whether somebody still hears is known by saying something.
                if tx.send(Ok(Arc::default())).is_err() {
                    return;
                }
                // (One that does not wait before it says there is nothing.)
                let least = Duration::from_millis(500);
                std::thread::sleep(least.saturating_sub(began.elapsed()));
                continue;
            }
            // Told of just as the hearing ended, it may be read by nobody: it
            // is given back here, and once more there if it was read after all.
            let all = got.as_ref().ok().cloned();
            if tx.send(got).is_err() || over.load(Ordering::SeqCst) {
                if let Some(all) = all {
                    back(i, all.to_vec());
                }
                return;
            }
            if ends {
                return;
            }
        });
    }
    Brought {
        rx,
        held: VecDeque::new(),
        over,
    }
}

impl Brought {
    pub fn next(&mut self, wait: Duration) -> Result<Option<Came>, String> {
        let end = Instant::now() + wait;
        loop {
            if let Some(m) = self.held.pop_front() {
                return Ok(Some(m));
            }
            let left = end.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok(Ok(all)) => self.held.extend(Arc::unwrap_or_clone(all)),
                Ok(Err(m)) => return Err(m),
                Err(RecvTimeoutError::Timeout) => return Ok(None),
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("nothing asks any more".into());
                }
            }
        }
    }

    /// Ends the hearing: what came and was dealt with by nobody.
    pub fn left(&mut self) -> Vec<Came> {
        self.over.store(true, Ordering::SeqCst);
        let waiting = self.rx.try_iter().flatten();
        let waiting: Vec<Came> = waiting.flat_map(Arc::unwrap_or_clone).collect();
        self.held.drain(..).chain(waiting).collect()
    }
}

/// What is wrong with a name on one of the clouds.
pub(super) fn bad_name(kind: Kind, place: &str, hears: bool) -> Option<String> {
    let of = |s: &str, more: &[char]| {
        s.chars()
            .all(|c| c.is_ascii_alphanumeric() || more.contains(&c))
    };
    match kind {
        Kind::Sns if hears => Some(
            "a topic of SNS is not heard where it is: it gives its messages to a queue of SQS (`sqs://`, which is), or to a `webhook`".into(),
        ),
        Kind::Sqs | Kind::Sns => {
            let plain = place.strip_suffix(".fifo").unwrap_or(place);
            let most = if kind == Kind::Sqs { 80 } else { 256 };
            (place.len() > most || plain.is_empty() || !of(plain, &['-', '_'])).then(|| {
                format!(
                    "the name of a {} is at most {most} letters, digits, `-` and `_`, with `.fifo` at its end where it keeps the order",
                    kind.place()
                )
            })
        }
        _ => {
            let signs = ['-', '_', '.', '~', '+', '%'];
            let one = |s: &str| {
                (3..=255).contains(&s.len())
                    && s.starts_with(|c: char| c.is_ascii_alphabetic())
                    && of(s, &signs)
            };
            let fine = match place.split_once('/') {
                Some((t, s)) => hears && one(t) && one(s),
                None => one(place),
            };
            (!fine).then(|| {
                let more = if hears { ", or `topic/subscription`" } else { "" };
                format!("a topic of Pub/Sub is 3 to 255 letters, digits and `-_.~+%`, a letter first{more}")
            })
        }
    }
}
