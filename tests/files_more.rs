//! The engine's tools for working on a project's files: reading by lines,
//! exact edits, appending, folders, moving, deleting, patterns, searching
//! by regular expression, diffs. Each keeps to the program's directory as
//! `read_file` and `write_file` do; these tests pin that, and the refusals.

use leash::{Engine, Outcome, Program, Value};
use serde_json::json;
use std::path::Path;

fn project(name: &str, files: &[(&str, &str)]) -> String {
    let dir = std::env::temp_dir().join(format!("leash-files-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (path, text) in files {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    dir.to_string_lossy().to_string()
}

fn scratch(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-files-j-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name).to_string_lossy().to_string();
    let _ = std::fs::remove_file(&p);
    p
}

/// One of the engine's tools, called as a run calls it (`writes` true) or
/// as a test does (false).
fn tool(root: &Path, name: &str, args: Value, writes: bool) -> Result<Value, String> {
    leash::builtin::call_reading(
        &format!("leash.{name}"),
        &args,
        &Value::Null,
        Some(root),
        writes,
    )
    .unwrap()
}

fn ok(root: &Path, name: &str, args: Value) -> String {
    match tool(root, name, args.clone(), true) {
        Ok(Value::String(s)) => s,
        Ok(v) => v.to_string(),
        Err(e) => panic!("{name}({args}): {e}"),
    }
}

fn err(root: &Path, name: &str, args: Value) -> String {
    match tool(root, name, args.clone(), true) {
        Ok(v) => panic!("{name}({args}) answered {v}, but should be refused"),
        Err(e) => e,
    }
}

const NUMBERS: &str = "one\ntwo\nthree\nfour\nfive\n";

#[test]
fn a_program_edits_its_files_with_the_engines_tools() {
    let dir = project(
        "run",
        &[(
            "main.leash",
            r#"
use roles { owner }
use tools { read_file, read_lines, edit_file, append_file, make_dir, move_file, delete_file, diff_files, diff_text, file_info, find_files, grep, write_file }
workflow main() -> Text {
  on fail { retry 0 then notify owner "x" then abort }
  call make_dir(path: "work/drafts") -> made: Text
  call write_file(path: "work/drafts/a.md", text: "alpha\nbeta\ngamma\n") -> w: Text
  call write_file(path: "work/drafts/b.md", text: "alpha\nbeta\ngamma\n") -> w2: Text
  call edit_file(path: "work/drafts/b.md", old_text: "beta", new_text: "BETA") -> e: Text
  call append_file(path: "work/drafts/b.md", text: "delta\n") -> ap: Text
  call diff_files(a: "work/drafts/a.md", b: "work/drafts/b.md") -> d: Text
  call read_file(path: "work/drafts/b.md", from_line: 2, lines: 2) -> part: Text
  call read_lines(path: "work/drafts/b.md", from_line: 4) -> numbered: Text
  call move_file(from: "work/drafts/a.md", to: "work/old/a.md") -> mv: Text
  call delete_file(path: "work/old/a.md") -> del: Text
  call delete_file(path: "work/old") -> del2: Text
  call find_files(pattern: "work/**/*.\{md,txt\}") -> found: List<Text>
  call grep(text: "^[a-z]+a$", path: "work", regex: true) -> hits: Text
  call file_info(path: "work/drafts/b.md") -> info: Text
  call diff_text(old: "a\n", new: "a\n") -> same: Text
  ensure part == "BETA\ngamma"
  ensure numbered == "     4\tdelta"
  ensure d.contains("-beta") && d.contains("+BETA") && d.contains("+delta")
  ensure same == ""
  ensure info.contains("4 lines")
  let sep = ","
  return "{found.join(sep)} | {hits}"
}"#,
        )],
    );
    let p = Program::load(&dir).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let r = Engine::live(&p)
        .journal(&scratch("run.jsonl"))
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(
        matches!(r.outcome, Outcome::Done(ref v) if v == "work/drafts/b.md | work/drafts/b.md:1: alpha\nwork/drafts/b.md:3: gamma\nwork/drafts/b.md:4: delta"),
        "{:?}",
        r.outcome
    );
    assert!(!Path::new(&dir).join("work/old").exists());
}

#[test]
fn the_writers_act_and_the_new_inputs_may_be_left_out() {
    let asked: Vec<String> = [
        "read_file",
        "read_lines",
        "edit_file",
        "append_file",
        "make_dir",
        "move_file",
        "delete_file",
        "diff_files",
        "diff_text",
        "file_info",
        "grep",
        "write_file",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let e = leash::builtin::endpoint(&asked, 1).unwrap();
    for c in &e.contracts {
        let writes = matches!(
            c.name.as_str(),
            "write_file" | "edit_file" | "append_file" | "make_dir" | "move_file" | "delete_file"
        );
        assert_eq!(c.acts, writes, "{}", c.name);
    }
    let optional = |n: &str| {
        e.contracts
            .iter()
            .find(|c| c.name == n)
            .unwrap()
            .optional
            .clone()
    };
    assert_eq!(optional("read_file"), ["from_line", "lines", "folder"]);
    assert_eq!(optional("edit_file"), ["all", "folder"]);
    assert_eq!(
        optional("grep"),
        ["regex", "ignore_case", "files", "context", "folder"]
    );
    assert_eq!(optional("write_file"), ["folder"]);
    // The folder is the program's to say, and no agent is shown it.
    for c in &e.contracts {
        let takes = c.inputs.iter().any(|(n, _)| n == "folder");
        assert_eq!(takes, c.own.contains(&"folder".to_string()), "{}", c.name);
    }
}

#[test]
fn reading_by_lines_says_where_to_read_on() {
    let dir = project("lines", &[("n.txt", NUMBERS), ("empty.txt", "")]);
    let root = Path::new(&dir);
    // Without a range, read_file is what it always was.
    assert_eq!(ok(root, "read_file", json!({"path": "n.txt"})), NUMBERS);
    assert_eq!(
        ok(
            root,
            "read_file",
            json!({"path": "n.txt", "from_line": 2, "lines": 2})
        ),
        "two\nthree"
    );
    assert_eq!(
        ok(root, "read_file", json!({"path": "n.txt", "from_line": 4})),
        "four\nfive"
    );
    assert_eq!(
        ok(root, "read_lines", json!({"path": "n.txt", "lines": 2})),
        "     1\tone\n     2\ttwo\n… (lines 1-2 of 5: read on with from_line: 3)"
    );
    assert_eq!(
        ok(
            root,
            "read_lines",
            json!({"path": "n.txt", "from_line": 5, "lines": 9})
        ),
        "     5\tfive"
    );
    assert_eq!(ok(root, "read_lines", json!({"path": "empty.txt"})), "");
    assert!(
        err(root, "read_lines", json!({"path": "n.txt", "from_line": 6})).contains("past its end")
    );
    assert!(
        err(root, "read_lines", json!({"path": "n.txt", "from_line": 0})).contains("counts from 1")
    );
    assert!(err(root, "read_file", json!({"path": "n.txt", "lines": 0})).contains("1 or more"));
    // A long file is read in parts, read_lines at most 2000 lines at a time.
    let long: String = (1..=4500).map(|i| format!("line {i}\n")).collect();
    std::fs::write(root.join("long.txt"), &long).unwrap();
    let first = ok(root, "read_lines", json!({"path": "long.txt"}));
    assert_eq!(first.lines().count(), 2001);
    assert!(
        first.ends_with("… (lines 1-2000 of 4500: read on with from_line: 2001)"),
        "{}",
        &first[first.len() - 80..]
    );
    let last = ok(
        root,
        "read_lines",
        json!({"path": "long.txt", "from_line": 4001}),
    );
    assert!(last.ends_with("  4500\tline 4500"));
    // A file over what is read at once: whole lines, and where to read on.
    let big: String = (1..=30_000).map(|i| format!("row {i:>10}\n")).collect();
    std::fs::write(root.join("big.txt"), &big).unwrap();
    let part = ok(root, "read_file", json!({"path": "big.txt"}));
    let note = part.lines().last().unwrap();
    assert!(
        note.starts_with("… (lines 1-") && note.contains("of 30000: read on with from_line: "),
        "{note}"
    );
    assert!(part.chars().count() < 200_100);
}

#[test]
fn an_edit_replaces_a_text_that_is_there_once() {
    let dir = project(
        "edit",
        &[
            ("src/a.rs", "fn a() {\n    x();\n}\nfn b() {\n    x();\n}\n"),
            ("crlf.txt", "first\r\nsecond\r\nthird\r\n"),
            ("aaa.txt", "aaa"),
        ],
    );
    let root = Path::new(&dir);
    let edit = |old: &str, new: &str, all: Option<bool>| {
        let mut a = json!({"path": "src/a.rs", "old_text": old, "new_text": new});
        if let Some(all) = all {
            a["all"] = json!(all);
        }
        tool(root, "edit_file", a, true)
    };
    // Twice: refused, saying how many and where, and nothing is changed.
    let twice = edit("    x();", "    y();", None).unwrap_err();
    assert!(
        twice.contains("2 times") && twice.contains("lines 2, 5") && twice.contains("all: true"),
        "{twice}"
    );
    // Not there: refused, and said so.
    let none = edit("z();", "y();", None).unwrap_err();
    assert!(none.contains("is not in `src/a.rs`"), "{none}");
    assert!(edit("", "y", None).unwrap_err().contains("give `old_text`"));
    assert!(edit("x", "x", None).unwrap_err().contains("the same"));
    assert_eq!(
        std::fs::read_to_string(root.join("src/a.rs")).unwrap(),
        "fn a() {\n    x();\n}\nfn b() {\n    x();\n}\n"
    );
    // Once, with what is around it.
    assert_eq!(
        edit("fn b() {\n    x();", "fn b() {\n    y();", None).unwrap(),
        json!("edited src/a.rs: 1 replacement, at line 4")
    );
    assert_eq!(
        edit("()", "(n: i32)", Some(true)).unwrap(),
        json!("edited src/a.rs: 4 replacements")
    );
    assert_eq!(
        std::fs::read_to_string(root.join("src/a.rs")).unwrap(),
        "fn a(n: i32) {\n    x(n: i32);\n}\nfn b(n: i32) {\n    y(n: i32);\n}\n"
    );
    // Found where it overlaps itself is found twice.
    let overlap = tool(
        root,
        "edit_file",
        json!({"path": "aaa.txt", "old_text": "aa", "new_text": "b"}),
        true,
    );
    assert!(overlap.unwrap_err().contains("2 times"));
    // A file of Windows lines is edited by a text of plain line breaks.
    ok(
        root,
        "edit_file",
        json!({"path": "crlf.txt", "old_text": "first\nsecond", "new_text": "one\ntwo"}),
    );
    assert_eq!(
        std::fs::read_to_string(root.join("crlf.txt")).unwrap(),
        "one\r\ntwo\r\nthird\r\n"
    );
    // Not a text file, not a file.
    std::fs::write(root.join("bin.dat"), [0xff, 0xfe, 0x00]).unwrap();
    assert!(err(
        root,
        "edit_file",
        json!({"path": "bin.dat", "old_text": "a", "new_text": "b"})
    )
    .contains("not a text file"));
    assert!(err(
        root,
        "edit_file",
        json!({"path": "src", "old_text": "a", "new_text": "b"})
    )
    .contains("not a file"));
    // An executable script stays one.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(root.join("run.sh"), "echo hi\n").unwrap();
        std::fs::set_permissions(root.join("run.sh"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        ok(
            root,
            "edit_file",
            json!({"path": "run.sh", "old_text": "hi", "new_text": "there"}),
        );
        let mode = std::fs::metadata(root.join("run.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755);
    }
    let left: Vec<String> = std::fs::read_dir(root.join("src"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .filter(|n| n.contains("leash-part"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn append_make_move_and_delete() {
    let dir = project(
        "move",
        &[
            ("log.txt", "a\n"),
            ("notes/one.md", "1"),
            ("notes/two.md", "2"),
            ("project/main.leash", "workflow x() {}"),
            ("project/readme.md", "r"),
            ("taken.md", "t"),
        ],
    );
    let root = Path::new(&dir);
    ok(
        root,
        "append_file",
        json!({"path": "log.txt", "text": "b\n"}),
    );
    ok(
        root,
        "append_file",
        json!({"path": "new/log.txt", "text": "c\n"}),
    );
    assert_eq!(
        std::fs::read_to_string(root.join("log.txt")).unwrap(),
        "a\nb\n"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("new/log.txt")).unwrap(),
        "c\n"
    );
    assert_eq!(
        ok(root, "make_dir", json!({"path": "a/b/c"})),
        "made the folder a/b/c"
    );
    assert_eq!(
        ok(root, "make_dir", json!({"path": "a/b"})),
        "a/b is already a folder"
    );
    assert!(err(root, "make_dir", json!({"path": "log.txt"})).contains("is a file"));
    assert!(err(root, "append_file", json!({"path": "a"})).contains("is a folder"));
    // A move goes where nothing is, and makes the folders on the way.
    assert_eq!(
        ok(
            root,
            "move_file",
            json!({"from": "notes/one.md", "to": "archive/2026/one.md"})
        ),
        "moved notes/one.md to archive/2026/one.md"
    );
    assert!(root.join("archive/2026/one.md").is_file() && !root.join("notes/one.md").exists());
    assert!(err(
        root,
        "move_file",
        json!({"from": "notes/two.md", "to": "taken.md"})
    )
    .contains("already exists"));
    assert!(err(
        root,
        "move_file",
        json!({"from": "nothing.md", "to": "x.md"})
    )
    .contains("nothing.md"));
    assert!(err(
        root,
        "move_file",
        json!({"from": "notes", "to": "notes/inner"})
    )
    .contains("into itself"));
    ok(root, "move_file", json!({"from": "notes", "to": "papers"}));
    assert!(root.join("papers/two.md").is_file());
    // A folder holding something kept is not moved; nor is a kept file,
    // nor anything onto a kept name.
    assert!(err(
        root,
        "move_file",
        json!({"from": "project", "to": "elsewhere"})
    )
    .contains("project/main.leash"));
    assert!(err(
        root,
        "move_file",
        json!({"from": "project/main.leash", "to": "m.txt"})
    )
    .contains("not written by an agent"));
    assert!(err(
        root,
        "move_file",
        json!({"from": "taken.md", "to": "x.leash"})
    )
    .contains("not written by an agent"));
    assert!(err(
        root,
        "move_file",
        json!({"from": "taken.md", "to": ".git/hooks/pre-commit"})
    )
    .contains("not written by an agent"));
    assert!(err(root, "move_file", json!({"from": ".", "to": "x"})).contains("not moved"));
    // A delete takes a file, or an empty folder; never a kept file.
    assert!(err(root, "delete_file", json!({"path": "papers"})).contains("holds 1 entries"));
    assert_eq!(
        ok(root, "delete_file", json!({"path": "papers/two.md"})),
        "deleted papers/two.md"
    );
    assert_eq!(
        ok(root, "delete_file", json!({"path": "papers"})),
        "deleted the empty folder papers"
    );
    assert!(
        err(root, "delete_file", json!({"path": "project/main.leash"}))
            .contains("not written by an agent")
    );
    assert!(err(root, "delete_file", json!({"path": "."})).contains("not deleted"));
    assert!(err(root, "delete_file", json!({"path": "gone.md"})).contains("gone.md"));
    assert!(root.join("project/main.leash").is_file());
    // What a file is.
    let info = ok(root, "file_info", json!({"path": "log.txt"}));
    assert!(
        info.starts_with("log.txt: a file, 4 bytes, 2 lines, modified 2"),
        "{info}"
    );
    assert!(ok(root, "file_info", json!({"path": "a"})).starts_with("a: a folder, 1 entries"));
    assert!(err(root, "file_info", json!({"path": "nope"})).contains("does not exist"));
}

#[test]
fn nothing_outside_the_directory_nothing_kept_and_nothing_in_a_test() {
    let dir = project(
        "refuse",
        &[
            ("main.leash", "x"),
            ("in.txt", "inside\n"),
            (".env", "KEY=1"),
        ],
    );
    let root = Path::new(&dir);
    let outside = std::env::temp_dir().join(format!("leash-files-out-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&outside);
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.txt"), "secret\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, root.join("away")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("in.txt"), root.join("link.txt")).unwrap();
    let o = outside.join("secret.txt").to_string_lossy().to_string();
    let mut paths = vec![
        "../x".to_string(),
        "a/../../x".into(),
        "~/x".into(),
        o.clone(),
    ];
    if cfg!(unix) {
        paths.push("away/secret.txt".into());
        paths.push("link.txt".into());
    }
    for p in &paths {
        for (name, args) in [
            ("read_lines", json!({"path": p})),
            ("read_file", json!({"path": p, "from_line": 1})),
            (
                "edit_file",
                json!({"path": p, "old_text": "secret", "new_text": "x"}),
            ),
            ("append_file", json!({"path": p, "text": "x"})),
            ("make_dir", json!({"path": format!("{p}/d")})),
            ("move_file", json!({"from": p, "to": "here.txt"})),
            ("move_file", json!({"from": "in.txt", "to": p})),
            ("delete_file", json!({"path": p})),
            ("diff_files", json!({"a": p, "b": "in.txt"})),
            ("file_info", json!({"path": p})),
            ("grep", json!({"text": "secret", "path": p, "regex": true})),
        ] {
            assert!(
                tool(root, name, args.clone(), true).is_err(),
                "{name} {args}"
            );
        }
    }
    assert_eq!(
        std::fs::read_to_string(outside.join("secret.txt")).unwrap(),
        "secret\n"
    );
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1);
    assert!(root.join("in.txt").is_file());
    // The kept files: not edited, appended to, made, moved or deleted, in
    // any case of their names.
    for p in [
        "main.leash",
        "MAIN.LEASH",
        ".env",
        "run.jsonl",
        ".git/config",
        "tools.lock",
        ".Git/x",
    ] {
        for (name, args) in [
            (
                "edit_file",
                json!({"path": p, "old_text": "x", "new_text": "y"}),
            ),
            ("append_file", json!({"path": p, "text": "x"})),
            ("make_dir", json!({"path": p})),
            ("delete_file", json!({"path": p})),
            ("move_file", json!({"from": p, "to": "moved"})),
        ] {
            let e = tool(root, name, args.clone(), true).unwrap_err();
            assert!(e.contains("not written by an agent"), "{name} {args}: {e}");
        }
    }
    assert_eq!(
        std::fs::read_to_string(root.join("main.leash")).unwrap(),
        "x"
    );
    assert!(!root.join(".git").exists());
    // In a test, none of the writers writes: the test says what they answer.
    for (name, args) in [
        (
            "edit_file",
            json!({"path": "in.txt", "old_text": "inside", "new_text": "x"}),
        ),
        ("append_file", json!({"path": "in.txt", "text": "x"})),
        ("make_dir", json!({"path": "d"})),
        ("move_file", json!({"from": "in.txt", "to": "out.txt"})),
        ("delete_file", json!({"path": "in.txt"})),
    ] {
        let e = tool(root, name, args, false).unwrap_err();
        assert!(
            e.contains("a test writes no file") && e.contains(&format!("tool {name} returns")),
            "{e}"
        );
    }
    assert_eq!(
        std::fs::read_to_string(root.join("in.txt")).unwrap(),
        "inside\n"
    );
    assert!(!root.join("d").exists() && !root.join("out.txt").exists());
    // The readers read in a test as anywhere.
    assert_eq!(
        tool(root, "read_lines", json!({"path": "in.txt"}), false).unwrap(),
        json!("     1\tinside")
    );
}

#[test]
fn patterns_find_files_as_globs_and_as_they_always_did() {
    let dir = project(
        "glob",
        &[
            ("a.md", ""),
            ("notes/b.md", ""),
            ("notes/deep/c.md", ""),
            ("notes/deep/c.txt", ""),
            ("src/main.rs", ""),
            ("src/x/lib.rs", ""),
            ("data/2026-01.csv", ""),
            ("data/2026-10.csv", ""),
            ("target/skip.md", ""),
        ],
    );
    let root = Path::new(&dir);
    let find = |p: &str| -> Vec<String> {
        serde_json::from_value(tool(root, "find_files", json!({"pattern": p}), true).unwrap())
            .unwrap()
    };
    // As before: `*` crosses folders, a pattern without `/` names files
    // anywhere, a plain name a path or a path's end.
    assert_eq!(find("*.md"), ["a.md", "notes/b.md", "notes/deep/c.md"]);
    assert_eq!(find("src/*.rs"), ["src/main.rs", "src/x/lib.rs"]);
    assert_eq!(find("c.txt"), ["notes/deep/c.txt"]);
    assert_eq!(find("deep/c.md"), ["notes/deep/c.md"]);
    // And now globs.
    assert_eq!(
        find("notes/**/*.{md,txt}"),
        ["notes/b.md", "notes/deep/c.md", "notes/deep/c.txt"]
    );
    assert_eq!(find("data/2026-0?.csv"), ["data/2026-01.csv"]);
    assert_eq!(
        find("data/2026-[01]*.csv"),
        ["data/2026-01.csv", "data/2026-10.csv"]
    );
    assert_eq!(find("*.{rs}"), ["src/main.rs", "src/x/lib.rs"]);
    assert!(
        find("**/skip.md").is_empty(),
        "a build's folder is not searched"
    );
    assert!(tool(root, "find_files", json!({"pattern": "a[.md"}), true)
        .unwrap_err()
        .contains("pattern"));
}

#[test]
fn grep_by_regular_expression_with_lines_around() {
    let dir = project(
        "grep",
        &[
            (
                "src/a.rs",
                "use x;\nfn main() {\n    todo!();\n}\n// TODO later\n",
            ),
            ("notes.md", "todo: nothing\nTODO: all\n"),
        ],
    );
    let root = Path::new(&dir);
    let grep = |a: Value| ok(root, "grep", a);
    // Letter for letter, as before.
    assert_eq!(
        grep(json!({"text": "TODO", "path": "."})),
        "notes.md:2: TODO: all\nsrc/a.rs:5: // TODO later"
    );
    assert_eq!(
        grep(json!({"text": "todo", "path": ".", "ignore_case": true, "files": "*.rs"})),
        "src/a.rs:3:     todo!();\nsrc/a.rs:5: // TODO later"
    );
    assert_eq!(
        grep(json!({"text": r"^fn \w+\(", "path": "src", "regex": true})),
        "src/a.rs:2: fn main() {"
    );
    // A regular expression's signs are letters unless `regex` is said.
    assert_eq!(
        grep(json!({"text": "todo!()", "path": "."})),
        "src/a.rs:3:     todo!();"
    );
    assert_eq!(grep(json!({"text": "t.do", "path": "."})), "");
    // Lines around, each written once; groups apart.
    assert_eq!(
        grep(json!({"text": "todo|TODO", "path": "src/a.rs", "regex": true, "context": 1})),
        "src/a.rs-2- fn main() {\nsrc/a.rs:3:     todo!();\nsrc/a.rs-4- }\nsrc/a.rs:5: // TODO later"
    );
    assert_eq!(
        grep(json!({"text": "use|later", "path": "src/a.rs", "regex": true, "context": 1})),
        "src/a.rs:1: use x;\nsrc/a.rs-2- fn main() {\n--\nsrc/a.rs-4- }\nsrc/a.rs:5: // TODO later"
    );
    assert!(err(
        root,
        "grep",
        json!({"text": "(", "path": ".", "regex": true})
    )
    .contains("regular expression"));
    assert!(err(
        root,
        "grep",
        json!({"text": "x", "path": ".", "context": 99})
    )
    .contains("0 to 20"));
}

#[test]
fn diffs_show_what_changed() {
    let dir = project(
        "diff",
        &[
            ("a.txt", NUMBERS),
            ("b.txt", "one\ntwo\nTHREE\nfour\nfive\n"),
        ],
    );
    let root = Path::new(&dir);
    assert_eq!(
        ok(root, "diff_files", json!({"a": "a.txt", "b": "b.txt"})),
        "--- a.txt\n+++ b.txt\n@@ -1,5 +1,5 @@\n one\n two\n-three\n+THREE\n four\n five\n"
    );
    assert_eq!(
        ok(root, "diff_files", json!({"a": "a.txt", "b": "a.txt"})),
        ""
    );
    // diff_text reads no file, and needs no program's directory.
    let d = leash::builtin::call(
        "leash.diff_text",
        &json!({"old": "a\nb\n", "new": "a\nc\n"}),
    )
    .unwrap()
    .unwrap();
    assert_eq!(d, json!("--- old\n+++ new\n@@ -1,2 +1,2 @@\n a\n-b\n+c\n"));
}

#[test]
fn a_test_scripts_the_writers_and_refuses_what_it_did_not_say() {
    let dir = project(
        "scripted",
        &[
            (
                "main.leash",
                r#"
use roles { owner }
use tools { read_lines, edit_file, delete_file }
workflow main() -> Text {
  on fail { retry 0 then notify owner "x" then abort }
  call read_lines(path: "a.txt") -> before: Text
  call edit_file(path: "a.txt", old_text: "old", new_text: "new") -> e: Text
  call delete_file(path: "b.txt") -> d: Text
  return "{before} | {e} | {d}"
}

test "the writers say what they answer" {
  run main() as owner
  tool edit_file returns "edited a.txt: 1 replacement, at line 1"
  tool delete_file returns "deleted b.txt"
  expect done
  expect result == "     1\told | edited a.txt: 1 replacement, at line 1 | deleted b.txt"
}

test "a writer a test did not script fails" {
  run main() as owner
  tool edit_file returns "edited"
  expect failed
}"#,
            ),
            ("a.txt", "old\n"),
            ("b.txt", "b\n"),
        ],
    );
    let p = Program::load(&dir).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in p.test() {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
    assert_eq!(
        std::fs::read_to_string(Path::new(&dir).join("a.txt")).unwrap(),
        "old\n"
    );
    assert!(Path::new(&dir).join("b.txt").exists());
}
