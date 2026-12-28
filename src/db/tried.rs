//! The database of a test: `given db shop holds schema`.
//!
//! A tool of a `db` is the program's own SQL, and a test that says what it
//! answers never plays it. A test that says what the database holds does: the
//! text makes the tables and puts rows in them, the tools' queries then run on
//! it as they do in a real run (`query`), and all of it is thrown away.
//!
//! With nothing more said it is SQLite's, in a file of the test's own.
//! `on TEST_DB` names a variable with a Postgres or a MySQL of tests: the test
//! has a schema (Postgres) or a database (MySQL) of its own there, made as it
//! begins and dropped as it ends, and nothing else of it is written to.

use super::{kind, mysql_at, postgres_at, refused, said, take_param, Kind};
use crate::ast::{File, GivenDb, TestDecl, TestStep};
use crate::tls::Certs;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// How long one text, or one look at the rows, may take.
const LIMIT: Duration = Duration::from_secs(60);

pub struct Tried {
    /// The connection string the program's queries are run with.
    pub dsn: String,
    certs: Certs,
    place: Place,
}

enum Place {
    /// The folder that holds SQLite's file.
    Folder(PathBuf),
    /// The connection string as it was given, and the schema made there.
    Schema(String, String),
    /// The same, with a database of MySQL.
    Base(String, String),
}

/// A name no other test has, on this machine or on another.
fn own_name() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let mut by_chance = [0u8; 6];
    let _ = getrandom::fill(&mut by_chance);
    let by_chance: String = by_chance.iter().map(|b| format!("{b:02x}")).collect();
    format!("leash_test_{}_{n}_{by_chance}", std::process::id())
}

/// The connection string, with the test's own schema as the only one looked
/// in: a table the text forgot to make is missing, not another's.
fn in_schema(dsn: &str, schema: &str) -> Result<String, String> {
    let own = format!("-c search_path={schema}");
    if !dsn.contains("://") {
        if dsn.split_whitespace().any(|w| w.starts_with("options=")) {
            return Err(
                "its connection string says `options`, which a test sets itself: leave it out"
                    .into(),
            );
        }
        return Ok(format!("{dsn} options='{own}'"));
    }
    let (rest, had) = take_param(dsn, "options");
    let own = own.replace(' ', "%20").replace('=', "%3D");
    let all = match had.filter(|h| !h.is_empty()) {
        Some(h) => format!("{h}%20{own}"),
        None => own,
    };
    let and = match rest.split_once('?') {
        None => "?",
        Some((_, "")) => "",
        Some(_) => "&",
    };
    Ok(format!("{rest}{and}options={all}"))
}

/// The connection string of another database on the same MySQL.
fn in_base(dsn: &str, base: &str) -> String {
    let from = dsn.find("://").map_or(0, |i| i + 3);
    let (head, rest) = dsn.split_at(from);
    let (rest, settings) = match rest.split_once('?') {
        Some((r, s)) => (r, format!("?{s}")),
        None => (rest, String::new()),
    };
    let host = rest.split('/').next().unwrap_or(rest);
    format!("{head}{host}/{base}{settings}")
}

/// A folder only this user reads.
fn folder(name: &str) -> Result<PathBuf, String> {
    let at = std::env::temp_dir().join(name.replace('_', "-"));
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut how = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut how, 0o700);
    how.create(&at)
        .map_err(|e| format!("cannot make a folder for its file: {e}"))?;
    Ok(at)
}

impl Tried {
    /// An empty database: SQLite's, or one on the server `on` leads to.
    pub fn new(on: Option<&str>, certs: &Certs) -> Result<Tried, String> {
        let name = own_name();
        let of = |dsn: String, place: Place| Tried {
            dsn,
            certs: certs.clone(),
            place,
        };
        let there = match on {
            None => Kind::Sqlite,
            Some(dsn) => kind(dsn)?,
        };
        match (there, on) {
            (Kind::Postgres, Some(dsn)) => {
                let own = in_schema(dsn, &name)?;
                postgres_at(dsn, certs, LIMIT)?
                    .batch_execute(&format!("create schema {name}"))
                    .map_err(|e| {
                        format!(
                            "a test makes a schema of its own there: {}",
                            refused(e, dsn)
                        )
                    })?;
                Ok(of(own, Place::Schema(dsn.to_string(), name)))
            }
            (Kind::MySql, Some(dsn)) => {
                use mysql::prelude::Queryable;
                mysql_at(dsn, certs, LIMIT)?
                    .query_drop(format!("create database {name}"))
                    .map_err(|e| {
                        format!(
                            "a test makes a database of its own there: the database refused it: {}",
                            said(e, dsn)
                        )
                    })?;
                Ok(of(in_base(dsn, &name), Place::Base(dsn.to_string(), name)))
            }
            // A file of its own, whatever file the variable names.
            _ => {
                let at = folder(&name)?;
                let file = at.join("test.db");
                let dsn = format!("sqlite:{}", file.display());
                let made = of(dsn, Place::Folder(at));
                std::fs::write(&file, "").map_err(|e| format!("cannot make its file: {e}"))?;
                Ok(made)
            }
        }
    }

    pub fn kind(&self) -> Kind {
        match self.place {
            Place::Folder(_) => Kind::Sqlite,
            Place::Schema(..) => Kind::Postgres,
            Place::Base(..) => Kind::MySql,
        }
    }

    /// Runs a text of statements: tables made, rows put in.
    pub fn put(&self, text: &str) -> Result<(), String> {
        let dsn = &self.dsn;
        match self.place {
            Place::Folder(_) => {
                use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
                let mut conn = super::sqlite_at(dsn, None, LIMIT, true)?;
                // It has the one file: a test writes nothing beside it.
                conn.authorizer(Some(|c: AuthContext<'_>| match c.action {
                    AuthAction::Attach { .. } => Authorization::Deny,
                    _ => Authorization::Allow,
                }))
                .map_err(|e| e.to_string())?;
                conn.execute_batch(text)
                    .map_err(|e| format!("the database refused it: {e}"))
            }
            Place::Schema(..) => postgres_at(dsn, &self.certs, LIMIT)?
                .batch_execute(text)
                .map_err(|e| refused(e, dsn).replace("its query", "it")),
            Place::Base(..) => {
                use mysql::prelude::Queryable;
                let not = |e: mysql::Error| format!("the database refused it: {}", said(e, dsn));
                let mut conn = mysql_at(dsn, &self.certs, LIMIT)?;
                // Each statement answers in turn, and any may be refused.
                let mut all = conn.query_iter(text).map_err(not)?;
                while let Some(one) = all.iter() {
                    for row in one {
                        row.map_err(not)?;
                    }
                }
                Ok(())
            }
        }
    }

    /// The rows a query of the test gives.
    pub fn rows(&self, sql: &str) -> Result<Value, String> {
        let kind = self.kind();
        super::read_only(sql, Some(kind))?;
        let sql = sql.trim().trim_end_matches(';');
        let dsn = self.dsn.as_str();
        let rows = match kind {
            Kind::Postgres => super::postgres((dsn, &self.certs), sql, &[], LIMIT),
            Kind::MySql => super::mysql((dsn, &self.certs), sql, &[], LIMIT),
            Kind::Sqlite => super::sqlite(dsn, None, sql, &[], LIMIT),
        }?;
        if rows.len() > super::MAX_ROWS {
            return Err(format!("it answers more than {} rows", super::MAX_ROWS));
        }
        Ok(rows.into_iter().map(Value::Object).collect())
    }
}

impl Drop for Tried {
    fn drop(&mut self) {
        match &self.place {
            Place::Folder(at) => {
                let _ = std::fs::remove_dir_all(at);
            }
            Place::Schema(dsn, name) => {
                if let Ok(mut c) = postgres_at(dsn, &self.certs, LIMIT) {
                    let _ = c.batch_execute(&format!("drop schema {name} cascade"));
                }
            }
            Place::Base(dsn, name) => {
                use mysql::prelude::Queryable;
                if let Ok(mut c) = mysql_at(dsn, &self.certs, LIMIT) {
                    let _ = c.query_drop(format!("drop database {name}"));
                }
            }
        }
    }
}

/// Every `given db` line for this database, of the test this play is of.
fn lines_of<'a>(f: &'a File, of: &dyn Fn(&TestDecl) -> bool, db: &str) -> Vec<&'a GivenDb> {
    let whole = f.tests.iter().filter(|t| t.plays().any(of));
    whole
        .flat_map(|t| t.plays())
        .flat_map(|t| &t.steps)
        .filter_map(|s| match s {
            TestStep::GivenDb(d) if d.db == db => Some(d),
            _ => None,
        })
        .collect()
}

/// Why no database of the program has this name.
fn unknown(f: &File, db: &str) -> String {
    let all = f.tools.iter().filter(|e| e.db).map(|e| e.name.as_str());
    match f.tools.iter().any(|e| e.name == db) {
        true => format!("`{db}` is no `db`: what its tools answer is said with `tool ... returns`"),
        false => format!("no db `{db}`{}", crate::check::near(db, all)),
    }
}

/// What is wrong with a `given db` line, before it is played.
pub fn given_wrong(f: &File, d: &GivenDb) -> Vec<String> {
    let name = &d.db;
    let Some(ep) = f.tools.iter().find(|e| e.db && e.name == *name) else {
        return vec![format!("`given db {name} holds ...`: {}", unknown(f, name))];
    };
    // The program's own are for its runs: a test is never played there.
    if let Some(v) = &d.on {
        let own = |e: &&crate::ast::Endpoint| e.key.as_ref() == Some(v);
        if let Some(e) = f.tools.iter().find(own) {
            return vec![format!(
                "`given db {name} holds ... on {v}`: {v} is what `{}` uses in a run: name a variable of its own, with the connection string of a database for tests",
                e.name
            )];
        }
    }
    let here = |t: &TestDecl| {
        let its = |s: &TestStep| matches!(s, TestStep::GivenDb(o) if std::ptr::eq(o, d));
        t.steps.iter().any(its)
    };
    let all = lines_of(f, &here, name);
    let first = all.first().copied().unwrap_or(d);
    if !std::ptr::eq(first, d) {
        return match d.on.is_some() && d.on != first.on {
            true => vec![format!(
                "`given db {name} holds ... on {}`: the test has filled `{name}` before, and its first line says where it is",
                d.on.as_deref().unwrap_or("")
            )],
            false => vec![],
        };
    }
    match ep.db_kind.as_deref() {
        Some(kind @ ("postgres" | "mysql")) if d.on.is_none() => vec![format!(
            "`given db {name} holds ...`: `{name}` is `kind: {kind}`, and a test has only SQLite of its own: say where one for tests is, `given db {name} holds ... on TEST_DB`, a variable with its connection string"
        )],
        _ => vec![],
    }
}

/// What is wrong with `expect db shop "select ..." == [...]`.
pub fn looked_wrong(f: &File, test: &TestDecl, db: &str, sql: &str) -> Vec<String> {
    let Some(ep) = f.tools.iter().find(|e| e.db && e.name == db) else {
        return vec![format!("`expect db {db} ...`: {}", unknown(f, db))];
    };
    let lines = lines_of(f, &|t| std::ptr::eq(t, test), db);
    if lines.is_empty() {
        return vec![format!(
            "`expect db {db} ...`: the test has no such database: `given db {db} holds ...` says what it held before the run"
        )];
    }
    // Read as the database it is; one said by a variable is any of them.
    let kind = match (
        ep.db_kind.as_deref().and_then(super::kind_named),
        &lines[0].on,
    ) {
        (Some(k), _) => Some(k),
        (None, None) => Some(Kind::Sqlite),
        (None, Some(_)) => None,
    };
    let wrong = super::read_only(sql, kind).err();
    wrong
        .map(|m| format!("`expect db {db} ...`: {m}"))
        .into_iter()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_connection_string_leads_to_the_tests_own_place() {
        let s = |d: &str| in_schema(d, "t1").unwrap();
        assert_eq!(
            s("postgres://u:p@h/db"),
            "postgres://u:p@h/db?options=-c%20search_path%3Dt1"
        );
        assert_eq!(
            s("postgres://u:p@h/db?sslmode=require&options=endpoint%3Dx"),
            "postgres://u:p@h/db?sslmode=require&options=endpoint%3Dx%20-c%20search_path%3Dt1"
        );
        assert_eq!(
            s("host=h user=u"),
            "host=h user=u options='-c search_path=t1'"
        );
        assert!(in_schema("host=h options=x", "t1").is_err());
        assert_eq!(
            in_base("mysql://u:p@h:3306/shop?ssl=true", "t1"),
            "mysql://u:p@h:3306/t1?ssl=true"
        );
        assert_eq!(in_base("mysql://u:p@h", "t1"), "mysql://u:p@h/t1");
    }

    #[test]
    fn a_file_of_its_own_is_filled_read_and_taken_away() {
        let certs = Certs::of(&crate::ast::File::default());
        let db = Tried::new(None, &certs).unwrap();
        db.put(
            "create table t (id integer, name text); insert into t values (1, 'a;b'), (2, null);",
        )
        .unwrap();
        let rows = db.rows("select id, name from t order by id;").unwrap();
        assert_eq!(
            rows,
            serde_json::json!([{ "id": 1, "name": "a;b" }, { "id": 2, "name": null }])
        );
        assert!(db
            .put("insert into nowhere values (1)")
            .unwrap_err()
            .contains("nowhere"));
        assert!(db.rows("delete from t").is_err());
        let Place::Folder(at) = &db.place else {
            panic!("not a file")
        };
        let at = at.clone();
        // Nothing is written beside it.
        let beside = at.with_extension("other");
        for how in ["attach", "vacuum into"] {
            let end = if how == "attach" {
                " as o; create table o.t (id)"
            } else {
                ""
            };
            let text = format!("{how} '{}'{end}", beside.display());
            assert!(db.put(&text).is_err(), "{how}");
            assert!(!beside.exists(), "{how}");
        }
        assert!(at.exists());
        drop(db);
        assert!(!at.exists());
    }
}
