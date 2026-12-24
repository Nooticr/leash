//! What a model's provider plays itself, inside the model's turn: the web
//! search of Anthropic's models, `web_search { protocol: anthropic }`. The
//! engine offers it and makes no call: the provider searches while the model
//! answers, and the turn comes back with what was asked and what was found.
//! It is on record like any call (`by: model`), counted in what the turn
//! cost, and read as text from outside, which it is.
//!
//! What must hold before a call goes out cannot hold here, where the engine
//! hears of a search once it is made: an approval, a gate, a rule or a limit
//! on `web_search` is refused by the compiler (`check`).

use crate::ast::{tool_matches, AgentDecl, Counting, DataTo, File, Hook, Policy, Step};
use crate::host::{Msg, ToolSpec};
use crate::house::Screen;
use serde_json::{json, Value};

/// The tool, by its full name.
pub const SEARCH: &str = "leash.web_search";
/// The provider whose models search by themselves, and the protocol's name.
pub const PROVIDER: &str = "anthropic";
/// The plain form of the provider's tool: every model that has one takes it,
/// on the provider's own address and on the clouds that serve it, and it
/// runs no code.
const KIND: &str = "web_search_20250305";
/// How many searches one turn may make, where the program does not say.
const MOST: i64 = 5;
/// How many times one turn may pause before it is given up.
pub const PAUSES: usize = 10;
/// What a thousand searches cost, in millionths of a dollar.
const THOUSAND: i64 = 10_000_000;

/// The block that hands the search to the provider, when the program has it.
pub fn block(f: &File) -> Option<&Screen> {
    f.screens
        .iter()
        .find(|s| s.which == "web_search" && s.protocol.as_deref() == Some(PROVIDER))
}

/// Whether this tool is played by the provider of this agent's model.
pub fn plays(f: &File, agent: &AgentDecl, full: &str) -> bool {
    full == SEARCH && agent.provider == PROVIDER && block(f).is_some()
}

/// Why this agent cannot be offered the tool: its model is another's.
pub fn refuses(f: &File, agent: &AgentDecl, full: &str) -> Option<String> {
    (full == SEARCH && agent.provider != PROVIDER && block(f).is_some()).then(|| {
        format!(
            "`web_search {{ protocol: {PROVIDER} }}` is made by Anthropic's own models as they answer, and agent `{}` is on `{}`: name a search service in the block (`url:` with `protocol: {}`), or give the task an `{PROVIDER}` agent",
            agent.name,
            agent.provider,
            crate::web::PROTOCOLS.join(" | "),
        )
    })
}

/// The tool as the provider takes it, in the place of a description.
pub fn spec(f: &File) -> ToolSpec {
    let s = block(f);
    let mut tool = json!({
        "type": KIND,
        "name": "web_search",
        "max_uses": s.and_then(|s| s.most).unwrap_or(MOST),
    });
    for (key, sites) in [
        ("allowed_domains", s.map(|s| &s.allow)),
        ("blocked_domains", s.map(|s| &s.deny)),
    ] {
        if let Some(sites) = sites.filter(|l| !l.is_empty()) {
            tool[key] = json!(sites);
        }
    }
    ToolSpec {
        name: "web_search".into(),
        description: String::new(),
        schema: tool,
    }
}

/// Whether a tool offered is one the provider plays.
pub fn is(t: &ToolSpec) -> bool {
    t.schema["type"] == KIND
}

/// A search the provider made: what was looked for, and what was found, or
/// why it found nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct Search {
    pub query: String,
    pub said: Result<String, String>,
}

fn blocks(raw: &Value) -> impl Iterator<Item = &Value> {
    raw.as_array().into_iter().flatten()
}

fn found(b: &Value) -> bool {
    b["type"] == "web_search_tool_result"
}

/// The searches whose results came with this turn. One asked for on a turn
/// that called other tools as well is answered on the next: `before` is the
/// conversation it was asked in.
pub fn searches(raw: &Value, before: &[Msg]) -> Vec<Search> {
    let asked = |id: &Value| {
        let earlier = before.iter().rev().filter_map(|m| match m {
            Msg::Assistant { raw, .. } => Some(raw),
            _ => None,
        });
        std::iter::once(raw)
            .chain(earlier)
            .flat_map(blocks)
            .find(|b| b["type"] == "server_tool_use" && b["id"] == *id)
            .and_then(|b| b["input"]["query"].as_str())
            .unwrap_or("")
            .to_string()
    };
    blocks(raw)
        .filter(|b| found(b))
        .map(|b| {
            let query = asked(&b["tool_use_id"]);
            Search {
                said: results(&b["content"], raw, &query),
                query,
            }
        })
        .collect()
}

/// The results one after the other, as `web_search` answers them: title,
/// address, and what the model quoted of the page.
fn results(content: &Value, raw: &Value, query: &str) -> Result<String, String> {
    let Some(items) = content.as_array() else {
        let why = match content["error_code"].as_str().unwrap_or("") {
            "max_uses_exceeded" => "the turn had made all the searches it may (`most`)",
            "too_many_requests" => "the provider had too many searches to make",
            "query_too_long" => "the search was too long",
            "invalid_tool_input" => "the search was not one",
            "request_too_large" => "the request was too large",
            _ => "the provider's search did not answer",
        };
        return Err(why.into());
    };
    let quoted = |url: &str| -> Vec<&str> {
        let mut out: Vec<&str> = vec![];
        let all = blocks(raw).flat_map(|b| blocks(&b["citations"]));
        for said in all
            .filter(|c| c["url"] == url)
            .filter_map(|c| c["cited_text"].as_str())
        {
            if !out.contains(&said) {
                out.push(said);
            }
        }
        out
    };
    let mut out: Vec<String> = vec![];
    for r in items {
        let url = r["url"].as_str().unwrap_or("").trim();
        if url.is_empty() {
            continue;
        }
        let title = r["title"]
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .unwrap_or(url);
        let mut one = format!("{}. {title}\n   {url}", out.len() + 1);
        if let Some(age) = r["page_age"].as_str().filter(|a| !a.trim().is_empty()) {
            one.push_str(&format!("\n   {}", age.trim()));
        }
        for said in quoted(url) {
            let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
            one.push_str(&format!("\n   {said}"));
        }
        out.push(one);
    }
    if out.is_empty() {
        return Ok(format!("no results for \"{query}\""));
    }
    Ok(out.join("\n\n"))
}

/// What the searches of a turn cost, in millionths of its currency.
pub fn cost(agent: &AgentDecl, raw: &Value) -> i64 {
    let made = blocks(raw)
        .filter(|b| found(b) && b["content"].is_array())
        .count() as i64;
    made * agent.search_price.unwrap_or(THOUSAND) / 1000
}

/// What the results a turn holds take of the model's room, in characters:
/// they go back to it on every turn after, closed as they came.
pub fn weight(raw: &Value) -> usize {
    blocks(raw)
        .filter(|b| found(b))
        .flat_map(|b| blocks(&b["content"]))
        .map(|r| {
            let of = |k: &str| r[k].as_str().map_or(0, str::len);
            of("title") + of("url") + of("encrypted_content") * 3 / 4
        })
        .sum()
}

/// A search asked for on a turn that called a tool of the program's too is
/// made once those are answered, and the answer may then hold nothing else:
/// what the engine says after it is put into the last of the answers.
pub fn answers_alone(messages: &mut Vec<Value>) {
    let mut i = 0;
    while i + 2 < messages.len() {
        let waits = {
            let content = &messages[i]["content"];
            let done = |id: &Value| blocks(content).any(|b| found(b) && b["tool_use_id"] == *id);
            messages[i]["role"] == "assistant"
                && blocks(content).any(|b| b["type"] == "server_tool_use" && !done(&b["id"]))
        };
        let answered = blocks(&messages[i + 1]["content"]).any(|b| b["type"] == "tool_result");
        if waits && answered && messages[i + 2]["role"] == "user" {
            let after = messages.remove(i + 2);
            let (said, kept) = match &after["content"] {
                Value::String(s) => (s.clone(), None),
                parts => (
                    blocks(parts)
                        .filter_map(|b| b["text"].as_str())
                        .collect::<Vec<_>>()
                        .join("\n\n"),
                    blocks(parts).find_map(|b| b.get("cache_control").cloned()),
                ),
            };
            let last = messages[i + 1]["content"]
                .as_array_mut()
                .and_then(|b| b.last_mut());
            if let Some(last) = last {
                let text = json!({"type": "text", "text": said});
                match &mut last["content"] {
                    Value::Array(parts) => parts.push(text),
                    had => {
                        let first = had.as_str().unwrap_or("").to_string();
                        *had = json!([{"type": "text", "text": first}, text]);
                    }
                }
                if let Some(k) = kept {
                    last["cache_control"] = k;
                }
            }
        }
        i += 1;
    }
}

/// What the compiler refuses of a search the engine does not make: whatever
/// would have to be decided before one goes out, and a step that is no
/// agent's.
pub fn check(f: &File) -> Vec<(usize, String)> {
    let Some(s) = block(f) else { return vec![] };
    let mut out = vec![];
    if !f.agents.iter().any(|a| a.provider == PROVIDER) {
        out.push((
            s.line,
            format!("`web_search {{ protocol: {PROVIDER} }}` is the search Anthropic's own models make as they answer: the program has no `{PROVIDER}` agent. Name a search service (`url:` with `protocol: {}`)", crate::web::PROTOCOLS.join(" | ")),
        ));
    }
    for a in f.agents.iter().filter(|a| a.provider == PROVIDER) {
        let other = a.price.as_ref().map(|p| &p.2).filter(|c| *c != "USD");
        if let (Some(c), None) = (other, a.search_price) {
            out.push((
                a.line,
                format!("agent `{}` is priced in {c}, and may search the web: say what a thousand searches cost in it (`price {{ … searches: \"9.20\" }}`), so that what they cost is counted", a.name),
            ));
        }
    }
    let before = |what: &str| {
        format!("{what} cannot hold `web_search`: with `protocol: {PROVIDER}` the model's provider searches inside the model's answer, and the engine hears of a search once it is made. `most: 3` in the `web_search` block limits the searches of a turn, `max_turns` the turns, `limit money` what they cost; or name a search service there (`url:`), which the engine asks")
    };
    let is = |p: &str| tool_matches(p, SEARCH);
    let own = f.agent_policies.iter().flat_map(|a| &a.lines);
    for p in f.policy.iter().chain(own) {
        let (line, what) = match p {
            Policy::Approve(p, _, _, line) if is(p) => (*line, format!("`approve tool_call {p}`")),
            Policy::LimitCalls(p, _, line) if is(p) => (*line, format!("`limit tool_call {p}`")),
            Policy::LimitTotal(t, _, _, line, _) if is(t) => {
                (*line, format!("`limit total` of {t}"))
            }
            Policy::Counted(c) => match &c.what {
                Counting::Calls(p) if is(p) => (c.line, format!("`limit tool_call {p}`")),
                Counting::Total(t, ..) if is(t) => (c.line, format!("`limit total` of {t}")),
                _ => continue,
            },
            _ => continue,
        };
        out.push((line, before(&what)));
    }
    for r in &f.autonomy_rules {
        if r.covers(f, SEARCH) {
            out.push((r.line, before(&format!("`rule {}`", r.name))));
        }
    }
    for d in &f.data_lines {
        if matches!(&d.to, DataTo::Tool(p) if is(p)) {
            out.push((d.line, before("a line of the data policy")));
        }
    }
    let gates = f
        .policy_gates
        .iter()
        .zip(f.policy_gate_lines.iter().copied());
    let own = f.agent_policies.iter().flat_map(|a| &a.gates);
    for (h, line) in gates.chain(own.map(|(h, l)| (h, *l))) {
        if matches!(h, Hook::Gate(p, ..) if is(p)) {
            out.push((line, before("a `gate`")));
        }
    }
    fn walk(f: &File, steps: &[Step], out: &mut Vec<(usize, String)>) {
        for s in steps {
            match s {
                Step::Call(c) if f.full_tool(&c.tool).as_deref() == Some(SEARCH) => out.push((
                    c.line,
                    format!("`call {}`: with `protocol: {PROVIDER}` it is a model that searches, as it answers: offer it to a task (`tools: [{}]`), or name a search service in the `web_search` block (`url:`), which a step can ask", c.tool, c.tool),
                )),
                Step::Workflow(w) => walk(f, &w.body.steps, out),
                _ => {}
            }
            for b in s.blocks() {
                walk(f, b, out);
            }
        }
    }
    for w in &f.workflows {
        walk(f, &w.body.steps, &mut out);
        for h in &w.body.hooks {
            if matches!(h, Hook::Gate(p, ..) if is(p)) {
                out.push((w.line, before(&format!("a `gate` of `{}`", w.name))));
            }
        }
    }
    let named = |all: &[String]| {
        all.iter()
            .any(|n| f.full_tool(n).as_deref() == Some(SEARCH))
    };
    for t in crate::memory::tasks(f) {
        let what = if named(&t.answer_from) {
            Some("`answer:`")
        } else if t
            .fixed
            .iter()
            .any(|x| f.full_tool(&x.tool).as_deref() == Some(SEARCH))
        {
            Some("an input given by the program")
        } else {
            None
        };
        if let Some(what) = what {
            out.push((
                t.line,
                format!("task `{}`: {what} takes a tool the engine calls, and with `protocol: {PROVIDER}` the model's provider makes the search. Name a search service in the `web_search` block (`url:`)", t.name),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_after_the_answers_goes_into_the_last_of_them() {
        let mut m = vec![
            json!({"role": "user", "content": "go"}),
            json!({"role": "assistant", "content": [
                {"type": "server_tool_use", "id": "s1", "name": "web_search", "input": {"query": "q"}},
                {"type": "tool_use", "id": "t1", "name": "look", "input": {}},
            ]}),
            json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1", "content": "seen"}]}),
            json!({"role": "user", "content": [{"type": "text", "text": "last turn", "cache_control": {"type": "ephemeral"}}]}),
        ];
        answers_alone(&mut m);
        assert_eq!(m.len(), 3);
        assert_eq!(
            m[2]["content"],
            json!([{"type": "tool_result", "tool_use_id": "t1", "cache_control": {"type": "ephemeral"}, "content": [
                {"type": "text", "text": "seen"}, {"type": "text", "text": "last turn"}]}])
        );
        // One that has its results is left as it is.
        let mut m = vec![
            json!({"role": "assistant", "content": [
                {"type": "server_tool_use", "id": "s1", "name": "web_search", "input": {"query": "q"}},
                {"type": "web_search_tool_result", "tool_use_id": "s1", "content": []},
                {"type": "tool_use", "id": "t1", "name": "look", "input": {}},
            ]}),
            json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1", "content": "seen"}]}),
            json!({"role": "user", "content": "last turn"}),
        ];
        let was = m.clone();
        answers_alone(&mut m);
        assert_eq!(m, was);
    }

    #[test]
    fn what_was_found_is_read_with_what_was_quoted_of_it() {
        let raw = json!([
            {"type": "server_tool_use", "id": "s1", "name": "web_search", "input": {"query": "tower"}},
            {"type": "web_search_tool_result", "tool_use_id": "s1", "content": [
                {"type": "web_search_result", "url": "https://a.example/t", "title": "Tower", "page_age": "May 2, 2026", "encrypted_content": "abcd"},
                {"type": "web_search_result", "url": "https://b.example/", "title": "", "page_age": null, "encrypted_content": "abcdefgh"}]},
            {"type": "text", "text": "It is 330 m tall.", "citations": [
                {"type": "web_search_result_location", "url": "https://a.example/t", "title": "Tower", "cited_text": "330 metres\n tall"}]},
        ]);
        let all = searches(&raw, &[]);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].query, "tower");
        assert_eq!(
            all[0].said.as_deref(),
            Ok("1. Tower\n   https://a.example/t\n   May 2, 2026\n   330 metres tall\n\n2. https://b.example/\n   https://b.example/")
        );
        assert_eq!(cost(&AgentDecl::default(), &raw), 10_000);
        assert!(weight(&raw) > 9);
        // Asked for on one turn, answered on the next.
        let before = [Msg::Assistant {
            raw: json!([{"type": "server_tool_use", "id": "s9", "name": "web_search", "input": {"query": "later"}}]),
            text: String::new(),
            calls: vec![],
        }];
        let next = json!([{"type": "web_search_tool_result", "tool_use_id": "s9", "content": {"type": "web_search_tool_result_error", "error_code": "max_uses_exceeded"}}]);
        let all = searches(&next, &before);
        assert_eq!(all[0].query, "later");
        assert!(all[0].said.as_ref().unwrap_err().contains("`most`"));
        assert_eq!(cost(&AgentDecl::default(), &next), 0);
    }
}
