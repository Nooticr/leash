//! Where people sign in to the services that agents use for them
//! (`accounts.rs`): `/connect/<ticket>` says who asks for what, and sends
//! them there; `/connected`, or the `redirect` of the set, is where they come
//! back to. Both are at the root of a server, whatever program or tenant of
//! it a person is asked by, so that a service is told of one address.

use super::*;
use crate::accounts::{self, Ticket};
use crate::ast::OAuth;
use crate::live::accounts::Way;
use crate::markup::escaped;
use crate::page_sign_in::Not;

const CONNECT: &str = "connect";
/// How long a link lasts that is made for no run, in minutes, if whoever
/// makes it does not say.
const LINK_MINUTES: u64 = 60;
const MOST_MINUTES: u64 = 7 * 24 * 60;

/// The members of a server by name: a program served alone has none.
type Members<'a> = dyn Fn(&str) -> Option<Arc<Server>> + 'a;

/// Whether a program has people sign in to a service.
pub(super) fn has(file: &crate::ast::File) -> bool {
    accounts::sets(file).next().is_some()
}

/// Says where the runs of a server are reached, for the links it gives.
pub(super) fn known(server: &Server, addr: &str) {
    if !has(&server.program.file) {
        return;
    }
    let base = base_at(addr);
    let runs = std::path::Path::new(&server.runs);
    accounts::served(runs, &server.me, &server.tenant, &base, &server.secret.runs);
    if server.tenant == "default" {
        let tag = match server.me.as_str() {
            "" => String::new(),
            me => format!("[{me}] "),
        };
        for (back, to) in accounts::backs(&server.program.file) {
            println!(
                "leash: {tag}people sign in to {} at {base}: the address they come back to, which each service is to be told, is {base}{back}",
                to.join(", ")
            );
        }
    }
}

/// Whether the programs of a server leave each other the places where people
/// come back to: they share its address.
pub(super) fn apart(programs: &[&Program]) -> Result<(), String> {
    for p in programs.iter().filter(|p| has(&p.file)) {
        for path in programs.iter().flat_map(|q| endpoint::doors(&q.file)) {
            accounts::path_ok(&p.file, path).map_err(|m| format!("`{path}`: {m}"))?;
        }
    }
    Ok(())
}

/// These addresses, where a program of the server has people sign in.
pub(super) fn door(
    all: &[Arc<Server>],
    member: &Members,
    stream: &Conn,
    req: &Request,
) -> Option<std::io::Result<()>> {
    let segs: Vec<&str> = req.path.trim_matches('/').split('/').collect();
    let is_back = |s: &Arc<Server>| {
        let mut all = accounts::sets(&s.program.file);
        all.any(|(_, o)| o.back() == req.path)
    };
    let back_here = all.iter().any(is_back);
    if !matches!(segs[..], [CONNECT, _]) && !back_here {
        return None;
    }
    if !all.iter().any(|s| has(&s.program.file)) {
        return None;
    }
    if segs == [CONNECT, "page.css"] && req.method == "GET" {
        let (kind, text) = crate::page::form("", &["page.css"])?;
        return Some(respond_text(stream, 200, kind, &text, &headers(&[])));
    }
    // Who this program is, for a sign-in that comes to read it.
    if req.method == "GET" && format!("/{}", segs.join("/")) == accounts::WHO {
        let its = all.iter().find(|s| has(&s.program.file))?;
        let mut backs: Vec<&str> = (all.iter())
            .flat_map(|s| accounts::backs(&s.program.file))
            .map(|(at, _)| at)
            .collect();
        backs.sort_unstable();
        backs.dedup();
        let said = accounts::who(&public_base(req), &program(its), &backs);
        let whole = [("cache-control", "public, max-age=300".to_string())];
        return Some(respond_with(stream, 200, &said, &whole));
    }
    let done = match (req.method.as_str(), &segs[..]) {
        ("GET", [CONNECT, ticket]) => asks(member, req, ticket),
        ("POST", [CONNECT, ticket]) => sends(member, req, ticket),
        ("GET", _) if back_here => back(member, req),
        _ => return Some(respond(stream, 405, &json!({"error": "no such route"}))),
    };
    Some(match done {
        Ok(Go::Page(text, cookies)) => {
            let set: Vec<(&str, &str)> = cookies.iter().map(|c| ("set-cookie", &**c)).collect();
            respond_text(stream, 200, HTML, &text, &headers(&set))
        }
        Ok(Go::To(to, cookies)) => {
            let mut all = vec![("location", to), ("cache-control", "no-store".to_string())];
            all.push(("referrer-policy", "no-referrer".into()));
            all.extend(cookies.into_iter().map(|c| ("set-cookie", c)));
            respond_with(stream, 303, &json!({}), &all)
        }
        Err((n, again)) => {
            if let Some(why) = &n.logged {
                eprintln!("leash: a person could not sign in to a service: {why}");
            }
            let again = again.map(|t| {
                format!(
                    "<p class=\"row\"><a class=\"button\" href=\"{}connect/{}\">Try again</a></p>\n",
                    up(req),
                    escaped(&t)
                )
            });
            let inside = format!(
                "<p class=\"wrong\">{}</p>\n{}",
                escaped(&n.told),
                again.unwrap_or_default()
            );
            let title = match n.status {
                400 | 410 => "This sign-in is over",
                _ => "You are not signed in",
            };
            let text = page(req, title, &inside);
            respond_text(stream, n.status, HTML, &text, &headers(&[]))
        }
    })
}

enum Go {
    Page(String, Vec<String>),
    To(String, Vec<String>),
}

/// What went wrong, and the ticket to try again with.
type No = (Not, Option<String>);

const HTML: &str = "text/html; charset=utf-8";

/// Those of the engine's other pages, and a button that leads elsewhere: a
/// browser holds the address it is sent on to to what a form may do.
fn headers<'a>(more: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    const MAY: &str = "default-src 'none'; style-src 'self'; img-src data:; base-uri 'none'; form-action 'self' https: http:; frame-ancestors 'none'";
    let all = crate::page::HEADERS.iter().map(|(k, v)| match *k {
        "content-security-policy" => (*k, MAY),
        _ => (*k, *v),
    });
    all.chain(more.iter().copied()).collect()
}

/// The root of the server from the page that is asked for, whatever a proxy
/// puts before it.
fn up(req: &Request) -> &'static str {
    match req.path.trim_matches('/').contains('/') {
        true => "../",
        false => "",
    }
}

fn page(req: &Request, title: &str, inside: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<meta name=\"referrer\" content=\"no-referrer\">\n<title>{0}</title>\n<link rel=\"icon\" href=\"data:,\">\n<link rel=\"stylesheet\" href=\"{1}connect/page.css\">\n</head>\n<body class=\"form\">\n<main id=\"main\">\n<h1>{0}</h1>\n{2}</main>\n</body>\n</html>\n",
        escaped(title),
        up(req),
        inside
    )
}

fn not(status: u16, told: &str) -> Not {
    Not {
        status,
        told: told.to_string(),
        logged: None,
    }
}

fn broken(status: u16, why: String) -> Not {
    Not {
        status,
        told: "Nobody can sign in here now. Whoever runs this server finds the reason in its log."
            .into(),
        logged: Some(why),
    }
}

const OVER: &str = "Nothing waits for you to sign in by this link any more. If you still have to, ask whoever sent it for a new one.";

/// What a link is for, if this server made it and it still opens anything.
struct Asked {
    server: Arc<Server>,
    t: Ticket,
    o: OAuth,
    /// The host of the service that is asked in their name, if it is known.
    of: Option<String>,
    why: String,
}

/// What the tickets of a server are signed with.
fn secret_of(server: &Server) -> Result<&[u8], No> {
    server.secret.get().map_err(|m| (broken(503, m), None))
}

fn asked(member: &Members, req: &Request, ticket: &str) -> Result<Asked, No> {
    let over = || (not(410, OVER), None);
    let now = crate::inbox::now_ms();
    let first = Ticket::claims(ticket).ok_or_else(over)?;
    let root = member(&first.member).ok_or_else(over)?;
    let t = Ticket::read(ticket, secret_of(&root)?, now).ok_or_else(over)?;
    let server = match t.tenant.as_str() {
        "default" => root,
        its => tenant_server(&root, its, false).map_err(|_| over())?,
    };
    let (e, o) = accounts::set(&server.program.file, &t.set).ok_or_else(over)?;
    let o = o.clone();
    let of = accounts::leads::server(e).filter(|u| !u.contains('{'));
    let of = of.map(|u| crate::net::host_of(&u));
    let runs = std::path::Path::new(&server.runs);
    let mut why = String::new();
    match &t.run {
        // The step waits yet, for the same person.
        Some((run, addr)) => {
            let path = journal_path(&server, run).ok_or_else(over)?;
            let waits = crate::trace::read(&path).map(|j| crate::until::open_waits(&j));
            let waits = waits.unwrap_or_default();
            let is = |w: &&Value| {
                let c = &w["connect"];
                w["addr"] == addr.as_str() && c["set"] == t.set && c["for"] == t.whose
            };
            let wait = waits.iter().find(is).ok_or_else(over)?;
            why = wait["connect"]["why"].as_str().unwrap_or("").to_string();
            if t.own {
                theirs(&server, req, run)?;
            }
        }
        // Made for no run, it is good for one sign-in.
        None => {
            let had = accounts::read(runs, &t.set, &t.whose);
            if had.is_some_and(|v| v["since"].as_u64().is_some_and(|s| s >= t.made)) {
                return Err(over());
            }
        }
    }
    Ok(Asked {
        server,
        t,
        o,
        of,
        why,
    })
}

/// Only the person who began the run on a page they are signed in to: whoever
/// else is given the link would have the agent act on an account of theirs.
fn theirs(server: &Arc<Server>, req: &Request, run: &str) -> Result<(), No> {
    let https = public_base(req).starts_with("https://");
    let under = match (server.me.as_str(), server.peers.get()) {
        ("", _) | (_, None) => String::new(),
        (me, _) => format!("/members/{me}"),
    };
    let under = match server.tenant.as_str() {
        "default" => under,
        t => format!("{under}/tenants/{t}"),
    };
    let doors = endpoint::all(&server.program.file).into_iter();
    let is = |e: &Expose| {
        let e = e.found_under(&under);
        let name = page_sign_in::cookie(&e.under, &e.path, https);
        let session = page_sign_in::sent(req.headers.get("cookie"), &name)?;
        let e = let_in(server, &e, page_sign_in::is(session).then_some(session)).ok()?;
        run.starts_with(&exposed_prefix(&e)).then_some(())
    };
    let mut pages = doors.filter(|(_, e)| e.page && e.signed_in.is_some());
    let told = "Only the person who started this may sign in here. Open the page you started it on, sign in to it, and use the button there.";
    pages
        .find_map(|(_, e)| is(e))
        .ok_or_else(|| (not(403, told), None))
}

/// Puts beside each sign-in that a run waits for the link to it, for whoever
/// runs the server to pass on.
pub(super) fn links(server: &Server, status: &mut Value) {
    let runs = std::path::Path::new(&server.runs);
    let id = status["id"].as_str().unwrap_or("").to_string();
    let waits = status["waits_until"].as_array_mut();
    for w in waits.into_iter().flatten() {
        if let Some(url) = accounts::link_of(runs, &id, w, false) {
            w["connect"]["url"] = json!(url);
        }
    }
}

/// The host a person is sent to, as they know it.
fn place(o: &OAuth) -> String {
    let at = o.authorize.as_ref().unwrap_or(o.at());
    crate::net::host_of(&at.now().unwrap_or_default())
}

/// How a server is called where nothing names the program.
fn program(server: &Server) -> String {
    let its = server.program.file.program.as_ref();
    its.map_or("This server", |p| p.title.as_deref().unwrap_or(&p.name))
        .to_string()
}

fn cookie_names(req: &Request) -> (String, String) {
    let https = public_base(req).starts_with("https://");
    let own = page_sign_in::cookie("", "connect", https);
    let begun = format!("{own}-in");
    (own, begun)
}

/// `GET /connect/<ticket>`: who asks, for what, and for whom.
fn asks(member: &Members, req: &Request, ticket: &str) -> Result<Go, No> {
    let mut a = asked(member, req, ticket)?;
    if a.o.discovers {
        let runs = std::path::Path::new(&a.server.runs);
        let now = host_of(&a.server).sign_in_now(&a.t.set, &a.t.whose, runs);
        a.o = now.map_err(|why| (broken(503, why), Some(ticket.to_string())))?;
    }
    let (own, _) = cookie_names(req);
    // Known by its own form only: no other site's page sends a person off to
    // sign in without their having read this one.
    let known = page_sign_in::sent(req.headers.get("cookie"), &own)
        .filter(|c| c.len() >= 32 && c.bytes().all(|b| b.is_ascii_alphanumeric()));
    let known = known.map_or_else(crate::login::own_number, String::from);
    let mark = accounts::mark(secret_of(&a.server)?, &known, ticket);
    let host = place(&a.o);
    let mut inside = String::new();
    if !a.why.trim().is_empty() {
        inside += &format!("<p>{}</p>\n", escaped(&a.why));
    }
    inside += &format!(
        "<p><strong>{}</strong> asks to act on your account at <strong>{}</strong>. What it does there, it does in your name.</p>\n<p>The account you sign in with is used for <strong>{}</strong>. If that is not you, close this page.</p>\n",
        escaped(&program(&a.server)),
        escaped(&host),
        escaped(&a.t.whose)
    );
    // One signs in at one place, and it may be another that is asked then.
    if let Some(of) = a.of.as_ref().filter(|of| **of != host) {
        inside += &format!(
            "<p>What you sign in to there is used at <strong>{}</strong>.</p>\n",
            escaped(of)
        );
    }
    if a.o.registers {
        inside += &format!(
            "<p class=\"quiet\">{} is not a program that {} knows: it tells it its own name, and nobody there has checked it. Go on only if you know who runs it.</p>\n",
            escaped(&program(&a.server)),
            escaped(&host)
        );
    }
    if !a.o.scopes.is_empty() {
        inside += &format!(
            "<p class=\"quiet\">It asks for: {}.</p>\n",
            escaped(&a.o.scopes.join(", "))
        );
    }
    inside += &format!(
        "<form method=\"post\" action=\"{}?go={mark}\"><p class=\"row\"><button class=\"main\">Go to {}</button></p></form>\n",
        escaped(ticket),
        escaped(&host)
    );
    let title = format!("Sign in to {}", a.t.set);
    let cookie = page_sign_in::set(&own, &known, 3600, false);
    Ok(Go::Page(page(req, &title, &inside), vec![cookie]))
}

/// The host that signs in for a server's tenant, with the keys it has.
fn host_of(server: &Server) -> crate::live::LiveHost {
    let mut h = crate::live::LiveHost::new(&server.program.file);
    let runs = std::path::Path::new(&server.runs);
    crate::host::Host::act_for(&mut h, &server.tenant, Some(runs));
    h
}

/// The button was pressed: off to where they sign in.
fn sends(member: &Members, req: &Request, ticket: &str) -> Result<Go, No> {
    let a = asked(member, req, ticket)?;
    let (own, begun) = cookie_names(req);
    let secret = secret_of(&a.server)?;
    let known = page_sign_in::sent(req.headers.get("cookie"), &own).unwrap_or("");
    let mark = accounts::mark(secret, known, ticket);
    let said = query_value(&req.query, "go").map(decoded);
    if known.is_empty() || !said.is_some_and(|s| endpoint::same_token(&s, &mark)) {
        let told = "This page was open for too long, or your browser keeps no cookies from it.";
        return Err((not(400, told), Some(ticket.to_string())));
    }
    let back = format!("{}{}", public_base(req), a.o.back());
    let way = Way {
        runs: std::path::Path::new(&a.server.runs),
        back: &back,
        secret,
    };
    let sent = host_of(&a.server).sends_to_sign_in(ticket, (&a.t.set, &a.t.whose), &way);
    let (url, kept) = sent.map_err(|why| (broken(503, why), Some(ticket.to_string())))?;
    Ok(Go::To(
        url,
        vec![page_sign_in::set(&begun, &kept, accounts::MEANWHILE, true)],
    ))
}

/// `GET /connected?code=…&state=…`, or another path that the program says:
/// they come back.
fn back(member: &Members, req: &Request) -> Result<Go, No> {
    let (_, cookie) = cookie_names(req);
    let kept = page_sign_in::sent(req.headers.get("cookie"), &cookie);
    let query = |k: &str| query_value(&req.query, k).map(decoded);
    let state = query("state").unwrap_or_default();
    let late = "It was done already, took too long, or was begun in another window. If you still have to sign in, open the link again.";
    let late = || (not(400, late), None);
    // Whose secret it is held to, it says itself.
    let said = kept.and_then(accounts::ticket_in);
    let first = said.and_then(Ticket::claims).ok_or_else(late)?;
    let root = member(&first.member).ok_or_else(late)?;
    let secret = secret_of(&root)?;
    let now = crate::inbox::now_ms();
    let begun = accounts::came_back(kept, Some(&state), secret, now).ok_or_else(late)?;
    // Who began the run was asked before they left: the cookie of its page
    // does not come along with somebody whom another site sends here.
    let a = asked_back(member, req, &begun.ticket)?;
    let again = || Some(begun.ticket.clone());
    // Each service sends people back to its own place, where it has one.
    if !begun.is_from(query("iss").as_deref()) || req.path != a.o.back() {
        return Err((late().0, again()));
    }
    if let Some(why) = query("error") {
        let more = query("error_description").unwrap_or_default();
        let why = if more.trim().is_empty() { why } else { more };
        let why: String = why.chars().filter(|c| !c.is_control()).take(300).collect();
        let told = format!("{} says: {why}", place(&begun.put(&a.o)));
        return Err((not(403, &told), again()));
    }
    let code = query("code").ok_or_else(late)?;
    let back = format!("{}{}", public_base(req), a.o.back());
    let way = Way {
        runs: std::path::Path::new(&a.server.runs),
        back: &back,
        secret,
    };
    host_of(&a.server)
        .signed_in_with(&a.t, (&state, &begun), &code, &way)
        .map_err(|why| (broken(502, why), again()))?;
    look_at_data(&a.server);
    let inside = format!(
        "<p><strong>{}</strong> can act on your account now, and goes on by itself. You can close this page.</p>\n",
        escaped(&program(&a.server))
    );
    let title = format!("You are signed in to {}", a.t.set);
    let gone = page_sign_in::set(&cookie, "", 0, true);
    Ok(Go::Page(page(req, &title, &inside), vec![gone]))
}

fn asked_back(member: &Members, req: &Request, ticket: &str) -> Result<Asked, No> {
    let mut a = Ticket::claims(ticket).unwrap_or_default();
    let own = std::mem::take(&mut a.own);
    if !own {
        return asked(member, req, ticket);
    }
    let root = member(&a.member).ok_or_else(|| (not(410, OVER), None))?;
    asked(member, req, &a.written(secret_of(&root)?))
}

// ---- the operator's own routes ----------------------------------------------------

/// `/accounts`: who is signed in where, a link for somebody, and an account
/// taken away.
pub(super) fn route(server: &Arc<Server>, req: &Request, segments: &[&str]) -> (u16, Value) {
    let runs = std::path::Path::new(&server.runs);
    let file = &server.program.file;
    let sets = accounts::names(file);
    let none = |set: &str| {
        let has = match sets.is_empty() {
            true => "this program has none whose calls act on a person's account".to_string(),
            false => format!(
                "those whose calls act on a person's account are {}",
                sets.join(", ")
            ),
        };
        (
            404,
            json!({"error": format!("no tools `{set}` here: {has}")}),
        )
    };
    match (req.method.as_str(), segments) {
        ("GET", ["accounts"]) => (200, json!({"accounts": listed(file, runs), "tools": sets})),
        ("POST", ["accounts", set]) => {
            let Some(set) = accounts::of(file, set) else {
                return none(set);
            };
            let whose = req.body["for"].as_str().unwrap_or("").trim();
            if whose.is_empty() {
                let why = "say whose account it is, as the program names them: {\"for\": \"u-7\"}";
                return (400, json!({"error": why}));
            }
            let minutes = match &req.body["minutes"] {
                Value::Null => LINK_MINUTES,
                v => match v.as_u64().filter(|n| (1..=MOST_MINUTES).contains(n)) {
                    Some(n) => n,
                    None => {
                        let why = format!("`minutes` is a number from 1 to {MOST_MINUTES}");
                        return (400, json!({"error": why}));
                    }
                },
            };
            let now = crate::inbox::now_ms();
            let t = Ticket {
                set: set.to_string(),
                whose: whose.to_string(),
                made: now,
                until: now / 1000 + minutes * 60,
                ..Ticket::default()
            };
            let until = crate::keep::stamp(t.until * 1000);
            match accounts::link(runs, t) {
                Some(url) => (201, json!({"url": url, "until": until})),
                None => (
                    500,
                    json!({"error": "this server does not know its address"}),
                ),
            }
        }
        ("DELETE", ["accounts", set, whose]) => {
            let set = accounts::of(file, set).unwrap_or(set);
            match host_of(server).leaves(set, &decoded(whose), runs) {
                Ok(None) => (
                    404,
                    json!({"error": "nobody of that name is signed in there"}),
                ),
                Ok(Some(told)) => {
                    look_at_data(server);
                    (
                        200,
                        json!({"set": set, "for": decoded(whose), "told": told}),
                    )
                }
                Err(why) => (500, json!({"error": why})),
            }
        }
        _ => (404, json!({"error": "no such route"})),
    }
}

/// Every connection, and whether the program can go on with it.
pub(crate) fn listed(file: &crate::ast::File, runs: &std::path::Path) -> Vec<Value> {
    let line = |(set, mut v): (String, Value)| {
        let its = accounts::set(file, &set);
        let good = its.is_some_and(|(e, o)| accounts::good(e, o, &v));
        let since = v["since"].as_u64().map(crate::keep::stamp);
        if let Some(m) = v.as_object_mut() {
            for k in ["by", "of", "resource"] {
                m.remove(k);
            }
            m.insert("set".into(), set.into());
            m.insert("since".into(), json!(since));
            m.insert("good".into(), good.into());
        }
        v
    };
    accounts::all(runs).into_iter().map(line).collect()
}
