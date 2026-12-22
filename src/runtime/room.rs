//! An agent's turns, kept within what its model can read (SPEC §2, *When a
//! conversation outgrows its model*): `crate::room` says what goes, and this
//! writes it down and does it, so that a run played again does the same.

use super::*;
use crate::room;

/// What an attempt knows of its model's room.
#[derive(Default)]
pub(super) struct Room {
    /// Tokens to characters, as the model last counted them.
    pub rate: room::Rate,
    /// The most a turn may read, found out from a refusal.
    pub felt: Option<usize>,
    /// Which turn is being made, and how much of what the journal says went
    /// in it has been done to the conversation.
    done: (u32, usize),
}

impl<'a> Runtime<'a, '_> {
    /// Makes the conversation fit before a turn is sent, or does again what
    /// the journal says went. A turn already on the journal is left as it
    /// was sent.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn made_room(
        &mut self,
        known: &mut Room,
        agent: &AgentDecl,
        system: &str,
        messages: &mut [Msg],
        tools: &[ToolSpec],
        spot: &mut crate::hardening::Spotlight,
        (a, p, attempt): (&str, &str, u32),
        (turn, key): (u32, &str),
    ) {
        if known.done.0 != turn {
            known.done = (turn, 0);
        }
        loop {
            let (went, taken) = self.journal.with(|j| {
                let of = |e: &&Value, kind: &str| {
                    e["addr"] == a && e["kind"] == kind && e["data"]["key"] == key
                };
                let went: Vec<Value> = j
                    .events
                    .iter()
                    .filter(|e| of(e, "context.trimmed"))
                    .map(|e| e["data"]["went"].clone())
                    .collect();
                let taken = j.events.iter().rev().any(|e| of(&e, "agent.turn"));
                (went, taken)
            });
            for gone in went.iter().skip(known.done.1) {
                if room::apply(gone, messages, spot) {
                    for m in messages.iter_mut() {
                        if let Msg::Assistant { raw, .. } = m {
                            crate::live::without_thinking(agent, raw);
                        }
                    }
                }
            }
            known.done.1 = went.len();
            if taken {
                return;
            }
            let holds = agent
                .holds()
                .map(|n| room::most(n, agent.max_tokens, known.rate));
            let Some(most) = holds.into_iter().chain(known.felt).min() else {
                return;
            };
            let total = room::chars(system, messages, tools, spot);
            // A skill is what the agent goes by: it goes last. And where the
            // task can go up to an agent with more room, that one is to
            // read the whole of an answer, not this one a part.
            let skill = |t: &str| t == "load_skill" || t == "read_skill_file";
            let gone = room::trim(messages, spot, total, most, &skill, !self.climbs);
            if gone.is_empty() {
                return;
            }
            let again = |t: &str| skill(t) || self.harmless_again(t);
            let went = room::data(&gone, &again);
            self.emit(
                a,
                p,
                "context.trimmed",
                attempt,
                json!({"turn": turn, "agent": agent.name, "key": key, "chars": total, "most": most, "went": went}),
            );
        }
    }

    /// Whether calling a tool again, with the arguments it had, does nothing
    /// twice: it only reads, or the engine gives back the answer it holds.
    fn harmless_again(&self, short: &str) -> bool {
        if self.file.offered_workflow(short).is_some() || self.file.is_once(short) {
            return true;
        }
        let full = self
            .file
            .full_tool(short)
            .unwrap_or_else(|| short.to_string());
        match self.file.contract(&full) {
            Some(c) => !crate::taint::acts(c),
            None => self
                .file
                .short_contract(&full)
                .is_some_and(|(acts, _)| !acts),
        }
    }

    /// Gives back the credit of a turn that its provider refused to take.
    pub(super) fn unreserve(&self) {
        let _till = self.till.lock().unwrap_or_else(|e| e.into_inner());
        for b in &self.budgets {
            b.lock().unwrap().used -= 1;
        }
    }
}
