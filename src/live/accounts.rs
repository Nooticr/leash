//! Signing people in to the services of a program (`src/accounts.rs`), with
//! the keys, the proxy and the rules of any other call.

use super::*;
use crate::accounts::{self, leads, Begun, Client, Ticket};
use crate::oauth::Asks;
use std::borrow::Cow;
use std::path::Path;

/// Where a sign-in is made: whose runs keep it, where the person comes back
/// to, and the secret of whoever sends them.
pub struct Way<'a> {
    pub runs: &'a Path,
    pub back: &'a str,
    pub secret: &'a [u8],
}

impl LiveHost {
    fn reads(&self, ep: &Endpoint, url: &str) -> crate::oauth::Answer {
        self.may_lead(ep, url)?;
        crate::net::guard(url, true)?;
        crate::signed::get(&self.certs, url)
    }

    /// The set as it is on this machine, and its sign-in as it is written.
    fn of_people(&self, set: &str) -> Result<(Endpoint, OAuth), String> {
        let its = accounts::set(&self.file, set);
        let (e, o) =
            its.ok_or_else(|| format!("no tools `{set}` whose calls act on a person's account"))?;
        let here = self.tools.get(&e.name).unwrap_or(e);
        Ok((here.clone(), o.clone()))
    }

    /// Whether the server of a set may send this engine to an address
    /// (`issuer: discover`): what it says is the word of whoever runs it. An
    /// address that the program wrote is not asked about here.
    pub(super) fn may_lead(&self, ep: &Endpoint, url: &str) -> Result<(), String> {
        use crate::{egress, net};
        if !ep.oauth.as_ref().is_some_and(|o| o.discovers) {
            return Ok(());
        }
        let server = leads::server(ep).unwrap_or_default();
        let no = |why: &str| {
            let (from, to) = (net::hide(&server), net::hide(url));
            Err(format!("{from} says that people sign in at {to}: {why}"))
        };
        let near = |u: &str| u.starts_with("http://") && net::is_local(u);
        if !(url.starts_with("https://") || near(url) && net::is_local(&server)) {
            return no("that is not on https://");
        }
        let inside = |u: &str| {
            let host = net::host_of(u);
            let at = net::look_up(&host, egress::port_of(u)).unwrap_or_default();
            egress::private_host(&host).is_some()
                || at.iter().any(|a| egress::is_private_ip(a.ip()))
        };
        if inside(url) && !inside(&server) {
            return no("that is in a private network, and the server is not");
        }
        let rules = egress::rules(&self.file, None);
        let looked = || {
            let look = rules.deny_private.then(|| egress::resolve_public(url));
            look.and_then(Result::err)
        };
        match rules.refuses_url(url).or_else(looked) {
            Some(why) => no(&why),
            None => Ok(()),
        }
    }

    /// The sign-in of a set as a person finds it now: where its server leads
    /// (`issuer: discover`), and what it wants to be allowed.
    fn leads(&self, (e, o): (&Endpoint, OAuth), whose: &str, runs: &Path) -> Result<OAuth, String> {
        if !o.discovers {
            return Ok(o);
        }
        let server = leads::server(e).ok_or_else(|| {
            let var = e.url_var.as_deref().unwrap_or("`url`");
            format!(
                "tools `{}`: {var} is not set, and says where its server is",
                e.name
            )
        })?;
        // A server of MCP is greeted, and any other is asked for the address
        // it stands at.
        let mcp = e.apis.is_empty();
        let hello = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": e.speaks.greeting()});
        // As its calls are made, but for the token.
        let fixed = e.headers.iter();
        let fixed = fixed.filter_map(|h| Some((h.name.clone(), h.text.clone()?)));
        let mut headers: Vec<(String, String)> = match mcp {
            true => vec![
                ("content-type".into(), "application/json".into()),
                (
                    "accept".into(),
                    "application/json, text/event-stream".into(),
                ),
            ],
            false => vec![("accept".into(), "application/json".into())],
        };
        headers.extend(fixed);
        let asks = || {
            let body = hello.to_string();
            let within = Duration::from_secs(30);
            let (method, body) = match mcp {
                true => ("POST", body.as_bytes()),
                false => ("GET", &[][..]),
            };
            let said = self.asks_bytes(method, &server, &headers, true, body, within)?;
            Ok((said.code, said.asks))
        };
        let get = |u: &str| self.reads(e, u);
        let mut led = leads::of(&server, &asks, &get)?;
        if o.scopes.is_empty() {
            let had = accounts::read(runs, e.account(), whose).unwrap_or_default();
            if had["by"] == led.issuer {
                led.scopes = leads::both(&led.scopes, &accounts::listed(&had["scopes"]));
                led.scopes = leads::both(&led.scopes, &accounts::listed(&had["wants"]));
            }
            // Without it, some give a token for an hour and none to renew it.
            let place = accounts::described(&led.issuer, &get)?;
            let stays = "offline_access";
            if accounts::listed(&place["scopes_supported"])
                .iter()
                .any(|s| s == stays)
            {
                led.scopes = leads::both(&led.scopes, &[stays.into()]);
            }
        }
        Ok(led.put(&o))
    }

    /// The same, for the page that sends a person there.
    pub fn sign_in_now(&self, set: &str, whose: &str, runs: &Path) -> Result<OAuth, String> {
        let (e, o) = self.of_people(set)?;
        self.leads((&e, o), whose, runs)
    }

    /// The sign-in that a kept account was made at: what renews its token
    /// goes back to who gave it, whoever the server names today.
    pub(super) fn kept_at<'o>(
        &self,
        ep: &Endpoint,
        o: &'o OAuth,
        whose: &str,
        runs: &Path,
    ) -> Result<Cow<'o, OAuth>, String> {
        if !o.discovers {
            return Ok(Cow::Borrowed(o));
        }
        let its = ep.account();
        let v = accounts::read(runs, its, whose);
        let v = v.ok_or_else(|| accounts::none_of(its, whose, None))?;
        let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let led = leads::Led {
            issuer: text("by"),
            resource: text("resource"),
            scopes: accounts::listed(&v["scopes"]),
        };
        Ok(Cow::Owned(led.put(o)))
    }

    /// A server let this person in, and not to this call.
    pub(super) fn wants_more(&self, ep: &Endpoint, scopes: &[String]) {
        let open = |o: &&OAuth| o.discovers && o.scopes.is_empty();
        if scopes.is_empty() || ep.oauth.as_ref().filter(open).is_none() {
            return;
        }
        if let Ok((runs, whose)) = self.account_of(ep) {
            accounts::wants(runs, ep.account(), whose, scopes);
        }
    }

    /// This program at the sign-in, by the name it has there or is given.
    fn known_as(&self, e: &Endpoint, o: &OAuth, way: &Way) -> Result<Asks, String> {
        let mut asks = self.sign_in(e, o)?;
        if o.registers {
            let program = self.file.program.as_ref();
            let program = program.map_or("leash", |p| p.title.as_deref().unwrap_or(&p.name));
            let post = |url: &str, body: &Value| self.asks_a_name(e, url, body);
            let c = accounts::registered(
                way.runs,
                (e, o),
                program,
                way.back,
                &|u: &str| self.reads(e, u),
                &post,
            )?;
            (asks.client, asks.secret) = (c.id, c.secret);
        }
        Ok(asks)
    }

    /// Where to send a person to sign in, and what keeps it theirs meanwhile.
    pub fn sends_to_sign_in(
        &self,
        ticket: &str,
        (set, whose): (&str, &str),
        way: &Way,
    ) -> Result<(String, String), String> {
        let (e, o) = self.of_people(set)?;
        let o = self.leads((&e, o), whose, way.runs)?;
        let asks = self.known_as(&e, &o, way)?;
        let client = Client {
            id: asks.client,
            secret: asks.secret,
        };
        let now = crate::inbox::now_ms();
        accounts::begin(
            (&e, &o),
            &client,
            way.back,
            ticket,
            way.secret,
            now,
            &|u: &str| self.reads(&e, u),
        )
    }

    /// They came back with a code: it is exchanged and kept.
    pub fn signed_in_with(
        &self,
        t: &Ticket,
        (state, begun): (&str, &Begun),
        code: &str,
        way: &Way,
    ) -> Result<(), String> {
        let (e, o) = self.of_people(&t.set)?;
        let o = begun.put(&o);
        let asks = self.known_as(&e, &o, way)?;
        accounts::finish(
            asks,
            (&e, &o),
            t,
            (state, &begun.ticket),
            code,
            way.back,
            way.secret,
            way.runs,
            |at, form, basic| self.post_form(at, form, basic),
        )
    }

    /// Takes somebody's account away, and tells the service where it can be
    /// told: `None` where there was none, or whether it was told.
    pub fn leaves(&self, set: &str, whose: &str, runs: &Path) -> Result<Option<bool>, String> {
        // Where it was made is known by it alone, if its server led there.
        let made = self.of_people(set).and_then(|(e, o)| {
            let o = self.kept_at(&e, &o, whose, runs)?.into_owned();
            Ok((e, o))
        });
        let Some(left) = accounts::drop(runs, set, whose)? else {
            return Ok(None);
        };
        // A set the program no longer has is asked nothing.
        let Ok((e, o)) = made else {
            return Ok(Some(false));
        };
        let client = left.client.or_else(|| {
            let asks = self.sign_in(&e, &o).ok()?;
            Some(Client {
                id: asks.client,
                secret: asks.secret,
            })
        });
        let told = client.is_some_and(|c| {
            accounts::revoked(
                &o,
                &c,
                &left.tokens,
                &|u: &str| self.reads(&e, u),
                |at, form, basic| {
                    self.may_lead(&e, at)?;
                    self.post_form(at, form, basic)
                },
            )
        });
        Ok(Some(told))
    }

    fn asks_a_name(&self, ep: &Endpoint, url: &str, body: &Value) -> crate::oauth::Answer {
        self.may_lead(ep, url)?;
        crate::net::guard(url, true)?;
        let r = self
            .agent_for(url)?
            .post(url)
            .timeout(Duration::from_secs(30))
            .set("accept", "application/json")
            .set("content-type", "application/json")
            .send_string(&body.to_string());
        let r = match r {
            Ok(r) => r,
            Err(ureq::Error::Status(_, r)) => r,
            Err(e) => return Err(crate::redact::text(&unreachable(url, &e))),
        };
        if let Some(why) = crate::net::redirected(url, &r) {
            return Err(why);
        }
        let status = r.status();
        let body =
            crate::quiet::body_of(r).map_err(|e| format!("{}: {e}", crate::net::hide(url)))?;
        Ok((status, body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a server says is the word of whoever runs it: it sends this
    /// engine nowhere that a stranger may not.
    #[test]
    fn a_server_sends_nobody_into_a_private_network() {
        let program = |url: &str, policy: &str| {
            let text = format!(
                "use roles {{ a }}\ntools notes {{ url: \"{url}\" oauth {{ account: per person issuer: discover client: register }} tool all() -> Text reads \"All.\" }}\n{policy}\nmain(u: Text) -> Text {{ access {{ run: [a] }} connect notes for u timeout 1d  call all() -> t: Text  return t }}"
            );
            crate::Program::parse(&text).unwrap().file
        };
        let may = |url: &str, policy: &str, to: &str| {
            let host = LiveHost::new(&program(url, policy));
            let ep = host.tools["notes"].clone();
            host.may_lead(&ep, to).err().unwrap_or_default()
        };
        let far = "https://203.0.113.7/mcp";
        assert_eq!(may(far, "", "https://203.0.113.9/in"), "");
        for to in [
            "https://10.0.0.8/in",
            "https://169.254.169.254/latest",
            "https://localhost/in",
            "https://[::1]/in",
        ] {
            let why = may(far, "", to);
            assert!(why.contains("in a private network"), "{to}: {why}");
        }
        for to in ["http://203.0.113.9/in", "http://127.0.0.1/in", "file:///x"] {
            let why = may(far, "", to);
            assert!(why.contains("not on https://"), "{to}: {why}");
        }
        // One on this machine leads where it likes, and in the clear to
        // this machine alone.
        let near = "http://127.0.0.1:9/mcp";
        assert_eq!(may(near, "", "http://127.0.0.1:8/in"), "");
        assert!(!may(near, "", "http://203.0.113.9/in").is_empty());
        let only = "policy { egress allow [\"203.0.113.7\"] }";
        assert_eq!(may(far, only, "https://203.0.113.7/in"), "");
        assert!(!may(far, only, "https://203.0.113.9/in").is_empty());
    }
}
