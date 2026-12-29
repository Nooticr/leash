//! Who waits for a lock and who holds one, as a small table beside the board
//! that says so (`lock.rs`).
//!
//! The board is JSON. To walk the line of those that wait there costs some
//! hundreds of nanoseconds for each of them, at each thing that any of them
//! asks: a second and more of every second where thousands wait. A row here
//! is some fifty bytes, one behind the other, and names what it stands for by
//! a number made of its name. Nothing is decided by such a number: what it
//! finds is read on the board, name by name.

use serde_json::Value;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

/// The number of a name.
pub fn number(name: &str) -> u64 {
    let mut h = DefaultHasher::new();
    name.hash(&mut h);
    h.finish()
}

/// One step that waits.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: u64,
    /// Until when its name counts; 0 where the board does not say.
    pub next: u64,
    /// Whether it will take any one of several slots.
    pub several: bool,
    /// The slots it may come to hold: nearly every step waits for one.
    first: Option<u64>,
    more: Vec<u64>,
}

impl Row {
    fn of(t: &Value) -> Row {
        let on = t["on"].as_array().map(Vec::as_slice).unwrap_or(&[]);
        let mut slots = on.iter().flat_map(crate::lock::slots_of).map(number);
        Row {
            id: number(t["id"].as_str().unwrap_or("")),
            next: t["next"].as_u64().unwrap_or(0),
            several: on.iter().any(|o| o[3].is_array()),
            first: slots.next(),
            more: slots.collect(),
        }
    }

    pub fn slots(&self) -> impl Iterator<Item = u64> + '_ {
        self.first.iter().chain(&self.more).copied()
    }
}

#[derive(Debug, Clone, Default)]
pub struct Rows {
    /// Those that wait, each where it stands on the board.
    waiting: Vec<Row>,
    /// The slots each step holds.
    holds: HashMap<u64, Vec<String>>,
}

impl Rows {
    /// Of a board, from what is `kept` on it.
    pub fn of(kept: &Value) -> Rows {
        let mut rows = Rows {
            waiting: waiting(kept).iter().map(Row::of).collect(),
            ..Rows::default()
        };
        let held = kept["locks"]["held"].as_object();
        for (slot, l) in held.into_iter().flatten() {
            rows.held(slot, &Value::Null, l);
        }
        rows
    }

    pub fn waiting(&self) -> &[Row] {
        &self.waiting
    }

    /// Where the step `id` stands in the line.
    pub fn place(&self, line: &[Value], id: &str) -> Option<usize> {
        let of = number(id);
        let its = self.waiting.iter().zip(line);
        its.enumerate()
            .find(|(_, (row, t))| row.id == of && t["id"] == id)
            .map(|(i, _)| i)
    }

    /// The slots that the step `id` may hold: read on the board whether it
    /// does.
    pub fn slots_of(&self, id: &str) -> &[String] {
        self.holds.get(&number(id)).map_or(&[], Vec::as_slice)
    }

    /// Another now holds a slot than did.
    pub fn held(&mut self, slot: &str, was: &Value, is: &Value) {
        let ids = |l: &Value| -> Vec<u64> {
            let l = l.as_array().map(Vec::as_slice).unwrap_or(&[]);
            l.iter()
                .map(|h| number(h["id"].as_str().unwrap_or("")))
                .collect()
        };
        for id in ids(was) {
            if let Some(its) = self.holds.get_mut(&id) {
                its.retain(|s| s != slot);
                if its.is_empty() {
                    self.holds.remove(&id);
                }
            }
        }
        for id in ids(is) {
            let its = self.holds.entry(id).or_default();
            if !its.iter().any(|s| s == slot) {
                its.push(slot.to_string());
            }
        }
    }

    /// Takes one out of the line, here and on the board.
    pub fn leaves(&mut self, line: &mut Vec<Value>, id: &str) {
        while let Some(i) = self.place(line, id) {
            self.waiting.remove(i);
            line.remove(i);
        }
    }

    /// Puts one where it stood, or at the end of the line, here and on the
    /// board.
    pub fn stands(&mut self, line: &mut Vec<Value>, t: &Value) {
        let row = Row::of(t);
        match self.place(line, t["id"].as_str().unwrap_or("")) {
            Some(i) => (self.waiting[i], line[i]) = (row, t.clone()),
            None => {
                self.waiting.push(row);
                line.push(t.clone());
            }
        }
    }

    /// Whether it says what the board does.
    #[cfg(debug_assertions)]
    pub fn right(&self, kept: &Value) -> bool {
        let sorted = |all: &Rows| {
            let mut all = all.holds.clone();
            all.values_mut().for_each(|l| l.sort());
            all
        };
        let is = Rows::of(kept);
        is.waiting == self.waiting && sorted(&is) == sorted(self)
    }
}

fn waiting(kept: &Value) -> &[Value] {
    let l = kept["locks"]["waiting"].as_array();
    l.map(Vec::as_slice).unwrap_or(&[])
}
