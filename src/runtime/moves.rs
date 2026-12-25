//! `release fine`, `pass fine to "ben"`, `restart fine` (`moves.rs`): the
//! program moves a question that is open beside the step, or an item of a
//! queue that somebody has in hand.

use super::*;
use crate::ast::{Keep, MoveTo, Moved, Moves, Moving};

/// What a question that the program moved is recorded as.
const MOVED: [&str; 4] = ["ask.released", "ask.passed", "ask.moved", "ask.begun"];

impl<'a, 'h> Runtime<'a, 'h> {
    /// Whom it goes to: `(role, names)`, the role empty where it goes to a
    /// person of whom the work is for.
    fn moved_to(&mut self, m: &'a Moves) -> Result<Option<(String, Vec<String>)>, String> {
        let Some(to) = &m.to else { return Ok(None) };
        if let Some((role, people)) = to.role(&self.file.roles) {
            let only = match people.is_empty() {
                true => vec![],
                false => {
                    let whose = self.asked_of(role, people)?;
                    let all = whose["only"].as_array().into_iter().flatten();
                    all.filter_map(|n| n.as_str().map(String::from)).collect()
                }
            };
            return Ok(Some((role.to_string(), only)));
        }
        let MoveTo::One(e) = to else { unreachable!() };
        let who = expr::text(&self.eval(e)?).trim().to_string();
        if who.is_empty() || self.file.roles.contains(&who) {
            // `"manager"`, worked out: the role itself.
            return match who.is_empty() {
                true => Err("an empty text is nobody's name".into()),
                false => Ok(Some((who, vec![]))),
            };
        }
        Ok(Some((String::new(), vec![who])))
    }

    /// The step, of a question of this run.
    pub(super) fn move_question(
        &mut self,
        k: &'a Keep,
        m: &'a Moves,
        addr: &str,
        idx: &str,
        (a, p): (&str, &str),
    ) -> R<()> {
        let label = k.label();
        let fail = |m: String| Stop::Failed(format!("`{label}`: {m}"));
        let why = self.reason_of(m.reason.as_ref())?;
        let to = self.moved_to(m).map_err(fail)?;
        let now = self.clock();
        // In the loops the two share, the round this step is in.
        let rounds: Vec<&str> = idx.split_inclusive(']').collect();
        let mut asks: Vec<Value> = vec![];
        for (num, loops) in &m.aims {
            let at = format!(
                "{addr}.{num}{}",
                rounds[..*loops.min(&rounds.len())].concat()
            );
            let open = self
                .journal
                .with(|j| j.pending_at(std::iter::once(at.as_str()), |_| true));
            asks.extend(open.into_iter().filter(|q| {
                let its = q["addr"].as_str().unwrap_or("");
                its.strip_prefix(at.as_str())
                    .is_some_and(|r| r.is_empty() || r.starts_with('['))
            }));
        }
        let mut moved = vec![];
        for ask in asks {
            let of = |k: &str| ask[k].as_str().unwrap_or("").to_string();
            let id = ask["data"]["id"].as_str().unwrap_or("").to_string();
            // Once for the step, wherever this process stops.
            let key = key_of(&[&id, a]);
            let did = |k: &&str| self.journal.recorded(&of("addr"), k, key).is_some();
            if MOVED.iter().any(|k| did(&k)) {
                moved.push(id);
                continue;
            }
            let done = crate::people::moved_by(self.file, &ask, m, to.as_ref(), now);
            let Some((kind, mut data)) = done.map_err(fail)? else {
                continue;
            };
            if !why.is_empty() {
                data["note"] = json!(why);
            }
            self.emit_new(&of("addr"), &of("path"), kind, key, data);
            if let (true, Some(board)) = (
                ask["data"]["context"]["counted"].is_u64(),
                self.board.clone(),
            ) {
                let its = of("addr");
                let open = self
                    .journal
                    .with(|j| j.pending_at(std::iter::once(its.as_str()), |_| true));
                let its = open.iter().find(|q| q["data"]["id"] == id.as_str());
                crate::staff::moved(&*board, its, now);
            }
            self.stands_in(&of("addr"));
            moved.push(id);
        }
        let any = !moved.is_empty();
        let mut data = json!({"what": m.how.word(), "asks": moved, "moved": any, "def": k.def});
        if let Moved::Ask(name) = &m.of {
            data["of"] = json!(name);
        }
        if let Some((role, who)) = &to {
            data["to"] = match who.is_empty() {
                true => json!(role),
                false => json!(who.join(", ")),
            };
        }
        if !why.is_empty() {
            data["reason"] = json!(why);
        }
        self.emit(a, p, k.event(), 0, data);
        if let Some(b) = &m.bind {
            self.bind(b, json!(any));
        }
        Ok(())
    }

    /// The step, of an item of a queue.
    pub(super) fn move_item(
        &mut self,
        k: &'a Keep,
        m: &'a Moves,
        key: &str,
        (a, p): (&str, &str),
    ) -> R<()> {
        let label = k.label();
        let fail = |m: String| Stop::Failed(format!("`{label}`: {m}"));
        let Moved::Item { queue, item } = &m.of else {
            unreachable!()
        };
        let board = self
            .board
            .clone()
            .ok_or_else(|| fail("this run has nowhere to keep it".into()))?;
        let q = self.file.queue(queue).expect("checked at compile time");
        let (id, _) = self.item(q, item).map_err(fail)?;
        let why = self.reason_of(m.reason.as_ref())?;
        let to = match self.moved_to(m).map_err(fail)? {
            Some((role, who)) if who.is_empty() => {
                if !q.people.contains(&role) {
                    return Err(fail(format!(
                        "`{queue}` is for {}, and `{role}` is none of them",
                        q.people.join(", ")
                    )));
                }
                role
            }
            Some((_, who)) => {
                let roles: Vec<&str> = q.people.iter().map(String::as_str).collect();
                crate::people::handed_to(Some(self.file), &roles, "pass", &who[0]).map_err(fail)?
            }
            None => String::new(),
        };
        let op = crate::keep::Op::Person(crate::people::OnItem {
            queue: queue.clone(),
            id: id.clone(),
            what: match m.how {
                Moving::Restart => "restart".into(),
                how => how.word().into(),
            },
            role: crate::staff::role_of(self.file, &q.people, &to),
            to: to.clone(),
            note: why.clone(),
            fresh: m.fresh,
            wip: q.wip.map(|w| w as usize),
            at_once: q.at_once,
            lapse: crate::people::lapse(q),
            run: self.run_id.clone(),
            whole: self.file.roles.contains(&to),
            ..Default::default()
        });
        let res = crate::board::kept(&*board, key, &op, self.clock()).map_err(fail)?;
        let mut data = json!({"queue": queue, "id": id, "what": m.how.word(), "moved": res["moved"],
            "state": res["state"], "def": k.def});
        for (k, v) in [("to", &to), ("reason", &why)] {
            if !v.is_empty() {
                data[k] = json!(v);
            }
        }
        self.emit(a, p, k.event(), 0, data);
        if let Some(b) = &m.bind {
            self.bind(b, json!(res["moved"] == true));
        }
        Ok(())
    }
}
