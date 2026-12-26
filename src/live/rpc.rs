//! A tool of an `api` that is one call of a gRPC service: `rpc
//! "shop.v1.Orders/GetOrder"`, by the service's `.proto`.

use super::*;
use crate::grpc::{Broke, Call};
use crate::proto;

impl LiveHost {
    /// Makes the call. What the tool takes are the fields of its message, or
    /// that whole (`body order`), or a list of them where the call is given
    /// several. The key that names the call travels as `idempotency-key`
    /// among what is said beside, as any other tool's.
    pub(super) fn by_grpc(
        &self,
        ep: &Endpoint,
        tool: &ApiTool,
        args: &Value,
        key: &str,
    ) -> Result<Value, String> {
        let base = ep.url.as_deref().unwrap_or("").trim_end_matches('/');
        let read = ep.proto.as_ref().and_then(|p| p.read.as_ref());
        let m = read
            .and_then(|r| r.method(&tool.path))
            .ok_or_else(|| format!("`{}`: its `.proto` has no such call", tool.name))?;
        if !base
            .split_once("://")
            .is_some_and(|(_, r)| !r.contains(['/', '?', '#']))
        {
            return Err(format!(
                "{}: the address of a gRPC service is its host and port alone (`https://shop.example.com:443`): which call is made is the tool's to say",
                crate::net::hide(base)
            ));
        }
        let several = proto::streams(&m);
        let mut left = args.as_object().cloned().unwrap_or_default();
        let mut said = vec![];
        // A file goes itself, where a field is bytes.
        for (name, ty) in &tool.inputs {
            if let Some(Value::String(path)) = left.get(name) {
                if crate::sent::is_file(ty.solid()) {
                    use base64::Engine;
                    let one = crate::form::file(path, ty.solid(), &self.file)?;
                    let text = base64::engine::general_purpose::STANDARD.encode(&one.bytes);
                    left.insert(name.clone(), text.into());
                }
            }
        }
        for (name, place, called) in &tool.sent_as {
            let Some(v) = left.remove(name) else { continue };
            match place {
                Place::Header if v.is_null() => {}
                Place::Header => said.push((called.to_ascii_lowercase(), crate::expr::text(&v))),
                _ => {
                    left.insert(called.clone(), v);
                }
            }
        }
        let whole = tool
            .whole
            .as_ref()
            .map(|b| left.remove(b).unwrap_or_default());
        let one = |v: &Value| {
            proto::encoded(&m.input(), v).map_err(|why| format!("`{}`: {why}", tool.name))
        };
        let messages = match whole {
            Some(Value::Array(all)) if several.sent => {
                all.iter().map(one).collect::<Result<Vec<_>, _>>()?
            }
            Some(v) => vec![one(&v)?],
            None => vec![one(&Value::Object(left))?],
        };
        for h in &ep.headers {
            let text = h.text.clone().unwrap_or_default();
            said.push((h.name.to_ascii_lowercase(), text));
        }
        if !key.is_empty() {
            said.push(("idempotency-key".into(), key.to_string()));
        }
        let mut key_set = self.key_for(ep)?;
        let mut renewed = false;
        let named: Vec<_> = (ep.headers.iter())
            .map(|h| (h.name.as_str(), String::new()))
            .collect();
        let keyed = key_set.is_some() || self.opened;
        crate::net::guard(base, keyed || crate::net::carries_a_key(&named))?;
        let shown = format!("{}/{}", crate::net::hide(base), tool.path);
        // As any other tool is asked again: while the service is busy, and
        // half as often once a connection broke.
        let most = ep.tries.unwrap_or(6);
        let mut tries = 0;
        loop {
            tries += 1;
            let mut beside = said.clone();
            if let Some(k) = &key_set {
                beside.push(match &ep.header {
                    Some(h) => (h.to_ascii_lowercase(), k.clone()),
                    None => ("authorization".into(), carried(ep, k)),
                });
            }
            let came = crate::grpc::call(Call {
                url: base,
                path: &tool.path,
                said: beside,
                messages: messages.clone(),
                limit: call_limit(ep),
                watch: watched(),
                certs: &self.certs,
            });
            let (why, again) = match came {
                Ok(all) => {
                    let mut all = all
                        .iter()
                        .map(|b| proto::decoded(&m.output(), b))
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|why| format!("{shown}: {why}"))?;
                    if several.got {
                        return Ok(all.into());
                    }
                    return match (all.pop(), all.is_empty()) {
                        (Some(v), true) => Ok(v),
                        (None, _) => Err(format!(
                            "{shown}: it said that all is well, and gave no answer"
                        )),
                        _ => Err(format!(
                            "{shown}: it gave several answers, and the call has one"
                        )),
                    };
                }
                Err(Broke::Left(why)) => return Err(of_whom(&shown, why)),
                Err(Broke::Odd(why)) => {
                    return Err(crate::redact::text(&format!("{shown}: {why}")))
                }
                Err(Broke::Said(s)) => {
                    // "There is no such thing" is the answer of a tool that
                    // may give nothing.
                    if s.code == crate::grpc::NOT_FOUND
                        && !several.got
                        && matches!(tool.output, Some(Type::Optional(_)))
                    {
                        return Ok(Value::Null);
                    }
                    let http = s.http();
                    let body = s.body();
                    if crate::failure::done(Some(http), &body.to_string(), &tool.fails) {
                        return Ok(match tool.output {
                            Some(Type::Optional(_)) => Value::Null,
                            _ => {
                                let mut body = body;
                                crate::redact::value(&mut body);
                                body
                            }
                        });
                    }
                    if s.code == crate::grpc::UNAUTHENTICATED
                        && !renewed
                        && key_set.as_ref().is_some_and(|k| self.signed_out(ep, k))
                    {
                        renewed = true;
                        key_set = self.key_for(ep)?;
                        tries -= 1;
                        continue;
                    }
                    // Those two say that it was not begun; the others may be
                    // the service's own last word.
                    let busy = matches!(s.code, crate::grpc::UNAVAILABLE | crate::grpc::EXHAUSTED);
                    let wait = s
                        .after
                        .map(|d| d.as_secs() + u64::from(d.subsec_nanos() > 0));
                    let long = self.hold_waits && wait.is_some_and(|w| w > OWN_WAIT_SECS);
                    let after = wait
                        .map(|w| format!(" (retry after {w}s)"))
                        .unwrap_or_default();
                    let why = format!(
                        "HTTP {http} from rpc {shown}: {}{after}",
                        cut(&body.to_string())
                    );
                    let next =
                        (busy && !long && tries < most).then(|| (s.name().to_string(), wait));
                    (why, next)
                }
                Err(Broke::Unreached(why) | Broke::Lost(why)) => {
                    let here = crate::net::is_local(base)
                        && why.to_lowercase().contains("connection refused");
                    let why = could_not(&crate::net::hide(base), &why);
                    let next = (tries < most.min(3) && !here).then(|| (why.clone(), None));
                    (why, next)
                }
            };
            let Some((what, wait)) = again else {
                return Err(crate::redact::text(&why));
            };
            self.goes_again(tries, &what);
            self.nap(wait.unwrap_or(tries * 2).min(OWN_WAIT_SECS));
            if let Some(why) = watched().as_ref().and_then(crate::quiet::Watch::ended) {
                return Err(of_whom(&shown, why));
            }
        }
    }
}
