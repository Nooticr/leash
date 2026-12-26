//! A tool of an `api` that is one call of the Agent2Agent protocol: `rpc
//! "SendMessage"`, `rpc "GetTask"`, of an agent somebody else runs (`a2a:
//! yes`). Which calls there are, and how each is written, is in
//! `a2a/calls.rs`; here they are sent, as any request of an `api` is.

use super::*;
use crate::a2a::calls::{self, CallBack, Does, Gathered, Given, No};
use crate::a2a::client::{self, Interface};
use serde_json::Map;

/// The input that is the whole of a request here. No program can write it.
const BODY: &str = "\u{b7}body";

/// Tasks a list is asked for at a time, and at most.
const PAGE: u64 = 100;
const MOST: usize = 10_000;

/// One agent, for the length of one call of a tool.
struct Desk<'c> {
    host: &'c LiveHost,
    ep: Endpoint,
    tool: &'c ApiTool,
    /// What the program says it is at, for what is told.
    shown: String,
    to: Interface,
    card: Value,
    /// The inputs that go in a header, and what they hold.
    beside: Vec<(String, Type)>,
    held: Map<String, Value>,
    purse: Option<&'c crate::x402::Purse>,
}

impl LiveHost {
    /// Makes the call. A task the agent begins is let go of again where this
    /// side stops waiting for what it was to hand over.
    pub(super) fn by_a2a(
        &self,
        ep: &Endpoint,
        tool: &ApiTool,
        args: &Value,
        key: &str,
        purse: Option<&crate::x402::Purse>,
    ) -> Result<Value, String> {
        let does = Does::named(&tool.path)
            .ok_or_else(|| format!("\"{}\" is no call of Agent2Agent", tool.path))?;
        let mut left = args.as_object().cloned().unwrap_or_default();
        let mut here = std::borrow::Cow::Borrowed(ep);
        if ep.url.as_deref().is_some_and(|u| u.contains('{')) {
            let at = crate::hosts::filled(ep, tool, &mut left)?;
            here.to_mut().url = Some(at);
        }
        let ep = &*here;
        let beside: Vec<_> = (tool.inputs.iter())
            .filter(|(n, _)| matches!(tool.sent(n), Some((Place::Header, _))))
            .cloned()
            .collect();
        let mut held = Map::new();
        for (n, _) in &beside {
            held.insert(n.clone(), left.remove(n).unwrap_or(Value::Null));
        }
        let given = calls::given(tool, does, &mut left);
        // However many requests it takes.
        let whole = ep.timeout.as_deref().unwrap_or("60s");
        let _whole = crate::quiet::Answer::of(Some(whole));
        let _door = Door::signs(ep);
        let desk = self.desk(ep, tool, beside, held, purse)?;
        match desk.made(does, &given, key) {
            Ok(v) => Ok(v),
            Err(No::Broke(why)) => Err(why),
            Err(No::Said { code, body }) => desk.refused(does, code, body),
        }
    }

    fn desk<'c>(
        &'c self,
        ep: &Endpoint,
        tool: &'c ApiTool,
        beside: Vec<(String, Type)>,
        held: Map<String, Value>,
        purse: Option<&'c crate::x402::Purse>,
    ) -> Result<Desk<'c>, String> {
        let url = ep.url.as_deref().unwrap_or("").trim_end_matches('/');
        let said = ep.a2a.as_ref().and_then(|a| a.version);
        let (to, card) = match said {
            Some(version) => {
                let url = ep.url.clone().unwrap_or_default();
                (Interface::at(url, version), Value::Null)
            }
            None => {
                let card = self.card_of(ep, url)?;
                (client::interface(&card, url)?, card)
            }
        };
        let mut inner = ep.clone();
        inner.a2a = None;
        inner.url = Some(to.url.clone());
        if inner.key.is_some() && inner.header.is_none() {
            inner.header = client::key_header(&card);
        }
        inner.headers.push(crate::ast::Header {
            name: "a2a-version".into(),
            text: Some(to.version.name().into()),
            var: None,
        });
        Ok(Desk {
            host: self,
            ep: inner,
            tool,
            shown: crate::net::hide(url),
            to,
            card,
            beside,
            held,
            purse,
        })
    }

    /// The card of an agent, read once.
    fn card_of(&self, ep: &Endpoint, url: &str) -> Result<Value, String> {
        let known = self.cards.lock().ok().and_then(|c| c.get(url).cloned());
        if let Some(card) = known.filter(client::is_card) {
            return Ok(card);
        }
        let key = self.key_for(ep)?;
        let headers: Vec<(&str, String)> = (key.iter())
            .map(|k| match &ep.header {
                Some(h) => (h.as_str(), k.clone()),
                None => ("authorization", carried(ep, k)),
            })
            .chain((ep.headers.iter()).map(|h| (h.name.as_str(), h.value().unwrap_or_default())))
            .collect();
        let (code, answered) = self.get_json(url, &headers, Duration::from_secs(30))?;
        let Some(card) = client::find(self, url, &headers, &answered) else {
            let shown = crate::net::hide(url);
            return Err(match code {
                401 | 403 => format!("HTTP {code} from GET {shown}: it lets nobody in without the key it knows"),
                _ => format!(
                    "{shown} has no card that says how it speaks Agent2Agent (none at {shown}/{}). For one that has none, the api says the version itself: `a2a: \"1.0\"`",
                    crate::a2a::CARD
                ),
            });
        };
        if let Ok(mut cards) = self.cards.lock() {
            cards.insert(url.to_string(), card.clone());
        }
        Ok(card)
    }

    /// The events of a stream, each as `each` is handed it, to its end.
    pub(crate) fn a2a_events(
        &self,
        url: &str,
        headers: &[(&str, String)],
        body: &Value,
        each: &mut dyn FnMut(&Value),
    ) -> Result<(), No> {
        let mut no = None;
        let came = self.post_events(url, headers, body, |_, v| {
            if !v["error"].is_null() {
                no = Some(No::said(&v["error"]));
                return Err(String::new());
            }
            each(&v["result"]);
            Ok(())
        });
        match (no, came) {
            (Some(no), _) => Err(no),
            (None, Err(why)) => Err(No::Broke(why)),
            (None, Ok(_)) => Ok(()),
        }
    }
}

impl Desk<'_> {
    fn body(&self, does: Does, mut params: Value) -> Value {
        if let Some(t) = &self.to.tenant {
            params["tenant"] = json!(t);
        }
        json!({"jsonrpc": "2.0", "id": 1, "method": does.name(self.to.version), "params": params})
    }

    /// The header that says which extensions a message uses, unless the
    /// program says it itself.
    fn extends(&self, params: &Value) -> Result<Option<crate::ast::Header>, String> {
        let Some((name, text)) = calls::extensions(self.to.version, params) else {
            return Ok(None);
        };
        let is = |n: &str| n.eq_ignore_ascii_case(name);
        let said = (self.ep.headers.iter()).any(|h| is(&h.name))
            || (self.beside.iter()).any(|(n, _)| self.tool.sent(n).is_some_and(|(_, to)| is(to)));
        if said {
            return Ok(None);
        }
        let text = in_a_header(self.tool, "extensions", name, &json!(text))?;
        Ok(Some(crate::ast::Header {
            name: name.into(),
            text: Some(text),
            var: None,
        }))
    }

    /// One request, and what is in its answer.
    fn ask(&self, does: Does, params: Value, key: &str) -> Result<Value, No> {
        let mut ep = self.ep.clone();
        // Whether an agent knows a message it was already sent is its own to
        // say, and most do not.
        if does.says() && ep.tries.is_none() {
            ep.tries = Some(1);
        }
        let slash = if self.to.url.ends_with('/') { "/" } else { "" };
        let mut inputs = self.beside.clone();
        inputs.push((BODY.into(), Type::Json));
        ep.headers.extend(self.extends(&params).map_err(No::Broke)?);
        let asks = ApiTool {
            name: self.tool.name.clone(),
            method: "post".into(),
            path: slash.into(),
            whole: Some(BODY.into()),
            sent_as: (self.tool.sent_as.iter())
                .filter(|(n, ..)| self.beside.iter().any(|(b, _)| b == n))
                .cloned()
                .collect(),
            inputs,
            output: Some(Type::Text),
            has_input: true,
            ..Default::default()
        };
        let mut args = self.held.clone();
        args.insert(BODY.into(), self.body(does, params));
        let purse = self.purse.filter(|_| does.says());
        let text = (self.host)
            .request(&ep, &asks, &Value::Object(args), key, purse)
            .map_err(No::Broke)?;
        let text = text.as_str().unwrap_or("");
        let v: Value = serde_json::from_str(text).map_err(|e| {
            No::Broke(format!(
                "{}: it answered no JSON, and so no Agent2Agent ({e}): {}",
                self.shown,
                cut(&crate::redact::text(text))
            ))
        })?;
        match v["error"].is_null() {
            true => Ok(v["result"].clone()),
            false => Err(No::said(&v["error"])),
        }
    }

    /// The same as it comes: all that was heard, up to where it broke off.
    fn heard(&self, does: Does, params: Value, key: &str, all: &mut Gathered) -> Result<(), No> {
        let ep = &self.ep;
        let _tries = crate::quiet::Tries::of(Some(match does.says() {
            true => ep.tries.unwrap_or(1),
            false => ep.tries.unwrap_or(6),
        }));
        let mut renewed = false;
        loop {
            let token = self.host.key_for(ep).map_err(No::Broke)?;
            let mut headers: Vec<(&str, String)> = vec![("accept", "text/event-stream".into())];
            if let Some(k) = &token {
                headers.push(match &ep.header {
                    Some(h) => (h, k.clone()),
                    None => ("authorization", carried(ep, k)),
                });
            }
            let extends = self.extends(&params).map_err(No::Broke)?;
            let its = ep.headers.iter().chain(&extends);
            headers.extend(its.map(|h| (&*h.name, h.value().unwrap_or_default())));
            for (n, _) in &self.beside {
                let v = &self.held[n];
                if let (Some((_, name)), false) = (self.tool.sent(n), v.is_null()) {
                    let text = in_a_header(self.tool, n, name, v).map_err(No::Broke)?;
                    headers.push((name, text));
                }
            }
            if !key.is_empty() {
                headers.push(("idempotency-key", key.to_string()));
            }
            let body = self.body(does, params.clone());
            let came =
                (self.host).a2a_events(&self.to.url, &headers, &body, &mut |one| all.add(one));
            match came {
                // Not let in, so nothing was done: once more, with a new token.
                Err(No::Broke(why))
                    if !renewed
                        && why.contains("HTTP 401")
                        && token.is_some_and(|k| self.host.signed_out(ep, &k)) =>
                {
                    renewed = true
                }
                came => return came,
            }
        }
    }

    fn made(&self, does: Does, given: &Given, key: &str) -> Result<Value, No> {
        let version = self.to.version;
        let known = &given.known;
        let params = |does| {
            calls::with_its_own(
                does,
                version,
                calls::params(does, version, known, None),
                &given.own,
            )
        };
        let gathers =
            || Gathered::with_events(calls::gives_events(does, self.tool.output.as_ref()));
        match does {
            Does::Send | Does::Stream => {
                let told = match does {
                    Does::Send => self.told(known, false).map_err(No::Broke)?,
                    _ => None,
                };
                let named = match key {
                    "" => crate::inbox::fresh_id("message"),
                    key => key.to_string(),
                };
                let said = match &self.tool.whole {
                    Some(b) => calls::own(version, &named, &given.own, told.as_ref())
                        .map_err(|m| No::Broke(format!("`{}`: `{b}`: {m}", self.tool.name)))?,
                    None => {
                        let parts = self.parts(given).map_err(No::Broke)?;
                        let mut known = known.clone();
                        if let (None, Some(modes)) = (known.get("accepts"), self.wants()) {
                            known.insert("accepts".into(), modes);
                        }
                        calls::message(version, &named, parts, &known, told.as_ref())
                    }
                };
                let mut all = gathers();
                let streams =
                    does == Does::Stream && self.card["capabilities"]["streaming"] != false;
                if streams {
                    match self.heard(does, said.clone(), key, &mut all) {
                        Err(No::Said { code, .. }) if No::unknown(code) && all.id().is_none() => {}
                        Err(no) if all.id().is_none() => return Err(no),
                        // What it says next is asked for.
                        Err(_) => return self.until_done(all, true, true),
                        Ok(()) => return self.until_done(all, true, true),
                    }
                }
                all.add(&self.ask(Does::Send, said, key)?);
                let waits = does == Does::Stream || self.wants_the_value();
                self.until_done(all, waits, true)
            }
            Does::Get => {
                let mut all = Gathered::default();
                all.add(&self.ask(does, params(does), "")?);
                self.until_done(all, false, false)
            }
            Does::Follow => {
                let mut all = gathers();
                if self.card["capabilities"]["streaming"] != false {
                    match self.heard(does, params(does), "", &mut all) {
                        Ok(()) => {}
                        // One that is over has no more to say, and is read as
                        // it stands.
                        Err(No::Said { .. }) => {}
                        Err(No::Broke(why)) if all.id().is_none() => return Err(No::Broke(why)),
                        Err(No::Broke(_)) => {}
                    }
                }
                if !all.rests() {
                    all.again(&self.ask(Does::Get, params(Does::Get), "")?);
                }
                self.until_done(all, true, false)
            }
            Does::Cancel => {
                let mut all = Gathered::default();
                all.add(&self.ask(does, params(does), key)?);
                match self.tool.output {
                    None => Ok(json!({})),
                    Some(_) => self.given(all),
                }
            }
            Does::List => self.list(params(does), known),
            Does::SetCall => {
                let told = self.told(known, true).map_err(No::Broke)?;
                let params = calls::params(does, version, known, told.as_ref());
                let params = calls::with_its_own(does, version, params, &given.own);
                let set = self.ask(does, params, key)?;
                Ok(match self.tool.output {
                    None => json!({}),
                    Some(_) => calls::address(&set),
                })
            }
            Does::GetCall => Ok(calls::address(&self.ask(does, params(does), "")?)),
            Does::ListCalls => {
                let got = self.ask(does, params(does), "")?;
                let all = got["configs"].as_array().or(got.as_array());
                Ok(all.into_iter().flatten().map(calls::address).collect())
            }
            Does::DropCall => self.ask(does, params(does), key).map(|_| json!({})),
            Does::Card => self
                .ask(does, params(does), "")
                .map(|c| crate::a2a::whole(&c)),
        }
    }

    /// Every task that is asked for, page after page.
    fn list(&self, mut params: Value, known: &Map<String, Value>) -> Result<Value, No> {
        let most = known.get("most").and_then(Value::as_u64);
        let mut out = vec![];
        loop {
            let left = most.map_or(PAGE, |m| m.saturating_sub(out.len() as u64));
            if left == 0 {
                break;
            }
            params["pageSize"] = json!(left.min(PAGE));
            let got = self.ask(Does::List, params.clone(), "")?;
            let page = got["tasks"].as_array().cloned().unwrap_or_default();
            let next = got["nextPageToken"].as_str().unwrap_or("").to_string();
            for one in page {
                let one = calls::heard(&one);
                out.push(match self.wants_tasks() {
                    true => self.as_task(&one).map_err(No::Broke)?,
                    false => crate::a2a::whole(&one["task"]),
                });
            }
            // (The same page over and over is no next one.)
            if next.is_empty() || params["pageToken"] == next.as_str() {
                break;
            }
            if most.is_none() && out.len() >= MOST {
                return Err(No::Broke(format!(
                    "{}: it has more than {MOST} tasks: ask for fewer, by an input `most: Int`, `state`, `since` or `context`",
                    self.shown
                )));
            }
            params["pageToken"] = json!(next);
        }
        if let Some(m) = most {
            out.truncate(m as usize);
        }
        Ok(out.into())
    }

    /// The items of a list are tasks as a program reads them.
    fn wants_tasks(&self) -> bool {
        match self.tool.output.as_ref().map(Type::solid) {
            None => true,
            Some(Type::List(of)) => calls::gives_the_task(Some(of)),
            _ => false,
        }
    }

    /// The tool answers what the task hands over, and not how it stands.
    fn wants_the_value(&self) -> bool {
        let ty = self.tool.output.as_ref();
        let events = Does::named(&self.tool.path).is_some_and(|d| calls::gives_events(d, ty));
        ty.is_some() && !events && !calls::gives_the_task(ty) && !calls::gives_it_raw(ty)
    }

    /// In which forms the answer is taken, where the tool's type says.
    fn wants(&self) -> Option<Value> {
        let ty = self
            .tool
            .output
            .as_ref()
            .filter(|_| self.wants_the_value())?;
        match self.host.file.solid(ty) {
            Type::Text => Some(json!(["text/plain"])),
            t if crate::sent::holds_a_file(t, &self.host.file) => None,
            _ => Some(json!(["application/json", "text/plain"])),
        }
    }

    /// What is said: the words, the files, and every other value by its name.
    fn parts(&self, given: &Given) -> Result<Vec<Value>, String> {
        let mut parts = vec![];
        let mut values = Map::new();
        let mut files = vec![];
        for (name, ty, v) in &given.rest {
            let solid = ty.solid();
            let alone = crate::sent::is_file(solid)
                || matches!(solid, Type::List(of) if crate::sent::is_file(of.solid()));
            let named = client::with_files(v, ty, &self.host.file, &mut files)
                .map_err(|m| format!("`{}`: `{name}`: {m}", self.tool.name))?;
            if !alone {
                values.insert(name.clone(), named);
            }
        }
        if let Some(t) = given.known.get("text") {
            parts.push(json!({ "text": crate::expr::text(t) }));
        }
        let data = given.known.get("data").cloned();
        let named = (!values.is_empty()).then_some(Value::Object(values));
        for v in data.into_iter().chain(named) {
            parts.push(match client::takes_data(&self.card) {
                true => json!({ "data": v }),
                false => json!({ "text": v.to_string() }),
            });
        }
        parts.extend(files);
        if parts.is_empty() {
            return Err(format!(
                "`{}`: there is nothing in the message: every input of it is none",
                self.tool.name
            ));
        }
        Ok(parts)
    }

    /// Where the agent is to call as the task goes on: the address the call
    /// is given, or this program's own.
    fn told(&self, known: &Map<String, Value>, asked: bool) -> Result<Option<CallBack>, String> {
        let text = |n: &str| known.get(n).and_then(Value::as_str).map(str::to_string);
        let its = self.ep_says();
        let back = match (text("url").filter(|_| asked), its) {
            (Some(url), _) => CallBack {
                id: text("id"),
                url,
                token: text("token"),
            },
            (None, None) if asked => {
                return Err(format!(
                    "`{}`: nothing says where to call: an input `url`, or `call_back` in the api",
                    self.tool.name
                ))
            }
            (None, None) => return Ok(None),
            (None, Some(path)) => {
                let (url, token) = self.host.reached_at(&path)?;
                CallBack {
                    id: text("id"),
                    url,
                    token: Some(token),
                }
            }
        };
        if self.card["capabilities"]["pushNotifications"] == false {
            return Err(format!(
                "HTTP 501 from rpc {}: its card says that it calls nobody back (`pushNotifications`): its task is read with \"GetTask\", or followed with \"SubscribeToTask\"",
                self.shown
            ));
        }
        Ok(Some(back))
    }

    fn ep_says(&self) -> Option<String> {
        let set = &self.host.file.tools;
        let ep = set.iter().find(|e| e.name == self.ep.name)?;
        ep.a2a.as_ref()?.call_back.clone()
    }

    fn as_task(&self, one: &Value) -> Result<Value, String> {
        let root = self.host.file.root.as_deref();
        calls::as_task(one, |p| client::kept(p, root)).map_err(|m| format!("{}: {m}", self.shown))
    }

    /// What was heard, as the tool answers it.
    fn given(&self, all: Gathered) -> Result<Value, No> {
        if let Some(events) = all.events() {
            return self.every(events).map_err(No::Broke);
        }
        let nothing = || No::Broke(format!("{}: it said nothing of a task", self.shown));
        let whole = all.whole().ok_or_else(nothing)?;
        let ty = self.tool.output.as_ref();
        if calls::gives_it_raw(ty) {
            let does = Does::named(&self.tool.path);
            let one = match does {
                Some(d) if d.says() => &whole,
                _ => &whole["task"],
            };
            return Ok(crate::a2a::whole(one));
        }
        let Some(ty) = ty.filter(|_| self.wants_the_value()) else {
            return self.as_task(&whole).map_err(No::Broke);
        };
        let task = &whole["task"];
        let state = task["status"]["state"].as_str().unwrap_or("");
        if task.is_object() && state != "TASK_STATE_COMPLETED" {
            let id = crate::expr::text(&task["id"]);
            let said = client::text_of(&task["status"]["message"]["parts"]);
            let because = match said.trim() {
                "" => String::new(),
                said => format!(": \"{said}\""),
            };
            let how = match calls::word_of(state) {
                "failed" => "failed",
                "canceled" => "was stopped there",
                "rejected" => "was refused there",
                "input-required" => "asks its caller something, and hands nothing over until it is told (a tool `-> RemoteTask` reads what it asks)",
                "auth-required" => "asks its caller to sign in",
                _ => "is not done yet, and hands nothing over until it is",
            };
            return Err(No::Broke(format!(
                "the task {id} at {} {how}{because}",
                self.shown
            )));
        }
        let parts = match whole["message"]["parts"].as_array() {
            Some(parts) => parts.clone(),
            None => client::handed(task),
        };
        let file = &self.host.file;
        let schema = crate::expr::schema(ty.solid(), file);
        client::files_of(&parts, ty, file)
            .and_then(|v| v.map_or_else(|| client::result_of(&parts, &schema), Ok))
            .map_err(|m| No::Broke(format!("{}: {m}", self.shown)))
    }

    /// Each event of a stream by itself: as the protocol has it, or as a
    /// webhook that is called back reads it.
    fn every(&self, events: &[Value]) -> Result<Value, String> {
        if events.len() > calls::EVENTS {
            return Err(format!(
                "{}: it said more than {} things of one task: read it with `-> RemoteTask`, which is how it stood at the end",
                self.shown,
                calls::EVENTS
            ));
        }
        let raw = match self.tool.output.as_ref().map(Type::solid) {
            Some(Type::List(of)) => !calls::gives_the_task(Some(of)),
            _ => true,
        };
        (events.iter())
            .map(|one| match raw {
                true => Ok(crate::a2a::whole(one)),
                false => self.as_task(one),
            })
            .collect()
    }

    /// Looks at a task again and again until it is over or asks something,
    /// where that is what is waited for.
    fn until_done(&self, mut all: Gathered, waits: bool, ours: bool) -> Result<Value, No> {
        let mut pause = Duration::from_millis(250);
        while waits && !all.rests() {
            let Some(id) = all.id().map(str::to_string) else {
                break;
            };
            let until = std::time::Instant::now() + pause;
            let over = loop {
                if let Some(why) = watched().as_ref().and_then(crate::quiet::Watch::ended) {
                    break Some(why);
                }
                let left = until.saturating_duration_since(std::time::Instant::now());
                if left.is_zero() {
                    break None;
                }
                std::thread::sleep(left.min(Duration::from_millis(100)));
            };
            if let Some(why) = over {
                // How it stands is an answer; what it would have handed over
                // is not there, and nobody waits for it any more.
                if !self.wants_the_value() && why != LOST {
                    break;
                }
                if ours {
                    self.let_go(&id);
                }
                return Err(No::Broke(match why == LOST {
                    true => why,
                    false => of_whom(&self.shown, why),
                }));
            }
            pause = (pause * 2).min(Duration::from_secs(5));
            let known = json!({ "task": id });
            let known = known.as_object().cloned().unwrap_or_default();
            let params = calls::params(Does::Get, self.to.version, &known, None);
            all.add(&self.ask(Does::Get, params, "")?);
        }
        if ours && self.wants_the_value() && calls::asks(all.state()) {
            if let Some(id) = all.id() {
                self.let_go(id);
            }
        }
        self.given(all)
    }

    fn let_go(&self, id: &str) {
        let _limit = crate::quiet::Answer::of(Some("10s"));
        let params = json!({ "id": id });
        let _ = self.ask(Does::Cancel, params, "");
    }

    /// An error of the protocol, as that of any service.
    fn refused(&self, does: Does, code: i64, body: Value) -> Result<Value, String> {
        let tool = self.tool;
        let http = calls::http(code);
        let none = matches!(tool.output, Some(Type::Optional(_)));
        if none && http == 404 {
            return Ok(Value::Null);
        }
        let text = body.to_string();
        if crate::failure::done(Some(http), &text, &tool.fails) {
            let mut body = body;
            crate::redact::value(&mut body);
            return Ok(if none { Value::Null } else { body });
        }
        Err(crate::redact::text(&format!(
            "HTTP {http} from rpc {} {}: {}",
            does.name(self.to.version),
            self.shown,
            cut(&text)
        )))
    }
}

impl LiveHost {
    /// Where a webhook of this program is reached from outside, and the key
    /// that is to be said there.
    fn reached_at(&self, path: &str) -> Result<(String, String), String> {
        let served = calls::served_at(self.file.root.as_deref());
        let mut base = served.or_else(crate::serve::public_url).ok_or(
            "`call_back`: nothing says where this program is reached from outside: it is served (`leash serve`), with `LEASH_PUBLIC_URL=https://...`",
        )?;
        let hook = crate::webhook::find(&self.file, path)
            .ok_or_else(|| format!("`call_back`: there is no webhook at \"{path}\""))?;
        let ours = self.tenant == crate::tenant::DEFAULT;
        let key = match ours {
            true => std::env::var(&hook.key).ok(),
            false => crate::tenant::key(self.tenant_folder.as_deref(), &self.tenant, &hook.key),
        };
        let key = key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
        let key = key.ok_or_else(|| {
            format!(
                "`call_back`: {} is not set: it is what the agent shows at \"{path}\"",
                hook.key
            )
        })?;
        if !ours {
            base.push_str(&format!("/tenants/{}", encoded(&self.tenant)));
        }
        Ok((format!("{base}{path}"), key))
    }
}
