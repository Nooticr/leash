//! What a run does after it wrote something the program keeps: the workflows
//! that begin when it is so (`when desk.free < 3 as owner`), or when it is not
//! what it was (`on change desk.free as owner`), begin (`src/when.rs`).

use super::*;
use crate::when::{Due, Wrote};

impl<'a, 'h> Runtime<'a, 'h> {
    /// Looks at the lines that read what this step wrote.
    pub(super) fn wrote(&mut self, a: &str, p: &str, what: Wrote) -> R<()> {
        if crate::when::lines(self.file).next().is_none() {
            return Ok(());
        }
        let Some(board) = self.board.clone() else {
            return Ok(());
        };
        let due = crate::when::look(self.file, &*board, what, self.clock(), false)
            .map_err(Stop::Failed)?;
        for d in due {
            self.begin_due(a, p, &d);
            // Not told: whoever looks later begins it again, as the same run.
            let _ = crate::when::begun(&*board, &d);
        }
        Ok(())
    }

    /// `on change customers as owner`: the record this step wrote, the `n`th.
    /// A run that stopped between the two tells it when it goes on.
    pub(super) fn wrote_record(&mut self, a: &str, p: &str, memory: &str, v: &Value, n: usize) {
        let file = self.file;
        for w in &file.workflows {
            for l in &w.body.when_listens {
                if l.memory(file).is_none_or(|m| m.name != memory) {
                    continue;
                }
                let (place, name) = (crate::when::plain(a), crate::when::plain(&w.name));
                let due = Due::of_record(
                    file,
                    w,
                    l,
                    format!("{}-{place}-{n}-{name}", self.run_id),
                    v.clone(),
                );
                let told = self.journal.recorded(a, "when.began", key_of(&[&due.run]));
                if told.is_none() {
                    self.begin_due(a, p, &due);
                }
            }
        }
    }

    fn begin_due(&mut self, a: &str, p: &str, d: &Due) {
        let Some(w) = self.file.workflow(&d.workflow) else {
            return;
        };
        let (line, stands) = (self.line(), p.rsplit_once('/').map_or("", |x| x.0));
        let begun = crate::deep::may(w, stands, &line).and_then(|()| {
            let mut origin = json!({"run": self.run_id, "step": a, "when": d.src});
            if let Some(line) = crate::deep::line(self.file, stands, &line) {
                origin["line"] = line;
            }
            let mut req = Spawn {
                id: d.run.clone(),
                workflow: d.workflow.clone(),
                inputs: d.inputs.clone(),
                context: self.context_given(),
                role: d.role.clone(),
                origin,
            };
            let of = self.engines(self.one_of(w, &req.inputs, &req.id))?;
            match &of {
                others::Of::Lives(run) => return Ok(json!({ "lives": run })),
                others::Of::New(run) => req.id = run.clone(),
                others::Of::Free(_) => {}
            }
            let begun = match &self.spawner {
                Some(begin) => begin(&req).map(|()| json!({"run": req.id})),
                None => Err("nothing here can begin it".to_string()),
            };
            let begun = self.engines(begun);
            if let (Err(_), others::Of::Free(Some(place))) = (&begun, of) {
                place.leave(&req.id);
            }
            begun
        });
        let mut data = json!({"when": d.src, "workflow": d.workflow, "inputs": d.inputs});
        match begun {
            Ok(Value::Object(of)) => data.as_object_mut().expect("made above").extend(of),
            Ok(_) => {}
            Err(m) => {
                eprintln!("leash: `{}`: `{}` does not begin: {m}", d.src, d.workflow);
                data["refused"] = json!(m);
            }
        }
        // Each under a number of its own: a step may begin several.
        let n = key_of(&[&d.run]);
        self.emit(a, p, "when.began", n, data);
    }
}
