//! `db`: tools that are read-only queries on a Postgres, MySQL or SQLite
//! database.
//!
//! A query is the program's, written in its source: an agent chooses the tool
//! and its arguments, never the SQL. Its `{inputs}` are bound as parameters of
//! the statement, never spliced into its text, and `{tenant}` is the engine's
//! to give. A query reads, and that is held twice: here, before anything is
//! sent (one statement, a `select` or a `with`, no word that writes), and by
//! the database itself, which runs it in a read-only transaction (Postgres,
//! MySQL) or on a file opened read-only (SQLite).

use crate::ast::{ApiTool, File, Type};
use serde_json::{Map, Value};
use std::time::{Duration, Instant};

/// Past this many rows a query is refused, not cut: an agent reading a
/// thousand rows is a query that lacks a `limit`.
pub const MAX_ROWS: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Postgres,
    MySql,
    Sqlite,
}

/// Which database a connection string is for.
pub fn kind(dsn: &str) -> Result<Kind, String> {
    let scheme = dsn.split(':').next().unwrap_or("").to_ascii_lowercase();
    match scheme.as_str() {
        "postgres" | "postgresql" => Ok(Kind::Postgres),
        "mysql" | "mariadb" => Ok(Kind::MySql),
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
/// looked for). A brace inside a string or a comment is the query's own.
fn scan(sql: &str) -> (Vec<Piece>, String) {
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
    while i < chars.len() {
        let c = chars[i];
        // A quoted text, a quoted name: to its closing quote, doubled
        // quotes inside it kept.
        if c == '\'' || c == '"' || c == '`' {
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == c {
                    if chars.get(i + 1) == Some(&c) {
                        i += 2;
                        continue;
                    }
                    break;
                }
                if chars[i] == '\\' && c == '\'' {
                    i += 1;
                }
                i += 1;
            }
            i = (i + 1).min(chars.len());
            text.extend(&chars[start..i]);
            bare.push(' ');
            continue;
        }
        // Postgres's `$tag$ ... $tag$`.
        if c == '$' {
            let mut j = i + 1;
            while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_') {
                j += 1;
            }
            if j < chars.len() && chars[j] == '$' && (j == i + 1 || !chars[i + 1].is_ascii_digit())
            {
                let tag: String = chars[i..=j].iter().collect();
                let rest: String = chars[j + 1..].iter().collect();
                let end = rest
                    .find(&tag)
                    .map(|k| j + 1 + rest[..k].chars().count() + tag.chars().count());
                let end = end.unwrap_or(chars.len());
                text.extend(&chars[i..end]);
                bare.push(' ');
                i = end;
                continue;
            }
        }
        if c == '-' && chars.get(i + 1) == Some(&'-') {
            while i < chars.len() && chars[i] != '\n' {
                text.push(chars[i]);
                i += 1;
            }
            bare.push(' ');
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'*') {
            let start = i;
            i += 2;
            while i < chars.len() && !(chars[i] == '*' && chars.get(i + 1) == Some(&'/')) {
                i += 1;
            }
            i = (i + 2).min(chars.len());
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
    (pieces, bare)
}

/// The `{inputs}` a query names, in the order it names them.
pub fn placeholders(sql: &str) -> Vec<String> {
    scan(sql)
        .0
        .into_iter()
        .filter_map(|p| match p {
            Piece::Param(n) => Some(n),
            Piece::Text(_) => None,
        })
        .collect()
}

/// Words that only a statement that changes something holds, outside what
/// is quoted. `replace` and `set` are left out: they are also a function and
/// a word of `select`.
const WRITES: [&str; 11] = [
    "insert", "update", "delete", "merge", "create", "alter", "drop", "truncate", "grant",
    "revoke", "into",
];

/// Why a query is not one that only reads, if it is not.
pub fn read_only(sql: &str) -> Result<(), String> {
    let (_, bare) = scan(sql);
    let body = bare.trim().trim_end_matches(';').trim();
    if body.contains(';') {
        return Err("it holds more than one statement: a tool is one query".into());
    }
    let words: Vec<String> = body
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .map(|w| w.to_ascii_lowercase())
        .collect();
    match words.first().map(String::as_str) {
        Some("select" | "with" | "values") => {}
        Some(w) => {
            return Err(format!(
                "it begins with `{w}`: a query of a db reads, and begins with `select` or `with`"
            ))
        }
        None => return Err("it is empty".into()),
    }
    if let Some(w) = words.iter().find(|w| WRITES.contains(&w.as_str())) {
        return Err(format!(
            "it says `{w}`, which changes something: a query of a db only reads"
        ));
    }
    Ok(())
}

/// What a query is given at one place: a value, and the type it is bound as.
#[derive(Debug, Clone)]
enum Bound {
    Int(Option<i64>),
    Bool(Option<bool>),
    Text(Option<String>),
}

/// The types an input of a query may have: a value the database binds.
pub fn bindable(ty: &Type, f: &File) -> bool {
    match ty {
        Type::Text | Type::Int | Type::Bool | Type::Url => true,
        Type::Optional(t) => !matches!(**t, Type::Optional(_)) && bindable(t, f),
        Type::Named(n) => f
            .types
            .iter()
            .any(|t| &t.name == n && !t.choices.is_empty()),
        _ => false,
    }
}

fn bind(name: &str, ty: &Type, v: Option<&Value>, tool: &str) -> Result<Bound, String> {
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
        Type::Bool => Bound::Bool(match v {
            None => None,
            Some(v) => Some(
                v.as_bool()
                    .ok_or_else(|| format!("`{tool}`: `{name}` is true or false, not {v}"))?,
            ),
        }),
        _ => Bound::Text(v.map(crate::expr::text)),
    })
}

/// Runs one query and gives back what it answers, shaped as its output says:
/// a list of rows, one row, or one value.
#[allow(clippy::too_many_arguments)]
pub fn query(
    dsn: &str,
    root: Option<&std::path::Path>,
    tool: &ApiTool,
    args: &Value,
    tenant: &str,
    limit: Duration,
    f: &File,
) -> Result<Value, String> {
    let kind = kind(dsn)?;
    read_only(&tool.path).map_err(|m| format!("`{}`: its query is refused: {m}", tool.name))?;
    let (pieces, _) = scan(&tool.path);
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
                    bind(n, ty, args.get(n), &tool.name)?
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
                    Kind::Postgres => sql.push_str(&format!(
                        "(${}::{})",
                        k + 1,
                        match b {
                            Bound::Int(_) => "bigint",
                            Bound::Bool(_) => "boolean",
                            Bound::Text(_) => "text",
                        }
                    )),
                    Kind::MySql => sql.push('?'),
                    Kind::Sqlite => sql.push_str(&format!("?{}", k + 1)),
                }
            }
        }
    }
    let sql = sql.trim().trim_end_matches(';').to_string();
    let rows = match kind {
        Kind::Postgres => postgres(dsn, &sql, &values, limit),
        Kind::MySql => mysql(dsn, &sql, &each, limit),
        Kind::Sqlite => sqlite(dsn, root, &sql, &values, limit),
    }
    .map_err(|m| format!("`{}`: {m}", tool.name))?;
    if rows.len() > MAX_ROWS {
        return Err(format!(
            "`{}`: its query answers more than {MAX_ROWS} rows: give it a `limit`",
            tool.name
        ));
    }
    let out = tool
        .output
        .clone()
        .unwrap_or(Type::List(Box::new(Type::Text)));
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
    match ty {
        Type::Named(n) => f
            .types
            .iter()
            .find(|t| &t.name == n && t.choices.is_empty() && !t.fields.is_empty()),
        _ => None,
    }
}

fn row(r: Map<String, Value>, ty: &Type, f: &File) -> Result<Value, String> {
    let bare = match ty {
        Type::Optional(t) => &**t,
        t => t,
    };
    if let Some(decl) = record(bare, f) {
        let mut out = Map::new();
        for (k, v) in r {
            let v = match decl.fields.iter().find(|(n, _)| n == &k) {
                Some((_, t)) => fit(v, t),
                None => v,
            };
            out.insert(k, v);
        }
        return Ok(Value::Object(out));
    }
    if matches!(bare, Type::Map(_))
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
        ty,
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
        (Type::Text | Type::Url, Value::Number(n)) => Value::String(n.to_string()),
        (Type::Text | Type::Url, Value::Bool(b)) => Value::String(b.to_string()),
        (Type::List(t), Value::Array(a)) => {
            Value::Array(a.iter().cloned().map(|x| fit(x, t)).collect())
        }
        _ => v,
    }
}

/// What a database said, without the connection string (it holds a
/// password) wherever the driver repeats it.
fn said(e: impl std::fmt::Display, dsn: &str) -> String {
    let m = e.to_string();
    let m = if dsn.len() > 8 {
        m.replace(dsn, "<connection string>")
    } else {
        m
    };
    // Any other address with a name and a password in it, as a driver may
    // write one back.
    match regex::Regex::new(r"(?i)\b(postgres(?:ql)?|mysql|mariadb)://[^\s@/]*@") {
        Ok(re) => re.replace_all(&m, "$1://…@").to_string(),
        Err(_) => m,
    }
}

fn tls() -> Result<std::sync::Arc<rustls::ClientConfig>, String> {
    let mut roots = rustls::RootCertStore::empty();
    let native = rustls_native_certs::load_native_certs().unwrap_or_default();
    roots.add_parsable_certificates(native);
    if roots.is_empty() {
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    }
    #[allow(deprecated)] // the ring provider is the one `ureq` links
    let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("TLS: {e}"))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(std::sync::Arc::new(config))
}

fn postgres(
    dsn: &str,
    sql: &str,
    values: &[Bound],
    limit: Duration,
) -> Result<Vec<Map<String, Value>>, String> {
    use postgres::types::ToSql;
    let mut config: postgres::Config = dsn.parse().map_err(|e| {
        format!(
            "its connection string is not one Postgres reads: {}",
            said(e, dsn)
        )
    })?;
    config.connect_timeout(limit);
    let tls = tokio_postgres_rustls::MakeRustlsConnect::new((*tls()?).clone());
    let mut client = config
        .connect(tls)
        .map_err(|e| format!("the database could not be reached: {}", said(e, dsn)))?;
    // Postgres turns each row into JSON itself: its numbers, its dates, its
    // JSON columns, as it knows them. One row past the most is fetched, to
    // tell a full answer from one cut short.
    let wrapped = format!(
        "select coalesce(json_agg(q), '[]'::json)::text from (select * from ({sql}) as leash_rows limit {}) as q",
        MAX_ROWS + 1
    );
    let params: Vec<Box<dyn ToSql + Sync>> = values
        .iter()
        .map(|b| -> Box<dyn ToSql + Sync> {
            match b {
                Bound::Int(v) => Box::new(*v),
                Bound::Bool(v) => Box::new(*v),
                Bound::Text(v) => Box::new(v.clone()),
            }
        })
        .collect();
    let refs: Vec<&(dyn ToSql + Sync)> = params.iter().map(|p| p.as_ref()).collect();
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
    let row = tx.query_one(&wrapped, &refs).map_err(|e| {
        let detail = e
            .as_db_error()
            .map(|d| d.message().to_string())
            .unwrap_or_else(|| e.to_string());
        format!("the database refused its query: {}", said(detail, dsn))
    })?;
    let text: String = row.get(0);
    let _ = tx.rollback();
    let rows: Vec<Value> = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|r| match r {
            Value::Object(m) => m,
            other => Map::from_iter([("value".to_string(), other)]),
        })
        .collect())
}

fn mysql(
    dsn: &str,
    sql: &str,
    each: &[Bound],
    limit: Duration,
) -> Result<Vec<Map<String, Value>>, String> {
    use mysql::consts::ColumnType;
    use mysql::prelude::Queryable;
    let dsn_mysql = dsn.replacen("mariadb://", "mysql://", 1);
    let opts = mysql::Opts::from_url(&dsn_mysql).map_err(|e| {
        format!(
            "its connection string is not one MySQL reads: {}",
            said(e, dsn)
        )
    })?;
    let opts = mysql::OptsBuilder::from_opts(opts)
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
    let mut tx = conn
        .start_transaction(
            mysql::TxOpts::default().set_access_mode(Some(mysql::AccessMode::ReadOnly)),
        )
        .map_err(|e| said(e, dsn))?;
    let params: Vec<mysql::Value> = each
        .iter()
        .map(|b| match b {
            Bound::Int(Some(i)) => mysql::Value::Int(*i),
            Bound::Bool(Some(b)) => mysql::Value::Int(*b as i64),
            Bound::Text(Some(s)) => mysql::Value::Bytes(s.clone().into_bytes()),
            _ => mysql::Value::NULL,
        })
        .collect();
    let params = if params.is_empty() {
        mysql::Params::Empty
    } else {
        mysql::Params::Positional(params)
    };
    let result = tx
        .exec_iter(sql, params)
        .map_err(|e| format!("the database refused its query: {}", said(e, dsn)))?;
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
                mysql::Value::Float(x) => Value::from(x as f64),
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
    let _ = tx.rollback();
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

fn sqlite(
    dsn: &str,
    root: Option<&std::path::Path>,
    sql: &str,
    values: &[Bound],
    limit: Duration,
) -> Result<Vec<Map<String, Value>>, String> {
    use rusqlite::types::ValueRef;
    use rusqlite::OpenFlags;
    let path = sqlite_path(dsn, root);
    if !path.is_file() {
        return Err(format!("no database at {}", path.display()));
    }
    let mut conn = rusqlite::Connection::open_with_flags(
        &path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("{}: {e}", path.display()))?;
    conn.pragma_update(None, "query_only", true)
        .map_err(|e| e.to_string())?;
    let _ = conn.busy_timeout(limit);
    let deadline = Instant::now() + limit;
    // Without it a query has no time limit, so it does not run without it.
    conn.progress_handler(10_000, Some(move || Instant::now() > deadline))
        .map_err(|e| format!("the database's time limit could not be set: {e}"))?;
    let mut stmt = conn
        .prepare(sql)
        .map_err(|e| format!("the database refused its query: {e}"))?;
    if !stmt.readonly() {
        return Err("the database says its query writes: a query of a db only reads".into());
    }
    let params: Vec<rusqlite::types::Value> = values
        .iter()
        .map(|b| match b {
            Bound::Int(Some(i)) => rusqlite::types::Value::Integer(*i),
            Bound::Bool(Some(b)) => rusqlite::types::Value::Integer(*b as i64),
            Bound::Text(Some(s)) => rusqlite::types::Value::Text(s.clone()),
            _ => rusqlite::types::Value::Null,
        })
        .collect();
    let names: Vec<String> = stmt.column_names().map(|s| s.to_string()).collect();
    let mut q = stmt
        .query(rusqlite::params_from_iter(params))
        .map_err(|e| format!("the database refused its query: {e}"))?;
    let mut rows = vec![];
    while let Some(r) = q.next().map_err(|e| {
        if matches!(&e, rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::OperationInterrupted) {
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
        if rows.len() > MAX_ROWS {
            break;
        }
    }
    Ok(rows)
}
