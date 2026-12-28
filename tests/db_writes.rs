//! A `db` tool that changes rows: `acts`, or `once`, where the change and the
//! word that it was made are kept together or not at all.
//!
//! SQLite runs everywhere. Postgres and MySQL run when a server is given
//! (`LEASH_TEST_POSTGRES_URL`, `LEASH_TEST_MYSQL_URL`); without one the test
//! says so and does not claim to have run.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-dbw-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A shop whose tools write, on the database `url` names. `answers`: how a
/// user added is given back, which MySQL cannot say by itself.
fn shop(url: &str, answers: bool) -> String {
    let (gives, back) = match answers {
        true => ("User", " returning id, name"),
        false => ("Int", ""),
    };
    format!(
        r#"
use roles {{ owner }}
type User {{ id: Int  name: Text }}
db shop {{
  url: {url}
  tool add(name: Text, note: Text?) -> {gives} once sql "insert into users (tenant, name, note) values ({{tenant}}, {{name}}, {{note}}){back}" "Adds a user."
  tool credit(by: Number) -> Int acts sql "update users set credit = credit + {{by}} where tenant = {{tenant}}" "Adds to what each has."
  tool pay(ref: Text, amount: Int) -> Int once by ref sql "insert into payments (tenant, ref, amount) values ({{tenant}}, {{ref}}, {{amount}})" "Writes a payment down."
  tool one(name: Text) -> Int once sql "update users set nowhere = {{name}} where tenant = {{tenant}}" "Fails: there is no such column."
  tool users() -> List<Text> sql "select name from users where tenant = {{tenant}} order by id" "Who there is."
}}
main(name: Text) -> Json {{
  call add(name: name, note: none) -> added: {gives}
  call credit(by: 2.5) -> n: Int
  call users() -> all: List<Text>
  return {{ added: added, changed: n, all: all }}
}}
workflow paid() -> Int {{ call pay(ref: "A-17", amount: 5) -> n: Int  return n }}
workflow wrong() -> Text {{ r = try {{ call one(name: "x") -> n: Int  yield "{{n}}" }} on fail {{ skip }}  return r ?? work(r).failed ?? "" }}
"#
    )
}

fn play(src: &str, runs: &Path, tenant: &str, workflow: &str, inputs: &Value) -> Value {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    let folder = runs.join("tenants").join(tenant);
    std::fs::create_dir_all(&folder).unwrap();
    // Each its own run, but for one that is played again.
    let name = |i: usize| folder.join(format!("{workflow}-{i}.jsonl"));
    let journal = match workflow {
        "main" => folder.join("main.jsonl"),
        _ => (0..).map(name).find(|j| !j.exists()).unwrap(),
    };
    let run = Engine::live(&p)
        .without_sleeping()
        .tenant(tenant)
        .journal(journal.to_str().unwrap())
        .board(leash::board::FileBoard(folder.join("board.json")))
        .run(Some(workflow), inputs, &json!({}), "owner")
        .unwrap();
    match run.outcome {
        Outcome::Done(v) => v,
        other => panic!("{tenant}: {other:?}"),
    }
}

/// The same on any of the three. `ask` puts one statement to the database,
/// by itself, and gives its number.
fn scenario(url: &str, label: &str, answers: bool, ask: &dyn Fn(&str) -> i64) {
    let count = |table: &str| ask(&format!("select count(*) from {table}"));
    let src = shop(url, answers);
    let runs = dir(label);
    // What is written is the value, whatever is in it, of the run's tenant.
    let name = "O'Brien\"; drop table users; --\\";
    let got = play(&src, &runs, "acme", "main", &json!({ "name": name }));
    assert_eq!(got["all"], json!([name]), "{label}: {got}");
    assert_eq!(got["changed"], 1, "{label}: {got}");
    match answers {
        true => assert_eq!(got["added"], json!({"id": 1, "name": name}), "{label}"),
        false => assert_eq!(got["added"], 1, "{label}"),
    }
    let got = play(&src, &runs, "globex", "main", &json!({"name": "Zoe"}));
    assert_eq!(got["all"], json!(["Zoe"]), "{label}: another's rows");
    assert_eq!(got["changed"], 1, "{label}: another's rows were changed");

    // The process dies after the database kept the row, and before the
    // journal did: the call is made again, and gives what it gave.
    let journal = runs.join("tenants/acme/main.jsonl");
    let kept = std::fs::read_to_string(&journal).unwrap();
    let cut = kept.lines().position(|l| l.contains("\"tool.returned\""));
    let left: Vec<&str> = kept.lines().take(cut.unwrap()).collect();
    let left = left.join("\n") + "\n";
    std::fs::write(&journal, &left).unwrap();
    let again = play(&src, &runs, "acme", "main", &json!({ "name": name }));
    assert_eq!(again["all"], json!([name]), "{label}: it was added twice");
    assert_eq!(count("users"), 2, "{label}");

    // Several hosts play the same run at the same time, each thinking the
    // others dead: one row, and each is told what the first was.
    let copies: Vec<PathBuf> = (0..6).map(|i| runs.join(format!("host-{i}"))).collect();
    for c in &copies {
        std::fs::create_dir_all(c.join("tenants/acme")).unwrap();
        std::fs::write(c.join("tenants/acme/main.jsonl"), &left).unwrap();
    }
    ask("delete from users where id > 0");
    ask("delete from leash_once where tool <> ''");
    std::thread::scope(|s| {
        for c in &copies {
            let src = &src;
            s.spawn(move || {
                let got = play(src, c, "acme", "main", &json!({ "name": name }));
                assert_eq!(got["all"], json!([name]), "{label}: {got}");
            });
        }
    });
    assert_eq!(count("users"), 1, "{label}: added more than once");

    // `once by` a value: for each run, and for each tenant its own.
    for (tenant, kept) in [("acme", 1), ("acme", 1), ("globex", 2)] {
        play(&src, &runs, tenant, "paid", &json!({}));
        assert_eq!(count("payments"), kept, "{label} {tenant}");
    }

    // The database is put back to what it was before them: it says what was
    // done, whatever the runs' own list has.
    ask("delete from payments where amount > 0");
    ask("delete from leash_once where tool <> ''");
    for kept in [1, 1] {
        assert_eq!(play(&src, &runs, "acme", "paid", &json!({})), 1, "{label}");
        assert_eq!(count("payments"), kept, "{label}: put back");
    }

    // What the database refuses leaves no word that it was done.
    let before = count("leash_once");
    let said = play(&src, &runs.join("wrong"), "acme", "wrong", &json!({}));
    let said = said.as_str().unwrap();
    assert!(said.contains("refused its query"), "{label}: {said}");
    assert!(said.contains("nowhere"), "{label}: {said}");
    assert_eq!(count("leash_once"), before, "{label}");
    let _ = std::fs::remove_dir_all(&runs);
}

#[test]
fn a_tool_writes_once_on_sqlite() {
    let d = dir("sqlite-file");
    let path = d.join("shop.db");
    let c = rusqlite::Connection::open(&path).unwrap();
    c.execute_batch(
        "create table users (id integer primary key, tenant text, name text, note text, credit real default 0);
         create table payments (tenant text, ref text, amount integer);",
    )
    .unwrap();
    let ask = |q: &str| match q.starts_with("delete") {
        true => c.execute(q, []).unwrap() as i64,
        false => c.query_row(q, [], |r| r.get(0)).unwrap(),
    };
    let url = format!(
        "\"sqlite://{}\"",
        path.display().to_string().replace('\\', "/")
    );
    scenario(&url, "sqlite", true, &ask);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_tool_writes_once_on_postgres() {
    let Ok(url) = std::env::var("LEASH_TEST_POSTGRES_URL") else {
        eprintln!("LEASH_TEST_POSTGRES_URL is not set: the Postgres test did not run");
        return;
    };
    let mut c = postgres::Client::connect(&url, postgres::NoTls).unwrap();
    c.batch_execute(
        "drop schema if exists leash_writes cascade; create schema leash_writes; set search_path = leash_writes;
         create table users (id serial primary key, tenant text, name text, note text, credit numeric default 0);
         create table payments (tenant text, ref text, amount int);",
    )
    .unwrap();
    let c = std::cell::RefCell::new(c);
    let ask = |q: &str| -> i64 {
        match q.starts_with("delete") {
            true => c.borrow_mut().execute(q, &[]).unwrap() as i64,
            false => c.borrow_mut().query_one(q, &[]).unwrap().get(0),
        }
    };
    let mark = if url.contains('?') { '&' } else { '?' };
    let own = format!("{url}{mark}options=-csearch_path%3Dleash_writes");
    std::env::set_var("LEASH_TEST_WRITES_PG", own);
    scenario(
        "LEASH_TEST_WRITES_PG\n  kind: postgres",
        "postgres",
        true,
        &ask,
    );
}

#[test]
fn a_tool_writes_once_on_mysql() {
    let Ok(url) = std::env::var("LEASH_TEST_MYSQL_URL") else {
        eprintln!("LEASH_TEST_MYSQL_URL is not set: the MySQL test did not run");
        return;
    };
    use mysql::prelude::Queryable;
    let mut c = mysql::Conn::new(mysql::Opts::from_url(&url).unwrap()).unwrap();
    for s in [
        "drop table if exists users",
        "drop table if exists payments",
        "drop table if exists leash_once",
        "create table users (id int auto_increment primary key, tenant varchar(40), name varchar(80), note text, credit decimal(10, 2) default 0)",
        "create table payments (tenant varchar(40), ref varchar(40), amount int)",
    ] {
        c.query_drop(s).unwrap();
    }
    let c = std::cell::RefCell::new(c);
    let ask = |q: &str| -> i64 { c.borrow_mut().query_first(q).unwrap().unwrap_or(0) };
    std::env::set_var("LEASH_TEST_WRITES_MYSQL", &url);
    scenario(
        "LEASH_TEST_WRITES_MYSQL\n  kind: mysql",
        "mysql",
        false,
        &ask,
    );
}

/// What `leash check` refuses of a tool that says it changes rows.
#[test]
fn a_tool_that_writes_is_checked_before_it_runs() {
    let refused = |tool: &str| -> String {
        let src = format!(
            "type Line {{ sku: Text  qty: Int }}\ndb shop {{\n  url: \"sqlite:shop.db\"\n  {tool}\n}}"
        );
        match Program::parse(&src) {
            Ok(_) => String::new(),
            Err(e) => e.join("\n"),
        }
    };
    for good in [
        r#"tool a(n: Int) -> Int acts sql "update t set n = {n} where w = {tenant}" "A.""#,
        r#"tool a(n: Int) -> Int once by n sql "insert into t (w, n) values ({tenant}, {n}) on conflict do nothing" "A.""#,
        r#"tool a() -> List<Text> acts sql "delete from t where w = {tenant} returning name" "A.""#,
        r#"tool a(lines: List<Line>, m: Map<Text, Int>, l: Line?, j: Json) -> Int acts sql "insert into t (w, a, b, c, d) values ({tenant}, {lines}, {m}, {l}, {j})" "A.""#,
    ] {
        assert_eq!(refused(good), "", "{good}");
    }
    for (tool, says) in [
        (
            r#"tool a() -> Int sql "delete from t where w = {tenant}" "A.""#,
            "One that changes rows says so before its `sql`: `once`",
        ),
        (
            r#"tool a() -> Int acts sql "select 1 from t where w = {tenant}" "A.""#,
            "begins with `insert`, `update` or `delete`",
        ),
        (
            r#"tool a() -> Int acts sql "delete from t" "A.""#,
            "has no `where`, so it would delete every row",
        ),
        (
            r#"tool a() -> Int acts sql "update t set n = (select max(n) from t where w = {tenant})" "A.""#,
            "has no `where`, so it would update every row",
        ),
        (
            r#"tool a() -> Int acts sql "delete from t where w = {tenant}; drop table t" "A.""#,
            "more than one statement",
        ),
        (
            r#"tool a() -> Int acts sql "insert into t select dblink_exec('x') where {tenant} = 'a'" "A.""#,
            "calls `dblink_exec`",
        ),
        (
            r#"tool a() -> Int acts sql "delete from t where w <> 'b'" "A.""#,
            "does not name `{tenant}`",
        ),
        (
            r#"tool a() -> Text acts sql "delete from t where w = {tenant}" "A.""#,
            "answers how many rows it changed: `-> Int`, not `Text`",
        ),
        (
            r#"tool a() -> Int once reads sql "delete from t where w = {tenant}" "A.""#,
            "says both `once` and `reads`",
        ),
    ] {
        let e = refused(tool);
        assert!(e.contains(says), "{tool}\nwanted: {says}\ngot: {e}");
    }
}

/// It acts: a policy, a person's yes and the rules on text from outside
/// hold it as they hold any tool that does.
#[test]
fn a_tool_that_writes_is_one_that_acts() {
    let src = |sql: &str| {
        format!(
            r#"
use roles {{ owner }}
agent a {{ provider: anthropic  model: "claude-haiku-5-5" }}
db shop {{ url: "sqlite:shop.db"  tool note(text: Text) -> Int {sql} "Notes it." }}
main(mail: Text untrusted) -> Text {{
  task t -> out: Text {{ by: a  goal: "Read {{mail}}"  tools: [note]  ensure out.exists }}
  return out
}}"#
        )
    };
    let writes = src(r#"acts sql "insert into n (w, t) values ({tenant}, {text})""#);
    let e = Program::parse(&writes).err().unwrap_or_default().join("\n");
    assert!(e.contains("note") && e.contains("acts"), "{e}");
    let reads = src(r#"sql "select 1 from n where w = {tenant} and t = {text}""#);
    assert!(Program::parse(&reads).is_ok());
}

/// The database says whether a write was made, and not the runs' own list:
/// the program may be given another one, or the same made anew.
#[test]
fn another_database_is_written_to_too() {
    let d = dir("another");
    let made = |name: &str| {
        let at = d.join(name);
        let _ = std::fs::remove_file(&at);
        let c = rusqlite::Connection::open(&at).unwrap();
        c.execute_batch("create table payments (tenant text, ref text primary key, amount int);")
            .unwrap();
        format!("sqlite:{}", at.display().to_string().replace('\\', "/"))
    };
    let rows = |name: &str| -> i64 {
        let c = rusqlite::Connection::open(d.join(name)).unwrap();
        c.query_row("select count(*) from payments", [], |r| r.get(0))
            .unwrap()
    };
    let (a, b) = (made("a.db"), made("b.db"));
    let pays = |url: &str| {
        play(
            &shop(&format!("{url:?}"), true),
            &d,
            "one",
            "paid",
            &json!({}),
        )
    };
    for _ in 0..2 {
        // Back and forth: once in each, and the answer is the first one's.
        assert_eq!(pays(&a), 1);
        assert_eq!(pays(&b), 1);
        assert_eq!((rows("a.db"), rows("b.db")), (1, 1));
    }
    made("b.db");
    assert_eq!((pays(&b), rows("b.db")), (json!(1), 1), "made anew");
    // Where it is done, nothing is sent: the run says what it found.
    pays(&b);
    let last = (0..).map(|i| d.join(format!("tenants/one/paid-{i}.jsonl")));
    let last = last.take_while(|j| j.exists()).last().unwrap();
    let said = std::fs::read_to_string(last).unwrap();
    assert!(
        said.contains("once.found") && !said.contains("tool.called"),
        "{said}"
    );
}
