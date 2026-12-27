//! `leash connect . calendar --for u-7`: a person signs in to a service from
//! the command line, on this machine, as they do on the pages of a server
//! (`serve/accounts.rs`); and `leash accounts`, who is signed in where.

use crate::accounts::{self, Ticket};
use crate::host::Host as _;
use crate::live::{accounts::Way, LiveHost};
use crate::Program;
use serde_json::Value;
use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

/// How long the person has, from when the address is shown.
const WITHIN: Duration = Duration::from_secs(accounts::MEANWHILE);
/// Where they come back to if the command does not say: the port of a server
/// of this machine, whose address the service may know already.
pub const PORT: u16 = 7700;

/// The name of the accounts of `set`, which may be that of a sign-in it
/// shares with others.
fn known<'p>(program: &'p Program, set: &str) -> Result<&'p str, String> {
    if let Some(its) = accounts::of(&program.file, set) {
        return Ok(its);
    }
    match accounts::names(&program.file).as_slice() {
        [] => Err("no tools of this program act on a person's own account (`account: per person` in their `oauth`)".into()),
        all => Err(format!(
            "no tools `{set}` whose calls act on a person's account: those that do are {}",
            all.join(", ")
        )),
    }
}

/// Signs `whose` in to `set`: shows the address to open, and waits until they
/// are back.
pub fn sign_in(
    program: &Program,
    set: &str,
    whose: &str,
    runs: &Path,
    port: u16,
    show: &dyn Fn(&str),
) -> Result<(), String> {
    let set = known(program, set)?;
    accounts::can_keep()?;
    if whose.trim().is_empty() {
        return Err("`--for` says whose account it is, as the program names them".into());
    }
    let to = accounts::set(&program.file, set);
    let to = to.map_or(accounts::BACK, |(_, o)| o.back());
    let taken = |e: std::io::Error| {
        format!("port {port} of this machine: {e}. `--port N` takes another, which the service has to know too (`http://localhost:N{to}`); where the program is served there, its server gives a link (`POST /accounts/{set}`)")
    };
    let four = TcpListener::bind(("127.0.0.1", port)).map_err(taken)?;
    let port = four.local_addr().map_err(taken)?.port();
    // A browser may take `localhost` for either of its two addresses.
    let six = TcpListener::bind(("::1", port)).ok();
    let back = format!("http://localhost:{port}{to}");
    let secret = format!(
        "{}{}",
        crate::login::own_number(),
        crate::login::own_number()
    );
    let way = Way {
        runs,
        back: &back,
        secret: secret.as_bytes(),
    };
    let mut host = LiveHost::new(&program.file);
    host.act_for(&crate::tenant::of_dir(runs), Some(runs));
    let now = crate::inbox::now_ms();
    let t = Ticket {
        set: set.to_string(),
        whose: whose.to_string(),
        made: now,
        until: now / 1000 + accounts::MEANWHILE,
        ..Ticket::default()
    };
    let ticket = t.written(secret.as_bytes());
    let (url, kept) = host.sends_to_sign_in(&ticket, (set, whose), &way)?;
    show(&url);
    let ends = Instant::now() + WITHIN;
    for l in std::iter::once(&four).chain(&six) {
        l.set_nonblocking(true).map_err(taken)?;
    }
    while Instant::now() < ends {
        let next = std::iter::once(&four).chain(&six);
        let come = next.filter_map(|l| l.accept().ok()).next();
        let Some((stream, _)) = come else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        let Some(query) = asked(&stream, to) else {
            tell(&stream, 404, "There is nothing here.");
            continue;
        };
        let of = |k: &str| {
            let mut all = url::form_urlencoded::parse(query.as_bytes());
            all.find(|(name, _)| name == k).map(|(_, v)| v.into_owned())
        };
        let state = of("state").unwrap_or_default();
        let now = crate::inbox::now_ms();
        let its = accounts::came_back(Some(&kept), Some(&state), secret.as_bytes(), now);
        let its = its.filter(|b| b.ticket == ticket);
        let its = its.filter(|b| b.is_from(of("iss").as_deref()));
        let Some(begun) = its else {
            tell(&stream, 400, "This is not the sign-in that was begun here.");
            continue;
        };
        if let Some(why) = of("error") {
            let why = of("error_description").unwrap_or(why);
            let why: String = why.chars().filter(|c| !c.is_control()).take(300).collect();
            tell(&stream, 403, &format!("You are not signed in: {why}"));
            return Err(format!("the service says: {why}"));
        }
        let Some(code) = of("code") else {
            tell(&stream, 400, "The service sent no code.");
            continue;
        };
        let done = host.signed_in_with(&t, (&state, &begun), &code, &way);
        match &done {
            Ok(()) => tell(&stream, 200, "You are signed in. You can close this page."),
            Err(_) => tell(&stream, 502, "You are not signed in: the command says why."),
        }
        return done;
    }
    Err("nobody signed in within 15 minutes".into())
}

/// The query of somebody who comes back; None for any other request.
fn asked(mut stream: &TcpStream, back: &str) -> Option<String> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut head = vec![];
    let mut bit = [0u8; 2048];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut bit) {
            Ok(n) if n > 0 && head.len() < 32 * 1024 => head.extend(&bit[..n]),
            _ => return None,
        }
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let mut words = head.lines().next()?.split(' ');
    let (method, to) = (words.next()?, words.next()?);
    let (path, query) = to.split_once('?').unwrap_or((to, ""));
    (method == "GET" && path == back).then(|| query.to_string())
}

fn tell(mut stream: &TcpStream, status: u16, text: &str) {
    let text = crate::markup::escaped(text);
    let page = format!(
        "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{text}</title>\n<p>{text}</p>\n</html>\n"
    );
    let head = format!(
        "HTTP/1.1 {status} Told\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\ncontent-security-policy: default-src 'none'\r\nreferrer-policy: no-referrer\r\ncache-control: no-store\r\nconnection: close\r\n\r\n",
        page.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(page.as_bytes());
    let _ = stream.flush();
}

/// `leash accounts . [drop calendar u-7]`.
pub fn command(program: &Program, runs: &Path, args: &[String]) -> Result<i32, String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [] => {
            let all = crate::serve::accounts::listed(&program.file, runs);
            if all.is_empty() {
                println!("nobody is signed in anywhere");
            }
            for v in all {
                println!("{}", line(&v));
            }
            Ok(0)
        }
        ["drop", set, whose] => {
            let mut host = LiveHost::new(&program.file);
            host.act_for(&crate::tenant::of_dir(runs), Some(runs));
            let set = accounts::of(&program.file, set).unwrap_or(set);
            match host.leaves(set, whose, runs)? {
                None => Err(format!("{whose} is not signed in to `{set}`")),
                Some(true) => {
                    println!(
                        "{whose} is not signed in to `{set}` any more, and the service was told"
                    );
                    Ok(0)
                }
                Some(false) => {
                    println!("{whose} is not signed in to `{set}` any more. The service was not told: what it gave is good there until it runs out, or they take it back there");
                    Ok(0)
                }
            }
        }
        _ => Err("usage: leash accounts <program> [drop TOOLS NAME] [--runs DIR]".into()),
    }
}

fn line(v: &Value) -> String {
    let of = |k: &str| v[k].as_str().unwrap_or("");
    let scopes = v["scopes"].as_array().into_iter().flatten();
    let scopes: Vec<&str> = scopes.filter_map(Value::as_str).collect();
    let how = match (v["gone"].as_str(), v["good"] == true) {
        (Some(why), _) => format!("  has to sign in again: {why}"),
        (None, false) => {
            "  has to sign in again: the program asks for more now, or elsewhere".into()
        }
        (None, true) => String::new(),
    };
    let scopes = match scopes.is_empty() {
        true => String::new(),
        false => format!("  {}", scopes.join(" ")),
    };
    format!(
        "{:<16} {:<24} since {}{scopes}{how}",
        of("set"),
        of("for"),
        of("since")
    )
}
