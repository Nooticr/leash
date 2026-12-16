//! `leash repl`: lines read from standard input, each worked out by the
//! compiler and the evaluator, with nothing reached outside.

use std::io::Write;
use std::process::{Command, Stdio};

/// A folder of its own, empty, so that no `main.leash` is found there.
fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-repl-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The session fed `input`, in `dir`, with these arguments after `repl`:
/// its exit code, what it printed, and what it said as errors.
fn repl_in(dir: &std::path::Path, args: &[&str], input: &str) -> (Option<i32>, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_leash"))
        .arg("repl")
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let o = child.wait_with_output().unwrap();
    (
        o.status.code(),
        String::from_utf8_lossy(&o.stdout).to_string(),
        String::from_utf8_lossy(&o.stderr).to_string(),
    )
}

fn repl(name: &str, input: &str) -> (Option<i32>, String, String) {
    repl_in(&folder(name), &[], input)
}

#[test]
fn an_expression_is_printed_with_its_type() {
    let (code, out, err) = repl("expr", "1 + 2\n[1, 2, 3].map(x => x * 2)\n\"hi\".upper\n");
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(
        out, "3  : Int\n[2, 4, 6]  : List<Int>\n\"HI\"  : Text\n",
        "{err}"
    );
    // Piped, there is no prompt.
    assert!(!out.contains("leash>"));
}

#[test]
fn a_let_is_read_by_the_lines_after_it() {
    let (code, out, err) = repl(
        "let",
        "let xs = [1, 2, 3]\nxs.sum\nlet xs = xs.map(x => x + 1)\nxs\nlet r = {a: 1}\nr.a + 1\n",
    );
    assert_eq!(code, Some(0));
    assert_eq!(out, "6  : Int\n[2, 3, 4]  : List<Int>\n2  : Int\n", "{err}");
}

#[test]
fn an_fn_declared_is_called_later_and_replaced_when_declared_again() {
    let (_, out, err) = repl(
        "fn",
        "fn double(x: Int) -> Int = x * 2\ndouble(21)\nfn double(x: Int) -> Int = x * 3\ndouble(2)\n",
    );
    assert_eq!(out, "42  : Int\n6  : Int\n", "{err}");
    assert!(err.is_empty(), "{err}");
}

#[test]
fn types_and_enums_are_kept() {
    let (_, out, err) = repl(
        "types",
        "type Point { x: Int, y: Int }\nlet p = Point { x: 1, y: 2 }\np.x + p.y\np\n\
         enum Shape {\n  Circle(r: Int)\n  Square(side: Int)\n}\nfn area(s: Shape) -> Int {\n  match s {\n    Circle(r) => 3 * r * r\n    Square(side) => side * side\n  }\n}\narea(Square(side: 4))\n",
    );
    assert_eq!(
        out, "3  : Int\nPoint { x: 1, y: 2 }  : Point\n16  : Int\n",
        "{err}"
    );
}

#[test]
fn a_type_error_is_the_compilers_and_the_session_goes_on() {
    let (code, out, err) = repl("wrong", "1 + \"a\"\n2 * 3\n");
    assert_eq!(code, Some(0));
    assert!(err.contains("`+` cannot add an Int and a Text"), "{err}");
    assert!(err.contains("  | 1 + \"a\"\n  |   ^"), "{err}");
    assert_eq!(out, "6  : Int\n");
    // A declaration the compiler refuses is not kept.
    let (_, out, err) = repl("wrong-fn", "fn bad() -> Int = \"x\"\nbad()\n");
    assert!(err.contains("is a Text, where an Int is expected"), "{err}");
    assert!(
        err.contains("no rule, `fn` or shape of an enum has that name"),
        "{err}"
    );
    assert!(out.is_empty(), "{out}");
}

#[test]
fn lines_go_on_while_a_bracket_or_a_text_is_open() {
    let (_, out, err) = repl(
        "lines",
        "fn twice(x: Int) -> Int {\n  x + x\n}\ntwice(4)\n[\n  1,\n  2\n].len\nlet t = \"\"\"\n  two\n  lines\n  \"\"\"\nt\n",
    );
    assert_eq!(
        out, "8  : Int\n2  : Int\n\"two\\nlines\"  : Text\n",
        "{err}"
    );
}

#[test]
fn the_commands() {
    let (code, out, err) = repl(
        "commands",
        ":type [1, 2].map(x => \"{x}\")\nfn inc(x: Int) -> Int = x + 1\nlet n = inc(1)\n:list\n:reset\n:list\nn\n:help\n:nothing\n:quit\n1 + 1\n",
    );
    assert_eq!(code, Some(0));
    assert!(
        out.starts_with("List<Text>\nfn inc(x: Int) -> Int = x + 1\nlet n: Int = 2\n"),
        "{out}"
    );
    assert!(
        out.contains("the session is empty again\nnothing declared or bound yet\n"),
        "{out}"
    );
    assert!(
        err.contains("`n` is read before anything produces it"),
        "{err}"
    );
    assert!(out.contains(":load <file>"), "{out}");
    assert!(err.contains("no command `:nothing`"), "{err}");
    // Nothing after `:quit` is read.
    assert!(!out.contains("2  : Int"), "{out}");
}

#[test]
fn a_file_is_loaded() {
    let dir = folder("load");
    std::fs::write(
        dir.join("shapes.leash"),
        "// shapes\ntype Point { x: Int, y: Int }\n\n/// the sum\nfn total(p: Point) -> Int {\n  p.x + p.y\n}\n",
    )
    .unwrap();
    let (_, out, err) = repl_in(
        &dir,
        &[],
        ":load shapes.leash\ntotal(Point { x: 2, y: 5 })\n",
    );
    assert_eq!(
        out, "2 declaration(s) from shapes.leash\n7  : Int\n",
        "{err}"
    );
}

const PROGRAM: &str = r#"use roles { owner }

agent desk {
  provider: anthropic
  model:    "a-model"
  key:      SOME_KEY
}

type Kind = "billing" | "bug" | "question"

fn hours(kind: Kind, urgent: Bool = false) -> Int {
  let usual = match kind {
    "billing" => 4
    "bug" => 8
    "question" => 24
  }
  if urgent { usual / 2 } else { usual }
}

workflow main(text: Text) -> Text {
  agent: desk
  on fail { notify owner "stuck"  then abort }
  kind: Kind = task sort {
    goal: "What is this about? {text}"
    ensure kind.exists
  }

  return "{kind}: {hours(kind)}"
}
"#;

fn program(name: &str) -> std::path::PathBuf {
    let dir = folder(name);
    std::fs::write(dir.join("main.leash"), PROGRAM).unwrap();
    dir
}

#[test]
fn a_programs_fns_and_types_are_there() {
    let dir = program("program");
    let input = "hours(\"bug\")\nlet k: Kind = \"billing\"\nhours(k, urgent: true)\n";
    // Named, or found in the folder the session starts in.
    for args in [vec![dir.to_str().unwrap()], vec![]] {
        let (code, out, err) = repl_in(&dir, &args, input);
        assert_eq!(code, Some(0), "{err}");
        assert_eq!(out, "8  : Int\n2  : Int\n", "{err}");
    }
    let (_, out, _) = repl_in(&dir, &[], ":list\n");
    assert!(out.contains("fn hours"), "{out}");
    assert!(out.contains("main"), "{out}");
}

#[test]
fn what_needs_a_model_a_tool_or_a_person_is_refused_clearly() {
    let dir = program("reach");
    let (code, out, err) = repl_in(
        &dir,
        &[],
        "main(\"x\")\nrun main(\"x\") -> r\nask owner \"ok?\"\nk: Kind = task sort { goal: \"x\" }\n1 + 1\n",
    );
    assert_eq!(code, Some(0));
    assert_eq!(out, "2  : Int\n", "{err}");
    let said: Vec<&str> = err.lines().collect();
    assert_eq!(said.len(), 4, "{err}");
    assert!(
        said.iter().all(|l| l.contains("needs `leash run`")),
        "{err}"
    );
    assert!(said[0].contains("`main` is a workflow"), "{err}");
    assert!(
        said[1].contains("`run` plays a task or a workflow"),
        "{err}"
    );
    assert!(
        said[2].contains("`ask` puts a question to a person"),
        "{err}"
    );
    assert!(said[3].contains("done by a model"), "{err}");
    // A rule that asks a tool is worked out up to the call, and stops there.
    let carried = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/carried");
    let (code, out, err) = repl_in(&dir, &[carried], "connected(\"north\")\n");
    assert_eq!(code, Some(0));
    assert!(out.is_empty(), "{out}");
    assert!(
        err.contains("it calls the tool `shop.store_status`, which needs `leash run`"),
        "{err}"
    );
}

#[test]
fn a_program_the_compiler_refuses_is_said_and_nothing_starts() {
    let dir = folder("refused");
    std::fs::write(dir.join("main.leash"), "fn f() -> Int = \"x\"\n").unwrap();
    let (code, _, err) = repl_in(&dir, &[], "1 + 1\n");
    assert_eq!(code, Some(1));
    assert!(err.contains("where an Int is expected"), "{err}");
}
