//! What a turn takes of its model's room, and what a conversation lets go of
//! when it has outgrown it (SPEC §2, *When a conversation outgrows its
//! model*).
//!
//! An agent that works with tools reads every answer again on each turn.
//! The oldest answers it has already read are the first to go: a short note
//! stands in their place, which says what was there and whether to call the
//! tool again. An answer it has not read yet is cut only when it cannot fit
//! by itself. What went is on the journal (`context.trimmed`), so a run
//! played again lets go of the same.

use crate::hardening::Spotlight;
use crate::host::{Msg, ToolSpec};
use serde_json::{json, Value};

/// An answer shorter than this stays: a note would take as much.
const LEAST: usize = 600;
/// An answer that has not been read is not cut to less than this.
const LEAST_READ: usize = 1000;
/// What a note takes, at most.
const NOTE: usize = 260;

/// How many tokens a model counts for so many characters: one for four
/// until it has counted a turn, and never fewer.
#[derive(Debug, Clone, Copy)]
pub struct Rate {
    tokens: u64,
    chars: u64,
}

impl Default for Rate {
    fn default() -> Rate {
        Rate {
            tokens: 1,
            chars: 4,
        }
    }
}

impl Rate {
    pub fn measured(tokens: u64, chars: usize) -> Rate {
        let chars = chars as u64;
        if chars > 0 && tokens.saturating_mul(4) > chars {
            Rate { tokens, chars }
        } else {
            Rate::default()
        }
    }

    /// The characters that so many tokens hold.
    fn chars(self, tokens: i64) -> usize {
        (tokens.max(0) as u128 * self.chars as u128 / self.tokens.max(1) as u128) as usize
    }
}

/// The characters a turn reads: the system text, what was said so far (the
/// first message holds the goal, the inputs and the checks) and the tools.
pub fn chars(system: &str, messages: &[Msg], tools: &[ToolSpec], spot: &Spotlight) -> usize {
    let said: usize = messages
        .iter()
        .map(|m| match m {
            Msg::User(s) => spot.size(s),
            Msg::Earlier { text, calls, .. } => {
                let of = |c: &crate::host::EarlierCall| {
                    c.args.to_string().chars().count() + spot.size(&c.answer)
                };
                spot.size(text) + calls.iter().map(of).sum::<usize>()
            }
            Msg::Assistant { text, calls, raw } => {
                text.chars().count()
                    + crate::by_provider::weight(raw)
                    + calls
                        .iter()
                        .map(|c| c.args.to_string().chars().count())
                        .sum::<usize>()
            }
            Msg::ToolResults(rs) => rs.iter().map(|r| spot.size(&r.content)).sum(),
        })
        .sum();
    let tools: usize = tools
        .iter()
        .map(|t| {
            t.name.chars().count()
                + t.description.chars().count()
                + t.schema.to_string().chars().count()
        })
        .sum();
    system.chars().count() + said + tools
}

/// The most a turn may read, in characters, for a model that holds `room`
/// tokens and writes up to `writes`. An eighth is kept for the reply when
/// the agent does not say how long it may be.
pub fn most(room: i64, writes: Option<i64>, rate: Rate) -> usize {
    rate.chars(room - writes.unwrap_or(0).max(room / 8))
}

/// Something of an answer that goes: where it is, the tool, what it took,
/// what is left of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Gone {
    pub at: (usize, usize),
    pub tool: String,
    pub chars: usize,
    pub kept: usize,
}

/// What a turn that reads `total` characters lets go of to read no more than
/// `most`. In one large step, down to two thirds: what was sent before
/// changes, and a provider keeps nothing of a conversation that did. Empty
/// when it fits, or when nothing can go.
///
/// `last` says of a tool that its answers go after all others'; `cuts`, that
/// what has not been read may be cut.
pub fn trim(
    messages: &[Msg],
    spot: &Spotlight,
    total: usize,
    most: usize,
    last: &dyn Fn(&str) -> bool,
    cuts: bool,
) -> Vec<Gone> {
    if total <= most {
        return vec![];
    }
    let want = most / 3 * 2;
    let mut left = total;
    let mut out = vec![];
    let unread = messages.len().saturating_sub(1);
    let mut read: Vec<(bool, Gone)> = vec![];
    for (m, msg) in messages.iter().enumerate().take(unread) {
        let Msg::ToolResults(rs) = msg else { continue };
        for (r, res) in rs.iter().enumerate() {
            let chars = spot.size(&res.content);
            if chars >= LEAST && res.name != "submit" {
                let gone = Gone {
                    at: (m, r),
                    tool: res.name.clone(),
                    chars,
                    kept: 0,
                };
                read.push((last(&res.name), gone));
            }
        }
    }
    read.sort_by_key(|(late, _)| *late);
    for (_, gone) in read {
        if left <= want {
            break;
        }
        left -= gone.chars - NOTE;
        out.push(gone);
    }
    if left <= most || !cuts {
        return out;
    }
    // What came last is too much by itself: the longest of it is cut, all to
    // the same length.
    let Some(Msg::ToolResults(rs)) = messages.last() else {
        return out;
    };
    let sizes: Vec<usize> = rs.iter().map(|r| spot.size(&r.content)).collect();
    let others = left - sizes.iter().sum::<usize>();
    if others >= most {
        return out;
    }
    let mut free = want.saturating_sub(others).max((most - others) / 2);
    let mut sorted = sizes.clone();
    sorted.sort();
    let mut each = 0;
    for (i, size) in sorted.iter().enumerate() {
        each = free / (sorted.len() - i);
        if *size > each {
            break;
        }
        free -= size;
    }
    if each < LEAST_READ + NOTE {
        return out;
    }
    for (r, chars) in sizes.into_iter().enumerate() {
        if chars > each {
            out.push(Gone {
                at: (unread, r),
                tool: rs[r].name.clone(),
                chars,
                kept: each - NOTE,
            });
        }
    }
    out
}

/// As it goes on the journal. `again` says of a tool that calling it again
/// does nothing twice.
pub fn data(gone: &[Gone], again: &dyn Fn(&str) -> bool) -> Value {
    json!(gone
        .iter()
        .map(|g| json!({"at": [g.at.0, g.at.1], "tool": g.tool, "chars": g.chars, "kept": g.kept, "again": again(&g.tool)}))
        .collect::<Vec<_>>())
}

/// Does to the conversation what the journal says went. Whether something
/// that had been sent before was changed.
pub fn apply(gone: &Value, messages: &mut [Msg], spot: &mut Spotlight) -> bool {
    let mut changed = false;
    let end = messages.len().saturating_sub(1);
    for g in gone.as_array().into_iter().flatten() {
        let at = |i: usize| g["at"][i].as_u64().unwrap_or(u64::MAX) as usize;
        let Some(Msg::ToolResults(rs)) = messages.get_mut(at(0)) else {
            continue;
        };
        let Some(res) = rs.get_mut(at(1)) else {
            continue;
        };
        let (tool, chars) = (&res.name, g["chars"].as_u64().unwrap_or(0));
        let kept = g["kept"].as_u64().unwrap_or(0);
        if kept > 0 {
            let start = spot.first(&res.content, kept as usize);
            res.content = format!(
                "{start}\n\n(Only the first {kept} characters of {chars}: the rest is more than you can read at once. If what you need is not here, ask for less at a time.)"
            );
        } else {
            let more = if g["again"] == true {
                format!("Call `{tool}` again with the same arguments if you need it.")
            } else {
                format!(
                    "`{tool}` did what was asked: call it again only if doing it twice is right."
                )
            };
            res.content = format!(
                "(You have read this answer, of {chars} characters; it was taken away to make room for what follows. {more})"
            );
            res.media.clear();
        }
        changed |= at(0) < end;
    }
    changed
}

/// Whether a provider refused a turn because it was too long to read. Each
/// has its own words for it.
pub fn refused(said: &str) -> bool {
    let said = said.to_lowercase();
    [
        "context length",
        "context_length",
        "context limit",
        "context size",
        "context_size",
        "context window",
        "prompt is too long",
        "input is too long",
        "exceeds the maximum number of tokens",
        "maximum number of input tokens",
    ]
    .iter()
    .any(|w| said.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{ToolCall, ToolResult};

    fn answer(tool: &str, chars: usize) -> Msg {
        Msg::ToolResults(vec![result(tool, chars)])
    }
    fn result(tool: &str, chars: usize) -> ToolResult {
        ToolResult {
            id: "x".into(),
            name: tool.into(),
            content: "é".repeat(chars),
            is_error: false,
            media: vec![],
        }
    }
    fn asks(tool: &str) -> Msg {
        Msg::Assistant {
            raw: Value::Null,
            text: String::new(),
            calls: vec![ToolCall {
                id: "x".into(),
                name: tool.into(),
                args: json!({}),
            }],
        }
    }
    fn all(m: &[Msg]) -> usize {
        chars("", m, &[], &Spotlight::off())
    }

    #[test]
    fn a_model_that_counts_more_tokens_reads_fewer_characters() {
        assert_eq!(most(4096, Some(1096), Rate::default()), 12_000);
        assert_eq!(most(8000, None, Rate::default()), 28_000);
        // Two characters a token: half as much.
        assert_eq!(most(4096, Some(1096), Rate::measured(500, 1000)), 6_000);
        // Never more than four, whatever it counted.
        assert_eq!(most(4096, Some(1096), Rate::measured(10, 1000)), 12_000);
        assert_eq!(most(100, Some(200), Rate::default()), 0);
    }

    #[test]
    fn the_oldest_answers_already_read_go_first_and_enough_of_them() {
        let m = vec![
            Msg::User("do it".into()),
            asks("a"),
            answer("load_skill", 4000),
            asks("a"),
            answer("a", 4000),
            asks("b"),
            answer("b", 100),
            asks("c"),
            answer("c", 4000),
            asks("d"),
            answer("d", 4000),
        ];
        let off = Spotlight::off();
        let late = |t: &str| t == "load_skill";
        let went = |most: usize| -> Vec<String> {
            trim(&m, &off, all(&m), most, &late, true)
                .into_iter()
                .map(|g| format!("{}{}", g.tool, if g.kept > 0 { "!" } else { "" }))
                .collect()
        };
        assert!(went(17_000).is_empty());
        // Down to two thirds of the room, not to its edge; what is short, and
        // what has not been read, stays.
        assert_eq!(went(16_000), ["a", "c"]);
        assert_eq!(went(9_000), ["a", "c", "load_skill"]);
        assert_eq!(went(4_000), ["a", "c", "load_skill", "d!"]);
        // Too little room for anything worth reading: nothing is cut.
        assert_eq!(went(900), ["a", "c", "load_skill"]);
    }

    #[test]
    fn what_was_just_answered_is_cut_when_it_cannot_fit_and_says_so() {
        let mut m = vec![
            Msg::User("do it".into()),
            asks("a"),
            Msg::ToolResults(vec![
                result("a", 90_000),
                result("b", 500),
                result("c", 50_000),
            ]),
        ];
        let mut off = Spotlight::off();
        let gone = trim(&m, &off, all(&m), 30_000, &|_| false, true);
        assert_eq!(gone.len(), 2);
        assert_eq!(gone[0].kept, gone[1].kept);
        assert!(trim(&m, &off, all(&m), 30_000, &|_| false, false).is_empty());
        // Nothing the model had read before was changed.
        assert!(!apply(&data(&gone, &|_| true), &mut m, &mut off));
        assert!(all(&m) <= 20_000 && all(&m) > 19_000, "{}", all(&m));
        let Msg::ToolResults(rs) = &m[2] else {
            panic!()
        };
        assert!(rs[0].content.contains("characters of 90000"));
        assert_eq!(rs[1].content.chars().count(), 500);
    }

    #[test]
    fn a_text_that_is_marked_is_cut_inside_its_marks() {
        let mut spot = Spotlight::new("run", "1", Some(crate::ast::Spot::Delimit));
        let held = spot.hold(&"word ".repeat(1000), None);
        assert_eq!(spot.size(&held), 5000);
        let cut = spot.first(&held, 9);
        let sent = spot.finish(&cut, &mut |s| s.to_string());
        assert!(sent.starts_with("<<untrusted-") && sent.trim_end().ends_with(">>"));
        assert!(sent.contains("\nword word\n"), "{sent}");
        assert_eq!(spot.first("plain words", 5), "plain");
    }

    #[test]
    fn each_providers_words_for_too_long_are_known() {
        for said in [
            "HTTP 400: prompt is too long: 215000 tokens > 200000 maximum",
            "HTTP 400: input length and `max_tokens` exceed context limit: 190000 + 20000 > 200000",
            "HTTP 400: This model's maximum context length is 128000 tokens.",
            "HTTP 400: {\"error\":{\"code\":\"context_length_exceeded\"}}",
            "HTTP 400: the request exceeds the available context size, try increasing it",
            "HTTP 400: The input token count (1200000) exceeds the maximum number of tokens allowed (1048576).",
        ] {
            assert!(refused(said), "{said}");
        }
        assert!(!refused("HTTP 429: too many tokens per minute"));
        assert!(!refused("HTTP 400: max_tokens is too large"));
    }
}
