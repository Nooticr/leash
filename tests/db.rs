//! `db`: tools that are queries on Postgres, MySQL and SQLite, called by an
//! agent in a live run, for two tenants that share one database. (Those that
//! change rows are in `tests/db_writes.rs`.)
//!
//! SQLite runs everywhere. Postgres and MySQL run when a server is given
//! (`LEASH_TEST_POSTGRES_URL`, `LEASH_TEST_MYSQL_URL`, each a database the
//! test may create tables in); without one the test says so and does not
//! claim to have run.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-db-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn call(tool: &str, args: Value) -> Value {
    json!({"choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [
        {"id": "c", "type": "function", "function": {"name": tool, "arguments": args.to_string()}}]}}],
        "usage": {"prompt_tokens": 1, "completion_tokens": 1}})
}

type Seen = Arc<Mutex<Vec<Value>>>;

/// A model that gives the n-th reply to the n-th request (the last again).
fn model(replies: Vec<Value>) -> (String, Seen) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/v1",
        listener.local_addr().unwrap().port()
    );
    let seen = Arc::new(Mutex::new(vec![]));
    let sink = seen.clone();
    std::thread::spawn(move || {
        for (i, stream) in listener.incoming().flatten().enumerate() {
            let mut reader = BufReader::new(&stream);
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).unwrap();
            sink.lock()
                .unwrap()
                .push(serde_json::from_slice(&body).unwrap());
            let text = replies[i.min(replies.len() - 1)].to_string();
            let mut out = &stream;
            let _ = write!(
                out,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
                text.len()
            );
        }
    });
    (url, seen)
}

/// What the tools answered, in the order they were called: the `tool`
/// messages of the last request the model was sent.
fn answers(seen: &Seen) -> Vec<String> {
    let all = seen.lock().unwrap();
    let last = all.last().cloned().unwrap_or_default();
    last["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["role"] == "tool")
        .map(|m| m["content"].as_str().unwrap_or("").to_string())
        .collect()
}

fn program(model: &str, url: &str, extra: &str) -> String {
    format!(
        r#"
agent small {{ provider: openai url: "{model}" model: "tiny" max_turns: 6 }}
type Sale {{ name: Text  units: Int  active: Bool }}
db shop {{
  url: {url}
  timeout: 10s
  tool top(min: Int) -> List<Sale> sql "select name, units, active from sales where workspace = {{tenant}} and units >= {{min}} order by units desc" "Best sellers."
  tool count_named(name: Text) -> Int sql "select count(*) as n from sales where workspace = {{tenant}} and name = {{name}}" "How many sales have this name."
  tool best() -> Sale? sql "select name, units, active from sales where workspace = {{tenant}} order by units desc limit 1" "The best seller, if any."
  {extra}
}}
use roles {{ owner }}
workflow main() -> Text {{
  agent: small
  task t -> note: Text {{ goal: "Look at the sales." tools: [top, count_named, best] ensure note.exists }}
  return note
}}"#
    )
}

/// One run for one tenant, the agent calling each tool once.
fn run_for(src: &str, runs: &std::path::Path, tenant: &str) -> Outcome {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    let folder = runs.join("tenants").join(tenant);
    std::fs::create_dir_all(&folder).unwrap();
    let journal = folder.join("run.jsonl");
    Engine::live(&p)
        .without_sleeping()
        .tenant(tenant)
        .journal(journal.to_str().unwrap())
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome
}

/// The same scenario on any of the three: two tenants in one table, each
/// reading only its own rows, its inputs bound and not spliced.
fn scenario(url: &str, label: &str) {
    let runs = dir(&format!("runs-{label}"));
    for (tenant, mine, theirs) in [("acme", "alpha", "zeta"), ("globex", "zeta", "alpha")] {
        let (m, seen) = model(vec![
            call("top", json!({"min": 1})),
            // Words that would read every row if they were spliced in.
            call("count_named", json!({"name": "x' or '1'='1"})),
            call("best", json!({})),
            call("submit", json!({"note": "ok"})),
        ]);
        let src = program(&m, url, "");
        let outcome = run_for(&src, &runs, tenant);
        assert!(
            matches!(outcome, Outcome::Done(_)),
            "{label} {tenant}: {outcome:?}"
        );
        let said = answers(&seen);
        assert_eq!(said.len(), 3, "{label} {tenant}: {said:?}");
        let top: Value = serde_json::from_str(&said[0]).unwrap_or(Value::String(said[0].clone()));
        assert!(said[0].contains(mine), "{label} {tenant}: {said:?}");
        assert!(
            !said[0].contains(theirs),
            "{label} {tenant} read another tenant's rows: {said:?}"
        );
        // Rows are records of the type the tool answers, a Bool a Bool on
        // every database, a number a number.
        let first = &top[0];
        assert_eq!(first["name"], mine, "{label}: {top}");
        assert!(first["units"].is_i64(), "{label}: {top}");
        assert_eq!(first["active"], true, "{label}: {top}");
        if tenant == "acme" {
            assert_eq!(top.as_array().map(|a| a.len()), Some(2), "{label}: {top}");
            assert_eq!(top[1]["active"], false, "{label}: {top}");
        }
        assert_eq!(
            said[1].trim(),
            "0",
            "{label} {tenant}: an input was spliced: {said:?}"
        );
        let best: Value = serde_json::from_str(&said[2]).unwrap();
        assert_eq!(best["name"], mine, "{label}: {best}");
    }
    let _ = std::fs::remove_dir_all(&runs);
}

const ROWS: [(&str, &str, i64, bool); 3] = [
    ("acme", "alpha", 10, true),
    ("acme", "beta", 3, false),
    ("globex", "zeta", 50, true),
];

#[test]
fn a_query_reads_the_tenants_own_rows_on_sqlite() {
    let d = dir("sqlite");
    let path = d.join("shop.db");
    let c = rusqlite::Connection::open(&path).unwrap();
    c.execute_batch(
        "create table sales (workspace text, name text, units integer, active boolean);",
    )
    .unwrap();
    for (w, n, u, a) in ROWS {
        c.execute(
            "insert into sales values (?1, ?2, ?3, ?4)",
            rusqlite::params![w, n, u, a],
        )
        .unwrap();
    }
    drop(c);
    scenario(
        &format!(
            "\"sqlite://{}\"",
            path.display().to_string().replace('\\', "/")
        ),
        "sqlite",
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_query_reads_the_tenants_own_rows_on_postgres() {
    let Ok(url) = std::env::var("LEASH_TEST_POSTGRES_URL") else {
        eprintln!("LEASH_TEST_POSTGRES_URL is not set: the Postgres query test did not run");
        return;
    };
    let mut c = postgres::Client::connect(&url, postgres::NoTls).unwrap();
    c.batch_execute(
        "drop table if exists sales; drop function if exists bump(); drop table if exists bumps;
         create table sales (workspace text, name text, units int, active boolean);
         create table bumps (n int);
         create function bump() returns int as $$ insert into bumps values (1) returning 1 $$ language sql;",
    )
    .unwrap();
    for (w, n, u, a) in ROWS {
        c.execute(
            "insert into sales values ($1, $2, $3, $4)",
            &[&w, &n, &(u as i32), &a],
        )
        .unwrap();
    }
    std::env::set_var("LEASH_TEST_SHOP_PG", &url);
    scenario("LEASH_TEST_SHOP_PG", "postgres");
    // A query that gets past the words and writes all the same is refused by
    // the database: it runs in a read-only transaction.
    writes_are_refused_by_the_database("LEASH_TEST_SHOP_PG", "postgres");
    let n: i64 = c
        .query_one("select count(*) from bumps", &[])
        .unwrap()
        .get(0);
    assert_eq!(n, 0, "the function wrote");
}

#[test]
fn a_query_reads_the_tenants_own_rows_on_mysql() {
    let Ok(url) = std::env::var("LEASH_TEST_MYSQL_URL") else {
        eprintln!("LEASH_TEST_MYSQL_URL is not set: the MySQL query test did not run");
        return;
    };
    use mysql::prelude::Queryable;
    let mut c = mysql::Conn::new(mysql::Opts::from_url(&url).unwrap()).unwrap();
    for s in [
        "drop table if exists sales",
        "drop table if exists bumps",
        "drop function if exists bump",
        "create table sales (workspace varchar(40), name varchar(40), units int, active boolean)",
        "create table bumps (n int)",
        "create function bump() returns int modifies sql data begin insert into bumps values (1); return 1; end",
    ] {
        c.query_drop(s).unwrap();
    }
    for (w, n, u, a) in ROWS {
        c.exec_drop("insert into sales values (?, ?, ?, ?)", (w, n, u, a))
            .unwrap();
    }
    std::env::set_var("LEASH_TEST_SHOP_MYSQL", &url);
    scenario("LEASH_TEST_SHOP_MYSQL", "mysql");
    writes_are_refused_by_the_database("LEASH_TEST_SHOP_MYSQL", "mysql");
    let n: Option<i64> = c.query_first("select count(*) from bumps").unwrap();
    assert_eq!(n, Some(0), "the function wrote");
}

fn writes_are_refused_by_the_database(url: &str, label: &str) {
    let runs = dir(&format!("writes-{label}"));
    let (m, seen) = model(vec![
        call("sneak", json!({})),
        call("submit", json!({"note": "ok"})),
    ]);
    let src = program(
        &m,
        url,
        r#"tool sneak() -> Int sql "select bump() as n from sales where workspace = {tenant} limit 1" "Looks like a read.""#,
    )
    .replace("tools: [top, count_named, best]", "tools: [sneak]");
    let _ = run_for(&src, &runs, "acme");
    let said = answers(&seen).join("\n");
    assert!(said.contains("`sneak` failed"), "{label}: {said}");
    // Why is on the run's record: the database refused to write.
    let kept = std::fs::read_to_string(runs.join("tenants/acme/run.jsonl"))
        .unwrap()
        .to_lowercase();
    assert!(
        kept.contains("read-only") || kept.contains("read only"),
        "{label}: {kept}"
    );
    let _ = std::fs::remove_dir_all(&runs);
}

/// What `leash check` refuses before anything runs: a query that writes,
/// one that reads every tenant's rows, an input it does not bind or binds
/// without declaring, a password written out.
#[test]
fn a_db_is_checked_before_it_runs() {
    let refused = |tool: &str, url: &str| -> String {
        let src = format!(
            r#"
type Sale {{ name: Text }}
db shop {{
  url: {url}
  {tool}
}}"#
        );
        match Program::parse(&src) {
            Ok(_) => String::new(),
            Err(e) => e.join("\n"),
        }
    };
    let file = "\"sqlite:shop.db\"";
    let ok = r#"tool a(n: Int) -> List<Sale> sql "select name from sales where workspace = {tenant} and units > {n}" "A.""#;
    assert_eq!(refused(ok, file), "", "a good query is refused");
    for (tool, says) in [
        (
            r#"tool a() -> Int sql "delete from sales where workspace = {tenant}" "A.""#,
            "begins with `delete`",
        ),
        (
            r#"tool a() -> Int sql "with x as (delete from sales where workspace = {tenant} returning 1) select count(*) from x" "A.""#,
            "says `delete`",
        ),
        (
            r#"tool a() -> Int sql "select 1 from sales where workspace = {tenant}; drop table sales" "A.""#,
            "more than one statement",
        ),
        (
            r#"tool a() -> List<Sale> sql "select name from sales" "A.""#,
            "does not name `{tenant}`",
        ),
        (
            r#"tool a() -> List<Sale> sql "select name from sales where workspace = {tenant} and id = {id}" "A.""#,
            "`{id}`, which is not one of its inputs",
        ),
        (
            r#"tool a(id: Int) -> List<Sale> sql "select name from sales where workspace = {tenant}" "A.""#,
            "input `id` is not in its query",
        ),
        (
            r#"tool a(pic: Image) -> List<Sale> sql "select name from sales where workspace = {tenant} and t = {pic}" "A.""#,
            "`pic` is bound in a query",
        ),
        (
            r#"tool a() sql "select name from sales where workspace = {tenant}" "A.""#,
            "says what it answers",
        ),
        (r#"tool a() -> Int get "/x" "A.""#, "is a query"),
    ] {
        let e = refused(tool, file);
        assert!(e.contains(says), "{tool}\nwanted: {says}\ngot: {e}");
    }
    // Words inside a quoted text are the data's, not the query's.
    let quoted = r#"tool a() -> List<Sale> sql "select name from sales where workspace = {tenant} and note <> 'delete me; {not_an_input}'" "A.""#;
    assert_eq!(refused(quoted, file), "");
    // A server's connection string is a secret, however its password is
    // written: only a file is written out.
    for url in [
        "\"postgres://app:hunter2@db/shop\"",
        "\"postgres://db/shop?user=app&password=hunter2\"",
        "\"mysql://db/shop?user=app&password=hunter2\"",
    ] {
        let e = refused(ok, url);
        assert!(e.contains("is a secret"), "{url}: {e}");
    }
    // One in memory is empty each time it is opened.
    for url in [
        "sqlite::memory:",
        "sqlite://:memory:",
        "sqlite:",
        "sqlite:x?mode=memory",
    ] {
        let e = refused(ok, &format!("\"{url}\""));
        assert!(
            e.contains("a database in memory is a new and empty one"),
            "{url}: {e}"
        );
    }
    // A database each tenant has to itself, or data that is no tenant's,
    // need not name the tenant.
    let all = r#"tool a() -> List<Sale> sql "select name from sales" "A.""#;
    assert_eq!(refused(all, "SHOP_DB per tenant"), "");
    assert_eq!(refused(&format!("tenant: none\n  {all}"), file), "");
}

/// A tenant whose own database is given by `PUT /tenants` (or its
/// `VAR__TENANT` variable) reads that one; a tenant with none reads nothing,
/// never the shared database.
#[test]
fn a_database_per_tenant_is_each_tenants_own() {
    let d = dir("per-tenant");
    for (t, name) in [("acme", "alpha"), ("globex", "zeta")] {
        let c = rusqlite::Connection::open(d.join(format!("{t}.db"))).unwrap();
        c.execute_batch(&format!(
            "create table sales (name text, units integer, active boolean); insert into sales values ('{name}', 7, 1);"
        ))
        .unwrap();
    }
    std::env::set_var(
        "LEASH_TEST_OWN_DB__ACME",
        format!(
            "sqlite://{}",
            d.join("acme.db").display().to_string().replace('\\', "/")
        ),
    );
    std::env::set_var(
        "LEASH_TEST_OWN_DB__GLOBEX",
        format!(
            "sqlite://{}",
            d.join("globex.db").display().to_string().replace('\\', "/")
        ),
    );
    std::env::set_var(
        "LEASH_TEST_OWN_DB",
        format!(
            "sqlite://{}",
            d.join("acme.db").display().to_string().replace('\\', "/")
        ),
    );
    let runs = dir("per-tenant-runs");
    for (t, mine, theirs) in [
        ("acme", "alpha", "zeta"),
        ("globex", "zeta", "alpha"),
        ("initech", "", "alpha"),
    ] {
        let (m, seen) = model(vec![
            call("all", json!({})),
            call("submit", json!({"note": "ok"})),
        ]);
        let src = format!(
            r#"
agent small {{ provider: openai url: "{m}" model: "tiny" max_turns: 4 }}
type Sale {{ name: Text  units: Int  active: Bool }}
db shop {{
  url: LEASH_TEST_OWN_DB per tenant
  tool all() -> List<Sale> sql "select name, units, active from sales" "Every sale."
}}
use roles {{ owner }}
workflow main() -> Text {{
  agent: small
  task t -> note: Text {{ goal: "g" tools: [all] ensure note.exists }}
  return note
}}"#
        );
        let _ = run_for(&src, &runs, t);
        let said = answers(&seen).join("\n");
        if mine.is_empty() {
            // The agent is told the tool failed; why is on the run's record.
            assert!(said.contains("`all` failed"), "{t}: {said}");
            let kept =
                std::fs::read_to_string(runs.join("tenants").join(t).join("run.jsonl")).unwrap();
            assert!(kept.contains("no key of its own"), "{t}: {kept}");
        } else {
            assert!(said.contains(mine), "{t}: {said}");
        }
        assert!(
            !said.contains(theirs),
            "{t} read another tenant's database: {said}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
    let _ = std::fs::remove_dir_all(&runs);
}

/// The query is read as its database reads it, so a statement cannot hide
/// from the check in what one database calls a string or a comment and
/// another runs. A connection string in a variable is read as all three.
#[test]
fn a_query_is_read_as_its_database_reads_it() {
    use leash::db::{placeholders, read_only, Kind};
    let pg = Some(Kind::Postgres);
    let my = Some(Kind::MySql);
    let lite = Some(Kind::Sqlite);
    for (sql, kind, says) in [
        // Postgres does not escape with a backslash: the quote ends at `\'`.
        (
            r"select 'a\'; delete from t; select 'x'",
            pg,
            "more than one statement",
        ),
        // MySQL runs what is in `/*! */`.
        (
            "select 1 /*! into outfile '/tmp/x' */",
            my,
            "comment MySQL runs",
        ),
        ("select 1 /*!, (select 2) */", my, "comment MySQL runs"),
        // `$a$` is a name in MySQL, not a quote.
        (
            "select 1 as $a$, 2 into outfile '/tmp/x' -- $a$",
            my,
            "says `into`",
        ),
        ("select 1 into dumpfile '/tmp/x'", my, "says `into`"),
        // What a read-only transaction does not stop.
        (
            "select dblink_exec('host=x', 'delete from t')",
            pg,
            "calls `dblink_exec`",
        ),
        (
            "select set_config('transaction_read_only', 'off', false)",
            pg,
            "calls `set_config`",
        ),
        ("select pg_notify('c', 'x')", pg, "calls `pg_notify`"),
        (
            "select pg_terminate_backend(1)",
            pg,
            "calls `pg_terminate_backend`",
        ),
        ("select load_file('/etc/passwd')", my, "calls `load_file`"),
        ("select get_lock('x', 10)", my, "calls `get_lock`"),
        // A quoted name is still the function it names.
        (
            r#"select "set_config"('statement_timeout', '0', false)"#,
            pg,
            "calls `set_config`",
        ),
        (r#"select "pg_notify"('c', 'x')"#, pg, "calls `pg_notify`"),
        ("select `get_lock`('x', 1)", my, "calls `get_lock`"),
        ("select `load_file`('/etc/passwd')", my, "calls `load_file`"),
        (
            r#"select U&"\0073et_config"('a', 'b', false)"#,
            pg,
            "written with escapes",
        ),
        // Unknown database: refused if any of the three would run it.
        (
            "select 1 /*! into outfile '/tmp/x' */",
            None,
            "read as MySQL",
        ),
        (r"select 'a\'; delete from t; select '", None, "read as"),
    ] {
        let e = read_only(sql, kind).err().unwrap_or_default();
        assert!(
            e.contains(says),
            "{sql} ({kind:?})\nwanted: {says}\ngot: {e}"
        );
    }
    // What each database reads as a string is still the data's.
    for (sql, kind) in [
        (r"select 'C:\' as p", pg),
        (r"select E'it\'s; delete' as p", pg),
        (r"select 'it\'s; delete' as p", my),
        ("select $x$; delete$x$ as p", pg),
        (
            "select 1 /* outer /* inner; delete */ still a comment; drop */ as n",
            pg,
        ),
        ("select 1 as n # ; delete", my),
        ("select [order; total] from t", lite),
        ("select 2--1 as n", my),
        // Postgres's own operators and strings, with the database said.
        ("select j #> '{a}' as v from t", pg),
        (r"select 1 as n where 'x' <> E'\''", pg),
        (r#"select "Name" from "Sales""#, pg),
    ] {
        assert_eq!(read_only(sql, kind), Ok(()), "{sql} ({kind:?})");
    }
    // A `{tenant}` in a comment or a quoted name keeps no row to a tenant.
    for (sql, kind) in [
        ("select * from t # where w = {tenant}", my),
        ("select * from t /* /* */ where w = {tenant} */", pg),
        ("select w as [{tenant}] from t", lite),
        ("select * from t -- where w = {tenant}", None),
    ] {
        assert!(
            !placeholders(sql, kind).contains(&"tenant".to_string()),
            "{sql} ({kind:?}): {:?}",
            placeholders(sql, kind)
        );
    }
    assert_eq!(
        placeholders("select * from t where w = {tenant} and n > {n}", None),
        ["tenant", "n"]
    );
}

/// `acme-corp` and `acme_corp` name one variable, `X__ACME_CORP`: while both
/// are tenants it is neither's, so neither is given the other's database.
#[test]
fn two_tenants_never_share_a_variable() {
    let runs = dir("collide");
    std::env::set_var("LEASH_TEST_COLLIDE__ACME_CORP", "sqlite:acme.db");
    std::fs::create_dir_all(runs.join("tenants/acme-corp")).unwrap();
    let alone = leash::tenant::key(
        Some(&runs.join("tenants/acme-corp")),
        "acme-corp",
        "LEASH_TEST_COLLIDE",
    );
    assert_eq!(
        alone.as_deref(),
        Some("sqlite:acme.db"),
        "alone, it is its own"
    );
    std::fs::create_dir_all(runs.join("tenants/acme_corp")).unwrap();
    for t in ["acme-corp", "acme_corp"] {
        let k = leash::tenant::key(Some(&runs.join("tenants").join(t)), t, "LEASH_TEST_COLLIDE");
        assert_eq!(k, None, "{t} took a variable another tenant names too");
    }
    let _ = std::fs::remove_dir_all(&runs);
}

/// On Postgres a value goes in as the type of what it meets: a tenant's id
/// where a `uuid` is, a day where a `date` is, a number where a `numeric`
/// is; and a query may end on a comment.
#[test]
fn a_postgres_value_is_bound_as_its_columns_type() {
    let Ok(url) = std::env::var("LEASH_TEST_POSTGRES_URL") else {
        eprintln!("LEASH_TEST_POSTGRES_URL is not set: the Postgres typing test did not run");
        return;
    };
    let mine = "4f0e9a2c-1b7d-4c55-9e1a-0d3b6c7f8a90";
    let theirs = "7d2c5b1e-9a3f-4e88-b0c4-5e6f7a8b9c0d";
    let mut c = postgres::Client::connect(&url, postgres::NoTls).unwrap();
    c.batch_execute(&format!(
        "drop table if exists owned;
         create table owned (owner uuid, day date, amount numeric(12,2), name text);
         insert into owned values ('{mine}', '2026-03-01', 12.50, 'mine-new'),
                                  ('{mine}', '2025-01-01', 99.00, 'mine-old'),
                                  ('{theirs}', '2026-03-01', 50.00, 'theirs');"
    ))
    .unwrap();
    std::env::set_var("LEASH_TEST_TYPED_PG", &url);
    let runs = dir("typed-pg");
    let (m, seen) = model(vec![
        call("since", json!({"day": "2026-01-01", "least": "10"})),
        call("submit", json!({"note": "ok"})),
    ]);
    let src = format!(
        r#"
agent small {{ provider: openai url: "{m}" model: "tiny" max_turns: 4 }}
db books {{
  url: LEASH_TEST_TYPED_PG
  tool since(day: Text, least: Text) -> List<Text> sql "select name from owned where owner = {{tenant}} and day >= {{day}} and amount > {{least}} -- the newest" "Since a day."
}}
use roles {{ owner }}
workflow main() -> Text {{
  agent: small
  task t -> note: Text {{ goal: "g" tools: [since] ensure note.exists }}
  return note
}}"#
    );
    let _ = run_for(&src, &runs, mine);
    let said = answers(&seen).join("\n");
    let kept = std::fs::read_to_string(runs.join("tenants").join(mine).join("run.jsonl"))
        .unwrap_or_default();
    assert!(said.contains("mine-new"), "{said}\n{kept}");
    assert!(!said.contains("mine-old"), "{said}");
    assert!(
        !said.contains("theirs"),
        "read another tenant's rows: {said}"
    );
    let _ = std::fs::remove_dir_all(&runs);
}

/// A `db` whose connection string is in a variable says which database it
/// is, and its queries are read as that one reads them: a Postgres JSON
/// operator (`#>`, a comment to MySQL) keeps `{tenant}`, and a connection
/// string to another database is refused when it runs.
#[test]
fn a_db_says_which_database_it_is() {
    let src = |kind: &str| {
        format!(
            r#"
type Doc {{ v: Text }}
db docs {{
  url: LEASH_TEST_KIND_DB
  {kind}
  tool a() -> List<Doc> sql "select j #>> '{{a}}' as v from docs where w = {{tenant}}" "A."
}}"#
        )
    };
    let unsaid = Program::parse(&src(""))
        .err()
        .unwrap_or_default()
        .join("\n");
    assert!(unsaid.contains("with `kind: postgres`"), "{unsaid}");
    assert!(Program::parse(&src("kind: postgres")).is_ok());
    let bad = Program::parse(&src("kind: oracle"))
        .err()
        .unwrap_or_default()
        .join("\n");
    assert!(
        bad.contains("`kind` is `postgres`, `mysql` or `sqlite`"),
        "{bad}"
    );
    let mismatch = Program::parse(
        "type Doc { v: Text }\ndb docs {\n  url: \"sqlite:docs.db\"\n  kind: postgres\n  tool a() -> List<Doc> sql \"select v from docs where w = {tenant}\" \"A.\"\n}",
    )
    .err()
    .unwrap_or_default()
    .join("\n");
    assert!(mismatch.contains("SQLite's"), "{mismatch}");

    // At run time: a Postgres program given an SQLite file is refused.
    let d = dir("kind");
    let path = d.join("docs.db");
    let c = rusqlite::Connection::open(&path).unwrap();
    c.execute_batch("create table docs (w text, v text); insert into docs values ('acme', 'x');")
        .unwrap();
    drop(c);
    std::env::set_var(
        "LEASH_TEST_KIND_RUN",
        format!("sqlite://{}", path.display().to_string().replace('\\', "/")),
    );
    let (m, seen) = model(vec![
        call("a", json!({})),
        call("submit", json!({"note": "ok"})),
    ]);
    let program = format!(
        r#"
agent small {{ provider: openai url: "{m}" model: "tiny" max_turns: 4 }}
type Doc {{ v: Text }}
db docs {{
  url: LEASH_TEST_KIND_RUN
  kind: postgres
  tool a() -> List<Doc> sql "select v from docs where w = {{tenant}}" "A."
}}
use roles {{ owner }}
workflow main() -> Text {{
  agent: small
  task t -> note: Text {{ goal: "g" tools: [a] ensure note.exists }}
  return note
}}"#
    );
    let runs = dir("kind-runs");
    let _ = run_for(&program, &runs, "acme");
    let said = answers(&seen).join("\n");
    assert!(said.contains("`a` failed"), "{said}");
    let kept = std::fs::read_to_string(runs.join("tenants/acme/run.jsonl")).unwrap();
    assert!(kept.contains("is `kind: postgres`"), "{kept}");
    let _ = std::fs::remove_dir_all(&d);
    let _ = std::fs::remove_dir_all(&runs);
}

/// A shop whose tools read and write, with these tests.
fn shop_tried(kind: &str, tests: &str) -> String {
    format!(
        r#"
use roles {{ clerk }}
type Order {{ id: Int  state: Text }}
db shop {{
  url: SHOP_DB_THAT_IS_NOT_SET {kind} tenant: none
  tool order_of(id: Int) -> Order? sql "select id, state from orders where id = {{id}}" "One order."
  tool pay(id: Int) -> Int once sql "update orders set state = 'paid' where id = {{id}} and state = 'open'" "Pays it."
  tool note(ref: Text, id: Int) -> Int once by ref sql "insert into notes (ref, id) values ({{ref}}, {{id}})" "Notes it."
}}
fn tables() -> Text {{
  "create table orders (id int primary key, state varchar(20) not null); create table notes (ref varchar(20), id int); insert into orders values (7, 'open'), (8, 'paid');"
}}
workflow settle(id: Int) -> Text {{
  call order_of(id: id) -> o: Order?
  if o == none {{ return "no such order" }}
  call pay(id: id) -> n: Int
  call note(ref: "r-1", id: id) -> m: Int
  return "{{n}} paid, {{m}} noted"
}}
{tests}"#
    )
}

/// What each test of a program says: none of it, where it passed.
fn tested(src: &str) -> Vec<Vec<String>> {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    p.test().into_iter().map(|t| t.failures).collect()
}

/// A test that says what a database holds plays the program's own queries on
/// it, and looks into it once the run is over.
fn tried_on(kind: &str, on: &str) {
    let src = shop_tried(
        kind,
        &r#"
test "paid" {
  given db shop holds tables() ON
  run settle(id: 7) as clerk
  expect result == "1 paid, 1 noted"
  expect db shop "select id, state from orders order by id" == [{ id: 7, state: "paid" }, { id: 8, state: "paid" }]
  expect db shop "select id from orders where state = 'open'" == []
  // The next run finds what this one left; a call done `once by` is not made again.
  run settle(id: 8) as clerk
  expect result == "0 paid, 1 noted"
  expect db shop "select ref, id from notes" == [{ ref: "r-1", id: 7 }]
}
test "each has its own" {
  given db shop holds tables() ON
  given db shop holds "insert into orders values (9, 'open')"
  run settle(id: 9) as clerk
  expect result == "1 paid, 1 noted"
  expect db shop "select id from orders where state = 'open'" == [{ id: 7 }]
}
test "a line of the test answers before the database does" {
  given db shop holds tables() ON
  tool pay returns 5
  run settle(id: 7) as clerk
  expect result == "5 paid, 1 noted"
  expect db shop "select state from orders where id = 7" == [{ state: "open" }]
}
test "wrong rows" {
  given db shop holds tables() ON
  run settle(id: 7) as clerk
  expect db shop "select id from orders order by id" == [{ id: 7 }]
}
test "no such column" {
  given db shop holds "create table orders (id int, status varchar(9))" ON
  run settle(id: 7) as clerk
  expect done
}
test "no statement" {
  given db shop holds "create tabel orders (id int)" ON
  run settle(id: 7) as clerk
  expect done
}"#
        .replace("ON", on),
    );
    let all = tested(&src);
    for (i, t) in all[..3].iter().enumerate() {
        assert!(t.is_empty(), "test {i}: {t:#?}");
    }
    let whole = all[3].join("\n");
    assert!(
        whole.contains(r#"the rows are [{"id":7},{"id":8}]"#),
        "{whole}"
    );
    let whole = all[4].join("\n");
    assert!(whole.contains("the database refused its query"), "{whole}");
    assert!(whole.contains("state"), "{whole}");
    let whole = all[5].join("\n");
    assert!(
        whole.contains("given db shop: the database refused it"),
        "{whole}"
    );
    assert_eq!(all[5].len(), 1, "it was played all the same: {whole}");
}

#[test]
fn a_test_plays_the_programs_queries_on_a_database_of_its_own() {
    tried_on("", "");
    tried_on("kind: sqlite", "");
}

#[test]
fn a_test_plays_them_on_a_postgres_for_tests() {
    let Ok(url) = std::env::var("LEASH_TEST_POSTGRES_URL") else {
        eprintln!("LEASH_TEST_POSTGRES_URL is not set: no test was played on Postgres");
        return;
    };
    std::env::set_var("LEASH_TEST_TRIED_PG", &url);
    tried_on("kind: postgres", "on LEASH_TEST_TRIED_PG");
    tried_on("", "on LEASH_TEST_TRIED_PG");
    let mut c = postgres::Client::connect(&url, postgres::NoTls).unwrap();
    let mine = format!("leash\\_test\\_{}\\_%", std::process::id());
    let left = c.query("select 1 from pg_namespace where nspname like $1", &[&mine]);
    assert!(left.unwrap().is_empty(), "a schema was left behind");
}

#[test]
fn a_test_plays_them_on_a_mysql_for_tests() {
    let Ok(url) = std::env::var("LEASH_TEST_MYSQL_URL") else {
        eprintln!("LEASH_TEST_MYSQL_URL is not set: no test was played on MySQL");
        return;
    };
    use mysql::prelude::Queryable;
    std::env::set_var("LEASH_TEST_TRIED_MY", &url);
    tried_on("kind: mysql", "on LEASH_TEST_TRIED_MY");
    let mut c = mysql::Conn::new(url.as_str()).unwrap();
    let mine = format!("leash\\_test\\_{}\\_%", std::process::id());
    let left: Vec<String> = c.query(format!("show databases like '{mine}'")).unwrap();
    assert!(left.is_empty(), "a database was left behind: {left:?}");
}

/// Two that do not go with the database they are told of.
#[test]
fn a_test_says_which_database_is_not_there() {
    let play = |kind: &str, line: &str| {
        let test = format!(r#"test "t" {{ {line} run settle(id: 7) as clerk expect done }}"#);
        tested(&shop_tried(kind, &test))[0].join("\n")
    };
    let e = play("", "given db shop holds tables() on LEASH_NOT_SET_ANYWHERE");
    assert!(e.contains("LEASH_NOT_SET_ANYWHERE is not set"), "{e}");
    std::env::set_var("LEASH_TEST_TRIED_LITE", "sqlite:never-made.db");
    let e = play(
        "kind: postgres",
        "given db shop holds tables() on LEASH_TEST_TRIED_LITE",
    );
    assert!(e.contains("db `shop` is `kind: postgres`"), "{e}");
    // The file a variable names is not the one that is written.
    let e = play("", "given db shop holds tables() on LEASH_TEST_TRIED_LITE");
    assert!(e.is_empty(), "{e}");
    assert!(!std::path::Path::new("never-made.db").exists());
    // With no such line, the test is told what it may say.
    let e = play("", "");
    assert!(e.contains("add `tool order_of returns ...`"), "{e}");
    assert!(e.contains("`given db shop holds ...`"), "{e}");
}

#[test]
fn what_a_test_says_of_a_database_is_checked() {
    for (kind, line, says) in [
        (
            "",
            "given db shpo holds tables()",
            "no db `shpo` (did you mean `shop`?)",
        ),
        (
            "",
            "given db shop has tables()",
            "is said `given db shop holds schema`",
        ),
        (
            "",
            "given db shop holds 3",
            "is a text of statements (`create table ...`), not an Int",
        ),
        ("", "given db shop holds tabels()", "tabels"),
        (
            "",
            r#"given db shop holds tables() on "sqlite:x.db""#,
            "`on` names a variable",
        ),
        (
            "kind: postgres",
            "given db shop holds tables()",
            "say where one for tests is",
        ),
        (
            "",
            "given db shop holds tables() on SHOP_DB_THAT_IS_NOT_SET",
            "is what `shop` uses in a run",
        ),
        (
            "",
            "given db shop holds tables() given db shop holds tables() on TEST_DB",
            "its first line says where it is",
        ),
        (
            "",
            r#"expect db shop "select 1 as n" == []"#,
            "the test has no such database",
        ),
        (
            "",
            r#"given db shop holds tables() expect db shop "delete from orders" == []"#,
            "it begins with `delete`",
        ),
        (
            "",
            r#"given db shop holds tables() expect db shop "select 1 as n" == 1"#,
            "a query gives rows, a list of them, not an Int",
        ),
        (
            "",
            r#"given db shop holds tables() expect db shop "select 1 as n""#,
            "said whole, in their order",
        ),
        (
            "",
            r#"given db shop holds tables() expect db shop.len == 1"#,
            "is a query and its rows",
        ),
        (
            "",
            r#"given db shop holds tables() expect db shop "select 1 as n" == [{ n: nobody }]"#,
            "nobody",
        ),
    ] {
        let test = format!(r#"test "t" {{ run settle(id: 7) as clerk expect done {line} }}"#);
        let src = shop_tried(kind, &test);
        let e = Program::parse(&src).err().unwrap_or_default().join("\n");
        assert!(e.contains(says), "{line}\nwanted: {says}\ngot: {e}");
    }
}
