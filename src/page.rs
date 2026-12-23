//! A page to look at runs and answer what they ask: `leash serve --view yes`
//! (SPEC §12). It holds nothing of its own: it calls the owner's routes from
//! the browser, with the token the person gives, and is served to anyone who
//! may reach the server, as `/health` is.

use crate::endpoint;

const HTML: &str = include_str!("page/index.html");
const CSS: &str = include_str!("page/view.css");
const JS: &str = include_str!("page/view.js");

/// What the page may do: run its own script and style, call its own server,
/// and be shown in no other page (a button of it could be pressed unseen).
/// Nothing a run holds can become markup, let alone a script.
pub(crate) const HEADERS: &[(&str, &str)] = &[
    (
        "content-security-policy",
        "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; require-trusted-types-for 'script'; trusted-types 'none'",
    ),
    ("x-content-type-options", "nosniff"),
    ("x-frame-options", "DENY"),
    ("referrer-policy", "no-referrer"),
    ("cache-control", "no-store"),
];

/// The file at this path of the server: what it is, and its text.
pub(crate) fn file(path: &str, workspace: bool) -> Option<(&'static str, String)> {
    Some(match path {
        "/view" if workspace => (
            "text/html; charset=utf-8",
            HTML.replace("data-server=\"program\"", "data-server=\"workspace\""),
        ),
        "/view" => ("text/html; charset=utf-8", HTML.to_string()),
        "/view/view.css" => ("text/css; charset=utf-8", CSS.to_string()),
        "/view/view.js" => ("text/javascript; charset=utf-8", JS.to_string()),
        _ => return None,
    })
}

/// Refuses a program with a door of its own where the page would be: one of
/// the two would never be reached.
pub(crate) fn free(program: &crate::ast::File) -> Result<(), String> {
    let at = endpoint::all(program)
        .into_iter()
        .find(|(_, e)| e.path == "/view" || e.path.starts_with("/view/"));
    match at {
        Some((w, e)) => Err(format!(
            "--view yes: workflow `{}` is exposed at \"{}\", where the page would be. Give it another path, or serve without the page",
            w.name, e.path
        )),
        None => Ok(()),
    }
}
