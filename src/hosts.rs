//! Where the requests of an `api` go when the call says a part of it
//! (SPEC §3, *An address that differs from call to call*).
//!
//! ```text
//! api shop {
//!   url: "https://{shop}.myshopify.com/admin"      // a part of the host, or of the path
//!   key: SHOP_TOKEN per tenant
//!   tool orders(shop: Text) -> List<Order> get "/orders.json" "The open orders."
//! }
//! api partners {
//!   hosts: ["*.partner.example"]                   // the whole address, at one of these
//!   key: PARTNER_KEY
//!   tool tell(to: Url, job: Text) -> Text post "{to}" "Tells a partner."
//! }
//! ```
//!
//! A key goes only where the program wrote: below the names that end the
//! host, or to the hosts listed. Which of them is the program's to say, in a
//! `call` or in a task's list of tools, and never an agent's nor that of a
//! text from outside, unless it is one of a type's few words: whoever has a
//! name below a domain that many share would be sent the key.

use crate::ast::{ApiTool, Endpoint, File, Type};
use serde_json::{Map, Value};

/// The parts of an address that a call fills in, in order.
pub fn parts(url: &str) -> Vec<&str> {
    let mut all = vec![];
    let mut rest = url;
    while let Some((_, after)) = rest.split_once('{') {
        let Some((name, on)) = after.split_once('}') else {
            break;
        };
        all.push(name);
        rest = on;
    }
    all
}

/// Its host and its port, as written.
fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split(['/', '?', '#']).next().unwrap_or("")
}

/// Why an address written with parts to fill in is none, if so.
pub fn wrong(url: &str) -> Option<String> {
    let (open, shut) = (url.matches('{').count(), url.matches('}').count());
    if open + shut == 0 {
        return None;
    }
    let names = parts(url);
    let is_name = |n: &&str| {
        n.starts_with(|c: char| c.is_alphabetic() || c == '_')
            && n.chars().all(|c| c.is_alphanumeric() || c == '_')
    };
    if open != shut || names.len() != open || !names.iter().all(is_name) {
        return Some(
            "a part that a call fills in is the name of an input between `{` and `}`".into(),
        );
    }
    if url
        .split_once("://")
        .is_none_or(|(scheme, _)| scheme.contains('{'))
    {
        return Some("it begins with `https://`, and with no part to fill in".into());
    }
    let host = host(url);
    let (_, end) = host.rsplit_once('}')?;
    if host.contains('@') || host.contains(':') && parts(host.rsplit(':').next()?).len() == 1 {
        return Some("a name, a password or a port is not filled in".into());
    }
    let end = end.split(':').next().unwrap_or("");
    let below = end.split('.').skip(1).filter(|l| !l.is_empty()).count();
    (below < 2 && end != ".localhost").then(|| {
        "after the last part that is filled in, the host goes on with a domain of yours or of the service (`{shop}.myshopify.com`): with less, the call would go anywhere, and the key with it".into()
    })
}

/// The address of the set for this call: its parts filled in, and taken out
/// of what the request sends.
pub fn filled(
    ep: &Endpoint,
    tool: &ApiTool,
    args: &mut Map<String, Value>,
) -> Result<String, String> {
    let url = ep.url.as_deref().unwrap_or("");
    if !url.contains('{') {
        return Ok(url.to_string());
    }
    // What the compiler has not read, it has not held to anything.
    if let Some(var) = &ep.url_var {
        return Err(format!(
            "`{var}` holds an address with a part to fill in: such a part is written in the program, `url: \"https://{{shop}}.example.com\"`"
        ));
    }
    let of_host = parts(host(url));
    let mut out = String::new();
    let mut rest = url;
    let mut used = vec![];
    while let Some((before, after)) = rest.split_once('{') {
        let (name, on) = after.split_once('}').unwrap_or((after, ""));
        let v = args.get(name).filter(|v| !v.is_null());
        let v = v.ok_or_else(|| format!("`{}` needs `{name}`: it is in the address", tool.name))?;
        let text = crate::expr::text(v);
        let in_host = used.len() < of_host.len();
        out.push_str(before);
        match in_host {
            true if !is_label(&text) => {
                return Err(format!(
                    "`{}`: `{name}` is a part of the host, letters, digits and `-` alone (63 at most), and {text:?} is not",
                    tool.name
                ))
            }
            true => out.push_str(&text.to_ascii_lowercase()),
            false if text.is_empty() || crate::net::climbs(&text) => {
                return Err(format!(
                    "`{}`: `{name}` is {text:?}, which is no part of a path",
                    tool.name
                ))
            }
            false => out.push_str(&crate::live::encoded(&text)),
        }
        used.push(name.to_string());
        rest = on;
    }
    out.push_str(rest);
    args.retain(|k, _| !used.contains(k));
    Ok(out)
}

fn is_label(text: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
    !text.is_empty()
        && text.len() <= 63
        && text.chars().all(plain)
        && !text.starts_with('-')
        && !text.ends_with('-')
}

/// Whether the calls of a tool go to more than one host: one that is not
/// there says nothing of the others.
pub fn many(f: &File, full: &str) -> bool {
    let set = full.split('.').next().unwrap_or(full);
    let set = f.tools.iter().find(|e| e.name == set);
    set.and_then(|e| e.url.as_deref())
        .is_some_and(|u| host(u).contains('{'))
}

/// Whether the `egress` of the policy may let such an address through, once
/// it is filled in: the call itself is held to it.
pub fn may_be_let(f: &File, url: &str) -> bool {
    let Some((_, end)) = host(url).rsplit_once('}') else {
        return false;
    };
    let end = end.split(':').next().unwrap_or("");
    let mut allowed = f.egress.iter().flat_map(|l| &l.allow);
    allowed.any(|p| crate::egress::place(p).ends_with(end))
}

/// The same address for the rules of `egress`, which read it before the
/// call is made: as far as it can be filled in.
pub fn shown(ep: &Endpoint, url: String, full: &str, args: &Value) -> String {
    let name = full.rsplit('.').next().unwrap_or(full);
    let mut all = ep.apis.iter().chain(&ep.contracts);
    let Some(tool) = all.find(|t| t.name == name) else {
        return url;
    };
    let mut args = args.as_object().cloned().unwrap_or_default();
    match url.contains('{') {
        true => filled(ep, tool, &mut args).unwrap_or(url),
        false => url,
    }
}

/// Why an address that comes with the call is not one of those listed.
pub fn refusal(ep: &Endpoint, url: &str) -> Option<String> {
    if ep.hosts.is_empty() {
        return None;
    }
    let known = |p: &String| crate::egress::lets(p, url);
    (!ep.hosts.iter().any(known)).then(|| {
        let whole = ep.hosts.iter().any(|p| crate::egress::is_address(p));
        let shown = match whole {
            true => crate::net::hide(url),
            false => crate::net::host_of(url),
        };
        format!(
            "`{shown}` is none of the `hosts` of `{}` ({})",
            ep.name,
            ep.hosts.join(", ")
        )
    })
}

/// Whether something goes along that is for that service alone.
pub fn keyed(e: &Endpoint) -> bool {
    let line = |h: &crate::ast::Header| h.var.is_some();
    e.key.is_some()
        || e.oauth.is_some()
        || e.login.is_some()
        || e.x402.is_some()
        || e.headers.iter().any(line)
}

/// The inputs of a tool that say to which host the key goes, among more than
/// the program has written out.
pub fn decide<'a>(f: &File, e: &'a Endpoint, t: &'a ApiTool) -> Vec<&'a str> {
    if !keyed(e) && !crate::secrets::takes(f, t) {
        return vec![];
    }
    let few = |name: &str| {
        let ty = t.inputs.iter().find(|(n, _)| n == name).map(|(_, ty)| ty);
        match ty.map(|t| f.solid(t)) {
            Some(Type::Named(n)) => f.type_decl(n).is_some_and(|d| !d.choices.is_empty()),
            _ => false,
        }
    };
    let whole = (t.addressed_by()).filter(|_| e.hosts.iter().any(|h| h.contains('*')));
    let some = parts(host(e.url.as_deref().unwrap_or("")));
    let some = some.into_iter().filter(|n| !few(n));
    whole.into_iter().chain(some).collect()
}

/// Those are the program's to give: an agent is not told of them.
pub fn settle(f: &mut File) {
    let mut ours = vec![];
    for (i, e) in f.tools.iter().enumerate() {
        for (k, t) in e.apis.iter().chain(&e.contracts).enumerate() {
            for n in decide(f, e, t) {
                ours.push((i, k, n.to_string()));
            }
        }
    }
    for (i, k, n) in ours {
        let e = &mut f.tools[i];
        let Some(t) = e.apis.iter_mut().chain(&mut e.contracts).nth(k) else {
            continue;
        };
        let own = &mut t.own;
        if !own.contains(&n) {
            own.push(n);
        }
    }
}

/// Whether the address of a set differs from call to call.
pub fn differs(e: &Endpoint) -> bool {
    e.url.as_deref().is_some_and(|u| u.contains('{'))
}

/// What a set of an MCP server says wrongly of where its calls go: the same
/// as of an api, and what the engine asks that server without a call.
pub fn of_a_server(f: &File, e: &Endpoint) -> Vec<(usize, String)> {
    if !differs(e) || !e.apis.is_empty() || e.db {
        return vec![];
    }
    let part = |url: &str| parts(url).first().map_or("", |n| n).to_string();
    let part = part(e.url.as_deref().unwrap_or(""));
    let mut out = problems(f, e);
    let set = format!("tools `{}`", e.name);
    let said = |n: &&String| !e.contracts.iter().any(|t| t.name == **n);
    if e.ucp.is_some() {
        let why = "a shop (`ucp`) is at one address: write a set for each";
        out.push((e.line, format!("{set}: `{{{part}}}` in its `url`: {why}")));
    } else if e.all || e.names.iter().any(|n| said(&n)) {
        let name = e.names.iter().find(said).map_or("search", |n| n);
        out.push((
            e.line,
            format!("{set}: `{{{part}}}` in its `url` is an input of each of its tools, so each says what it takes, `tool {name}({part}: Text, ...) -> Text \"What it gives\"`: `use` names those that its server tells of, and there is no one server to ask"),
        ));
    }
    out
}

/// What an api says wrongly of where its requests go.
pub fn problems(f: &File, e: &Endpoint) -> Vec<(usize, String)> {
    let mut out = vec![];
    let (word, its) = match e.apis.is_empty() && !e.contracts.is_empty() {
        true => ("tools", "server"),
        false => ("api", "api"),
    };
    let api = format!("{word} `{}`", e.name);
    let url = e.url.as_deref().unwrap_or("");
    if let Some(why) = wrong(url) {
        return vec![(e.line, format!("{api}: `url: {url:?}`: {why}"))];
    }
    let names = parts(url);
    if e.proto.is_some() && !names.is_empty() {
        return vec![(
            e.line,
            format!("{api} speaks gRPC (`proto`): its `url` has no part that a call fills in"),
        )];
    }
    for (i, n) in names.iter().enumerate() {
        if names[..i].contains(n) {
            out.push((e.line, format!("{api}: `url` is filled with `{n}` twice")));
        }
    }
    let of_host = parts(host(url));
    for t in e.apis.iter().chain(&e.contracts) {
        for n in &names {
            let ty = t.inputs.iter().find(|(x, _)| x == n).map(|(_, ty)| ty);
            let few = |ty: &Type| match f.under(ty) {
                Type::Named(d) => f.type_decl(d).is_some_and(|d| !d.choices.is_empty()),
                Type::Text => true,
                Type::Int => !of_host.contains(n),
                _ => false,
            };
            if ty.is_none() {
                out.push((
                    t.line,
                    format!(
                        "tool `{}`: `{{{n}}}` is in the address of its {its}, and it has no such input: `tool {}({n}: Text, ...)`",
                        t.name, t.name
                    ),
                ));
            } else if !ty.is_some_and(few) {
                out.push((
                    t.line,
                    format!("tool `{}`: `{n}` is a part of the address: a `Text`, or a type that is one of a few words", t.name),
                ));
            } else if t.sent(n).is_some() || t.whole.as_deref() == Some(*n) {
                out.push((
                    t.line,
                    format!(
                        "tool `{}`: `{n}` goes in the address of its {its} (`url`), and nowhere else",
                        t.name
                    ),
                ));
            } else if t.holes().unwrap_or_default().iter().any(|(h, _)| h == n) {
                out.push((
                    t.line,
                    format!(
                        "tool `{}`: `{{{n}}}` is in the address of its {its} already",
                        t.name
                    ),
                ));
            }
        }
    }
    let line = e.line;
    if !e.hosts.is_empty() && e.apis.iter().all(|t| t.addressed_by().is_none()) {
        out.push((
            line,
            format!("{api}: `hosts` says where the addresses may be that come with a call (`post \"{{to}}\"`), and it has no such tool: its `url` says where its requests go"),
        ));
    }
    for h in &e.hosts {
        let named = crate::egress::place(h);
        let clear = h.starts_with("http://") && !crate::net::is_local(h);
        let why = match crate::egress::entry_problem(h) {
            Some(why) => Some(why),
            None if named == "*" => {
                Some("`*` is every host there is: name those the key is for".into())
            }
            None if clear || h.starts_with("http://") && !crate::egress::is_address(h) => {
                Some(format!("`{h}`: a host alone, asked over https"))
            }
            None if named.starts_with("*.") && named.matches('.').count() < 2 => Some(format!(
                "`{h}` is every host of `{}`: name a domain of yours, or of the service",
                &named[1..]
            )),
            None => None,
        };
        if let Some(why) = why {
            out.push((line, format!("{api}: `hosts`: {why}")));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_filled_within_its_domain() {
        let ep = Endpoint {
            url: Some("https://{shop}.my.example:8443/v1/{account}/".into()),
            ..Default::default()
        };
        let tool = ApiTool::default();
        let ask = |shop: &str, account: &str| {
            let v = serde_json::json!({"shop": shop, "account": account, "id": 7});
            let mut args = v.as_object().unwrap().clone();
            filled(&ep, &tool, &mut args).map(|u| (u, args.len()))
        };
        let good = ask("North-1", "a b/c").unwrap();
        assert_eq!(good.0, "https://north-1.my.example:8443/v1/a%20b%2Fc/");
        assert_eq!(good.1, 1);
        for bad in [
            "",
            "a.evil.example/",
            "x@evil",
            "a.b",
            "-a",
            "a-",
            "é",
            "a:80",
            "a#",
            "a%2f",
        ] {
            assert!(ask(bad, "x").is_err(), "{bad}");
        }
        for bad in ["", "..", "%2e%2e"] {
            assert!(ask("x", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_host_ends_with_a_domain() {
        for good in [
            "https://a.example",
            "https://{x}.a.example/{y}",
            "https://s-{x}-eu.a.example",
            "https://a.example/{x}",
            "http://{x}.localhost:9000/",
        ] {
            assert_eq!(wrong(good), None, "{good}");
        }
        for bad in [
            "https://{x}",
            "https://{x}.com",
            "https://{x}com.",
            "https://a.example.{x}",
            "https://{x}@a.example",
            "https://a.example:{x}",
            "{x}://a.example",
            "https://{x y}.a.example",
            "https://{}.a.example",
            "https://{x.a.example",
        ] {
            assert!(wrong(bad).is_some(), "{bad}");
        }
    }
}
