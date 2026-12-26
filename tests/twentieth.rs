//! What the readers of the twentieth outside round wrote and were answered
//! beside the point, or not at all: a value between two braces, a label that
//! is a value, a `where` of a signal that has no name yet, an address of a
//! broker there is not, a `.proto` written in the program, a schema's default,
//! a flag given twice, a database that is to be reached safely.

use leash::Program;
use std::path::PathBuf;
use std::process::{Command, Stdio};

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "refused, but not for `{why}`:\n{said}");
}

fn folder(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-20-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), src).unwrap();
    d
}

fn leash(dir: &PathBuf, args: &[&str]) -> String {
    let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
    c.args(args).current_dir(dir).stdin(Stdio::null());
    c.env("NO_PROXY", "127.0.0.1").env_remove("LEASH_TRACE");
    c.env(
        "SHOP_DB",
        "postgres://ana:pw@127.0.0.1:1/shop?sslmode=verify-full",
    );
    let o = c.output().unwrap();
    String::from_utf8_lossy(&[&o.stdout[..], &o.stderr[..]].concat()).to_string()
}

#[test]
fn a_value_between_two_braces_is_said_to_be_a_record() {
    let main = |text: &str| {
        format!("use roles {{ owner }}\nmain(request: Text = \"a room\", n: Int = 1) -> Text {{ return \"{text}\" }}\n")
    };
    refused(
        &main("help with {{request}}"),
        "a value stands in a text between single ones, `{request}`",
    );
    refused(&main("help with {{ request }}"), "which is a record");
    // A record that is meant, and braces of the text itself.
    let src = main("{{n, request}} {{n: 2}} \\{{n}\\}")
        + "test \"x\" { run main() as owner  expect result == r\"\"\"{\"n\":1,\"request\":\"a room\"} {\"n\":2} {1}\"\"\" }";
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    assert_eq!(p.test()[0].failures, Vec::<String>::new());
    // In a text that is imported too, as other tools write their prompts.
    let dir = folder(
        "prompt",
        "import \"p.md\" as p(request: Text): Text\nmain() -> Text { return p(\"a room\") }\n",
    );
    std::fs::write(dir.join("p.md"), "Help with {{request}}.\n").unwrap();
    let said = leash(&dir, &["check", "."]);
    assert!(said.contains("between single ones"), "{said}");
}

#[test]
fn what_differs_from_run_to_run_does_not_go_in_a_label() {
    let ask = |label: &str| {
        format!("use roles {{ owner }}\nmain(question: Text) -> Text {{ ask owner -> ok: Bool {{ label: {label} }}  return \"x\" }}")
    };
    refused(&ask("question"), "what differs goes in `show:`");
    refused(&ask("\"{question}\""), "What differs goes in `show:`");
}

#[test]
fn the_workflow_that_anyone_may_start_is_named() {
    refused(
        "use roles { owner }\nworkflow pay() -> Text { access { run: [owner] }  return \"x\" }\nworkflow shop() -> Text { run pay() -> x  return x }",
        "`shop`, which runs it for them, can be started by anyone",
    );
}

#[test]
fn a_signal_is_read_by_the_name_it_is_given() {
    let src = "use roles { owner }\nsignal go: Text\nmain(item: Text) -> Text { listen timeout 1m { on go where g == item -> g { say \"{g}\" } until signal go where go == item }  return \"x\" }";
    refused(src, "`signal go where s == id -> s`");
    let said = Program::parse(src).err().unwrap().join("\n");
    assert!(!said.contains('\u{b7}'), "{said}");
    refused(
        "main() -> Text { repeat up to 3 until round == 2 { parallel a { break } and b { say \"y\" } }  return \"x\" }",
        "`stop news` ends the branch `news`",
    );
}

#[test]
fn an_address_events_do_not_go_to_is_answered_with_those_they_do() {
    refused(
        "signal s: Text\nevents hub { url: \"pulsar://b.example\"  source: \"https://a.example\"  send s to \"t\" }\nmain() { emit s(\"x\") }",
        "or to a message broker, by `mqtt`",
    );
}

#[test]
fn a_proto_in_the_program_and_a_default_of_a_schema_are_told_of() {
    let dir = folder(
        "proto",
        "type P from r\"\"\"syntax = \"proto3\"; message P { string a = 1; }\"\"\"\nmain() -> Text { return \"x\" }",
    );
    let said = leash(&dir, &["check", "."]);
    assert!(
        said.contains("the types of one are read from its file"),
        "{said}"
    );
    let dir = folder(
        "default",
        "type Page from r\"\"\"{\"type\":\"object\",\"required\":[\"of\"],\"properties\":{\"of\":{\"type\":\"string\",\"default\":\"a\"},\"size\":{\"type\":\"integer\",\"default\":7}}}\"\"\"\nmain(p: Page) -> Int { return p.size ?? 7 }\n",
    );
    let said = leash(&dir, &["analyze", "."]);
    assert!(
        said.contains("`size` has the default 7, which nobody fills in"),
        "{said}"
    );
    assert!(!said.contains("`of` has the default"), "{said}");
}

#[test]
fn a_line_for_the_log_is_no_message() {
    refused(
        "use roles { owner }\napi shop { url: \"https://a.example\"  tool n() -> Int get \"/n\" \"x\" }\nmain() -> Int { call n() -> n: Int? { on fail { log warn \"no stock\"  skip } }  return n ?? 0 }",
        "what a person is to read is `notify owner",
    );
}

#[test]
fn a_flag_given_twice_is_said() {
    let dir = folder("twice", "main() -> Text { return \"x\" }\n");
    let said = leash(&dir, &["run", ".", "--quiet", "yes", "--quiet", "no"]);
    assert!(
        said.contains("`--quiet` is given twice: `no`, the last, is taken"),
        "{said}"
    );
}

/// `sslmode=verify-full` is a connection string of Postgres: nothing answers
/// at the address, and that is what is said.
#[test]
fn a_database_is_reached_with_its_certificate_checked() {
    let dir = folder(
        "db",
        "use roles { owner }\ndb shop { url: SHOP_DB  kind: postgres  tenant: none  tool n() -> Int sql \"select count(*) from sales\" \"How many\" }\nmain() -> Int { call n() -> n: Int  return n }\n",
    );
    let said = leash(&dir, &["run", "."]);
    assert!(!said.contains("not one Postgres reads"), "{said}");
    assert!(
        said.contains("failed") && !said.contains("ana:pw"),
        "{said}"
    );
}
