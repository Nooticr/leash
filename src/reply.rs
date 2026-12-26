//! What a program of the machine is given beside its arguments, and what it
//! gives back as a whole.
//!
//! `call jq(args: ["-r", ".name"], stdin: doc, env: Map { "TZ": zone }) ->
//! r: ProcessReply`: its input, its variables, and an answer with what it
//! printed, what it wrote on its error output, and the code it ended with.
//! The same for a script (`run_shell`, `run_python`, `run_js`), which takes
//! `args` too. These inputs are the program's to give, never an agent's: an
//! agent writes the arguments, or the script.
//!
//! Read as a `Text`, a call answers what was printed, and a program that
//! ends badly has failed. Read as a `ProcessReply`, however it ended is an
//! answer; what never ended (stopped at its time) or never began is a
//! failure still.

use crate::ast::{ApiTool, File, Type, TypeDecl};
use serde_json::{json, Value};
use std::cell::Cell;
use std::process::{Command, Stdio};

/// The type of such an answer.
pub const REPLY: &str = "ProcessReply";

/// Text for its standard input.
pub const STDIN: &str = "stdin";
/// Variables of its environment, with their values.
pub const ENV: &str = "env";
/// What a script is started with (`$1`, `sys.argv[1]`).
pub const ARGS: &str = "args";

/// Inputs that the program alone may give, and may leave out.
pub fn add(c: &mut ApiTool, inputs: &[&str]) {
    for name in inputs {
        let of = match *name {
            ENV => Type::Map(Box::new(Type::Text)),
            ARGS => Type::List(Box::new(Type::Text)),
            _ => Type::Text,
        };
        c.inputs
            .push((name.to_string(), Type::Optional(Box::new(of))));
        c.optional.push(name.to_string());
        c.own.push(name.to_string());
    }
}

/// Whether a tool is one that ends: a listed program, or a script.
pub fn ends(file: &File, full: &str) -> bool {
    let (set, name) = full.split_once('.').unwrap_or(("", full));
    (set == crate::builtin::SET && crate::code::NAMES.contains(&name))
        || (file.tools.iter()).any(|e| e.cli && e.name == set && e.names.iter().any(|n| n == name))
}

/// Whether a call is read as the whole of what came back.
pub fn is(ty: &Type) -> bool {
    match ty {
        Type::Optional(t) => is(t),
        Type::Named(n) => n == REPLY,
        _ => false,
    }
}

thread_local! {
    static WANTED: Cell<bool> = const { Cell::new(false) };
}

/// While it stands, a program that ended answers with all of it.
pub(crate) struct Wanted(bool);

impl Wanted {
    pub(crate) fn when(yes: bool) -> Wanted {
        Wanted(WANTED.replace(yes))
    }
}

impl Drop for Wanted {
    fn drop(&mut self) {
        WANTED.set(self.0);
    }
}

pub(crate) fn wanted() -> bool {
    WANTED.get()
}

/// How a process ended, as a shell counts it: by a signal, 128 and its number.
pub(crate) fn code(s: &std::process::ExitStatus) -> i64 {
    #[cfg(unix)]
    if let Some(n) = std::os::unix::process::ExitStatusExt::signal(s) {
        return 128 + i64::from(n);
    }
    s.code().unwrap_or(-1).into()
}

pub(crate) fn made(code: i64, output: &str, errors: &str) -> Value {
    json!({"code": code, "output": output, "errors": errors})
}

fn is_whole(v: &Value) -> bool {
    v["code"].is_i64() && v["output"].is_string() && v["errors"].is_string()
}

/// The whole answer of a program out of the text a run keeps of it.
pub(crate) fn kept(v: &Value) -> Option<Value> {
    let v: Value = serde_json::from_str(v.as_str()?).ok()?;
    let three = v.as_object().is_some_and(|o| o.len() == 3);
    (three && is_whole(&v)).then_some(v)
}

/// What a test says that a program answered, as the call reads it: a text is
/// what it printed, ending well; a `ProcessReply` that is not asked for is
/// the text it printed, or the failure it was.
pub(crate) fn as_read(name: &str, v: Value) -> Result<Value, String> {
    let whole = is_whole(&v);
    match (wanted(), &v) {
        (true, Value::String(t)) => Ok(made(0, t, "")),
        (false, _) if whole => {
            let said = |k: &str| v[k].as_str().unwrap_or("").to_string();
            let (code, out, err) = (&v["code"], said("output"), said("errors"));
            if code == 0 || (code == 1 && err.trim().is_empty() && !out.trim().is_empty()) {
                return Ok(json!(out));
            }
            let why = [err, out].into_iter().find(|t| !t.trim().is_empty());
            Err(match why {
                Some(why) => format!("`{name}` ended with code {code}: {}", why.trim()),
                None => format!("`{name}` ended with code {code} and printed nothing"),
            })
        }
        _ => Ok(v),
    }
}

/// The variables a call gives. The engine's own mark is not one to set.
pub(crate) fn variables(args: &Value) -> Result<Vec<(String, String)>, String> {
    let given = args[ENV].as_object().into_iter().flatten();
    given
        .map(|(name, v)| {
            let mut letters = name.chars();
            let word = letters
                .next()
                .is_some_and(|c| c == '_' || c.is_ascii_alphabetic())
                && letters.all(|c| c == '_' || c.is_ascii_alphanumeric());
            let v = v.as_str().unwrap_or("");
            if !word {
                return Err(format!(
                    "`env` names a variable `{name}`: a name has letters, digits and `_`, and does not begin with a digit"
                ));
            }
            if name.starts_with("LEASH_CALL") {
                return Err(format!("`env` sets `{name}`, which the engine sets itself"));
            }
            if v.contains('\0') {
                return Err(format!("`env`: the value of `{name}` holds a zero byte"));
            }
            Ok((name.clone(), v.to_string()))
        })
        .collect()
}

/// Its standard input: what the call gives, or nothing at all.
pub(crate) fn opens(cmd: &mut Command, args: &Value) {
    cmd.stdin(match args[STDIN].is_string() {
        true => Stdio::piped(),
        false => Stdio::null(),
    });
}

/// What the call gives it is written beside the reading of what it prints:
/// a program may answer before it has read all, or end without reading it.
pub(crate) fn feed(child: &mut std::process::Child, args: &Value) {
    let Some(text) = args[STDIN].as_str().map(str::to_string) else {
        return;
    };
    if let Some(mut to) = child.stdin.take() {
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = to.write_all(text.as_bytes()).and_then(|_| to.flush());
        });
    }
}

/// The type, in a program that names it.
pub fn derive_types(file: &mut File) -> Vec<String> {
    if !file.asked.contains(REPLY) {
        return vec![];
    }
    if file.types.iter().any(|t| t.name == REPLY) {
        return vec![];
    }
    let field = |n: &str, t: Type| (n.to_string(), t);
    let doc = |n: &str, d: &str| (n.to_string(), d.to_string());
    file.types.push(TypeDecl {
        held: Default::default(),
        guards: vec![],
        from: None,
        name: REPLY.to_string(),
        params: vec![],
        labels: vec![],
        origin: None,
        fields: vec![
            field("code", Type::Int),
            field("output", Type::Text),
            field("errors", Type::Text),
        ],
        docs: vec![
            doc("code", "what it ended with: 0 is well"),
            doc("output", "what it printed"),
            doc("errors", "what it wrote on its error output"),
        ],
        choices: vec![],
        untrusted: vec![],
        variants: vec![],
        line: 0,
    });
    vec![]
}
