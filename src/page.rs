//! A page to look at runs and answer what they ask: `leash serve --view yes`
//! (SPEC §12). It holds nothing of its own: it calls the owner's routes from
//! the browser, with the token the person gives, and is served to anyone who
//! may reach the server, as `/health` is.

use crate::endpoint;

const HTML: &str = include_str!("page/index.html");
const CSS: &str = include_str!("page/view.css");
const JS: &str = concat!(include_str!("page/draw.js"), include_str!("page/view.js"));

const FORM_HTML: &str = include_str!("page/form.html");
const FORM_CSS: &str = concat!(include_str!("page/view.css"), include_str!("page/form.css"));
const FORM_JS: &str = concat!(include_str!("page/draw.js"), include_str!("page/form.js"));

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

/// What a browser is given at the path of a workflow exposed with `page:
/// yes`: the page itself, or the script and the style it asks for. It holds
/// nothing of the program: what it shows, it asks the endpoint for.
pub(crate) fn form(path: &str, rest: &[&str]) -> Option<(&'static str, String)> {
    Some(match rest {
        // Found from beside the page, whatever a proxy puts before it.
        [] => (
            "text/html; charset=utf-8",
            FORM_HTML.replace("{here}", path.rsplit('/').next().unwrap_or(path)),
        ),
        ["page.css"] => ("text/css; charset=utf-8", FORM_CSS.to_string()),
        ["page.js"] => ("text/javascript; charset=utf-8", FORM_JS.to_string()),
        _ => return None,
    })
}

/// What a person is told who came back from signing in, and did not.
pub(crate) fn not_signed_in(why: &str, to: &str) -> String {
    let to: String = url::form_urlencoded::byte_serialize(to.as_bytes()).collect();
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>You are not signed in</title>\n<link rel=\"icon\" href=\"data:,\">\n<link rel=\"stylesheet\" href=\"page.css\">\n</head>\n<body class=\"form\">\n<main id=\"main\">\n<h1>You are not signed in</h1>\n<p class=\"wrong\">{}</p>\n<p class=\"row\"><a class=\"button\" href=\"sign-in?anew=yes&amp;to={to}\">Try again</a></p>\n</main>\n</body>\n</html>\n",
        crate::markup::escaped(why)
    )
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
