//! What `leash repl` adds at a terminal: Tab completion and the history
//! file. Both are plain functions of their inputs, so they are tested
//! without a terminal.

use rustyline::completion::{Completer, Pair};
use rustyline::highlight::Highlighter;
use rustyline::hint::Hinter;
use rustyline::validate::Validator;
use rustyline::{Context, Helper};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

/// The commands of the prompt.
pub const COMMANDS: [&str; 7] = [
    ":help", ":list", ":load", ":quit", ":reset", ":type", ":exit",
];

/// Words that begin a declaration, completed at the start of a line.
const KEYWORDS: [&str; 12] = [
    "let", "fn", "type", "enum", "trait", "impl", "rule", "if", "else", "match", "for", "in",
];

/// Where the history is kept: `$LEASH_HOME/repl_history`, or
/// `~/.leash/repl_history`, as the installer places Leash. `None` without
/// either (nothing is kept then).
pub fn history_path(leash_home: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
    let base = match leash_home.filter(|h| !h.is_empty()) {
        Some(h) => PathBuf::from(h),
        None => PathBuf::from(home.filter(|h| !h.is_empty())?).join(".leash"),
    };
    Some(base.join("repl_history"))
}

/// The history path from the environment.
pub fn history_file() -> Option<PathBuf> {
    history_path(
        std::env::var("LEASH_HOME").ok().as_deref(),
        crate::started::home()
            .and_then(|h| h.to_str().map(String::from))
            .as_deref(),
    )
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The candidates for what is typed up to the cursor: where the word being
/// completed starts, and what it can become. `names` are the session's own
/// (bound names, declarations, the program's).
pub fn candidates(line: &str, names: &[String]) -> (usize, Vec<String>) {
    let start = line
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word(*c))
        .last()
        .map(|(i, _)| i)
        .unwrap_or(line.len());
    let word = &line[start..];
    let mut out: Vec<String> = vec![];
    if line[..start].ends_with('.') {
        // After a dot: a method of the language (the session's own `let`s
        // are not members).
        out.extend(
            crate::members::offered_names()
                .into_iter()
                .map(String::from),
        );
    } else if let Some(c) = line.trim_start().strip_prefix(':') {
        // A command, while the first word is being typed.
        if !c.contains(char::is_whitespace) {
            let at = line.len() - c.len() - 1;
            let typed = &line[at..];
            let v: Vec<String> = COMMANDS
                .iter()
                .filter(|k| k.starts_with(typed))
                .map(|k| k.to_string())
                .collect();
            return (at, v);
        }
        out.extend(names.iter().cloned());
    } else {
        out.extend(names.iter().cloned());
        if line[..start].trim().is_empty() {
            out.extend(KEYWORDS.iter().map(|k| k.to_string()));
        }
    }
    out.retain(|n| n.starts_with(word));
    out.sort();
    out.dedup();
    (start, out)
}

/// The helper `rustyline` asks for completions; the names are refreshed by
/// the loop after each entry.
pub struct Names {
    pub names: Rc<RefCell<Vec<String>>>,
}

impl Completer for Names {
    type Candidate = Pair;
    fn complete(
        &self,
        line: &str,
        pos: usize,
        _: &Context<'_>,
    ) -> rustyline::Result<(usize, Vec<Pair>)> {
        let (at, v) = candidates(&line[..pos], &self.names.borrow());
        Ok((
            at,
            v.into_iter()
                .map(|s| Pair {
                    display: s.clone(),
                    replacement: s,
                })
                .collect(),
        ))
    }
}
impl Hinter for Names {
    type Hint = String;
}
impl Highlighter for Names {}
impl Validator for Names {}
impl Helper for Names {}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn commands_complete_at_a_colon() {
        let (at, v) = candidates(":l", &[]);
        assert_eq!(at, 0);
        assert_eq!(v, [":list", ":load"]);
        assert_eq!(candidates(":", &[]).1.len(), COMMANDS.len());
        assert_eq!(candidates(":ty", &[]).1, [":type"]);
    }

    #[test]
    fn session_names_complete() {
        let n = names(&["total", "tax", "double"]);
        let (at, v) = candidates("let x = t", &n);
        assert_eq!(at, 8);
        assert_eq!(v, ["tax", "total"]);
        assert_eq!(candidates("dou", &n).1, ["double"]);
        assert_eq!(candidates(":type to", &n), (6, names(&["total"])));
    }

    #[test]
    fn declaration_words_at_the_start_only() {
        assert!(candidates("en", &[]).1.contains(&"enum".to_string()));
        assert!(!candidates("1 + en", &[]).1.contains(&"enum".to_string()));
    }

    #[test]
    fn methods_after_a_dot() {
        let n = names(&["total"]);
        let (at, v) = candidates("\"a b\".spl", &n);
        assert_eq!(at, 6);
        assert!(v.contains(&"split".to_string()));
        assert!(!v.contains(&"total".to_string()));
        assert!(candidates("xs.", &n).1.contains(&"map".to_string()));
    }

    #[test]
    fn nothing_for_nothing() {
        assert!(candidates("zzzq", &names(&["total"])).1.is_empty());
    }

    #[test]
    fn history_follows_leash_home() {
        assert_eq!(
            history_path(Some("/x/l"), Some("/h")),
            Some(PathBuf::from("/x/l/repl_history"))
        );
        assert_eq!(
            history_path(None, Some("/h")),
            Some(PathBuf::from("/h/.leash/repl_history"))
        );
        assert_eq!(
            history_path(Some(""), Some("/h")),
            Some(PathBuf::from("/h/.leash/repl_history"))
        );
        assert_eq!(history_path(None, None), None);
    }
}
