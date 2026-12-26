//! Signing people in to the services of a program (`src/accounts.rs`), with
//! the keys, the proxy and the rules of any other call.

use super::*;
use crate::accounts::{self, Client, Ticket};
use crate::oauth::Asks;
use std::path::Path;

/// Where a sign-in is made: whose runs keep it, where the person comes back
/// to, and the secret of whoever sends them.
pub struct Way<'a> {
    pub runs: &'a Path,
    pub back: &'a str,
    pub secret: &'a [u8],
}

impl LiveHost {
    fn reads(&self, url: &str) -> crate::oauth::Answer {
        crate::net::guard(url, true)?;
        crate::signed::get(&self.certs, url)
    }

    fn of_people(&self, set: &str) -> Result<(Endpoint, OAuth), String> {
        let its = accounts::set(&self.file, set);
        let (e, o) =
            its.ok_or_else(|| format!("no tools `{set}` whose calls act on a person's account"))?;
        Ok((e.clone(), o.clone()))
    }

    /// This program at the sign-in, by the name it has there or is given.
    fn known_as(&self, e: &Endpoint, o: &OAuth, way: &Way) -> Result<Asks, String> {
        let mut asks = self.sign_in(e, o)?;
        if o.registers {
            let program = self.file.program.as_ref();
            let program = program.map_or("leash", |p| p.title.as_deref().unwrap_or(&p.name));
            let post = |url: &str, body: &Value| self.asks_a_name(url, body);
            let c = accounts::registered(
                way.runs,
                (e, o),
                program,
                way.back,
                &|u: &str| self.reads(u),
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
        set: &str,
        way: &Way,
    ) -> Result<(String, String), String> {
        let (e, o) = self.of_people(set)?;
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
            &|u: &str| self.reads(u),
        )
    }

    /// They came back with a code: it is exchanged and kept.
    pub fn signed_in_with(
        &self,
        t: &Ticket,
        (state, ticket): (&str, &str),
        code: &str,
        way: &Way,
    ) -> Result<(), String> {
        let (e, o) = self.of_people(&t.set)?;
        let asks = self.known_as(&e, &o, way)?;
        accounts::finish(
            asks,
            &o,
            t,
            (state, ticket),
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
        let Some(left) = accounts::drop(runs, set, whose)? else {
            return Ok(None);
        };
        // A set the program no longer has is asked nothing.
        let Ok((e, o)) = self.of_people(set) else {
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
                &|u: &str| self.reads(u),
                |at, form, basic| self.post_form(at, form, basic),
            )
        });
        Ok(Some(told))
    }

    fn asks_a_name(&self, url: &str, body: &Value) -> crate::oauth::Answer {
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
