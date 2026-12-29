//! Whose account a call is made on (`account: per person`, `src/accounts.rs`):
//! that of the person the last `connect` in this block, or in one around it,
//! was for. What a block connects is its own: nothing of it is there after.
//! And with which secret of the run (`key: per run`, `src/secrets.rs`): the
//! one the last `connect ... with` gave, whose name stands in the same place.

use super::*;
use crate::accounts;
use crate::host::Acting;

impl<'a, 'h> Runtime<'a, 'h> {
    /// From here on, this block acts on the account of `whose`.
    pub(super) fn acts_for(&mut self, set: &str, whose: &str) {
        let name = accounts::key(accounts::of(self.file, set).unwrap_or(set));
        let here = self.scopes.last_mut().unwrap();
        here.insert(name, Value::from(whose));
    }

    /// Whether what a set is asked with is a secret that the run is given.
    pub(super) fn is_given(&self, set: &str) -> bool {
        accounts::set(self.file, set).is_none() && crate::secrets::set(self.file, set).is_some()
    }

    /// What a tool answered, as the run may hold it: a secret in it is put
    /// away before it is written or shown anywhere.
    pub(super) fn secrets_apart(&self, full: &str, said: Value) -> Result<Value, String> {
        if !self.host.live() {
            return Ok(said);
        }
        // Held under the name of the journal: it says when the run is over.
        let (runs, run) = self.journal.with(|j| (j.folder(), j.named()));
        let run = run.unwrap_or_default();
        self.engines(crate::secrets::answered(
            self.file,
            full,
            said,
            runs.as_deref(),
            &run,
        ))
    }

    /// Whether they are signed in there, with all the program asks for.
    pub(super) fn is_connected(&self, set: &str, whose: &str) -> bool {
        let Some((e, o)) = accounts::set(self.file, set) else {
            return false;
        };
        let its = e.account();
        let said = self.board.as_ref().and_then(|b| b.account(its, whose));
        said.is_some_and(|v| v["played"] == true || accounts::good(e, o, &v))
    }

    /// Whose account the tools of a set act on here. None: its calls act on
    /// nobody's own, or no `connect` stands before.
    pub(super) fn account_here(&self, full: &str) -> Option<String> {
        let (set, _) = full.split_once('.')?;
        let name = accounts::key(accounts::of(self.file, set)?);
        let mut scopes = self.scopes.iter().rev();
        let held = scopes.find_map(|s| s.get(&name))?;
        held.as_str().map(str::to_string)
    }

    /// The same, for a call about to be made: refused where nobody is
    /// connected, so that it is never made on another's.
    pub(super) fn acting(&self, full: &str) -> Result<Option<Acting>, String> {
        let set = full.split_once('.').map_or("", |(set, _)| set);
        let Some(account) = accounts::of(self.file, set) else {
            return Ok(None);
        };
        let given = self.is_given(set);
        let Some(whose) = self.account_here(full) else {
            return Err(match given {
                true => format!("`{full}` is asked with a key that the run is given (`per run`), and no `connect {set} with ...` gives one here"),
                false => format!("`{full}` acts on a person's own account, and no `connect {set} for ...` says whose here"),
            });
        };
        if !given && !self.is_connected(set, &whose) {
            return Err(accounts::none_of(set, &whose, None));
        }
        // A secret is kept beside the run's own journal, an account where all
        // the runs find it. A run without a journal has only the second.
        let runs = match given {
            true => self.journal.folder(),
            false => self.board.as_ref().and_then(|b| b.folder()),
        };
        Ok(Some(Acting {
            set: account.to_string(),
            whose,
            runs,
        }))
    }

    /// How a tool is described, asked of its server on the same account.
    pub(super) fn described_by_host(&mut self, full: &str) -> ToolSpec {
        let acting = self.acting(full).ok().flatten();
        self.host.on_account(acting.as_ref());
        let said = self.host.tool_spec(full);
        self.host.on_account(None);
        said
    }

    /// What names a thing that is done once, on whoever's account: the event
    /// `e-1` of one person is not that of another. (Whose a secret is that a
    /// run is given is not known, and the same person has another tomorrow:
    /// what is done with one is done, `once_with`.)
    pub(super) fn once_value(&self, full: &str, args: &Value, by: &str) -> Option<String> {
        let value = crate::once::value_by(args, by)?;
        let set = full.split_once('.').map_or("", |(set, _)| set);
        Some(match self.account_here(full) {
            Some(whose) if !self.is_given(set) => format!("{value} for {whose}"),
            _ => value,
        })
    }

    /// The secret of the run that a call is made with, by its name: what it
    /// answered is not shown to a run that has another.
    pub(super) fn once_with(&self, full: &str) -> Option<String> {
        let (set, _) = full.split_once('.')?;
        self.account_here(full).filter(|_| self.is_given(set))
    }
}
