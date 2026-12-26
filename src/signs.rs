//! Sign-ins with a name: `oauth erp { ... }`, `basic legacy { ... }` and
//! `digest old { ... }` at the top of a file say once how one signs in, and
//! each set (and each `events` block) that says `oauth: erp` signs in that way.
//! The sign-in is written into them before anything is checked: what reads the
//! program finds it there as if it stood there.

use crate::ast::{Endpoint, File, How, SignIn};
use crate::check::near;

/// Writes each named sign-in into the sets that use it. What names none that
/// is there is given back, and the rest of the program can be read.
pub fn settle(file: &mut File) -> Vec<String> {
    let mut errs = vec![];
    let mut seen = std::collections::HashSet::new();
    for s in &file.sign_ins {
        let (word, name) = (s.how.word(), &s.name);
        if !seen.insert(name) {
            errs.push(format!(
                "line {}: a sign-in `{name}` is declared twice",
                s.line
            ));
        }
        // `connect erp for ...` says one of them.
        if let Some(e) = file.tools.iter().find(|e| &e.name == name) {
            let its = if e.apis.is_empty() { "tools" } else { "api" };
            errs.push(format!(
                "line {}: `{word} {name}` and `{its} {name}` have one name: a person is signed in to the one or the other by it. Give the sign-in a name of its own",
                s.line
            ));
        }
    }
    let doors = file.events.iter_mut().filter_map(|d| d.door.as_deref_mut());
    for e in file.tools.iter_mut().chain(doors) {
        let Some(by) = &e.signed_by else { continue };
        match file.sign_ins.iter().find(|s| s.name == by.name) {
            Some(s) if s.how.word() == by.word => match &s.how {
                How::OAuth(o) => e.oauth = Some(*o.clone()),
                How::Login(l) => e.login = Some(l.clone()),
            },
            Some(s) => errs.push(format!(
                "line {}: `{}: {}`: `{}` is declared with `{}`: write `{}: {}`",
                by.line,
                by.word,
                by.name,
                by.name,
                s.how.word(),
                s.how.word(),
                by.name
            )),
            None => {
                let all = || file.sign_ins.iter().map(|s| s.name.as_str());
                let hint = match all().find(|n| n.ends_with(&format!("::{}", by.name))) {
                    Some(n) => format!(" (there is `{n}`)"),
                    None => near(&by.name, all()),
                };
                let holds = match by.word.as_str() {
                    "oauth" => {
                        "token: \"https://...\"  client: MY_CLIENT_ID  secret: MY_CLIENT_SECRET"
                    }
                    _ => "user: MY_USER  password: MY_PASSWORD",
                };
                let declare = match hint.is_empty() {
                    true => format!(
                        ": declare it at the top of a file, `{} {} {{ {holds} }}`",
                        by.word,
                        by.name.rsplit("::").next().unwrap_or("")
                    ),
                    false => String::new(),
                };
                errs.push(format!(
                    "line {}: `{}: {}`: the program has no sign-in of that name{hint}{declare}",
                    by.line, by.word, by.name
                ));
            }
        }
    }
    errs
}

/// The sign-ins that no set uses.
pub fn idle(file: &File) -> impl Iterator<Item = &SignIn> {
    let used = |s: &&SignIn| {
        let its = |e: &Endpoint| e.signed_by.as_ref().is_some_and(|b| b.name == s.name);
        let doors = file.events.iter().filter_map(|d| d.door.as_deref());
        s.documents.is_empty() && !file.tools.iter().chain(doors).any(its)
    };
    file.sign_ins.iter().filter(used)
}
