//! `db`: tools that are statements on a Postgres, MySQL or SQLite database.
//!
//! A query is the program's, written in its source: an agent chooses the tool
//! and its arguments, never the SQL. Its `{inputs}` are bound as parameters of
//! the statement, never spliced into its text, and `{tenant}` is the engine's
//! to give. A query reads unless its tool is `once` or `acts` (then it changes
//! rows; for a `once`, the word that it did is kept with them, see `ONCE`).
//! That one reads is held twice: here, before anything is sent (one statement,
//! a `select` or a `with`, no word that writes), and by the database itself,
//! which runs it in a read-only transaction (Postgres, MySQL) or on a file
//! opened read-only (SQLite).

use crate::ast::{ApiTool, File, Type};
use crate::tls::Certs;
use serde_json::{json, Map, Value};
use std::time::{Duration, Instant};

mod safe;
pub mod tried;

/// Past this many rows a query is refused, not cut: an agent reading a
/// thousand rows is a query that lacks a `limit`.
pub const MAX_ROWS: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Postgres,
    MySql,
    Sqlite,
}

/// The database `kind:` names in a `db`.
pub fn kind_named(w: &str) -> Option<Kind> {
    match w {
        "postgres" => Some(Kind::Postgres),
        "mysql" => Some(Kind::MySql),
        "sqlite" => Some(Kind::Sqlite),
        _ => None,
    }
}

/// Whether an SQLite address names no file: `sqlite::memory:`, `file::memory:`,
/// `?mode=memory`, or nothing at all.
fn in_memory(dsn: &str) -> bool {
    let rest = dsn.split_once(':').map_or("", |(_, rest)| rest);
    let (file, how) = rest.split_once('?').unwrap_or((rest, ""));
    let file = file.trim_start_matches('/');
    file.is_empty() || file == ":memory:" || how.split('&').any(|p| p == "mode=memory")
}

/// Which database a connection string is for.
pub fn kind(dsn: &str) -> Result<Kind, String> {
    let scheme = dsn.split(':').next().unwrap_or("").to_ascii_lowercase();
    match scheme.as_str() {
        "postgres" | "postgresql" => Ok(Kind::Postgres),
        "mysql" | "mariadb" => Ok(Kind::MySql),
        "sqlite" | "file" if in_memory(dsn) => Err(
            "a database in memory is a new and empty one at each query: name a file (`sqlite:data/shop.db`)"
                .to_string(),
        ),
        "sqlite" | "file" => Ok(Kind::Sqlite),
        _ => Err(
            "its connection string starts with `postgres://`, `mysql://` or `sqlite:`".to_string(),
        ),
    }
}

/// A piece of a query: its text, or one of its `{inputs}`.
#[derive(Debug, PartialEq)]
enum Piece {
    Text(String),
    Param(String),
}

/// The query cut where its `{inputs}` are, and the same text with what is
/// quoted and what is a comment left out (where the words that write are
/// looked for). A brace inside a string, a quoted name or a comment is the
/// query's own.
///
/// It reads the query as its database does, since a scanner that reads a
/// quote or a comment otherwise is one a query can hide a statement from:
/// a backslash escapes only in MySQL's strings and Postgres's `E'...'`, a
/// `$tag$` quotes only in Postgres, comments nest only in Postgres, `#` and
/// `-- ` (with its space) begin a comment in MySQL, `[name]` is a name in
/// SQLite. MySQL runs what is in `/*! ... */`, so that is refused.
fn scan(sql: &str, kind: Kind) -> Result<(Vec<Piece>, String), String> {
    let chars: Vec<char> = sql.chars().collect();
    let mut pieces = vec![];
    let mut text = String::new();
    let mut bare = String::new();
    let mut i = 0;
    let flush = |text: &mut String, pieces: &mut Vec<Piece>| {
        if !text.is_empty() {
            pieces.push(Piece::Text(std::mem::take(text)));
        }
    };
    let word_before = |i: usize| i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_');
    while i < chars.len() {
        let c = chars[i];
        // A quoted text, a quoted name: to its closing quote, a doubled quote
        // inside it kept.
        let close = match (c, kind) {
            ('\'' | '"' | '`', _) => Some(c),
            ('[', Kind::Sqlite) => Some(']'),
            _ => None,
        };
        if let Some(close) = close {
            let backslash = c == '\''
                && match kind {
                    Kind::MySql => true,
                    Kind::Postgres => {
                        i > 0 && matches!(chars[i - 1], 'e' | 'E') && !word_before(i - 1)
                    }
                    Kind::Sqlite => false,
                }
                || c == '"' && kind == Kind::MySql;
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == close {
                    if close != ']' && chars.get(i + 1) == Some(&close) {
                        i += 2;
                        continue;
                    }
                    break;
                }
                if backslash && chars[i] == '\\' {
                    i += 1;
                }
                i += 1;
            }
            if i >= chars.len() {
                return Err(format!("a quote (`{c}`) is never closed"));
            }
            // A quoted name is still a name: `"set_config"(...)` calls the
            // function, so its words are looked at as the bare ones are. A
            // text (`'...'`, and `"..."` in MySQL) is the data's.
            let is_name = match c {
                '\'' => false,
                '"' => kind != Kind::MySql,
                _ => true,
            };
            if is_name {
                if kind == Kind::Postgres
                    && start >= 2
                    && chars[start - 1] == '&'
                    && matches!(chars[start - 2], 'u' | 'U')
                {
                    return Err(
                        "it holds a name written with escapes (`U&\"...\"`): write the name as it is"
                            .into(),
                    );
                }
                bare.push(' ');
                bare.extend(chars[start + 1..i].iter().map(|c| {
                    if c.is_alphanumeric() || *c == '_' {
                        *c
                    } else {
                        ' '
                    }
                }));
                bare.push(' ');
            } else {
                bare.push(' ');
            }
            i += 1;
            text.extend(&chars[start..i]);
            continue;
        }
        // Postgres's `$tag$ ... $tag$` (a `$1` is a parameter, not a tag).
        if c == '$' && kind == Kind::Postgres && !word_before(i) {
            let mut j = i + 1;
            while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_') {
                j += 1;
            }
            if j < chars.len() && chars[j] == '$' && (j == i + 1 || !chars[i + 1].is_ascii_digit())
            {
                let tag: String = chars[i..=j].iter().collect();
                let rest: String = chars[j + 1..].iter().collect();
                let Some(k) = rest.find(&tag) else {
                    return Err(format!("a quote (`{tag}`) is never closed"));
                };
                let end = j + 1 + rest[..k].chars().count() + tag.chars().count();
                text.extend(&chars[i..end]);
                bare.push(' ');
                i = end;
                continue;
            }
        }
        let line_comment = (c == '-'
            && chars.get(i + 1) == Some(&'-')
            && (kind != Kind::MySql
                || chars
                    .get(i + 2)
                    .is_none_or(|n| n.is_whitespace() || n.is_control())))
            || (c == '#' && kind == Kind::MySql);
        if line_comment {
            while i < chars.len() && chars[i] != '\n' {
                text.push(chars[i]);
                i += 1;
            }
            bare.push(' ');
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'*') {
            if kind == Kind::MySql && matches!(chars.get(i + 2), Some('!' | 'M')) {
                return Err(
                    "it holds a comment MySQL runs (`/*! ... */`): write what it says as SQL"
                        .into(),
                );
            }
            let start = i;
            let mut depth = 1;
            i += 2;
            while i < chars.len() && depth > 0 {
                if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    i += 2;
                } else if kind == Kind::Postgres
                    && chars[i] == '/'
                    && chars.get(i + 1) == Some(&'*')
                {
                    depth += 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if depth > 0 {
                return Err("a comment (`/*`) is never closed".into());
            }
            text.extend(&chars[start..i]);
            bare.push(' ');
            continue;
        }
        if c == '{' {
            let mut j = i + 1;
            while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
                j += 1;
            }
            if j > i + 1 && chars.get(j) == Some(&'}') && !chars[i + 1].is_ascii_digit() {
                flush(&mut text, &mut pieces);
                pieces.push(Piece::Param(chars[i + 1..j].iter().collect()));
                bare.push_str(" ? ");
                i = j + 1;
                continue;
            }
        }
        text.push(c);
        bare.push(c);
        i += 1;
    }
    flush(&mut text, &mut pieces);
    Ok((pieces, bare))
}

/// The databases a query may be for: the one its connection string says, or,
/// when that is in a variable `leash check` cannot read, all three, so that
/// what one of them would read otherwise is refused all the same.
fn kinds(kind: Option<Kind>) -> Vec<Kind> {
    match kind {
        Some(k) => vec![k],
        None => vec![Kind::Postgres, Kind::MySql, Kind::Sqlite],
    }
}

pub fn name(kind: Kind) -> &'static str {
    match kind {
        Kind::Postgres => "Postgres",
        Kind::MySql => "MySQL",
        Kind::Sqlite => "SQLite",
    }
}

/// The `{inputs}` a query names, in the order it names them: those every one
/// of its possible databases reads as an input (one that is a comment to one
/// of them is not named).
pub fn placeholders(sql: &str, kind: Option<Kind>) -> Vec<String> {
    let mut each = kinds(kind).into_iter().map(|k| {
        scan(sql, k)
            .map(|(p, _)| p)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|p| match p {
                Piece::Param(n) => Some(n),
                Piece::Text(_) => None,
            })
            .collect::<Vec<_>>()
    });
    let first = each.next().unwrap_or_default();
    each.fold(first, |acc, other| {
        if acc == other {
            acc
        } else {
            acc.into_iter().filter(|n| other.contains(n)).collect()
        }
    })
}

/// Words that only a statement that changes something holds, outside what
/// is quoted. `replace` and `set` are left out: they are also a function and
/// a word of `select`.
const WRITES: [&str; 13] = [
    "insert", "update", "delete", "merge", "create", "alter", "drop", "truncate", "grant",
    "revoke", "into", "outfile", "dumpfile",
];

/// Functions that change something, reach past the database or hold a lock,
/// which a read-only transaction does not stop (`dblink_exec` writes through a
/// connection of its own; a file a user with the right may write).
const ACTS: [&str; 33] = [
    "dblink",
    "dblink_exec",
    "dblink_connect",
    "dblink_connect_u",
    "dblink_send_query",
    "set_config",
    "pg_notify",
    "pg_terminate_backend",
    "pg_cancel_backend",
    "pg_reload_conf",
    "pg_rotate_logfile",
    "pg_switch_wal",
    "pg_create_restore_point",
    "pg_promote",
    "pg_read_file",
    "pg_read_binary_file",
    "pg_ls_dir",
    "pg_stat_file",
    "lo_import",
    "lo_export",
    "lo_unlink",
    "lo_create",
    "pg_advisory_lock",
    "pg_advisory_lock_shared",
    "pg_advisory_xact_lock",
    "pg_try_advisory_lock",
    "pg_try_advisory_xact_lock",
    "get_lock",
    "release_lock",
    "release_all_locks",
    "load_file",
    "sys_exec",
    "sys_eval",
];

/// Why a query is not one that only reads, if it is not. `kind`: its
/// database, or `None` when the connection string is not known yet (then it
/// is read as each of the three).
pub fn read_only(sql: &str, kind: Option<Kind>) -> Result<(), String> {
    as_each(sql, kind, read_only_as)
}

/// Why a query is not one statement that changes rows (`insert`, `update`,
/// `delete`) and nothing else, if it is not.
pub fn changes(sql: &str, kind: Option<Kind>) -> Result<(), String> {
    as_each(sql, kind, changes_as)
}

fn as_each(
    sql: &str,
    kind: Option<Kind>,
    one: fn(&str, Kind) -> Result<(), String>,
) -> Result<(), String> {
    let ks = kinds(kind);
    for k in &ks {
        one(sql, *k).map_err(|m| {
            if ks.len() > 1 {
                format!(
                    "{m} (read as {}: its connection string is in a variable, so the query is read as each database; say which with `kind: postgres`, `mysql` or `sqlite`)",
                    name(*k)
                )
            } else {
                m
            }
        })?;
    }
    Ok(())
}

/// The words of a query, outside what is quoted, each with how deep in
/// brackets it stands.
fn words_of(sql: &str, kind: Kind) -> Result<Vec<(String, usize)>, String> {
    let (_, bare) = scan(sql, kind)?;
    let body = bare.trim().trim_end_matches(';').trim();
    if body.contains(';') {
        return Err("it holds more than one statement: a tool is one query".into());
    }
    let mut words: Vec<(String, usize)> = vec![];
    let (mut word, mut depth) = (String::new(), 0usize);
    for c in body.chars().chain([' ']) {
        if c.is_ascii_alphanumeric() || c == '_' {
            word.push(c.to_ascii_lowercase());
            continue;
        }
        if !word.is_empty() {
            words.push((std::mem::take(&mut word), depth));
        }
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    Ok(words)
}

fn changes_as(sql: &str, kind: Kind) -> Result<(), String> {
    let words = words_of(sql, kind)?;
    let first = words.first().map(|(w, _)| w.as_str());
    match first {
        Some("insert" | "update" | "delete") => {}
        Some(w) => {
            return Err(format!(
                "it begins with `{w}`: one that `acts`, or is done `once`, changes rows, and begins with `insert`, `update` or `delete`"
            ))
        }
        None => return Err("it is empty".into()),
    }
    let rows = ["insert", "update", "delete", "into"];
    let other = |w: &&str| WRITES.contains(w) && !rows.contains(w);
    if let Some(w) = words.iter().map(|(w, _)| w.as_str()).find(other) {
        return Err(format!(
            "it says `{w}`: what a query of a db changes is rows, never the tables, the rights or the files of the database"
        ));
    }
    acts_beyond(&words, "a query of a db changes rows and nothing else")?;
    let whose = words.iter().any(|(w, depth)| w == "where" && *depth == 0);
    if let (Some(w @ ("update" | "delete")), false) = (first, whose) {
        return Err(format!(
            "it has no `where`, so it would {w} every row of the table: say which (`where id = {{id}}`), or that it is all of them (`where true`)"
        ));
    }
    Ok(())
}

fn acts_beyond(words: &[(String, usize)], rule: &str) -> Result<(), String> {
    match words.iter().find(|(w, _)| ACTS.contains(&w.as_str())) {
        Some((w, _)) => Err(format!(
            "it calls `{w}`, which acts beyond the rows of the database: {rule}"
        )),
        None => Ok(()),
    }
}

/// Whether a query that changes rows answers rows itself (`returning`).
pub fn returning(sql: &str, kind: Option<Kind>) -> bool {
    kinds(kind).into_iter().any(|k| {
        let words = words_of(sql, k).unwrap_or_default();
        words
            .iter()
            .any(|(w, depth)| w == "returning" && *depth == 0)
    })
}

fn read_only_as(sql: &str, kind: Kind) -> Result<(), String> {
    let words = words_of(sql, kind)?;
    let words: Vec<String> = words.into_iter().map(|(w, _)| w).collect();
    match words.first().map(String::as_str) {
        Some("select" | "with" | "values") => {}
        Some(w) => {
            return Err(format!(
                "it begins with `{w}`: a query of a db reads, and begins with `select` or `with`{}",
                match w {
                    "insert" | "update" | "delete" => ". One that changes rows says so before its `sql`: `once` (done once, whatever is tried again) or `acts`",
                    _ => "",
                }
            ))
        }
        None => return Err("it is empty".into()),
    }
    if let Some(w) = words.iter().find(|w| WRITES.contains(&w.as_str())) {
        return Err(format!(
            "it says `{w}`, which changes something: a query of a db only reads"
        ));
    }
    if let Some(w) = words.iter().find(|w| ACTS.contains(&w.as_str())) {
        return Err(format!(
            "it calls `{w}`, which acts beyond reading (a read-only transaction does not stop it): a query of a db only reads"
        ));
    }
    Ok(())
}

/// What a query is given at one place: a value, and the type it is bound as.
#[derive(Debug, Clone)]
enum Bound {
    Int(Option<i64>),
    Number(Option<crate::number::Num>),
    Bool(Option<bool>),
    Text(Option<String>),
}

/// The types an input of a query may have: a value the database binds.
pub fn bindable(ty: &Type, f: &File) -> bool {
    match f.under(ty) {
        Type::Text | Type::Int | Type::Number | Type::Bool | Type::Url | Type::Duration => true,
        Type::Optional(t) => !matches!(**t, Type::Optional(_)) && bindable(t, f),
        Type::Named(n) => f
            .types
            .iter()
            .any(|t| &t.name == n && (!t.choices.is_empty() || !t.fields.is_empty())),
        Type::Json | Type::List(_) | Type::Map(_) => true,
        _ => false,
    }
}

/// Whether an input goes into a query as its JSON: a list, a map, a record.
fn as_json(ty: &Type, f: &File) -> bool {
    match f.under(ty) {
        Type::Json | Type::List(_) | Type::Map(_) => true,
        t => record(t, f).is_some(),
    }
}

fn bind(name: &str, ty: &Type, v: Option<&Value>, tool: &str, f: &File) -> Result<Bound, String> {
    let (ty, optional) = match ty {
        Type::Optional(t) => (&**t, true),
        t => (t, false),
    };
    let v = v.filter(|v| !v.is_null());
    if v.is_none() && !optional {
        return Err(format!("`{tool}` needs `{name}`"));
    }
    Ok(match ty {
        Type::Int => Bound::Int(match v {
            None => None,
            Some(v) => Some(
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
                    .ok_or_else(|| format!("`{tool}`: `{name}` is a whole number, not {v}"))?,
            ),
        }),
        Type::Number => Bound::Number(match v {
            None => None,
            Some(v) => Some(
                crate::number::Num::read(v)
                    .ok()
                    .or_else(|| v.as_str().and_then(crate::number::Num::parse))
                    .ok_or_else(|| format!("`{tool}`: `{name}` is a number, not {v}"))?,
            ),
        }),
        Type::Bool => Bound::Bool(match v {
            None => None,
            Some(v) => Some(
                v.as_bool()
                    .ok_or_else(|| format!("`{tool}`: `{name}` is true or false, not {v}"))?,
            ),
        }),
        ty if as_json(ty, f) => Bound::Text(v.map(Value::to_string)),
        _ => Bound::Text(v.map(crate::expr::text)),
    })
}

/// What a query that changes rows gave: the rows it answers by itself
/// (`returning`), or how many it changed.
enum Changed {
    Rows(Vec<Map<String, Value>>),
    Count(u64),
}

impl Changed {
    /// As it is kept beside the key of a call done once.
    fn kept(&self) -> String {
        match self {
            Changed::Rows(r) => json!({ "rows": r }).to_string(),
            Changed::Count(n) => json!({ "changed": n }).to_string(),
        }
    }

    fn read(kept: &str) -> Result<Changed, String> {
        let v: Value = serde_json::from_str(kept).unwrap_or_default();
        if let Some(n) = v["changed"].as_u64() {
            return Ok(Changed::Count(n));
        }
        let rows = v["rows"].as_array().ok_or_else(|| {
            format!("this call was done before, and what it gave is not in `{ONCE}` any more")
        })?;
        Ok(Changed::Rows(
            rows.iter().filter_map(|r| r.as_object().cloned()).collect(),
        ))
    }
}

/// The table of the program's own database that says which calls were done:
/// written with what each one changes, both or neither.
const ONCE: &str = "leash_once";

/// How that table is made, where there is none.
fn once_table(kind: Kind) -> String {
    let (text, at, end) = match kind {
        Kind::Postgres => ("text", "timestamptz not null default now()", ""),
        Kind::MySql => (
            "longtext",
            "timestamp not null default current_timestamp",
            " engine=InnoDB",
        ),
        Kind::Sqlite => ("text", "text not null default current_timestamp", ""),
    };
    format!("create table if not exists {ONCE} (id varchar(64) primary key, tool varchar(255) not null, answer {text} not null, at {at}){end}")
}

/// A call that changes rows.
struct Change<'a> {
    /// The key it is done once under, and its tool.
    once: Option<(String, &'a str)>,
    returning: bool,
    limit: Duration,
    /// Whether what it gave is what the tool answers: asked before anything
    /// is kept, so what does not fit changes nothing.
    fits: &'a dyn Fn(&Changed) -> Result<(), String>,
}

/// The key a call done once is known by in the database: of its tenant, its
/// tool and the key that names it, so that two tenants of one database do not
/// take each other's.
fn once_id(tenant: &str, tool: &str, key: &str) -> String {
    crate::seen::sha256(format!("{tenant}\n{tool}\n{key}").as_bytes())
}

/// Runs one query and gives back what it answers, shaped as its output says:
/// a list of rows, one row, or one value. One that changes rows is given the
/// name of its tool and the key of the call.
#[allow(clippy::too_many_arguments)]
pub fn query(
    (dsn, certs): (&str, &Certs),
    root: Option<&std::path::Path>,
    tool: &ApiTool,
    args: &Value,
    tenant: &str,
    limit: Duration,
    f: &File,
    (full, key): (&str, &str),
) -> Result<Value, String> {
    let kind = kind(dsn)?;
    let acts = tool.acts || tool.once;
    if acts {
        changes(&tool.path, Some(kind))
    } else {
        read_only(&tool.path, Some(kind))
    }
    .map_err(|m| format!("`{}`: its query is refused: {m}", tool.name))?;
    let (pieces, _) = scan(&tool.path, kind)?;
    // Each input once, in the order first named: Postgres and SQLite number
    // them; MySQL takes one `?` for each place.
    let mut names: Vec<String> = vec![];
    let mut values: Vec<Bound> = vec![];
    let mut sql = String::new();
    let mut each: Vec<Bound> = vec![];
    for p in &pieces {
        match p {
            Piece::Text(t) => sql.push_str(t),
            Piece::Param(n) => {
                let b = if n == "tenant" && !tool.inputs.iter().any(|(i, _)| i == "tenant") {
                    Bound::Text(Some(tenant.to_string()))
                } else {
                    let ty = tool
                        .inputs
                        .iter()
                        .find(|(i, _)| i == n)
                        .map(|(_, t)| t)
                        .ok_or_else(|| {
                            format!("`{}`: `{{{n}}}` is not one of its inputs", tool.name)
                        })?;
                    bind(n, &f.bare(ty), args.get(n), &tool.name, f)?
                };
                let k = match names.iter().position(|m| m == n) {
                    Some(k) => k,
                    None => {
                        names.push(n.clone());
                        values.push(b.clone());
                        names.len() - 1
                    }
                };
                each.push(b.clone());
                match kind {
                    // Untyped: Postgres gives the parameter the type of what
                    // it meets (`workspace_id = {tenant}` a uuid), and
                    // `Loose` sends the value as that type.
                    Kind::Postgres => sql.push_str(&format!("${}", k + 1)),
                    Kind::MySql => sql.push('?'),
                    Kind::Sqlite => sql.push_str(&format!("?{}", k + 1)),
                }
            }
        }
    }
    let sql = sql.trim().trim_end_matches(';').to_string();
    let out = tool
        .output
        .clone()
        .unwrap_or(Type::List(Box::new(Type::Text)));
    if acts {
        let answer = |c: &Changed| {
            match c {
            Changed::Count(n) => Ok(Value::from(*n)),
            Changed::Rows(r) if r.len() > MAX_ROWS => Err(format!(
                "it answers more than {MAX_ROWS} rows: say how many it changed instead, with no `returning` and `-> Int`"
            )),
            Changed::Rows(r) => shape(r.clone(), &out, f),
        }
        };
        let how = Change {
            once: tool.once.then(|| (once_id(tenant, full, key), full)),
            returning: returning(&tool.path, Some(kind)),
            limit,
            fits: &|c| {
                answer(c)
                    .map(|_| ())
                    .map_err(|m| format!("{m}. Nothing was changed"))
            },
        };
        return match kind {
            Kind::Postgres => postgres_change((dsn, certs), &sql, &values, &how),
            Kind::MySql => mysql_change((dsn, certs), &sql, &each, &how),
            Kind::Sqlite => sqlite_change(dsn, root, &sql, &values, &how),
        }
        .and_then(|c| answer(&c))
        .map_err(|m| format!("`{}`: {m}", tool.name));
    }
    let rows = match kind {
        Kind::Postgres => postgres((dsn, certs), &sql, &values, limit),
        Kind::MySql => mysql((dsn, certs), &sql, &each, limit),
        Kind::Sqlite => sqlite(dsn, root, &sql, &values, limit),
    }
    .map_err(|m| format!("`{}`: {m}", tool.name))?;
    if rows.len() > MAX_ROWS {
        return Err(format!(
            "`{}`: its query answers more than {MAX_ROWS} rows: give it a `limit`",
            tool.name
        ));
    }
    shape(rows, &out, f).map_err(|m| format!("`{}`: {m}", tool.name))
}

/// The rows as the tool's output says: `List<T>` a list, `T` or `T?` one row
/// (or none), a value of one column when `T` is a value and not a record.
fn shape(rows: Vec<Map<String, Value>>, out: &Type, f: &File) -> Result<Value, String> {
    let (bare, optional) = match out {
        Type::Optional(t) => (&**t, true),
        t => (t, false),
    };
    if let Type::List(inner) = bare {
        return rows
            .into_iter()
            .map(|r| row(r, inner, f))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array);
    }
    match rows.len() {
        0 if optional => Ok(Value::Null),
        0 => Err(format!(
            "its query answers no row, and its output `{}` is one: make it `{}?`",
            crate::expr::type_name(out),
            crate::expr::type_name(out)
        )),
        1 => row(rows.into_iter().next().unwrap_or_default(), bare, f),
        n => Err(format!(
            "its query answers {n} rows, and its output `{}` holds one: make it a list or add `limit 1`",
            crate::expr::type_name(out)
        )),
    }
}

fn record<'a>(ty: &Type, f: &'a File) -> Option<&'a crate::ast::TypeDecl> {
    match f.under(ty) {
        Type::Named(n) => f
            .types
            .iter()
            .find(|t| &t.name == n && t.choices.is_empty() && !t.fields.is_empty()),
        _ => None,
    }
}

fn row(r: Map<String, Value>, ty: &Type, f: &File) -> Result<Value, String> {
    let bare = f.solid(ty);
    if let Some(decl) = record(bare, f) {
        let mut out = Map::new();
        for (k, v) in r {
            let v = match decl.fields.iter().find(|(n, _)| n == &k) {
                Some((_, t)) => fit(v, &f.bare(t)),
                None => v,
            };
            out.insert(k, v);
        }
        return Ok(Value::Object(out));
    }
    if matches!(bare, Type::Map(_) | Type::Json)
        || matches!(bare, Type::Named(_))
            && f.types
                .iter()
                .all(|t| !matches!(bare, Type::Named(n) if n == &t.name))
    {
        return Ok(Value::Object(r));
    }
    // A value: the row's one column.
    if r.len() != 1 {
        return Err(format!(
            "each row has {} columns, and `{}` is one value: select one column, or answer a record",
            r.len(),
            crate::expr::type_name(ty)
        ));
    }
    Ok(fit(
        r.into_iter().next().map(|(_, v)| v).unwrap_or(Value::Null),
        &f.bare(ty),
    ))
}

/// A value as the type it goes in: a 0 or 1 where a Bool is wanted (SQLite
/// and MySQL have none), a number where a Text is, a numeric text where an
/// Int is.
fn fit(v: Value, ty: &Type) -> Value {
    match (ty, &v) {
        (Type::Optional(t), _) => fit(v, t),
        (_, Value::Null) => v,
        (Type::Bool, Value::Number(n)) => match n.as_i64() {
            Some(0) => Value::Bool(false),
            Some(1) => Value::Bool(true),
            _ => v,
        },
        (Type::Int, Value::String(s)) => s.trim().parse::<i64>().map(Value::from).unwrap_or(v),
        (Type::Int, Value::Number(n)) if n.as_i64().is_none() => n
            .as_f64()
            .filter(|x| x.fract() == 0.0 && x.abs() < 9.0e15)
            .map(|x| Value::from(x as i64))
            .unwrap_or(v),
        (Type::Number, Value::String(s)) => crate::number::Num::parse(s).map_or(v, |n| n.value()),
        (Type::Number, Value::Number(n)) => crate::number::Num::of(n).map_or(v, |n| n.value()),
        (Type::Text | Type::Url, Value::Number(n)) => Value::String(crate::number::shown(n)),
        (Type::Text | Type::Url, Value::Bool(b)) => Value::String(b.to_string()),
        (Type::List(t), Value::Array(a)) => {
            Value::Array(a.iter().cloned().map(|x| fit(x, t)).collect())
        }
        // SQLite and MySQL hand their JSON columns over as texts, and none is
        // a text where the program says a record, a list or a map.
        (Type::Named(_) | Type::List(_) | Type::Map(_), Value::String(s))
            if s.trim_start().starts_with(['{', '[']) =>
        {
            match serde_json::from_str::<Value>(s) {
                Ok(read) => fit(read, ty),
                Err(_) => v,
            }
        }
        _ => v,
    }
}

/// What a database said, without the connection string (it holds a
/// password) wherever the driver repeats it, and with the causes it gives
/// below its first line: Postgres says only "db error" at the top.
fn said(e: impl std::error::Error, dsn: &str) -> String {
    let mut m = e.to_string();
    let mut cause = e.source();
    while let Some(c) = cause {
        let c_text = c.to_string();
        if !m.contains(&c_text) {
            m = format!("{m}: {c_text}");
        }
        cause = c.source();
    }
    mask(&m, dsn)
}

fn mask(m: &str, dsn: &str) -> String {
    let mut m = if dsn.len() > 8 {
        m.replace(dsn, "<connection string>")
    } else {
        m.to_string()
    };
    // Its password, wherever it is written back: `user:pass@` or
    // `password=pass`.
    // The address part ends at its first `/`, and the user's part at the
    // last `@` before it: a password may hold an `@`.
    let userinfo = dsn
        .split_once("://")
        .map(|(_, rest)| rest.split('/').next().unwrap_or(rest))
        .and_then(|host| host.rsplit_once('@'))
        .and_then(|(info, _)| info.split_once(':'))
        .map(|(_, pass)| pass.to_string());
    let param = take_param(dsn, "password").1;
    for pass in [userinfo, param].into_iter().flatten() {
        // As written, and as a driver writes it back: decoded.
        for form in [pass.clone(), percent_decoded(&pass)] {
            if form.len() >= 4 {
                m = m.replace(&form, "…");
            }
        }
    }
    // Any other address with a name and a password in it, as a driver may
    // write one back.
    let m = match regex::Regex::new(r"(?i)\b(postgres(?:ql)?|mysql|mariadb)://[^\s@/]*@") {
        Ok(re) => re.replace_all(&m, "$1://…@").to_string(),
        Err(_) => m,
    };
    match regex::Regex::new(r"(?i)\b(password|pass|pwd)=[^\s&]+") {
        Ok(re) => re.replace_all(&m, "$1=…").to_string(),
        Err(_) => m,
    }
}

pub(crate) fn percent_decoded(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A connection string without one of its settings, and that setting's
/// value: one the driver does not know (`sslrootcert` for Postgres, `ssl` for
/// MySQL), read here. Both forms: an address (`?a=1&b=2`) and Postgres's
/// `key=value key=value`.
fn take_param(dsn: &str, key: &str) -> (String, Option<String>) {
    if let Some((base, query)) = dsn.split_once('?') {
        let mut value = None;
        let rest: Vec<&str> = query
            .split('&')
            .filter(|kv| match kv.split_once('=') {
                Some((k, v)) if k == key => {
                    value = Some(v.to_string());
                    false
                }
                _ => true,
            })
            .collect();
        let dsn = if rest.is_empty() {
            base.to_string()
        } else {
            format!("{base}?{}", rest.join("&"))
        };
        return (dsn, value);
    }
    if dsn.contains("://") {
        return (dsn.to_string(), None);
    }
    let mut value = None;
    let rest: Vec<&str> = dsn
        .split_whitespace()
        .filter(|kv| match kv.split_once('=') {
            Some((k, v)) if k == key => {
                value = Some(v.to_string());
                false
            }
            _ => true,
        })
        .collect();
    (rest.join(" "), value)
}

/// A value bound in a Postgres query, sent as text for Postgres to read as
/// the type it gave the parameter: an id goes where a `uuid` is, a day where
/// a `date` is, a number where a `numeric` is, as Postgres parses them. Still
/// a parameter: the text is a value, never part of the statement.
#[derive(Debug)]
struct Loose(Bound);

impl postgres::types::ToSql for Loose {
    fn to_sql(
        &self,
        _ty: &postgres::types::Type,
        out: &mut bytes::BytesMut,
    ) -> Result<postgres::types::IsNull, Box<dyn std::error::Error + Sync + Send>> {
        use bytes::BufMut;
        let text = match &self.0 {
            Bound::Int(v) => v.map(|v| v.to_string()),
            Bound::Number(v) => v.map(|v| v.to_string()),
            Bound::Bool(v) => v.map(|v| v.to_string()),
            Bound::Text(v) => v.clone(),
        };
        match text {
            None => Ok(postgres::types::IsNull::Yes),
            Some(t) => {
                out.put_slice(t.as_bytes());
                Ok(postgres::types::IsNull::No)
            }
        }
    }

    fn accepts(_: &postgres::types::Type) -> bool {
        true
    }

    fn encode_format(&self, _ty: &postgres::types::Type) -> postgres::types::Format {
        postgres::types::Format::Text
    }

    postgres::types::to_sql_checked!();
}

fn postgres_at(dsn: &str, certs: &Certs, limit: Duration) -> Result<postgres::Client, String> {
    let (mut config, tls) = safe::postgres(dsn, certs)?;
    config.connect_timeout(limit);
    let tls = tokio_postgres_rustls::MakeRustlsConnect::new((*tls).clone());
    config
        .connect(tls)
        .map_err(|e| format!("the database could not be reached: {}", said(e, dsn)))
}

/// What Postgres says of a query it refused.
fn refused(e: postgres::Error, dsn: &str) -> String {
    let detail = e
        .as_db_error()
        .map(|d| d.message().to_string())
        .unwrap_or_else(|| e.to_string());
    format!("the database refused its query: {}", mask(&detail, dsn))
}

/// The rows Postgres wrote as JSON.
fn postgres_rows(text: &str) -> Result<Vec<Map<String, Value>>, String> {
    let rows: Vec<Value> = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let one = |r| match r {
        Value::Object(m) => m,
        other => Map::from_iter([("value".to_string(), other)]),
    };
    Ok(rows.into_iter().map(one).collect())
}

/// Whether this database has the word that the call of this key was done.
/// Only read: a database that was never written to has no table of them.
pub fn done(
    (dsn, certs): (&str, &Certs),
    root: Option<&std::path::Path>,
    tenant: &str,
    limit: Duration,
    (full, key): (&str, &str),
) -> Result<bool, String> {
    let id = once_id(tenant, full, key);
    match kind(dsn)? {
        Kind::Postgres => {
            let mut c = postgres_at(dsn, certs, limit)?;
            let q = format!("select to_regclass('{ONCE}') is not null");
            let there = c.query_one(&q, &[]).map_err(|e| said(e, dsn))?;
            if !there.get::<_, bool>(0) {
                return Ok(false);
            }
            let q = format!("select 1 from {ONCE} where id = $1");
            let row = c.query_opt(&q, &[&id]).map_err(|e| said(e, dsn))?;
            Ok(row.is_some())
        }
        Kind::MySql => {
            use mysql::prelude::Queryable;
            let mut c = mysql_at(dsn, certs, limit)?;
            let there: Option<u8> = c.query_first(mysql_has_once()).map_err(|e| said(e, dsn))?;
            if there.is_none() {
                return Ok(false);
            }
            let q = format!("select 1 from {ONCE} where id = ?");
            let row: Option<u8> = c.exec_first(q, (id,)).map_err(|e| said(e, dsn))?;
            Ok(row.is_some())
        }
        Kind::Sqlite => {
            let c = sqlite_at(dsn, root, limit, false)?;
            let count = |q: &str, v: &str| c.query_row(q, [v], |r| r.get::<_, i64>(0));
            let of = "select count(*) from sqlite_master where type = 'table' and name = ?1";
            if count(of, ONCE).map_err(|e| e.to_string())? == 0 {
                return Ok(false);
            }
            let q = format!("select count(*) from {ONCE} where id = ?1");
            Ok(count(&q, &id).map_err(|e| e.to_string())? > 0)
        }
    }
}

/// Asks MySQL whether the table is there.
fn mysql_has_once() -> String {
    format!("select 1 from information_schema.tables where table_schema = database() and table_name = '{ONCE}'")
}

fn no_once(kind: Kind, m: String) -> String {
    format!("the table that says which calls were done could not be made, which a tool done `once` needs: {m}. Make it yourself: {}", once_table(kind))
}

/// Changes rows, and writes down in the same transaction that this call did.
fn postgres_change(
    (dsn, certs): (&str, &Certs),
    sql: &str,
    values: &[Bound],
    how: &Change,
) -> Result<Changed, String> {
    use postgres::types::ToSql;
    let mut client = postgres_at(dsn, certs, how.limit)?;
    if how.once.is_some() {
        let there = |c: &mut postgres::Client| -> Result<bool, String> {
            let q = format!("select to_regclass('{ONCE}') is not null");
            let row = c.query_one(&q, &[]).map_err(|e| said(e, dsn))?;
            Ok(row.get(0))
        };
        if !there(&mut client)? {
            // Two that make it at once: one of them is refused, and it is
            // there all the same.
            let made = client.batch_execute(&once_table(Kind::Postgres));
            if let (Err(e), false) = (made, there(&mut client)?) {
                return Err(no_once(Kind::Postgres, refused(e, dsn)));
            }
        }
    }
    let mut tx = client
        .build_transaction()
        .read_only(false)
        .start()
        .map_err(|e| said(e, dsn))?;
    tx.batch_execute(&format!(
        "set local statement_timeout = {}",
        how.limit.as_millis()
    ))
    .map_err(|e| said(e, dsn))?;
    if let Some((id, tool)) = &how.once {
        // Waits for another that does the same just now.
        let mine = tx
            .execute(
                &format!("insert into {ONCE} (id, tool, answer) values ($1, $2, '') on conflict (id) do nothing"),
                &[id, tool],
            )
            .map_err(|e| refused(e, dsn))?;
        if mine == 0 {
            let row = tx
                .query_one(&format!("select answer from {ONCE} where id = $1"), &[id])
                .map_err(|e| refused(e, dsn))?;
            return Changed::read(row.get(0));
        }
    }
    let params: Vec<Loose> = values.iter().cloned().map(Loose).collect();
    let refs: Vec<&(dyn ToSql + Sync)> = params.iter().map(|p| p as &(dyn ToSql + Sync)).collect();
    let did = if how.returning {
        let wrapped = format!(
            "with leash_rows as (\n{sql}\n) select coalesce(json_agg(q), '[]'::json)::text from leash_rows as q"
        );
        let row = tx.query_one(&wrapped, &refs).map_err(|e| refused(e, dsn))?;
        Changed::Rows(postgres_rows(row.get(0))?)
    } else {
        Changed::Count(tx.execute(sql, &refs).map_err(|e| refused(e, dsn))?)
    };
    (how.fits)(&did)?;
    if let Some((id, _)) = &how.once {
        tx.execute(
            &format!("update {ONCE} set answer = $2 where id = $1"),
            &[id, &did.kept()],
        )
        .map_err(|e| refused(e, dsn))?;
    }
    tx.commit().map_err(|e| {
        format!(
            "the database did not say whether it kept the change: {}",
            said(e, dsn)
        )
    })?;
    Ok(did)
}

fn postgres(
    (dsn, certs): (&str, &Certs),
    sql: &str,
    values: &[Bound],
    limit: Duration,
) -> Result<Vec<Map<String, Value>>, String> {
    use postgres::types::ToSql;
    let mut client = postgres_at(dsn, certs, limit)?;
    // Postgres turns each row into JSON itself: its numbers, its dates, its
    // JSON columns, as it knows them. One row past the most is fetched, to
    // tell a full answer from one cut short.
    let wrapped = format!(
        "select coalesce(json_agg(q), '[]'::json)::text from (select * from (\n{sql}\n) as leash_rows limit {}) as q",
        MAX_ROWS + 1
    );
    let params: Vec<Loose> = values.iter().cloned().map(Loose).collect();
    let refs: Vec<&(dyn ToSql + Sync)> = params.iter().map(|p| p as &(dyn ToSql + Sync)).collect();
    let mut tx = client
        .build_transaction()
        .read_only(true)
        .start()
        .map_err(|e| said(e, dsn))?;
    tx.batch_execute(&format!(
        "set local statement_timeout = {}",
        limit.as_millis()
    ))
    .map_err(|e| said(e, dsn))?;
    let row = tx.query_one(&wrapped, &refs).map_err(|e| refused(e, dsn))?;
    let text: String = row.get(0);
    let _ = tx.rollback();
    postgres_rows(&text)
}

fn mysql_at(dsn: &str, certs: &Certs, limit: Duration) -> Result<mysql::Conn, String> {
    use mysql::prelude::Queryable;
    let (dsn_mysql, ssl) = take_param(&dsn.replacen("mariadb://", "mysql://", 1), "ssl");
    let off = ssl.as_deref() == Some("false");
    let ssl = match ssl.as_deref() {
        None | Some("false") => false,
        Some("true") => true,
        Some(v) => {
            return Err(format!(
                "`ssl={v}` in its connection string is `true` or `false`"
            ))
        }
    };
    let opts = mysql::Opts::from_url(&dsn_mysql).map_err(|e| {
        format!(
            "its connection string is not one MySQL reads: {}",
            said(e, dsn)
        )
    })?;
    // `ssl=true`: TLS with the machine's authorities; `root_cert_path=` (the
    // driver's own) adds one and asks for TLS too.
    let has_ssl = opts.get_ssl_opts().is_some();
    let block = safe::mysql(&opts.get_ip_or_hostname(), certs)?;
    if block.is_some() && (has_ssl || off) {
        return Err("its connection string says how its host is spoken to (`ssl`, `root_cert_path`), and so does a `tls` block of the program: one of them does".into());
    }
    let mut opts = mysql::OptsBuilder::from_opts(opts);
    if block.is_some() {
        opts = opts.ssl_opts(block);
    } else if ssl && !has_ssl {
        opts = opts.ssl_opts(Some(mysql::SslOpts::default()));
    }
    let opts = opts
        .tcp_connect_timeout(Some(limit))
        .read_timeout(Some(limit))
        .write_timeout(Some(limit));
    let mut conn = mysql::Conn::new(opts)
        .map_err(|e| format!("the database could not be reached: {}", said(e, dsn)))?;
    // MySQL's own limit on a statement; MariaDB names it otherwise, and
    // either one not knowing the other's is no reason to refuse.
    let _ = conn.query_drop(format!(
        "SET SESSION MAX_EXECUTION_TIME={}",
        limit.as_millis()
    ));
    let _ = conn.query_drop(format!(
        "SET SESSION max_statement_time={}",
        limit.as_secs_f64()
    ));
    // The query was read with a backslash escaping and `"` quoting a text,
    // as MySQL reads by default; a server set otherwise (`NO_BACKSLASH_ESCAPES`,
    // `ANSI_QUOTES`) would read another statement than the one checked.
    conn.query_drop(
        "SET SESSION sql_mode = REPLACE(REPLACE(@@SESSION.sql_mode, 'NO_BACKSLASH_ESCAPES', ''), 'ANSI_QUOTES', '')",
    )
    .map_err(|e| format!("the database's SQL mode could not be set: {}", said(e, dsn)))?;
    Ok(conn)
}

/// Changes rows, and writes down in the same transaction that this call did.
fn mysql_change(
    (dsn, certs): (&str, &Certs),
    sql: &str,
    each: &[Bound],
    how: &Change,
) -> Result<Changed, String> {
    use mysql::prelude::Queryable;
    let mut conn = mysql_at(dsn, certs, how.limit)?;
    let refused = |e: mysql::Error| format!("the database refused its query: {}", said(e, dsn));
    if how.once.is_some() {
        // Asked first: `if not exists` wants the right to make it all the same.
        let there: Option<u8> = conn.query_first(mysql_has_once()).map_err(refused)?;
        if there.is_none() {
            conn.query_drop(once_table(Kind::MySql))
                .map_err(|e| no_once(Kind::MySql, said(e, dsn)))?;
        }
    }
    let mut tx = conn
        .start_transaction(mysql::TxOpts::default())
        .map_err(|e| said(e, dsn))?;
    if let Some((id, tool)) = &how.once {
        // Waits for another that does the same just now.
        tx.exec_drop(
            format!("insert ignore into {ONCE} (id, tool, answer) values (?, ?, '')"),
            (id, tool),
        )
        .map_err(refused)?;
        if tx.affected_rows() == 0 {
            let kept: Option<String> = tx
                .exec_first(format!("select answer from {ONCE} where id = ?"), (id,))
                .map_err(refused)?;
            return Changed::read(&kept.unwrap_or_default());
        }
    }
    let did = {
        let result = tx.exec_iter(sql, mysql_params(each)).map_err(refused)?;
        match how.returning {
            true => Changed::Rows(mysql_rows(result, dsn)?),
            false => Changed::Count(result.affected_rows()),
        }
    };
    (how.fits)(&did)?;
    if let Some((id, _)) = &how.once {
        tx.exec_drop(
            format!("update {ONCE} set answer = ? where id = ?"),
            (did.kept(), id),
        )
        .map_err(refused)?;
    }
    tx.commit().map_err(|e| {
        format!(
            "the database did not say whether it kept the change: {}",
            said(e, dsn)
        )
    })?;
    Ok(did)
}

fn mysql_params(each: &[Bound]) -> mysql::Params {
    let params: Vec<mysql::Value> = each
        .iter()
        .map(|b| match b {
            Bound::Int(Some(i)) => mysql::Value::Int(*i),
            // As it is written: a decimal column compares it in decimal.
            Bound::Number(Some(n)) => mysql::Value::Bytes(n.to_string().into_bytes()),
            Bound::Bool(Some(b)) => mysql::Value::Int(*b as i64),
            Bound::Text(Some(s)) => mysql::Value::Bytes(s.clone().into_bytes()),
            _ => mysql::Value::NULL,
        })
        .collect();
    if params.is_empty() {
        mysql::Params::Empty
    } else {
        mysql::Params::Positional(params)
    }
}

fn mysql(
    (dsn, certs): (&str, &Certs),
    sql: &str,
    each: &[Bound],
    limit: Duration,
) -> Result<Vec<Map<String, Value>>, String> {
    use mysql::prelude::Queryable;
    let mut conn = mysql_at(dsn, certs, limit)?;
    let mut tx = conn
        .start_transaction(
            mysql::TxOpts::default().set_access_mode(Some(mysql::AccessMode::ReadOnly)),
        )
        .map_err(|e| said(e, dsn))?;
    let result = tx
        .exec_iter(sql, mysql_params(each))
        .map_err(|e| format!("the database refused its query: {}", said(e, dsn)))?;
    let rows = mysql_rows(result, dsn)?;
    let _ = tx.rollback();
    Ok(rows)
}

fn mysql_rows(
    result: mysql::QueryResult<'_, '_, '_, mysql::Binary>,
    dsn: &str,
) -> Result<Vec<Map<String, Value>>, String> {
    use mysql::consts::ColumnType;
    let mut rows = vec![];
    for r in result {
        let r = r.map_err(|e| said(e, dsn))?;
        let mut m = Map::new();
        let columns = r.columns();
        for (i, c) in columns.iter().enumerate() {
            let v = r.as_ref(i).cloned().unwrap_or(mysql::Value::NULL);
            let ty = c.column_type();
            let value = match v {
                mysql::Value::NULL => Value::Null,
                mysql::Value::Int(i) => Value::from(i),
                mysql::Value::UInt(u) => Value::from(u),
                // By its shortest writing: 0.87, not 0.8700000047683716.
                mysql::Value::Float(x) => Value::from(x.to_string().parse::<f64>().unwrap_or(0.0)),
                mysql::Value::Double(x) => Value::from(x),
                mysql::Value::Bytes(b) => {
                    let s = String::from_utf8_lossy(&b).to_string();
                    match ty {
                        ColumnType::MYSQL_TYPE_DECIMAL | ColumnType::MYSQL_TYPE_NEWDECIMAL => s
                            .parse::<i64>()
                            .map(Value::from)
                            .or_else(|_| s.parse::<f64>().map(Value::from))
                            .unwrap_or(Value::String(s)),
                        ColumnType::MYSQL_TYPE_JSON => {
                            serde_json::from_str(&s).unwrap_or(Value::String(s))
                        }
                        _ => Value::String(s),
                    }
                }
                mysql::Value::Date(y, mo, d, h, mi, s, us) => {
                    if ty == ColumnType::MYSQL_TYPE_DATE {
                        Value::String(format!("{y:04}-{mo:02}-{d:02}"))
                    } else if us > 0 {
                        Value::String(format!(
                            "{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}.{us:06}"
                        ))
                    } else {
                        Value::String(format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}"))
                    }
                }
                mysql::Value::Time(neg, days, h, mi, s, _) => Value::String(format!(
                    "{}{:02}:{mi:02}:{s:02}",
                    if neg { "-" } else { "" },
                    days * 24 + h as u32
                )),
            };
            m.insert(c.name_str().to_string(), value);
        }
        rows.push(m);
        if rows.len() > MAX_ROWS {
            break;
        }
    }
    Ok(rows)
}

/// Where an SQLite file is: `sqlite:data/shop.db` from the program's
/// directory, `sqlite:///var/data/shop.db` from the root of the machine.
fn sqlite_path(dsn: &str, root: Option<&std::path::Path>) -> std::path::PathBuf {
    let rest = dsn
        .strip_prefix("sqlite:")
        .or_else(|| dsn.strip_prefix("file:"))
        .unwrap_or(dsn);
    let rest = rest.strip_prefix("//").unwrap_or(rest);
    let rest = rest.split('?').next().unwrap_or(rest);
    let p = std::path::Path::new(rest);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        root.unwrap_or(std::path::Path::new(".")).join(p)
    }
}

fn sqlite_at(
    dsn: &str,
    root: Option<&std::path::Path>,
    limit: Duration,
    writes: bool,
) -> Result<rusqlite::Connection, String> {
    use rusqlite::OpenFlags;
    let path = sqlite_path(dsn, root);
    if !path.is_file() {
        return Err(format!("no database at {}", path.display()));
    }
    let how = match writes {
        true => OpenFlags::SQLITE_OPEN_READ_WRITE,
        false => OpenFlags::SQLITE_OPEN_READ_ONLY,
    };
    let mut conn =
        rusqlite::Connection::open_with_flags(&path, how | OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .map_err(|e| format!("{}: {e}", path.display()))?;
    if !writes {
        conn.pragma_update(None, "query_only", true)
            .map_err(|e| e.to_string())?;
    }
    let _ = conn.busy_timeout(limit);
    let deadline = Instant::now() + limit;
    // Without it a query has no time limit, so it does not run without it.
    conn.progress_handler(10_000, Some(move || Instant::now() > deadline))
        .map_err(|e| format!("the database's time limit could not be set: {e}"))?;
    Ok(conn)
}

/// Changes rows, and writes down in the same transaction that this call did.
fn sqlite_change(
    dsn: &str,
    root: Option<&std::path::Path>,
    sql: &str,
    values: &[Bound],
    how: &Change,
) -> Result<Changed, String> {
    let mut conn = sqlite_at(dsn, root, how.limit, true)?;
    let refused = |e: rusqlite::Error| match sqlite_late(&e) {
        true => format!("its query took longer than {}s", how.limit.as_secs()),
        false => format!("the database refused its query: {e}"),
    };
    // The write is taken at once: another that does the same waits.
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(refused)?;
    if let Some((id, tool)) = &how.once {
        tx.execute_batch(&once_table(Kind::Sqlite))
            .map_err(|e| no_once(Kind::Sqlite, e.to_string()))?;
        let mine = tx
            .execute(
                &format!("insert or ignore into {ONCE} (id, tool, answer) values (?1, ?2, '')"),
                [id.as_str(), tool],
            )
            .map_err(refused)?;
        if mine == 0 {
            let kept: String = tx
                .query_row(
                    &format!("select answer from {ONCE} where id = ?1"),
                    [id],
                    |r| r.get(0),
                )
                .map_err(refused)?;
            return Changed::read(&kept);
        }
    }
    let did = {
        let mut stmt = tx.prepare(sql).map_err(refused)?;
        match how.returning {
            true => Changed::Rows(sqlite_rows(&mut stmt, values, how.limit, usize::MAX)?),
            false => {
                let n = stmt
                    .execute(rusqlite::params_from_iter(sqlite_params(values)))
                    .map_err(refused)?;
                Changed::Count(n as u64)
            }
        }
    };
    (how.fits)(&did)?;
    if let Some((id, _)) = &how.once {
        tx.execute(
            &format!("update {ONCE} set answer = ?2 where id = ?1"),
            [id, &did.kept()],
        )
        .map_err(refused)?;
    }
    tx.commit().map_err(refused)?;
    Ok(did)
}

fn sqlite(
    dsn: &str,
    root: Option<&std::path::Path>,
    sql: &str,
    values: &[Bound],
    limit: Duration,
) -> Result<Vec<Map<String, Value>>, String> {
    let conn = sqlite_at(dsn, root, limit, false)?;
    let mut stmt = conn
        .prepare(sql)
        .map_err(|e| format!("the database refused its query: {e}"))?;
    if !stmt.readonly() {
        return Err("the database says its query writes: a query of a db only reads".into());
    }
    sqlite_rows(&mut stmt, values, limit, MAX_ROWS)
}

/// Whether a query was stopped by its time limit.
fn sqlite_late(e: &rusqlite::Error) -> bool {
    matches!(e, rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::OperationInterrupted)
}

fn sqlite_params(values: &[Bound]) -> Vec<rusqlite::types::Value> {
    values
        .iter()
        .map(|b| match b {
            Bound::Int(Some(i)) => rusqlite::types::Value::Integer(*i),
            Bound::Number(Some(n)) => match n.value() {
                Value::Number(n) if n.is_i64() => {
                    rusqlite::types::Value::Integer(n.as_i64().unwrap_or(0))
                }
                n => rusqlite::types::Value::Real(n.as_f64().unwrap_or(0.0)),
            },
            Bound::Bool(Some(b)) => rusqlite::types::Value::Integer(*b as i64),
            Bound::Text(Some(s)) => rusqlite::types::Value::Text(s.clone()),
            _ => rusqlite::types::Value::Null,
        })
        .collect()
}

/// The rows of a query, and one more than `most` where there are more.
fn sqlite_rows(
    stmt: &mut rusqlite::Statement<'_>,
    values: &[Bound],
    limit: Duration,
    most: usize,
) -> Result<Vec<Map<String, Value>>, String> {
    use rusqlite::types::ValueRef;
    let names: Vec<String> = stmt.column_names().map(|s| s.to_string()).collect();
    let mut q = stmt
        .query(rusqlite::params_from_iter(sqlite_params(values)))
        .map_err(|e| format!("the database refused its query: {e}"))?;
    let mut rows = vec![];
    while let Some(r) = q.next().map_err(|e| {
        if sqlite_late(&e) {
            format!("its query took longer than {}s", limit.as_secs())
        } else {
            e.to_string()
        }
    })? {
        let mut m = Map::new();
        for (i, n) in names.iter().enumerate() {
            let v = match r.get_ref(i).map_err(|e| e.to_string())? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(i) => Value::from(i),
                ValueRef::Real(x) => Value::from(x),
                ValueRef::Text(t) => Value::String(String::from_utf8_lossy(t).to_string()),
                ValueRef::Blob(b) => {
                    use base64::Engine;
                    Value::String(base64::engine::general_purpose::STANDARD.encode(b))
                }
            };
            m.insert(n.clone(), v);
        }
        rows.push(m);
        if rows.len() > most {
            break;
        }
    }
    Ok(rows)
}
